//! The Files tab tree (docs/ATOMACODE_DESIGN.md §4.7) and the folder watcher, plus the
//! tree rows and keyboard handling the Instances tab shares (§4.8).

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Color32, CursorIcon, EventFilter, Id, Key, Modifiers, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, pos2, vec2,
};
use notify::{EventKind, RecursiveMode, Watcher as _};

use crate::paint::{self, ClassGlyph, FileGlyph, Icon};
use crate::theme;

/// Watches the open folder recursively (`notify`) on its own thread.
pub struct Watcher {
    _watcher: notify::RecommendedWatcher,
    rx: Receiver<PathBuf>,
}

impl Watcher {
    /// Starts watching `root`. Each batch of events calls `ctx.request_repaint_after(50 ms)`
    /// (never a continuous repaint).
    pub fn start(root: &Path, ctx: egui::Context) -> Result<Self, String> {
        let (tx, rx) = channel();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            for p in ev.paths {
                let _ = tx.send(p);
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        })
        .map_err(|e| e.to_string())?;
        watcher
            .watch(root, RecursiveMode::Recursive)
            .map_err(|e| e.to_string())?;
        Ok(Watcher {
            _watcher: watcher,
            rx,
        })
    }

    /// Paths created, modified, removed or renamed (both names) since the last call,
    /// deduplicated. Never blocks.
    pub fn drain(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = self.rx.try_iter().collect();
        paths.sort();
        paths.dedup();
        paths
    }
}

// ---------------------------------------------------------------------- saving

/// Writes `bytes` to `path` crash-safely (ADR 0007, decision 5): a crash leaves the old
/// content or the new, never half of each. The bytes go to `.{name}.atomacode-tmp` next to
/// the file, are flushed to disk, get the original's permissions, and are renamed over it.
/// A symlink is followed, so the link stays a link. If staging or the rename fails (on
/// Windows, another program may hold the file open) it writes in place instead. A read-only
/// file is always written in place, so it fails as a plain write would.
/// shortcut: the rename gives the file a new identity, so hard links to it keep the old
/// content; write in place for files with more than one link if that comes up.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    let in_place = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&target)?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    if perms.as_ref().is_some_and(|p| p.readonly()) {
        return in_place();
    }
    let Some(name) = target.file_name() else {
        return in_place();
    };
    let tmp = target.with_file_name(format!(".{}.atomacode-tmp", name.to_string_lossy()));
    let staged = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        if let Some(p) = perms {
            std::fs::set_permissions(&tmp, p)?;
        }
        Ok(())
    })();
    if staged.is_ok() && std::fs::rename(&tmp, &target).is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&tmp);
    in_place()
}

/// 64-bit FNV-1a: a hash that stays the same across builds and platforms, for file contents
/// and session file names (ADR 0007).
pub fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

// ---------------------------------------------------------------------- shared tree rows

/// The glyph slot of a tree row.
pub enum RowGlyph {
    None,
    File(FileGlyph),
    /// A folder, open when its row is expanded.
    Folder(bool),
    /// A class glyph, dimmed when the script has no usable file.
    Class(ClassGlyph, bool),
}

/// One visible row of a tree (§4.7, §4.8). Built fresh each frame from the tree's data.
pub struct TreeRow<'a> {
    pub depth: usize,
    pub label: &'a str,
    pub colour: Color32,
    pub glyph: RowGlyph,
    pub expandable: bool,
    pub expanded: bool,
    pub dirty: bool,
    /// Opens something (a file or a script) on click or Enter.
    pub openable: bool,
    pub tooltip: Option<String>,
    /// A 12px muted message row (`Can't read this folder ...`) instead of an entry.
    pub message: bool,
    /// Drawn instead of `label` when set (search results: names with folders, previews).
    pub job: Option<&'a LayoutJob>,
    /// A count pill on the right (search results per file).
    pub badge: Option<usize>,
    /// A git status letter on the right, in its colour; it tints the label too (ADR 0014).
    pub git: Option<(char, Color32)>,
}

/// What the user did to a tree this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeAction {
    Open(usize),
    /// Expand or collapse the row.
    Toggle(usize),
}

pub const ROW_H: f32 = theme::TREE_ROW;

/// Called for each drawn row with its response: the Files tree adds its menus, drag and
/// drop, and the naming field this way (§4.32).
pub type RowExtra<'a> = &'a mut dyn FnMut(&mut Ui, usize, &egui::Response);

