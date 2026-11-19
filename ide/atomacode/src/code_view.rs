//! The code view (ADR 0006, docs/ATOMACODE_DESIGN.md §4.12): a custom egui widget over a
//! [`Document`].
//!
//! Only visible lines are lexed, laid out and painted, and of a line over [`LONG_LINE`] chars
//! only its part on screen (B3). Lexing is cached per line and
//! invalidated from the first changed line ([`Document::changed_from`]); galleys are
//! cached by egui's galley cache, keyed by the line's layout job. Every key and mouse action
//! becomes a [`Document`] edit or selection change.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::output::IMEOutput;
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{
    Align2, CursorIcon, Event, EventFilter, FontId, Galley, IMEPurpose, Id, ImeEvent, Key,
    Modifiers, Pos2, Rect, Response, ScrollArea, Sense, Ui, Vec2, pos2, vec2,
};
use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;

use crate::buffer::{ChangeSet, Document, EditKind, Selection, Selections};
use crate::editing;
use crate::luau::{self, LexState, Tok};
use crate::theme;

/// The height of a line of code, from `[editor] font_size`.
fn line_h() -> f32 {
    theme::code_line()
}
/// Space above the first line, and between the gutter and the text (§3.4).
const MARGIN: f32 = 8.0;
/// The jump-marker lane at the gutter's left edge.
const LANE: f32 = 4.0;
/// The fold chevrons' column, between the line numbers and the text (§4.29).
const CHEVRON_W: f32 = 12.0;
/// The room the vertical scroll bar takes, kept free of wrapped text.
const SCROLL_BAR: f32 = 10.0;
/// The minimap: its width, the height of a line in it, and the width of a char.
const MINIMAP_W: f32 = 96.0;
const MAP_ROW: f32 = 2.0;
const MAP_CHAR: f32 = 1.0;
/// Lexing time per frame; lines past it are drawn plain until later frames lex them.
const LEX_BUDGET: Duration = Duration::from_millis(4);
/// A line longer than this many chars is laid out and painted only where it is on screen
/// (B3, ADR 0006 amended 2026-11-16), its columns placed by the advance of `0`. It is VS
/// Code's `editor.stopRenderingLineAfter`. Below it a line is one galley: at most about
/// 800 KB of vertices (80 bytes a glyph), which egui caches and draws whole.
pub(crate) const LONG_LINE: usize = 10_000;
/// A long line's slice is cut at multiples of this many chars, at least half of it past each
/// side of the view, so it stays the same, and egui's galley cache keeps it, while the view
/// moves within it.
const SLICE: usize = 1_024;
/// How many lines a click or Ctrl+Home/End must move the caret for Go back to return to
/// where it was (§7). Arrow keys and PageUp/PageDown never count.
pub const NAV_LINES: usize = 10;

/// What turns a line into tokens: AtomaCode's own Luau lexer, an extension's grammar, or
/// nothing, for a file of no known language (ADR 0020 decision 6).
pub enum Lexer {
    Luau,
    Grammar(Box<crate::grammar::Lexer>),
    Plain,
}

/// The lexer state between two lines.
#[derive(Clone, PartialEq)]
enum State {
    Luau(LexState),
    Grammar(crate::grammar::State),
    Plain,
}

/// One lexed line: where each token ends (starts follow from the previous end) and the
/// lexer state the next line starts from, with what it was lexed from, so an unchanged line
/// with the same start state is reused instead of lexed again.
struct LexedLine {
    spans: Vec<(u32, Tok)>,
    end: State,
    start: State,
    hash: u64,
}

/// View state for one open document: lexing cache, scroll requests, focus and jump band.
pub struct CodeView {
    id: Id,
    lexer: Lexer,
    lines: Vec<LexedLine>,
    /// The document revision `valid` was last brought up to. Each view keeps its own, so
    /// two views of one document both see every change (ADR 0022).
    seen: u64,
    /// `lines[..valid]` match the document; entries past it are stale and reused in place.
    /// shortcut: an edit far above the viewport (an agent edit, replace-all) re-lexes every
    /// line between it and the viewport in one frame, about 15 ms per 100k lines. Add
    /// state-convergence (stop when a re-lexed line's end state matches the old one) if that
    /// shows up in practice.
    valid: usize,
    /// Widest line laid out so far, in points; after an edit, the widest visible one.
    max_width: f32,
    /// The jump band: (zero-based line, document revision when jumped). Cleared by any edit.
    jump: Option<(usize, u64)>,
    /// Scroll offsets (x, y) to apply on the next frame.
    scroll: (Option<f32>, Option<f32>),
    want_focus: bool,
    /// x of the primary caret kept across Up/Down/PageUp/PageDown.
    preferred_x: Option<f32>,
    /// The last viewport size, for PageUp/PageDown and centring jumps.
    view_size: Vec2,
    scratch: Vec<(Range<usize>, Tok)>,
    /// Find matches to outline (§4.21), sorted char ranges.
    highlights: Vec<Range<usize>>,
    /// Decorations from outside the editor (ADR 0012 decision 6): today diagnostics'
    /// squiggles, later the git gutter (M9) and breakpoints (M12).
    pub decorations: Decorations,
    /// The primary caret's screen rect, while focused, for popups next to it (§4.28).
    pub caret_screen: Option<Rect>,
    /// The char under the mouse pointer and the pointer's position, while it is over the
    /// code (hover cards, §4.28).
    pub hovered: Option<(usize, Pos2)>,
    /// A Ctrl+Click (Cmd on macOS) this frame, at this char: go to definition.
    pub ctrl_click: Option<usize>,
    /// Where the primary caret was before a click or Ctrl+Home/End this frame moved it more
    /// than [`NAV_LINES`] lines: Go back returns there (§7). The editor takes it.
    pub nav_from: Option<usize>,
    /// A click this frame in the strip left of the line numbers, at this 0-based line: it
    /// sets or clears a breakpoint (ADR 0021 decision 7).
    pub gutter_click: Option<usize>,
    /// Scroll the primary caret into view on the next frame (find, reload).
    reveal: bool,
    /// The vertical scroll offset last shown, for session restore.
    top: f32,
    /// The comment syntax Ctrl+/ and Shift+Alt+A use, set from the file's type (§4.29).
    pub comments: editing::Comments,
    /// A message for the status bar from this frame's keys, such as a refused Ctrl+/. The
    /// app takes it.
    pub note: Option<String>,
    /// How Enter indents and what a typed closer steps out of, set from the file's type.
    pub indent: editing::Indent,
    /// The name screen readers give the view: the file's name.
    pub label: String,
    /// A Shift+Alt drag's start: (line, x from the text origin).
    column_from: Option<(usize, f32)>,
    /// The folded ranges and the row map (§4.29).
    pub folds: crate::folds::Folds,
    /// The language server's folding ranges as (header, last line); `None` folds by
    /// indentation.
    pub fold_ranges: Option<Vec<(usize, usize)>>,
    /// The language server's semantic colours (M12), or None before its first answer.
    pub semantic: Option<Arc<Semantic>>,
    /// The `⋯` markers drawn last frame and their header lines: a click opens the fold.
    markers: Vec<(Rect, usize)>,
    /// The gutter's width last frame, for clicks on its chevrons.
    gutter_w: f32,
    /// When this frame's lexing stops (`lex_to`).
    lex_deadline: Option<Instant>,
    /// The IME's uncommitted text, drawn at the caret.
    preedit: Option<String>,
    /// An edit happened: the width shrinks to the widest visible line after the next paint.
    shrink: bool,
    /// Events from a menu command (§4.32), handled with the next frame's own.
    queued: Vec<Event>,
    /// The tab stops of the snippet last inserted, while the caret is still in it (§4.28).
    pub snippet: Option<editing::Stops>,
    pub options: ViewOptions,
    /// Soft wrap's rows, while it is on.
    wrap: Option<Wrap>,
    /// This frame's viewport (content coordinates), the text origin's x in it and the
    /// advance of `0`: where a long line's slice is cut.
    viewport: Rect,
    text_x: f32,
    advance: f32,
}

/// Soft wrap (ADR 0006, amended 2026-11-15): how many screen rows each line takes at the
/// width the text wraps at, and where each folded row starts, counted in screen rows.
///
/// A line's rows are estimated from its length until it is laid out; the layout corrects
/// them. Painting, the mouse and Up and Down work in screen rows.
struct Wrap {
    /// The text's width in points, and in chars of the advance of `0`.
    width: f32,
    cols: usize,
    /// Per document line, its screen rows.
    rows: Vec<u32>,
    /// The document revision `rows` follow.
    seen: u64,
    /// Per folded row, the screen rows before it; one more entry for the end.
    starts: Vec<u32>,
    /// The hidden ranges `starts` was made with, and whether a line's rows changed since.
    folded: Vec<(usize, usize)>,
    stale: bool,
}

/// What a view follows from the `[editor]` settings (ADR 0023). The editors give every view
/// the settings' values before it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewOptions {
    /// The numbers in the gutter.
    pub line_numbers: bool,
    /// The band on the caret's line.
    pub highlight_line: bool,
    /// An opening bracket or quote adds its closer (§4.29).
    pub auto_close: bool,
    /// Long lines wrap at the view's width (ADR 0006, amended 2026-11-15).
    pub wrap: bool,
    /// The minimap: the whole file, small, at the view's right edge.
    pub minimap: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        ViewOptions {
            line_numbers: true,
            highlight_line: true,
            auto_close: true,
            wrap: false,
            minimap: false,
        }
    }
}

/// What other parts of AtomaCode draw over the code.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decorations {
    /// Wavy underlines (§4.28): char ranges sorted by start, and their colour. An empty
    /// range underlines the char after it.
    pub squiggles: Vec<(Range<usize>, egui::Color32)>,
    /// The 0-based line whose gutter shows the code-action light bulb (§4.28).
    pub bulb: Option<usize>,
    /// Lines changed against git's index (ADR 0014 decision 4): 0-based line ranges, sorted.
    pub git: Vec<(Range<usize>, crate::git::Mark)>,
    /// The last test run's outcome for the tests declared in this file (ADR 0021 decision 6):
    /// the 0-based line of each declaration.
    pub tests: Vec<(usize, crate::testrun::Outcome)>,
    /// The 0-based lines with a breakpoint, in order, and the line the debugged program is
    /// stopped at (ADR 0021 decision 7).
    pub breakpoints: Vec<usize>,
    pub stopped: Option<usize>,
    /// Lines tinted across the view, over the caret's band, under the selection and text: a
    /// conflicted file's conflict blocks (§4.31). 0-based line ranges, sorted, and their translucent colour.
    pub bands: Vec<(Range<usize>, egui::Color32)>,
    /// Lines an agent changed a moment ago (ADR 0028), tinted like `bands` and drawn when no
    /// band covers the line.
    pub live: Vec<(Range<usize>, egui::Color32)>,
}

/// A fold chevron centred at `c`: pointing right when folded, down when open (§4.29).
fn chevron(painter: &egui::Painter, c: Pos2, folded: bool) {
    let stroke = egui::Stroke::new(1.2, theme::TEXT_GUTTER());
    let pts = if folded {
        vec![
            c + vec2(-1.5, -3.5),
            c + vec2(2.0, 0.0),
            c + vec2(-1.5, 3.5),
        ]
    } else {
        vec![
            c + vec2(-3.5, -1.5),
            c + vec2(0.0, 2.0),
            c + vec2(3.5, -1.5),
        ]
    };
    painter.add(egui::Shape::line(pts, stroke));
}

/// A wavy underline from `x0` to `x1` at `y`: 2px amplitude, 4px period.
fn squiggle(painter: &egui::Painter, x0: f32, x1: f32, y: f32, colour: egui::Color32) {
    let mut pts = Vec::new();
    let mut x = x0;
    let mut up = true;
    while x < x1 {
        pts.push(pos2(x, if up { y } else { y + 2.0 }));
        x += 2.0;
        up = !up;
    }
    pts.push(pos2(x1, if up { y } else { y + 2.0 }));
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.2, colour)));
}

/// The 1-based (line, column in chars) of the primary caret, for the status bar (§4.2).
pub fn caret(doc: &Document) -> (usize, usize) {
    let rope = doc.rope();
    let head = doc.selections().primary().head;
    let line = rope.char_to_line(head);
    (line + 1, head - rope.line_to_char(line) + 1)
}

impl CodeView {
    pub fn new(id: Id) -> Self {
        CodeView {
            id,
            lexer: Lexer::Luau,
            lines: Vec::new(),
            seen: 0,
            valid: 0,
            max_width: 0.0,
            jump: None,
            scroll: (None, None),
            want_focus: false,
            preferred_x: None,
            view_size: vec2(800.0, 600.0),
            scratch: Vec::new(),
            highlights: Vec::new(),
            decorations: Decorations::default(),
            caret_screen: None,
            hovered: None,
            ctrl_click: None,
            nav_from: None,
            gutter_click: None,
            reveal: false,
            top: 0.0,
            // Luau's, as the lexer and indent below.
            comments: editing::Comments {
                line: Some("--".into()),
                block: Some(("--[[".into(), "]]".into())),
            },
            note: None,
            indent: editing::Indent::Luau,
            label: "Code".into(),
            column_from: None,
            folds: Default::default(),
            fold_ranges: None,
            semantic: None,
            markers: Vec::new(),
            gutter_w: 0.0,
            lex_deadline: None,
            preedit: None,
            shrink: false,
            queued: Vec::new(),
            snippet: None,
            options: ViewOptions::default(),
            wrap: None,
            viewport: Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
            text_x: 0.0,
            advance: 8.0,
        }
    }

    /// The screen row a folded row starts at: itself without wrap.
    fn screen_row(&self, row: usize) -> usize {
        match &self.wrap {
            Some(w) => w.starts.get(row).map_or(row, |s| *s as usize),
            None => row,
        }
    }

    /// The y (from the text origin) of folded row `row`.
    fn row_y(&self, row: usize) -> f32 {
        self.screen_row(row) as f32 * line_h()
    }

    /// The folded row whose screen rows hold screen row `screen`, and the row within it.
    fn row_of_screen(&self, screen: usize, n_rows: usize) -> (usize, usize) {
        let last = n_rows.saturating_sub(1);
        match &self.wrap {
            Some(w) => {
                let row = w
                    .starts
                    .partition_point(|s| *s as usize <= screen)
                    .saturating_sub(1);
                let row = row.min(last);
                (row, screen.saturating_sub(w.starts[row] as usize))
            }
            None => (screen.min(last), 0),
        }
    }

    /// The screen rows of document line `l`: 1 without wrap.
    fn line_rows(&self, l: usize) -> usize {
        self.wrap
            .as_ref()
            .and_then(|w| w.rows.get(l))
            .map_or(1, |r| *r as usize)
    }

    /// Soft wrap's rows for this frame: lines from the first one changed are estimated again
    /// (all of them when the width changed); where each folded row starts, every frame.
    fn sync_wrap(&mut self, doc: &Document, width: f32, advance: f32) {
        if !self.options.wrap {
            self.wrap = None;
            return;
        }
        let rope = doc.rope();
        let n = rope.len_lines();
        let width = width.max(advance * 8.0);
        let from = match &self.wrap {
            Some(w) if (w.width - width).abs() < 0.5 && w.seen == doc.revision() => n,
            Some(w) if (w.width - width).abs() < 0.5 => match doc.changed_from(w.seen) {
                Some(Some(c)) => rope.char_to_line(c.min(rope.len_chars())),
                Some(None) => n,
                None => 0,
            },
            _ => 0,
        };
        let w = self.wrap.get_or_insert_with(|| Wrap {
            width,
            cols: 1,
            rows: Vec::new(),
            seen: 0,
            starts: Vec::new(),
            folded: Vec::new(),
            stale: true,
        });
        w.width = width;
        w.seen = doc.revision();
        // shortcut: lines are counted as chars of one width, tabs as one; the layout corrects
        // a line once it is on screen. Count widths per char if wrapped rows jump while
        // scrolling. A long line wraps by this count (`Long`).
        let cols = (width / advance).floor().max(1.0) as usize;
        // A new advance (the font's size) with the same width: every line again.
        let from = if w.cols == cols { from.min(n) } else { 0 };
        w.cols = cols;
        if from < n || w.rows.len() != n {
            w.rows.truncate(from);
            w.rows
                .extend(rope.lines_at(from).take(n - from).map(|line| {
                    let chars = line.len_chars();
                    chars.saturating_sub(1).div_ceil(cols).max(1) as u32
                }));
            w.stale = true;
        }
        // Where each row starts: again only when a line's rows or the folds changed.
        if !w.stale && w.folded == self.folds.hidden_lines() {
            return;
        }
        w.stale = false;
        w.folded = self.folds.hidden_lines().to_vec();
        let n_rows = self.folds.rows(n);
        w.starts.clear();
        let mut at = 0u32;
        for row in 0..n_rows {
            w.starts.push(at);
            at += w.rows.get(self.folds.line_of(row)).copied().unwrap_or(1);
        }
        w.starts.push(at);
    }

    /// Does `event` on the next frame as if it came from the keyboard, and takes the focus:
    /// the Edit menu's Undo, Cut and the like (§4.32).
    pub fn queue(&mut self, event: Event) {
        self.queued.push(event);
        self.want_focus = true;
    }

