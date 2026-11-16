//! Project search (Ctrl+Shift+F, docs/ATOMACODE_DESIGN.md §4.23): the background search over
//! the open folder, the Search view, and Replace all in files.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Id, Layout, RichText, TextEdit, Ui};
use ignore::WalkState;

use crate::editor::Editors;
use crate::files::{self, RowGlyph, TreeAction, TreeRow};
use crate::find::{self, Icon, MAX_MATCHES, Matcher, Query};
use crate::paint::{self, FileGlyph, PillKind, PillSize};
use crate::theme;

/// The search starts this long after the last change to the query or its options.
const DEBOUNCE: Duration = Duration::from_millis(150);

/// One match.
pub struct Hit {
    /// 1-based line and column (in chars), and the match length in chars.
    pub line: usize,
    pub col: usize,
    pub len: usize,
    /// The line around the match as shown, and the match's byte range in it.
    pub preview: String,
    pub hl: Range<usize>,
}

/// The matches in one file.
pub struct FileHits {
    pub path: PathBuf,
    /// The path relative to the folder.
    pub rel: String,
    pub hits: Vec<Hit>,
}

/// The matches of `m` in `text`, at most `limit`.
pub fn search_text(m: &Matcher, text: &str, limit: usize) -> Vec<Hit> {
    let mut out = Vec::new();
    if limit == 0 || !m.any(text) {
        return out;
    }
    for (n, (_, line)) in find::lines(text).enumerate() {
        let (mut byte, mut col) = (0, 1);
        for r in m.line_matches(line) {
            col += line[byte..r.start].chars().count();
            let len = line[r.clone()].chars().count();
            let (preview, hl) = preview(line, r.clone());
            out.push(Hit {
                line: n + 1,
                col,
                len,
                preview,
                hl,
            });
            if out.len() == limit {
                return out;
            }
            col += len;
            byte = r.end;
        }
    }
    out
}

/// The line around a match: up to 12 chars before it (cut with a leading `…`; uncut, the
/// indentation is trimmed), so the match shows even in a narrow panel; the match (at most
/// 200 chars), and up to 120 chars after it.
pub(crate) fn preview(line: &str, r: Range<usize>) -> (String, Range<usize>) {
    const BEFORE: usize = 12;
    let head = &line[..r.start];
    let n = head.chars().count();
    let mut s = String::new();
    if n > BEFORE {
        s.push('…');
        s.push_str(&head[head.char_indices().nth(n - BEFORE).map_or(0, |(b, _)| b)..]);
    } else {
        s.push_str(head.trim_start());
    }
    let start = s.len();
    s.extend(line[r.clone()].chars().take(200));
    let end = s.len();
    s.extend(line[r.end..].chars().take(120));
    (s, start..end)
}

/// A file's text if it is UTF-8 text: no NUL byte in its first 8 KiB.
fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if bytes[..bytes.len().min(8192)].contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

enum Msg {
    File(FileHits),
    Done { capped: bool },
}

