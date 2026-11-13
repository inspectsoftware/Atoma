//! Code intelligence (design §4.28, ADR 0012 decision 7), from the active file's language
//! server: completion, hover, signature help, go to definition and references. Each one asks
//! only when the server offers it, never waits, and drops an answer the editor has moved past.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Area, Color32, Frame, Galley, Id, Key, Margin, Modifiers, Order, Pos2, Rect,
    ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit,
    GotoDefinitionResponse, Hover, HoverContents, InsertTextFormat, Location, MarkedString,
    ParameterLabel, SignatureHelp, SignatureInformation,
};
use serde_json::{Value, json};

use crate::agent_ui::take_bare_key;
use crate::buffer::{ChangeSet, Document, EditKind, Selection, Selections};
use crate::editor::{Buffer, Editors};
use crate::lsp::{Lsp, ReqId, path_to_uri, uri_to_path};
use crate::markdown::Markdown;
use crate::search::{FileHits, Hit};
use crate::theme;

/// The mouse rests this long before a hover card is asked for.
const HOVER_DELAY: f64 = 0.5;
const ROW_H: f32 = 22.0;
const ROWS: usize = 10;

/// What code intelligence asks the app to do.
pub enum IntelEvent {
    /// Open a file at a 1-based line and column (in chars).
    Jump(PathBuf, usize, usize),
    Status(String, bool),
    /// Show these references in the Search view, with this summary.
    References(String, Vec<FileHits>),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The start of the word that ends at `at`.
fn word_start(doc: &Document, at: usize) -> usize {
    let rope = doc.rope();
    let mut s = at.min(rope.len_chars());
    while s > 0 && is_word(rope.char(s - 1)) {
        s -= 1;
    }
    s
}

/// The word around `at`, or `None` when `at` is not on one.
fn word_at(doc: &Document, at: usize) -> Option<(usize, usize)> {
    let rope = doc.rope();
    let s = word_start(doc, at);
    let mut e = at.min(rope.len_chars());
    while e < rope.len_chars() && is_word(rope.char(e)) {
        e += 1;
    }
    (e > s).then_some((s, e))
}

fn position(doc: &Document, at: usize) -> Value {
    let (line, character) = doc.position_utf16(at);
    json!({"line": line, "character": character})
}

fn doc_position(path: &Path, doc: &Document, at: usize) -> Value {
    json!({"textDocument": {"uri": path_to_uri(path)}, "position": position(doc, at)})
}

/// A snippet (`${1:name}`, `$1`, `${2|a,b|}`, `$0`, `\$`) as plain text: placeholders keep
/// their text, choices their first option. Returns the text and where the caret goes: `$0`,
/// else the end (ADR 0012 decision 7).
pub fn plain_snippet(s: &str) -> (String, usize) {
    let mut out = String::new();
    let mut caret = None;
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '$' | '}' | '\\') {
            out.push(chars[i + 1]);
            i += 2;
        } else if c == '$' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if chars[i + 1..j].iter().collect::<String>() == "0" {
                caret = Some(out.chars().count());
            }
            i = j;
        } else if c == '$' && chars.get(i + 1) == Some(&'{') {
            // ${n}, ${n:placeholder}, ${n|a,b|}; the placeholder may hold nested snippets.
            let mut j = i + 2;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let n: String = chars[i + 2..j].iter().collect();
            let mut depth = 1;
            let mut k = j;
            while k < chars.len() && depth > 0 {
                match chars[k] {
                    '{' if k > 0 && chars[k - 1] == '$' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                k += 1;
            }
            let inner: String = chars[j..k.saturating_sub(1)].iter().collect();
            if n == "0" {
                caret = Some(out.chars().count());
            }
            if let Some(p) = inner.strip_prefix(':') {
                out.push_str(&plain_snippet(p).0);
            } else if let Some(choices) = inner.strip_prefix('|') {
                out.push_str(
                    choices
                        .trim_end_matches('|')
                        .split(',')
                        .next()
                        .unwrap_or(""),
                );
            }
            i = k;
        } else {
            out.push(c);
            i += 1;
        }
    }
    let end = out.chars().count();
    (out, caret.unwrap_or(end))
}

/// A Markdown string for hover contents.
fn hover_markdown(h: &Hover) -> String {
    let marked = |m: &MarkedString| match m {
        MarkedString::String(s) => s.clone(),
        MarkedString::LanguageString(l) => format!("```{}\n{}\n```", l.language, l.value),
    };
    match &h.contents {
        HoverContents::Scalar(m) => marked(m),
        HoverContents::Array(a) => a.iter().map(marked).collect::<Vec<_>>().join("\n\n"),
        HoverContents::Markup(m) => m.value.clone(),
    }
}

fn documentation(item: &CompletionItem) -> String {
    let doc = match &item.documentation {
        Some(lsp_types::Documentation::String(s)) => s.clone(),
        Some(lsp_types::Documentation::MarkupContent(m)) => m.value.clone(),
        None => String::new(),
    };
    match &item.detail {
        Some(d) if !d.is_empty() => format!("```luau\n{d}\n```\n\n{doc}"),
        _ => doc,
    }
}

/// The colour of a completion kind's glyph (§4.28).
fn kind_colour(kind: Option<CompletionItemKind>) -> Color32 {
    match kind {
        Some(
            CompletionItemKind::FUNCTION
            | CompletionItemKind::METHOD
            | CompletionItemKind::CONSTRUCTOR,
        ) => theme::SYN_FUNCTION,
        Some(
            CompletionItemKind::CLASS | CompletionItemKind::MODULE | CompletionItemKind::INTERFACE,
        ) => theme::GLYPH_MODULE,
        Some(CompletionItemKind::KEYWORD) => theme::SYN_KEYWORD,
        _ => theme::TEXT_SECONDARY,
    }
}

