//! The Problems tab (design §4.27, ADR 0012 decision 6): every language server's diagnostics
//! for the folder, grouped by file, and F8 / Shift+F8 through them while the tab is shown.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CursorIcon, EventFilter, Id, Key, Rect, ScrollArea, Sense, Ui, pos2, vec2,
};
use lsp_types::{Diagnostic, DiagnosticSeverity, NumberOrString};

use crate::lsp::Lsp;
use crate::output::{self, BottomTabs, HEADER_H};
use crate::paint;
use crate::theme;

const ROW_H: f32 = theme::TREE_ROW;

/// Where a problem points: a file and a 1-based line and column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jump {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
}

/// (error, warning) counts over `lsp`'s diagnostics.
pub fn counts(lsp: &Lsp) -> (usize, usize) {
    let mut e = 0;
    let mut w = 0;
    for list in lsp.all_diagnostics().values() {
        for d in list {
            match d.severity {
                Some(DiagnosticSeverity::WARNING) => w += 1,
                Some(DiagnosticSeverity::ERROR) | None => e += 1,
                _ => {}
            }
        }
    }
    (e, w)
}

/// One row of the flattened tree.
enum Row<'a> {
    File { path: &'a Path, count: usize },
    Problem { path: &'a Path, d: &'a Diagnostic },
}

/// The tab's state: which files are collapsed, the keyboard cursor, the last jump.
pub struct ProblemsView {
    id: Id,
    collapsed: HashSet<PathBuf>,
    /// The row under the keyboard cursor, as (file, problem index in that file or `None`).
    cursor: Option<(PathBuf, Option<usize>)>,
    /// The problem F8 reached last, as (file, index).
    last: Option<(PathBuf, usize)>,
    want_focus: bool,
}

impl Default for ProblemsView {
    fn default() -> Self {
        ProblemsView {
            id: Id::unique("problems"),
            collapsed: HashSet::new(),
            cursor: None,
            last: None,
            want_focus: false,
        }
    }
}

fn jump_of(path: &Path, d: &Diagnostic) -> Jump {
    // shortcut: the column counts UTF-16 units as chars, off by one per astral char before
    // it on that line; convert through the buffer if that shows up.
    Jump {
        path: path.to_path_buf(),
        line: d.range.start.line as usize + 1,
        col: d.range.start.character as usize + 1,
    }
}

/// Every problem in order: files by path, problems by position.
fn sorted(lsp: &Lsp) -> Vec<(&Path, Vec<&Diagnostic>)> {
    lsp.all_diagnostics()
        .into_iter()
        .map(|(p, mut list)| {
            list.sort_by_key(|d| (d.range.start.line, d.range.start.character));
            (p, list)
        })
        .collect()
}