/// A search on its background threads; dropping it cancels it.
struct Running {
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// Starts searching `root` (the parallel ignore-aware walk of `index::walker`). Buffers with
/// unsaved edits are searched from `dirty` instead of disk. `Ok(None)` for an empty query;
/// `Err` for an invalid regex or glob.
fn start(
    root: &Path,
    query: &Query,
    include: &str,
    exclude: &str,
    dirty: HashMap<PathBuf, String>,
    ctx: &egui::Context,
) -> Result<Option<Running>, String> {
    let Some(m) = query.matcher()? else {
        return Ok(None);
    };
    let walk = crate::index::walker(root, include, exclude)?;
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let (root, stop, ctx) = (root.to_path_buf(), cancel.clone(), ctx.clone());
    std::thread::spawn(move || {
        let found = AtomicUsize::new(0);
        let capped = AtomicBool::new(false);
        walk.build_parallel().run(|| {
            let (tx, m, stop, ctx) = (tx.clone(), &m, &stop, &ctx);
            let (dirty, root, found, capped) = (&dirty, &root, &found, &capped);
            Box::new(move |entry| {
                if stop.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                let Ok(e) = entry else {
                    return WalkState::Continue;
                };
                if !e.file_type().is_some_and(|t| t.is_file()) {
                    return WalkState::Continue;
                }
                let path = e.into_path();
                let text = match dirty.get(&path) {
                    Some(t) => Cow::Borrowed(t.as_str()),
                    None => match read_text(&path) {
                        Some(t) => Cow::Owned(t),
                        None => return WalkState::Continue,
                    },
                };
                let left = MAX_MATCHES.saturating_sub(found.load(Ordering::Relaxed));
                let mut hits = search_text(m, &text, left);
                if hits.is_empty() {
                    return WalkState::Continue;
                }
                // Other threads add too: keep exactly the cap.
                let before = found.fetch_add(hits.len(), Ordering::Relaxed);
                hits.truncate(MAX_MATCHES.saturating_sub(before));
                let full = before + hits.len() >= MAX_MATCHES;
                if !hits.is_empty() {
                    let rel = path
                        .strip_prefix(root)
                        .map_or_else(|_| path.display().to_string(), |r| r.display().to_string());
                    let _ = tx.send(Msg::File(FileHits { path, rel, hits }));
                    ctx.request_repaint_after(Duration::from_millis(30));
                }
                if full {
                    capped.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                WalkState::Continue
            })
        });
        let _ = tx.send(Msg::Done {
            capped: capped.load(Ordering::Relaxed),
        });
        ctx.request_repaint();
    });
    Ok(Some(Running { rx, cancel }))
}

/// `text` with every match replaced, and how many there were.
pub fn replace_text(m: &Matcher, text: &str, with: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let (mut last, mut n) = (0, 0);
    for (off, line) in find::lines(text) {
        for r in m.line_matches(line) {
            out.push_str(&text[last..off + r.start]);
            out.push_str(&m.expand(line, r.start, with));
            last = off + r.end;
            n += 1;
        }
    }
    out.push_str(&text[last..]);
    (out, n)
}

/// Replace all (§4.23): open buffers get one undo step each and stay dirty; other files are
/// written with the crash-safe save. Returns the matches replaced, the files changed, and
/// `{name}: {error}` for each file that failed.
pub fn replace_in_files(
    editors: &mut Editors,
    files: &[PathBuf],
    m: &Matcher,
    with: &str,
) -> (usize, usize, Vec<String>) {
    let (mut matches, mut changed, mut errors) = (0, 0, Vec::new());
    for path in files {
        let done = match editors.replace_all_in(path, m, with) {
            Some(n) => Ok(n),
            None => std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    let (out, n) = replace_text(m, &text, with);
                    if n > 0 {
                        crate::files::write_atomic(path, out.as_bytes())
                            .map_err(|e| e.to_string())?;
                        editors.user_wrote(path);
                    }
                    Ok(n)
                }),
        };
        match done {
            Ok(0) => {}
            Ok(n) => {
                matches += n;
                changed += 1;
            }
            Err(e) => errors.push(format!(
                "{}: {e}",
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned()
                )
            )),
        }
    }
    (matches, changed, errors)
}

/// One file of results with its rows' text laid out once, when it arrived.
struct Shown {
    file: FileHits,
    job: LayoutJob,
    jobs: Vec<LayoutJob>,
}

