//! Open buffers, the tab strip, the banner slot and the code view
//! (docs/ATOMACODE_DESIGN.md §4.9, §4.10, §4.12, and the file states of §5).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align, Color32, CursorIcon, Id, Key, Label, Layout, Modifiers, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};

use crate::buffer::{Assoc, ChangeSet, Document, EditKind, Selection, Selections};
use crate::code_view::{self, CodeView};
use crate::files::{fnv1a as hash, write_atomic};
use crate::find::FindBar;
use crate::paint::{self, PillKind, PillSize};
use crate::session::{Place, Tab};
use crate::theme;

/// How a buffer relates to its file on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskState {
    InSync,
    /// The file changed on disk while the buffer was dirty (clean buffers reload silently).
    Changed,
    Deleted,
}

/// One open file.
pub struct Buffer {
    pub path: PathBuf,
    /// The text, selections and undo history (ADR 0006).
    pub text: Document,
    /// The code view's state for this buffer: lexing cache, scroll, jump band.
    pub view: CodeView,
    pub dirty: bool,
    pub disk: DiskState,
    /// Set when the last save failed; shows the NOT SAVED banner.
    pub save_error: Option<String>,
    /// FNV-1a of the bytes last known to be on disk (read, saved, or seen changed). A watcher
    /// event whose bytes hash the same is our own save or no change.
    disk_hash: u64,
    /// FNV-1a of the disk bytes the text is based on (opened, reloaded, saved, or a change
    /// the user resolved with Keep mine or Overwrite); `None` when it is based on no file
    /// (Keep mine on a deleted one). A save checks the disk against it first (ADR 0007
    /// decision 5, amended 2026-11-16).
    base: Option<u64>,
    /// When the last save succeeded, for the tab's mint check (§6: 400 ms hold, 300 ms fade).
    saved_at: Option<Instant>,
    /// When the text was last edited, for auto-save after a delay.
    edited_at: Option<Instant>,
}

/// A status-bar message (§4.2): `error` selects the error colour and the 4 s duration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub error: bool,
}

impl Status {
    fn info(text: String) -> Self {
        Status { text, error: false }
    }

    fn error(text: String) -> Self {
        Status { text, error: true }
    }
}

/// A save the disk check stopped: the file is no longer what the buffer's text is based on,
/// and nothing was written (ADR 0007 decision 5, amended 2026-11-16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub path: PathBuf,
    /// The file is gone, rather than changed.
    pub deleted: bool,
}

/// What [`Editors::save_all`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SaveAll {
    /// Files written.
    pub saved: usize,
    /// `(name, os error)` for each save that failed.
    pub failed: Vec<(String, String)>,
    /// Files written without the disk check: they couldn't be read (names).
    pub unchecked: Vec<String>,
    /// When not empty, nothing was written.
    pub conflicts: Vec<Conflict>,
}

/// What reading a file before its save found.
enum Check {
    /// What the text is based on, or exactly the text: save.
    Same,
    /// Changed (`false`) or gone (`true`): ask first.
    Conflict(bool),
    /// It couldn't be read: save as before, and say so.
    Unchecked(String),
}

/// A save's status, with the note that the disk couldn't be checked first.
fn unchecked(s: Status, path: &Path, why: &str) -> Status {
    if s.error {
        return s;
    }
    let name = file_name(path);
    Status::info(format!(
        "{}, but couldn't check {name} against the disk first: {why}",
        s.text
    ))
}

/// The places Go back keeps; Go forward keeps at most as many (§7).
const NAV_CAP: usize = 50;

/// A place Go back or Go forward returns to (§7).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spot {
    path: PathBuf,
    /// 0-based line and char column, as last worked out.
    line: usize,
    col: usize,
    /// The char offset and the text's revision then, while the file's tab stays open: edits
    /// since move it, through the document's journal (ADR 0009 decision 7). Without it, or
    /// once the journal no longer reaches back, `line` and `col` are used, clamped.
    at: Option<(usize, u64)>,
}

/// Go back and Go forward (§7): the places jumps left, newest last.
#[derive(Default)]
struct NavHistory {
    back: Vec<Spot>,
    forward: Vec<Spot>,
    /// Where the caret was before this frame's first jump: [`Editors::nav_settle`] keeps it
    /// when the jump went to another line or file.
    pending: Option<Spot>,
}

/// All open buffers and the active one. Files are UTF-8 text only. Line endings and the
/// final newline are preserved exactly: saving an unedited buffer writes the bytes it read.
/// Our own saves are recognised when the watcher reports them (the bytes on disk equal the
/// last saved bytes), so they never show a banner.
pub struct Editors {
    /// Line-comment tokens by file extension from the language registry (M12); the
    /// built-in table covers the rest.
    pub comments: std::collections::HashMap<String, String>,
    /// The languages and grammars of the installed extensions (ADR 0020).
    grammars: Option<std::sync::Arc<crate::grammar::Grammars>>,
    pub bufs: Vec<Buffer>,
    pub active: Option<usize>,
    /// Open tabs' paths, most recently used first (Ctrl+Tab).
    mru: Vec<PathBuf>,
    /// A Ctrl+Tab run in progress: where in `mru` it is.
    mru_run: Option<usize>,
    /// A dirty tab the banner's `Close tab` asked to close; the next `tab_strip_ui` returns it
    /// so the app shows the unsaved-changes sheet.
    close_request: Option<usize>,
    /// The active tab the strip last scrolled into view.
    shown_active: Option<usize>,
    /// The find bar (§4.21): one query for all tabs, matched in the active buffer.
    find: FindBar,
    /// The open folder: tab tooltips show paths relative to it.
    pub root: Option<PathBuf>,
    /// What a tab's right-click menu asked for, for the app to take (§4.32).
    pub tab_menu: Option<(usize, TabMenu)>,
    /// What every view follows from the `[editor]` settings (ADR 0023).
    pub options: crate::code_view::ViewOptions,
    /// What Save tidies first (`editing::tidied`): the ends of lines, and the last line.
    pub tidy: (bool, bool),
    /// Files the user wrote through AtomaCode (saves, Replace all) since
    /// [`Editors::take_user_writes`], so a running agent turn doesn't claim them (ADR 0016,
    /// amended 2026-11-16).
    user_writes: Vec<PathBuf>,
    /// Go back and Go forward (§7).
    nav: NavHistory,
}

/// A tab's right-click menu (§4.32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMenu {
    Close,
    CloseOthers,
    CloseRight,
    CloseAll,
    CopyPath,
    CopyRelativePath,
    /// Show it in the Files tree.
    RevealInTree,
    /// Show it in Explorer or Finder.
    Reveal,
}

/// The banner variant for the active buffer (§4.10).
enum Banner {
    SaveFailed(String),
    Deleted,
    Changed,
}

impl Editors {
    pub fn new() -> Self {
        Editors {
            comments: std::collections::HashMap::new(),
            grammars: None,
            bufs: Vec::new(),
            active: None,
            mru: Vec::new(),
            mru_run: None,
            close_request: None,
            shown_active: None,
            find: FindBar::default(),
            root: None,
            tab_menu: None,
            options: Default::default(),
            tidy: (false, false),
            user_writes: Vec::new(),
            nav: NavHistory::default(),
        }
    }

    /// The user wrote `path` through AtomaCode.
    pub fn user_wrote(&mut self, path: &Path) {
        self.user_writes.push(path.to_path_buf());
    }