    /// The Edit menu's Toggle block comment: Shift+Alt+A queued, the key `key()` matches.
    pub fn queue_block_comment(&mut self) {
        self.queue(Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::SHIFT | Modifiers::ALT,
        });
    }

    /// Ctrl+/ (`block` false) or Shift+Alt+A (`block` true) with the file's comment syntax
    /// (§4.29). Ctrl+/ takes the line token, else wraps each line in the block pair. A
    /// refusal goes to `note`, and nothing changes.
    pub fn comment(&mut self, doc: &mut Document, block: bool, now: f64) {
        let c = &self.comments;
        let done = match (block, &c.line, &c.block) {
            (false, Some(t), _) => {
                editing::toggle_comment(doc, t, now);
                Ok(())
            }
            (false, None, Some((o, cl))) => editing::toggle_line_blocks(doc, o, cl, now),
            (true, _, Some((o, cl))) => editing::toggle_block_comment(doc, o, cl, now),
            (true, Some(_), None) => Err(format!(
                "{} has no block comments. Ctrl+/ comments out lines.",
                self.label
            )),
            _ => Err(format!(
                "Atoma Code doesn't know how {} comments. Install its language extension.",
                self.label
            )),
        };
        self.note = done.err();
    }

    /// The widget id: it has keyboard focus while the editor does.
    pub fn id(&self) -> Id {
        self.id
    }

    /// Colours the text with `lexer` from now on; every line is lexed again.
    pub fn set_lexer(&mut self, lexer: Lexer) {
        self.lexer = lexer;
        self.lines.clear();
        self.valid = 0;
    }

    /// What colours this view: `"luau"`, `"grammar"` or `"plain"`.
    #[cfg(test)]
    pub fn lexer_kind(&self) -> &'static str {
        match self.lexer {
            Lexer::Luau => "luau",
            Lexer::Grammar(_) => "grammar",
            Lexer::Plain => "plain",
        }
    }

    /// The find matches to outline: sorted, non-overlapping char ranges.
    pub fn set_highlights(&mut self, ranges: Vec<Range<usize>>) {
        if !(ranges.is_empty() && self.highlights.is_empty()) {
            self.highlights = ranges;
        }
    }

    /// The colour class of the token at char `at`, once its line has been lexed. It tells a
    /// keyword from the same word inside a string or a comment.
    pub fn tok_at(&self, rope: &Rope, at: usize) -> Option<Tok> {
        let at = at.min(rope.len_chars());
        let l = rope.char_to_line(at);
        if l >= self.valid {
            return None;
        }
        let line = rope.line(l);
        let col = (at - rope.line_to_char(l)).min(line.len_chars());
        let byte = line.char_to_byte(col) as u32;
        let spans = &self.lines.get(l)?.spans;
        spans.iter().find(|(end, _)| byte < *end).map(|(_, t)| *t)
    }

    /// Whether the char at `at` is in a string or a comment, once its line has been lexed.
    /// A colour theme's tokens carry no class, so under one nothing counts as text.
    fn in_text(&self, rope: &Rope, at: usize) -> bool {
        matches!(self.tok_at(rope, at), Some(Tok::Str | Tok::Comment))
    }

    /// Whether line `l` starts a fold range: the server's, else the next non-blank line is
    /// indented deeper.
    fn starts_fold(&self, rope: &Rope, l: usize) -> bool {
        match &self.fold_ranges {
            Some(rs) => rs.iter().any(|&(a, b)| a == l && b > a),
            None => crate::folds::starts_indent_fold(rope, l),
        }
    }

    /// Folds the range that starts at line `l`, or opens it when it is folded.
    fn toggle_fold(&mut self, doc: &mut Document, l: usize) {
        if self.folds.is_folded_header(l) {
            self.folds.unfold(doc, l);
            return;
        }
        let last = match &self.fold_ranges {
            Some(rs) => rs.iter().find(|&&(a, _)| a == l).map(|&(_, b)| b),
            None => crate::folds::indent_range(doc.rope(), l),
        };
        if let Some(last) = last {
            self.folds.fold(doc, l, last);
            self.hide_carets(doc);
        }
    }

    /// Carets a fold just hid go to the end of its header line.
    fn hide_carets(&mut self, doc: &mut Document) {
        let rope = doc.rope();
        let mut sels: Vec<Selection> = doc.selections().iter().copied().collect();
        let mut moved = false;
        for s in &mut sels {
            let mut l = rope.char_to_line(s.head);
            if self.folds.is_hidden(l) {
                while l > 0 && self.folds.is_hidden(l) {
                    l -= 1;
                }
                *s = Selection::caret(line_range(rope, l).end);
                moved = true;
            }
        }
        if moved {
            let primary = doc.selections().primary_index();
            doc.set_selections(Selections::new(sels, primary));
        }
    }

    /// Ctrl+Shift+[: folds the innermost range around the primary caret's line.
    pub fn fold_at_caret(&mut self, doc: &mut Document) {
        self.folds.sync(doc);
        let rope = doc.rope();
        let l = rope.char_to_line(doc.selections().primary().head);
        if let Some((h, last)) = crate::folds::innermost(rope, l, self.fold_ranges.as_deref()) {
            self.folds.fold(doc, h, last);
            self.hide_carets(doc);
        }
    }

    /// Ctrl+Shift+]: opens the fold at the primary caret's line.
    pub fn unfold_at_caret(&mut self, doc: &mut Document) {
        self.folds.sync(doc);
        let l = doc.rope().char_to_line(doc.selections().primary().head);
        self.folds.unfold(doc, l);
    }

    /// `Fold all`: every top-level range.
    pub fn fold_all(&mut self, doc: &mut Document) {
        let ranges = crate::folds::top_level(doc.rope(), self.fold_ranges.as_deref());
        self.folds.fold_many(doc, &ranges);
        self.hide_carets(doc);
    }

    /// `Unfold all`.
    pub fn unfold_all(&mut self, doc: &Document) {
        self.folds.clear(doc.rope());
    }

    /// Scrolls the primary caret into view on the next frame.
    pub fn reveal_caret(&mut self) {
        self.reveal = true;
    }

    /// Reloads `doc` from disk ([`Document::reload`]). A caret at the end follows a growing
    /// file into view (tail -f), but only while the end is on screen: a view scrolled away
    /// from the end keeps its scroll.
    pub fn reload(&mut self, doc: &mut Document, text: &str) {
        let follow =
            doc.selections().primary().head == doc.rope().len_chars() && self.shows_end(doc);
        doc.reload(text, 0.0);
        if follow {
            self.reveal_caret();
        }
    }

    /// Whether the document's last row is on screen: in the viewport last shown, or in the
    /// one a pending scroll or reveal will show.
    fn shows_end(&self, doc: &Document) -> bool {
        if self.reveal {
            return true;
        }
        let top = self.scroll.1.unwrap_or(self.viewport.min.y);
        let end = MARGIN + self.row_y(self.folds.rows(doc.rope().len_lines()));
        end > top && end - line_h() < top + self.view_size.y
    }

    /// Focus the code view on the next frame.
    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// Puts the caret at 1-based `line:col` (clamped to the document), shows the static jump
    /// band on that line until the next edit, focuses the view and centres the line with an
    /// instant scroll on the next frame (§4.12 note 6). Returns the 1-based line used.
    pub fn jump(&mut self, doc: &mut Document, line: usize, col: usize) -> usize {
        let rope = doc.rope();
        let l = line.clamp(1, rope.len_lines()) - 1;
        let lr = line_range(rope, l);
        let at = (lr.start + col.saturating_sub(1)).min(lr.end);
        self.place_caret(doc, at, true);
        self.jump = Some((l, doc.revision()));
        l + 1
    }

    /// Go back and Go forward (§7): puts the caret at char `at` (clamped), opens a fold
    /// that hides it and focuses the view. The line is centred on the next frame unless it
    /// is on screen; no jump band.
    pub fn go_to(&mut self, doc: &mut Document, at: usize) {
        self.place_caret(doc, at.min(doc.rope().len_chars()), false);
    }

    /// A caret move from char `from` to `to` by a click or Ctrl+Home/End: far enough, it is
    /// this frame's [`CodeView::nav_from`].
    fn note_far(&mut self, doc: &Document, from: usize, to: usize) {
        let rope = doc.rope();
        let line = |at: usize| rope.char_to_line(at.min(rope.len_chars()));
        if line(from).abs_diff(line(to)) > NAV_LINES {
            self.nav_from.get_or_insert(from);
        }
    }

    /// The caret at `at`, folds opened, focus, and the line centred (`centre`, else only
    /// when it is off screen).
    fn place_caret(&mut self, doc: &mut Document, at: usize, centre: bool) {
        doc.set_selections(Selections::single(Selection::caret(at)));
        self.folds.sync(doc);
        self.folds.reveal(doc.rope(), at);
        self.want_focus = true;
        self.preferred_x = None;
        let row = self.folds.row_of(doc.rope().char_to_line(at));
        let y = self.row_y(row) + MARGIN;
        let shown = y >= self.top && y + line_h() <= self.top + self.view_size.y;
        if centre || !shown {
            self.scroll.1 = Some((y - (self.view_size.y - line_h()) / 2.0).max(0.0));
        }
    }

    /// Scrolls to content offset `y` on the next frame.
    pub fn scroll_to(&mut self, y: f32) {
        self.scroll.1 = Some(y);
        self.top = y;
    }

    /// The vertical scroll offset: the last one shown, or the one requested.
    pub fn scroll_top(&self) -> f32 {
        self.top
    }

    /// Shows the code view in the remaining space of `ui`.
    pub fn show(&mut self, ui: &mut Ui, doc: &mut Document) -> Response {
        self.sync(doc);
        let font = theme::mono(theme::code_size());
        let advance = ui.fonts_mut(|f| f.glyph_width(&font, '0'));
        self.advance = advance;
        // Without line numbers the gutter keeps its marks and the fold chevrons.
        let digits = if self.options.line_numbers {
            (doc.rope().len_lines().ilog10() + 1).max(3) as f32
        } else {
            0.0
        };
        let gutter_w = LANE + 8.0 + digits * advance + 8.0 + CHEVRON_W;
        // With wrap the text is as wide as the view, less the gutter, the margins and the
        // scroll bar; nothing scrolls sideways.
        let map_w = if self.options.minimap { MINIMAP_W } else { 0.0 };
        let text_w = ui.available_width() - gutter_w - 2.0 * MARGIN - SCROLL_BAR - map_w;
        self.sync_wrap(doc, text_w, advance);
        let mut area = if self.wrap.is_some() {
            ScrollArea::vertical()
        } else {
            ScrollArea::both()
        };
        area = area.id_salt(self.id).auto_shrink([false; 2]);
        if let Some(x) = self.scroll.0.take().filter(|_| self.wrap.is_none()) {
            area = area.horizontal_scroll_offset(x);
        }
        if let Some(y) = self.scroll.1.take() {
            area = area.vertical_scroll_offset(y);
        }
        self.gutter_w = gutter_w;
        self.lex_deadline = Some(Instant::now() + LEX_BUDGET);
        area.show_viewport(ui, |ui, viewport| {
            self.top = viewport.min.y;
            let m = Metrics {
                font,
                advance,
                gutter_w,
                text_x: gutter_w + MARGIN,
            };
            self.contents(ui, doc, viewport, &m)
        })
        .inner
    }

    /// Forgets lexing from the first changed line on, and the jump band after an edit.
    fn sync(&mut self, doc: &Document) {
        if doc.revision() != self.seen {
            let rope = doc.rope();
            self.valid = match doc.changed_from(self.seen) {
                Some(Some(c)) => self.valid.min(rope.char_to_line(c.min(rope.len_chars()))),
                Some(None) => self.valid,
                None => 0,
            };
            self.shrink = true;
            self.seen = doc.revision();
        }
        self.folds.sync(doc);
        if self.jump.is_some_and(|(_, rev)| rev != doc.revision()) {
            self.jump = None;
        }
    }

    /// Lexes lines up to and including `line`, from the last valid one. A stale entry whose
    /// text and start state are unchanged is kept as it is: typing at many carets far apart
    /// re-lexes only their lines (roadmap M7).
    ///
    /// Lexing stops at this frame's deadline (§4.29, roadmap M7: a first jump deep into a
    /// big file stays under 16 ms). Returns whether `line` is lexed; if not, it is drawn
    /// plain and the next frames go on.
    fn lex_to(&mut self, rope: &Rope, line: usize) -> bool {
        if self.valid > line {
            return true;
        }
        // Walked in order: each line costs only its hash when it can be kept.
        let mut walk = rope.lines_at(self.valid);
        let mut n = 0u32;
        // A grammar is far slower than the Luau lexer (about 20 µs a line against 0.15 µs),
        // so the deadline is also read after each line a grammar lexed.
        let mut check = true;
        while self.valid <= line {
            // On entry too: once the deadline passed, the other visible lines this frame
            // must not each lex another batch.
            if (check || n.is_multiple_of(256))
                && self.lex_deadline.is_some_and(|d| Instant::now() > d)
            {
                return false;
            }
            check = false;
            n += 1;
            let l = self.valid;
            let start = match (l, &self.lexer) {
                (0, Lexer::Luau) => State::Luau(LexState::default()),
                (0, Lexer::Grammar(g)) => State::Grammar(g.initial()),
                (0, Lexer::Plain) => State::Plain,
                _ => self.lines[l - 1].end.clone(),
            };
            // A line over a grammar's limit is drawn plain under every lexer, as VS Code does
            // (B3), and the state the line starts in carries over it. Such a line is not
            // hashed either: that would cost 10 ms a keystroke on a 10 MB line.
            let s = walk.next();
            // Its bytes without the line break, looked up only for a line that may be long:
            // the walk passes every other line at the cost of its hash.
            let bytes = s
                .filter(|s| s.len_bytes() > crate::grammar::MAX_LINE)
                .map(|_| {
                    let lr = line_range(rope, l);
                    rope.char_to_byte(lr.end) - rope.char_to_byte(lr.start)
                });
            let long = bytes.is_some_and(|b| b > crate::grammar::MAX_LINE);
            let hash = s.filter(|_| !long).map_or(0, |s| {
                s.chunks().fold(0xcbf2_9ce4_8422_2325_u64, |h, c| {
                    c.bytes()
                        .fold(h, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
                })
            });
            if let Some(entry) = self.lines.get(l)
                && !long
                && entry.hash == hash
                && entry.start == start
            {
                self.valid += 1;
                continue;
            }
            self.scratch.clear();
            let text = if long {
                Cow::Borrowed("")
            } else {
                line_text(rope, l)
            };
            let state = match (&mut self.lexer, &start) {
                _ if long => {
                    self.scratch.push((0..bytes.unwrap_or(0), Tok::Plain));
                    start.clone()
                }
                (Lexer::Grammar(g), State::Grammar(s)) => {
                    check = true;
                    State::Grammar(g.line(&text, s, l == 0, &mut self.scratch))
                }
                (Lexer::Grammar(g), _) => {
                    // Not reached: `set_lexer` clears the lines of the lexer before.
                    let s = g.initial();
                    State::Grammar(g.line(&text, &s, l == 0, &mut self.scratch))
                }
                (Lexer::Luau, s) => {
                    let mut s = match s {
                        State::Luau(s) => s.clone(),
                        _ => LexState::default(),
                    };
                    luau::lex_line(&text, &mut s, &mut self.scratch);
                    State::Luau(s)
                }
                (Lexer::Plain, _) => {
                    if !text.is_empty() {
                        self.scratch.push((0..text.len(), Tok::Plain));
                    }
                    State::Plain
                }
            };
            let spans = self.scratch.iter().map(|(r, t)| (r.end as u32, *t));
            if let Some(entry) = self.lines.get_mut(l) {
                entry.spans.clear();
                entry.spans.extend(spans);
                entry.end = state;
                entry.start = start;
                entry.hash = hash;
            } else {
                self.lines.push(LexedLine {
                    spans: spans.collect(),
                    end: state,
                    start,
                    hash,
                });
            }
            self.valid += 1;
        }
        true
    }

    /// One line (without its line break) laid out for this frame: whole, or, over
    /// [`LONG_LINE`] chars, only its slice on screen.
    fn galley(&mut self, ui: &Ui, rope: &Rope, l: usize, font: &FontId) -> Shaped {
        let lr = line_range(rope, l);
        let shaped = if lr.end - lr.start > LONG_LINE {
            Shaped::Long(self.long_line(ui, rope, l, lr.end - lr.start, font))
        } else {
            Shaped::Whole(self.whole_line(ui, rope, l, font))
        };
        self.max_width = self.max_width.max(shaped.width());
        // The layout knows the rows a line wraps into; the estimate gives way to it.
        let rows = shaped.rows() as u32;
        if let Some(w) = &mut self.wrap
            && let Some(r) = w.rows.get_mut(l)
            && *r != rows
        {
            *r = rows;
            w.stale = true;
            ui.ctx().request_repaint();
        }
        shaped
    }

    /// The columns of a long line of `len` chars to lay out: its slice on screen, cut at
    /// [`SLICE`] chars (one range); wrapped, each row on screen and one more above and below.
    fn long_cols(&self, l: usize, len: usize) -> Vec<Range<usize>> {
        let v = self.viewport;
        match &self.wrap {
            None => {
                let col = |x: f32| ((x - self.text_x) / self.advance).max(0.0) as usize;
                let a = (col(v.min.x).saturating_sub(SLICE / 2) / SLICE * SLICE).min(len);
                let b = ((col(v.max.x) + SLICE / 2) / SLICE * SLICE + SLICE).min(len);
                std::iter::once(a..b).collect()
            }
            Some(w) => {
                let top = MARGIN + self.row_y(self.folds.row_of(l));
                let row = |y: f32| ((y - top) / line_h()).max(0.0) as usize;
                let rows = len.div_ceil(w.cols);
                let r0 = row(v.min.y).saturating_sub(1).min(rows);
                let r1 = (row(v.max.y) + 2).min(rows);
                (r0..r1)
                    .map(|r| r * w.cols..((r + 1) * w.cols).min(len))
                    .collect()
            }
        }
    }

    /// A long line's slice on screen (B3): a galley for each of [`Self::long_cols`], in the
    /// lexer's colours. Semantic colours are not drawn on it.
    fn long_line(&mut self, ui: &Ui, rope: &Rope, l: usize, len: usize, font: &FontId) -> Long {
        let lexed = self.lex_to(rope, l);
        if !lexed {
            ui.ctx().request_repaint();
        }
        let ranges = self.long_cols(l, len);
        let line = rope.line(l);
        let spans = match self.lines.get(l) {
            Some(e) if lexed => &e.spans[..],
            _ => &[],
        };
        let mut pieces = Vec::with_capacity(ranges.len());
        for r in ranges.iter().filter(|r| !r.is_empty()) {
            let (b0, b1) = (line.char_to_byte(r.start), line.char_to_byte(r.end));
            let text: Cow<'_, str> = line.slice(r.clone()).into();
            // The piece's runs of one colour: (end byte in the piece, format).
            let mut runs = Vec::new();
            let mut at = b0;
            let first = spans.partition_point(|(end, _)| *end as usize <= b0);
            for &(end, t) in &spans[first..] {
                let end = (end as usize).clamp(at, b1);
                runs.push((end - b0, luau::text_format(t, font)));
                at = end;
                if at == b1 {
                    break;
                }
            }
            if at < b1 {
                runs.push((b1 - b0, luau::text_format(Tok::Plain, font)));
            }
            let advance = self.advance;
            pieces.push((
                r.clone(),
                ui.fonts_mut(|f| in_cells(f, &text, &runs, advance)),
            ));
        }
        let base = match &self.wrap {
            None => ranges.first().map_or(0, |r| r.start),
            Some(_) => 0,
        };
        Long {
            len,
            cols: self.wrap.as_ref().map_or(usize::MAX, |w| w.cols),
            advance: self.advance,
            base,
            pieces,
        }
    }

    /// One line laid out whole.
    fn whole_line(&mut self, ui: &Ui, rope: &Rope, l: usize, font: &FontId) -> Arc<Galley> {
        let lexed = self.lex_to(rope, l);
        let text = line_text(rope, l);
        let mut job = LayoutJob::default();
        job.wrap.max_width = self.wrap.as_ref().map_or(f32::INFINITY, |w| w.width);
        if lexed {
            // Semantic colours (M12) land on the lexer's plain spans only.
            let over = self
                .semantic
                .as_ref()
                .and_then(|s| s.get(&text_hash(&text)).cloned());
            let mut start = 0;
            for &(end, t) in &self.lines[l].spans {
                let end = end as usize;
                match (&over, t) {
                    (Some(over), Tok::Plain) => {
                        append_overlaid(&mut job, &text, (start, end), over, font);
                    }
                    _ => job.append(&text[start..end], 0.0, luau::text_format(t, font)),
                }
                start = end;
            }
        } else {
            // Not lexed yet this frame: plain until the next frames get there.
            job.append(&text, 0.0, luau::text_format(Tok::Plain, font));
            ui.ctx().request_repaint();
        }
        if text.is_empty() {
            job.append("", 0.0, luau::text_format(Tok::Plain, font));
        }
        ui.fonts_mut(|f| f.layout_job(job))
    }

    /// The places a char range of line `l` covers in its galley, one per row it is on:
    /// (left x, right x, top y), from the galley's origin. `past_end` reaches past the line's
    /// last char, for a range that goes on to the next line.
    fn spans(g: &Galley, cols: Range<usize>, past_end: bool, advance: f32) -> Vec<(f32, f32, f32)> {
        let mut out = Vec::new();
        let mut start = 0;
        let last = g.rows.len().saturating_sub(1);
        for (i, row) in g.rows.iter().enumerate() {
            let n = row.row.char_count_excluding_newline().0;
            let (from, to) = (cols.start.max(start), cols.end.min(start + n));
            // The last row reaches past the line's end for a range that goes on.
            let reaches = past_end && i == last && cols.start <= start + n;
            if from < to || reaches {
                let x = |c: usize| row.pos.x + row.row.x_offset(egui::text::CharIndex(c - start));
                let x0 = x(from.min(start + n));
                let x1 = if reaches {
                    row.pos.x + row.row.size.x + advance * 0.5
                } else {
                    x(to)
                };
                out.push((x0, x1, row.pos.y));
            }
            start += n;
        }
        out
    }

    /// The char index nearest to x (from the text origin) on line `l`, on its first row.
    fn char_at_x(&mut self, ui: &Ui, rope: &Rope, l: usize, x: f32, font: &FontId) -> usize {
        self.char_at_xy(ui, rope, l, (x.into(), line_h() / 2.0), font)
    }

    /// The char index nearest to `(x, y)`, from line `l`'s own origin: on a wrapped line, `y`
    /// picks the row. `x` is an `f64`: on a long line it can be too far right for `f32`.
    fn char_at_xy(
        &mut self,
        ui: &Ui,
        rope: &Rope,
        l: usize,
        (x, y): (f64, f32),
        font: &FontId,
    ) -> usize {
        let g = self.galley(ui, rope, l, font);
        let lr = line_range(rope, l);
        let col = g.cursor(vec2((x - g.x0()) as f32, y));
        (lr.start + col).min(lr.end)
    }

    /// The char index under a screen position, given the screen position of the text origin.
    fn char_at(&mut self, ui: &Ui, rope: &Rope, p: Pos2, origin: Pos2, font: &FontId) -> usize {
        let n_rows = self.folds.rows(rope.len_lines());
        let screen = ((p.y - origin.y) / line_h()).floor().max(0.0) as usize;
        let (row, sub) = self.row_of_screen(screen, n_rows);
        let l = self.folds.line_of(row);
        let x = f64::from(p.x) - f64::from(origin.x);
        self.char_at_xy(ui, rope, l, (x, (sub as f32 + 0.5) * line_h()), font)
    }

    /// The line on the row at `y` from the text origin.
    fn line_at_y(&self, rope: &Rope, y: f32) -> usize {
        let n_rows = self.folds.rows(rope.len_lines());
        let screen = (y / line_h()).floor().max(0.0) as usize;
        self.folds.line_of(self.row_of_screen(screen, n_rows).0)
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        viewport: Rect,
        m: &Metrics,
    ) -> Response {
        self.view_size = viewport.size();
        (self.viewport, self.text_x) = (viewport, m.text_x);
        let n_rows = self.folds.rows(doc.rope().len_lines());
        let wide = if self.wrap.is_some() {
            0.0
        } else {
            m.text_x + self.max_width + m.advance + MARGIN
        };
        let size = vec2(
            wide.max(viewport.width()),
            (self.row_y(n_rows) + 2.0 * MARGIN).max(viewport.height()),
        );
        let (_, rect) = ui.allocate_space(size);
        let response = ui.interact(rect, self.id, Sense::click_and_drag());
        let origin = rect.min + vec2(m.text_x, MARGIN);
        if self.want_focus {
            response.request_focus();
            self.want_focus = false;
        }
        // The minimap, on top of the text at the view's right edge: a click or a drag there
        // scrolls, and the text under it takes no mouse.
        let map = self.minimap_rect(ui);
        let on_map = |p: Pos2| map.is_some_and(|r| r.contains(p));
        if let Some(r) = map {
            let map_response = ui.interact(r, self.id.with("minimap"), Sense::click_and_drag());
            if let Some(p) = map_response.interact_pointer_pos()
                && map_response.is_pointer_button_down_on()
            {
                self.minimap_scroll(doc, r, viewport, p.y);
                ui.ctx().request_repaint();
            }
        }
        if response.hovered() && !response.hover_pos().is_some_and(on_map) {
            ui.ctx().set_cursor_icon(CursorIcon::Text);
        }
        self.hovered = response
            .hover_pos()
            .filter(|p| !on_map(*p))
            .map(|p| (self.char_at(ui, doc.rope(), p, origin, &m.font), p));
        self.ctrl_click = None;
        self.nav_from = None;
        if response.clicked() && ui.input(|i| i.modifiers.command) {
            self.ctrl_click = response
                .interact_pointer_pos()
                .map(|p| self.char_at(ui, doc.rope(), p, origin, &m.font));
        }
        self.gutter_click = None;
        if response.clicked()
            && let Some(p) = response.interact_pointer_pos()
            && p.x < ui.clip_rect().left() + LANE + 8.0
        {
            self.gutter_click = Some(self.line_at_y(doc.rope(), p.y - origin.y));
        }

        let pressed_on_map = ui.input(|i| i.pointer.press_origin()).is_some_and(on_map);
        let mut follow = !pressed_on_map && self.mouse(ui, doc, &response, origin, &m.font);
        follow |= std::mem::take(&mut self.reveal);
        // A snippet is left behind as soon as the caret is outside it (§4.28).
        if self.snippet.as_mut().is_some_and(|s| !s.sync(doc)) {
            self.snippet = None;
        }
        let focused = response.has_focus();
        if focused {
            let filter = EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                // Esc is the view's only while there are extra carets to drop (§4.29) or a
                // snippet to leave; otherwise it leaves the editor.
                escape: doc.selections().iter().nth(1).is_some() || self.snippet.is_some(),
            };
            ui.memory_mut(|mem| mem.set_focus_lock_filter(self.id, filter));
            follow |= self.keyboard(ui, doc, filter, &m.font);
        }
        // A menu command that couldn't run this frame is dropped, not kept for a later one.
        self.queued.clear();
        self.sync(doc);
        // A caret that lands on a folded line (find, a jump, an agent) opens that fold.
        if !self.folds.is_empty() {
            let heads: Vec<usize> = doc.selections().iter().map(|s| s.head).collect();
            for h in heads {
                if self.folds.is_hidden(doc.rope().char_to_line(h)) {
                    self.folds.reveal(doc.rope(), h);
                }
            }
        }
        if follow {
            self.follow_caret(ui, doc, viewport, m);
        }
        self.paint(ui, doc, rect, viewport, focused, m);
        response
    }

    /// The view's AccessKit node (roadmap M13; the regression ADR 0006 accepted): a
    /// multiline text input named [`Self::label`], the rows on screen as its text runs, and
    /// the primary selection on them. `origin` is the text origin of row 0 on screen.
    /// Nothing is built unless a screen reader turned AccessKit on.
    fn accesskit(&self, ui: &Ui, doc: &Document, origin: Pos2, rows: Range<usize>, m: &Metrics) {
        let ctx = ui.ctx();
        let on = ctx.accesskit_node_builder(self.id, |node| {
            node.set_role(egui::accesskit::Role::MultilineTextInput);
            node.set_label(self.label.clone());
        });
        if on.is_none() {
            return;
        }
        let rope = doc.rope();
        let primary = doc.selections().primary();
        let (mut text, mut chars) = (String::new(), 0);
        let (mut anchor, mut head) = (None, None);
        for row in rows.clone() {
            if row > rows.start {
                text.push('\n');
                chars += 1;
            }
            let l = self.folds.line_of(row);
            let mut lr = line_range(rope, l);
            // A long line: the part laid out on screen only (B3).
            let len = lr.end - lr.start;
            if len > LONG_LINE {
                let cols = self.long_cols(l, len);
                let (a, b) = (
                    cols.first().map_or(0, |r| r.start),
                    cols.last().map_or(0, |r| r.end),
                );
                lr = lr.start + a..lr.start + b.max(a);
            }
            let at = |c: usize| {
                (lr.start..=lr.end)
                    .contains(&c)
                    .then(|| chars + c - lr.start)
            };
            anchor = anchor.or(at(primary.anchor));
            head = head.or(at(primary.head));
            text.push_str(&Cow::<str>::from(rope.slice(lr.clone())));
            chars += lr.end - lr.start;
        }
        let selection = head.map(|h| {
            egui::text_selection::CCursorRange::two(
                CCursor::new(anchor.unwrap_or(h)),
                CCursor::new(h),
            )
        });
        let mut job = LayoutJob::single_section(
            text,
            egui::TextFormat {
                font_id: m.font.clone(),
                line_height: Some(line_h()),
                ..Default::default()
            },
        );
        job.wrap.max_width = f32::INFINITY;
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let top = origin + vec2(0.0, self.row_y(rows.start));
        egui::text_selection::accesskit_text::update_accesskit_for_text_widget(
            ctx,
            self.id,
            selection,
            egui::emath::TSTransform::from_translation(top.to_vec2()),
            &galley,
        );
    }

    /// Click places the caret (Shift extends), drag extends, double-click selects a word.
    /// Returns whether the selection changed.
    fn mouse(
        &mut self,
        ui: &Ui,
        doc: &mut Document,
        r: &Response,
        origin: Pos2,
        font: &FontId,
    ) -> bool {
        let Some(mut p) = r.interact_pointer_pos() else {
            self.column_from = None;
            return false;
        };
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        let (alt, shift) = ui.input(|i| (i.modifiers.alt, i.modifiers.shift));
        // Dragging past an edge: aim at most 3 lines beyond it and keep repainting, so the
        // view scrolls while the mouse is held still (§4.29).
        if r.is_pointer_button_down_on() && !pressed {
            let clip = ui.clip_rect().expand2(vec2(3.0 * line_h(), 3.0 * line_h()));
            if !ui.clip_rect().contains(p) {
                p = clip.clamp(p);
                ui.ctx().request_repaint();
            }
        }
        let at = self.char_at(ui, doc.rope(), p, origin, font);
        // Alt+Click adds a caret; Shift+Alt+drag selects a column (§4.29).
        if pressed && alt && !shift {
            editing::add_caret(doc, at);
            self.preferred_x = None;
            return true;
        }
        // A click on a `⋯` marker, or on a chevron in the gutter, opens or closes a fold.
        if pressed {
            let marker = self
                .markers
                .iter()
                .find(|(r, _)| r.contains(p))
                .map(|&(_, l)| l);
            let gutter_right = ui.clip_rect().left() + self.gutter_w;
            let in_chevrons = p.x < gutter_right && p.x >= gutter_right - CHEVRON_W;
            let line = self.line_at_y(doc.rope(), p.y - origin.y);
            if let Some(l) = marker.or(in_chevrons.then_some(line)) {
                self.toggle_fold(doc, l);
                return false;
            }
        }
        if pressed && alt && shift {
            self.column_from = Some((self.line_at_y(doc.rope(), p.y - origin.y), p.x - origin.x));
        }
        if let Some((l0, x0)) = self.column_from
            && r.is_pointer_button_down_on()
        {
            let (l1, x1) = (self.line_at_y(doc.rope(), p.y - origin.y), p.x - origin.x);
            let lines: Vec<usize> = if l0 <= l1 {
                (l0..=l1).collect()
            } else {
                (l1..=l0).rev().collect()
            };
            let sels: Vec<Selection> = lines
                .into_iter()
                .map(|l| Selection {
                    anchor: self.char_at_x(ui, doc.rope(), l, x0, font),
                    head: self.char_at_x(ui, doc.rope(), l, x1, font),
                })
                .collect();
            let primary = sels.len() - 1;
            doc.set_selections(Selections::new(sels, primary));
            self.preferred_x = None;
            return true;
        }
        if r.triple_clicked() {
            doc.set_selections(Selections::single(Selection::caret(at)));
            crate::editing::select_lines(doc);
            self.preferred_x = None;
            return true;
        }
        let sel = if r.double_clicked() {
            let w = word_at(doc.rope(), at);
            Selection {
                anchor: w.start,
                head: w.end,
            }
        } else if r.is_pointer_button_down_on() {
            if pressed {
                r.request_focus();
            }
            if pressed && !shift {
                self.note_far(doc, doc.selections().primary().head, at);
                Selection::caret(at)
            } else {
                Selection {
                    anchor: doc.selections().primary().anchor,
                    head: at,
                }
            }
        } else {
            return false;
        };
        doc.set_selections(Selections::single(sel));
        self.preferred_x = None;
        true
    }

    /// Handles the focused view's events. Returns whether the caret moved or text changed.
    fn keyboard(
        &mut self,
        ui: &Ui,
        doc: &mut Document,
        filter: EventFilter,
        font: &FontId,
    ) -> bool {
        let mut events = std::mem::take(&mut self.queued);
        events.extend(ui.input(|i| i.filtered_events(&filter)));
        let now = ui.input(|i| i.time);
        let mut acted = false;
        // egui sends the letter of an Alt shortcut (Shift+Alt+A) as text too: not typed.
        let mut alt_letter = false;
        for ev in events {
            let vertical = matches!(
                ev,
                Event::Key {
                    key: Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown,
                    pressed: true,
                    ..
                }
            );
            if std::mem::take(&mut alt_letter) && matches!(ev, Event::Text(_)) {
                continue;
            }
            let handled = match ev {
                Event::Text(t) if !t.is_empty() && !t.chars().any(char::is_control) => {
                    let mut chars = t.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) => {
                            // Another language's strings and comments are known by their
                            // colours: a caret after a comment's char, or between two of
                            // a string's.
                            let rope = doc.rope().clone();
                            let texty = |at: usize| {
                                at > 0
                                    && match self.tok_at(&rope, at - 1) {
                                        Some(Tok::Comment) => true,
                                        Some(Tok::Str) => self.in_text(&rope, at),
                                        _ => false,
                                    }
                            };
                            let texty: &dyn Fn(usize) -> bool = &texty;
                            let luau = self.indent == editing::Indent::Luau;
                            if !self.options.auto_close
                                || !editing::type_char(doc, c, now, (!luau).then_some(texty))
                            {
                                doc.insert(&t, now);
                            }
                            // The last char of `end`, `else`, `until` or a closing bracket.
                            if "del}])".contains(c) {
                                editing::dedent_closer(doc, self.indent, now);
                            }
                        }
                        _ => {
                            doc.insert(&t, now);
                        }
                    }
                    true
                }
                Event::Ime(ImeEvent::Commit(t)) if !t.is_empty() && t != "\n" && t != "\r" => {
                    self.preedit = None;
                    doc.insert(&t, now);
                    true
                }
                // An empty preedit means the IME was dismissed.
                Event::Ime(ImeEvent::Preedit { text, .. }) => {
                    self.preedit = (!text.is_empty()).then_some(text);
                    false
                }
                Event::Paste(t) if !t.is_empty() => {
                    let t = t.replace("\r\n", "\n");
                    let t = if doc.newline() == "\r\n" {
                        t.replace('\n', "\r\n")
                    } else {
                        t
                    };
                    doc.insert(&t, now);
                    true
                }
                Event::Copy | Event::Cut => {
                    let text = selected_text(doc);
                    if !text.is_empty() {
                        ui.ctx().copy_text(text);
                    }
                    if matches!(ev, Event::Cut) {
                        delete_ranges(doc, now, EditKind::Other, |_, r| {
                            (!r.is_empty()).then_some(r)
                        });
                    }
                    true
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let done = self.key(ui, doc, key, modifiers, now, font);
                    alt_letter = done && modifiers.alt && !modifiers.ctrl && key == Key::A;
                    done
                }
                _ => false,
            };
            if handled && !vertical {
                self.preferred_x = None;
            }
            acted |= handled;
        }
        acted
    }

    /// One key press. Returns whether it did anything.
    fn key(
        &mut self,
        ui: &Ui,
        doc: &mut Document,
        key: Key,
        m: Modifiers,
        now: f64,
        font: &FontId,
    ) -> bool {
        let word = m.ctrl || m.alt;
        let extend = m.shift;
        match key {
            Key::A if m.command => {
                let len = doc.rope().len_chars();
                doc.set_selections(Selections::single(Selection {
                    anchor: 0,
                    head: len,
                }));
            }
            Key::Z if m.command && m.shift => {
                doc.redo();
            }
            Key::Z if m.command => {
                doc.undo();
            }
            Key::Y if m.command => {
                doc.redo();
            }
            // Line commands and comments (§4.29).
            Key::Slash if m.command => self.comment(doc, false, now),
            Key::A if m.shift && m.alt && !m.command => self.comment(doc, true, now),
            Key::K if m.command && m.shift => editing::delete_lines(doc, now),
            Key::L if m.command && !m.shift => editing::select_lines(doc),
            // Folding (§4.29).
            Key::OpenBracket | Key::OpenCurlyBracket if m.command && m.shift => {
                self.fold_at_caret(doc);
            }
            Key::CloseBracket | Key::CloseCurlyBracket if m.command && m.shift => {
                self.unfold_at_caret(doc);
            }
            // Multi-cursor (§4.29).
            Key::L if m.command && m.shift => editing::select_all_occurrences(doc),
            Key::D if m.command && !m.shift => {
                editing::add_next_occurrence(doc);
            }
            Key::ArrowUp | Key::ArrowDown if m.alt && m.command => {
                editing::add_caret_line(doc, key == Key::ArrowUp);
            }
            Key::Escape => {
                let left = self.snippet.take().is_some();
                if !editing::keep_primary(doc) && !left {
                    return false;
                }
            }
            Key::ArrowUp | Key::ArrowDown if m.alt && !m.command => {
                let up = key == Key::ArrowUp;
                if m.shift {
                    editing::copy_lines(doc, up, now);
                } else {
                    editing::move_lines(doc, up, now);
                }
            }
            Key::Enter => editing::newline(doc, self.indent, now),
            Key::Tab => {
                // In a snippet, Tab goes to its next stop, until the last one (§4.28).
                let stepped = self.snippet.as_mut().is_some_and(|s| s.step(doc, m.shift));
                if !stepped || self.snippet.as_ref().is_some_and(editing::Stops::done) {
                    self.snippet = None;
                }
                if !stepped {
                    tab(doc, m.shift, now);
                }
            }
            Key::Backspace => {
                let kind = delete_kind(doc, word, EditKind::Deleting);
                delete_ranges(doc, now, kind, |rope, r| {
                    Some(if !r.is_empty() {
                        r
                    } else if word {
                        word_left(rope, r.start)..r.start
                    } else if editing::in_empty_pair(rope, r.start) {
                        r.start - 1..r.start + 1
                    } else {
                        prev_char(rope, r.start)..r.start
                    })
                })
            }
            Key::Delete => {
                let kind = delete_kind(doc, word, EditKind::DeletingAhead);
                delete_ranges(doc, now, kind, |rope, r| {
                    Some(if !r.is_empty() {
                        r
                    } else if word {
                        r.start..word_right(rope, r.start)
                    } else {
                        r.start..next_char(rope, r.start)
                    })
                })
            }
            Key::ArrowLeft => move_heads(doc, extend, |rope, s| {
                if !extend && !s.range().is_empty() {
                    s.range().start
                } else if word {
                    word_left(rope, s.head)
                } else {
                    prev_char(rope, s.head)
                }
            }),
            Key::ArrowRight => move_heads(doc, extend, |rope, s| {
                if !extend && !s.range().is_empty() {
                    s.range().end
                } else if word {
                    word_right(rope, s.head)
                } else {
                    next_char(rope, s.head)
                }
            }),
            Key::Home | Key::End if m.ctrl => {
                let from = doc.selections().primary().head;
                let to = if key == Key::Home {
                    0
                } else {
                    doc.rope().len_chars()
                };
                move_heads(doc, extend, |_, _| to);
                if !extend {
                    self.note_far(doc, from, to);
                }
            }
            Key::Home => move_heads(doc, extend, |rope, s| {
                line_range(rope, rope.char_to_line(s.head)).start
            }),
            Key::End => move_heads(doc, extend, |rope, s| {
                line_range(rope, rope.char_to_line(s.head)).end
            }),
            Key::ArrowUp => self.vertical(ui, doc, -1, extend, font),
            Key::ArrowDown => self.vertical(ui, doc, 1, extend, font),
            Key::PageUp | Key::PageDown => {
                let page = ((self.view_size.y / line_h()) as isize - 1).max(1);
                let dir = if key == Key::PageUp { -page } else { page };
                self.vertical(ui, doc, dir, extend, font);
            }
            _ => return false,
        }
        true
    }

    /// Moves every head `lines` screen rows up (negative) or down, keeping its x: folded
    /// lines are stepped over (§4.29), and a wrapped line is as many rows as it shows. The
    /// primary keeps `preferred_x` across consecutive vertical moves. Past the first or last
    /// row the head goes to the start or end of the document.
    fn vertical(&mut self, ui: &Ui, doc: &mut Document, lines: isize, extend: bool, font: &FontId) {
        let primary = doc.selections().primary_index();
        let sels: Vec<Selection> = doc.selections().iter().copied().collect();
        let rope = doc.rope().clone();
        let n_rows = self.folds.rows(rope.len_lines());
        let total = self.screen_row(n_rows) as isize;
        let mut out = Vec::with_capacity(sels.len());
        for (i, s) in sels.iter().enumerate() {
            let l = rope.char_to_line(s.head);
            let col = s.head - line_range(&rope, l).start;
            let g = self.galley(ui, &rope, l, font);
            let at = g.pos(col);
            let x = match (i == primary, self.preferred_x) {
                (true, Some(x)) => x,
                _ => (g.x0() + f64::from(at.min.x)) as f32,
            };
            if i == primary {
                self.preferred_x = Some(x);
            }
            let sub = (at.min.y / line_h()).round() as isize;
            let target = self.screen_row(self.folds.row_of(l)) as isize + sub + lines;
            let head = if target < 0 {
                0
            } else if target >= total {
                rope.len_chars()
            } else {
                let (row, sub) = self.row_of_screen(target as usize, n_rows);
                let line = self.folds.line_of(row);
                let p = (x.into(), (sub as f32 + 0.5) * line_h());
                self.char_at_xy(ui, &rope, line, p, font)
            };
            out.push(if extend {
                Selection {
                    anchor: s.anchor,
                    head,
                }
            } else {
                Selection::caret(head)
            });
        }
        doc.set_selections(Selections::new(out, primary));
    }

    /// Requests a scroll on the next frame if the primary caret is outside the viewport.
    fn follow_caret(&mut self, ui: &Ui, doc: &Document, viewport: Rect, m: &Metrics) {
        let rope = doc.rope();
        let head = doc.selections().primary().head;
        let l = rope.char_to_line(head);
        let col = head.min(line_range(rope, l).end) - rope.line_to_char(l);
        let g = self.galley(ui, rope, l, &m.font);
        let at = g.pos(col);
        let x = m.text_x + (g.x0() + f64::from(at.min.x)) as f32;
        let y = MARGIN + self.row_y(self.folds.row_of(l)) + at.min.y;
        if y < viewport.min.y {
            self.scroll.1 = Some((y - MARGIN).max(0.0));
        } else if y + line_h() > viewport.max.y {
            self.scroll.1 = Some(y + line_h() + MARGIN - viewport.height());
        }
        if x < viewport.min.x + m.text_x {
            self.scroll.0 = Some((x - m.text_x - 4.0 * m.advance).max(0.0));
        } else if x + 2.0 > viewport.max.x {
            self.scroll.0 = Some(x + 2.0 + 4.0 * m.advance - viewport.width());
        }
        if self.scroll != (None, None) {
            ui.ctx().request_repaint();
        }
    }

    fn paint(
        &mut self,
        ui: &Ui,
        doc: &Document,
        rect: Rect,
        viewport: Rect,
        focused: bool,
        m: &Metrics,
    ) {
        let painter = ui.painter().clone();
        let clip = ui.clip_rect();
        // The sheet itself: the panel behind it has AtomaCode's own colour, which a colour
        // theme (ADR 0020 decision 8) replaces here only.
        painter.rect_filled(clip, 0.0, theme::code(theme::Code::Background));
        let rope = doc.rope();
        // Rows on screen, each showing one unfolded line (§4.29).
        let n_rows = self.folds.rows(rope.len_lines());
        let screen = |y: f32| ((y - MARGIN) / line_h()).floor().max(0.0) as usize;
        let first = self.row_of_screen(screen(viewport.min.y), n_rows).0;
        let end = (self.row_of_screen(screen(viewport.max.y), n_rows).0 + 1).min(n_rows);
        self.markers.clear();
        let primary = doc.selections().primary();
        let primary_line = rope.char_to_line(primary.head);
        let jump_line = self.jump.map(|(l, _)| l);
        let brackets = focused
            .then(|| editing::matching_bracket(rope, primary.head, |p| self.in_text(rope, p)))
            .flatten();
        let tx = rect.min.x + m.text_x;
        // A line's band: as tall as the rows it shows.
        let band =
            |y: f32, h: f32, x: Range<f32>| Rect::from_x_y_ranges(x.start..=x.end, y..=y + h);
        let one =
            |y: f32, x0: f32, x1: f32| Rect::from_x_y_ranges(x0..=x1, y + 1.0..=y + line_h() - 1.0);
        let mut caret_rect = None;
        let mut widest: f32 = 0.0;

        for row in first..end {
            let l = self.folds.line_of(row);
            let y = rect.min.y + MARGIN + self.row_y(row);
            let h = self.line_rows(l) as f32 * line_h();
            if self.decorations.stopped == Some(l) {
                // Where the debugged program is stopped.
                let tint = theme::ACCENT().gamma_multiply(0.18);
                painter.rect_filled(band(y, h, clip.left()..clip.right()), 0.0, tint);
            } else if jump_line == Some(l) {
                painter.rect_filled(
                    band(y, h, clip.left()..clip.right()),
                    0.0,
                    theme::CODE_JUMP(),
                );
            } else if focused && l == primary_line && self.options.highlight_line {
                painter.rect_filled(
                    band(y, h, clip.left()..clip.right()),
                    0.0,
                    theme::code(theme::Code::CurrentLine),
                );
            }
            // Translucent, so the caret's band still shows through.
            if let Some((_, tint)) = self
                .decorations
                .bands
                .iter()
                .chain(&self.decorations.live)
                .find(|(r, _)| r.contains(&l))
            {
                painter.rect_filled(band(y, h, clip.left()..clip.right()), 0.0, *tint);
            }
            let g = self.galley(ui, rope, l, &m.font);
            widest = widest.max(g.width());
            let lr = line_range(rope, l);
            let next_start = rope.line_to_char(l + 1);
            // Where this line's positions are measured from, on screen: added in f64, as a
            // long line's x0 is far bigger than the screen.
            let tx = (f64::from(tx) + g.x0()) as f32;
            // A char range of this line, row by row: (x0, x1, top) on screen.
            let spans = |a: usize, b: usize, past_end: bool| {
                let cols =
                    a.clamp(lr.start, lr.end) - lr.start..b.clamp(lr.start, lr.end) - lr.start;
                g.spans(cols, past_end, m.advance)
                    .into_iter()
                    .map(|(x0, x1, top)| (tx + x0, tx + x1, y + top))
                    .collect::<Vec<_>>()
            };
            let at = |c: usize| {
                let r = g.pos(c.min(lr.end) - lr.start);
                pos2(tx + r.min.x, y + r.min.y)
            };
            for s in doc.selections().iter() {
                let r = s.range();
                if r.is_empty() || r.end <= lr.start || r.start >= next_start.max(lr.end + 1) {
                    continue;
                }
                for (x0, x1, top) in spans(r.start, r.end, r.end > lr.end) {
                    painter.rect_filled(
                        band(top, line_h(), x0..x1),
                        0.0,
                        theme::code(theme::Code::Selection),
                    );
                }
            }
            // Find matches on this line: a 1px amber outline (§4.21).
            let first_hit = self.highlights.partition_point(|h| h.end <= lr.start);
            for hit in self.highlights[first_hit..]
                .iter()
                .take_while(|h| h.start <= lr.end)
            {
                for (x0, x1, top) in spans(hit.start, hit.end, false) {
                    painter.rect_stroke(
                        one(top, x0, x1.max(x0 + 2.0)),
                        0.0,
                        egui::Stroke::new(1.0, theme::WARN().gamma_multiply(0.6)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            // The bracket at the caret and its partner: a 1px outline (§4.29).
            for p in brackets.into_iter().flat_map(|(a, b)| [a, b]) {
                if (lr.start..lr.end).contains(&p) {
                    for (x0, x1, top) in spans(p, p + 1, false) {
                        painter.rect_stroke(
                            one(top, x0, x1),
                            2.0,
                            egui::Stroke::new(1.0, theme::TEXT_MUTED()),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            g.paint(&painter, pos2(tx, y), theme::code(theme::Code::Foreground));
            // A folded header: the `⋯` marker after its text; a click opens it (§4.29).
            if self.folds.is_folded_header(l) {
                let end = g.end();
                let r = Rect::from_min_size(
                    pos2(tx + end.x + 6.0, y + end.y + 3.0),
                    vec2(22.0, line_h() - 6.0),
                );
                painter.rect_filled(r, 0.0, theme::BG_RAISED());
                painter.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    "⋯",
                    m.font.clone(),
                    theme::TEXT_MUTED(),
                );
                self.markers.push((r, l));
            }
            // Squiggles on this line, after the text (§4.28).
            // Ranges can overlap, so only their sorted starts bound the scan.
            let on_line = self
                .decorations
                .squiggles
                .iter()
                .take_while(|(r, _)| r.start <= lr.end)
                .filter(|(r, _)| r.end.max(r.start + 1) > lr.start);
            for (r, colour) in on_line {
                let end = r.end.max(r.start + 1);
                for (x0, x1, top) in spans(r.start, end, end > lr.end) {
                    squiggle(
                        &painter,
                        x0,
                        x1.max(x0 + 4.0),
                        top + line_h() - 4.0,
                        *colour,
                    );
                }
            }
            if focused {
                for s in doc.selections().iter() {
                    if rope.char_to_line(s.head) != l {
                        continue;
                    }
                    let p = at(s.head);
                    let caret = Rect::from_min_size(pos2(p.x - 1.0, p.y), vec2(2.0, line_h()));
                    painter.rect_filled(caret, 0.0, theme::ACCENT());
                    if *s == primary {
                        caret_rect = Some(caret);
                    }
                }
            }
        }

        // After an edit the scroll width is the widest visible line: deleting a long line
        // gives the room back. Lines off screen grow it again when they show.
        if std::mem::take(&mut self.shrink) {
            self.max_width = widest;
        }
        self.accesskit(ui, doc, pos2(tx, rect.min.y + MARGIN), first..end, m);
        // The IME's uncommitted text at the caret, underlined, over the code after it.
        if let (Some(t), Some(c)) = (&self.preedit, caret_rect) {
            let ink = theme::code(theme::Code::Foreground);
            let g = painter.layout_no_wrap(t.clone(), m.font.clone(), ink);
            let r = Rect::from_min_size(c.min, vec2(g.size().x + 2.0, line_h()));
            painter.rect_filled(r, 0.0, theme::code(theme::Code::Background));
            painter.galley(pos2(r.min.x + 1.0, r.min.y), g, ink);
            painter.hline(r.x_range(), r.bottom() - 2.0, egui::Stroke::new(1.0, ink));
        }
        // The gutter, pinned to the viewport's left edge; text scrolled sideways slides under it.
        let gutter = Rect::from_x_y_ranges(clip.left()..=clip.left() + m.gutter_w, clip.y_range());
        painter.rect_filled(gutter, 0.0, theme::code(theme::Code::Background));
        let over_gutter = ui
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|p| gutter.contains(p));
        for row in first..end {
            let l = self.folds.line_of(row);
            let y = rect.min.y + MARGIN + self.row_y(row);
            let h = self.line_rows(l) as f32 * line_h();
            if self.decorations.stopped == Some(l) {
                let tint = theme::ACCENT().gamma_multiply(0.18);
                painter.rect_filled(
                    band(y, h, gutter.x_range().min..gutter.x_range().max),
                    0.0,
                    tint,
                );
            }
            let colour = if jump_line == Some(l) && self.decorations.stopped != Some(l) {
                painter.rect_filled(
                    band(y, h, gutter.x_range().min..gutter.x_range().max),
                    0.0,
                    theme::CODE_JUMP(),
                );
                painter.rect_filled(
                    Rect::from_min_size(pos2(clip.left(), y), vec2(LANE - 1.0, line_h())),
                    0.0,
                    theme::ERROR(),
                );
                theme::ERROR()
            } else if l == primary_line {
                if focused && self.options.highlight_line {
                    painter.rect_filled(
                        band(y, h, gutter.x_range().min..gutter.x_range().max),
                        0.0,
                        theme::code(theme::Code::CurrentLine),
                    );
                }
                theme::code(theme::Code::Foreground)
            } else {
                theme::code(theme::Code::Gutter)
            };
            if self.options.line_numbers {
                painter.text(
                    pos2(gutter.right() - CHEVRON_W - 8.0, y + line_h() / 2.0),
                    Align2::RIGHT_CENTER,
                    (l + 1).to_string(),
                    m.font.clone(),
                    colour,
                );
            }
            // Fold chevrons: always on a folded header, on the others while the mouse is over
            // the gutter.
            let folded = self.folds.is_folded_header(l);
            if folded || (over_gutter && self.starts_fold(rope, l)) {
                chevron(
                    &painter,
                    pos2(gutter.right() - CHEVRON_W / 2.0, y + line_h() / 2.0),
                    folded,
                );
            }
            // Git: a 3px bar in the lane for added and changed lines, a small wedge at the
            // top of the line below deleted ones (ADR 0014 decision 4).
            if let Some((_, mark)) = self.decorations.git.iter().find(|(r, _)| r.contains(&l)) {
                let x = clip.left();
                if *mark == crate::git::Mark::Deleted {
                    painter.add(egui::Shape::convex_polygon(
                        vec![pos2(x, y - 3.0), pos2(x + 5.0, y), pos2(x, y + 3.0)],
                        mark.colour(),
                        egui::Stroke::NONE,
                    ));
                } else {
                    painter.rect_filled(
                        Rect::from_min_size(pos2(x, y + 1.0), vec2(3.0, h - 2.0)),
                        0.0,
                        mark.colour(),
                    );
                }
            }
            // The debugger's marks cover the others in that place: a filled circle for a
            // breakpoint, an arrow for the line the program is stopped at.
            let lane = pos2(clip.left() + LANE + 4.0, y + line_h() / 2.0);
            let stopped = self.decorations.stopped == Some(l);
            if stopped {
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        lane + vec2(-3.0, -4.0),
                        lane + vec2(4.0, 0.0),
                        lane + vec2(-3.0, 4.0),
                    ],
                    theme::ACCENT(),
                    egui::Stroke::NONE,
                ));
            } else if self.decorations.breakpoints.binary_search(&l).is_ok() {
                painter.circle_filled(lane, 4.0, theme::ERROR());
            } else if self.decorations.bulb == Some(l) {
                // A 6px warn dot in the lane left of the numbers.
                painter.circle_filled(
                    pos2(clip.left() + LANE + 4.0, y + line_h() / 2.0),
                    3.0,
                    theme::WARN(),
                );
            } else if let Some((_, outcome)) = self.decorations.tests.iter().find(|(t, _)| *t == l)
            {
                // A test's last outcome, in the bulb's place. Each has its own shape, so the
                // colour is not the only sign: a tick passed, a cross failed, a ring skipped.
                use crate::testrun::Outcome;
                let c = pos2(clip.left() + LANE + 4.0, y + line_h() / 2.0);
                match outcome {
                    Outcome::Passed => crate::paint::check(&painter, c, theme::ACCENT(), 1.0),
                    Outcome::Failed => {
                        let s = egui::Stroke::new(1.6, theme::ERROR());
                        painter.line_segment([c + vec2(-3.0, -3.0), c + vec2(3.0, 3.0)], s);
                        painter.line_segment([c + vec2(-3.0, 3.0), c + vec2(3.0, -3.0)], s);
                    }
                    Outcome::Skipped => {
                        let s = egui::Stroke::new(1.0, theme::TEXT_GUTTER());
                        painter.circle_stroke(c, 2.5, s);
                    }
                }
            }
        }

        if let Some(map) = self.minimap_rect(ui) {
            self.paint_minimap(ui, doc, map, viewport);
        }
        self.caret_screen = caret_rect;
        if focused && let Some(cursor_rect) = caret_rect {
            ui.output_mut(|o| {
                o.ime = Some(IMEOutput {
                    purpose: IMEPurpose::Normal,
                    rect: clip,
                    cursor_rect,
                    should_interrupt_composition: false,
                });
            });
        }
    }
}

impl CodeView {
    /// Where the minimap is on screen, while it is on: the view's right edge.
    fn minimap_rect(&self, ui: &Ui) -> Option<Rect> {
        let clip = ui.clip_rect();
        self.options
            .minimap
            .then(|| Rect::from_x_y_ranges(clip.right() - MINIMAP_W..=clip.right(), clip.y_range()))
    }

    /// How far down the minimap is scrolled: none while the whole file fits; otherwise it
    /// moves with the view, so the top of the file shows at the top and the end at the end.
    fn minimap_offset(&self, n_rows: usize, map: Rect, viewport: Rect) -> f32 {
        let total = n_rows as f32 * MAP_ROW;
        let content = self.row_y(n_rows) + 2.0 * MARGIN;
        let room = content - viewport.height();
        let fraction = if room > 0.0 {
            (viewport.min.y / room).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (total - map.height()).max(0.0) * fraction
    }

    /// A press or a drag at `y` in the minimap: that row goes to the middle of the view.
    fn minimap_scroll(&mut self, doc: &Document, map: Rect, viewport: Rect, y: f32) {
        let n_rows = self.folds.rows(doc.rope().len_lines());
        let offset = self.minimap_offset(n_rows, map, viewport);
        let row =
            (((y - map.top() + offset) / MAP_ROW).max(0.0) as usize).min(n_rows.saturating_sub(1));
        let top = self.row_y(row) + MARGIN - viewport.height() / 2.0;
        self.scroll.1 = Some(top.max(0.0));
    }

    /// The minimap: each row of the file 2 px tall, each char 1 px wide in its token's
    /// colour, gaps where spaces are; a band over the rows on screen. Lines not lexed yet
    /// are drawn in the text's colour.
    fn paint_minimap(&self, ui: &Ui, doc: &Document, map: Rect, viewport: Rect) {
        let painter = ui.painter();
        let rope = doc.rope();
        painter.rect_filled(map, 0.0, theme::code(theme::Code::Background));
        painter.vline(
            map.left(),
            map.y_range(),
            egui::Stroke::new(1.0, theme::LINE_HAIRLINE()),
        );
        let n_rows = self.folds.rows(rope.len_lines());
        let offset = self.minimap_offset(n_rows, map, viewport);
        let first = (offset / MAP_ROW) as usize;
        let shown = (map.height() / MAP_ROW).ceil() as usize + 1;
        let cols = ((map.width() - 8.0) / MAP_CHAR) as usize;
        let left = map.left() + 6.0;
        for row in first..(first + shown).min(n_rows) {
            let l = self.folds.line_of(row);
            let y = map.top() + row as f32 * MAP_ROW - offset;
            // Only the chars that fit: each takes a column or more (B3).
            let lr = line_range(rope, l);
            let text: Cow<'_, str> = rope.slice(lr.start..lr.end.min(lr.start + cols)).into();
            let spans = self
                .lines
                .get(l)
                .filter(|_| l < self.valid)
                .map_or(&[][..], |e| &e.spans[..]);
            // The span a char is in, walked forward with the chars.
            let mut span = 0;
            let mut colour_at = |byte: usize| {
                while span < spans.len() && byte >= spans[span].0 as usize {
                    span += 1;
                }
                let tok = spans.get(span).map_or(Tok::Plain, |s| s.1);
                luau::colour(tok).gamma_multiply(0.75)
            };
            // Runs of non-space chars of one colour, as one block each.
            let mut run: Option<(usize, usize, egui::Color32)> = None;
            let mut col = 0;
            let flush = |run: &mut Option<(usize, usize, egui::Color32)>| {
                if let Some((a, b, c)) = run.take() {
                    let r = Rect::from_x_y_ranges(
                        left + a as f32 * MAP_CHAR..=left + b as f32 * MAP_CHAR,
                        y..=y + MAP_ROW - 0.5,
                    );
                    painter.rect_filled(r, 0.0, c);
                }
            };
            for (byte, ch) in text.char_indices() {
                if col >= cols {
                    break;
                }
                let width = if ch == '\t' { 4 } else { 1 };
                if ch.is_whitespace() {
                    flush(&mut run);
                } else {
                    let c = colour_at(byte);
                    match &mut run {
                        Some((_, end, rc)) if *rc == c => *end = col + width,
                        _ => {
                            flush(&mut run);
                            run = Some((col, col + width, c));
                        }
                    }
                }
                col += width;
            }
            flush(&mut run);
        }
        // The rows on screen.
        let screen = |y: f32| ((y - MARGIN) / line_h()).floor().max(0.0) as usize;
        let top = self.row_of_screen(screen(viewport.min.y), n_rows).0;
        let bottom = self.row_of_screen(screen(viewport.max.y), n_rows).0 + 1;
        let band = Rect::from_x_y_ranges(
            map.left() + 1.0..=map.right(),
            map.top() + top as f32 * MAP_ROW - offset
                ..=map.top() + bottom as f32 * MAP_ROW - offset,
        );
        painter.rect_filled(band, 0.0, theme::TEXT_PRIMARY().gamma_multiply(0.08));
    }
}

/// Per-frame layout numbers.
struct Metrics {
    font: FontId,
    /// Width of one mono character.
    advance: f32,
    gutter_w: f32,
    /// x of the text origin inside the content.
    text_x: f32,
}

/// A line laid out for this frame: one galley for the whole line, or, for a line over
/// [`LONG_LINE`] chars, galleys for its slice on screen only (B3).
///
/// Columns and positions are the line's own. Positions are measured from the line's origin
/// moved right by [`Shaped::x0`], which keeps a long line's numbers near its slice, small
/// enough for `f32` to place every char exactly: 10 MB of chars is 80 million points.
enum Shaped {
    Whole(Arc<Galley>),
    Long(Long),
}

/// Lays out a piece of a long line with every char in a cell one advance wide (B3), so that
/// column `c` is at `c * advance` however the line is sliced or wrapped: a tab is drawn as a
/// space, a char of another width (CJK, an emoji, a control char) gets a section of its own,
/// shrunk to the advance if wider, and the section after it starts at its cell; a combining
/// mark is drawn on its base and takes the next cell. `runs` are the piece's `(end byte,
/// format)`, in order.
fn in_cells(
    f: &mut egui::epaint::text::FontsView<'_>,
    text: &str,
    runs: &[(usize, TextFormat)],
    advance: f32,
) -> Arc<Galley> {
    /// Bytes in `out`, the format, and the section's first char.
    type Section = (Range<usize>, TextFormat, usize);
    // The text laid out, char for char: a tab is a space.
    let mut out = String::with_capacity(text.len());
    // A char of another width starts a section of its own, shrunk if wider; the section
    // after it starts at the next cell.
    let mut sections: Vec<Section> = Vec::new();
    let (mut start, mut chars, mut odd) = (0, 0, false);
    for (end, format) in runs {
        // The section being built, and whether a plain char may still join it.
        let mut cur: Option<(Section, bool)> = None;
        for c in text[start..*end].chars() {
            let w = match c {
                ' '..='~' | '\t' => advance,
                _ => f.glyph_width(&format.font_id, c),
            };
            let fits = (w - advance).abs() <= 0.01;
            // A combining mark (or a joiner, a modifier) stays in its base's section. With
            // none before it the shaper would add a dotted circle, a glyph with no char, which
            // puts the glyphs after it a char off: it is drawn as a space.
            let mark = !fits && extends(c);
            let c = if c == '\t' || mark && cur.is_none() {
                ' '
            } else {
                c
            };
            let mark = mark && cur.is_some();
            let alone = !fits && !mark && c != ' ';
            odd |= mark || alone;
            let at = out.len();
            out.push(c);
            let bytes = at..out.len();
            match &mut cur {
                Some((s, true)) if !alone && !mark => s.0.end = bytes.end,
                Some((s, open)) if mark => (s.0.end, *open) = (bytes.end, false),
                _ => {
                    sections.extend(cur.take().map(|(s, _)| s));
                    let mut format = format.clone();
                    if alone && w > advance {
                        format.line_height = Some(f.row_height(&format.font_id));
                        format.font_id.size *= advance / w;
                    }
                    cur = Some(((bytes, format, chars), !alone));
                }
            }
            chars += 1;
        }
        sections.extend(cur.map(|(s, _)| s));
        start = *end;
    }
    let text = out;
    let job = |lead: &[f32]| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = f32::INFINITY;
        for (k, (bytes, format, _)) in sections.iter().enumerate() {
            job.append(
                &text[bytes.clone()],
                lead.get(k).copied().unwrap_or(0.0),
                format.clone(),
            );
        }
        job
    };
    let first = f.layout_job(job(&[]));
    if !odd {
        return first;
    }
    // Where the shaper put each char; egui keeps a glyph a char.
    let xs: Vec<f32> = first
        .rows
        .iter()
        .flat_map(|r| r.glyphs.iter().map(move |g| r.pos.x + g.pos.x))
        .collect();
    if xs.len() != chars {
        return first;
    }
    // Each section moved to its first char's cell, less what the ones before it moved.
    let mut moved = 0.0;
    let lead: Vec<f32> = sections
        .iter()
        .map(|&(_, _, c)| {
            let l = c as f32 * advance - xs[c] - moved;
            moved += l;
            l
        })
        .collect();
    if lead.iter().all(|l| l.abs() < 0.01) {
        return first;
    }
    f.layout_job(job(&lead))
}

/// Whether `c` belongs to the grapheme before it: a combining mark, a joiner, a modifier.
fn extends(c: char) -> bool {
    let mut b = [b'a'; 5];
    let n = 1 + c.encode_utf8(&mut b[1..]).len();
    std::str::from_utf8(&b[..n]).is_ok_and(|s| s.graphemes(true).count() == 1)
}

/// A long line. Column `c` is at x `c * advance`; wrapped, it is at row `c / cols`, x
/// `(c % cols) * advance`. The galleys of the pieces on screen put every char in a cell of
/// that width ([`in_cells`]), so they agree with this wherever the line is cut.
struct Long {
    /// The line's chars.
    len: usize,
    /// Chars a row when wrapped, else `usize::MAX`.
    cols: usize,
    advance: f32,
    /// The column at x0: the slice's first, unwrapped; 0 wrapped.
    base: usize,
    /// The columns on screen and their galley: the slice, or each row of it wrapped.
    pieces: Vec<(Range<usize>, Arc<Galley>)>,
}

impl Long {
    fn rows(&self) -> usize {
        self.len.div_ceil(self.cols).max(1)
    }

    /// The row of column `c`: where a row ends, the next one's start, except at the end.
    fn row(&self, c: usize) -> usize {
        (c / self.cols).min(self.rows() - 1)
    }

    /// Where column `c` is by the advance alone.
    fn fixed(&self, c: usize) -> Pos2 {
        let r = self.row(c);
        // Unwrapped, the row is 0; wrapped, the base is.
        let col = c as f64 - (r * self.cols) as f64 - self.base as f64;
        pos2((col * f64::from(self.advance)) as f32, r as f32 * line_h())
    }

    /// The piece that shows column `c`, and where its galley starts.
    fn piece(&self, c: usize) -> Option<(usize, &Arc<Galley>, Pos2)> {
        let unwrapped = self.cols == usize::MAX;
        self.pieces
            .iter()
            .find(|(r, _)| {
                r.start <= c && (c < r.end || c == r.end && (unwrapped || c == self.len))
            })
            .map(|(r, g)| (r.start, g, self.fixed(r.start)))
    }

    fn pos(&self, c: usize) -> Rect {
        match self.piece(c) {
            Some((s, g, o)) => g
                .pos_from_cursor(CCursor::new(c - s))
                .translate(o.to_vec2()),
            None => Rect::from_min_size(self.fixed(c), vec2(0.0, line_h())),
        }
    }

    /// The column nearest to `p`: its row by y, then the piece on that row, else by the
    /// advance, held to the row.
    fn cursor(&self, p: Vec2) -> usize {
        let r = ((p.y / line_h()).max(0.0) as usize).min(self.rows() - 1);
        let (a, b) = match self.cols {
            usize::MAX => (0, self.len),
            cols => (r * cols, ((r + 1) * cols).min(self.len)),
        };
        for (cols, g) in self.pieces.iter().filter(|(c, _)| self.row(c.start) == r) {
            let x = p.x - self.fixed(cols.start).x;
            if (0.0..=g.size().x).contains(&x) {
                return cols.start + g.cursor_from_pos(vec2(x, g.size().y / 2.0)).index.0;
            }
            if x > g.size().x {
                let past = ((x - g.size().x) / self.advance).round() as usize;
                return (cols.end + past).min(b);
            }
        }
        let start = if self.cols == usize::MAX {
            self.base
        } else {
            a
        };
        let col = start as f64 + (f64::from(p.x) / f64::from(self.advance)).round();
        (col.max(0.0) as usize).clamp(a, b)
    }

    /// As [`CodeView::spans`]: rows on screen only, wrapped.
    fn spans(&self, cols: Range<usize>, past_end: bool) -> Vec<(f32, f32, f32)> {
        let reach = |x1: f32| x1 + self.advance * 0.5;
        if self.cols == usize::MAX {
            if cols.is_empty() && !past_end {
                return Vec::new();
            }
            let x1 = if past_end {
                reach(self.pos(self.len).min.x)
            } else {
                self.pos(cols.end).min.x
            };
            return vec![(self.pos(cols.start).min.x, x1, 0.0)];
        }
        let mut out = Vec::new();
        for (r, g) in &self.pieces {
            let o = self.fixed(r.start);
            let x = |c: usize| o.x + g.pos_from_cursor(CCursor::new(c - r.start)).min.x;
            let (from, to) = (cols.start.max(r.start), cols.end.min(r.end));
            let reaches = past_end && r.end == self.len && cols.start <= r.end;
            if from < to || reaches {
                let x1 = if reaches {
                    reach(o.x + g.size().x)
                } else {
                    x(to)
                };
                out.push((x(from.min(r.end)), x1, o.y));
            }
        }
        out
    }
}

impl Shaped {
    /// Where positions are measured from, right of the line's origin.
    fn x0(&self) -> f64 {
        match self {
            Shaped::Whole(_) => 0.0,
            Shaped::Long(g) => g.base as f64 * f64::from(g.advance),
        }
    }

    /// The caret's place at column `col`, as `Galley::pos_from_cursor`.
    fn pos(&self, col: usize) -> Rect {
        match self {
            Shaped::Whole(g) => g.pos_from_cursor(at_col(col)),
            Shaped::Long(g) => g.pos(col),
        }
    }

    /// The column nearest to `p`.
    fn cursor(&self, p: Vec2) -> usize {
        match self {
            Shaped::Whole(g) => g.cursor_from_pos(p).index.0,
            Shaped::Long(g) => g.cursor(p),
        }
    }

    fn spans(&self, cols: Range<usize>, past_end: bool, advance: f32) -> Vec<(f32, f32, f32)> {
        match self {
            Shaped::Whole(g) => CodeView::spans(g, cols, past_end, advance),
            Shaped::Long(g) => g.spans(cols, past_end),
        }
    }

    /// The line's width from its origin (not from x0). Unwrapped, a piece's galley may reach
    /// past its cells if a glyph defeats [`in_cells`]; the scroll width then takes it in.
    fn width(&self) -> f32 {
        match self {
            Shaped::Whole(g) => g.size().x,
            Shaped::Long(g) if g.cols == usize::MAX => {
                g.pieces.iter().fold(g.len as f32 * g.advance, |w, (r, p)| {
                    w.max((self.x0() + f64::from(g.fixed(r.start).x + p.size().x)) as f32)
                })
            }
            Shaped::Long(g) => g.cols as f32 * g.advance,
        }
    }

    fn rows(&self) -> usize {
        match self {
            Shaped::Whole(g) => g.rows.len().max(1),
            Shaped::Long(g) => g.rows(),
        }
    }

    /// The top right of the line's last char.
    fn end(&self) -> Pos2 {
        match self {
            Shaped::Whole(g) => g
                .rows
                .last()
                .map_or(pos2(0.0, 0.0), |r| pos2(r.rect().right(), r.pos.y)),
            Shaped::Long(g) => g.pos(g.len).min,
        }
    }

    /// Paints the line with x0 at `at`.
    fn paint(&self, painter: &egui::Painter, at: Pos2, colour: egui::Color32) {
        match self {
            Shaped::Whole(g) => painter.galley(at, g.clone(), colour),
            Shaped::Long(g) => {
                for (r, galley) in &g.pieces {
                    painter.galley(at + g.fixed(r.start).to_vec2(), galley.clone(), colour);
                }
            }
        }
    }
}

/// A caret's place at char `col` of a line. Where a wrapped line breaks, the caret is at the
/// start of the next row, not the end of the one above: Down from there goes on.
fn at_col(col: usize) -> CCursor {
    CCursor {
        prefer_next_row: true,
        ..CCursor::new(col)
    }
}

/// The chars of line `l` without its line break (LF, CRLF or CR).
pub(crate) fn line_range(rope: &Rope, l: usize) -> Range<usize> {
    let start = rope.line_to_char(l);
    let line = rope.line(l);
    let mut n = line.len_chars();
    if n > 0 && line.char(n - 1) == '\n' {
        n -= 1;
    }
    if n > 0 && line.char(n - 1) == '\r' {
        n -= 1;
    }
    start..start + n
}

/// The text of line `l` without its line break, borrowed from the rope when the line sits in
/// one chunk (most lines), copied otherwise.
pub(crate) fn line_text(rope: &Rope, l: usize) -> Cow<'_, str> {
    rope.slice(line_range(rope, l)).into()
}

/// Semantic colours (M12): byte spans of identifiers per line, keyed by [`text_hash`] of the
/// line's text.
pub type Semantic = std::collections::HashMap<u64, Vec<(usize, usize, egui::Color32)>>;

/// FNV-1a of a line's text: the key of its semantic spans.
pub fn text_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Appends `text[start..end]` (a plain span) with the semantic colours that fall in it.
fn append_overlaid(
    job: &mut LayoutJob,
    text: &str,
    (start, end): (usize, usize),
    over: &[(usize, usize, egui::Color32)],
    font: &FontId,
) {
    let plain = luau::text_format(Tok::Plain, font);
    let mut pos = start;
    for &(a, b, colour) in over {
        let (a, b) = (a.max(start), b.min(end));
        if a >= b || a < pos {
            continue;
        }
        if a > pos {
            job.append(&text[pos..a], 0.0, plain.clone());
        }
        let mut f = plain.clone();
        f.color = colour;
        job.append(&text[a..b], 0.0, f);
        pos = b;
    }
    if pos < end {
        job.append(&text[pos..end], 0.0, plain);
    }
}

/// The text of `p`'s line around `p` (no line break), the char it starts at, and `p`'s byte
/// offset in it when `p` is inside the line's text (`None` when it sits in the line break).
/// shortcut: only 128 chars either side, so a long line costs no more than a short one (B3);
/// a grapheme of more chars than that is stepped in parts. Widen it if one shows up.
fn in_line(rope: &Rope, p: usize) -> (usize, Cow<'_, str>, Option<usize>) {
    const REACH: usize = 128;
    let lr = line_range(rope, rope.char_to_line(p));
    let start = p.saturating_sub(REACH).max(lr.start);
    let text: Cow<'_, str> = rope.slice(start..(p + REACH).min(lr.end).max(start)).into();
    let byte = (p <= lr.end).then(|| {
        text.char_indices()
            .nth(p - start)
            .map_or(text.len(), |(b, _)| b)
    });
    (start, text, byte)
}

/// The grapheme before `p` (an emoji with modifiers is one step), treating CRLF as one.
fn prev_char(rope: &Rope, p: usize) -> usize {
    if p >= 2 && rope.char(p - 1) == '\n' && rope.char(p - 2) == '\r' {
        return p - 2;
    }
    let (from, text, byte) = in_line(rope, p);
    match byte {
        Some(b) if b > 0 => {
            let start = text[..b]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i);
            from + text[..start].chars().count()
        }
        _ => p.saturating_sub(1),
    }
}