impl Shown {
    fn new(file: FileHits) -> Self {
        let small = theme::mono(theme::SMALL);
        let fmt = |font: egui::FontId, colour| TextFormat::simple(font, colour);
        let mut job = LayoutJob::default();
        let (name, dir) = match file.rel.rfind(['/', '\\']) {
            Some(i) => (&file.rel[i + 1..], &file.rel[..i]),
            None => (file.rel.as_str(), ""),
        };
        job.append(
            name,
            0.0,
            fmt(theme::ui_font(theme::BODY), theme::TEXT_PRIMARY()),
        );
        job.append(
            dir,
            8.0,
            fmt(theme::ui_font(theme::CAPTION), theme::TEXT_MUTED()),
        );
        let jobs = file
            .hits
            .iter()
            .map(|h| {
                let mut j = LayoutJob::default();
                j.append(
                    &h.line.to_string(),
                    0.0,
                    fmt(small.clone(), theme::TEXT_GUTTER()),
                );
                j.append(
                    &h.preview[..h.hl.start],
                    8.0,
                    fmt(small.clone(), theme::TEXT_CODE()),
                );
                let mut hl = fmt(small.clone(), theme::TEXT_PRIMARY());
                hl.background = theme::CODE_SELECTION();
                j.append(&h.preview[h.hl.clone()], 0.0, hl);
                j.append(
                    &h.preview[h.hl.end..],
                    0.0,
                    fmt(small.clone(), theme::TEXT_CODE()),
                );
                j
            })
            .collect();
        Shown { file, job, jobs }
    }
}

/// What the Search view asks the app to do.
pub enum SearchAction {
    /// Open the file and select the match.
    Open {
        path: PathBuf,
        line: usize,
        col: usize,
        len: usize,
    },
    /// `Replace all` was pressed: confirm first.
    ReplaceAll,
}

/// The Search view's state (§4.23).
#[derive(Default)]
pub struct SearchView {
    pub query: Query,
    pub replacement: String,
    include: String,
    exclude: String,
    /// `[files] exclude`, left out of every search besides `exclude`.
    pub hidden: String,
    replace_open: bool,
    globs_open: bool,
    results: Vec<Shown>,
    /// The print the results' colours are from (`theme::generation`), once drawn.
    generation: Option<u64>,
    collapsed: HashSet<PathBuf>,
    /// The keyboard cursor: (file, match), kept by index.
    cursor: Option<(usize, Option<usize>)>,
    running: Option<Running>,
    /// What the shown results were searched for.
    searched: Option<(Query, String, String)>,
    changed_at: Option<Instant>,
    total: usize,
    capped: bool,
    error: Option<String>,
    /// A file in the results changed on disk since the search.
    stale: bool,
    focus_query: bool,
    want_tree_focus: bool,
    /// The results are a language server's references (§4.28), with this summary, until
    /// the next search.
    references: Option<String>,
}

impl SearchView {
    /// Ctrl+Shift+F: focuses the query; a single-line selection becomes it.
    pub fn show(&mut self, seed: Option<String>) {
        if let Some(s) = seed.filter(|s| !s.is_empty() && !s.contains(['\n', '\r'])) {
            self.query.text = s;
        }
        self.focus_query = true;
    }

    /// Shows a language server's references (Shift+F12, §4.28) as the results, with
    /// `summary` (`{n} references to {word}`). A new search query replaces them.
    pub fn show_references(&mut self, summary: String, files: Vec<FileHits>) {
        self.running = None;
        self.cursor = None;
        self.total = files.iter().map(|f| f.hits.len()).sum();
        (self.capped, self.stale, self.error) = (false, false, None);
        self.results = files.into_iter().map(Shown::new).collect();
        self.references = Some(summary);
        // The query's own search must not replace them until the query changes.
        self.searched = Some((
            self.query.clone(),
            self.include.clone(),
            self.exclude.clone(),
        ));
        self.changed_at = None;
    }

    /// The watcher saw these paths change.
    pub fn on_changed(&mut self, paths: &[PathBuf]) {
        if self.stale || self.results.is_empty() {
            return;
        }
        let paths: HashSet<&PathBuf> = paths.iter().collect();
        self.stale = self.results.iter().any(|s| paths.contains(&s.file.path));
    }