    /// The files the user wrote through AtomaCode since the last call.
    pub fn take_user_writes(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.user_writes)
    }

    /// A file or folder moved or was renamed from `from` to `to` (§4.32): tabs of it, or of
    /// files inside it, follow with their text, undo history and unsaved edits.
    pub fn path_moved(&mut self, from: &Path, to: &Path) {
        for b in &mut self.bufs {
            let Ok(rest) = b.path.strip_prefix(from) else {
                continue;
            };
            let new = if rest.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(rest)
            };
            // A new view: its id, label and comment token come from the path.
            let top = b.view.scroll_top();
            b.view = view_for(&new, &self.comments, self.grammars.as_deref());
            b.view.scroll_to(top);
            b.path = new;
        }
        let nav = &mut self.nav;
        let spots = nav
            .back
            .iter_mut()
            .chain(&mut nav.forward)
            .chain(&mut nav.pending);
        for p in self.mru.iter_mut().chain(spots.map(|s| &mut s.path)) {
            if let Ok(rest) = p.strip_prefix(from) {
                *p = if rest.as_os_str().is_empty() {
                    to.to_path_buf()
                } else {
                    to.join(rest)
                };
            }
        }
    }

    /// Closes the clean tabs `which` picks. Dirty ones stay open; returns how many.
    pub fn close_where(&mut self, which: impl Fn(usize, &Buffer) -> bool) -> usize {
        let mut kept_dirty = 0;
        for i in (0..self.bufs.len()).rev() {
            if which(i, &self.bufs[i]) {
                if self.bufs[i].dirty {
                    kept_dirty += 1;
                } else {
                    self.close(i);
                }
            }
        }
        kept_dirty
    }

    /// Save as (§4.32): writes the active buffer to `to`, and the tab becomes that file. A
    /// clean tab already showing `to` closes; a dirty one makes this refuse.
    pub fn save_as(&mut self, to: &Path) -> Result<Status, String> {
        let i = self.active.ok_or("No file is open.")?;
        if let Some(j) = self.find(to).filter(|&j| j != i) {
            if self.bufs[j].dirty {
                return Err(format!(
                    "{} is open with unsaved changes. Save or close it first.",
                    file_name(to)
                ));
            }
            self.close(j);
        }
        let i = self.active.ok_or("No file is open.")?;
        let from = self.bufs[i].path.clone();
        self.path_moved(&from, to);
        self.tidy(i);
        // Not checked against the disk: the user picked this path to write.
        let s = self.save(i);
        if s.error {
            self.path_moved(to, &from);
            return Err(s.text);
        }
        Ok(s)
    }

    /// The language registry's line-comment tokens by extension (M12), for open buffers too.
    pub fn set_comments(&mut self, comments: std::collections::HashMap<String, String>) {
        for b in &mut self.bufs {
            let ext = b
                .path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase());
            if let Some(c) = ext.and_then(|e| comments.get(&e)) {
                b.view.comments.line = Some(c.clone());
            }
        }
        self.comments = comments;
    }

    /// The installed extensions' languages (ADR 0020): open buffers get their grammar and
    /// comment token now, later ones when they open.
    pub fn set_grammars(&mut self, grammars: Option<std::sync::Arc<crate::grammar::Grammars>>) {
        self.grammars = grammars;
        for b in &mut self.bufs {
            apply_language(
                &mut b.view,
                &b.path,
                &self.comments,
                self.grammars.as_deref(),
            );
        }
    }

    /// Grammars that failed to load since the last call, for Output.
    pub fn grammar_problems(&self) -> Vec<String> {
        self.grammars
            .as_ref()
            .map(|g| g.take_problems())
            .unwrap_or_default()
    }

    /// Ctrl+F (`replace` false) / Ctrl+H (true): opens the find bar for the active buffer,
    /// with a single-line selection as the query.
    pub fn open_find(&mut self, replace: bool) {
        let Some(b) = self.active.and_then(|i| self.bufs.get(i)) else {
            return;
        };
        let sel = b.text.selections().primary().range();
        let selected = (!sel.is_empty()).then(|| b.text.rope().slice(sel).to_string());
        self.find.show_bar(replace, selected);
    }

    /// The active buffer's selected text, if any (seeds Search, §4.23).
    pub fn selected_text(&self) -> Option<String> {
        let b = self.bufs.get(self.active?)?;
        let sel = b.text.selections().primary().range();
        (!sel.is_empty()).then(|| b.text.rope().slice(sel).to_string())
    }

    /// The unsaved text of every dirty buffer, by path (Search reads these, not disk).
    pub fn dirty_texts(&self) -> std::collections::HashMap<PathBuf, String> {
        self.bufs
            .iter()
            .filter(|b| b.dirty)
            .map(|b| (b.path.clone(), b.text.text()))
            .collect()
    }

    /// The active buffer's line count, as people count lines (Go to line).
    pub fn active_lines(&self) -> Option<usize> {
        self.bufs
            .get(self.active?)
            .map(|b| line_count(b.text.rope()))
    }

    /// F3 / Shift+F3: the next or previous match of the current query; opens the bar when
    /// there is no query yet.
    pub fn find_step(&mut self, forward: bool) {
        if self.find.query.text.is_empty() {
            return self.open_find(false);
        }
        if let Some(b) = self.active.and_then(|i| self.bufs.get_mut(i)) {
            let id = b.view.id();
            self.find.step(id, &mut b.text, &mut b.view, forward);
        }
    }

    /// The find bar (§4.21) under the banner slot, while open. Returns a status message
    /// when a replace produced one. Clears match outlines in the other tabs.
    pub fn find_ui(&mut self, ui: &mut Ui) -> Option<Status> {
        let active = self.active?;
        for (i, b) in self.bufs.iter_mut().enumerate() {
            if i != active || !self.find.open {
                b.view.set_highlights(Vec::new());
            }
        }
        if !self.find.open {
            return None;
        }
        let b = &mut self.bufs[active];
        let ev = self.find.ui(ui, b.view.id(), &mut b.text, &mut b.view);
        if ev.edited {
            b.dirty = true;
            b.edited_at = Some(Instant::now());
        }
        ev.message.map(Status::info)
    }

    /// The tab index of `path`: an exact match, or the same file under another spelling.
    fn find(&self, path: &Path) -> Option<usize> {
        self.bufs.iter().position(|b| b.path == path).or_else(|| {
            let want = std::fs::canonicalize(path).ok()?;
            self.bufs
                .iter()
                .position(|b| std::fs::canonicalize(&b.path).ok().as_ref() == Some(&want))
        })
    }

    /// Opens `path` (or activates its tab) and makes it active. Errors are the exact §5
    /// texts: `{name} is not UTF-8 text. AtomaCode opens text files only.` and
    /// `Couldn't open {name}: {os error}`.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        if let Some(i) = self.find(path) {
            self.active = Some(i);
            return Ok(());
        }
        let name = file_name(path);
        let bytes = std::fs::read(path).map_err(|e| format!("Couldn't open {name}: {e}"))?;
        let disk_hash = hash(&bytes);
        let text = String::from_utf8(bytes)
            .map_err(|_| format!("{name} is not UTF-8 text. Atoma Code opens text files only."))?;
        self.bufs.push(Buffer {
            path: path.to_path_buf(),
            text: Document::new(&text),
            view: view_for(path, &self.comments, self.grammars.as_deref()),
            dirty: false,
            disk: DiskState::InSync,
            save_error: None,
            disk_hash,
            base: Some(disk_hash),
            saved_at: None,
            edited_at: None,
        });
        self.active = Some(self.bufs.len() - 1);
        Ok(())
    }

    /// Reopens a tab from a saved session (hot exit, ADR 0007) and makes it active. Unsaved
    /// text comes back dirty, unless the file now holds exactly that text. If the file
    /// changed on disk meanwhile the tab shows CHANGED ON DISK; if it is gone, DELETED ON
    /// DISK. A tab without unsaved text opens like `open`, with the same errors.
    pub fn restore(&mut self, tab: &Tab) -> Result<(), String> {
        match &tab.unsaved {
            _ if self.find(&tab.path).is_some() => return self.open(&tab.path),
            None => self.open(&tab.path)?,
            Some(text) => {
                let (disk, disk_hash, dirty) = match std::fs::read(&tab.path) {
                    Ok(bytes) if bytes == text.as_bytes() => {
                        (DiskState::InSync, hash(&bytes), false)
                    }
                    Ok(bytes) => {
                        let h = hash(&bytes);
                        let changed = tab.disk_changed || h != tab.disk_hash;
                        let state = if changed {
                            DiskState::Changed
                        } else {
                            DiskState::InSync
                        };
                        (state, h, true)
                    }
                    Err(e) if e.kind() == ErrorKind::NotFound => {
                        (DiskState::Deleted, tab.disk_hash, true)
                    }
                    // Unreadable right now: the watcher's next event sorts it out.
                    Err(_) => (DiskState::InSync, tab.disk_hash, true),
                };
                self.bufs.push(Buffer {
                    path: tab.path.clone(),
                    text: Document::new(text),
                    view: view_for(&tab.path, &self.comments, self.grammars.as_deref()),
                    dirty,
                    disk,
                    save_error: None,
                    disk_hash,
                    // The text was based on what the session saw: a changed file conflicts.
                    base: Some(if dirty { tab.disk_hash } else { disk_hash }),
                    saved_at: None,
                    edited_at: None,
                });
                self.active = Some(self.bufs.len() - 1);
            }
        }
        if let Some(b) = self.active.and_then(|i| self.bufs.get_mut(i)) {
            let at = tab.caret.min(b.text.rope().len_chars());
            b.text
                .set_selections(Selections::single(Selection::caret(at)));
            // The folds belong to the text they were saved with: not to a file that changed
            // on disk since.
            if tab.unsaved.is_some() || b.base == Some(tab.disk_hash) {
                b.view.folds.fold_many(&b.text, &tab.folds);
            }
            b.view.scroll_to(tab.scroll_y.max(0.0));
        }
        Ok(())
    }

    /// The open tabs as a session saves them (hot exit, ADR 0007).
    pub fn snapshot(&self) -> Vec<Tab> {
        self.bufs
            .iter()
            .map(|b| Tab {
                path: b.path.clone(),
                caret: b.text.selections().primary().head,
                scroll_y: b.view.scroll_top(),
                unsaved: b.dirty.then(|| b.text.text()),
                // What the unsaved text is based on, so a restore still sees a conflict.
                disk_hash: b.base.unwrap_or(b.disk_hash),
                disk_changed: b.disk == DiskState::Changed,
                folds: b.view.folds.closed(&b.text),
            })
            .collect()
    }

    /// Changes whenever `snapshot` would, without copying any text: the session writer
    /// compares it to skip unchanged writes.
    pub fn fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.active.hash(&mut h);
        for b in &self.bufs {
            b.path.hash(&mut h);
            b.text.revision().hash(&mut h);
            b.text.selections().primary().head.hash(&mut h);
            b.view.scroll_top().to_bits().hash(&mut h);
            b.view.folds.hash(&mut h);
            (b.dirty, b.disk == DiskState::Changed).hash(&mut h);
        }
        for s in self.nav.back.iter().chain(&self.nav.forward) {
            (&s.path, s.line, s.col).hash(&mut h);
        }
        self.nav.back.len().hash(&mut h);
        h.finish()
    }

    // ------------------------------------------------------------ Go back / Go forward

    /// The record hook for a jump (§7): call it before the caret moves. Where the caret is
    /// now becomes Go back's next place when the frame ends ([`Editors::nav_settle`]), if
    /// the jump took it to another line or file. The first mark in a frame counts.
    pub fn nav_mark(&mut self) {
        if self.nav.pending.is_none() {
            self.nav.pending = self.spot_here();
        }
    }

    /// Forgets this frame's mark: what moved the caret is not a jump (a debugger stop).
    pub fn nav_cancel(&mut self) {
        self.nav.pending = None;
    }

    /// Once a frame, after everything that moves the caret: keeps the mark when the caret
    /// is now on another line or in another file. A new place drops the Forward places.
    pub fn nav_settle(&mut self) {
        let Some(from) = self.nav.pending.take() else {
            return;
        };
        let from = self.fresh(&from);
        let moved = self
            .spot_here()
            .is_none_or(|h| h.path != from.path || h.line != from.line);
        if moved {
            self.nav_push(from, true);
            self.nav.forward.clear();
        }
    }

    /// Go back (`back`) or Go forward (§7): to the newest place on that side that is still
    /// somewhere else. A closed tab's file opens again; a deleted file's places are skipped
    /// without a word, and one that no longer opens as text with a status. Returns whether
    /// the caret moved, and the status.
    pub fn nav_go(&mut self, back: bool) -> (bool, Option<Status>) {
        self.nav_settle();
        let here = self.spot_here();
        let mut status = None;
        loop {
            let side = if back {
                &mut self.nav.back
            } else {
                &mut self.nav.forward
            };
            let Some(s) = side.pop() else {
                return (false, status);
            };
            if !self.bufs.iter().any(|b| b.path == s.path) {
                if !s.path.is_file() {
                    continue;
                }
                if let Err(e) = self.open(&s.path) {
                    let name = file_name(&s.path);
                    status = Some(Status::error(format!("Skipped a place in {name}. {e}")));
                    continue;
                }
            }
            let Some((i, at)) = self.place(&s) else {
                continue;
            };
            let line = self.bufs[i].text.rope().char_to_line(at);
            if here
                .as_ref()
                .is_some_and(|h| h.path == s.path && h.line == line)
            {
                continue;
            }
            if let Some(h) = here {
                self.nav_push(h, !back);
            }
            self.active = Some(i);
            let b = &mut self.bufs[i];
            b.view.go_to(&mut b.text, at);
            return (true, status);
        }
    }

    /// Go back's and Go forward's places, oldest first, as the session keeps them.
    pub fn nav_places(&self) -> (Vec<Place>, Vec<Place>) {
        let places = |side: &[Spot]| {
            side.iter()
                .map(|s| {
                    let s = self.fresh(s);
                    Place {
                        path: s.path,
                        line: s.line,
                        col: s.col,
                    }
                })
                .collect()
        };
        (places(&self.nav.back), places(&self.nav.forward))
    }

    /// Go back's and Go forward's places from a session; `([], [])` forgets them all.
    pub fn set_nav_places(&mut self, back: Vec<Place>, forward: Vec<Place>) {
        let spots = |side: Vec<Place>| {
            let mut v: Vec<Spot> = side
                .into_iter()
                .map(|p| Spot {
                    path: p.path,
                    line: p.line,
                    col: p.col,
                    at: None,
                })
                .collect();
            v.drain(..v.len().saturating_sub(NAV_CAP));
            v
        };
        self.nav = NavHistory {
            back: spots(back),
            forward: spots(forward),
            pending: None,
        };
    }

    /// Where the active tab's caret is.
    fn spot_here(&self) -> Option<Spot> {
        let b = self.bufs.get(self.active?)?;
        Some(spot_in(b, b.text.selections().primary().head))
    }

    /// Where `s` is now: its tab and char, through the edits since; `None` when its file
    /// isn't open.
    fn place(&self, s: &Spot) -> Option<(usize, usize)> {
        let i = self.bufs.iter().position(|b| b.path == s.path)?;
        let doc = &self.bufs[i].text;
        let rope = doc.rope();
        if let Some((at, rev)) = s.at
            && let Some(changes) = doc.changes_since(rev)
        {
            let at = changes.fold(at, |p, c| c.map_pos(p, Assoc::Before));
            return Some((i, at.min(rope.len_chars())));
        }
        let lr = code_view::line_range(rope, s.line.min(rope.len_lines() - 1));
        Some((i, (lr.start + s.col).min(lr.end)))
    }

    /// `s` with its line and column worked out again from its open tab.
    fn fresh(&self, s: &Spot) -> Spot {
        match self.place(s) {
            Some((i, at)) => spot_in(&self.bufs[i], at),
            None => s.clone(),
        }
    }

    /// Puts `s` on Go back's side (`back`) or Go forward's: in the newest place's stead when
    /// both are on one line, and the oldest goes past [`NAV_CAP`].
    fn nav_push(&mut self, s: Spot, back: bool) {
        let side = if back {
            &self.nav.back
        } else {
            &self.nav.forward
        };
        let same_line = side
            .last()
            .map(|t| self.fresh(t))
            .is_some_and(|t| t.path == s.path && t.line == s.line);
        let side = if back {
            &mut self.nav.back
        } else {
            &mut self.nav.forward
        };
        if same_line {
            side.pop();
        }
        side.push(s);
        if side.len() > NAV_CAP {
            side.remove(0);
        }
    }

    /// Auto-save (ADR 0007, decision 6): saves each dirty buffer whose last edit is at
    /// least `idle` old (any dirty buffer when `idle` is zero). Buffers that disagree with
    /// disk or whose last save failed are left for the user; so is one whose file changed
    /// unreported, which then shows CHANGED ON DISK. It never asks. Returns a status for the
    /// last failure or note, and how long until the next buffer is due.
    pub fn auto_save(&mut self, idle: Duration) -> (Option<Status>, Option<Duration>) {
        let mut failed = None;
        let mut next: Option<Duration> = None;
        for i in 0..self.bufs.len() {
            let b = &self.bufs[i];
            if !b.dirty || b.disk != DiskState::InSync || b.save_error.is_some() {
                continue;
            }
            let age = b.edited_at.map(|t| t.elapsed());
            if idle.is_zero() || age.is_some_and(|a| a >= idle) {
                let (s, note) = match self.check(i) {
                    Check::Conflict(_) => continue,
                    Check::Same => (self.save(i), false),
                    Check::Unchecked(e) => (unchecked(self.save(i), &self.bufs[i].path, &e), true),
                };
                if s.error || note {
                    failed = Some(s);
                }
            } else if let Some(a) = age {
                let wait = idle - a;
                next = Some(next.map_or(wait, |n| n.min(wait)));
            }
        }
        (failed, next)
    }

    pub fn active_path(&self) -> Option<&Path> {
        self.active.map(|i| self.bufs[i].path.as_path())
    }

    pub fn is_dirty(&self, path: &Path) -> bool {
        self.bufs.iter().any(|b| b.dirty && b.path == path)
    }

    pub fn any_dirty(&self) -> bool {
        self.bufs.iter().any(|b| b.dirty)
    }

    /// File names of dirty buffers, in tab order.
    pub fn dirty_names(&self) -> Vec<String> {
        self.bufs
            .iter()
            .filter(|b| b.dirty)
            .map(|b| file_name(&b.path))
            .collect()
    }

    /// Ctrl+S. `None` when there is no active buffer or it is clean. The file is read
    /// first: when it is no longer what the text is based on, nothing is written (not even
    /// the tidying) and the conflict comes back for the app to ask about. On success the tab
    /// shows the mint check for 400 ms then fades over 300 ms, and the status is
    /// `Saved {name}`. On failure the buffer stays dirty, `save_error` is set and the
    /// status is `Couldn't save {name}: {os error}`.
    pub fn save_active(&mut self) -> Option<Result<Status, Conflict>> {
        let i = self.active?;
        self.save_checked(i)
    }

    /// [`Editors::save_active`] for the open file `path`, active or not: Ctrl+S's save that
    /// waited for the language server's formatting (user study item lang-05).
    pub fn save_path(&mut self, path: &Path) -> Option<Result<Status, Conflict>> {
        let i = self.find(path)?;
        self.save_checked(i)
    }

    fn save_checked(&mut self, i: usize) -> Option<Result<Status, Conflict>> {
        if !self.bufs[i].dirty {
            return None;
        }
        Some(match self.check(i) {
            Check::Conflict(deleted) => Err(Conflict {
                path: self.bufs[i].path.clone(),
                deleted,
            }),
            Check::Same => {
                self.tidy(i);
                Ok(self.save(i))
            }
            Check::Unchecked(e) => {
                self.tidy(i);
                Ok(unchecked(self.save(i), &self.bufs[i].path, &e))
            }
        })
    }

    /// The conflict Ctrl+S on the active buffer would meet, if any (checked before format
    /// on save changes the text).
    pub fn active_conflict(&mut self) -> Option<Conflict> {
        let i = self.active.filter(|&i| self.bufs[i].dirty)?;
        let Check::Conflict(deleted) = self.check(i) else {
            return None;
        };
        Some(Conflict {
            path: self.bufs[i].path.clone(),
            deleted,
        })
    }

    /// Reads buffer `i`'s file and compares it with what the text is based on. A file that
    /// now holds exactly the text is no conflict. A conflict is shown as CHANGED or DELETED
    /// ON DISK, whether or not the watcher reported it.
    fn check(&mut self, i: usize) -> Check {
        let b = &mut self.bufs[i];
        match std::fs::read(&b.path) {
            Ok(bytes) => {
                let h = hash(&bytes);
                if b.base == Some(h) {
                    return Check::Same;
                }
                b.disk_hash = h;
                if bytes == b.text.text().as_bytes() {
                    b.base = Some(h);
                    return Check::Same;
                }
                b.disk = DiskState::Changed;
                Check::Conflict(false)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if b.base.is_none() {
                    return Check::Same;
                }
                b.disk = DiskState::Deleted;
                Check::Conflict(true)
            }
            // Held open by another program (OneDrive, an antivirus): saved as before.
            Err(e) => Check::Unchecked(e.to_string()),
        }
    }

    /// Overwrite in the conflict sheet, or Keep mine: the disk as last read is what the text
    /// is now based on, so the next save writes without asking (and recreates a deleted
    /// file). The banner goes until a newer change.
    pub fn resolve(&mut self, path: &Path) {
        if let Some(i) = self.find(path) {
            self.keep_mine(i);
        }
    }

    /// `Reload and discard` for `path`'s tab, from the conflict sheet.
    pub fn reload_path(&mut self, path: &Path) -> Option<Status> {
        let i = self.find(path)?;
        Some(self.reload(i))
    }

    /// The file on disk and the buffer's text, for Compare in the conflict sheet. The disk
    /// side is empty when the file is gone or unreadable.
    pub fn disk_and_text(&self, path: &Path) -> Option<(String, String)> {
        let b = &self.bufs[self.find(path)?];
        let disk = std::fs::read(&b.path).unwrap_or_default();
        Some((String::from_utf8_lossy(&disk).into_owned(), b.text.text()))
    }

    /// Before a save the user asked for: the tidying the settings name, as one undo step.
    /// Auto-save leaves the text alone, so a space just typed isn't taken from under the
    /// caret.
    fn tidy(&mut self, i: usize) {
        let (trim, final_newline) = self.tidy;
        if trim || final_newline {
            let text = self.bufs[i].text.text();
            self.replace_text(i, &crate::editing::tidied(&text, trim, final_newline));
        }
    }

    /// A save the user made (Ctrl+S, Save all, auto-save, Save as, Retry), after its disk
    /// check.
    fn save(&mut self, i: usize) -> Status {
        let s = self.write_buffer(i);
        if !s.error {
            let path = self.bufs[i].path.clone();
            self.user_wrote(&path);
        }
        s
    }

    fn write_buffer(&mut self, i: usize) -> Status {
        let b = &mut self.bufs[i];
        let name = file_name(&b.path);
        let bytes = b.text.text().into_bytes();
        match write_atomic(&b.path, &bytes) {
            Ok(()) => {
                b.dirty = false;
                b.save_error = None;
                b.disk = DiskState::InSync;
                b.disk_hash = hash(&bytes);
                b.base = Some(b.disk_hash);
                b.saved_at = Some(Instant::now());
                Status::info(format!("Saved {name}"))
            }
            Err(e) => {
                b.save_error = Some(e.to_string());
                Status::error(format!("Couldn't save {name}: {e}"))
            }
        }
    }

    /// Saves every dirty buffer but those in `skip`. Each file is read first: if any is no
    /// longer what its text is based on, nothing at all is written and the conflicts come
    /// back.
    pub fn save_all(&mut self, skip: &[PathBuf]) -> SaveAll {
        let mut out = SaveAll::default();
        let todo: Vec<usize> = (0..self.bufs.len())
            .filter(|&i| self.bufs[i].dirty && !skip.contains(&self.bufs[i].path))
            .collect();
        let mut unchecked = Vec::new();
        for &i in &todo {
            match self.check(i) {
                Check::Same => {}
                Check::Unchecked(_) => unchecked.push(i),
                Check::Conflict(deleted) => out.conflicts.push(Conflict {
                    path: self.bufs[i].path.clone(),
                    deleted,
                }),
            }
        }
        if !out.conflicts.is_empty() {
            return out;
        }
        for i in todo {
            self.tidy(i);
            if self.save(i).error {
                let b = &self.bufs[i];
                out.failed
                    .push((file_name(&b.path), b.save_error.clone().unwrap_or_default()));
                continue;
            }
            if unchecked.contains(&i) {
                out.unchecked.push(file_name(&self.bufs[i].path));
            }
            out.saved += 1;
        }
        out
    }

    /// Closes tab `idx` without asking.
    pub fn close(&mut self, idx: usize) {
        if idx >= self.bufs.len() {
            return;
        }
        // Places in it keep their line and column: a reopened file is a new text.
        let path = self.bufs[idx].path.clone();
        let mut nav = std::mem::take(&mut self.nav);
        let spots = nav
            .back
            .iter_mut()
            .chain(&mut nav.forward)
            .chain(&mut nav.pending);
        for s in spots.filter(|s| s.path == path) {
            *s = self.fresh(s);
            s.at = None;
        }
        self.nav = nav;
        self.bufs.remove(idx);
        self.close_request = None;
        self.active = match self.active {
            _ if self.bufs.is_empty() => None,
            Some(a) if a > idx => Some(a - 1),
            Some(a) if a == idx => Some(idx.min(self.bufs.len() - 1)),
            other => other,
        };
    }

    /// Ctrl+W / middle-click / ×: closes a clean tab and returns `None`; for a dirty tab
    /// returns `Some(idx)` so the app can show the unsaved-changes sheet.
    pub fn request_close(&mut self, idx: usize) -> Option<usize> {
        if self.bufs.get(idx)?.dirty {
            return Some(idx);
        }
        self.close(idx);
        None
    }

    /// Ctrl+Tab / Ctrl+Shift+Tab: steps through the tabs most recently used first, while
    /// Ctrl is held. [`Editors::track_mru`] makes the one it lands on the most recent once
    /// Ctrl is released (§4.29).
    pub fn mru_switch(&mut self, back: bool) {
        // Go back returns to where the run started.
        if self.mru_run.is_none() {
            self.nav_mark();
        }
        self.track_mru(true);
        let n = self.mru.len() as isize;
        if n < 2 {
            return;
        }
        let at = self.mru_run.map_or(0, |i| i as isize);
        let i = (at + if back { -1 } else { 1 }).rem_euclid(n) as usize;
        self.mru_run = Some(i);
        let path = self.mru[i].clone();
        self.active = self.find(&path);
    }

    /// Each frame: keeps the most-recently-used order. With no Ctrl+Tab run, the active tab
    /// goes first; when Ctrl is let go, the run ends where it landed.
    pub fn track_mru(&mut self, ctrl_held: bool) {
        let open: Vec<&PathBuf> = self.bufs.iter().map(|b| &b.path).collect();
        self.mru.retain(|p| open.contains(&p));
        for p in open {
            if !self.mru.contains(p) {
                self.mru.push(p.clone());
            }
        }
        if self.mru_run.is_some() && ctrl_held {
            return;
        }
        self.mru_run = None;
        if let Some(p) = self
            .active
            .and_then(|i| self.bufs.get(i))
            .map(|b| b.path.clone())
            && let Some(i) = self.mru.iter().position(|m| *m == p)
            && i > 0
        {
            let p = self.mru.remove(i);
            self.mru.insert(0, p);
        }
    }

    /// Ctrl+PageDown (+1) / Ctrl+PageUp (-1): the next tab in the strip, wrapping.
    pub fn cycle(&mut self, dir: i32) {
        let (Some(a), n) = (self.active, self.bufs.len() as i32) else {
            return;
        };
        self.active = Some((a as i32 + dir).rem_euclid(n) as usize);
    }

    /// The watcher saw these paths change. Clean buffers reload silently ([`Document::reload`]:
    /// carets keep their text, a caret at the end follows an append) with status `Reloaded {name} from disk`; dirty ones get `DiskState::Changed`;
    /// missing files get `DiskState::Deleted`. Our own saves are ignored.
    pub fn on_disk_changed(&mut self, paths: &[PathBuf]) -> Vec<Status> {
        let mut out = Vec::new();
        if self.bufs.is_empty() {
            return out;
        }
        // One lookup per buffer, not a scan of the batch (B5: 2,000 paths a frame in a burst).
        let paths: std::collections::HashSet<&PathBuf> = paths.iter().collect();
        for b in &mut self.bufs {
            if !paths.contains(&b.path) {
                continue;
            }
            let bytes = match std::fs::read(&b.path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    b.disk = DiskState::Deleted;
                    continue;
                }
                // Briefly unreadable (another program is writing it): the next event retries.
                Err(_) => continue,
            };
            let h = hash(&bytes);
            if h == b.disk_hash {
                if b.disk == DiskState::Deleted {
                    b.disk = DiskState::InSync;
                }
                continue;
            }
            b.disk_hash = h;
            match String::from_utf8(bytes) {
                Ok(text) if !b.dirty => {
                    b.base = Some(h);
                    replace_text(b, &text);
                    out.push(Status::info(format!(
                        "Reloaded {} from disk",
                        file_name(&b.path)
                    )));
                }
                _ => b.disk = DiskState::Changed,
            }
        }
        out
    }

    /// Opens `path` if needed, activates it, moves the caret to `line:col` (1-based; col 1
    /// when unknown), focuses the editor and centres the line with an instant scroll on the
    /// next frame. The line gets the static jump band until the next edit in that buffer or
    /// the next jump. A line past the end jumps to the last line and returns the status
    /// `Line {n} is past the end of {name} ({m} lines). Jumped to the last line.`
    pub fn jump_to(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
    ) -> Result<Option<Status>, String> {
        self.open(path)?;
        let Some(b) = self.active.and_then(|i| self.bufs.get_mut(i)) else {
            return Ok(None);
        };
        let m = line_count(b.text.rope());
        b.view.jump(&mut b.text, line.clamp(1, m), col.max(1));
        Ok((line > m).then(|| {
            Status::info(format!(
                "Line {line} is past the end of {} ({m} lines). Jumped to the last line.",
                file_name(&b.path)
            ))
        }))
    }

    /// Opens `path` if needed, activates it, selects `len` chars from 1-based `line:col`
    /// (clamped to the text), scrolls the selection into view and focuses the editor
    /// (a search result, §4.23).
    pub fn select_at(
        &mut self,
        path: &Path,
        line: usize,
        col: usize,
        len: usize,
    ) -> Result<(), String> {
        self.open(path)?;
        let Some(b) = self.active.and_then(|i| self.bufs.get_mut(i)) else {
            return Ok(());
        };
        let rope = b.text.rope();
        let l = line.clamp(1, rope.len_lines()) - 1;
        let end = rope.line_to_char(l) + rope.line(l).len_chars();
        let at = (rope.line_to_char(l) + col.saturating_sub(1)).min(end);
        let head = (at + len).min(rope.len_chars());
        b.text
            .set_selections(Selections::single(Selection { anchor: at, head }));
        b.view.reveal_caret();
        b.view.request_focus();
        Ok(())
    }

    /// Replace all in files (§4.23) for an open buffer: every match of `m` replaced as one
    /// undo step, and the buffer marked dirty. `None` when `path` is not open.
    pub fn replace_all_in(
        &mut self,
        path: &Path,
        m: &crate::find::Matcher,
        with: &str,
    ) -> Option<usize> {
        let i = self.find(path)?;
        let b = &mut self.bufs[i];
        let rope = b.text.rope();
        let ranges = crate::find::find_all(rope, m);
        let texts: Vec<String> = ranges
            .iter()
            .map(|r| crate::find::replacement_for(m, rope, r, with))
            .collect();
        let edits = ranges.iter().cloned().zip(texts.iter().map(String::as_str));
        if let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) {
            b.text.edit(cs, EditKind::Other, 0.0);
            b.dirty = true;
            b.edited_at = Some(Instant::now());
        }
        Some(ranges.len())
    }

    /// Applies the change `make` builds from `path`'s text, as Replace all does (§4.23): in
    /// its open buffer as one undo step, left dirty; else in the file, written with the
    /// crash-safe save. `make` gives `None` when it can't build one.
    pub fn change_file(
        &mut self,
        path: &Path,
        make: impl FnOnce(&Document) -> Option<ChangeSet>,
    ) -> Result<(), String> {
        const BAD: &str = "the edits overlap or fall outside the file";
        if let Some(i) = self.find(path) {
            let b = &mut self.bufs[i];
            let cs = make(&b.text).ok_or(BAD)?;
            b.text.edit(cs, EditKind::Other, 0.0);
            b.dirty = true;
            b.edited_at = Some(Instant::now());
            return Ok(());
        }
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut doc = Document::new(&text);
        let cs = make(&doc).ok_or(BAD)?;
        doc.edit(cs, EditKind::Other, 0.0);
        write_atomic(path, doc.text().as_bytes()).map_err(|e| e.to_string())?;
        self.user_wrote(path);
        Ok(())
    }

    /// Whether `path` is open in a tab.
    pub fn is_open(&self, path: &Path) -> bool {
        self.find(path).is_some()
    }

    /// An open buffer's text, unsaved edits included: what an agent's `fs/read_text_file`
    /// gets (ADR 0010 decision 7). `None` when `path` is not open.
    pub fn text_of(&self, path: &Path) -> Option<String> {
        self.find(path).map(|i| self.bufs[i].text.text())
    }

    /// An agent's `fs/write_text_file` on an open file (ADR 0010 decision 7): the new text
    /// goes into the buffer as one undo step, then the buffer is saved with the crash-safe
    /// save. `None` when `path` is not open; otherwise the save's status (a failed save
    /// leaves the buffer dirty with its NOT SAVED banner).
    pub fn agent_write(&mut self, path: &Path, text: &str) -> Option<Status> {
        let i = self.find(path)?;
        self.replace_text(i, text);
        self.bufs[i].dirty = true;
        Some(self.write_buffer(i))
    }

    /// Replaces buffer `i`'s text with `text` as one undo step that touches only the lines
    /// that differ (an agent's write, a formatter's output). Returns whether anything changed.
    pub fn replace_text(&mut self, i: usize, text: &str) -> bool {
        let b = &mut self.bufs[i];
        let before = b.text.text();
        if before == text {
            return false;
        }
        b.text
            .edit(crate::diff::change_set(&before, text), EditKind::Other, 0.0);
        b.edited_at = Some(Instant::now());
        b.dirty = true;
        true
    }

    /// The active buffer's selection as (path, first line, last line), 1-based, for the
    /// agent composer's selection chip (§4.26). `None` without a selection. The text itself
    /// is [`Editors::selected_text`].
    pub fn selection_lines(&self) -> Option<(&Path, usize, usize)> {
        let b = self.bufs.get(self.active?)?;
        let sel = b.text.selections().primary().range();
        if sel.is_empty() {
            return None;
        }
        let rope = b.text.rope();
        let first = rope.char_to_line(sel.start) + 1;
        // A selection ending at the start of a line does not include that line.
        let last = rope.char_to_line(sel.end.saturating_sub(1).max(sel.start)) + 1;
        Some((&b.path, first, last))
    }

    /// Requests keyboard focus for the code view on the next frame (Esc from panels).
    pub fn focus_code(&mut self) {
        if let Some(b) = self.active.and_then(|i| self.bufs.get_mut(i)) {
            b.view.request_focus();
        }
    }

    /// The tab strip (§4.9, ADR 0015), 34px: square tabs standing on a `LINE_STRONG` rule; the
    /// active one opens into the code sheet below. Returns the index of a dirty tab the user
    /// asked to close (the app shows the sheet).
    pub fn tab_strip_ui(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut close = self.close_request.take();
        let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let painter = ui.painter_at(strip);
        painter.rect_filled(strip, 0.0, theme::BG_PANEL());
        let y = strip.bottom() - 0.5;
        painter.line_segment(
            [pos2(strip.left(), y), pos2(strip.right(), y)],
            Stroke::new(1.0, theme::LINE_STRONG()),
        );

        let names: Vec<String> = self.bufs.iter().map(|b| file_name(&b.path)).collect();
        let editor_focused = self
            .active
            .is_some_and(|i| ui.memory(|m| m.has_focus(self.bufs[i].view.id())));
        let row = Rect::from_min_max(
            pos2(strip.left() + 8.0, strip.top() + 4.0),
            pos2(strip.right() - 8.0, strip.bottom()),
        );
        let mut activate = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(row));
        // A plain vertical wheel over the strip scrolls it sideways (§4.9).
        if ui.rect_contains_pointer(row) {
            ui.ctx().input_mut(|i| {
                i.smooth_scroll_delta.x += i.smooth_scroll_delta.y;
                i.smooth_scroll_delta.y = 0.0;
            });
        }
        ScrollArea::horizontal()
            .id_salt("tab_strip")
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (i, b) in self.bufs.iter_mut().enumerate() {
                        let duplicate = names.iter().filter(|n| **n == names[i]).count() > 1;
                        let active = self.active == Some(i);
                        match tab(
                            ui,
                            b,
                            self.root.as_deref(),
                            &names[i],
                            duplicate,
                            active,
                            active && editor_focused,
                        ) {
                            TabAction::None => {}
                            TabAction::Activate => activate = Some(i),
                            TabAction::Close | TabAction::Menu(TabMenu::Close) => close = Some(i),
                            TabAction::Menu(m) => self.tab_menu = Some((i, m)),
                        }
                        if active && self.shown_active != Some(i) {
                            ui.scroll_to_rect(ui.min_rect(), None);
                        }
                    }
                });
            });
        self.shown_active = self.active;
        if let Some(i) = activate {
            if self.active != Some(i) {
                self.nav_mark();
            }
            self.active = Some(i);
        }
        close.and_then(|i| self.request_close(i))
    }

    /// The banner slot (§4.10) for the active buffer: 0px or 40px. Handles Reload and
    /// discard / Keep mine / Close tab / Retry and Alt+R / Alt+K. Returns a status message
    /// when an action produced one.
    pub fn banner_ui(&mut self, ui: &mut Ui) -> Option<Status> {
        let i = self.active?;
        let fade_id = Id::unique(("banner", &self.bufs[i].path));
        let b = &self.bufs[i];
        let banner = match (&b.save_error, &b.disk) {
            (Some(e), _) => Banner::SaveFailed(e.clone()),
            (None, DiskState::Deleted) => Banner::Deleted,
            (None, DiskState::Changed) => Banner::Changed,
            (None, DiskState::InSync) => {
                // Dismissal is instant; the next banner fades in from zero.
                ui.ctx().animate_bool_with_time(fade_id, false, 0.0);
                return None;
            }
        };

        // Keyboard: Alt+R / Alt+K (§7). Enter and Space act only on a focused button.
        let (alt_r, alt_k) = ui.input_mut(|inp| {
            (
                inp.consume_key(Modifiers::ALT, Key::R),
                inp.consume_key(Modifiers::ALT, Key::K),
            )
        });
        match banner {
            Banner::Changed if alt_r => return Some(self.reload(i)),
            Banner::Changed | Banner::Deleted if alt_k => {
                self.keep_mine(i);
                return None;
            }
            _ => {}
        }

        let name = file_name(&b.path);
        let (tag, tag_colour, message, secondary, failed) = match &banner {
            Banner::SaveFailed(e) => (
                "NOT SAVED",
                theme::ERROR(),
                format!("Couldn't save {name}: {e}"),
                Some("Your edits are still here."),
                true,
            ),
            Banner::Deleted => (
                "DELETED ON DISK",
                theme::WARN(),
                format!("{name} was deleted on disk."),
                None,
                false,
            ),
            Banner::Changed => (
                "CHANGED ON DISK",
                theme::WARN(),
                format!("{name} changed on disk."),
                Some("You have unsaved edits."),
                false,
            ),
        };

        let (slot, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
        let card = Rect::from_min_max(
            pos2(slot.left() + 6.0, slot.top() + 6.0),
            pos2(slot.right() - 6.0, slot.bottom()),
        );
        let painter = ui.painter_at(slot);
        let (fill, border) = if failed {
            (theme::ERROR_WASH(), theme::ERROR_LINE())
        } else {
            (theme::BG_SURFACE(), theme::LINE_STRONG())
        };
        painter.rect_filled(card, 0.0, fill);
        painter.rect_stroke(card, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
        painter.line_segment(
            [
                pos2(card.left() + 10.0, card.top() + 0.5),
                pos2(card.right() - 10.0, card.top() + 0.5),
            ],
            Stroke::new(1.0, Color32::from_white_alpha(10)), // rim light, 4%
        );

        let opacity = ui.ctx().animate_bool_with_time_and_easing(
            fade_id,
            true,
            0.15,
            egui::emath::easing::cubic_out,
        );
        let content = Rect::from_min_max(
            pos2(card.left() + 12.0, card.top()),
            pos2(card.right() - 6.0, card.bottom()),
        );
        let mut action = None;
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(content)
                .layout(Layout::right_to_left(Align::Center)),
        );
        child.multiply_opacity(opacity);
        child.spacing_mut().item_spacing.x = 6.0;
        match banner {
            Banner::SaveFailed(_) => {
                if dismiss_button(&mut child).clicked() {
                    action = Some(BannerAction::Dismiss);
                }
                if paint::pill(&mut child, "Retry", PillKind::Primary, PillSize::Inline).clicked() {
                    action = Some(BannerAction::Retry);
                }
            }
            Banner::Deleted => {
                if paint::pill(&mut child, "Keep mine", PillKind::Primary, PillSize::Inline)
                    .clicked()
                {
                    action = Some(BannerAction::KeepMine);
                }
                if paint::pill(
                    &mut child,
                    "Close tab",
                    PillKind::Outlined,
                    PillSize::Inline,
                )
                .clicked()
                {
                    action = Some(BannerAction::CloseTab);
                }
            }
            Banner::Changed => {
                if paint::pill(&mut child, "Keep mine", PillKind::Primary, PillSize::Inline)
                    .clicked()
                {
                    action = Some(BannerAction::KeepMine);
                }
                if paint::pill(
                    &mut child,
                    "Reload and discard",
                    PillKind::Danger,
                    PillSize::Inline,
                )
                .clicked()
                {
                    action = Some(BannerAction::Reload);
                }
            }
        }
        child.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            paint::micro_label(ui, tag, tag_colour);
            ui.add_space(10.0);
            let body = theme::ui_font(theme::BODY);
            ui.add(
                Label::new(
                    RichText::new(message)
                        .font(body.clone())
                        .color(theme::TEXT_PRIMARY()),
                )
                .truncate(),
            );
            if let Some(s) = secondary {
                ui.add_space(8.0);
                ui.add(
                    Label::new(RichText::new(s).font(body).color(theme::TEXT_SECONDARY()))
                        .truncate(),
                );
            }
        });
        if opacity < 1.0 {
            ui.ctx().request_repaint();
        }

        match action? {
            // A file that changed meanwhile isn't written over: its banner shows instead.
            BannerAction::Retry => match self.check(i) {
                Check::Conflict(_) => {
                    self.bufs[i].save_error = None;
                    None
                }
                Check::Same => Some(self.save(i)),
                Check::Unchecked(e) => Some(unchecked(self.save(i), &self.bufs[i].path, &e)),
            },
            BannerAction::Dismiss => {
                self.bufs[i].save_error = None;
                None
            }
            BannerAction::KeepMine => {
                self.keep_mine(i);
                None
            }
            BannerAction::Reload => Some(self.reload(i)),
            BannerAction::CloseTab => {
                if self.request_close(i).is_some() {
                    self.close_request = Some(i);
                }
                None
            }
        }
    }

    /// `Reload and discard`: replaces the buffer from disk, as a silent reload does.
    fn reload(&mut self, i: usize) -> Status {
        let b = &mut self.bufs[i];
        let name = file_name(&b.path);
        let bytes = match std::fs::read(&b.path) {
            Ok(bytes) => bytes,
            Err(e) => return Status::error(format!("Couldn't open {name}: {e}")),
        };
        let h = hash(&bytes);
        match String::from_utf8(bytes) {
            Ok(text) => {
                b.disk_hash = h;
                b.base = Some(h);
                replace_text(b, &text);
                Status::info(format!("Reloaded {name} from disk"))
            }
            Err(_) => Status::error(format!(
                "{name} is not UTF-8 text. Atoma Code opens text files only."
            )),
        }
    }

    /// `Keep mine`: hides the banner and keeps the buffer dirty, so the next Ctrl+S
    /// overwrites (or recreates) the file without asking: the change seen is resolved. The
    /// banner returns only on a newer disk change.
    fn keep_mine(&mut self, i: usize) {
        let b = &mut self.bufs[i];
        b.base = (b.disk != DiskState::Deleted).then_some(b.disk_hash);
        b.disk = DiskState::InSync;
        b.dirty = true;
    }

    /// The code view (§4.12, ADR 0006) for the active buffer: pinned gutter, Luau code
    /// widget laying out only visible lines, current-line band, jump band, and no motion.
    /// Any edit marks the buffer dirty. Returns the caret as 1-based `(line, column)`.
    pub fn code_ui(&mut self, ui: &mut Ui) -> Option<(usize, usize)> {
        let i = self.active?;
        let b = self.bufs.get_mut(i)?;
        let before = b.text.revision();
        b.view.options = self.options;
        b.view.show(ui, &mut b.text);
        if b.text.revision() != before {
            b.dirty = true;
            b.edited_at = Some(Instant::now());
        }
        // A far click or Ctrl+Home/End: Go back returns to where the caret was.
        if let Some(from) = b.view.nav_from.take()
            && self.nav.pending.is_none()
        {
            self.nav.pending = Some(spot_in(b, from));
        }
        let b = &self.bufs[i];
        Some(code_view::caret(&b.text))
    }

    /// A second code view for the open file `path`, set up for its file type: the agent
    /// window's (ADR 0022). It keeps its own scroll and colours and shares the buffer.
    pub fn second_view(&self, path: &Path) -> CodeView {
        let id = Id::unique(("agent-code", path));
        view_with(id, path, &self.comments, self.grammars.as_deref())
    }

    /// Shows the open file `path` in `view`, a view from [`Editors::second_view`]. An edit
    /// there is an edit of the buffer, as in [`Editors::code_ui`]. `false` when the file is
    /// no longer open.
    pub fn show_in(&mut self, ui: &mut Ui, path: &Path, view: &mut CodeView) -> bool {
        let Some(b) = self.find(path).and_then(|i| self.bufs.get_mut(i)) else {
            return false;
        };
        let before = b.text.revision();
        view.options = self.options;
        view.show(ui, &mut b.text);
        if b.text.revision() != before {
            b.dirty = true;
            b.edited_at = Some(Instant::now());
        }
        true
    }
}