/// Draws `rows` in a vertical scroll area with 22px rows, a keyboard cursor and the §7
/// tree keys while focused. `cursor` is the cursor row index (kept by the caller by key).
pub fn tree_ui(
    ui: &mut Ui,
    id: Id,
    rows: &[TreeRow<'_>],
    cursor: &mut Option<usize>,
    want_focus: &mut bool,
) -> Option<TreeAction> {
    tree_ui_with(ui, id, rows, cursor, want_focus, false, None)
}

/// [`tree_ui`], plus `reveal` (scroll the cursor's row into view even if it didn't move)
/// and `extra` (rows can then be dragged too).
pub fn tree_ui_with(
    ui: &mut Ui,
    id: Id,
    rows: &[TreeRow<'_>],
    cursor: &mut Option<usize>,
    want_focus: &mut bool,
    reveal: bool,
    mut extra: Option<RowExtra<'_>>,
) -> Option<TreeAction> {
    let area = ui.available_rect_before_wrap();
    let focus = ui.interact(area, id, Sense::focusable_noninteractive());
    if std::mem::take(want_focus) {
        focus.request_focus();
        if cursor.is_none() && !rows.is_empty() {
            *cursor = Some(0);
        }
    }
    let focused = focus.has_focus();
    let mut action = None;
    let before = *cursor;
    if focused && !rows.is_empty() {
        let filter = EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        action = tree_keys(ui, rows, cursor);
    }

    let mut area_scroll = ScrollArea::vertical()
        .id_salt(id.with("scroll"))
        .auto_shrink([false; 2]);
    if let Some(c) = cursor.filter(|_| *cursor != before || reveal) {
        // Keep the keyboard cursor in view: clamp the offset around its row.
        let state = egui::scroll_area::State::load(ui.ctx(), ui.scope_id().with(id.with("scroll")));
        let view_h = area.height();
        let top = c as f32 * ROW_H;
        if let Some(s) = state {
            let y = s.clamped_offset().y;
            if top < y {
                area_scroll = area_scroll.vertical_scroll_offset(top);
            } else if top + ROW_H > y + view_h {
                area_scroll = area_scroll.vertical_scroll_offset(top + ROW_H - view_h);
            }
        }
    }
    area_scroll.show_rows(ui, ROW_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for i in range {
            let r = &rows[i];
            let (rect, resp) = ui.allocate_exact_size(
                vec2(ui.available_width(), ROW_H),
                if r.message {
                    Sense::hover()
                } else if extra.is_some() {
                    Sense::click_and_drag()
                } else {
                    Sense::click()
                },
            );
            paint_row(ui, rect, r, resp.hovered(), *cursor == Some(i), focused);
            if !r.message {
                paint::named(&resp, egui::Role::TreeItem, r.label, true);
            }
            if let Some(f) = extra.as_mut() {
                f(ui, i, &resp);
            }
            if resp.secondary_clicked() {
                *cursor = Some(i);
            }
            let resp = match &r.tooltip {
                Some(t) => resp.on_hover_text(t),
                None => resp,
            };
            if r.openable && resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() {
                *cursor = Some(i);
                focus.request_focus();
                if r.openable {
                    action = Some(TreeAction::Open(i));
                } else if r.expandable {
                    action = Some(TreeAction::Toggle(i));
                }
            }
        }
    });
    action
}

/// Up/Down/Left/Right/Enter/Space/Home/End (§7) on a focused tree.
fn tree_keys(ui: &Ui, rows: &[TreeRow<'_>], cursor: &mut Option<usize>) -> Option<TreeAction> {
    let pressed = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let last = rows.len() - 1;
    let c = cursor.unwrap_or(0).min(last);
    let mut set = |i: usize| *cursor = Some(i);
    if pressed(Key::ArrowDown) {
        set((c + 1).min(last));
    } else if pressed(Key::ArrowUp) {
        set(c.saturating_sub(1));
    } else if pressed(Key::Home) {
        set(0);
    } else if pressed(Key::End) {
        set(last);
    } else if pressed(Key::ArrowLeft) {
        let r = &rows[c];
        if r.expandable && r.expanded {
            return Some(TreeAction::Toggle(c));
        }
        if let Some(parent) = (0..c).rev().find(|&j| rows[j].depth + 1 == r.depth) {
            set(parent);
        }
    } else if pressed(Key::ArrowRight) {
        let r = &rows[c];
        if r.expandable && !r.expanded {
            return Some(TreeAction::Toggle(c));
        }
        if r.expanded && c < last && rows[c + 1].depth > r.depth {
            set(c + 1);
        }
    } else if pressed(Key::Enter) {
        let r = &rows[c];
        if r.openable {
            return Some(TreeAction::Open(c));
        }
        if r.expandable {
            return Some(TreeAction::Toggle(c));
        }
    } else if pressed(Key::Space) && rows[c].expandable {
        return Some(TreeAction::Toggle(c));
    }
    None
}

fn paint_row(ui: &Ui, rect: Rect, r: &TreeRow<'_>, hovered: bool, cursor: bool, focused: bool) {
    let p = ui.painter();
    let pad = 8.0 + 12.0 * r.depth as f32;
    let inset = Rect::from_min_max(
        pos2(rect.left() + 4.0, rect.top()),
        pos2(rect.right() - 4.0, rect.bottom()),
    );
    if cursor {
        p.rect_filled(inset, 0.0, theme::BG_PILL());
        if focused {
            paint::focus_ring(p, inset.shrink(2.0), 4.0);
        }
    } else if hovered && !r.message {
        p.rect_filled(inset, 0.0, theme::BG_RAISED());
    }
    for k in 0..r.depth {
        let x = rect.left() + 8.0 + 12.0 * k as f32 + 6.0;
        p.vline(x, rect.y_range(), Stroke::new(1.0, theme::INDENT_GUIDE()));
    }
    let cy = rect.center().y;
    if r.expandable {
        paint::chevron(
            p,
            pos2(rect.left() + pad + 6.0, cy),
            r.expanded,
            theme::TEXT_GUTTER(),
        );
    }
    let glyph_c = pos2(rect.left() + pad + 12.0 + 7.0, cy);
    match r.glyph {
        RowGlyph::None => {}
        RowGlyph::File(g) => paint::file_glyph(p, glyph_c, g),
        RowGlyph::Folder(open) => paint::folder_glyph(p, glyph_c, open),
        RowGlyph::Class(g, dim) => paint::class_glyph(p, glyph_c, g, dim),
    }
    let (x, size, colour) = if r.message {
        (rect.left() + pad + 12.0, theme::SMALL, theme::TEXT_MUTED())
    } else {
        (
            rect.left() + pad + 32.0,
            theme::BODY,
            r.git.map_or(r.colour, |(_, c)| c),
        )
    };
    let mut right = rect.right() - if r.dirty { 20.0 } else { 8.0 };
    if let Some((letter, c)) = r.git {
        let g = ui.fonts_mut(|f| f.layout_no_wrap(letter.to_string(), theme::semibold(11.0), c));
        p.galley(
            pos2(right - g.size().x, cy - g.size().y / 2.0),
            g.clone(),
            c,
        );
        right -= g.size().x + 6.0;
    }
    if let Some(n) = r.badge {
        let g = ui.fonts_mut(|f| {
            f.layout_no_wrap(n.to_string(), theme::ui_font(11.0), theme::TEXT_SECONDARY())
        });
        let pill = Rect::from_center_size(
            pos2(right - g.size().x / 2.0 - 6.0, cy),
            vec2(g.size().x + 12.0, 16.0),
        );
        p.rect_filled(pill, 0.0, theme::BG_RAISED());
        p.galley(pill.center() - g.size() / 2.0, g, theme::TEXT_SECONDARY());
        right = pill.left() - 6.0;
    }
    let x = if r.job.is_some() && matches!(r.glyph, RowGlyph::None) {
        rect.left() + pad + 12.0
    } else {
        x
    };
    let mut job = r.job.cloned().unwrap_or_else(|| {
        LayoutJob::single_section(
            r.label.to_owned(),
            TextFormat::simple(theme::ui_font(size), colour),
        )
    });
    job.wrap = TextWrapping::truncate_at_width((right - x).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    p.galley(pos2(x, cy - galley.size().y / 2.0), galley, colour);
    if r.dirty {
        p.circle_filled(pos2(rect.right() - 10.0, cy), 2.5, theme::TEXT_PRIMARY());
    }
}

/// A centred block of explanatory lines for empty and error states (§5): an optional
/// micro label, then 13px secondary lines, then optional 12px mono muted detail.
pub fn empty_state(ui: &mut Ui, micro: Option<&str>, lines: &[&str], detail: Option<&str>) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.vertical(|ui| {
            ui.set_max_width(ui.available_width() - 8.0);
            if let Some(m) = micro {
                paint::micro_label(ui, m, theme::TEXT_MUTED());
                ui.add_space(6.0);
            }
            for l in lines {
                ui.add(
                    egui::Label::new(
                        RichText::new(*l)
                            .font(theme::ui_font(theme::BODY))
                            .color(theme::TEXT_SECONDARY()),
                    )
                    .wrap(),
                );
            }
            if let Some(d) = detail {
                ui.add(
                    egui::Label::new(
                        RichText::new(d)
                            .font(theme::mono(theme::SMALL))
                            .color(theme::TEXT_MUTED()),
                    )
                    .wrap(),
                );
            }
        });
    });
}