    /// For Replace all: the matcher, the files in the results, the match count, and whether
    /// the results hit the cap.
    pub fn replace_plan(&self) -> (Option<Matcher>, Vec<PathBuf>, usize, bool) {
        let files = self.results.iter().map(|s| s.file.path.clone()).collect();
        let m = self.query.matcher().ok().flatten();
        (m, files, self.total, self.capped)
    }

    /// Searches again on the next frame (after Replace all).
    pub fn refresh(&mut self) {
        self.searched = None;
        self.changed_at = Some(Instant::now() - DEBOUNCE);
    }

    fn run(&mut self, root: &Path, dirty: HashMap<PathBuf, String>, ctx: &egui::Context) {
        self.running = None;
        self.references = None;
        self.results.clear();
        self.cursor = None;
        (self.total, self.capped, self.stale, self.error) = (0, false, false, None);
        self.searched = Some((
            self.query.clone(),
            self.include.clone(),
            self.exclude.clone(),
        ));
        let exclude = match (self.exclude.trim(), self.hidden.trim()) {
            ("", h) => h.to_owned(),
            (e, "") => e.to_owned(),
            (e, h) => format!("{e},{h}"),
        };
        match start(root, &self.query, &self.include, &exclude, dirty, ctx) {
            Ok(r) => self.running = r,
            Err(e) => self.error = Some(e),
        }
    }

    /// Takes arrived results for at most 4 ms, so a burst of thousands spreads over a few
    /// frames instead of stalling one (§4.23 performance target).
    fn drain(&mut self, ctx: &egui::Context) {
        let Some(r) = &self.running else { return };
        let mut done = false;
        let budget = Instant::now();
        loop {
            if budget.elapsed() > Duration::from_millis(4) {
                ctx.request_repaint();
                break;
            }
            let Ok(msg) = r.rx.try_recv() else { break };
            match msg {
                Msg::File(f) => {
                    self.total += f.hits.len();
                    let at = self.results.partition_point(|s| s.file.rel < f.rel);
                    self.results.insert(at, Shown::new(f));
                }
                Msg::Done { capped } => {
                    self.capped = capped;
                    done = true;
                }
            }
        }
        if done {
            self.running = None;
        }
    }