enum BannerAction {
    Retry,
    Dismiss,
    KeepMine,
    Reload,
    CloseTab,
}

enum TabAction {
    None,
    Activate,
    Close,
    Menu(TabMenu),
}

#[cfg(windows)]
const REVEAL: &str = "Reveal in File Explorer";
#[cfg(target_os = "macos")]
const REVEAL: &str = "Reveal in Finder";
#[cfg(all(unix, not(target_os = "macos")))]
const REVEAL: &str = "Open containing folder";

/// A tab's right-click menu (§4.32).
fn tab_menu(ui: &mut Ui, in_folder: bool) -> Option<TabMenu> {
    let mut pick = None;
    let mut item = |ui: &mut Ui, label: &str, m: TabMenu| {
        if ui.button(label).clicked() {
            pick = Some(m);
        }
    };
    item(ui, "Close", TabMenu::Close);
    item(ui, "Close others", TabMenu::CloseOthers);
    item(ui, "Close to the right", TabMenu::CloseRight);
    item(ui, "Close all", TabMenu::CloseAll);
    ui.separator();
    item(ui, "Copy path", TabMenu::CopyPath);
    if in_folder {
        item(ui, "Copy relative path", TabMenu::CopyRelativePath);
        item(ui, "Reveal in Files", TabMenu::RevealInTree);
    }
    item(ui, REVEAL, TabMenu::Reveal);
    pick
}