/// The grapheme after `p`, treating CRLF as one.
fn next_char(rope: &Rope, p: usize) -> usize {
    match rope.get_char(p) {
        None => p,
        Some('\r') if rope.get_char(p + 1) == Some('\n') => p + 2,
        Some('\n' | '\r') => p + 1,
        Some(_) => {
            let (_, text, byte) = in_line(rope, p);
            let b = byte.unwrap_or(text.len());
            let g = text[b..]
                .graphemes(true)
                .next()
                .map_or(1, |g| g.chars().count());
            p + g.max(1)
        }
    }
}

/// 0 whitespace, 1 punctuation, 2 word characters.
fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        2
    } else if c.is_whitespace() {
        0
    } else {
        1
    }
}

/// Start of the word before `p`: skips whitespace, then one run of the same class.
fn word_left(rope: &Rope, p: usize) -> usize {
    let mut i = p;
    while i > 0 && class(rope.char(i - 1)) == 0 {
        i -= 1;
    }
    if i > 0 {
        let k = class(rope.char(i - 1));
        while i > 0 && class(rope.char(i - 1)) == k {
            i -= 1;
        }
    }
    i
}

/// End of the word after `p`: skips whitespace, then one run of the same class.
fn word_right(rope: &Rope, p: usize) -> usize {
    let len = rope.len_chars();
    let mut i = p;
    while i < len && class(rope.char(i)) == 0 {
        i += 1;
    }
    if i < len {
        let k = class(rope.char(i));
        while i < len && class(rope.char(i)) == k {
            i += 1;
        }
    }
    i
}