impl ProblemsView {
    pub fn id(&self) -> Id {
        self.id
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// F8 (`dir` 1) / Shift+F8 (-1): the next or previous problem, wrapping.
    pub fn step(&mut self, lsp: &Lsp, dir: i32) -> Option<Jump> {
        let all: Vec<(&Path, &Diagnostic, usize)> = sorted(lsp)
            .into_iter()
            .flat_map(|(p, list)| list.into_iter().enumerate().map(move |(i, d)| (p, d, i)))
            .collect();
        if all.is_empty() {
            return None;
        }
        let at = self
            .last
            .as_ref()
            .and_then(|(p, i)| all.iter().position(|(q, _, j)| q == p && j == i));
        let n = all.len() as i64;
        let pick = match at {
            Some(a) => (a as i64 + i64::from(dir)).rem_euclid(n) as usize,
            None if dir > 0 => 0,
            None => all.len() - 1,
        };
        let (p, d, i) = all[pick];
        self.last = Some((p.to_path_buf(), i));
        self.cursor = Some((p.to_path_buf(), Some(i)));
        Some(jump_of(p, d))
    }

    /// The whole tab: sheet, header (tabs and counts), the tree or its empty state. Returns
    /// a problem to jump to.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        lsp: &Lsp,
        root: Option<&Path>,
        tabs: &mut BottomTabs,
    ) -> Option<Jump> {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        output::sheet(&painter, rect);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        output::bottom_tabs(ui, header, tabs);
        let (errors, warnings) = counts(lsp);
        header_counts(&painter, header, warnings, errors);

        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let focus = ui.interact(body, self.id, Sense::focusable_noninteractive());
        if std::mem::take(&mut self.want_focus) {
            focus.request_focus();
        }
        let files = sorted(lsp);
        if files.is_empty() {
            let c = body.center();
            painter.text(
                c - vec2(0.0, if lsp.any_running() { 0.0 } else { 10.0 }),
                Align2::CENTER_CENTER,
                "No problems",
                theme::ui_font(theme::BODY),
                theme::TEXT_PRIMARY(),
            );
            if !lsp.any_running() {
                painter.text(
                    c + vec2(0.0, 10.0),
                    Align2::CENTER_CENTER,
                    "Problems from language servers show here.",
                    theme::ui_font(theme::SMALL),
                    theme::TEXT_MUTED(),
                );
            }
            return None;
        }
        let mut rows = Vec::new();
        for (p, list) in &files {
            rows.push(Row::File {
                path: p,
                count: list.len(),
            });
            if !self.collapsed.contains(*p) {
                rows.extend(list.iter().map(|d| Row::Problem { path: p, d }));
            }
        }
        let mut jump = None;
        if focus.has_focus() {
            let filter = EventFilter {
                vertical_arrows: true,
                horizontal_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(self.id, filter));
            jump = self.keys(ui, &rows, &files);
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        ScrollArea::vertical()
            .id_salt("problems-rows")
            .auto_shrink([false; 2])
            .show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
                for row in &rows[range] {
                    if let Some(j) = self.row_ui(ui, row, root, &files, focus.has_focus()) {
                        jump = Some(j);
                    }
                }
            });
        jump
    }

    /// The index of `row` in its file, for a problem row.
    fn index_in(files: &[(&Path, Vec<&Diagnostic>)], path: &Path, d: &Diagnostic) -> Option<usize> {
        files
            .iter()
            .find(|(p, _)| *p == path)
            .and_then(|(_, list)| list.iter().position(|x| std::ptr::eq(*x, d)))
    }

    fn row_ui(
        &mut self,
        ui: &mut Ui,
        row: &Row,
        root: Option<&Path>,
        files: &[(&Path, Vec<&Diagnostic>)],
        focused: bool,
    ) -> Option<Jump> {
        let (rect, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let p = ui.painter();
        let cy = rect.center().y;
        let me = match row {
            Row::File { path, .. } => (path.to_path_buf(), None),
            Row::Problem { path, d } => (path.to_path_buf(), Self::index_in(files, path, d)),
        };
        if focused && self.cursor.as_ref() == Some(&me) {
            p.rect_filled(rect, 0.0, theme::BG_PILL());
        } else if resp.hovered() {
            p.rect_filled(rect, 0.0, theme::BG_RAISED());
        }
        match row {
            Row::File { path, count } => {
                let x = rect.left() + 12.0;
                let open = !self.collapsed.contains(*path);
                paint::chevron(p, pos2(x + 4.0, cy), open, theme::TEXT_GUTTER());
                paint::file_glyph(p, pos2(x + 18.0, cy), paint::FileGlyph::for_path(path));
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let g = p.layout_no_wrap(
                    name.into_owned(),
                    theme::ui_font(theme::BODY),
                    theme::TEXT_PRIMARY(),
                );
                let nx = x + 28.0;
                let nw = g.size().x;
                p.galley(pos2(nx, cy - g.size().y / 2.0), g, theme::TEXT_PRIMARY());
                if let Some(folder) = path
                    .parent()
                    .and_then(|f| root.and_then(|r| f.strip_prefix(r).ok()))
                    .filter(|f| !f.as_os_str().is_empty())
                {
                    p.text(
                        pos2(nx + nw + 8.0, cy),
                        Align2::LEFT_CENTER,
                        folder.display().to_string(),
                        theme::ui_font(theme::CAPTION),
                        theme::TEXT_MUTED(),
                    );
                }
                let g = p.layout_no_wrap(
                    count.to_string(),
                    theme::ui_font(11.0),
                    theme::TEXT_SECONDARY(),
                );
                let pill = Rect::from_center_size(
                    pos2(rect.right() - 16.0 - g.size().x / 2.0, cy),
                    vec2(g.size().x + 12.0, 16.0),
                );
                p.rect_filled(pill, 8.0, theme::BG_RAISED());
                p.galley(pill.center() - g.size() / 2.0, g, theme::TEXT_SECONDARY());
                if resp.clicked() {
                    self.toggle(path);
                    self.cursor = Some(me);
                }
                None
            }
            Row::Problem { path, d } => {
                let x = rect.left() + 34.0;
                let glyph = pos2(x + 4.0, cy);
                let main = match d.severity {
                    Some(DiagnosticSeverity::WARNING) => {
                        paint::warn_glyph(p, glyph);
                        theme::TEXT_CODE()
                    }
                    Some(DiagnosticSeverity::INFORMATION) | Some(DiagnosticSeverity::HINT) => {
                        p.circle_stroke(glyph, 3.0, egui::Stroke::new(1.2, theme::TEXT_MUTED()));
                        theme::TEXT_SECONDARY()
                    }
                    _ => {
                        paint::error_glyph(p, glyph);
                        theme::TEXT_CODE()
                    }
                };
                let mut job = LayoutJob::default();
                let msg = d.message.lines().next().unwrap_or_default();
                job.append(msg, 0.0, TextFormat::simple(theme::ui_font(12.5), main));
                let code = match &d.code {
                    Some(NumberOrString::String(s)) => Some(s.clone()),
                    Some(NumberOrString::Number(n)) => Some(n.to_string()),
                    None => None,
                };
                let tail = [d.source.clone(), code]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ");
                let at = format!("{}:{}", d.range.start.line + 1, d.range.start.character + 1);
                let small = TextFormat::simple(theme::ui_font(theme::SMALL), theme::TEXT_MUTED());
                if !tail.is_empty() {
                    job.append(&format!("  {tail}"), 0.0, small.clone());
                }
                job.append(&format!("  {at}"), 0.0, small);
                job.wrap.max_width = rect.right() - x - 22.0;
                job.wrap.max_rows = 1;
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter()
                    .galley(pos2(x + 14.0, cy - g.size().y / 2.0), g, theme::TEXT_CODE());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let resp = resp.on_hover_text(d.message.clone());
                if resp.clicked() {
                    self.cursor = Some(me.clone());
                    if let (_, Some(i)) = me {
                        self.last = Some((path.to_path_buf(), i));
                    }
                    return Some(jump_of(path, d));
                }
                None
            }
        }
    }

    fn toggle(&mut self, path: &Path) {
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_path_buf());
        }
    }

    /// Up and Down move, Enter jumps, Left/Right/Space collapse and expand (§7 tree keys).
    fn keys(&mut self, ui: &Ui, rows: &[Row], files: &[(&Path, Vec<&Diagnostic>)]) -> Option<Jump> {
        let key_of = |r: &Row| match r {
            Row::File { path, .. } => (path.to_path_buf(), None),
            Row::Problem { path, d } => (path.to_path_buf(), Self::index_in(files, path, d)),
        };
        let at = self
            .cursor
            .as_ref()
            .and_then(|c| rows.iter().position(|r| key_of(r) == *c));
        let pressed = |k| ui.input(|i| i.key_pressed(k));
        let mut jump = None;
        if pressed(Key::ArrowDown) {
            let i = at.map_or(0, |a| (a + 1).min(rows.len() - 1));
            self.cursor = Some(key_of(&rows[i]));
        } else if pressed(Key::ArrowUp) {
            let i = at.map_or(0, |a| a.saturating_sub(1));
            self.cursor = Some(key_of(&rows[i]));
        } else if let Some(a) = at {
            match &rows[a] {
                Row::File { path, .. } => {
                    let open = !self.collapsed.contains(*path);
                    if (pressed(Key::ArrowLeft) && open)
                        || (pressed(Key::ArrowRight) && !open)
                        || pressed(Key::Space)
                    {
                        self.toggle(path);
                    }
                }
                Row::Problem { path, d } => {
                    if pressed(Key::Enter) {
                        if let (_, Some(i)) = key_of(&rows[a]) {
                            self.last = Some((path.to_path_buf(), i));
                        }
                        jump = Some(jump_of(path, d));
                    } else if pressed(Key::ArrowLeft) {
                        self.cursor = Some((path.to_path_buf(), None));
                    }
                }
            }
        }
        jump
    }
}

/// `{w} warning(s) · {e} error(s)`, right-aligned (§4.13 format).
fn header_counts(p: &egui::Painter, header: Rect, warnings: usize, errors: usize) {
    let small = theme::ui_font(theme::SMALL);
    let part = |n: usize, one: &str, many: &str, c: Color32| {
        let colour = if n == 0 { theme::TEXT_MUTED() } else { c };
        (format!("{n} {}", if n == 1 { one } else { many }), colour)
    };
    let (w, wc) = part(warnings, "warning", "warnings", theme::WARN());
    let (e, ec) = part(errors, "error", "errors", theme::ERROR());
    let mut job = LayoutJob::default();
    job.append(&w, 0.0, TextFormat::simple(small.clone(), wc));
    job.append(
        " · ",
        0.0,
        TextFormat::simple(small.clone(), theme::TEXT_MUTED()),
    );
    job.append(&e, 0.0, TextFormat::simple(small, ec));
    let g = p.layout_job(job);
    p.galley(
        pos2(
            header.right() - 12.0 - g.size().x,
            header.center().y - g.size().y / 2.0,
        ),
        g,
        theme::TEXT_MUTED(),
    );
}