/// One tab pill (§4.9): label, optional parent-folder suffix, and the right slot. The
/// tooltip is the path relative to the open folder, or the full path outside it.
fn tab(
    ui: &mut Ui,
    b: &mut Buffer,
    root: Option<&Path>,
    name: &str,
    duplicate: bool,
    active: bool,
    editor_focused: bool,
) -> TabAction {
    let font = theme::ui_font(theme::BODY);
    let suffix_font = theme::ui_font(theme::CAPTION);
    let suffix = duplicate
        .then(|| b.path.parent().and_then(|p| p.file_name()))
        .flatten()
        .map(|s| s.to_string_lossy().into_owned());
    let measure = |ui: &Ui, s: &str, f: &egui::FontId| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), f.clone(), Color32::PLACEHOLDER)
            .size()
            .x
    };
    let suffix_w = suffix
        .as_deref()
        .map_or(0.0, |s| 6.0 + measure(ui, s, &suffix_font));
    // Long names are cut in the middle so the tab fits 220px.
    let max_label = 220.0 - 32.0 - suffix_w;
    let mut label = name.to_owned();
    let chars: Vec<char> = name.chars().collect();
    let mut keep = chars.len();
    while keep > 2 && measure(ui, &label, &font) > max_label {
        keep -= 1;
        let head = keep.div_ceil(2);
        let tail = keep / 2;
        label = chars[..head].iter().collect::<String>()
            + "…"
            + &chars[chars.len() - tail..].iter().collect::<String>();
    }
    let width = (measure(ui, &label, &font) + suffix_w + 32.0).clamp(88.0, 220.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    let slot = Rect::from_center_size(
        pos2(rect.right() - 6.0 - 8.0, rect.center().y),
        vec2(16.0, 16.0),
    );
    let slot_resp = ui.interact(slot, resp.id.with("close"), Sense::click());
    paint::named(&resp, egui::Role::Tab, name, true);
    paint::named(
        &slot_resp,
        egui::Role::Button,
        &format!("Close {name}"),
        true,
    );
    let hovered = resp.hovered() || slot_resp.hovered();

    let p = ui.painter();
    if active {
        // Fills over the strip's rule, so the tab opens into the code sheet.
        p.rect_filled(rect, 0.0, theme::BG_CODE());
        let side = Stroke::new(1.0, theme::LINE_STRONG());
        p.vline(rect.left() + 0.5, rect.y_range(), side);
        p.vline(rect.right() - 0.5, rect.y_range(), side);
        let top = if editor_focused {
            theme::ACCENT()
        } else {
            theme::TEXT_PRIMARY()
        };
        p.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, top));
    } else if hovered {
        p.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 0.0, theme::BG_RAISED());
    }
    let text_colour = if active {
        theme::TEXT_PRIMARY()
    } else {
        theme::TEXT_SECONDARY()
    };
    let label_w = measure(ui, &label, &font);
    p.text(
        pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &label,
        font,
        text_colour,
    );
    if let Some(s) = &suffix {
        p.text(
            pos2(rect.left() + 10.0 + label_w + 6.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            s,
            suffix_font,
            theme::TEXT_MUTED(),
        );
    }

    // The right slot: the first matching rule wins (§4.9).
    let saved = b.saved_at.map(|t| t.elapsed().as_secs_f32());
    let mut shows_x = false;
    if hovered {
        shows_x = true;
        let colour = if slot_resp.hovered() {
            p.rect_filled(slot, 0.0, theme::BG_PILL_HOVER());
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_SECONDARY()
        };
        paint::close_x(p, slot.center(), colour);
    } else if b.disk != DiskState::InSync {
        p.circle_stroke(slot.center(), 3.5, Stroke::new(1.4, theme::WARN()));
    } else if b.dirty {
        p.rect_filled(
            Rect::from_center_size(slot.center(), vec2(6.0, 6.0)),
            0.0,
            theme::TEXT_PRIMARY(),
        );
    } else if let Some(e) = saved.filter(|e| *e < 0.7) {
        let alpha = if e < 0.4 { 1.0 } else { 1.0 - (e - 0.4) / 0.3 };
        paint::check(p, slot.center(), theme::ACCENT(), alpha);
        if e < 0.4 {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32(0.4 - e));
        } else {
            ui.ctx().request_repaint();
        }
    } else if active {
        shows_x = true;
        paint::close_x(p, slot.center(), theme::TEXT_SECONDARY());
    }
    if saved.is_some_and(|e| e >= 0.7) {
        b.saved_at = None;
    }
    if shows_x && slot_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let shown = root
        .and_then(|r| b.path.strip_prefix(r).ok())
        .unwrap_or(&b.path);
    resp.clone().on_hover_text(shown.display().to_string());
    let in_folder = root.is_some_and(|r| b.path.starts_with(r));
    let mut menu = None;
    resp.context_menu(|ui| menu = tab_menu(ui, in_folder));

    if let Some(m) = menu {
        TabAction::Menu(m)
    } else if (shows_x && slot_resp.clicked()) || resp.middle_clicked() {
        TabAction::Close
    } else if resp.clicked() || slot_resp.clicked() {
        TabAction::Activate
    } else {
        TabAction::None
    }
}