    /// Draws the view under the side switch. `dirty` gives the unsaved buffers' text when a
    /// search starts.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        dirty: &dyn Fn() -> HashMap<PathBuf, String>,
    ) -> Option<SearchAction> {
        let mut action = None;
        files::label_row(ui, "Search");
        let query_id = Id::unique("search-query");
        let field = |ui: &mut Ui, text: &mut String, id: &str, hint: &str| {
            let edit = ui.add(
                TextEdit::singleline(text)
                    .id(Id::unique(id))
                    .hint_text(hint)
                    .font(theme::ui_font(theme::BODY))
                    .desired_width(f32::INFINITY),
            );
            crate::paint::name_input(&edit, hint);
            edit
        };
        let row = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.set_max_width(ui.available_width() - 8.0);
                add(ui);
            });
        };
        if ui.memory(|m| m.has_focus(query_id)) {
            find::option_keys(ui, &mut self.query);
        }
        row(ui, &mut |ui| {
            if find::icon_button(ui, Icon::Expand(self.replace_open), "Toggle replace").clicked() {
                self.replace_open = !self.replace_open;
            }
            let r = field(ui, &mut self.query.text, "search-query", "Search");
            if std::mem::take(&mut self.focus_query) {
                r.request_focus();
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.changed_at = Some(Instant::now() - DEBOUNCE);
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                self.want_tree_focus = true;
            }
        });
        row(ui, &mut |ui| {
            ui.add_space(26.0);
            find::option_toggles(ui, &mut self.query);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if find::icon_button(ui, Icon::More, "Files to include or exclude").clicked() {
                    self.globs_open = !self.globs_open;
                }
            });
        });
        if self.replace_open {
            row(ui, &mut |ui| {
                ui.add_space(26.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if paint::pill(ui, "Replace all", PillKind::Ghost, PillSize::Inline).clicked() {
                        action = Some(SearchAction::ReplaceAll);
                    }
                    field(ui, &mut self.replacement, "search-replace", "Replace");
                });
            });
        }
        if self.globs_open {
            row(ui, &mut |ui| {
                ui.add_space(26.0);
                field(ui, &mut self.include, "search-include", "files to include");
            });
            row(ui, &mut |ui| {
                ui.add_space(26.0);
                field(ui, &mut self.exclude, "search-exclude", "files to exclude");
            });
        }

        // Search as you type, 150 ms after the last change.
        let key = (
            self.query.clone(),
            self.include.clone(),
            self.exclude.clone(),
        );
        if self.searched.as_ref() != Some(&key) && self.changed_at.is_none() {
            self.changed_at = Some(Instant::now());
        }
        if let Some(at) = self.changed_at {
            let waited = at.elapsed();
            if waited >= DEBOUNCE {
                self.changed_at = None;
                self.run(root, dirty(), ui.ctx());
            } else {
                ui.ctx().request_repaint_after(DEBOUNCE - waited);
            }
        }
        self.drain(ui.ctx());
        self.summary_ui(ui);
        if let Some(a) = self.results_ui(ui) {
            action = Some(a);
        }
        action
    }

    fn summary_ui(&mut self, ui: &mut Ui) {
        let files = self.results.len();
        let (text, error) = match (&self.error, &self.running) {
            _ if self.references.is_some() => (self.references.clone().unwrap_or_default(), false),
            (Some(e), _) => (e.lines().last().unwrap_or(e).trim().to_owned(), true),
            _ if self.query.text.is_empty() => (String::new(), false),
            (None, Some(_)) => (format!("Searching… {} results", self.total), false),
            _ if self.total == 0 => ("No results".into(), false),
            _ if self.capped => ("Showing the first 10,000 results".into(), false),
            _ => (
                format!(
                    "{} {} in {} {}",
                    self.total,
                    if self.total == 1 { "result" } else { "results" },
                    files,
                    if files == 1 { "file" } else { "files" }
                ),
                false,
            ),
        };
        ui.horizontal(|ui| {
            ui.set_height(24.0);
            ui.add_space(8.0);
            let colour = if error {
                theme::ERROR()
            } else {
                theme::TEXT_MUTED()
            };
            let label = ui.label(
                RichText::new(text)
                    .font(theme::ui_font(theme::SMALL))
                    .color(colour),
            );
            if let Some(e) = &self.error {
                label.on_hover_text(e);
            }
            if self.stale && self.running.is_none() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(8.0);
                    if paint::pill(ui, "Search again", PillKind::Ghost, PillSize::Inline).clicked()
                    {
                        self.refresh();
                    }
                });
            }
        });
    }

    fn results_ui(&mut self, ui: &mut Ui) -> Option<SearchAction> {
        let now = theme::generation(ui.ctx());
        if self.generation.replace(now).is_some_and(|g| g != now) {
            // The print changed: each result row again, in its colours.
            let results = std::mem::take(&mut self.results);
            self.results = results.into_iter().map(|s| Shown::new(s.file)).collect();
        }
        let mut keys: Vec<(usize, Option<usize>)> = Vec::new();
        let mut rows: Vec<TreeRow<'_>> = Vec::new();
        for (fi, s) in self.results.iter().enumerate() {
            let open = !self.collapsed.contains(&s.file.path);
            keys.push((fi, None));
            rows.push(TreeRow {
                depth: 0,
                label: &s.file.rel,
                colour: theme::TEXT_PRIMARY(),
                glyph: RowGlyph::File(FileGlyph::for_path(&s.file.path)),
                expandable: true,
                expanded: open,
                dirty: false,
                openable: false,
                tooltip: Some(s.file.rel.clone()),
                message: false,
                job: Some(&s.job),
                badge: Some(s.file.hits.len()),
                git: None,
            });
            if open {
                for (hi, h) in s.file.hits.iter().enumerate() {
                    keys.push((fi, Some(hi)));
                    rows.push(TreeRow {
                        depth: 1,
                        label: &h.preview,
                        colour: theme::TEXT_CODE(),
                        glyph: RowGlyph::None,
                        expandable: false,
                        expanded: false,
                        dirty: false,
                        openable: true,
                        tooltip: None,
                        message: false,
                        job: Some(&s.jobs[hi]),
                        badge: None,
                        git: None,
                    });
                }
            }
        }
        let mut cursor = self.cursor.and_then(|c| keys.iter().position(|k| *k == c));
        let action = files::tree_ui(
            ui,
            Id::unique("search-results"),
            &rows,
            &mut cursor,
            &mut self.want_tree_focus,
        );
        drop(rows);
        self.cursor = cursor.map(|i| keys[i]);
        match action? {
            TreeAction::Toggle(i) => {
                let path = self.results[keys[i].0].file.path.clone();
                if !self.collapsed.remove(&path) {
                    self.collapsed.insert(path);
                }
                None
            }
            TreeAction::Open(i) => {
                let (fi, hi) = keys[i];
                let f = &self.results[fi].file;
                let h = &f.hits[hi?];
                Some(SearchAction::Open {
                    path: f.path.clone(),
                    line: h.line,
                    col: h.col,
                    len: h.len,
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn q(text: &str) -> Query {
        Query {
            text: text.into(),
            case: true,
            ..Default::default()
        }
    }

    fn run_to_end(
        root: &Path,
        query: &Query,
        inc: &str,
        exc: &str,
        dirty: HashMap<PathBuf, String>,
    ) -> (Vec<FileHits>, bool) {
        let ctx = egui::Context::default();
        let r = start(root, query, inc, exc, dirty, &ctx).unwrap().unwrap();
        let mut files = Vec::new();
        loop {
            match r
                .rx
                .recv_timeout(Duration::from_secs(10))
                .expect("search finishes")
            {
                Msg::File(f) => files.push(f),
                Msg::Done { capped } => {
                    files.sort_by(|a, b| a.rel.cmp(&b.rel));
                    return (files, capped);
                }
            }
        }
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("atomacode-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    /// Roadmap M2b gate: on 10,000 files, the first result within 200 ms and no frame over
    /// 16 ms while results stream in. A frame is the Search view's `run_ui` plus
    /// `tessellate`, headless, in a 248x900 side panel. The files are freshly written, so they
    /// are in the OS file cache (warm).
    /// `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_search_10k_files() {
        let d = temp("bench");
        let body = crate::bench::luau_file(60);
        for i in 0..10_000 {
            let dir = d.0.join(format!("src/area{}", i % 50));
            if i < 50 {
                fs::create_dir_all(&dir).unwrap();
            }
            fs::write(
                dir.join(format!("m{i}.luau")),
                format!("{body}-- file {i}\n"),
            )
            .unwrap();
        }
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let first_and_total = |text: &str| {
            let t = Instant::now();
            let r = start(&d.0, &q(text), "", "", HashMap::new(), &ctx)
                .unwrap()
                .unwrap();
            let mut first = None;
            loop {
                match r.rx.recv_timeout(Duration::from_secs(60)).unwrap() {
                    Msg::File(_) => {
                        first.get_or_insert(t.elapsed());
                    }
                    Msg::Done { .. } => return (first, t.elapsed()),
                }
            }
        };
        first_and_total("Players"); // warm up
        let (first, all) = first_and_total("Players");
        let (_, rare) = first_and_total("file 9999\n");
        let (one, walk) = first_and_total("-- file 9999");
        println!(
            "10,000 files: first result {:.1} ms (capped search done in {:.1} ms); \
             a search with no results walks all in {:.1} ms; one result found after {:.1} ms \
             (walk {:.1} ms)",
            first.unwrap().as_secs_f64() * 1000.0,
            all.as_secs_f64() * 1000.0,
            rare.as_secs_f64() * 1000.0,
            one.unwrap().as_secs_f64() * 1000.0,
            walk.as_secs_f64() * 1000.0,
        );

        // Frames while "score" streams in up to the 10,000 cap, after one warm-up search so
        // the result rows' glyphs are already rasterized (a one-off for any new text).
        let mut view = SearchView::default();
        let mut frames = Vec::new();
        let mut after = 0;
        let mut warm = true;
        view.query = q("Players");
        let start_at = Instant::now();
        while start_at.elapsed() < Duration::from_secs(30) {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(248.0, 900.0),
                )),
                ..Default::default()
            };
            let t = Instant::now();
            let out = ctx.run_ui(input, |ui| {
                view.ui(ui, &d.0, &HashMap::new);
            });
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            std::hint::black_box(prims);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if warm {
                if view.searched.is_some() && view.running.is_none() {
                    warm = false;
                    view.query = q("score");
                }
            } else if view.searched.as_ref().is_some_and(|s| s.0.text == "score") {
                frames.push(ms);
                // A few idle frames after the last result: the steady cost of the shown list.
                if view.running.is_none() {
                    after += 1;
                    if after == 10 {
                        break;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        println!("frames (ms): {frames:.1?}");
        let mut sorted = frames.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "search view while {} results stream in: {} frames, median {:.2} ms, max {:.2} ms",
            view.total,
            frames.len(),
            sorted[sorted.len() / 2],
            sorted[sorted.len() - 1]
        );
        assert!(
            first.unwrap() < Duration::from_millis(200),
            "the 200 ms gate"
        );
        assert!(sorted[sorted.len() - 1] < 16.0, "the 16 ms gate");
    }

    /// The view headless: types a query, waits for the debounce and the results, then
    /// collapses a file and opens a match with the keyboard.
    #[test]
    fn view_searches_shows_results_and_opens_a_match() {
        let d = temp("view");
        fs::write(d.0.join("a.luau"), "local hp = 1\nhp += 1\n").unwrap();
        fs::write(d.0.join("b.luau"), "print(hp)\n").unwrap();
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut view = SearchView::default();
        view.show(Some("hp".into()));
        let frame = |view: &mut SearchView, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut action = None;
            let mut out = ctx.run_ui(input, |ui| action = view.ui(ui, &d.0, &HashMap::new));
            out.textures_delta.clear();
            action
        };
        let t = Instant::now();
        while (view.searched.is_none() || view.running.is_some())
            && t.elapsed() < Duration::from_secs(10)
        {
            frame(&mut view, vec![]);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!((view.total, view.results.len()), (3, 2));
        let key = |k: egui::Key| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        view.want_tree_focus = true;
        frame(&mut view, vec![]);
        frame(&mut view, vec![key(egui::Key::ArrowDown)]);
        match frame(&mut view, vec![key(egui::Key::Enter)]) {
            Some(SearchAction::Open {
                path,
                line,
                col,
                len,
            }) => {
                assert_eq!((path, line, col, len), (d.0.join("a.luau"), 1, 7, 2));
            }
            _ => panic!("Enter on a match opens it"),
        }
        frame(&mut view, vec![key(egui::Key::Home), key(egui::Key::Space)]);
        frame(&mut view, vec![key(egui::Key::Space)]);
        assert!(
            view.collapsed.contains(&d.0.join("a.luau")),
            "Space collapses a file"
        );
        view.on_changed(&[d.0.join("b.luau")]);
        assert!(view.stale, "a changed result file offers Search again");
    }

    #[test]
    fn previews_cut_long_lines_and_trim_indentation() {
        let m = q("hp").matcher().unwrap().unwrap();
        let hits = search_text(&m, "\t\tlocal hp = 1\nx\n", 10);
        assert_eq!((hits[0].line, hits[0].col, hits[0].len), (1, 9, 2));
        assert_eq!(hits[0].preview, "local hp = 1");
        assert_eq!(&hits[0].preview[hits[0].hl.clone()], "hp");
        let long = format!("{}hp", "é".repeat(40));
        let h = &search_text(&m, &long, 10)[0];
        assert!(
            h.preview.starts_with('…') && h.preview.chars().count() == 1 + 12 + 2,
            "{}",
            h.preview
        );
        assert_eq!((h.col, &h.preview[h.hl.clone()]), (41, "hp"));
        assert_eq!(search_text(&m, "hp hp hp", 2).len(), 2, "limited");
    }

    #[test]
    fn searches_the_folder_with_ignores_globs_binaries_and_unsaved_text() {
        let d = temp("folder");
        let root = &d.0;
        fs::create_dir_all(root.join("src/out")).unwrap();
        fs::write(root.join(".gitignore"), "out/\n").unwrap();
        fs::write(root.join("src/a.luau"), "local hp = 1\nreturn hp\n").unwrap();
        fs::write(root.join("src/b.json"), "{\"hp\": 2}").unwrap();
        fs::write(root.join("src/out/gen.luau"), "hp").unwrap();
        fs::write(root.join("img.bin"), b"hp\0\0").unwrap();
        fs::write(root.join("open.luau"), "nothing on disk").unwrap();
        let dirty = HashMap::from([(root.join("open.luau"), "hp unsaved".to_owned())]);
        let (files, capped) = run_to_end(root, &q("hp"), "", "", dirty);
        let rels: Vec<String> = files.iter().map(|f| f.rel.replace('\\', "/")).collect();
        assert_eq!(rels, ["open.luau", "src/a.luau", "src/b.json"]);
        assert_eq!(files[1].hits.len(), 2);
        assert!(!capped);
        let (files, _) = run_to_end(root, &q("hp"), "*.luau", "open.*", HashMap::new());
        let rels: Vec<String> = files.iter().map(|f| f.rel.replace('\\', "/")).collect();
        assert_eq!(rels, ["src/a.luau"], "include and exclude globs");
        assert!(
            start(
                root,
                &q("hp"),
                "[",
                "",
                HashMap::new(),
                &egui::Context::default()
            )
            .is_err()
        );
    }

    #[test]
    fn stops_at_the_cap() {
        let d = temp("cap");
        for i in 0..3 {
            fs::write(d.0.join(format!("{i}.txt")), "x\n".repeat(MAX_MATCHES / 2)).unwrap();
        }
        let (files, capped) = run_to_end(&d.0, &q("x"), "", "", HashMap::new());
        assert!(capped);
        assert_eq!(
            files.iter().map(|f| f.hits.len()).sum::<usize>(),
            MAX_MATCHES
        );
    }

    #[test]
    fn replaces_in_open_buffers_and_on_disk() {
        let d = temp("replace");
        let open = d.0.join("open.luau");
        let closed = d.0.join("closed.luau");
        fs::write(&open, "hp = hp\r\n").unwrap();
        fs::write(&closed, "local hp\rhp").unwrap();
        let mut e = Editors::new();
        e.open(&open).unwrap();
        let re = Query {
            text: r"\bh(p)\b".into(),
            case: true,
            regex: true,
            ..Default::default()
        };
        let m = re.matcher().unwrap().unwrap();
        let (n, f, errors) =
            replace_in_files(&mut e, &[open.clone(), closed.clone()], &m, "health_$1");
        assert_eq!((n, f, errors.len()), (4, 2, 0));
        assert_eq!(e.bufs[0].text.text(), "health_p = health_p\r\n");
        assert!(e.bufs[0].dirty);
        assert_eq!(
            fs::read_to_string(&open).unwrap(),
            "hp = hp\r\n",
            "open files are not written"
        );
        assert_eq!(
            fs::read_to_string(&closed).unwrap(),
            "local health_p\rhealth_p"
        );
        e.bufs[0].text.undo();
        assert_eq!(e.bufs[0].text.text(), "hp = hp\r\n", "one undo step");
    }
}