/// The 24px label row above a tree: a micro label at 8px.
pub fn label_row(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let galley = ui.fonts_mut(|f| {
        f.layout_job(paint::micro_job(
            text,
            theme::TEXT_MUTED(),
            theme::MICRO_TRACKING,
        ))
    });
    ui.painter().galley(
        pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::TEXT_MUTED(),
    );
}

/// The loading row at the top of a tree (§4.16): the 14px orb and `text`, shown once the
/// load started at `since` has taken 150 ms. The orb turns at 0.5 rev/s and freezes at 8 s
/// (§6); the loader's own repaint ends it.
pub fn loading_row(ui: &mut Ui, text: &str, since: Instant) {
    let elapsed = since.elapsed();
    let show_after = Duration::from_millis(150);
    if elapsed < show_after {
        ui.ctx().request_repaint_after(show_after - elapsed);
        return;
    }
    let turning = elapsed.min(Duration::from_secs(8));
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add_space(8.0);
        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        paint::orb(
            ui.painter(),
            r.center(),
            14.0,
            24,
            turning.as_secs_f32() * PI,
            theme::TEXT_SECONDARY(),
            (0.35, 1.0),
        );
        ui.label(
            RichText::new(text)
                .font(theme::ui_font(theme::SMALL))
                .color(theme::TEXT_SECONDARY()),
        );
    });
    if turning < Duration::from_secs(8) {
        ui.ctx().request_repaint_after(Duration::from_millis(33));
    }
}

// ---------------------------------------------------------------------- the Files tab

struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
}

/// A directory's entries, or the OS error that stopped reading it.
type Listing = Result<Vec<Entry>, String>;

fn read_dir(path: &Path) -> Listing {
    let mut out: Vec<Entry> = std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| Entry {
            name: e.file_name().to_string_lossy().into_owned(),
            is_dir: e.file_type().is_ok_and(|t| t.is_dir()),
            path: e.path(),
        })
        .collect();
    out.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(out)
}

/// The folder tree, read lazily: a directory is read when first expanded, and re-read
/// when the watcher reports a change inside it. Reads run on background threads, so a slow
/// disk never stalls a frame; a re-read keeps the old listing on screen until it lands.
/// Expansion state survives re-reads.
/// Folders first, then files, each sorted case-insensitively. Rows are 22px; draws with
/// `ScrollArea::vertical().show_rows` over a flattened list of visible rows (§4.7).
pub struct FileTree {
    root: PathBuf,
    dirs: HashMap<PathBuf, Listing>,
    expanded: HashSet<PathBuf>,
    /// The keyboard cursor, kept by path across re-reads.
    cursor: Option<PathBuf>,
    want_focus: bool,
    id: Id,
    /// Directories being read, with when each read started.
    pending: HashMap<PathBuf, Instant>,
    /// Directories the watcher changed since they were read: read again.
    stale: HashSet<PathBuf>,
    reads: (Sender<Read>, Receiver<Read>),
    /// The name being typed for a new file or folder, or a rename (§4.32).
    naming: Option<Naming>,
    /// What Cut or Copy put aside for Paste: the path, and whether it was cut.
    clip: Option<(PathBuf, bool)>,
    /// Scroll the cursor's row into view once it is listed (reveal, a new file).
    reveal: bool,
}

/// A finished directory read.
type Read = (PathBuf, Listing);

/// What a name typed into the tree is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameFor {
    File,
    Folder,
    Rename(PathBuf),
}

/// The inline name field: what it is for, the folder it goes in, the text so far.
struct Naming {
    what: NameFor,
    dir: PathBuf,
    text: String,
    focus: bool,
}

/// What the Files tree asks the app to do (§4.32). The app does the file system work, so
/// open tabs follow and the status bar reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAction {
    Open(PathBuf),
    Create {
        dir: PathBuf,
        name: String,
        folder: bool,
    },
    Rename {
        from: PathBuf,
        name: String,
    },
    /// Move `from` into the folder `to`.
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// Copy `from` into the folder `to`.
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    /// Asks first, then moves it to the Recycle Bin.
    Delete(PathBuf),
    Reveal(PathBuf),
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    /// A new terminal in this folder.
    Terminal(PathBuf),
}

/// What the tree's own menus, toolbar and keys asked for this frame.
enum Intent {
    Act(FileAction),
    New(PathBuf, bool),
    Rename(PathBuf),
    Clip(PathBuf, bool),
    Paste(PathBuf),
    Commit,
    Cancel,
    Collapse,
    Refresh,
}

