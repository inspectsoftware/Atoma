//! In-file find and replace (Ctrl+F / Ctrl+H, docs/ATOMACODE_DESIGN.md §4.21): literal search
//! over a buffer's rope, with case and whole-word options, and the find bar above the code.

use std::ops::Range;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Align, Align2, Id, Key, Layout, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, TextEdit,
    Ui, UiBuilder, pos2, vec2,
};
use ropey::Rope;

use crate::buffer::{ChangeSet, Document, EditKind, Selection, Selections};
use crate::code_view::CodeView;
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// Match case exactly (Alt+C).
    pub case: bool,
    /// Only whole words (Alt+W).
    pub word: bool,
}

/// Most matches found; more show as `10000+`. shortcut: Replace all replaces only these,
/// raise the cap or loop if real files need more.
pub const MAX_MATCHES: usize = 10_000;

fn fold(c: char, case: bool) -> char {
    if case {
        c
    } else {
        // One char to one char, so match ranges stay exact char ranges in the rope.
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The char ranges of every match of `q` in `rope`, in order and not overlapping, at most
/// [`MAX_MATCHES`]. An empty query matches nothing. Without `case`, each char is compared by
/// its first lowercase char. shortcut: scans the whole text (about O(chars)) on every query or
/// text change; fine for files that fit the code view's budget, measure before large files.
pub fn find_all(rope: &Rope, q: &Query) -> Vec<Range<usize>> {
    let needle: Vec<char> = q.text.chars().map(|c| fold(c, q.case)).collect();
    if needle.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = rope.chars().map(|c| fold(c, q.case)).collect();
    let n = needle.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n <= hay.len() {
        let hit = hay[i] == needle[0]
            && hay[i..i + n] == needle[..]
            && (!q.word
                || ((i == 0 || !is_word(hay[i - 1]))
                    && (i + n == hay.len() || !is_word(hay[i + n]))));
        if hit {
            out.push(i..i + n);
            if out.len() == MAX_MATCHES {
                break;
            }
            i += n;
        } else {
            i += 1;
        }
    }
    out
}

/// The index of the match to go to from `pos`: the first starting at or after it going
/// forward, the last starting before it going back, wrapping around either end.
pub fn next_from(matches: &[Range<usize>], pos: usize, forward: bool) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }
    let i = matches.partition_point(|m| m.start < pos);
    Some(match (forward, i) {
        (true, i) if i == matches.len() => 0,
        (true, i) => i,
        (false, 0) => matches.len() - 1,
        (false, i) => i - 1,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Query,
    Replace,
}

/// What the bar did this frame.
#[derive(Default)]
pub struct FindEvent {
    /// The text changed (a replace).
    pub edited: bool,
    /// A status message, such as `Replaced 4 matches`.
    pub message: Option<String>,
}

fn field_ids() -> (Id, Id) {
    (Id::unique("find-query"), Id::unique("find-replace"))
}

/// Whether the find or replace field has keyboard focus (keymap `when = "find"`).
pub fn has_focus(ctx: &egui::Context) -> bool {
    let (q, r) = field_ids();
    ctx.memory(|m| m.focused().is_some_and(|f| f == q || f == r))
}

/// The find bar: its query, replacement, and the matches in the active buffer.
#[derive(Default)]
pub struct FindBar {
    pub open: bool,
    pub replace_open: bool,
    pub query: Query,
    pub replacement: String,
    focus: Option<Field>,
    matches: Vec<Range<usize>>,
    /// What `matches` were computed for: (buffer view id, revision, query).
    key: Option<(Id, u64, Query)>,
}

impl FindBar {
    /// Opens the bar (Ctrl+F) or the bar with its replace row (Ctrl+H) and focuses the query,
    /// or the replacement. A single-line selection becomes the query.
    pub fn show_bar(&mut self, replace: bool, selected: Option<String>) {
        self.open = true;
        self.replace_open |= replace;
        if let Some(s) = selected.filter(|s| !s.is_empty() && !s.contains(['\n', '\r'])) {
            self.query.text = s;
        }
        self.focus = Some(if replace && !self.query.text.is_empty() {
            Field::Replace
        } else {
            Field::Query
        });
    }

    pub fn close(&mut self, view: &mut CodeView) {
        self.open = false;
        self.focus = None;
        view.set_highlights(Vec::new());
        view.request_focus();
    }

    /// Recomputes the matches when the buffer, its text or the query changed.
    fn refresh(&mut self, id: Id, doc: &Document, view: &mut CodeView) {
        let key = (id, doc.revision(), self.query.clone());
        if self.key.as_ref() != Some(&key) {
            self.matches = find_all(doc.rope(), &self.query);
            view.set_highlights(self.matches.clone());
            self.key = Some(key);
        }
    }

    /// F3 / Shift+F3 / Enter: selects the next or previous match and scrolls to it.
    pub fn step(&mut self, id: Id, doc: &mut Document, view: &mut CodeView, forward: bool) {
        self.refresh(id, doc, view);
        let sel = doc.selections().primary().range();
        let from = if forward { sel.end } else { sel.start };
        // From an empty caret going forward, a match starting right at it counts.
        if let Some(i) = next_from(&self.matches, from, forward) {
            select(doc, view, self.matches[i].clone());
        }
    }

    /// Replaces the selected match and goes to the next one; with no match selected, only
    /// goes to the next one.
    fn replace_one(&mut self, id: Id, doc: &mut Document, view: &mut CodeView) -> bool {
        self.refresh(id, doc, view);
        let sel = doc.selections().primary().range();
        let edited = self.matches.contains(&sel) && {
            let len = doc.rope().len_chars();
            let after = sel.start + self.replacement.chars().count();
            match ChangeSet::replace(len, [(sel, self.replacement.as_str())]) {
                Some(cs) => {
                    doc.edit(cs, EditKind::Other, 0.0);
                    doc.set_selections(Selections::single(Selection::caret(after)));
                    true
                }
                None => false,
            }
        };
        self.step(id, doc, view, true);
        edited
    }

    /// Replaces every match as one undoable edit. Returns how many it replaced.
    fn replace_all(&mut self, id: Id, doc: &mut Document, view: &mut CodeView) -> usize {
        self.refresh(id, doc, view);
        let n = self.matches.len();
        let len = doc.rope().len_chars();
        let edits = self
            .matches
            .iter()
            .map(|m| (m.clone(), self.replacement.as_str()));
        if n > 0
            && let Some(cs) = ChangeSet::replace(len, edits)
        {
            doc.edit(cs, EditKind::Other, 0.0);
        }
        n
    }

    /// `3 of 12`, `12 matches`, `No results`, or nothing for an empty query.
    fn count_text(&self, doc: &Document) -> (String, bool) {
        if self.query.text.is_empty() {
            return (String::new(), false);
        }
        let n = self.matches.len();
        if n == 0 {
            return ("No results".into(), true);
        }
        let more = if n == MAX_MATCHES { "+" } else { "" };
        let sel = doc.selections().primary().range();
        let text = match self.matches.binary_search_by(|m| m.start.cmp(&sel.start)) {
            Ok(i) if self.matches[i] == sel => format!("{} of {n}{more}", i + 1),
            _ if n == 1 => "1 match".into(),
            _ => format!("{n}{more} matches"),
        };
        (text, false)
    }

    /// Draws the bar (36px, or 72px with the replace row) and handles its keys:
    /// Enter / Shift+Enter next and previous, Enter in the replacement replaces, Ctrl+Alt+Enter
    /// replaces all, Alt+C and Alt+W toggle the options, Esc closes.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        id: Id,
        doc: &mut Document,
        view: &mut CodeView,
    ) -> FindEvent {
        let mut ev = FindEvent::default();
        let (query_id, replace_id) = field_ids();
        if has_focus(ui.ctx()) {
            let (c, w) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::ALT, Key::C),
                    i.consume_key(Modifiers::ALT, Key::W),
                )
            });
            self.query.case ^= c;
            self.query.word ^= w;
        }
        self.refresh(id, doc, view);

        let rows = if self.replace_open { 2.0 } else { 1.0 };
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 36.0 * rows), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 0.0, theme::BG_PANEL);
        p.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::LINE_HAIRLINE),
        );

        let row = |k: f32| {
            Rect::from_min_size(
                pos2(rect.left() + 8.0, rect.top() + 36.0 * k),
                vec2(rect.width() - 16.0, 36.0),
            )
        };
        let mut first = ui.new_child(
            UiBuilder::new()
                .max_rect(row(0.0))
                .layout(Layout::left_to_right(Align::Center)),
        );
        first.spacing_mut().item_spacing.x = 4.0;
        if icon_button(
            &mut first,
            Icon::Expand(self.replace_open),
            "Toggle replace (Ctrl+H)",
        )
        .clicked()
        {
            self.replace_open = !self.replace_open;
            self.focus = Some(if self.replace_open {
                Field::Replace
            } else {
                Field::Query
            });
        }
        let before = self.query.text.clone();
        let q = self.field(&mut first, query_id, Field::Query, "Find");
        let mut go = None;
        if q.lost_focus() && first.input(|i| i.key_pressed(Key::Enter)) {
            go = Some(!first.input(|i| i.modifiers.shift));
            self.focus = Some(Field::Query);
        }
        if q.lost_focus() && first.input(|i| i.key_pressed(Key::Escape)) {
            self.close(view);
            return ev;
        }
        if toggle(&mut first, "Aa", self.query.case, "Match case (Alt+C)") {
            self.query.case = !self.query.case;
        }
        if toggle(&mut first, "W", self.query.word, "Whole word (Alt+W)") {
            self.query.word = !self.query.word;
        }
        if self.query.text != before {
            // Search as you type: go to the first match at or after the selection's start.
            self.refresh(id, doc, view);
            let from = doc.selections().primary().range().start;
            if let Some(i) = next_from(&self.matches, from, true) {
                select(doc, view, self.matches[i].clone());
            }
        }
        self.refresh(id, doc, view);
        let (count, none) = self.count_text(doc);
        first.add_space(4.0);
        first.label(
            egui::RichText::new(count)
                .font(theme::ui_font(theme::SMALL))
                .color(if none {
                    theme::ERROR
                } else {
                    theme::TEXT_MUTED
                }),
        );
        first.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_button(ui, Icon::Close, "Close (Esc)").clicked() {
                self.close(view);
            }
            if icon_button(ui, Icon::Down, "Next match (Enter, F3)").clicked() {
                go = Some(true);
            }
            if icon_button(ui, Icon::Up, "Previous match (Shift+Enter, Shift+F3)").clicked() {
                go = Some(false);
            }
        });
        if !self.open {
            return ev;
        }
        if let Some(forward) = go {
            self.step(id, doc, view, forward);
        }

        if self.replace_open {
            let mut second = ui.new_child(
                UiBuilder::new()
                    .max_rect(row(1.0))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            second.spacing_mut().item_spacing.x = 6.0;
            second.add_space(22.0 + 4.0); // under the query field
            let r = self.field(&mut second, replace_id, Field::Replace, "Replace");
            let enter = r.lost_focus() && second.input(|i| i.key_pressed(Key::Enter));
            let all_keys = enter && second.input(|i| i.modifiers.ctrl && i.modifiers.alt);
            if r.lost_focus() && second.input(|i| i.key_pressed(Key::Escape)) {
                self.close(view);
                return ev;
            }
            let one = paint::pill(&mut second, "Replace", PillKind::Outlined, PillSize::Inline)
                .on_hover_text("Replace (Enter)")
                .clicked();
            let all = paint::pill(
                &mut second,
                "Replace all",
                PillKind::Outlined,
                PillSize::Inline,
            )
            .on_hover_text("Replace all (Ctrl+Alt+Enter)")
            .clicked();
            if all || all_keys {
                let n = self.replace_all(id, doc, view);
                ev.edited = n > 0;
                ev.message = Some(match n {
                    0 => "Nothing to replace".into(),
                    1 => "Replaced 1 match".into(),
                    n => format!("Replaced {n} matches"),
                });
                self.focus = Some(Field::Replace);
            } else if one || enter {
                ev.edited = self.replace_one(id, doc, view);
                self.focus = Some(Field::Replace);
            }
        }
        ev
    }

    /// A single-line text field; takes focus (with its text selected) when asked to.
    fn field(&mut self, ui: &mut Ui, id: Id, which: Field, hint: &str) -> Response {
        let want = self.focus == Some(which);
        if want {
            self.focus = None;
            let len = match which {
                Field::Query => self.query.text.chars().count(),
                Field::Replace => self.replacement.chars().count(),
            };
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
            state.store(ui.ctx(), id);
        }
        let text = match which {
            Field::Query => &mut self.query.text,
            Field::Replace => &mut self.replacement,
        };
        let resp = ui.add(
            TextEdit::singleline(text)
                .id(id)
                .hint_text(hint)
                .font(theme::ui_font(theme::BODY))
                .desired_width(240.0),
        );
        if want {
            resp.request_focus();
        }
        resp
    }
}