/// The run of same-class chars around `p` (the char after `p`, or before it at a line end).
fn word_at(rope: &Rope, p: usize) -> Range<usize> {
    let len = rope.len_chars();
    let at = match rope.get_char(p) {
        Some(c) if c != '\n' && c != '\r' => p,
        _ if p > 0 => p - 1,
        _ => return p..p,
    };
    let k = class(rope.char(at));
    let (mut a, mut b) = (at, at + 1);
    while a > 0 && class(rope.char(a - 1)) == k && !matches!(rope.char(a - 1), '\n' | '\r') {
        a -= 1;
    }
    while b < len && class(rope.char(b)) == k && !matches!(rope.char(b), '\n' | '\r') {
        b += 1;
    }
    a..b
}

/// Moves each selection's head to `f(rope, selection)`. Without `extend`, the selection
/// collapses to a caret there.
fn move_heads(doc: &mut Document, extend: bool, mut f: impl FnMut(&Rope, &Selection) -> usize) {
    let rope = doc.rope();
    let primary = doc.selections().primary_index();
    let out = doc
        .selections()
        .iter()
        .map(|s| {
            let head = f(rope, s);
            if extend {
                Selection {
                    anchor: s.anchor,
                    head,
                }
            } else {
                Selection::caret(head)
            }
        })
        .collect();
    doc.set_selections(Selections::new(out, primary));
}