/// A file's text: its open buffer's, else the disk's.
fn text_of(editors: &Editors, path: &Path) -> Option<String> {
    editors
        .text_of(path)
        .or_else(|| std::fs::read_to_string(path).ok())
}

/// The char column of a UTF-16 column in `line`.
fn char_col(line: &str, utf16: u32) -> usize {
    let mut units = 0;
    for (i, c) in line.chars().enumerate() {
        if units >= utf16 as usize {
            return i;
        }
        units += c.len_utf16();
    }
    line.chars().count()
}

/// A location as a jump: the file and its 1-based line and char column.
fn jump_to(editors: &Editors, loc: &Location) -> Option<IntelEvent> {
    let path = uri_to_path(loc.uri.as_str())?;
    let line = loc.range.start.line as usize;
    let text = text_of(editors, &path).unwrap_or_default();
    let col = text
        .lines()
        .nth(line)
        .map_or(0, |l| char_col(l, loc.range.start.character));
    Some(IntelEvent::Jump(path, line + 1, col + 1))
}

/// An open completion list.
struct Completion {
    path: PathBuf,
    /// Where the word being completed starts (a char index).
    start: usize,
    items: Vec<CompletionItem>,
    /// Indexes into `items` that match the typed word, best first.
    shown: Vec<usize>,
    selected: usize,
    incomplete: bool,
    /// The selected item's documentation, laid out.
    docs: Option<(usize, Markdown)>,
}

impl Completion {
    /// Filters and orders the items by the word typed so far.
    fn filter(&mut self, typed: &str) {
        let mut scored: Vec<(i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                let key = it.filter_text.as_deref().unwrap_or(&it.label);
                crate::commands::fuzzy(typed, key).map(|(s, _)| (s, i))
            })
            .collect();
        let sort_key = |i: usize| {
            self.items[i]
                .sort_text
                .clone()
                .unwrap_or_else(|| self.items[i].label.clone())
        };
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| sort_key(a.1).cmp(&sort_key(b.1)))
        });
        self.shown = scored.into_iter().map(|(_, i)| i).collect();
        self.selected = 0;
        self.docs = None;
    }
}

/// A signature help card.
struct Signature {
    help: SignatureHelp,
    which: usize,
}

/// A hover card, or the wait before asking for one.
struct HoverCard {
    path: PathBuf,
    /// The word it is about (chars).
    word: (usize, usize),
    pos: Pos2,
    md: Markdown,
    /// The card's rect last frame: the mouse may move onto it.
    rect: Option<Rect>,
}

#[derive(Default)]
pub struct Intel {
    completion: Option<Completion>,
    asked: Option<(ReqId, PathBuf, usize)>,
    sig: Option<Signature>,
    sig_asked: Option<ReqId>,
    hover: Option<HoverCard>,
    hover_asked: Option<(ReqId, PathBuf, (usize, usize), Pos2)>,
    /// The char the mouse rests on and since when.
    resting: Option<(PathBuf, usize, f64)>,
    def_asked: Option<(ReqId, String)>,
    refs_asked: Option<(ReqId, String)>,
    /// The active buffer and its revision and caret last frame.
    seen: Option<(PathBuf, u64, usize)>,
}

impl Intel {
    fn active(editors: &Editors) -> Option<&Buffer> {
        editors.bufs.get(editors.active?)
    }

    fn close_all(&mut self) {
        self.completion = None;
        self.asked = None;
        self.sig = None;
        self.sig_asked = None;
        self.hover = None;
        self.hover_asked = None;
    }

    /// Asks for completions at the caret; the word being completed starts at `start`.
    fn ask_completion(&mut self, lsp: &mut Lsp, b: &Buffer, start: usize, trigger: Option<char>) {
        // A newer question replaces an unanswered one.
        if let Some((old, _, _)) = self.asked.take() {
            lsp.cancel(&old);
        }
        let caret = b.text.selections().primary().head;
        let mut params = doc_position(&b.path, &b.text, caret);
        params["context"] = match trigger {
            Some(c) => json!({"triggerKind": 2, "triggerCharacter": c.to_string()}),
            None => json!({"triggerKind": 1}),
        };
        if let Some(id) = lsp.request(b, "textDocument/completion", params) {
            self.asked = Some((id, b.path.clone(), start));
        }
    }