/// The save-failed banner's 20px ghost × (§4.10).
fn dismiss_button(ui: &mut Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
    paint::named(&resp, egui::Role::Button, "Dismiss", true);
    let p = ui.painter();
    if resp.hovered() {
        p.circle_filled(rect.center(), 10.0, theme::BG_RAISED());
    }
    let colour = if resp.hovered() {
        theme::TEXT_PRIMARY()
    } else {
        theme::TEXT_SECONDARY()
    };
    paint::close_x(p, rect.center(), colour);
    if resp.has_focus() {
        paint::focus_ring(p, rect, 10.0);
    }
    resp
}

/// Replaces a buffer's whole text from disk as one undoable edit that holds only what
/// differs ([`CodeView::reload`]), and marks it clean and in sync. A caret at the end, with
/// the end on screen, follows a growing file into view (tail -f); otherwise the scroll
/// stays where it was.
fn replace_text(b: &mut Buffer, text: &str) {
    b.view.reload(&mut b.text, text);
    b.dirty = false;
    b.disk = DiskState::InSync;
}

/// Char `at` of `b`'s text (clamped) as a Go back place, tied to the text's revision.
fn spot_in(b: &Buffer, at: usize) -> Spot {
    let rope = b.text.rope();
    let at = at.min(rope.len_chars());
    let line = rope.char_to_line(at);
    Spot {
        path: b.path.clone(),
        line,
        col: at - rope.line_to_char(line),
        at: Some((at, b.text.revision())),
    }
}

/// Lines as people count them: a final line break does not start another line.
fn line_count(rope: &ropey::Rope) -> usize {
    let n = rope.len_lines();
    if n > 1 && rope.line(n - 1).len_chars() == 0 {
        n - 1
    } else {
        n
    }
}

/// A code view for `path`, set up for its file type.
fn view_for(
    path: &Path,
    comments: &std::collections::HashMap<String, String>,
    grammars: Option<&crate::grammar::Grammars>,
) -> CodeView {
    view_with(Id::unique(("code", path)), path, comments, grammars)
}

fn view_with(
    id: Id,
    path: &Path,
    comments: &std::collections::HashMap<String, String>,
    grammars: Option<&crate::grammar::Grammars>,
) -> CodeView {
    let mut view = CodeView::new(id);
    view.label = file_name(path);
    apply_language(&mut view, path, comments, grammars);
    view
}

/// The comment syntax AtomaCode knows by itself (§4.29), by file name or extension, for
/// files no extension describes. A file it doesn't know gets none: Ctrl+/ then changes
/// nothing and says so.
fn builtin_comments(path: &Path) -> crate::editing::Comments {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let raw = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = raw.to_ascii_lowercase();
    const C: Option<(&str, &str)> = Some(("/*", "*/"));
    const XML: Option<(&str, &str)> = Some(("<!--", "-->"));
    let (line, block): (Option<&str>, Option<(&str, &str)>) = match (name.as_str(), ext.as_str()) {
        // `.S` goes through the C preprocessor; `.s` is GNU as.
        _ if raw == "S" => (Some("//"), C),
        (
            "makefile" | "gnumakefile" | "dockerfile" | "cmakelists.txt" | ".gitignore" | ".env",
            _,
        ) => (Some("#"), None),
        (
            _,
            "mk" | "mak" | "cmake" | "r" | "pl" | "conf" | "s" | "toml" | "py" | "pyi" | "sh"
            | "yaml" | "yml" | "rb",
        ) => (Some("#"), None),
        (_, "ps1" | "psm1") => (Some("#"), Some(("<#", "#>"))),
        (_, "asm" | "nasm" | "inc" | "ini") => (Some(";"), None),
        (_, "zig") => (Some("//"), None),
        (
            _,
            "rs" | "js" | "ts" | "c" | "h" | "cpp" | "cs" | "go" | "java" | "jsonc" | "kt" | "kts"
            | "swift" | "dart" | "scala" | "php" | "groovy" | "cu" | "cc" | "cxx" | "hh" | "hpp"
            | "jsx" | "tsx" | "mjs" | "cjs" | "mts" | "cts" | "scss" | "less",
        ) => (Some("//"), C),
        (_, "ld" | "lds" | "css") => (None, C),
        (_, "html" | "htm" | "xml" | "svg" | "vue" | "md") => (None, XML),
        (_, "lua" | "luau") => (Some("--"), Some(("--[[", "]]"))),
        (_, "sql") => (Some("--"), C),
        (_, "hs" | "elm") => (Some("--"), Some(("{-", "-}"))),
        (_, "ada") => (Some("--"), None),
        _ => (None, None),
    };
    crate::editing::Comments {
        line: line.map(str::to_owned),
        block: block.map(|(o, c)| (o.to_owned(), c.to_owned())),
    }
}