/// Backspace or Delete of one char at every caret joins the `run` of them in one undo step
/// (§4.29); a word or a selection deleted is a step of its own.
fn delete_kind(doc: &Document, word: bool, run: EditKind) -> EditKind {
    if !word && doc.selections().iter().all(|s| s.range().is_empty()) {
        run
    } else {
        EditKind::Other
    }
}

/// Deletes, for each selection, the range `f` gives (overlaps merged).
fn delete_ranges(
    doc: &mut Document,
    now: f64,
    kind: EditKind,
    mut f: impl FnMut(&Rope, Range<usize>) -> Option<Range<usize>>,
) {
    let rope = doc.rope();
    let mut ranges: Vec<Range<usize>> = doc
        .selections()
        .iter()
        .filter_map(|s| f(rope, s.range()))
        .filter(|r| !r.is_empty())
        .collect();
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    let len = rope.len_chars();
    if let Some(cs) = ChangeSet::replace(len, merged.into_iter().map(|r| (r, ""))) {
        doc.edit(cs, kind, now);
    }
}

/// Tab: inserts the file's indent unit (a tab, or its spaces, §4.29) at each caret, or
/// indents every line a multi-line selection touches. Shift+Tab: outdents those lines by one
/// tab or up to 4 spaces.
fn tab(doc: &mut Document, outdent: bool, now: f64) {
    let rope = doc.rope();
    let unit = editing::indent_unit(rope);
    let multi_line = doc
        .selections()
        .iter()
        .any(|s| rope.char_to_line(s.range().start) != rope.char_to_line(s.range().end));
    if !outdent && !multi_line {
        doc.insert(unit, now);
        return;
    }
    let mut lines: Vec<usize> = Vec::new();
    for s in doc.selections().iter() {
        let r = s.range();
        let first = rope.char_to_line(r.start);
        let mut last = rope.char_to_line(r.end);
        // A selection that ends at the start of a line does not touch that line.
        if last > first && rope.line_to_char(last) == r.end {
            last -= 1;
        }
        lines.extend(first..=last);
    }
    lines.dedup();
    let edits: Vec<(Range<usize>, &str)> = lines
        .into_iter()
        .filter_map(|l| {
            let start = rope.line_to_char(l);
            if !outdent {
                return Some((start..start, unit));
            }
            let line = rope.line(l);
            let n = if line.get_char(0) == Some('\t') {
                1
            } else {
                line.chars().take(4).take_while(|c| *c == ' ').count()
            };
            (n > 0).then_some((start..start + n, ""))
        })
        .collect();
    if let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) {
        doc.edit(cs, EditKind::Other, now);
    }
}