    /// Ctrl+Space.
    pub fn complete(&mut self, lsp: &mut Lsp, editors: &Editors) {
        let Some(b) = Self::active(editors) else {
            return;
        };
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.completion_provider.as_ref())
            .is_none()
        {
            return;
        }
        let caret = b.text.selections().primary().head;
        self.ask_completion(lsp, b, word_start(&b.text, caret), None);
    }

    fn ask_signature(&mut self, lsp: &mut Lsp, b: &Buffer) {
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.signature_help_provider.as_ref())
            .is_none()
        {
            return;
        }
        let caret = b.text.selections().primary().head;
        self.sig_asked = lsp.request(
            b,
            "textDocument/signatureHelp",
            doc_position(&b.path, &b.text, caret),
        );
    }

    /// The hover card at the caret (the `Show hover` command).
    pub fn hover_at_caret(&mut self, lsp: &mut Lsp, editors: &Editors) {
        let Some(b) = Self::active(editors) else {
            return;
        };
        let caret = b.text.selections().primary().head;
        let pos = b.view.caret_screen.map_or(Pos2::ZERO, |r| r.left_bottom());
        self.ask_hover(lsp, b, caret, pos);
    }

    fn ask_hover(&mut self, lsp: &mut Lsp, b: &Buffer, at: usize, pos: Pos2) {
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.hover_provider.as_ref())
            .is_none()
        {
            return;
        }
        let Some(word) = word_at(&b.text, at) else {
            return;
        };
        if let Some(id) = lsp.request(b, "textDocument/hover", doc_position(&b.path, &b.text, at)) {
            self.hover_asked = Some((id, b.path.clone(), word, pos));
        }
    }

    /// F12 at the caret, or Ctrl+Click at `at`.
    pub fn definition(
        &mut self,
        lsp: &mut Lsp,
        editors: &Editors,
        at: Option<usize>,
    ) -> Option<IntelEvent> {
        let b = Self::active(editors)?;
        let at = at.unwrap_or(b.text.selections().primary().head);
        let word = word_at(&b.text, at)
            .map(|(s, e)| b.text.rope().slice(s..e).to_string())
            .unwrap_or_default();
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.definition_provider.as_ref())
            .is_none()
        {
            return Some(IntelEvent::Status(
                "The language server can't find definitions.".into(),
                true,
            ));
        }
        let id = lsp.request(
            b,
            "textDocument/definition",
            doc_position(&b.path, &b.text, at),
        )?;
        self.def_asked = Some((id, word));
        None
    }

    /// Shift+F12 at the caret.
    pub fn references(&mut self, lsp: &mut Lsp, editors: &Editors) -> Option<IntelEvent> {
        let b = Self::active(editors)?;
        let at = b.text.selections().primary().head;
        let word = word_at(&b.text, at)
            .map(|(s, e)| b.text.rope().slice(s..e).to_string())
            .unwrap_or_default();
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.references_provider.as_ref())
            .is_none()
        {
            return Some(IntelEvent::Status(
                "The language server can't find references.".into(),
                true,
            ));
        }
        let mut params = doc_position(&b.path, &b.text, at);
        params["context"] = json!({"includeDeclaration": true});
        let id = lsp.request(b, "textDocument/references", params)?;
        self.refs_asked = Some((id, word));
        None
    }

    /// Keys for an open popup, taken before the code view sees them. Returns whether one
    /// was taken.
    pub fn keys(&mut self, ctx: &egui::Context, editors: &mut Editors, lsp: &mut Lsp) -> bool {
        let editor_focused = editors
            .active
            .and_then(|i| editors.bufs.get(i))
            .is_some_and(|b| ctx.memory(|m| m.has_focus(b.view.id())));
        if !editor_focused {
            return false;
        }
        if let Some(c) = &mut self.completion
            && !c.shown.is_empty()
        {
            let (up, down, accept, esc) = ctx.input_mut(|i| {
                (
                    take_bare_key(i, Key::ArrowUp),
                    take_bare_key(i, Key::ArrowDown),
                    take_bare_key(i, Key::Enter) || take_bare_key(i, Key::Tab),
                    take_bare_key(i, Key::Escape),
                )
            });
            let n = c.shown.len();
            if up {
                c.selected = (c.selected + n - 1) % n;
                c.docs = None;
            }
            if down {
                c.selected = (c.selected + 1) % n;
                c.docs = None;
            }
            if esc {
                self.completion = None;
            }
            if accept {
                self.accept(editors, lsp);
            }
            return up || down || accept || esc;
        }
        if let Some(s) = &mut self.sig {
            let n = s.help.signatures.len();
            let (up, down, esc) = ctx.input_mut(|i| {
                (
                    i.consume_key(Modifiers::ALT, Key::ArrowUp),
                    i.consume_key(Modifiers::ALT, Key::ArrowDown),
                    take_bare_key(i, Key::Escape),
                )
            });
            if n > 0 && up {
                s.which = (s.which + n - 1) % n;
            }
            if n > 0 && down {
                s.which = (s.which + 1) % n;
            }
            if esc {
                self.sig = None;
                self.sig_asked = None;
            }
            return up || down || esc;
        }
        if self.hover.is_some() && ctx.input_mut(|i| take_bare_key(i, Key::Escape)) {
            self.hover = None;
            return true;
        }
        false
    }

    /// Inserts the selected completion as one undo step (§4.28).
    fn accept(&mut self, editors: &mut Editors, lsp: &mut Lsp) {
        let Some(c) = self.completion.take() else {
            return;
        };
        let Some(&i) = c.shown.get(c.selected) else {
            return;
        };
        let item = &c.items[i];
        let Some(b) = editors.active.and_then(|a| editors.bufs.get_mut(a)) else {
            return;
        };
        if b.path != c.path {
            return;
        }
        let doc = &mut b.text;
        let caret = doc.selections().primary().head;
        let at = |p: lsp_types::Position| doc.char_at_utf16(p.line as usize, p.character as usize);
        // The main edit: the server's range, stretched over what was typed since it answered.
        let (start, end, new_text) = match &item.text_edit {
            Some(CompletionTextEdit::Edit(e)) => (
                at(e.range.start),
                at(e.range.end).max(caret),
                e.new_text.clone(),
            ),
            Some(CompletionTextEdit::InsertAndReplace(e)) => (
                at(e.insert.start),
                at(e.insert.end).max(caret),
                e.new_text.clone(),
            ),
            None => (
                c.start.min(caret),
                caret,
                item.insert_text
                    .clone()
                    .unwrap_or_else(|| item.label.clone()),
            ),
        };
        let (text, caret_in) = if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
            plain_snippet(&new_text)
        } else {
            let n = new_text.chars().count();
            (new_text, n)
        };
        let mut edits: Vec<(std::ops::Range<usize>, String)> = vec![(start..end, text)];
        for e in item.additional_text_edits.iter().flatten() {
            edits.push((at(e.range.start)..at(e.range.end), e.new_text.clone()));
        }
        edits.sort_by_key(|(r, _)| r.start);
        // The caret: where the main edit lands after the extra edits before it.
        let shift: isize = edits
            .iter()
            .filter(|(r, _)| r.end <= start && r.start != start)
            .map(|(r, t)| t.chars().count() as isize - (r.end - r.start) as isize)
            .sum();
        let len = doc.rope().len_chars();
        let Some(cs) = ChangeSet::replace(len, edits.iter().map(|(r, t)| (r.clone(), t.as_str())))
        else {
            return;
        };
        doc.edit(cs, EditKind::Other, 0.0);
        let caret = (start as isize + shift) as usize + caret_in;
        doc.set_selections(Selections::single(Selection::caret(caret)));
        b.dirty = true;
        b.view.request_focus();
        if item
            .command
            .as_ref()
            .is_some_and(|c| c.command == "editor.action.triggerParameterHints")
        {
            let b = &editors.bufs[editors.active.unwrap_or(0)];
            self.ask_signature(lsp, b);
        }
    }

    /// Once per frame, after the code view: reacts to typing, takes in answers, and draws the
    /// popups.
    pub fn frame(
        &mut self,
        ctx: &egui::Context,
        lsp: &mut Lsp,
        editors: &mut Editors,
    ) -> Vec<IntelEvent> {
        let mut out = Vec::new();
        let Some(b) = Self::active(editors) else {
            self.close_all();
            self.seen = None;
            return out;
        };
        let (path, rev, caret) = (
            b.path.clone(),
            b.text.revision(),
            b.text.selections().primary().head,
        );
        let prev = self.seen.replace((path.clone(), rev, caret));
        match &prev {
            Some((p, _, _)) if *p != path => self.close_all(),
            Some((_, r, _)) if *r != rev => self.typed(lsp, b, *r),
            Some((_, _, c)) if *c != caret => {
                // The caret moved without an edit.
                if self.completion.as_ref().is_some_and(|c| caret < c.start) {
                    self.completion = None;
                }
                self.sig = None;
            }
            _ => {}
        }
        self.answers(lsp, editors, &mut out);
        let b = match Self::active(editors) {
            Some(b) => b,
            None => return out,
        };
        self.hover_timer(ctx, lsp, b);
        // Drawing.
        if let Some(r) = b.view.caret_screen
            && self.completion.is_some()
            && let Some(click) = self.completion_ui(ctx, r)
        {
            if let Some(c) = &mut self.completion {
                c.selected = click;
            }
            self.accept(editors, lsp);
        }
        let b = match Self::active(editors) {
            Some(b) => b,
            None => return out,
        };
        if let (Some(r), true) = (b.view.caret_screen, self.completion.is_none()) {
            self.signature_ui(ctx, r);
        }
        self.hover_ui(ctx, lsp, &path);
        out
    }

    /// The document changed since revision `before`: typing opens, filters or closes the
    /// completion list and signature help.
    fn typed(&mut self, lsp: &mut Lsp, b: &Buffer, before: u64) {
        let doc = &b.text;
        let caret = doc.selections().primary().head;
        // One short insertion at the caret is typing; anything else closes the popups.
        let typed: Option<String> = doc.changes_since(before).and_then(|sets| {
            let edits: Vec<_> = sets.flat_map(|cs| cs.edits()).collect();
            match edits.as_slice() {
                [e] if e.old_end == e.start
                    && !e.text.is_empty()
                    && e.text.chars().count() <= 2 =>
                {
                    Some(e.text.clone())
                }
                [e] if e.text.is_empty() && e.old_end == e.start + 1 => Some(String::new()),
                _ => None,
            }
        });
        let Some(typed) = typed else {
            self.completion = None;
            self.sig = None;
            return;
        };
        let last = typed.chars().last();
        let caps = lsp.capabilities(&b.path);
        let triggers: Vec<String> = caps
            .and_then(|c| c.completion_provider.as_ref())
            .and_then(|p| p.trigger_characters.clone())
            .unwrap_or_default();
        let sig_triggers: Vec<String> = caps
            .and_then(|c| c.signature_help_provider.as_ref())
            .and_then(|p| p.trigger_characters.clone())
            .unwrap_or_default();
        let has_completion = caps.and_then(|c| c.completion_provider.as_ref()).is_some();
        let is_trigger = |c: char, list: &[String]| list.iter().any(|t| t.starts_with(c));
        // Completion: decided first, then done.
        enum Next {
            Close,
            CloseAndAsk(char),
            Refilter,
            AskAgain(usize),
            Open(usize, Option<char>),
            Nothing,
        }
        let next = match (&self.completion, last) {
            (Some(c), _) if caret < c.start => Next::Close,
            (Some(_), Some(ch)) if !is_word(ch) => {
                if is_trigger(ch, &triggers) {
                    Next::CloseAndAsk(ch)
                } else {
                    Next::Close
                }
            }
            (Some(c), _) if c.incomplete => Next::AskAgain(c.start),
            (Some(_), _) => Next::Refilter,
            (None, Some(ch)) if has_completion && is_trigger(ch, &triggers) && ch != '\n' => {
                Next::Open(caret, Some(ch))
            }
            (None, Some(ch)) if has_completion && is_word(ch) => {
                let start = word_start(doc, caret);
                // The first char of a word, not one after a digit run.
                if caret - start == 1 && !ch.is_ascii_digit() {
                    Next::Open(start, None)
                } else {
                    Next::Nothing
                }
            }
            _ => Next::Nothing,
        };
        match next {
            Next::Close => self.completion = None,
            Next::CloseAndAsk(ch) => {
                self.completion = None;
                self.ask_completion(lsp, b, caret, Some(ch));
            }
            Next::Refilter => {
                if let Some(c) = &mut self.completion {
                    let word = doc.rope().slice(c.start..caret).to_string();
                    c.filter(&word);
                    if c.shown.is_empty() {
                        self.completion = None;
                    }
                }
            }
            Next::AskAgain(start) => self.ask_completion(lsp, b, start, None),
            Next::Open(start, trigger) => self.ask_completion(lsp, b, start, trigger),
            Next::Nothing => {}
        }
        // Signature help.
        match last {
            Some(')') => {
                self.sig = None;
                self.sig_asked = None;
            }
            Some(ch) if is_trigger(ch, &sig_triggers) => self.ask_signature(lsp, b),
            _ => {}
        }
    }

    /// Takes in every answer that came.
    fn answers(&mut self, lsp: &mut Lsp, editors: &mut Editors, out: &mut Vec<IntelEvent>) {
        if let Some((id, path, start)) = self.asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.asked = None;
            let parsed = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<CompletionResponse>>(v).ok())
                .flatten();
            let (items, incomplete) = match parsed {
                Some(CompletionResponse::Array(a)) => (a, false),
                Some(CompletionResponse::List(l)) => (l.items, l.is_incomplete),
                None => (Vec::new(), false),
            };
            let b = Self::active(editors).filter(|b| b.path == path);
            if let Some(b) = b
                && !items.is_empty()
            {
                let caret = b.text.selections().primary().head;
                let typed = b.text.rope().slice(start.min(caret)..caret).to_string();
                let mut c = Completion {
                    path,
                    start,
                    items,
                    shown: Vec::new(),
                    selected: 0,
                    incomplete,
                    docs: None,
                };
                c.filter(&typed);
                self.completion = (!c.shown.is_empty()).then_some(c);
            } else {
                self.completion = None;
            }
        }
        if let Some(id) = self.sig_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.sig_asked = None;
            let help = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<SignatureHelp>>(v).ok())
                .flatten()
                .filter(|h| !h.signatures.is_empty());
            self.sig = help.map(|help| Signature {
                which: help.active_signature.unwrap_or(0) as usize,
                help,
            });
        }
        if let Some((id, path, word, pos)) = self.hover_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.hover_asked = None;
            let hover = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<Hover>>(v).ok())
                .flatten();
            // Diagnostics at that word come first (§4.28).
            let mut text = String::new();
            if let Some(b) = Self::active(editors).filter(|b| b.path == path) {
                for d in lsp.diagnostics_for(&path) {
                    let s = b.text.char_at_utf16(
                        d.range.start.line as usize,
                        d.range.start.character as usize,
                    );
                    let e = b
                        .text
                        .char_at_utf16(d.range.end.line as usize, d.range.end.character as usize);
                    if s <= word.1 && e.max(s + 1) > word.0 {
                        text.push_str(&format!(
                            "**{}**\n\n",
                            d.message.lines().next().unwrap_or_default()
                        ));
                    }
                }
            }
            if let Some(h) = &hover {
                text.push_str(&hover_markdown(h));
            }
            self.hover = (!text.trim().is_empty()).then(|| HoverCard {
                path,
                word,
                pos,
                md: Markdown::new(&text),
                rect: None,
            });
        }
        if let Some((id, word)) = self.def_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.def_asked = None;
            let locations: Vec<Location> = match answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<GotoDefinitionResponse>>(v).ok())
                .flatten()
            {
                Some(GotoDefinitionResponse::Scalar(l)) => vec![l],
                Some(GotoDefinitionResponse::Array(a)) => a,
                Some(GotoDefinitionResponse::Link(links)) => links
                    .into_iter()
                    .map(|l| Location {
                        uri: l.target_uri,
                        range: l.target_selection_range,
                    })
                    .collect(),
                None => Vec::new(),
            };
            // shortcut: several definitions jump to the first, with a status; §4.28 asks for a
            // palette list.
            match locations.first().and_then(|l| jump_to(editors, l)) {
                Some(j) => {
                    out.push(j);
                    if locations.len() > 1 {
                        out.push(IntelEvent::Status(
                            format!(
                                "{} definitions of {word}; jumped to the first.",
                                locations.len()
                            ),
                            false,
                        ));
                    }
                }
                None => out.push(IntelEvent::Status(
                    format!("No definition found for {word}"),
                    false,
                )),
            }
        }
        if let Some((id, word)) = self.refs_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.refs_asked = None;
            let locations: Vec<Location> = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<Vec<Location>>>(v).ok())
                .flatten()
                .unwrap_or_default();
            let root = editors.root.clone();
            out.push(references(editors, root.as_deref(), &word, &locations));
        }
    }

    /// Asks for a hover card once the mouse has rested on a word; closes it when the mouse
    /// leaves both the word and the card.
    fn hover_timer(&mut self, ctx: &egui::Context, lsp: &mut Lsp, b: &Buffer) {
        let now = ctx.input(|i| i.time);
        let pointer = ctx.input(|i| i.pointer.hover_pos());
        match b.view.hovered {
            Some((at, pos)) => {
                let on_card = self
                    .hover
                    .as_ref()
                    .and_then(|h| h.rect)
                    .zip(pointer)
                    .is_some_and(|(r, p)| r.expand(4.0).contains(p));
                if let Some(h) = &self.hover
                    && !on_card
                    && (h.path != b.path || at < h.word.0 || at > h.word.1)
                {
                    self.hover = None;
                }
                match &self.resting {
                    Some((p, c, since)) if *p == b.path && *c == at => {
                        let waited = now - since;
                        if waited >= HOVER_DELAY {
                            if self.hover.is_none() && self.hover_asked.is_none() {
                                self.ask_hover(lsp, b, at, pos + vec2(0.0, 14.0));
                                // Once per rest.
                                self.resting = Some((b.path.clone(), at, f64::INFINITY));
                            }
                        } else {
                            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                                HOVER_DELAY - waited,
                            ));
                        }
                    }
                    _ => {
                        self.resting = Some((b.path.clone(), at, now));
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(HOVER_DELAY));
                    }
                }
            }
            None => {
                self.resting = None;
                let on_card = self
                    .hover
                    .as_ref()
                    .and_then(|h| h.rect)
                    .zip(pointer)
                    .is_some_and(|(r, p)| r.expand(4.0).contains(p));
                if !on_card {
                    self.hover = None;
                }
            }
        }
    }

    /// The completion popup below the caret (§4.28). Returns a row clicked.
    fn completion_ui(&mut self, ctx: &egui::Context, caret: Rect) -> Option<usize> {
        let c = self.completion.as_mut()?;
        let mut clicked = None;
        let height = ROW_H * c.shown.len().min(ROWS) as f32 + 8.0;
        let below = caret.left_bottom() + vec2(0.0, 2.0);
        let screen = ctx.content_rect();
        let pos = if below.y + height > screen.bottom() {
            caret.left_top() - vec2(0.0, height + 2.0)
        } else {
            below
        };
        let resp = Area::new(Id::unique("completion"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                card_frame().inner_margin(Margin::same(4)).show(ui, |ui| {
                    ui.set_width(360.0);
                    ScrollArea::vertical()
                        .max_height(ROW_H * ROWS as f32)
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (row, &i) in c.shown.iter().enumerate() {
                                let item = &c.items[i];
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(352.0, ROW_H), Sense::click());
                                let p = ui.painter();
                                if row == c.selected {
                                    p.rect_filled(r, 6.0, theme::BG_PILL);
                                    resp.scroll_to_me(None);
                                }
                                p.rect_filled(
                                    Rect::from_center_size(
                                        pos2(r.left() + 11.0, r.center().y),
                                        vec2(7.0, 7.0),
                                    ),
                                    2.0,
                                    kind_colour(item.kind),
                                );
                                p.text(
                                    pos2(r.left() + 22.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    &item.label,
                                    theme::mono(theme::BODY),
                                    theme::TEXT_PRIMARY,
                                );
                                let detail = item
                                    .label_details
                                    .as_ref()
                                    .and_then(|d| {
                                        d.detail.clone().or_else(|| d.description.clone())
                                    })
                                    .or_else(|| item.detail.clone())
                                    .unwrap_or_default();
                                if !detail.is_empty() {
                                    let g = one_line(ui, &detail, 150.0);
                                    ui.painter().galley(
                                        pos2(
                                            r.right() - 8.0 - g.size().x,
                                            r.center().y - g.size().y / 2.0,
                                        ),
                                        g,
                                        theme::TEXT_MUTED,
                                    );
                                }
                                if resp.clicked() {
                                    clicked = Some(row);
                                }
                            }
                        });
                });
            });
        // The selected item's documentation to the right, when there is room.
        let i = *c.shown.get(c.selected)?;
        let docs = match &mut c.docs {
            Some((at, md)) if *at == i => md,
            _ => {
                let text = documentation(&c.items[i]);
                c.docs = Some((i, Markdown::new(&text)));
                &mut c.docs.as_mut()?.1
            }
        };
        let right = resp.response.rect.right_top() + vec2(4.0, 0.0);
        if !docs.text().trim().is_empty() && right.x + 320.0 < screen.right() {
            Area::new(Id::unique("completion-docs"))
                .order(Order::Foreground)
                .fixed_pos(right)
                .show(ctx, |ui| {
                    card_frame().show(ui, |ui| {
                        ui.set_max_width(320.0);
                        ScrollArea::vertical()
                            .max_height(260.0)
                            .show(ui, |ui| docs.ui(ui));
                    });
                });
        }
        clicked
    }

    /// The signature card above the caret (§4.28).
    fn signature_ui(&mut self, ctx: &egui::Context, caret: Rect) {
        let Some(s) = &self.sig else { return };
        let Some(sig) = s
            .help
            .signatures
            .get(s.which.min(s.help.signatures.len() - 1))
        else {
            return;
        };
        let active = sig
            .active_parameter
            .or(s.help.active_parameter)
            .unwrap_or(0) as usize;
        let range = param_range(sig, active);
        let mut job = LayoutJob::default();
        let font = theme::mono(theme::BODY);
        let normal = TextFormat::simple(font.clone(), theme::TEXT_SECONDARY);
        match range {
            Some(r) if r.end <= sig.label.len() => {
                job.append(&sig.label[..r.start], 0.0, normal.clone());
                job.append(
                    &sig.label[r.clone()],
                    0.0,
                    TextFormat::simple(theme::semibold(theme::BODY), theme::TEXT_PRIMARY),
                );
                job.append(&sig.label[r.end..], 0.0, normal);
            }
            _ => job.append(&sig.label, 0.0, normal),
        }
        let n = s.help.signatures.len();
        if n > 1 {
            job.append(
                &format!("   {}/{n}", s.which + 1),
                0.0,
                TextFormat::simple(theme::ui_font(theme::SMALL), theme::TEXT_MUTED),
            );
        }
        Area::new(Id::unique("signature"))
            .order(Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(caret.left_top() - vec2(0.0, 4.0))
            .interactable(false)
            .show(ctx, |ui| {
                card_frame().show(ui, |ui| {
                    ui.set_max_width(560.0);
                    let g = ui.fonts_mut(|f| f.layout_job(job));
                    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, theme::TEXT_SECONDARY);
                });
            });
    }

    /// The hover card (§4.28).
    fn hover_ui(&mut self, ctx: &egui::Context, _lsp: &mut Lsp, active: &Path) {
        let Some(h) = &mut self.hover else { return };
        if h.path != active {
            self.hover = None;
            return;
        }
        let resp = Area::new(Id::unique("hover-card"))
            .order(Order::Foreground)
            .fixed_pos(h.pos)
            .show(ctx, |ui| {
                card_frame().show(ui, |ui| {
                    ui.set_max_width(480.0);
                    ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| h.md.ui(ui));
                });
            });
        h.rect = Some(resp.response.rect);
    }
}