/// Selects `range` as the primary selection and scrolls it into view.
fn select(doc: &mut Document, view: &mut CodeView, range: Range<usize>) {
    doc.set_selections(Selections::single(Selection {
        anchor: range.start,
        head: range.end,
    }));
    view.reveal_caret();
}

/// A 26x22 option toggle: filled with a mint border when on.
fn toggle(ui: &mut Ui, label: &str, on: bool, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 22.0), Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 6.0, theme::BG_PILL);
        p.rect_stroke(
            rect,
            6.0,
            Stroke::new(1.0, theme::MINT.gamma_multiply(0.45)),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        p.rect_filled(rect, 6.0, theme::BG_RAISED);
    }
    let colour = if on || resp.hovered() {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::semibold(theme::SMALL),
        colour,
    );
    resp.on_hover_text(tip).clicked()
}

enum Icon {
    Up,
    Down,
    Close,
    /// The replace-row toggle: points right when closed, down when open.
    Expand(bool),
}

/// A 22x22 ghost button with a painted glyph.
fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 6.0, theme::BG_RAISED);
    }
    let colour = if resp.hovered() {
        theme::TEXT_PRIMARY
    } else {
        theme::TEXT_SECONDARY
    };
    let c = rect.center();
    match icon {
        Icon::Up => {
            let pts = vec![c + vec2(-4.0, 2.0), c + vec2(0.0, -2.0), c + vec2(4.0, 2.0)];
            p.add(egui::Shape::line(pts, Stroke::new(1.5, colour)));
        }
        Icon::Down => paint::down_chevron(p, c, colour),
        Icon::Close => paint::close_x(p, c, colour),
        Icon::Expand(open) => paint::chevron(p, c, open, colour),
    }
    resp.on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(text: &str, case: bool, word: bool) -> Query {
        Query {
            text: text.into(),
            case,
            word,
        }
    }

    #[test]
    fn finds_literal_matches_with_options() {
        let r = Rope::from_str("Foo foo food _foo FOO\nfoo");
        assert_eq!(find_all(&r, &q("foo", false, false)).len(), 6);
        assert_eq!(
            find_all(&r, &q("foo", true, false)),
            [4..7, 8..11, 14..17, 22..25]
        );
        assert_eq!(
            find_all(&r, &q("foo", false, true)),
            [0..3, 4..7, 18..21, 22..25],
            "food and _foo are not whole words"
        );
        assert!(find_all(&r, &q("", false, false)).is_empty());
        // Matches never overlap.
        assert_eq!(
            find_all(&Rope::from_str("aaaa"), &q("aa", true, false)),
            [0..2, 2..4]
        );
        // Char ranges stay exact around wide chars.
        let r = Rope::from_str("é😀x😀");
        assert_eq!(find_all(&r, &q("😀", true, false)), [1..2, 3..4]);
        assert_eq!(
            find_all(&Rope::from_str("ÉCOLE école"), &q("école", false, false)),
            [0..5, 6..11]
        );
    }

    #[test]
    fn caps_the_match_count() {
        let r = Rope::from_str(&"a".repeat(MAX_MATCHES + 50));
        assert_eq!(find_all(&r, &q("a", true, false)).len(), MAX_MATCHES);
    }

    #[test]
    fn steps_forward_and_back_with_wrap() {
        let m = [2..4, 10..12, 20..22];
        assert_eq!(next_from(&m, 0, true), Some(0));
        assert_eq!(
            next_from(&m, 2, true),
            Some(0),
            "a match at the caret counts"
        );
        assert_eq!(next_from(&m, 4, true), Some(1));
        assert_eq!(next_from(&m, 21, true), Some(0), "wraps forward");
        assert_eq!(next_from(&m, 10, false), Some(0));
        assert_eq!(next_from(&m, 2, false), Some(2), "wraps back");
        assert_eq!(next_from(&[], 0, true), None);
    }

    #[test]
    fn replace_one_and_all() {
        let mut doc = Document::new("let a = a + aa");
        let mut view = CodeView::new(Id::unique("v"));
        let id = Id::unique("buf");
        let mut bar = FindBar {
            query: q("a", true, true),
            replacement: "bee".into(),
            ..Default::default()
        };
        bar.step(id, &mut doc, &mut view, true);
        assert_eq!(doc.selections().primary().range(), 4..5);
        assert!(bar.replace_one(id, &mut doc, &mut view));
        assert_eq!(doc.text(), "let bee = a + aa");
        assert_eq!(
            doc.selections().primary().range(),
            10..11,
            "on to the next match"
        );
        assert_eq!(bar.replace_all(id, &mut doc, &mut view), 1);
        assert_eq!(doc.text(), "let bee = bee + aa");
        doc.undo();
        assert_eq!(
            doc.text(),
            "let bee = a + aa",
            "replace all is one undo step"
        );
    }

    #[test]
    fn counts_read_like_the_spec() {
        let mut doc = Document::new("x x x");
        let mut view = CodeView::new(Id::unique("v"));
        let id = Id::unique("buf");
        let mut bar = FindBar {
            query: q("x", true, false),
            ..Default::default()
        };
        bar.refresh(id, &doc, &mut view);
        assert_eq!(bar.count_text(&doc).0, "3 matches");
        bar.step(id, &mut doc, &mut view, true);
        bar.step(id, &mut doc, &mut view, true);
        assert_eq!(bar.count_text(&doc).0, "2 of 3");
        bar.query.text = "y".into();
        bar.refresh(id, &doc, &mut view);
        assert_eq!(bar.count_text(&doc), ("No results".into(), true));
    }
}