/// One flattened row: an entry, a message under a folder that could not be read, or the
/// name field.
enum Flat<'a> {
    Entry(usize, &'a Entry),
    Message(usize, String),
    Naming(usize),
}

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        FileTree {
            id: Id::unique(("files", &root)),
            root,
            dirs: HashMap::new(),
            expanded: HashSet::new(),
            cursor: None,
            want_focus: false,
            pending: HashMap::new(),
            stale: HashSet::new(),
            reads: channel(),
            naming: None,
            clip: None,
            reveal: false,
        }
    }

    /// The folder a new file goes in: the cursor's folder, or the folder the cursor's file
    /// is in, else the root.
    fn target_dir(&self) -> PathBuf {
        match &self.cursor {
            Some(p) if p.is_dir() => p.clone(),
            Some(p) => p.parent().unwrap_or(&self.root).to_path_buf(),
            None => self.root.clone(),
        }
    }

    /// Opens the name field for a new file (or folder) in the cursor's folder (§4.32).
    pub fn start_new(&mut self, folder: bool) {
        let dir = self.target_dir();
        self.start_new_in(dir, folder);
    }

    fn start_new_in(&mut self, dir: PathBuf, folder: bool) {
        let dir = if dir.starts_with(&self.root) {
            dir
        } else {
            self.root.clone()
        };
        self.expand_to(&dir);
        if dir != self.root {
            self.expanded.insert(dir.clone());
            self.cursor = Some(dir.clone());
            self.reveal = true;
        }
        self.naming = Some(Naming {
            what: if folder {
                NameFor::Folder
            } else {
                NameFor::File
            },
            dir,
            text: String::new(),
            focus: true,
        });
    }

    /// Opens the name field over the cursor's row, to rename it (F2).
    pub fn start_rename(&mut self) {
        if let Some(p) = self.cursor.clone().filter(|p| *p != self.root) {
            self.start_rename_of(p);
        }
    }

    fn start_rename_of(&mut self, p: PathBuf) {
        let Some(dir) = p.parent().map(Path::to_path_buf) else {
            return;
        };
        self.naming = Some(Naming {
            text: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            what: NameFor::Rename(p),
            dir,
            focus: true,
        });
    }

    /// Expands every folder between the root and `path`'s parent.
    fn expand_to(&mut self, path: &Path) {
        let mut p = path.parent();
        while let Some(d) = p.filter(|d| d.starts_with(&self.root) && *d != self.root) {
            self.expanded.insert(d.to_path_buf());
            p = d.parent();
        }
    }

    /// Shows `path` in the tree: its folders expanded, the cursor on it, scrolled into view.
    pub fn reveal(&mut self, path: &Path) {
        if !path.starts_with(&self.root) || path == self.root {
            return;
        }
        self.expand_to(path);
        self.cursor = Some(path.to_path_buf());
        self.reveal = true;
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
    }

    /// Reads every listed folder again.
    pub fn refresh(&mut self) {
        self.stale.extend(self.dirs.keys().cloned());
    }

    /// The watcher saw these paths change: re-read the read directories that contain them.
    pub fn on_changed(&mut self, paths: &[PathBuf]) {
        for p in paths {
            for d in std::iter::once(p.as_path()).chain(p.parent()) {
                if self.dirs.contains_key(d) || self.pending.contains_key(d) {
                    self.stale.insert(d.to_path_buf());
                }
            }
        }
    }

    /// Asks the tree to take keyboard focus on its next frame (Ctrl+Shift+E).
    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// The id that has keyboard focus while the tree does.
    pub fn id(&self) -> Id {
        self.id
    }

    /// Takes the reads that finished, and starts reading the root and every visible expanded
    /// directory that is unread or stale. A finished read repaints `ctx`.
    fn load_visible(&mut self, ctx: &egui::Context) {
        while let Ok((dir, listing)) = self.reads.1.try_recv() {
            self.pending.remove(&dir);
            self.dirs.insert(dir, listing);
        }
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            let wanted = !self.dirs.contains_key(&dir) || self.stale.contains(&dir);
            if wanted && !self.pending.contains_key(&dir) {
                self.stale.remove(&dir);
                self.pending.insert(dir.clone(), Instant::now());
                let (tx, ctx, d) = (self.reads.0.clone(), ctx.clone(), dir.clone());
                let spawned = std::thread::Builder::new()
                    .name("read folder".into())
                    .spawn(move || {
                        let listing = read_dir(&d);
                        let _ = tx.send((d, listing));
                        ctx.request_repaint();
                    });
                if let Err(e) = spawned {
                    self.pending.remove(&dir);
                    self.dirs.insert(dir.clone(), Err(e.to_string()));
                }
            }
            if let Some(Ok(entries)) = self.dirs.get(&dir) {
                stack.extend(
                    entries
                        .iter()
                        .filter(|e| e.is_dir && self.expanded.contains(&e.path))
                        .map(|e| e.path.clone()),
                );
            }
        }
    }

    /// The visible rows. `naming` adds the name field: first in its folder for a new file
    /// or folder, in place of the row for a rename.
    fn flatten(&self, naming: Option<&Naming>) -> Vec<Flat<'_>> {
        fn walk<'a>(
            t: &'a FileTree,
            naming: Option<&Naming>,
            dir: &Path,
            depth: usize,
            out: &mut Vec<Flat<'a>>,
        ) {
            if let Some(n) = naming
                && n.dir == dir
                && !matches!(n.what, NameFor::Rename(_))
            {
                out.push(Flat::Naming(depth));
            }
            match t.dirs.get(dir) {
                Some(Ok(entries)) => {
                    for e in entries {
                        let renaming =
                            naming.is_some_and(|n| n.what == NameFor::Rename(e.path.clone()));
                        out.push(if renaming {
                            Flat::Naming(depth)
                        } else {
                            Flat::Entry(depth, e)
                        });
                        if e.is_dir && t.expanded.contains(&e.path) {
                            walk(t, naming, &e.path, depth + 1, out);
                        }
                    }
                }
                Some(Err(err)) if depth > 0 => {
                    out.push(Flat::Message(
                        depth,
                        format!("Can't read this folder ({err})"),
                    ));
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        walk(self, naming, &self.root, 0, &mut out);
        out
    }

    /// Draws the label row (the folder name and the toolbar, §4.32) and the tree. Returns what
    /// the user asked for: a file to open (click or Enter), or a file operation from the
    /// toolbar, a menu, the name field, a drag or a key. `active` is the file shown in the
    /// active tab (label in `TEXT_PRIMARY`); `is_dirty` marks rows with a 5px dot. Handles the
    /// empty-folder and unreadable-folder states (§5), the keys of §7 while focused
    /// (Up/Down/Left/Right/Enter/Space/Home/End), and Delete and Ctrl+X/C/V (§4.32).
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        active: Option<&Path>,
        is_dirty: &dyn Fn(&Path) -> bool,
        git: &dyn Fn(&Path) -> Option<(char, Color32)>,
    ) -> Option<FileAction> {
        self.load_visible(ui.ctx());
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.root.display().to_string());
        let mut intents = Vec::new();
        self.toolbar_row(ui, &name, &mut intents);
        // Under the rows: a row's own menu and drop win, since egui hits the widget added last.
        let area = ui.available_rect_before_wrap();
        let bg = ui.interact(area, self.id.with("bg"), Sense::click());
        let (root, can_paste) = (self.root.clone(), self.clip.is_some());
        bg.context_menu(|ui| background_menu(ui, &root, can_paste, &mut intents));
        let mut out = None;
        match self.dirs.get(&self.root) {
            None => {
                if let Some(since) = self.pending.get(&self.root) {
                    loading_row(ui, "Reading folder…", *since);
                }
            }
            Some(Err(e)) => {
                empty_state(ui, None, &[&format!("Can't read this folder ({e})")], None);
            }
            Some(Ok(entries)) if entries.is_empty() && self.naming.is_none() => {
                empty_state(
                    ui,
                    None,
                    &[
                        "This folder is empty.",
                        "Right-click or use the buttons above to add a file.",
                    ],
                    None,
                );
            }
            _ => out = self.rows_ui(ui, active, is_dirty, git, &mut intents),
        }
        if let Some(p) = bg.dnd_release_payload::<PathBuf>() {
            intents.push(Intent::Act(FileAction::Move {
                from: (*p).clone(),
                to: root,
            }));
        }
        drag_label(ui.ctx(), self.id);
        if ui.memory(|m| m.has_focus(self.id)) {
            self.keys(ui, &mut intents);
        }
        for i in intents {
            if let Some(a) = self.apply(ui.ctx(), i) {
                out = Some(a);
            }
        }
        out
    }

    /// The tree's rows with the name field, menus and drag and drop.
    fn rows_ui(
        &mut self,
        ui: &mut Ui,
        active: Option<&Path>,
        is_dirty: &dyn Fn(&Path) -> bool,
        git: &dyn Fn(&Path) -> Option<(char, Color32)>,
        intents: &mut Vec<Intent>,
    ) -> Option<FileAction> {
        let mut want_focus = std::mem::take(&mut self.want_focus);
        let mut naming = self.naming.take();
        let naming_glyph = match &naming {
            Some(Naming {
                what: NameFor::Folder,
                ..
            }) => RowGlyph::Folder(false),
            Some(n) if Path::new(&n.dir).join(&n.text).is_dir() => RowGlyph::Folder(false),
            Some(n) => RowGlyph::File(FileGlyph::for_path(Path::new(&n.text))),
            None => RowGlyph::None,
        };
        let flat = self.flatten(naming.as_ref());
        let mut glyph = Some(naming_glyph);
        let rows: Vec<TreeRow<'_>> = flat
            .iter()
            .map(|f| match f {
                Flat::Entry(depth, e) => TreeRow {
                    depth: *depth,
                    label: &e.name,
                    colour: if e.is_dir {
                        theme::TEXT_CODE()
                    } else if active == Some(e.path.as_path()) {
                        theme::TEXT_PRIMARY()
                    } else {
                        theme::TEXT_SECONDARY()
                    },
                    glyph: if e.is_dir {
                        RowGlyph::Folder(self.expanded.contains(&e.path))
                    } else {
                        RowGlyph::File(FileGlyph::for_path(&e.path))
                    },
                    expandable: e.is_dir,
                    expanded: self.expanded.contains(&e.path),
                    dirty: !e.is_dir && is_dirty(&e.path),
                    openable: !e.is_dir,
                    tooltip: e
                        .path
                        .strip_prefix(&self.root)
                        .ok()
                        .map(|p| p.display().to_string()),
                    message: false,
                    job: None,
                    badge: None,
                    git: if e.is_dir { None } else { git(&e.path) },
                },
                Flat::Message(depth, text) => TreeRow {
                    depth: *depth,
                    label: text,
                    colour: theme::TEXT_MUTED(),
                    glyph: RowGlyph::None,
                    expandable: false,
                    expanded: false,
                    dirty: false,
                    openable: false,
                    tooltip: None,
                    message: true,
                    job: None,
                    badge: None,
                    git: None,
                },
                Flat::Naming(depth) => TreeRow {
                    depth: *depth,
                    label: "",
                    colour: theme::TEXT_PRIMARY(),
                    glyph: glyph.take().unwrap_or(RowGlyph::None),
                    expandable: false,
                    expanded: false,
                    dirty: false,
                    openable: false,
                    tooltip: None,
                    message: false,
                    job: None,
                    badge: None,
                    git: None,
                },
            })
            .collect();
        let path_of = |i: usize| match flat.get(i) {
            Some(Flat::Entry(_, e)) => Some(e.path.clone()),
            _ => None,
        };
        let mut cursor = self.cursor.as_ref().and_then(|c| {
            flat.iter()
                .position(|f| matches!(f, Flat::Entry(_, e) if &e.path == c))
        });
        let reveal = self.reveal && cursor.is_some();
        let (id, root, can_paste) = (self.id, self.root.clone(), self.clip.is_some());
        let mut extra = |ui: &mut Ui, i: usize, resp: &egui::Response| match &flat[i] {
            Flat::Entry(_, e) => entry_extra(ui, resp, e, &root, can_paste, intents),
            Flat::Naming(depth) => {
                if let Some(n) = naming.as_mut() {
                    naming_field(ui, id, resp.rect, *depth, n, intents);
                }
            }
            Flat::Message(..) => {}
        };
        let action = tree_ui_with(
            ui,
            id,
            &rows,
            &mut cursor,
            &mut want_focus,
            reveal,
            Some(&mut extra),
        );
        let new_cursor = cursor.and_then(path_of);
        let target = action.and_then(|a| match a {
            TreeAction::Open(i) | TreeAction::Toggle(i) => path_of(i).map(|p| (a, p)),
        });
        drop(rows);
        drop(flat);
        self.naming = naming;
        self.want_focus = want_focus;
        if reveal {
            self.reveal = false;
        }
        self.cursor = new_cursor.or(self.cursor.take());
        match target {
            Some((TreeAction::Open(_), p)) => Some(FileAction::Open(p)),
            Some((TreeAction::Toggle(_), p)) => {
                if !self.expanded.remove(&p) {
                    self.expanded.insert(p);
                }
                None
            }
            None => None,
        }
    }

    /// The 24px label row: the folder name, then New file, New folder, Refresh and Collapse
    /// all on the right.
    fn toolbar_row(&self, ui: &mut Ui, name: &str, out: &mut Vec<Intent>) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
        let new_key = ui
            .ctx()
            .format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::N));
        let tips = [
            (Icon::NewFile, format!("New file ({new_key})")),
            (Icon::NewFolder, "New folder".to_owned()),
            (Icon::Refresh, "Refresh".to_owned()),
            (Icon::Collapse, "Collapse all folders".to_owned()),
        ];
        let size = 22.0;
        let first = rect.right() - 4.0 - tips.len() as f32 * size;
        let mut job = paint::micro_job(
            &format!("Files · {name}"),
            theme::TEXT_MUTED(),
            theme::MICRO_TRACKING,
        );
        job.wrap = TextWrapping::truncate_at_width((first - rect.left() - 12.0).max(0.0));
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(
            pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            theme::TEXT_MUTED(),
        );
        for (k, (glyph, tip)) in tips.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(first + k as f32 * size, rect.center().y - size / 2.0),
                vec2(size, size),
            );
            if paint::icon_button(ui, r, self.id.with(("tool", k)), *glyph, tip, false).clicked() {
                out.push(match glyph {
                    Icon::NewFile => Intent::New(self.target_dir(), false),
                    Icon::NewFolder => Intent::New(self.target_dir(), true),
                    Icon::Refresh => Intent::Refresh,
                    _ => Intent::Collapse,
                });
            }
        }
    }

    /// Delete and Ctrl+X/C/V on the focused tree. Cut and Copy also put the path on the
    /// clipboard, so the next Ctrl+V reaches the tree as a paste.
    fn keys(&self, ui: &Ui, out: &mut Vec<Intent>) {
        let (delete, copy, cut, paste) = ui.input_mut(|i| {
            let delete = i.consume_key(Modifiers::NONE, Key::Delete);
            let has = |f: fn(&egui::Event) -> bool| i.events.iter().any(f);
            (
                delete,
                has(|e| matches!(e, egui::Event::Copy)),
                has(|e| matches!(e, egui::Event::Cut)),
                has(|e| matches!(e, egui::Event::Paste(_))),
            )
        });
        let at = self.cursor.clone().filter(|p| *p != self.root);
        if let Some(p) = &at {
            if delete {
                out.push(Intent::Act(FileAction::Delete(p.clone())));
            }
            if copy || cut {
                out.push(Intent::Clip(p.clone(), cut));
            }
        }
        if paste {
            out.push(Intent::Paste(self.target_dir()));
        }
    }

    fn apply(&mut self, ctx: &egui::Context, intent: Intent) -> Option<FileAction> {
        match intent {
            Intent::Act(a) => return Some(a),
            Intent::New(dir, folder) => self.start_new_in(dir, folder),
            Intent::Rename(p) => self.start_rename_of(p),
            Intent::Clip(p, cut) => {
                ctx.copy_text(p.display().to_string());
                self.clip = Some((p, cut));
            }
            Intent::Paste(to) => {
                let (from, cut) = self.clip.clone()?;
                if cut {
                    self.clip = None;
                    return Some(FileAction::Move { from, to });
                }
                return Some(FileAction::Copy { from, to });
            }
            Intent::Commit => {
                let n = self.naming.take()?;
                let name = n.text.trim().to_owned();
                if name.is_empty() {
                    return None;
                }
                return match n.what {
                    NameFor::File | NameFor::Folder => Some(FileAction::Create {
                        dir: n.dir,
                        folder: n.what == NameFor::Folder,
                        name,
                    }),
                    NameFor::Rename(from) => (from.file_name() != Some(name.as_ref()))
                        .then_some(FileAction::Rename { from, name }),
                };
            }
            Intent::Cancel => {
                self.naming = None;
                self.want_focus = true;
            }
            Intent::Collapse => self.collapse_all(),
            Intent::Refresh => self.refresh(),
        }
        None
    }
}