/// Sets what a view takes from its file's type.
/// - The comment syntax (§4.29): an extension's language configuration, else the built-in
///   table; the language registry's line token (M12) wins over both.
/// - The lexer (ADR 0020 decision 6): `.luau` and `.lua` keep AtomaCode's own; another
///   file gets the grammar an extension gives its language; a file no grammar claims is
///   drawn plain.
fn apply_language(
    view: &mut CodeView,
    path: &Path,
    comments: &std::collections::HashMap<String, String>,
    grammars: Option<&crate::grammar::Grammars>,
) {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let luau = matches!(ext.as_str(), "luau" | "lua");
    let language = grammars.filter(|_| !luau).and_then(|g| g.language(path));
    view.comments = match language.filter(|l| l.comment.is_some() || l.block_comment.is_some()) {
        Some(l) => crate::editing::Comments {
            line: l.comment.clone(),
            block: l.block_comment.clone(),
        },
        None => builtin_comments(path),
    };
    if let Some(c) = comments.get(ext.as_str()) {
        view.comments.line = Some(c.clone());
    }
    view.indent = match ext.as_str() {
        "luau" | "lua" => crate::editing::Indent::Luau,
        "py" | "pyi" => crate::editing::Indent::Colon,
        _ => crate::editing::Indent::Brackets,
    };
    let lexer = language.and_then(|l| grammars?.lexer(l));
    view.set_lexer(match lexer {
        Some(l) => crate::code_view::Lexer::Grammar(Box::new(l)),
        None if luau => crate::code_view::Lexer::Luau,
        None => crate::code_view::Lexer::Plain,
    });
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A fresh directory under the system temp dir, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("atomacode-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            TempDir(d)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let p = self.0.join(name);
            fs::write(&p, bytes).unwrap();
            p
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn type_into(e: &mut Editors, s: &str) {
        let b = &mut e.bufs[e.active.unwrap()];
        b.text.insert(s, 0.0);
        b.dirty = true;
    }

    #[test]
    fn tabs_follow_moves_close_where_and_save_as() {
        let d = TempDir::new("moves");
        fs::create_dir(d.0.join("src")).unwrap();
        let a = d.0.join("src").join("a.luau");
        fs::write(&a, b"a\r\n").unwrap();
        let b = d.file("b.luau", b"b\n");
        let mut e = Editors::new();
        e.open(&a).unwrap();
        type_into(&mut e, "edit ");
        e.open(&b).unwrap();

        // The folder moves: the dirty tab inside follows with its unsaved text.
        let lib = d.0.join("lib");
        fs::rename(d.0.join("src"), &lib).unwrap();
        e.path_moved(&d.0.join("src"), &lib);
        assert_eq!(e.bufs[0].path, lib.join("a.luau"));
        assert!(e.bufs[0].dirty);
        assert_eq!(e.bufs[0].text.text(), "edit a\r\n");
        assert_eq!(e.bufs[1].path, b, "others stay");

        // Close all: the dirty tab stays.
        assert_eq!(e.close_where(|_, _| true), 1);
        assert_eq!(e.bufs.len(), 1);

        // Save as: the tab becomes the new file, written whole; the old one is untouched.
        let c = d.0.join("c.luau");
        e.active = Some(0);
        let s = e.save_as(&c).unwrap();
        assert!(!s.error);
        assert_eq!(e.bufs[0].path, c);
        assert!(!e.bufs[0].dirty);
        assert_eq!(fs::read(&c).unwrap(), b"edit a\r\n");
        assert_eq!(fs::read(lib.join("a.luau")).unwrap(), b"a\r\n");
        // Into a folder that doesn't exist: refused, and the tab keeps its file.
        assert!(e.save_as(&d.0.join("nope").join("x.luau")).is_err());
        assert_eq!(e.bufs[0].path, c);
    }

    #[test]
    fn comment_tokens_from_the_registry() {
        let d = TempDir::new("comments");
        let mut e = Editors::new();
        let open = d.file("a.foo", b"x\n");
        e.open(&open).unwrap();
        let line = |e: &Editors, i: usize| e.bufs[i].view.comments.line.clone();
        assert_eq!(
            line(&e, 0),
            None,
            "no syntax for a file type it doesn't know"
        );
        let map = std::collections::HashMap::from([("foo".to_owned(), "%%".to_owned())]);
        e.set_comments(map);
        assert_eq!(
            line(&e, 0).as_deref(),
            Some("%%"),
            "an open buffer follows the registry"
        );
        let later = d.file("b.foo", b"y\n");
        e.open(&later).unwrap();
        assert_eq!(line(&e, 1).as_deref(), Some("%%"));
        let rs = d.file("c.rs", b"z\n");
        e.open(&rs).unwrap();
        assert_eq!(line(&e, 2).as_deref(), Some("//"));
    }

    /// The built-in table (§4.29) matches by file name as well as extension, tells `.S`
    /// from `.s`, and gives no syntax to a file type it doesn't know.
    #[test]
    fn built_in_comment_syntax() {
        let of = |name: &str| {
            let c = builtin_comments(Path::new("dir").join(name).as_path());
            let block = c.block.map(|(o, c)| format!("{o} {c}"));
            (c.line, block)
        };
        let s = |t: &str| Some(t.to_owned());
        for (file, line, block) in [
            ("Makefile", s("#"), None),
            ("GNUmakefile", s("#"), None),
            ("x.mk", s("#"), None),
            ("Dockerfile", s("#"), None),
            ("CMakeLists.txt", s("#"), None),
            (".gitignore", s("#"), None),
            ("a.S", s("//"), s("/* */")),
            ("a.s", s("#"), None),
            ("a.asm", s(";"), None),
            ("a.ld", None, s("/* */")),
            ("a.css", None, s("/* */")),
            ("a.scss", s("//"), s("/* */")),
            ("a.html", None, s("<!-- -->")),
            ("a.kt", s("//"), s("/* */")),
            ("init.luau", s("--"), s("--[[ ]]")),
            ("q.sql", s("--"), s("/* */")),
            ("notes.txt", None, None),
            ("a.xyz", None, None),
        ] {
            assert_eq!(of(file), (line, block), "{file}");
        }
    }

    /// Ctrl+/ and Shift+Alt+A through the code view: CSS is wrapped, an unknown file type is
    /// left as it is with a note for the status bar.
    #[test]
    fn ctrl_slash_uses_the_files_syntax() {
        let d = TempDir::new("ctrl-slash");
        let mut e = Editors::new();
        e.open(&d.file("a.css", b"a { color: red; }\n")).unwrap();
        e.open(&d.file("Makefile", b"all:\n")).unwrap();
        e.open(&d.file("a.xyz", b"keep\n")).unwrap();
        let press = |e: &mut Editors, i: usize, block: bool| {
            let b = &mut e.bufs[i];
            b.view.comment(&mut b.text, block, 0.0);
            (b.text.text(), b.view.note.take())
        };
        assert_eq!(
            press(&mut e, 0, false),
            ("/* a { color: red; } */\n".to_owned(), None)
        );
        assert_eq!(press(&mut e, 1, false), ("# all:\n".to_owned(), None));
        let (text, note) = press(&mut e, 2, false);
        assert_eq!(text, "keep\n");
        assert_eq!(
            note.as_deref(),
            Some("Atoma Code doesn't know how a.xyz comments. Install its language extension.")
        );
        // Shift+Alt+A on a language with line comments only says so.
        let (text, note) = press(&mut e, 1, true);
        assert_eq!(text, "# all:\n");
        assert!(note.unwrap().contains("no block comments"));
    }

    #[test]
    fn extensions_give_files_their_grammar_and_comment_token() {
        use crate::ext::tests::{GRAMMAR, Temp, write_toy};
        let t = Temp::new("editor");
        write_toy(&t.0);
        // An extension that claims Lua and Luau files: AtomaCode's own lexer keeps them.
        let lua = t.0.join("acme.lua-1.0.0");
        fs::create_dir_all(&lua).unwrap();
        fs::write(
            lua.join("package.json"),
            r#"{ "name": "lua", "publisher": "acme", "contributes": {
                "languages": [{ "id": "lua", "extensions": [".lua", ".luau"] }],
                "grammars": [{ "language": "lua", "scopeName": "source.lua", "path": "lua.json" }] } }"#,
        )
        .unwrap();
        fs::write(
            lua.join("lua.json"),
            GRAMMAR.replace("source.toy", "source.lua"),
        )
        .unwrap();
        let (found, problems) = crate::ext::scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        let (grammars, problems) = crate::grammar::Grammars::new(&found, None);
        assert_eq!(problems, Vec::<String>::new());

        let d = TempDir::new("grammars");
        let mut e = Editors::new();
        e.open(&d.file("a.toy", b"fn\n")).unwrap();
        e.open(&d.file("b.luau", b"local x\n")).unwrap();
        let kinds =
            |e: &Editors| -> Vec<&str> { e.bufs.iter().map(|b| b.view.lexer_kind()).collect() };
        assert_eq!(kinds(&e), ["plain", "luau"], "no extension yet");
        let line = |e: &Editors, i: usize| e.bufs[i].view.comments.line.clone();
        assert_eq!(
            line(&e, 0),
            None,
            "no syntax for .toy without its extension"
        );
        e.set_grammars(Some(std::sync::Arc::new(grammars)));
        assert_eq!(
            kinds(&e),
            ["grammar", "luau"],
            "an open buffer gets its grammar; Luau keeps its own lexer"
        );
        assert_eq!(
            line(&e, 0).as_deref(),
            Some("//"),
            "from the language configuration"
        );
        assert_eq!(
            e.bufs[0].view.comments.block,
            Some(("/*".into(), "*/".into()))
        );
        assert_eq!(line(&e, 1).as_deref(), Some("--"));
        e.open(&d.file("c.toy", b"if\n")).unwrap();
        e.open(&d.file("d.lua", b"local y\n")).unwrap();
        e.open(&d.file("e.txt", b"plain\n")).unwrap();
        assert_eq!(
            kinds(&e),
            ["grammar", "luau", "grammar", "luau", "plain"],
            "buffers opened later too; a file no grammar claims is plain"
        );
        // A tab that is renamed takes the language of its new name.
        let to = d.0.join("a.txt");
        e.path_moved(&d.0.join("a.toy"), &to);
        assert_eq!(kinds(&e)[0], "plain");
        // Without the extensions, their files turn plain again.
        e.set_grammars(None);
        assert_eq!(kinds(&e), ["plain", "luau", "plain", "luau", "plain"]);
        // The registry in settings wins over the extension.
        e.set_comments(std::collections::HashMap::from([(
            "toy".to_owned(),
            "%%".to_owned(),
        )]));
        assert_eq!(line(&e, 2).as_deref(), Some("%%"));
        assert!(e.grammar_problems().is_empty());
    }

    #[test]
    fn open_errors_and_reuse() {
        let d = TempDir::new("open");
        let mut e = Editors::new();
        let bin = d.file("img.png", &[0xff, 0xfe, 0x00, 0x80]);
        assert_eq!(
            e.open(&bin).unwrap_err(),
            "img.png is not UTF-8 text. Atoma Code opens text files only."
        );
        let missing = d.0.join("gone.luau");
        assert!(
            e.open(&missing)
                .unwrap_err()
                .starts_with("Couldn't open gone.luau: ")
        );
        assert!(e.bufs.is_empty() && e.active.is_none());

        let a = d.file("a.luau", b"print(1)\r\n");
        let b = d.file("b.luau", b"x");
        e.open(&a).unwrap();
        e.open(&b).unwrap();
        e.open(&a).unwrap();
        assert_eq!(e.bufs.len(), 2, "an open file is not opened twice");
        assert_eq!(e.active_path(), Some(a.as_path()));
    }

    #[test]
    fn save_writes_exact_bytes_and_reports() {
        let d = TempDir::new("save");
        let p = d.file("m.luau", b"local a = 1\r\nreturn a");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        assert_eq!(
            e.save_active(),
            None,
            "Ctrl+S on a clean buffer does nothing"
        );
        type_into(&mut e, "--");
        assert!(e.is_dirty(&p) && e.any_dirty());
        assert_eq!(e.dirty_names(), ["m.luau"]);
        let s = e.save_active().unwrap().unwrap();
        assert_eq!(s, Status::info("Saved m.luau".into()));
        assert_eq!(fs::read(&p).unwrap(), b"--local a = 1\r\nreturn a");
        assert!(!e.any_dirty());
        // The watcher seeing our own save changes nothing.
        assert!(e.on_disk_changed(std::slice::from_ref(&p)).is_empty());
        assert_eq!(e.bufs[0].disk, DiskState::InSync);
    }

    /// Save tidies what the settings name (ADR 0023), as one undo step; auto-save doesn't.
    #[test]
    fn save_tidies_and_auto_save_leaves_the_text_alone() {
        let d = TempDir::new("tidy");
        let p = d.file("m.luau", b"local a = 1  \r\nreturn a");
        let mut e = Editors::new();
        e.tidy = (true, true);
        e.open(&p).unwrap();
        type_into(&mut e, "--");
        // Auto-save writes the text as it is.
        e.auto_save(Duration::ZERO);
        assert_eq!(fs::read(&p).unwrap(), b"--local a = 1  \r\nreturn a");
        type_into(&mut e, "-");
        e.save_active().unwrap().unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"---local a = 1\r\nreturn a\r\n");
        assert!(!e.any_dirty());
        // One undo gives the untidied text back.
        let _ = e.bufs[0].text.undo();
        assert_eq!(e.text_of(&p).unwrap(), "---local a = 1  \r\nreturn a");
        // Save all tidies too.
        e.bufs[0].dirty = true;
        assert_eq!(e.save_all(&[]).saved, 1);
        assert_eq!(fs::read(&p).unwrap(), b"---local a = 1\r\nreturn a\r\n");
    }

    #[test]
    fn agent_writes_are_one_undo_step_and_saved() {
        let d = TempDir::new("agent");
        let p = d.file("m.luau", b"local a = 1\r\nreturn a\r\n");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        type_into(&mut e, "--");
        // The agent read the unsaved text and writes its version of it.
        let read = e.text_of(&p).unwrap();
        assert!(read.starts_with("--"));
        let new = "-- edited\r\nlocal a = 2\r\nreturn a\r\n";
        let s = e.agent_write(&p, new).unwrap();
        assert!(!s.error, "{}", s.text);
        assert_eq!(fs::read(&p).unwrap(), new.as_bytes());
        assert!(!e.is_dirty(&p));
        // One Ctrl+Z gives back the text from before the agent's write.
        let _ = e.bufs[0].text.undo();
        assert_eq!(e.text_of(&p).unwrap(), read);
        // A file that isn't open is left to the caller.
        assert!(e.agent_write(&d.0.join("other.luau"), "x").is_none());
        assert!(e.text_of(&d.0.join("other.luau")).is_none());
    }

    #[test]
    fn selection_lines_are_one_based_and_inclusive() {
        let d = TempDir::new("sel");
        let p = d.file("s.luau", b"a\nbb\ncc\nd\n");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        assert!(e.selection_lines().is_none());
        // From line 2 to the start of line 4: lines 2-3.
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection { anchor: 2, head: 8 }));
        assert_eq!(e.selection_lines(), Some((p.as_path(), 2, 3)));
        assert_eq!(e.selected_text().as_deref(), Some("bb\ncc\n"));
    }

    #[test]
    fn ctrl_tab_goes_by_most_recent_use() {
        let d = TempDir::new("mru");
        let (a, b, c) = (
            d.file("a.luau", b"a"),
            d.file("b.luau", b"b"),
            d.file("c.luau", b"c"),
        );
        let mut e = Editors::new();
        for p in [&a, &b, &c] {
            e.open(p).unwrap();
            e.track_mru(false);
        }
        let active = |e: &Editors| e.bufs[e.active.unwrap()].path.clone();
        // c is the most recent; Ctrl+Tab with Ctrl held goes to b, then a.
        e.mru_switch(false);
        assert_eq!(active(&e), b);
        e.track_mru(true);
        e.mru_switch(false);
        assert_eq!(active(&e), a);
        // Letting go of Ctrl makes a the most recent: one Ctrl+Tab goes back to c.
        e.track_mru(false);
        e.mru_switch(false);
        assert_eq!(active(&e), c);
        e.track_mru(false);
        // Ctrl+Shift+Tab steps the other way: to the least recent.
        e.mru_switch(true);
        assert_eq!(active(&e), b);
    }

    #[test]
    fn failed_save_keeps_edits_and_retries() {
        let d = TempDir::new("fail");
        let p = d.file("f.luau", b"x");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        type_into(&mut e, "y");
        // Make the path a directory so the write fails.
        fs::remove_file(&p).unwrap();
        fs::create_dir(&p).unwrap();
        let s = e.save_active().unwrap().unwrap();
        assert!(
            s.error && s.text.starts_with("Couldn't save f.luau: "),
            "{s:?}"
        );
        assert!(e.bufs[0].dirty && e.bufs[0].save_error.is_some());
        assert_eq!(e.save_all(&[]).failed.len(), 1);
        fs::remove_dir(&p).unwrap();
        assert_eq!(e.save(0), Status::info("Saved f.luau".into()));
        assert!(e.bufs[0].save_error.is_none());
        assert_eq!(fs::read(&p).unwrap(), b"yx");
    }

    #[test]
    fn disk_changes_reload_mark_or_delete() {
        let d = TempDir::new("disk");
        let p = d.file("s.luau", b"a\nb\nc\nd\n");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(6))); // line 3
        // Clean buffer: silent reload, caret line kept and clamped.
        fs::write(&p, b"1\n2\n").unwrap();
        let s = e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(s, [Status::info("Reloaded s.luau from disk".into())]);
        assert_eq!(e.bufs[0].text.text(), "1\n2\n");
        assert_eq!(code_view::caret(&e.bufs[0].text), (3, 1));
        assert!(!e.bufs[0].dirty);
        // Dirty buffer: Changed, and Keep mine holds until a newer change.
        type_into(&mut e, "z");
        fs::write(&p, b"other").unwrap();
        assert!(e.on_disk_changed(std::slice::from_ref(&p)).is_empty());
        assert_eq!(e.bufs[0].disk, DiskState::Changed);
        e.keep_mine(0);
        e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(
            e.bufs[0].disk,
            DiskState::InSync,
            "same bytes: no new banner"
        );
        fs::write(&p, b"newer").unwrap();
        e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(e.bufs[0].disk, DiskState::Changed);
        assert_eq!(
            e.reload(0),
            Status::info("Reloaded s.luau from disk".into())
        );
        assert_eq!(e.bufs[0].text.text(), "newer");
        assert!(!e.bufs[0].dirty);
        // Deleted, then Keep mine: Ctrl+S recreates it.
        fs::remove_file(&p).unwrap();
        e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(e.bufs[0].disk, DiskState::Deleted);
        e.keep_mine(0);
        assert!(matches!(e.save_active(), Some(Ok(s)) if !s.error));
        assert_eq!(fs::read(&p).unwrap(), b"newer");
    }

    /// A save reads the file first (ADR 0007 decision 5, amended 2026-11-16): a change since
    /// the text's base, reported or not, stops it, and nothing is written, not even the
    /// tidying. Keep mine or Overwrite resolves it.
    #[test]
    fn a_save_never_writes_over_a_change_on_disk() {
        let d = TempDir::new("conflict");
        let p = d.file("c.luau", b"one  \r\n");
        let mut e = Editors::new();
        e.tidy = (true, true);
        e.open(&p).unwrap();
        type_into(&mut e, "mine ");
        let revision = e.bufs[0].text.revision();
        // Another program rewrites it, and the watcher says nothing (an overflow).
        fs::write(&p, b"theirs\r\n").unwrap();
        let conflict = Conflict {
            path: p.clone(),
            deleted: false,
        };
        assert_eq!(e.active_conflict(), Some(conflict.clone()));
        assert_eq!(e.save_active(), Some(Err(conflict.clone())));
        assert_eq!(fs::read(&p).unwrap(), b"theirs\r\n", "their bytes stay");
        assert_eq!(
            e.bufs[0].text.revision(),
            revision,
            "no tidying, no undo step"
        );
        assert!(e.bufs[0].dirty);
        assert_eq!(e.bufs[0].disk, DiskState::Changed, "the banner shows it");
        // The watcher reporting it changes nothing: still refused.
        e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(e.save_active(), Some(Err(conflict)));
        // Keep mine counts as resolved: the next Ctrl+S writes without asking.
        e.keep_mine(0);
        assert!(matches!(e.save_active(), Some(Ok(s)) if !s.error));
        assert_eq!(fs::read(&p).unwrap(), b"mine one\r\n");
        // Its own save is no change; another save writes again.
        assert!(e.on_disk_changed(std::slice::from_ref(&p)).is_empty());
        type_into(&mut e, "x");
        assert!(matches!(e.save_active(), Some(Ok(_))));
        // A file that now holds exactly the text is no conflict.
        type_into(&mut e, "y");
        fs::write(&p, e.bufs[0].text.text()).unwrap();
        assert!(matches!(e.save_active(), Some(Ok(_))));
        // Deleted on disk: refused; Overwrite (`resolve`) recreates it.
        type_into(&mut e, "z");
        fs::remove_file(&p).unwrap();
        let gone = Conflict {
            path: p.clone(),
            deleted: true,
        };
        assert_eq!(e.save_active(), Some(Err(gone)));
        assert!(!p.exists());
        assert_eq!(e.bufs[0].disk, DiskState::Deleted);
        e.resolve(&p);
        assert!(matches!(e.save_active(), Some(Ok(_))));
        assert_eq!(fs::read(&p).unwrap(), e.text_of(&p).unwrap().as_bytes());
        // Reload and discard from the sheet takes the disk's text.
        type_into(&mut e, "w");
        fs::write(&p, b"new\n").unwrap();
        assert!(matches!(e.save_active(), Some(Err(_))));
        let (disk, text) = e.disk_and_text(&p).unwrap();
        assert_eq!((disk, text), ("new\n".into(), e.text_of(&p).unwrap()));
        e.reload_path(&p).unwrap();
        assert_eq!(
            (e.bufs[0].dirty, e.bufs[0].text.text()),
            (false, "new\n".into())
        );
    }

    /// Auto-save never asks: it leaves a file that changed unreported alone, and shows the
    /// banner for it.
    #[test]
    fn auto_save_skips_an_unreported_change_and_shows_it() {
        let d = TempDir::new("auto-conflict");
        let p = d.file("a.luau", b"a");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        type_into(&mut e, "x");
        fs::write(&p, b"theirs").unwrap();
        let (said, _) = e.auto_save(Duration::ZERO);
        assert_eq!(said, None);
        assert_eq!(fs::read(&p).unwrap(), b"theirs");
        assert_eq!(e.bufs[0].disk, DiskState::Changed);
        assert!(e.bufs[0].dirty);
    }

    /// Save all checks every file first: one conflict and nothing is written; `skip` saves
    /// the others (the sheet's Save the others).
    #[test]
    fn save_all_writes_nothing_while_a_file_conflicts() {
        let d = TempDir::new("save-all-conflict");
        let a = d.file("a.luau", b"a");
        let b = d.file("b.luau", b"b");
        let mut e = Editors::new();
        for p in [&a, &b] {
            e.open(p).unwrap();
            type_into(&mut e, "x");
        }
        fs::write(&b, b"theirs").unwrap();
        let r = e.save_all(&[]);
        assert_eq!(
            r.conflicts,
            [Conflict {
                path: b.clone(),
                deleted: false
            }]
        );
        assert_eq!(r.saved, 0);
        assert_eq!(fs::read(&a).unwrap(), b"a", "not even the others");
        let r = e.save_all(std::slice::from_ref(&b));
        assert_eq!((r.saved, r.conflicts.len()), (1, 0));
        assert_eq!(fs::read(&a).unwrap(), b"xa");
        assert_eq!(fs::read(&b).unwrap(), b"theirs");
        assert!(e.bufs[1].dirty);
        // Overwrite all: resolved, then saved.
        e.resolve(&b);
        assert_eq!(e.save_all(&[]).saved, 1);
        assert_eq!(fs::read(&b).unwrap(), b"xb");
    }

    /// Hot exit keeps a conflict: unsaved text restored onto a file that changed meanwhile
    /// still refuses to save over it.
    #[test]
    fn a_restored_tab_still_conflicts_with_a_changed_file() {
        let d = TempDir::new("restore-conflict");
        let p = d.file("r.luau", b"v1\n");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        type_into(&mut e, "mine ");
        fs::write(&p, b"v2\n").unwrap();
        e.on_disk_changed(std::slice::from_ref(&p));
        let tabs = e.snapshot();
        assert!(tabs[0].disk_changed);
        let mut r = Editors::new();
        r.restore(&tabs[0]).unwrap();
        assert_eq!(r.bufs[0].disk, DiskState::Changed);
        assert!(matches!(r.save_active(), Some(Err(_))));
        assert_eq!(fs::read(&p).unwrap(), b"v2\n");
    }

    #[test]
    fn a_growing_file_keeps_carets_and_the_end_caret_follows() {
        let d = TempDir::new("grow");
        let p = d.file("serial.log", b"boot\nok\n");
        let mut e = Editors::new();
        e.open(&p).unwrap();
        let end = e.bufs[0].text.rope().len_chars();
        e.bufs[0].text.set_selections(Selections::new(
            vec![Selection::caret(2), Selection::caret(end)],
            1,
        ));
        fs::write(&p, b"boot\nok\nmore\n").unwrap();
        e.on_disk_changed(std::slice::from_ref(&p));
        let carets: Vec<usize> = e.bufs[0].text.selections().iter().map(|s| s.head).collect();
        assert_eq!(carets, [2, 13], "the end caret follows the append");
        assert!(!e.bufs[0].dirty);
        // A dirty buffer is never reloaded silently.
        type_into(&mut e, "z");
        fs::write(&p, b"boot\nok\nmore\nagain\n").unwrap();
        e.on_disk_changed(std::slice::from_ref(&p));
        assert_eq!(e.bufs[0].disk, DiskState::Changed);
        assert!(!e.bufs[0].text.text().contains("again"));
    }

    #[test]
    fn close_cycle_and_active() {
        let d = TempDir::new("tabs");
        let mut e = Editors::new();
        let paths: Vec<PathBuf> = ["a", "b", "c"].iter().map(|n| d.file(n, b"")).collect();
        for p in &paths {
            e.open(p).unwrap();
        }
        assert_eq!(e.active, Some(2));
        e.cycle(1);
        assert_eq!(e.active, Some(0), "wraps forward");
        e.cycle(-1);
        assert_eq!(e.active, Some(2), "wraps back");
        e.active = Some(1);
        type_into(&mut e, "x");
        assert_eq!(e.request_close(1), Some(1), "a dirty tab asks first");
        assert_eq!(e.bufs.len(), 3);
        assert_eq!(e.request_close(0), None);
        assert_eq!((e.bufs.len(), e.active), (2, Some(0)), "active shifts down");
        e.close(0);
        assert_eq!(e.active, Some(0));
        e.close(0);
        assert_eq!(e.active, None);
    }

    #[test]
    fn jump_opens_and_clamps() {
        let d = TempDir::new("jump");
        let p = d.file("j.luau", b"one\ntwo\nthree\n");
        let mut e = Editors::new();
        assert_eq!(e.jump_to(&p, 2, 1), Ok(None));
        assert_eq!(code_view::caret(&e.bufs[0].text), (2, 1));
        let s = e.jump_to(&p, 40, 1).unwrap().unwrap();
        assert_eq!(
            s.text,
            "Line 40 is past the end of j.luau (3 lines). Jumped to the last line."
        );
        assert_eq!(code_view::caret(&e.bufs[0].text), (3, 1));
        assert!(e.jump_to(&d.0.join("nope.luau"), 1, 1).is_err());
    }

    /// Hot exit: unsaved text survives a quit (or a crash after the last session write)
    /// byte for byte, and the disk state on restore is reported.
    #[test]
    fn restore_brings_back_exact_unsaved_text_and_disk_state() {
        let d = TempDir::new("restore");
        let same = d.file("same.luau", b"keep\r\n");
        let changed = d.file("changed.luau", b"v1\n");
        let gone = d.file("gone.luau", b"bye\n");
        let clean = d.file("clean.luau", b"a\nb\nc\n");
        let mut e = Editors::new();
        for p in [&same, &changed, &gone] {
            e.open(p).unwrap();
            type_into(&mut e, "-- ünï\r\n");
        }
        e.open(&clean).unwrap();
        e.bufs[3]
            .text
            .set_selections(Selections::single(Selection::caret(4)));
        let tabs = e.snapshot();
        let state = d.0.join("state");
        let s = crate::session::Session {
            folder: d.0.clone(),
            tabs,
            active: Some(3),
            ..Default::default()
        };
        crate::session::save(&state, &s).unwrap();
        drop(e); // the quit, or a crash
        fs::write(&changed, b"v2\n").unwrap();
        fs::remove_file(&gone).unwrap();

        let s = crate::session::load(&state, &d.0).unwrap();
        let mut r = Editors::new();
        for t in &s.tabs {
            r.restore(t).unwrap();
        }
        let texts: Vec<String> = r.bufs.iter().map(|b| b.text.text()).collect();
        assert_eq!(
            texts,
            [
                "-- ünï\r\nkeep\r\n",
                "-- ünï\r\nv1\n",
                "-- ünï\r\nbye\n",
                "a\nb\nc\n"
            ]
        );
        let states: Vec<(bool, DiskState)> =
            r.bufs.iter().map(|b| (b.dirty, b.disk.clone())).collect();
        assert_eq!(
            states,
            [
                (true, DiskState::InSync),
                (true, DiskState::Changed),
                (true, DiskState::Deleted),
                (false, DiskState::InSync)
            ]
        );
        assert_eq!(code_view::caret(&r.bufs[3].text), (3, 1));
        // Saving a restored buffer writes exactly the restored text.
        r.active = Some(0);
        assert!(matches!(r.save_active(), Some(Ok(s)) if !s.error));
        assert_eq!(fs::read(&same).unwrap(), "-- ünï\r\nkeep\r\n".as_bytes());
        // A session tab whose file now holds that exact text comes back clean.
        let mut again = Editors::new();
        again.restore(&s.tabs[0]).unwrap();
        assert!(!again.bufs[0].dirty);
    }

    /// Closed folds come back with their tab (§4.29), but not onto a file that changed
    /// while AtomaCode was closed.
    #[test]
    fn restore_brings_back_folds() {
        let d = TempDir::new("folds");
        let text = b"if a then\n\tone()\nend\nlast()\n";
        let kept = d.file("kept.luau", text);
        let changed = d.file("changed.luau", text);
        let mut e = Editors::new();
        for p in [&kept, &changed] {
            e.open(p).unwrap();
            let b = e.bufs.last_mut().unwrap();
            b.view.fold_all(&mut b.text);
        }
        let tabs = e.snapshot();
        assert_eq!(tabs[0].folds, [(0, 1)]);
        fs::write(&changed, b"other\n\ttext\nhere\n").unwrap();
        let mut r = Editors::new();
        for t in &tabs {
            r.restore(t).unwrap();
        }
        assert!(r.bufs[0].view.folds.is_folded_header(0));
        assert!(r.bufs[1].view.folds.is_empty(), "the text is another");
        // Opening a fold is a change the session writer sees.
        let before = e.fingerprint();
        let b = &mut e.bufs[0];
        b.view.unfold_all(&b.text);
        assert_ne!(e.fingerprint(), before);
    }

    #[test]
    fn auto_save_waits_for_idle_and_skips_conflicts() {
        let d = TempDir::new("autosave");
        let a = d.file("a.luau", b"a");
        let b = d.file("b.luau", b"b");
        let mut e = Editors::new();
        e.open(&a).unwrap();
        e.open(&b).unwrap();
        for i in 0..2 {
            e.active = Some(i);
            type_into(&mut e, "x");
            e.bufs[i].edited_at = Some(Instant::now());
        }
        e.bufs[1].disk = DiskState::Changed;
        let (failed, next) = e.auto_save(Duration::from_secs(60));
        assert!(failed.is_none() && next.is_some_and(|n| n <= Duration::from_secs(60)));
        assert!(e.bufs[0].dirty, "not idle long enough");
        e.bufs[0].edited_at = Some(Instant::now() - Duration::from_secs(61));
        e.auto_save(Duration::from_secs(60));
        assert!(!e.bufs[0].dirty);
        assert_eq!(fs::read(&a).unwrap(), b"xa");
        e.auto_save(Duration::ZERO);
        assert!(
            e.bufs[1].dirty,
            "a buffer in conflict with disk is never auto-saved"
        );
        assert_eq!(fs::read(&b).unwrap(), b"b");
    }

    /// A file of `n` lines, `line 1` to `line n`.
    fn numbered(n: usize) -> Vec<u8> {
        (1..=n)
            .map(|i| format!("line {i}\n"))
            .collect::<String>()
            .into_bytes()
    }

    /// The app's jump: the mark, the jump, the frame's end (§7).
    fn jump(e: &mut Editors, p: &Path, line: usize) {
        e.nav_mark();
        e.jump_to(p, line, 1).unwrap();
        e.nav_settle();
    }

    /// Where the caret is: the file's name and the 1-based line.
    fn at(e: &Editors) -> (String, usize) {
        let b = &e.bufs[e.active.unwrap()];
        (file_name(&b.path), code_view::caret(&b.text).0)
    }

    /// Go back and Go forward (§7, user study item edit-02): a jump leaves a place, back and
    /// forward walk them, a new jump after going back drops the forward ones, a jump to
    /// the same line leaves none, and places on one line merge.
    #[test]
    fn go_back_and_forward_walk_the_jumps() {
        let d = TempDir::new("nav");
        let a = d.file("a.luau", &numbered(100));
        let b = d.file("b.luau", &numbered(100));
        let mut e = Editors::new();
        assert_eq!(e.nav_go(true), (false, None), "nothing to go back to");
        jump(&mut e, &a, 10);
        jump(&mut e, &b, 20);
        jump(&mut e, &a, 30);
        assert_eq!(e.nav_go(true), (true, None));
        assert_eq!(at(&e), ("b.luau".into(), 20));
        assert!(e.nav_go(true).0);
        assert_eq!(at(&e), ("a.luau".into(), 10));
        assert_eq!(
            e.nav_go(true),
            (false, None),
            "the first jump came from nowhere"
        );
        assert!(e.nav_go(false).0);
        assert_eq!(at(&e), ("b.luau".into(), 20));
        assert!(e.nav_go(false).0);
        assert_eq!(at(&e), ("a.luau".into(), 30));
        assert!(!e.nav_go(false).0, "the newest place");
        // Back to b:20, then a new jump: a:30 is no longer forward.
        e.nav_go(true);
        jump(&mut e, &a, 50);
        assert!(!e.nav_go(false).0);
        assert!(e.nav_go(true).0);
        assert_eq!(at(&e), ("b.luau".into(), 20));
        // A jump to the line the caret is on leaves no place.
        let (back, _) = e.nav_places();
        jump(&mut e, &b, 20);
        assert_eq!(e.nav_places().0, back);
        // Two places on one line in a row (the arrow keys took the caret back there): one.
        jump(&mut e, &b, 70);
        let doc = &mut e.bufs[e.active.unwrap()].text;
        let col3 = doc.rope().line_to_char(19) + 3;
        doc.set_selections(Selections::single(Selection::caret(col3)));
        jump(&mut e, &b, 80);
        let (back, forward) = e.nav_places();
        let lines: Vec<usize> = back.iter().map(|p| p.line).collect();
        assert_eq!(lines, [9, 19], "a:10 and b:20, once");
        assert_eq!(back[1].col, 3, "the newer place on the line");
        assert!(forward.is_empty());
    }

    /// The places are capped at 50, the oldest going first; a click far away and
    /// Ctrl+Tab count as jumps; a debugger stop doesn't.
    #[test]
    fn go_back_keeps_fifty_places() {
        let d = TempDir::new("nav-cap");
        let a = d.file("a.luau", &numbered(200));
        let mut e = Editors::new();
        e.open(&a).unwrap();
        for i in 0..60 {
            jump(&mut e, &a, 1 + i * 3);
        }
        let (back, _) = e.nav_places();
        assert_eq!(back.len(), NAV_CAP);
        // 59 places, from 0-based line 0 in steps of 3: the first 9 went.
        assert_eq!(back[0].line, 9 * 3);
        // A mark forgotten before the frame ends leaves nothing.
        e.nav_mark();
        e.jump_to(&a, 190, 1).unwrap();
        e.nav_cancel();
        e.nav_settle();
        assert_eq!(e.nav_places().0, back);
    }

    /// A place follows edits above it while its tab is open; a closed tab's file opens
    /// again at the place's line; a deleted file's place is skipped without a word, and one
    /// that no longer opens as text with a status.
    #[test]
    fn go_back_follows_edits_and_reopens_closed_files() {
        let d = TempDir::new("nav-edit");
        let a = d.file("a.luau", &numbered(100));
        let b = d.file("b.luau", &numbered(100));
        let gone = d.file("gone.luau", &numbered(100));
        let bin = d.file("bin.luau", &numbered(100));
        let mut e = Editors::new();
        jump(&mut e, &a, 40);
        jump(&mut e, &b, 1);
        // Three lines typed at the top of a.luau: its place moves down with its text.
        let i = e.find(&a).unwrap();
        let doc = &mut e.bufs[i].text;
        let cs = ChangeSet::replace(doc.rope().len_chars(), [(0..0, "x\ny\nz\n")]).unwrap();
        doc.edit(cs, EditKind::Other, 0.0);
        assert!(e.nav_go(true).0);
        assert_eq!(
            at(&e),
            ("a.luau".into(), 43),
            "line 40's text is line 43 now"
        );
        e.nav_go(false);
        // a.luau closes: Go back opens it again, at the line it was at when it closed.
        let i = e.find(&a).unwrap();
        e.close(i);
        assert!(e.nav_go(true).0);
        assert_eq!(at(&e), ("a.luau".into(), 43));
        // A place in a deleted file, then one in a file that is no longer text.
        e.nav_go(false);
        jump(&mut e, &gone, 5);
        jump(&mut e, &bin, 7);
        jump(&mut e, &b, 90);
        for p in [&gone, &bin] {
            let i = e.find(p).unwrap();
            e.close(i);
        }
        fs::remove_file(&gone).unwrap();
        fs::write(&bin, [0xff, 0xfe, 0x00]).unwrap();
        let (moved, status) = e.nav_go(true);
        assert!(moved);
        assert_eq!(
            at(&e),
            ("b.luau".into(), 1),
            "both skipped, to the place before"
        );
        let s = status.expect("the unreadable file is named");
        assert!(s.error);
        assert!(
            s.text.starts_with("Skipped a place in bin.luau."),
            "{}",
            s.text
        );
        assert!(e.find(&gone).is_none() && e.find(&bin).is_none());
    }

    /// The session keeps the places as lines and columns, and gives them back.
    #[test]
    fn go_back_places_round_trip_through_the_session() {
        let d = TempDir::new("nav-session");
        let a = d.file("a.luau", &numbered(100));
        let b = d.file("b.luau", &numbered(100));
        let mut e = Editors::new();
        jump(&mut e, &a, 12);
        jump(&mut e, &b, 34);
        jump(&mut e, &a, 56);
        e.nav_go(true);
        let state = d.0.join("state");
        let (back, forward) = e.nav_places();
        let s = crate::session::Session {
            folder: d.0.clone(),
            tabs: e.snapshot(),
            active: e.active,
            back,
            forward,
            ..Default::default()
        };
        crate::session::save(&state, &s).unwrap();
        let s = crate::session::load(&state, &d.0).unwrap();
        let mut r = Editors::new();
        for t in &s.tabs {
            r.restore(t).unwrap();
        }
        r.active = s.active;
        r.set_nav_places(s.back, s.forward);
        assert_eq!(at(&r), ("b.luau".into(), 34));
        assert!(r.nav_go(true).0);
        assert_eq!(at(&r), ("a.luau".into(), 12));
        r.nav_go(false);
        assert!(r.nav_go(false).0);
        assert_eq!(at(&r), ("a.luau".into(), 56));
    }

    /// A click more than ten lines away and Ctrl+End leave a place, the main view's only;
    /// PageDown and a near click don't (§7).
    #[test]
    fn far_clicks_and_ctrl_end_leave_a_place() {
        let d = TempDir::new("nav-view");
        let a = d.file("a.luau", &numbered(300));
        let mut e = Editors::new();
        e.open(&a).unwrap();
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let frame = |e: &mut Editors, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                e.code_ui(ui);
            });
            out.textures_delta.clear();
            e.nav_settle();
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        e.focus_code();
        frame(&mut e, vec![]);
        frame(&mut e, vec![]);
        let ctrl = Modifiers::CTRL.plus(Modifiers::COMMAND);
        frame(&mut e, vec![key(Key::PageDown, Modifiers::NONE)]);
        assert!(at(&e).1 > 11, "a page down: {:?}", at(&e));
        assert!(e.nav_places().0.is_empty(), "PageDown is no jump");
        frame(&mut e, vec![key(Key::End, ctrl)]);
        assert_eq!(at(&e).1, 301);
        let (back, _) = e.nav_places();
        assert_eq!(back.len(), 1);
        assert!(back[0].line > 10);
        // A click near the top of the view, which shows the end: within ten lines.
        let click = |pos| {
            [true, false].map(|pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            })
        };
        let pos = pos2(300.0, 480.0);
        frame(&mut e, vec![egui::Event::PointerMoved(pos)]);
        frame(&mut e, click(pos).to_vec());
        assert!(at(&e).1 > 290, "{:?}", at(&e));
        assert_eq!(e.nav_places().0.len(), 1, "a near click is no jump");
        frame(&mut e, vec![key(Key::Home, ctrl)]);
        assert_eq!(at(&e).1, 1);
        assert_eq!(e.nav_places().0.len(), 2);
        // Back from line 1 goes to the end, where Ctrl+Home left from.
        assert!(e.nav_go(true).0);
        assert!(at(&e).1 > 290);
    }

    /// Alt+Left is Go back on Windows and Linux (§7): the keymap takes it before the code
    /// view, so it no longer moves by word. Ctrl+Left still does, and Shift+Alt+Left still
    /// selects by word.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn alt_left_is_go_back_and_ctrl_left_moves_by_word() {
        use crate::commands::{Command, Keymap, When};
        let d = TempDir::new("nav-keys");
        let a = d.file("a.luau", b"local alpha = beta\n");
        let mut e = Editors::new();
        e.open(&a).unwrap();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(18)));
        let mut keymap = Keymap::default();
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut frame = |e: &mut Editors, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
                events,
                focused: true,
                ..Default::default()
            };
            let mut ran = Ok(None);
            let mut out = ctx.run_ui(input, |ui| {
                ran = keymap.dispatch(ui.ctx(), When::Editor);
                e.code_ui(ui);
            });
            out.textures_delta.clear();
            ran
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let sel = |e: &Editors| e.bufs[0].text.selections().primary();
        e.focus_code();
        frame(&mut e, vec![]).unwrap();
        frame(&mut e, vec![]).unwrap();
        // Ctrl as Windows reports it: the command key too.
        let ctrl = Modifiers::CTRL.plus(Modifiers::COMMAND);
        let alt = Modifiers::ALT;
        let back = frame(&mut e, vec![key(Key::ArrowLeft, alt)]);
        assert_eq!(back, Ok(Some(Command::NavigateBack)));
        assert_eq!(sel(&e).head, 18, "the caret didn't move by word");
        let ran = frame(&mut e, vec![key(Key::ArrowLeft, ctrl)]);
        assert_eq!(ran, Ok(None));
        assert_eq!(sel(&e).head, 14, "Ctrl+Left: to the start of `beta`");
        let ran = frame(
            &mut e,
            vec![key(Key::ArrowLeft, alt.plus(Modifiers::SHIFT))],
        );
        assert_eq!(ran, Ok(None), "Shift+Alt+Left is not Go back");
        assert_eq!(sel(&e).anchor, 14);
        assert!(sel(&e).head < 14, "it selects a word to the left");
    }

    /// Runs the tab strip, banner and code view headless in every banner state.
    #[test]
    fn ui_renders_every_state() {
        let d = TempDir::new("ui");
        let mut e = Editors::new();
        for name in ["init.luau", "init2.luau"] {
            e.open(&d.file(name, b"local x = 1\n")).unwrap();
        }
        fs::create_dir(d.0.join("sub")).unwrap();
        e.open(&d.file("sub/init.luau", b"return {}\n")).unwrap();
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let frame = |e: &mut Editors, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                e.tab_strip_ui(ui);
                e.banner_ui(ui);
                e.code_ui(ui);
            });
            out.textures_delta.clear();
        };
        let alt_k = egui::Event::Key {
            key: Key::K,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::ALT,
        };
        frame(&mut e, vec![]);
        e.bufs[2].disk = DiskState::Changed;
        frame(&mut e, vec![]);
        frame(&mut e, vec![alt_k]);
        assert_eq!(e.bufs[2].disk, DiskState::InSync, "Alt+K keeps mine");
        assert!(e.bufs[2].dirty);
        e.bufs[2].disk = DiskState::Deleted;
        frame(&mut e, vec![]);
        e.bufs[2].save_error = Some("Access is denied.".into());
        frame(&mut e, vec![]);
        e.bufs[2].saved_at = Some(Instant::now());
        frame(&mut e, vec![]);
    }
}