/// The byte range of parameter `active` in the signature's label, if it can be found.
fn param_range(sig: &SignatureInformation, active: usize) -> Option<Range<usize>> {
    match &sig.parameters.as_ref()?.get(active)?.label {
        ParameterLabel::Simple(name) => sig.label.find(name.as_str()).map(|at| at..at + name.len()),
        ParameterLabel::LabelOffsets([a, b]) => {
            // UTF-16 offsets into the label.
            let byte = |u: u32| {
                let mut units = 0;
                for (i, c) in sig.label.char_indices() {
                    if units >= u as usize {
                        return i;
                    }
                    units += c.len_utf16();
                }
                sig.label.len()
            };
            Some(byte(*a)..byte(*b))
        }
    }
}

/// The frame of every card here: bg.surface, 1px line.strong, radius 8, padding 10, the
/// tooltip shadow (§4.28).
fn card_frame() -> Frame {
    Frame::NONE
        .fill(theme::BG_SURFACE)
        .stroke(Stroke::new(1.0, theme::LINE_STRONG))
        .corner_radius(8)
        .inner_margin(Margin::same(10))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(150),
        })
}

fn one_line(ui: &Ui, text: &str, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(
        text.to_owned(),
        theme::ui_font(theme::SMALL),
        theme::TEXT_MUTED,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// References as Search-view results (§4.28): one file per path, with a preview line each.
fn references(
    editors: &Editors,
    root: Option<&Path>,
    word: &str,
    locations: &[Location],
) -> IntelEvent {
    let mut files: Vec<FileHits> = Vec::new();
    for loc in locations {
        let Some(path) = uri_to_path(loc.uri.as_str()) else {
            continue;
        };
        let text = text_of(editors, &path).unwrap_or_default();
        let n = loc.range.start.line as usize;
        let line = text.lines().nth(n).unwrap_or_default();
        let col = char_col(line, loc.range.start.character);
        let end = if loc.range.end.line == loc.range.start.line {
            char_col(line, loc.range.end.character)
        } else {
            line.chars().count()
        };
        let byte = |c: usize| line.char_indices().nth(c).map_or(line.len(), |(b, _)| b);
        let (preview, hl) = crate::search::preview(line, byte(col)..byte(end.max(col)));
        let hit = Hit {
            line: n + 1,
            col: col + 1,
            len: end.saturating_sub(col),
            preview,
            hl,
        };
        match files.iter_mut().find(|f| f.path == path) {
            Some(f) => f.hits.push(hit),
            None => files.push(FileHits {
                rel: root
                    .and_then(|r| path.strip_prefix(r).ok())
                    .unwrap_or(&path)
                    .display()
                    .to_string(),
                path,
                hits: vec![hit],
            }),
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    for f in &mut files {
        f.hits.sort_by_key(|h| (h.line, h.col));
    }
    let n = locations.len();
    let summary = format!(
        "{n} {} to {word}",
        if n == 1 { "reference" } else { "references" }
    );
    IntelEvent::References(summary, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_become_plain_text() {
        assert_eq!(
            plain_snippet("GetService(${1:className})$0"),
            ("GetService(className)".into(), 21)
        );
        assert_eq!(plain_snippet("print($1)"), ("print()".into(), 7));
        assert_eq!(
            plain_snippet("for ${1:i} = ${2:1}, ${3:10} do\n\t$0\nend"),
            ("for i = 1, 10 do\n\t\nend".into(), 18)
        );
        assert_eq!(plain_snippet("${1|a,b|}x"), ("ax".into(), 2));
        assert_eq!(plain_snippet(r"cost \$5"), ("cost $5".into(), 7));
        assert_eq!(
            plain_snippet("${1:outer ${2:inner}}"),
            ("outer inner".into(), 11)
        );
        assert_eq!(plain_snippet("plain"), ("plain".into(), 5));
    }

    #[test]
    fn utf16_columns_become_char_columns() {
        assert_eq!(char_col("a😀b", 0), 0);
        assert_eq!(char_col("a😀b", 3), 2);
        assert_eq!(char_col("a😀b", 99), 3);
    }

    #[test]
    fn completion_filters_and_orders_by_the_typed_word() {
        let item = |l: &str, sort: Option<&str>| CompletionItem {
            label: l.into(),
            sort_text: sort.map(Into::into),
            ..Default::default()
        };
        let mut c = Completion {
            path: PathBuf::new(),
            start: 0,
            items: vec![
                item("GetService", None),
                item("GetChildren", None),
                item("FindFirstChild", Some("0")),
            ],
            shown: vec![],
            selected: 0,
            incomplete: false,
            docs: None,
        };
        c.filter("");
        assert_eq!(c.shown.len(), 3);
        assert_eq!(c.shown[0], 2, "sortText orders an empty query");
        c.filter("gs");
        assert_eq!(c.shown, [0], "GetService only");
        c.filter("zz");
        assert!(c.shown.is_empty());
    }

    use crate::lsp::tests::{fake_lsp, open, temp_folder};
    use std::time::{Duration, Instant};

    /// One frame of the app's order: the server's messages, the buffers' changes, then
    /// code intelligence. Headless, so no popup is drawn (there is no caret on screen).
    fn frame(
        ctx: &egui::Context,
        intel: &mut Intel,
        lsp: &mut Lsp,
        e: &mut Editors,
    ) -> Vec<IntelEvent> {
        let mut ev = Vec::new();
        lsp.poll(&mut ev);
        lsp.sync(e, &mut ev);
        let mut out = Vec::new();
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            out = intel.frame(ui.ctx(), lsp, e)
        });
        full.textures_delta.clear();
        out
    }

    fn until(mut done: impl FnMut() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_trigger_char_completes_and_accepting_inserts_one_undo_step() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-complete");
        let (mut e, _) = open(&root, "M.luau", "local Util = {}\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        let doc = &mut e.bufs[0].text;
        let end = doc.rope().len_chars();
        doc.set_selections(Selections::single(Selection::caret(end)));
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        // Typing `Util` then the trigger `.`.
        e.bufs[0].text.insert("Util", 0.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[0].text.insert(".", 1.0);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.completion.is_some()
        });
        let c = intel.completion.as_ref().unwrap();
        assert_eq!(c.shown.len(), 2);
        // Typing `ad` filters to `add`.
        e.bufs[0].text.insert("a", 2.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[0].text.insert("d", 3.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        let c = intel.completion.as_ref().expect("still open");
        assert_eq!(c.items[c.shown[0]].label, "add");
        intel.accept(&mut e, &mut lsp);
        assert_eq!(e.bufs[0].text.text(), "local Util = {}\nUtil.add(a, b)");
        assert_eq!(
            e.bufs[0].text.selections().primary().head,
            e.bufs[0].text.rope().len_chars()
        );
        // One undo takes the whole insertion away, back to what was typed.
        let _ = e.bufs[0].text.undo();
        assert_eq!(e.bufs[0].text.text(), "local Util = {}\nUtil.ad");
    }

    #[test]
    fn an_open_paren_asks_for_signature_help_and_a_close_paren_ends_it() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-sig");
        let (mut e, _) = open(&root, "S.luau", "local x = Util.add");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        let end = e.bufs[0].text.rope().len_chars();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[0].text.insert("(", 0.0);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.sig.is_some()
        });
        assert_eq!(
            intel.sig.as_ref().unwrap().help.signatures[0].label,
            "add(a: number, b: number): number"
        );
        e.bufs[0].text.insert(")", 1.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        assert!(intel.sig.is_none());
    }

    #[test]
    fn active_parameter_range_from_offsets_and_names() {
        // luau-lsp 1.70.1's answer inside `Util.add(`.
        let help: SignatureHelp = serde_json::from_value(json!({
            "activeParameter": 0, "activeSignature": 0,
            "signatures": [{"activeParameter": 0,
                "documentation": {"kind": "markdown", "value": ""},
                "label": "function Util.add(a: number, b: number): number",
                "parameters": [
                    {"documentation": {"kind": "markdown", "value": ""}, "label": [18, 27]},
                    {"documentation": {"kind": "markdown", "value": ""}, "label": [29, 38]}]}]
        }))
        .unwrap();
        let sig = &help.signatures[0];
        let at = |i| param_range(sig, i).map(|r| &sig.label[r]);
        assert_eq!(at(0), Some("a: number"));
        assert_eq!(at(1), Some("b: number"));
        assert_eq!(at(2), None);
        // Offsets count UTF-16 units: the emoji is two of them, four bytes.
        let sig: SignatureInformation = serde_json::from_value(json!({
            "label": "f(😀: x, y)", "parameters": [{"label": [6, 7]}, {"label": "y"}]
        }))
        .unwrap();
        assert_eq!(param_range(&sig, 0).map(|r| &sig.label[r]), Some("x"));
        assert_eq!(param_range(&sig, 1).map(|r| &sig.label[r]), Some("y"));
    }

    /// Typing `(` against the real luau-lsp opens signature help.
    /// `ATOMACODE_LUAU_LSP=... cargo test -p atomacode real_luau_signature -- --ignored`
    #[test]
    #[ignore]
    fn real_luau_signature_help_after_a_paren() {
        let exe = std::env::var("ATOMACODE_LUAU_LSP").expect("ATOMACODE_LUAU_LSP");
        let ctx = egui::Context::default();
        let root = temp_folder("intel-real-sig");
        std::fs::write(
            root.join("sourcemap.json"),
            "{\"name\":\"x\",\"className\":\"DataModel\"}",
        )
        .unwrap();
        let (mut e, _) = open(
            &root,
            "A.luau",
            "local Util = {}\nfunction Util.add(a: number, b: number): number return a + b end\n",
        );
        let mut lsp = Lsp::new(None);
        let (mut s, _) = crate::lsp::from_settings(None, None);
        s.servers[0].command = exe;
        lsp.set_settings(s);
        lsp.set_folder(Some(root.clone()));
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            lsp.capabilities(&e.bufs[0].path).is_some()
        });
        let end = e.bufs[0].text.rope().len_chars();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        e.bufs[0].text.insert("local t = Util.add", 0.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[0].text.insert("(", 1.0);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.sig.is_some()
        });
        lsp.shutdown();
    }

    #[test]
    fn definition_jumps_and_references_list() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-nav");
        let (mut e, path) = open(&root, "N.luau", "local Util = {}\nUtil.x = 1\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        assert!(intel.definition(&mut lsp, &e, Some(8)).is_none());
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            events.len() >= 2
        });
        assert!(
            matches!(&events[0], IntelEvent::Jump(p, 1, 7) if *p == path),
            "line 1, char column 7"
        );
        assert!(
            matches!(&events[1], IntelEvent::Status(t, false) if t.starts_with("2 definitions of Util"))
        );
        assert!(intel.references(&mut lsp, &e).is_none());
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        let IntelEvent::References(summary, files) = &events[0] else {
            panic!("not references")
        };
        // Asked at the caret, which is on the first word.
        assert_eq!(summary, "2 references to local");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].hits.len(), 2);
        assert_eq!((files[0].hits[0].line, files[0].hits[0].col), (1, 7));
        assert_eq!(
            &files[0].hits[1].preview[files[0].hits[1].hl.clone()],
            "Util"
        );
    }

    #[test]
    fn hover_contents_become_markdown() {
        let h: Hover =
            serde_json::from_value(json!({"contents": {"kind": "markdown", "value": "**x**"}}))
                .unwrap();
        assert_eq!(hover_markdown(&h), "**x**");
        let h: Hover = serde_json::from_value(
            json!({"contents": [{"language": "luau", "value": "local x"}, "doc"]}),
        )
        .unwrap();
        assert_eq!(hover_markdown(&h), "```luau\nlocal x\n```\n\ndoc");
    }
}