#[cfg(windows)]
const REVEAL: &str = "Reveal in File Explorer";
#[cfg(target_os = "macos")]
const REVEAL: &str = "Reveal in Finder";
#[cfg(all(unix, not(target_os = "macos")))]
const REVEAL: &str = "Open containing folder";

/// One menu item with its shortcut on the right; true when clicked.
fn item(ui: &mut Ui, label: &str, keys: Option<(Modifiers, Key)>) -> bool {
    let mut b = egui::Button::new(label);
    if let Some((m, k)) = keys {
        b = b.shortcut_text(ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(m, k)));
    }
    ui.add(b).clicked()
}

/// A row's drag source, drop target and right-click menu (§4.32).
fn entry_extra(
    ui: &mut Ui,
    resp: &egui::Response,
    e: &Entry,
    root: &Path,
    can_paste: bool,
    out: &mut Vec<Intent>,
) {
    if resp.drag_started() {
        resp.dnd_set_drag_payload(e.path.clone());
    }
    // A folder takes what is dropped on it; a file passes it to its folder.
    let dir = if e.is_dir {
        e.path.clone()
    } else {
        e.path.parent().unwrap_or(root).to_path_buf()
    };
    if e.is_dir
        && resp
            .dnd_hover_payload::<PathBuf>()
            .is_some_and(|p| *p != e.path)
    {
        ui.painter().rect_stroke(
            resp.rect.shrink2(vec2(4.0, 0.0)),
            0.0,
            Stroke::new(1.0, theme::ACCENT()),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(p) = resp.dnd_release_payload::<PathBuf>() {
        out.push(Intent::Act(FileAction::Move {
            from: (*p).clone(),
            to: dir.clone(),
        }));
    }
    resp.context_menu(|ui| {
        let p = || e.path.clone();
        if e.is_dir {
            if item(ui, "New file…", None) {
                out.push(Intent::New(p(), false));
            }
            if item(ui, "New folder…", None) {
                out.push(Intent::New(p(), true));
            }
        } else if item(ui, "Open", None) {
            out.push(Intent::Act(FileAction::Open(p())));
        }
        ui.separator();
        if item(ui, REVEAL, None) {
            out.push(Intent::Act(FileAction::Reveal(p())));
        }
        if item(ui, "Open in terminal", None) {
            out.push(Intent::Act(FileAction::Terminal(dir.clone())));
        }
        ui.separator();
        if item(ui, "Cut", Some((Modifiers::COMMAND, Key::X))) {
            out.push(Intent::Clip(p(), true));
        }
        if item(ui, "Copy", Some((Modifiers::COMMAND, Key::C))) {
            out.push(Intent::Clip(p(), false));
        }
        let paste = egui::Button::new("Paste").shortcut_text(
            ui.ctx()
                .format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::V)),
        );
        if ui.add_enabled(can_paste, paste).clicked() {
            out.push(Intent::Paste(dir.clone()));
        }
        if item(ui, "Duplicate", None) {
            let parent = e.path.parent().unwrap_or(root).to_path_buf();
            out.push(Intent::Act(FileAction::Copy {
                from: p(),
                to: parent,
            }));
        }
        ui.separator();
        if item(ui, "Copy path", None) {
            out.push(Intent::Act(FileAction::CopyPath(p())));
        }
        if item(ui, "Copy relative path", None) {
            out.push(Intent::Act(FileAction::CopyRelativePath(p())));
        }
        ui.separator();
        if item(ui, "Rename…", Some((Modifiers::NONE, Key::F2))) {
            out.push(Intent::Rename(p()));
        }
        if item(ui, "Delete", Some((Modifiers::NONE, Key::Delete))) {
            out.push(Intent::Act(FileAction::Delete(p())));
        }
    });
}