/// The text of the non-empty selections, joined by the document's line ending.
fn selected_text(doc: &Document) -> String {
    let rope = doc.rope();
    let parts: Vec<String> = doc
        .selections()
        .iter()
        .filter(|s| !s.range().is_empty())
        .map(|s| rope.slice(s.range()).to_string())
        .collect();
    parts.join(doc.newline())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, PointerButton, RawInput};

    struct Harness {
        ctx: Context,
        view: CodeView,
        doc: Document,
        t: f64,
        copied: Vec<String>,
    }

    /// The class of the token at a char tells a keyword from the same word in a string or
    /// a comment (the keyword notes of a hover ask this).
    #[test]
    fn the_class_at_a_char_is_known_once_its_line_is_lexed() {
        let mut h = Harness::new("local s = \"for\" -- for\nfor i = 1, 2 do end\n");
        h.frame(vec![]);
        let at = |h: &Harness, i: usize| h.view.tok_at(h.doc.rope(), i);
        assert_eq!(at(&h, 0), Some(Tok::Keyword));
        assert_eq!(at(&h, 11), Some(Tok::Str), "`for` inside the string");
        assert_eq!(at(&h, 19), Some(Tok::Comment), "`for` inside the comment");
        assert_eq!(at(&h, 23), Some(Tok::Keyword), "the loop's `for`");
        // Past the text's end: the last line, which has no token there.
        assert_eq!(at(&h, 10_000), None);
    }

    #[test]
    fn screen_readers_get_the_visible_lines_and_the_caret() {
        use egui::accesskit::Role;
        let mut h = Harness::new("local a = 1\nprint(a)\n");
        h.view.label = "Main.luau".into();
        h.set_caret(14); // `i` in `print`: line 2, column 2
        h.ctx.enable_accesskit();
        let (view, doc) = (&mut h.view, &mut h.doc);
        let mut out = h.ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                focused: true,
                ..Default::default()
            },
            |ui| {
                view.show(ui, doc);
            },
        );
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on");
        let node = |id: egui::accesskit::NodeId| {
            update.nodes.iter().find(|(n, _)| *n == id).map(|(_, n)| n)
        };
        let id = h.view.id();
        let code = node(id.accesskit_id()).expect("the code view's node");
        assert_eq!(code.role(), Role::MultilineTextInput);
        assert_eq!(code.label(), Some("Main.luau"));
        let runs: Vec<String> = code
            .children()
            .iter()
            .filter_map(|c| node(*c))
            .filter(|n| n.role() == Role::TextRun)
            .map(|n| n.value().unwrap_or_default().to_string())
            .collect();
        assert_eq!(runs, ["local a = 1\n", "print(a)\n", ""]);
        let sel = code.text_selection().expect("the caret");
        assert_eq!(sel.focus.node, id.with(1usize).with(0usize).accesskit_id());
        assert_eq!(sel.focus.character_index, 2);
        assert_eq!(sel.anchor, sel.focus);
    }

    impl Harness {
        fn new(text: &str) -> Self {
            let ctx = Context::default();
            theme::choose(&ctx, false);
            let mut h = Harness {
                ctx,
                view: CodeView::new(Id::unique("code")),
                doc: Document::new(text),
                t: 0.0,
                copied: Vec::new(),
            };
            h.view.request_focus();
            h.frame(vec![]);
            h.frame(vec![]);
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.t += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                time: Some(self.t),
                events,
                focused: true,
                ..Default::default()
            };
            let (view, doc) = (&mut self.view, &mut self.doc);
            let mut out = self.ctx.run_ui(input, |ui| {
                view.show(ui, doc);
            });
            out.textures_delta.clear(); // no renderer here
            for cmd in out.platform_output.commands {
                if let egui::OutputCommand::CopyText(s) = cmd {
                    self.copied.push(s);
                }
            }
        }

        fn key(&mut self, key: Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
        }

        fn typed(&mut self, s: &str) {
            self.frame(vec![Event::Text(s.into())]);
        }

        fn caret(&self) -> usize {
            self.doc.selections().primary().head
        }

        fn set_caret(&mut self, at: usize) {
            self.doc
                .set_selections(Selections::single(Selection::caret(at)));
        }

        fn click(&mut self, p: Pos2, modifiers: Modifiers) {
            let button = |pressed| Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            };
            // Held modifiers reach egui's input state as `ModifiersChanged`.
            self.frame(vec![
                Event::ModifiersChanged(modifiers),
                Event::PointerMoved(p),
                button(true),
            ]);
            self.frame(vec![
                button(false),
                Event::ModifiersChanged(Modifiers::NONE),
            ]);
        }

        fn focused(&self) -> bool {
            self.ctx.memory(|m| m.has_focus(Id::unique("code")))
        }
    }

    const NONE: Modifiers = Modifiers::NONE;

    #[test]
    fn editing_keys_graphemes_and_backspace_runs() {
        // A Backspace run is one undo step.
        let mut h = Harness::new("abcd");
        h.set_caret(4);
        for _ in 0..3 {
            h.key(Key::Backspace, NONE);
        }
        assert_eq!(h.doc.text(), "a");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "abcd");
        // So is a Delete run; a word deleted is a step of its own.
        let mut h = Harness::new("abcd ef");
        h.set_caret(0);
        for _ in 0..3 {
            h.key(Key::Delete, NONE);
        }
        h.key(Key::Delete, Modifiers::CTRL);
        assert_eq!(h.doc.text(), " ef");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "d ef");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "abcd ef");
        // 👍🏽 is two chars and one grapheme.
        let mut h = Harness::new("a👍🏽b");
        h.set_caret(1);
        h.key(Key::ArrowRight, NONE);
        assert_eq!(h.caret(), 3);
        h.key(Key::Backspace, NONE);
        assert_eq!(h.doc.text(), "ab");
        // Enter indents after an opener; typing `end` steps back out.
        let mut h = Harness::new("if x then");
        h.set_caret(9);
        h.key(Key::Enter, NONE);
        h.typed("e");
        h.typed("n");
        h.typed("d");
        assert_eq!(h.doc.text(), "if x then\nend");
        // A pair, then Backspace inside it removes both.
        h.typed("(");
        assert_eq!(h.doc.text(), "if x then\nend()");
        h.key(Key::Backspace, NONE);
        assert_eq!(h.doc.text(), "if x then\nend");
        // Ctrl+/, Alt+Up, Ctrl+Shift+K.
        h.key(Key::Slash, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "if x then\n-- end");
        h.key(Key::ArrowUp, Modifiers::ALT);
        assert_eq!(h.doc.text(), "-- end\nif x then");
        h.key(Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(h.doc.text(), "if x then");
        // Shift+Alt+A wraps the selection; the letter egui also sends as text isn't typed.
        h.doc
            .set_selections(Selections::single(Selection { anchor: 3, head: 4 }));
        h.frame(vec![
            Event::Key {
                key: Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::SHIFT | Modifiers::ALT,
            },
            Event::Text("A".into()),
        ]);
        assert_eq!(h.doc.text(), "if --[[ x ]] then");
        // A file type with no known syntax: nothing changes, and the note says why.
        h.view.comments = editing::Comments::default();
        h.key(Key::Slash, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "if --[[ x ]] then");
        assert!(h.view.note.take().unwrap().contains("doesn't know how"));
    }

    /// What a view follows from the settings (ADR 0023): no line numbers narrows the gutter
    /// by their width, and without auto-close a bracket is typed alone.
    #[test]
    fn a_view_follows_its_options() {
        let mut h = Harness::new("local a = 1");
        let with_numbers = h.view.gutter_w;
        h.view.options.line_numbers = false;
        h.view.options.highlight_line = false;
        h.frame(vec![]);
        let advance = h
            .ctx
            .fonts_mut(|f| f.glyph_width(&theme::mono(theme::code_size()), '0'));
        assert!((with_numbers - h.view.gutter_w - 3.0 * advance).abs() < 0.01);
        h.set_caret(11);
        h.typed("(");
        assert_eq!(h.doc.text(), "local a = 1()", "the pair, by default");
        h.view.options.auto_close = false;
        h.typed("(");
        assert_eq!(h.doc.text(), "local a = 1(()");
        // The line height follows the code's size, in the proportion of 20 to 14.
        assert_eq!(line_h(), theme::code_line());
        assert_eq!(theme::code_line(), 20.0, "at the default size");
    }

    /// Soft wrap (ADR 0006, amended): a long line takes the rows its layout wraps it into,
    /// Up and Down step through those rows, a click lands on the row it is on, and the line
    /// after it starts below them. Nothing scrolls sideways.
    #[test]
    fn a_long_line_wraps_and_is_walked_row_by_row() {
        let words: String = (0..60).map(|i| format!("word{i:02} ")).collect();
        let text = format!("short\n{}\nlast", words.trim_end());
        let mut h = Harness::new(&text);
        h.view.options.wrap = true;
        h.frame(vec![]);
        h.frame(vec![]);
        let rows = h.view.line_rows(1);
        assert!(rows >= 3, "{rows} rows for {} chars", words.len());
        let w = h.view.wrap.as_ref().unwrap();
        assert_eq!(
            w.starts,
            [0, 1, 1 + rows as u32, 2 + rows as u32],
            "rows from the layout"
        );

        // Down from the first line's start: the long line's first row, then its second.
        h.set_caret(0);
        h.key(Key::ArrowDown, NONE);
        let first = h.caret();
        assert_eq!(h.doc.rope().char_to_line(first), 1);
        h.key(Key::ArrowDown, NONE);
        let second = h.caret();
        assert_eq!(h.doc.rope().char_to_line(second), 1, "still the long line");
        assert!(second > first + 20, "{first} then {second}");
        // Down from its last row reaches the last line; Up comes back into the long line.
        for _ in 0..rows {
            h.key(Key::ArrowDown, NONE);
        }
        assert_eq!(h.doc.rope().char_to_line(h.caret()), 2);
        h.key(Key::ArrowUp, NONE);
        assert_eq!(h.doc.rope().char_to_line(h.caret()), 1);
        // A click on the long line's third row lands on that row.
        let (row_start, _) = (h.doc.rope().line_to_char(1), ());
        let origin_y = MARGIN + 0.0;
        let gutter = h.view.gutter_w;
        let p = pos2(gutter + MARGIN + 30.0, origin_y + 3.5 * line_h());
        h.click(p, NONE);
        let clicked = h.caret();
        assert_eq!(h.doc.rope().char_to_line(clicked), 1);
        assert!(clicked > second, "a later row: {clicked} after {second}");
        // The line after the long one is under its rows.
        let y = (1 + rows) as f32 * line_h() + line_h() / 2.0;
        assert_eq!(h.view.line_at_y(h.doc.rope(), y), 2);
        assert!(clicked >= row_start);
        // Typing shortens the line: its rows follow.
        h.set_caret(h.doc.rope().line_to_char(1));
        h.key(Key::K, Modifiers::COMMAND | Modifiers::SHIFT);
        h.frame(vec![]);
        assert_eq!(h.doc.rope().len_lines(), 2);
        assert_eq!(h.view.wrap.as_ref().unwrap().starts, [0, 1, 2]);
        // Wrap off: one row a line again.
        h.view.options.wrap = false;
        h.frame(vec![]);
        assert!(h.view.wrap.is_none() && h.view.line_rows(0) == 1);
    }

    /// The vertices one frame of the harness's view tessellates into.
    fn vertices(h: &mut Harness) -> usize {
        let (view, doc) = (&mut h.view, &mut h.doc);
        h.t += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
            time: Some(h.t),
            focused: true,
            ..Default::default()
        };
        let mut out = h.ctx.run_ui(input, |ui| {
            view.show(ui, doc);
        });
        out.textures_delta.clear();
        h.ctx
            .tessellate(out.shapes, out.pixels_per_point)
            .iter()
            .map(|p| match &p.primitive {
                egui::epaint::Primitive::Mesh(m) => m.vertices.len(),
                egui::epaint::Primitive::Callback(_) => 0,
            })
            .sum()
    }

    /// B3: a line of a million chars is laid out only where it shows, so a frame's vertices
    /// stay those of a screenful (the whole line made a 335 MB vertex buffer at 4 MB, over
    /// wgpu's limit); it is drawn plain, past a grammar's limit; and the caret, Home, End,
    /// a click and the sideways scroll all agree on where its chars are.
    #[test]
    fn a_long_line_is_laid_out_only_where_it_shows() {
        let unit = "0123456789abcdef";
        let len = 1 << 20;
        let mut h = Harness::new(&format!("{}\nshort", unit.repeat(len / unit.len())));
        let short = vertices(&mut h);
        assert!(short < 60_000, "{short} vertices");
        assert_eq!(h.view.lines[0].spans, [(len as u32, Tok::Plain)], "plain");
        let advance = h.view.advance;
        assert_eq!(h.view.max_width, len as f32 * advance, "the scroll width");

        // The caret in the middle: the view scrolls there and draws it on screen.
        let mid = len / 2 + 3;
        h.set_caret(mid);
        h.view.reveal_caret();
        h.frame(vec![]);
        let n = vertices(&mut h);
        assert!(n < 60_000, "{n} vertices in the middle of the line");
        let c = h.view.caret_screen.expect("the caret is drawn");
        assert!((0.0..800.0).contains(&c.min.x), "on screen: {c:?}");
        // A click on a char's left half puts the caret before it (the caret's rect starts a
        // point left of its place).
        let p = pos2(c.min.x + 1.0 + 2.2 * advance, c.center().y);
        h.click(p, NONE);
        assert_eq!(h.caret(), mid + 2);
        // Shift+End selects to the end, which the view follows; Home goes back to 0.
        h.key(Key::End, Modifiers::SHIFT);
        h.frame(vec![]);
        assert_eq!(h.doc.selections().primary().range(), mid + 2..len);
        let c = h.view.caret_screen.expect("the caret at the end");
        assert!((0.0..800.0).contains(&c.min.x), "{c:?}");
        assert!(vertices(&mut h) < 60_000);
        h.key(Key::Home, NONE);
        h.frame(vec![]);
        assert_eq!(h.caret(), 0);
        let c = h.view.caret_screen.unwrap();
        assert!((c.min.x - (h.view.gutter_w + MARGIN)).abs() < 2.0, "{c:?}");
        // Right and Backspace on the long line, and Down to the next one.
        h.key(Key::ArrowRight, NONE);
        h.key(Key::Backspace, NONE);
        assert_eq!(h.doc.rope().char(0), '1');
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.doc.rope().char_to_line(h.caret()), 1);
    }

    /// B3: a long line still under a grammar's limit keeps the lexer's colours in its slice,
    /// cut at chars of two bytes without a panic.
    #[test]
    fn a_long_line_under_the_lexing_limit_keeps_its_colours() {
        let line = "s = \"é\"; ".repeat(1_500);
        let len = line.chars().count();
        assert!(len > LONG_LINE && line.len() < crate::grammar::MAX_LINE);
        let mut h = Harness::new(&line);
        h.set_caret(len / 2 + 1);
        h.view.reveal_caret();
        h.frame(vec![]);
        h.frame(vec![]);
        let font = theme::mono(theme::code_size());
        let (view, doc) = (&mut h.view, &h.doc);
        let mut out = h.ctx.run_ui(RawInput::default(), |ui| {
            let Shaped::Long(g) = view.galley(ui, doc.rope(), 0, &font) else {
                panic!("not laid out as a long line");
            };
            let (cols, galley) = &g.pieces[0];
            assert!(cols.start > 0 && cols.end < len, "a slice: {cols:?}");
            let colours: std::collections::HashSet<_> =
                galley.job.sections.iter().map(|s| s.format.color).collect();
            assert!(colours.len() > 1, "coloured");
        });
        out.textures_delta.clear();
        assert!(h.view.caret_screen.is_some());
    }

    /// B3 with soft wrap: a long line wraps every `cols` chars, Down steps one row of it, a
    /// click lands on the row it is on, and only the rows on screen are laid out.
    #[test]
    fn a_long_wrapped_line_is_laid_out_by_the_row() {
        let unit = "0123456789abcdef";
        let len = 1 << 18;
        let mut h = Harness::new(&format!("{}\nshort", unit.repeat(len / unit.len())));
        h.view.options.wrap = true;
        h.frame(vec![]);
        h.frame(vec![]);
        let cols = h.view.wrap.as_ref().unwrap().cols;
        assert_eq!(h.view.line_rows(0), len.div_ceil(cols));
        assert!(vertices(&mut h) < 60_000);
        h.set_caret(5);
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.caret(), cols + 5, "one row down");
        // Far down the line: the view follows, and a click on the row below the caret's
        // lands one row on.
        h.set_caret(len / 2);
        h.view.reveal_caret();
        h.frame(vec![]);
        h.frame(vec![]);
        let c = h.view.caret_screen.expect("drawn");
        assert!((0.0..400.0).contains(&c.min.y), "{c:?}");
        assert!(vertices(&mut h) < 60_000);
        h.click(pos2(c.min.x + 1.0, c.center().y + line_h()), NONE);
        assert_eq!(h.caret(), len / 2 + cols);
        // The line's end, and the line after it.
        h.key(Key::End, NONE);
        assert_eq!(h.caret(), len);
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.doc.rope().char_to_line(h.caret()), 1);
    }

    /// B3, after review: on a long line of tabs, CJK, an emoji, an icon wider than a char,
    /// a narrower square and a combining mark every char takes a cell of one advance, so End
    /// reaches the end past tabs, the caret is drawn where the view followed it and stays
    /// there, a click lands on the char, and wrapped rows fit the view.
    #[test]
    fn a_long_line_puts_every_char_in_a_cell() {
        let unit = "ab\t\u{4e2d}\u{6587}\u{f000}\u{1f600}e\u{301}\u{25a0};c";
        let line = format!("{}{}\t\t\tend", "x".repeat(12_000), unit.repeat(500));
        let len = line.chars().count();
        let mut h = Harness::new(&format!("{line}\nshort"));
        let advance = h.view.advance;
        let font = theme::mono(theme::code_size());
        let width = |h: &Harness, c| h.ctx.fonts_mut(|f| f.glyph_width(&font, c));
        assert!(width(&h, '\u{f000}') > advance * 1.5, "the icon is wider");
        assert!(
            width(&h, '\u{25a0}') < advance - 0.5,
            "the square is narrower"
        );
        // The galley of each piece on screen agrees with the advance, char by char.
        let cells = |h: &mut Harness| {
            let (view, doc) = (&mut h.view, &h.doc);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0))),
                time: Some(h.t),
                ..Default::default()
            };
            let mut out = h.ctx.run_ui(input, |ui| {
                let Shaped::Long(g) = view.galley(ui, doc.rope(), 0, &font) else {
                    panic!("not a long line");
                };
                for (cols, p) in &g.pieces {
                    let o = g.fixed(cols.start);
                    for c in cols.clone() {
                        let x = o.x + p.pos_from_cursor(CCursor::new(c - cols.start)).min.x;
                        // Within the pixel egui rounds a glyph's place to, twice.
                        assert!(
                            (x - g.fixed(c).x).abs() < 1.5,
                            "column {c}: {x} not {}; piece {cols:?}, glyphs {:?}",
                            g.fixed(c).x,
                            p.rows
                                .iter()
                                .flat_map(|r| r.glyphs.iter())
                                .skip((c - cols.start).saturating_sub(3))
                                .take(6)
                                .map(|g| (g.chr, g.pos.x, g.advance_width))
                                .collect::<Vec<_>>()
                        );
                    }
                    assert!(p.size().x <= cols.len() as f32 * advance + 1.0);
                }
            });
            out.textures_delta.clear();
            // That frame did not show the view, which lost the focus.
            h.view.request_focus();
            h.frame(vec![]);
        };
        let text_left = h.view.gutter_w + MARGIN;
        let on_screen = |h: &Harness| {
            let c = h.view.caret_screen.expect("the caret is drawn");
            assert!(
                (text_left - 1.5..800.0).contains(&c.min.x),
                "on screen: {c:?}"
            );
            c
        };
        // End, past the tabs at the end.
        h.set_caret(0);
        h.key(Key::End, NONE);
        h.frame(vec![]);
        assert_eq!(h.caret(), len);
        on_screen(&h);
        cells(&mut h);
        // The caret sent along the CJK part, each time with idle frames after; the char two
        // before it is a plain one.
        for at in (12_000..len - 12).step_by(12 * 83) {
            h.set_caret(at);
            h.view.reveal_caret();
            h.frame(vec![]);
            h.frame(vec![]);
            let c = on_screen(&h);
            h.frame(vec![]);
            let again = on_screen(&h);
            assert!(
                (again.min.x - c.min.x).abs() < 1.5,
                "it stays: {c:?}, {again:?}"
            );
            cells(&mut h);
            // A click on the left half of the char two before the caret puts the caret before
            // it (the caret can sit under the minimap, at the view's right edge).
            h.click(pos2(c.min.x + 1.0 - 1.6 * advance, c.center().y), NONE);
            assert_eq!(h.caret(), at - 2);
            h.t += 1.0; // so the next click is not a double one
        }
        // Wrapped, every row of the line fits in the view.
        h.view.options.wrap = true;
        h.set_caret(len - 5);
        h.view.reveal_caret();
        for _ in 0..3 {
            h.frame(vec![]);
        }
        let cols = h.view.wrap.as_ref().unwrap().cols;
        assert!(cols as f32 * advance <= h.view.wrap.as_ref().unwrap().width + 0.5);
        on_screen(&h);
        cells(&mut h);
    }

    /// A char range's place, row by row, in a wrapped galley.
    #[test]
    fn a_range_spans_the_rows_it_is_on() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        // Fonts are there once a frame has run.
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        let font = theme::mono(theme::code_size());
        let mut job = LayoutJob::simple(
            "aaaa bbbb cccc".into(),
            font.clone(),
            egui::Color32::WHITE,
            0.0,
        );
        let advance = ctx.fonts_mut(|f| f.glyph_width(&font, 'a'));
        job.wrap.max_width = advance * 6.0;
        let g = ctx.fonts_mut(|f| f.layout_job(job));
        assert_eq!(g.rows.len(), 3, "three words, a row each");
        let all = CodeView::spans(&g, 0..14, false, advance);
        assert_eq!(all.len(), 3);
        assert!(
            all.windows(2).all(|w| w[1].2 > w[0].2),
            "each lower: {all:?}"
        );
        let one = CodeView::spans(&g, 5..7, false, advance);
        assert_eq!(one.len(), 1);
        let x = |c: usize| g.pos_from_cursor(at_col(c)).min.x;
        assert_eq!((one[0].0, one[0].1), (x(5), x(7)));
        // Past the end: the last row reaches beyond its text.
        let on = CodeView::spans(&g, 10..14, true, advance);
        assert!(on[0].1 > g.rows[2].rect().right());
        assert!(CodeView::spans(&g, 3..3, false, advance).is_empty());
    }

    /// Two views of one document (ADR 0022): each learns of every change, whichever looks
    /// first, and one that fell behind the journal starts again.
    #[test]
    fn two_views_of_one_document_both_follow_edits() {
        let mut doc = Document::new("a\nb\nc\nd\n");
        let mut one = CodeView::new(Id::unique("one"));
        let mut two = CodeView::new(Id::unique("two"));
        (one.valid, two.valid) = (4, 4);
        doc.set_selections(Selections::single(Selection::caret(4)));
        doc.insert("x", 0.0);
        one.sync(&doc);
        two.sync(&doc);
        assert_eq!((one.valid, two.valid), (2, 2), "both from line 3 on");
        (one.valid, two.valid) = (4, 4);
        doc.insert("y", 0.0);
        one.sync(&doc);
        doc.set_selections(Selections::single(Selection::caret(0)));
        doc.insert("z", 0.0);
        two.sync(&doc);
        one.sync(&doc);
        assert_eq!(
            (one.valid, two.valid),
            (0, 0),
            "the lowest of what each missed"
        );
        // More changes than the journal keeps: everything again.
        (one.valid, two.valid) = (4, 4);
        one.sync(&doc);
        for _ in 0..1_100 {
            doc.set_selections(Selections::single(Selection::caret(8)));
            doc.insert("!", 0.0);
        }
        one.sync(&doc);
        assert_eq!(one.valid, 0);
    }

    /// The Edit menu's commands (§4.32) reach the view as queued events, and bring the
    /// focus with them.
    #[test]
    fn queued_events_run_like_keys() {
        let mut h = Harness::new("one two");
        h.set_caret(3);
        h.typed("x");
        h.ctx.memory_mut(|m| m.surrender_focus(Id::unique("code")));
        h.frame(vec![]);
        assert!(!h.focused());
        h.view.queue(Event::Key {
            key: Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        });
        h.frame(vec![]);
        assert_eq!(h.doc.text(), "one two", "undone");
        assert!(h.focused());
        h.doc
            .set_selections(Selections::single(Selection { anchor: 0, head: 3 }));
        h.view.queue(Event::Cut);
        h.frame(vec![]);
        assert_eq!(h.doc.text(), " two");
        assert_eq!(h.copied, ["one"]);
        // The menu's Toggle block comment wraps the selection as Shift+Alt+A does.
        h.doc
            .set_selections(Selections::single(Selection { anchor: 1, head: 4 }));
        h.view.queue_block_comment();
        h.frame(vec![]);
        assert_eq!(h.doc.text(), " --[[ two ]]");
    }

    /// A snippet's stops (§4.28): Tab steps through them, Esc leaves them, and a caret
    /// moved out of the snippet makes Tab a Tab again.
    #[test]
    fn tab_and_esc_in_a_snippet() {
        let stops = || vec![vec![2..3], vec![5..6], vec![7..7]];
        let mut h = Harness::new("f(a, b)\nrest");
        h.view.snippet = editing::Stops::start(&mut h.doc, 0, stops());
        h.typed("x");
        h.key(Key::Tab, NONE);
        h.typed("y");
        assert_eq!(h.doc.text(), "f(x, y)\nrest");
        h.key(Key::Tab, Modifiers::SHIFT);
        assert_eq!(h.doc.selections().primary().range(), 2..3, "back on `x`");
        h.key(Key::Tab, NONE);
        h.key(Key::Tab, NONE);
        assert_eq!(h.caret(), 7, "the end of the snippet");
        assert!(h.view.snippet.is_none());
        h.key(Key::Tab, NONE);
        assert_eq!(h.doc.text(), "f(x, y)\t\nrest", "a plain Tab from here on");
        // Esc leaves the snippet and keeps the focus.
        let mut h = Harness::new("f(a, b)\nrest");
        h.view.snippet = editing::Stops::start(&mut h.doc, 0, stops());
        h.frame(vec![]);
        h.key(Key::Escape, NONE);
        h.frame(vec![]);
        assert!(h.view.snippet.is_none() && h.focused());
        // So does moving the caret out of it.
        h.view.snippet = editing::Stops::start(&mut h.doc, 0, stops());
        h.set_caret(10);
        h.frame(vec![]);
        assert!(h.view.snippet.is_none());
    }

    #[test]
    fn typing_editing_and_undo() {
        let mut h = Harness::new("ab\r\ncd");
        assert!(h.focused());
        h.set_caret(2);
        h.typed("x");
        assert_eq!(h.doc.text(), "abx\r\ncd");
        h.key(Key::Enter, NONE);
        assert_eq!(h.doc.text(), "abx\r\n\r\ncd", "Enter uses the file's CRLF");
        h.key(Key::Backspace, NONE);
        assert_eq!(h.doc.text(), "abx\r\ncd", "Backspace removes CRLF as one");
        h.key(Key::Delete, NONE);
        assert_eq!(h.doc.text(), "abxcd", "Delete removes CRLF as one");
        h.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "abx\r\ncd");
        h.key(Key::Y, Modifiers::COMMAND);
        assert_eq!(h.doc.text(), "abxcd");
        h.set_caret(5);
        h.key(Key::Backspace, Modifiers::CTRL);
        assert_eq!(h.doc.text(), "", "Ctrl+Backspace removes the word");
    }

    #[test]
    fn caret_movement() {
        let mut h = Harness::new("foo bar\nbazinga\nq");
        h.set_caret(0);
        h.key(Key::ArrowRight, Modifiers::CTRL);
        assert_eq!(h.caret(), 3);
        h.key(Key::ArrowRight, Modifiers::CTRL);
        assert_eq!(h.caret(), 7);
        h.key(Key::End, NONE);
        assert_eq!(h.caret(), 7);
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.caret(), 15, "column 7 on the longer line");
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.caret(), 17, "clamped to the short last line");
        h.key(Key::ArrowUp, NONE);
        assert_eq!(h.caret(), 15, "the preferred column comes back");
        h.key(Key::Home, NONE);
        assert_eq!(h.caret(), 8);
        h.key(Key::ArrowLeft, NONE);
        assert_eq!(h.caret(), 7, "Left crosses the line break");
        h.key(Key::ArrowLeft, Modifiers::SHIFT);
        h.key(Key::ArrowLeft, Modifiers::SHIFT);
        assert_eq!(
            h.doc.selections().primary(),
            Selection { anchor: 7, head: 5 }
        );
        h.key(Key::ArrowRight, NONE);
        assert_eq!(
            h.doc.selections().primary(),
            Selection::caret(7),
            "Right collapses to the end"
        );
        h.key(Key::End, Modifiers::CTRL);
        assert_eq!(h.caret(), 17);
        h.key(Key::Home, Modifiers::CTRL);
        assert_eq!(h.caret(), 0);
        h.key(Key::A, Modifiers::COMMAND);
        assert_eq!(h.doc.selections().primary().range(), 0..17);
    }

    #[test]
    fn tab_indents_and_outdents() {
        let mut h = Harness::new("a\nb\nc");
        h.set_caret(0);
        h.key(Key::Tab, NONE);
        assert_eq!(h.doc.text(), "\ta\nb\nc");
        h.doc
            .set_selections(Selections::single(Selection { anchor: 1, head: 4 }));
        h.key(Key::Tab, NONE);
        assert_eq!(
            h.doc.text(),
            "\t\ta\n\tb\nc",
            "a selection over two lines indents both"
        );
        h.key(Key::Tab, Modifiers::SHIFT);
        h.key(Key::Tab, Modifiers::SHIFT);
        assert_eq!(h.doc.text(), "a\nb\nc");
        let mut h = Harness::new("      x");
        h.key(Key::Tab, Modifiers::SHIFT);
        assert_eq!(h.doc.text(), "  x", "outdent removes up to 4 spaces");
    }

    #[test]
    fn clipboard_and_ime() {
        let mut h = Harness::new("one two");
        h.doc
            .set_selections(Selections::single(Selection { anchor: 0, head: 3 }));
        h.frame(vec![Event::Copy]);
        assert_eq!(h.copied, ["one"]);
        h.frame(vec![Event::Cut]);
        assert_eq!(h.doc.text(), " two");
        h.frame(vec![Event::Paste("a\r\nb".into())]);
        assert_eq!(h.doc.text(), "a\nb two", "pasted CRLF follows the LF file");
        h.frame(vec![Event::Ime(ImeEvent::Commit("é".into()))]);
        assert_eq!(h.doc.text(), "a\nbé two");
    }

    #[test]
    fn semantic_colours_overlay_plain_spans() {
        let font = FontId::monospace(14.0);
        let mut job = LayoutJob::default();
        let red = egui::Color32::RED;
        append_overlaid(&mut job, "local game = x", (5, 14), &[(6, 10, red)], &font);
        let parts: Vec<(&str, egui::Color32)> = job
            .sections
            .iter()
            .map(|s| {
                (
                    &job.text[s.byte_range.start.0..s.byte_range.end.0],
                    s.format.color,
                )
            })
            .collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].0, " ");
        assert_eq!(parts[1], ("game", red));
        assert_eq!(parts[2].0, " = x");
        assert_eq!(text_hash("abc"), text_hash("abc"));
        assert_ne!(text_hash("abc"), text_hash("abd"));
    }

    #[test]
    fn folding_hides_lines_and_follows_edits() {
        let src = "if a then\n\tone()\n\ttwo()\nend\nlast()";
        let mut h = Harness::new(src);
        h.set_caret(12); // inside `one()`
        let fold = Modifiers::COMMAND | Modifiers::SHIFT;
        h.key(Key::OpenBracket, fold);
        h.frame(vec![]);
        assert!(h.view.folds.is_folded_header(0));
        assert_eq!(h.view.folds.rows(5), 3, "two lines hidden");
        assert_eq!(h.caret(), 9, "the caret moved to the header's end");
        // Down steps over the hidden lines to `end`.
        h.key(Key::ArrowDown, NONE);
        assert_eq!(h.doc.rope().char_to_line(h.caret()), 3);
        // Typing on the header keeps the fold; the hidden lines keep their place.
        h.set_caret(9);
        h.typed(" ");
        h.frame(vec![]);
        assert!(h.view.folds.is_folded_header(0));
        // A click on the gutter row 1 lands on `end`, the next shown line.
        let l = h.view.line_at_y(h.doc.rope(), line_h() + 1.0);
        assert_eq!(l, 3);
        // Ctrl+Shift+] on the header opens it.
        h.set_caret(0);
        h.key(Key::CloseBracket, fold);
        assert!(h.view.folds.is_empty());
        // Fold all, then a jump into the body opens it again.
        h.view.fold_all(&mut h.doc);
        assert!(!h.view.folds.is_empty());
        h.view.jump(&mut h.doc, 2, 2);
        h.frame(vec![]);
        assert!(h.view.folds.is_empty(), "a jump into a fold opens it");
    }

    #[test]
    fn multi_cursor_mouse_keys_and_ime() {
        let mut h = Harness::new("alpha beta\nsecond line\nthird");
        // Alt+Click on line 1's end adds a caret; the first one stays.
        h.set_caret(0);
        h.click(pos2(790.0, 38.0), Modifiers::ALT);
        assert_eq!(h.doc.selections().iter().count(), 2);
        h.typed("x");
        assert_eq!(h.doc.text(), "xalpha beta\nsecond linex\nthird");
        // Esc keeps the primary (the new caret) and the focus.
        h.key(Key::Escape, NONE);
        h.frame(vec![]);
        assert_eq!(h.doc.selections().iter().count(), 1);
        assert_eq!(h.caret(), 24);
        assert!(h.focused(), "one Esc only drops the extra carets");
        // Ctrl+D twice: the word, then the next one like it.
        let mut h = Harness::new("ab ab");
        h.set_caret(1);
        h.key(Key::D, Modifiers::COMMAND);
        h.key(Key::D, Modifiers::COMMAND);
        h.typed("z");
        assert_eq!(h.doc.text(), "z z");
        // IME: the preedit text is shown, not inserted, until it is committed.
        h.frame(vec![Event::Ime(ImeEvent::Preedit {
            text: "にほ".into(),
            active_range_chars: None,
        })]);
        assert_eq!(h.view.preedit.as_deref(), Some("にほ"));
        assert_eq!(h.doc.text(), "z z");
        h.frame(vec![Event::Ime(ImeEvent::Commit("日本".into()))]);
        assert!(h.view.preedit.is_none());
        assert_eq!(h.doc.text(), "z日本 z日本", "at both carets");
    }

    #[test]
    fn mouse_places_extends_and_selects_words() {
        let mut h = Harness::new("alpha beta\nsecond line\nthird");
        h.ctx.memory_mut(|m| m.surrender_focus(Id::unique("code")));
        h.frame(vec![]);
        assert!(!h.focused());
        // Far right of line 1 (y = 8 + 20 + 10): the end of that line.
        h.click(pos2(790.0, 38.0), NONE);
        assert!(h.focused(), "a click focuses the view");
        assert_eq!(h.caret(), 22);
        // Shift+click on line 0, far right, extends from there.
        h.click(pos2(790.0, 18.0), Modifiers::SHIFT);
        assert_eq!(
            h.doc.selections().primary(),
            Selection {
                anchor: 22,
                head: 10
            }
        );
        // Double-click on the first word of line 2, after a pause so egui does not count
        // the earlier clicks into a triple-click.
        h.t += 1.0;
        let p = pos2(70.0, 58.0);
        h.click(p, NONE);
        h.click(p, NONE);
        assert_eq!(h.doc.selections().primary().range(), 23..28);
    }

    #[test]
    fn lays_out_only_visible_lines_and_relexes_from_the_edit() {
        let text = crate::bench::luau_file(100_000);
        let mut h = Harness::new(&text);
        let visible = (400.0 / line_h()) as usize + 2;
        assert!(
            h.view.valid <= visible,
            "lexed {} lines at the top",
            h.view.valid
        );
        h.view.jump(&mut h.doc, 60_000, 1);
        // Lexing down to the viewport spreads over frames, within each frame's budget.
        let mut frames = 0;
        while h.view.valid <= 60_000 {
            h.frame(vec![]);
            frames += 1;
            assert!(frames < 2_000, "lexing never reached the viewport");
        }
        assert!(
            frames > 1,
            "60,000 lines in one frame: the budget didn't hold"
        );
        // Typing there keeps every earlier line and re-lexes only the visible ones after it.
        h.typed("x");
        let v = h.view.valid;
        assert!((60_000..=60_000 + visible).contains(&v), "valid = {v}");
        h.view.scroll_to(0.0);
        h.frame(vec![]);
        h.set_caret(0);
        h.typed("y");
        assert!(
            h.view.valid <= visible + 1,
            "an edit at the top drops later lines"
        );
    }

    /// A growing file (tail -f): a caret at the end follows appends while the end is on
    /// screen; scrolled away, the view stays put; scrolled back, it follows again.
    #[test]
    fn a_reload_follows_the_end_only_while_it_shows() {
        let mut log: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let mut h = Harness::new(&log);
        let mut append = |h: &mut Harness, n: usize| {
            for _ in 0..n {
                log.push_str("more\n");
                h.view.reload(&mut h.doc, &log);
            }
            h.frame(vec![]);
            h.frame(vec![]);
        };
        h.set_caret(h.doc.rope().len_chars());
        h.view.reveal_caret();
        h.frame(vec![]);
        h.frame(vec![]);
        let bottom = h.view.scroll_top();
        assert!(bottom > 0.0 && h.view.shows_end(&h.doc));
        // Two appends between frames: the pending scroll counts as on screen.
        append(&mut h, 2);
        assert!(h.view.scroll_top() > bottom, "followed the append");
        assert!(h.view.shows_end(&h.doc));
        // Scrolled to the top (the wheel moves no caret): appends leave the scroll alone.
        h.view.scroll_to(0.0);
        h.frame(vec![]);
        append(&mut h, 3);
        assert_eq!(
            h.view.scroll_top(),
            0.0,
            "scrolled away: no pull to the end"
        );
        assert_eq!(
            h.caret(),
            h.doc.rope().len_chars(),
            "the caret still at the end"
        );
        // Back at the end, following resumes.
        h.view.reveal_caret();
        h.frame(vec![]);
        h.frame(vec![]);
        let bottom = h.view.scroll_top();
        append(&mut h, 1);
        assert!(h.view.scroll_top() > bottom && h.view.shows_end(&h.doc));
    }

    #[test]
    fn a_grammar_colours_the_view_and_follows_edits() {
        use crate::ext::tests::{Temp, write_toy};
        let t = Temp::new("view");
        write_toy(&t.0);
        let (found, _) = crate::ext::scan(&t.0);
        let (grammars, _) = crate::grammar::Grammars::new(&found, None);
        let toy = grammars.language(std::path::Path::new("a.toy")).unwrap();
        let mut h = Harness::new("fn a\nif b\nfn c\n");
        h.view
            .set_lexer(Lexer::Grammar(Box::new(grammars.lexer(toy).unwrap())));
        h.frame(vec![]);
        let spans = |h: &Harness, l: usize| h.view.lines[l].spans.clone();
        assert_eq!(spans(&h, 0), vec![(2, Tok::Keyword), (4, Tok::Plain)]);
        assert_eq!(spans(&h, 2), vec![(2, Tok::Keyword), (4, Tok::Plain)]);
        // Opening a block comment on the first line reaches the lines after it...
        h.set_caret(0);
        h.typed("/* ");
        h.frame(vec![]);
        assert_eq!(spans(&h, 0), vec![(7, Tok::Comment)]);
        assert_eq!(spans(&h, 2), vec![(4, Tok::Comment)]);
        // ...and closing it gives them their own colours back.
        h.typed("*/");
        h.frame(vec![]);
        assert_eq!(
            spans(&h, 0),
            vec![(5, Tok::Comment), (7, Tok::Keyword), (9, Tok::Plain)]
        );
        assert_eq!(spans(&h, 2), vec![(2, Tok::Keyword), (4, Tok::Plain)]);
    }

    #[test]
    fn jump_band_until_next_edit() {
        let text = crate::bench::luau_file(1_000);
        let mut h = Harness::new(&text);
        let line = h.view.jump(&mut h.doc, 500, 3);
        assert_eq!(line, 500);
        assert_eq!(caret(&h.doc), (500, 3));
        assert!(h.view.scroll.1.is_some());
        h.frame(vec![]);
        assert_eq!(h.view.jump.map(|j| j.0), Some(499));
        h.typed("x");
        assert_eq!(h.view.jump, None);
        // 1,000 lines ending in a line break make 1,001 lines, the last one empty.
        assert_eq!(
            h.view.jump(&mut h.doc, 99_999, 1),
            1_001,
            "past the end: the last line"
        );
    }

    #[test]
    fn escape_leaves_the_editor() {
        let mut h = Harness::new("x");
        assert!(h.focused());
        h.key(Key::Escape, NONE);
        h.frame(vec![]);
        assert!(!h.focused());
    }

    #[test]
    fn word_helpers() {
        let r = Rope::from_str("foo.bar  baz\nqux");
        assert_eq!(word_left(&r, 7), 4);
        assert_eq!(word_left(&r, 9), 4);
        assert_eq!(word_right(&r, 3), 4);
        assert_eq!(word_right(&r, 7), 12);
        assert_eq!(word_at(&r, 5), 4..7);
        assert_eq!(word_at(&r, 12), 9..12, "at a line end: the word before");
        assert_eq!(word_at(&Rope::from_str(""), 0), 0..0);
    }
}