/// The menu on the tree's empty space: things for the folder's root.
fn background_menu(ui: &mut Ui, root: &Path, can_paste: bool, out: &mut Vec<Intent>) {
    if item(ui, "New file…", Some((Modifiers::COMMAND, Key::N))) {
        out.push(Intent::New(root.to_path_buf(), false));
    }
    if item(ui, "New folder…", None) {
        out.push(Intent::New(root.to_path_buf(), true));
    }
    if ui
        .add_enabled(can_paste, egui::Button::new("Paste"))
        .clicked()
    {
        out.push(Intent::Paste(root.to_path_buf()));
    }
    ui.separator();
    if item(ui, REVEAL, None) {
        out.push(Intent::Act(FileAction::Reveal(root.to_path_buf())));
    }
    if item(ui, "Open in terminal", None) {
        out.push(Intent::Act(FileAction::Terminal(root.to_path_buf())));
    }
    ui.separator();
    if item(ui, "Refresh", None) {
        out.push(Intent::Refresh);
    }
    if item(ui, "Collapse all folders", None) {
        out.push(Intent::Collapse);
    }
}

/// The inline name field over a row: Enter or clicking away takes the name, Esc cancels.
fn naming_field(
    ui: &mut Ui,
    id: Id,
    row: Rect,
    depth: usize,
    n: &mut Naming,
    out: &mut Vec<Intent>,
) {
    let x = row.left() + 8.0 + 12.0 * depth as f32 + 28.0;
    let rect = Rect::from_min_max(
        pos2(x, row.top() + 1.0),
        pos2(row.right() - 6.0, row.bottom() - 1.0),
    );
    let hint = match n.what {
        NameFor::File => "File name",
        NameFor::Folder => "Folder name",
        NameFor::Rename(_) => "New name",
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let resp = child.add_sized(
        rect.size(),
        egui::TextEdit::singleline(&mut n.text)
            .id(id.with("naming"))
            .font(theme::ui_font(theme::BODY))
            .margin(vec2(4.0, 1.0))
            .hint_text(hint),
    );
    paint::name_input(&resp, hint);
    if n.focus {
        resp.request_focus();
        n.focus = false;
    }
    if resp.lost_focus() {
        out.push(if ui.input(|i| i.key_pressed(Key::Escape)) {
            Intent::Cancel
        } else {
            Intent::Commit
        });
    }
}

/// While a tree row is dragged, its name follows the pointer.
fn drag_label(ctx: &egui::Context, id: Id) {
    let (Some(p), Some(at)) = (
        egui::DragAndDrop::payload::<PathBuf>(ctx),
        ctx.pointer_latest_pos(),
    ) else {
        return;
    };
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id.with("drag")));
    let galley = painter.layout_no_wrap(name, theme::ui_font(theme::SMALL), theme::TEXT_PRIMARY());
    let r = Rect::from_min_size(at + vec2(14.0, 6.0), galley.size() + vec2(12.0, 6.0));
    painter.rect_filled(r, 0.0, theme::BG_PILL());
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(1.0, theme::LINE_STRONG()),
        egui::StrokeKind::Inside,
    );
    painter.galley(r.min + vec2(6.0, 3.0), galley, theme::TEXT_PRIMARY());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("atomacode-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn names(t: &FileTree) -> Vec<String> {
        t.flatten(t.naming.as_ref())
            .iter()
            .map(|f| match f {
                Flat::Entry(d, e) => format!("{}{}", "  ".repeat(*d), e.name),
                Flat::Message(d, m) => format!("{}! {m}", "  ".repeat(*d)),
                Flat::Naming(d) => format!("{}[name]", "  ".repeat(*d)),
            })
            .collect()
    }

    /// Runs `load_visible` until no read is in flight.
    fn settle(t: &mut FileTree) {
        let ctx = egui::Context::default();
        loop {
            t.load_visible(&ctx);
            if t.pending.is_empty() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn folders_first_case_insensitive_lazy_and_rereads() {
        let d = temp("tree");
        fs::create_dir(d.0.join("src")).unwrap();
        fs::create_dir(d.0.join("Assets")).unwrap();
        fs::write(d.0.join("b.json"), "").unwrap();
        fs::write(d.0.join("A.luau"), "").unwrap();
        fs::write(d.0.join("src").join("main.luau"), "").unwrap();
        let mut t = FileTree::new(d.0.clone());
        // The root is read in the background; until it lands the tree has no rows.
        t.load_visible(&egui::Context::default());
        assert!(names(&t).is_empty());
        assert!(t.pending.contains_key(&d.0));
        settle(&mut t);
        assert_eq!(names(&t), ["Assets", "src", "A.luau", "b.json"]);
        assert_eq!(t.dirs.len(), 1, "unexpanded folders are not read");
        t.expanded.insert(d.0.join("src"));
        settle(&mut t);
        assert_eq!(
            names(&t),
            ["Assets", "src", "  main.luau", "A.luau", "b.json"]
        );
        // A new file appears after the watcher reports it; the old rows stay meanwhile.
        fs::write(d.0.join("src").join("util.luau"), "").unwrap();
        t.on_changed(&[d.0.join("src").join("util.luau")]);
        assert_eq!(names(&t).len(), 5, "stale listing still shown");
        settle(&mut t);
        assert_eq!(
            names(&t),
            [
                "Assets",
                "src",
                "  main.luau",
                "  util.luau",
                "A.luau",
                "b.json"
            ],
            "re-read, expansion kept"
        );
        assert!(t.stale.is_empty());
    }

    #[test]
    fn naming_rows_and_actions() {
        let d = temp("naming");
        fs::create_dir(d.0.join("src")).unwrap();
        fs::write(d.0.join("src").join("a.luau"), "").unwrap();
        fs::write(d.0.join("b.luau"), "").unwrap();
        let ctx = egui::Context::default();
        let mut t = FileTree::new(d.0.clone());
        settle(&mut t);

        // New file with the cursor on a file in src: the field opens first in src.
        t.reveal(&d.0.join("src").join("a.luau"));
        t.start_new(false);
        settle(&mut t);
        assert_eq!(names(&t), ["src", "  [name]", "  a.luau", "b.luau"]);
        t.naming.as_mut().unwrap().text = " c.luau ".into();
        assert_eq!(
            t.apply(&ctx, Intent::Commit),
            Some(FileAction::Create {
                dir: d.0.join("src"),
                name: "c.luau".into(),
                folder: false
            })
        );
        assert!(t.naming.is_none());

        // Rename replaces the row; the same name or Esc does nothing.
        t.reveal(&d.0.join("b.luau"));
        t.start_rename();
        assert_eq!(names(&t), ["src", "  a.luau", "[name]"]);
        assert_eq!(t.apply(&ctx, Intent::Commit), None, "unchanged name");
        t.start_rename();
        t.apply(&ctx, Intent::Cancel);
        assert!(t.naming.is_none());
        t.start_rename();
        t.naming.as_mut().unwrap().text = "z.luau".into();
        assert_eq!(
            t.apply(&ctx, Intent::Commit),
            Some(FileAction::Rename {
                from: d.0.join("b.luau"),
                name: "z.luau".into()
            })
        );

        // Cut then paste moves once; copy pastes as often as asked.
        let b = d.0.join("b.luau");
        assert_eq!(
            t.apply(&ctx, Intent::Paste(d.0.clone())),
            None,
            "nothing cut"
        );
        t.apply(&ctx, Intent::Clip(b.clone(), true));
        let to = d.0.join("src");
        let moved = Some(FileAction::Move {
            from: b.clone(),
            to: to.clone(),
        });
        assert_eq!(t.apply(&ctx, Intent::Paste(to.clone())), moved);
        assert_eq!(t.apply(&ctx, Intent::Paste(to.clone())), None);
        t.apply(&ctx, Intent::Clip(b.clone(), false));
        for _ in 0..2 {
            assert!(matches!(
                t.apply(&ctx, Intent::Paste(to.clone())),
                Some(FileAction::Copy { .. })
            ));
        }
    }

    #[test]
    fn loading_row_waits_150ms_then_draws() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        for since in [Instant::now(), Instant::now() - Duration::from_secs(1)] {
            let mut drew = false;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let before = ui.min_rect().height();
                loading_row(ui, "Reading folder…", since);
                drew = ui.min_rect().height() > before;
            });
            out.textures_delta.clear();
            assert_eq!(drew, since.elapsed() > Duration::from_millis(150));
        }
    }

    #[test]
    fn watcher_reports_changes() {
        let d = temp("watch");
        // Canonical, as the app opens folders: macOS reports /private/var for /var.
        let root = fs::canonicalize(&d.0).unwrap();
        let w = Watcher::start(&root, egui::Context::default()).unwrap();
        let f = root.join("x.luau");
        fs::write(&f, "1").unwrap();
        let start = std::time::Instant::now();
        let mut seen = Vec::new();
        while start.elapsed() < Duration::from_secs(3) && !seen.contains(&f) {
            seen.extend(w.drain());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(seen.contains(&f), "{seen:?}");
    }

    #[test]
    fn write_atomic_replaces_whole_and_leaves_no_temp() {
        let d = temp("atomic");
        let p = d.0.join("m.luau");
        write_atomic(&p, b"new file").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"new file");
        write_atomic(&p, b"x\r\ny").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"x\r\ny");
        let left = || -> Vec<_> {
            fs::read_dir(&d.0)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect()
        };
        assert_eq!(left(), ["m.luau"], "the temp file is gone");
        // A crash after staging leaves a half-written temp file and the original intact;
        // the next save replaces both.
        fs::write(d.0.join(".m.luau.atomacode-tmp"), b"half").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"x\r\ny");
        write_atomic(&p, b"after crash").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"after crash");
        assert_eq!(left(), ["m.luau"]);
        // A failure while staging (the temp name is taken by a folder) still saves, in place.
        fs::create_dir(d.0.join(".m.luau.atomacode-tmp")).unwrap();
        write_atomic(&p, b"fallback").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"fallback");
        // A read-only file fails like a plain write and keeps its bytes.
        let mut perms = fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&p, perms.clone()).unwrap();
        assert!(write_atomic(&p, b"nope").is_err());
        assert_eq!(fs::read(&p).unwrap(), b"fallback");
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&p, perms).unwrap();
    }

    #[test]
    fn fnv1a_matches_the_reference_values() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    fn row(depth: usize, expandable: bool, expanded: bool, openable: bool) -> TreeRow<'static> {
        TreeRow {
            depth,
            label: "r",
            colour: theme::TEXT_CODE(),
            glyph: RowGlyph::None,
            expandable,
            expanded,
            dirty: false,
            openable,
            tooltip: None,
            message: false,
            job: None,
            badge: None,
            git: None,
        }
    }

    #[test]
    fn tree_keys_follow_section_7() {
        let ctx = egui::Context::default();
        // folder (expanded) > file, folder (collapsed)
        let rows = [
            row(0, true, true, false),
            row(1, false, false, true),
            row(0, true, false, false),
        ];
        let run = |key: Key, cursor: &mut Option<usize>| {
            let mut action = None;
            let input = egui::RawInput {
                events: vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| action = tree_keys(ui, &rows, cursor));
            out.textures_delta.clear();
            action
        };
        let mut c = Some(0);
        assert_eq!(run(Key::ArrowDown, &mut c), None);
        assert_eq!(c, Some(1));
        assert_eq!(run(Key::Enter, &mut c), Some(TreeAction::Open(1)));
        assert_eq!(run(Key::ArrowLeft, &mut c), None);
        assert_eq!(c, Some(0), "Left on a child goes to its parent");
        assert_eq!(
            run(Key::ArrowLeft, &mut c),
            Some(TreeAction::Toggle(0)),
            "collapses"
        );
        assert_eq!(run(Key::ArrowRight, &mut c), None);
        assert_eq!(
            c,
            Some(1),
            "Right on an expanded folder goes to its first child"
        );
        assert_eq!(run(Key::End, &mut c), None);
        assert_eq!(run(Key::Space, &mut c), Some(TreeAction::Toggle(2)));
        assert_eq!(
            run(Key::ArrowRight, &mut c),
            Some(TreeAction::Toggle(2)),
            "expands"
        );
        assert_eq!(run(Key::Home, &mut c), None);
        assert_eq!(c, Some(0));
    }
}
