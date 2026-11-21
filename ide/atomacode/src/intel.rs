//! Code intelligence (design §4.28, ADR 0012 decision 7), from the active file's language
//! server: completion, hover, signature help, go to definition and references. Each one asks
//! only when the server offers it, never waits, and drops an answer the editor has moved past.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align2, Area, Color32, Frame, Galley, Id, Key, Margin, Modifiers, Order, Pos2, Rect,
    ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use lsp_types::{
    CodeActionOrCommand, CodeActionResponse, DocumentChangeOperation, DocumentChanges,
    FoldingRange, WorkspaceEdit,
};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, CompletionTextEdit, DocumentSymbol,
    DocumentSymbolResponse, GotoDefinitionResponse, Hover, HoverContents, InsertTextFormat,
    Location, MarkedString, OneOf, ParameterLabel, SignatureHelp, SignatureInformation,
    SymbolInformation, SymbolKind, WorkspaceSymbolResponse,
};
use serde_json::{Value, json};

use crate::agent_ui::take_bare_key;
use crate::buffer::{ChangeSet, Document, EditKind};
use crate::commands::Symbol;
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
    /// Apply a rename's or a code action's edits with [`apply_edits`]. `confirm` titles the
    /// sheet shown first when more than one file, or a file that isn't open, changes; `done`
    /// is the status after (empty for none); `then` is the action's command, sent after.
    Edit {
        confirm: String,
        done: String,
        files: Vec<FileEdits>,
        then: Option<lsp_types::Command>,
    },
}

/// One file's edits from a rename or a code action.
pub struct FileEdits {
    pub path: PathBuf,
    pub edits: Vec<lsp_types::TextEdit>,
}

/// A `WorkspaceEdit`'s text edits, per file.
/// shortcut: create, rename and delete operations are skipped (no client capability says
/// otherwise, so servers shouldn't send them); support them when a server needs it.
fn workspace_edits(edit: WorkspaceEdit) -> Vec<FileEdits> {
    let mut out: Vec<FileEdits> = Vec::new();
    let mut add = |uri: &lsp_types::Uri, edits: Vec<lsp_types::TextEdit>| {
        let Some(path) = uri_to_path(uri.as_str()) else {
            return;
        };
        if edits.is_empty() {
            return;
        }
        match out.iter_mut().find(|f| f.path == path) {
            Some(f) => f.edits.extend(edits),
            None => out.push(FileEdits { path, edits }),
        }
    };
    let plain = |e: OneOf<lsp_types::TextEdit, lsp_types::AnnotatedTextEdit>| match e {
        OneOf::Left(t) => t,
        OneOf::Right(a) => a.text_edit,
    };
    match edit.document_changes {
        Some(DocumentChanges::Edits(list)) => {
            for d in list {
                add(
                    &d.text_document.uri,
                    d.edits.into_iter().map(plain).collect(),
                );
            }
        }
        Some(DocumentChanges::Operations(ops)) => {
            for op in ops {
                if let DocumentChangeOperation::Edit(d) = op {
                    add(
                        &d.text_document.uri,
                        d.edits.into_iter().map(plain).collect(),
                    );
                }
            }
        }
        None => {
            for (uri, edits) in edit.changes.unwrap_or_default() {
                add(&uri, edits);
            }
        }
    }
    out
}

/// Applies each file's edits as Replace all does (§4.23). Returns `{name}: {error}` for each
/// file that failed.
pub fn apply_edits(editors: &mut Editors, files: &[FileEdits]) -> Vec<String> {
    files
        .iter()
        .filter_map(|f| {
            editors
                .change_file(&f.path, |doc| {
                    let at = |p: lsp_types::Position| {
                        doc.char_at_utf16(p.line as usize, p.character as usize)
                    };
                    let mut v: Vec<(Range<usize>, &str)> = f
                        .edits
                        .iter()
                        .map(|e| (at(e.range.start)..at(e.range.end), e.new_text.as_str()))
                        .collect();
                    // Stable: inserts at one position keep the server's order.
                    v.sort_by_key(|(r, _)| r.start);
                    ChangeSet::replace(doc.rope().len_chars(), v)
                })
                .err()
                .map(|e| {
                    let name = f.path.file_name().unwrap_or_default().to_string_lossy();
                    format!("{name}: {e}")
                })
        })
        .collect()
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The rename field over a word (§4.28).
struct RenameField {
    path: PathBuf,
    /// The word's first char: where the server is asked.
    at: usize,
    old: String,
    text: String,
    pos: Pos2,
    /// Its first frame: take focus and select the word.
    fresh: bool,
}

/// An open code-action menu (§4.28).
struct Actions {
    items: Vec<CodeActionOrCommand>,
    selected: usize,
}

/// `textDocument/codeAction` at the selection, with the diagnostics on the caret's line.
/// `kind` 1 is invoked (Ctrl+.), 2 automatic (the light bulb).
fn action_params(lsp: &Lsp, b: &Buffer, kind: u32) -> Value {
    let sel = b.text.selections().primary();
    let pos = |c: usize| {
        let (line, character) = b.text.position_utf16(c);
        json!({"line": line, "character": character})
    };
    let line = b.text.rope().char_to_line(sel.head) as u32;
    let diagnostics: Vec<Value> = lsp
        .diagnostics_for(&b.path)
        .filter(|d| d.range.start.line <= line && line <= d.range.end.line)
        .filter_map(|d| serde_json::to_value(d).ok())
        .collect();
    json!({
        "textDocument": {"uri": path_to_uri(&b.path)},
        "range": {"start": pos(sel.range().start), "end": pos(sel.range().end)},
        "context": {"diagnostics": diagnostics, "triggerKind": kind}
    })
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

/// Word completion (§4.28): a word is offered from this many chars, and the list opens by
/// itself when the word being typed reaches it.
const WORD_MIN: usize = 3;
/// At most this many lines are read for words: around the caret in its own file, from the
/// top in another one.
const WORD_LINES: usize = 20_000;
/// At most this many distinct words, the nearest ones.
const WORD_CAP: usize = 5_000;
/// At most this many rows of a word list are shown.
const WORD_SHOWN: usize = 50;
/// At most this many bytes of text are read for words in a file: around the caret in its
/// own file; another open file over it gives no words.
const WORD_BYTES: usize = 1 << 20;

/// The words already met.
type WordSet = HashSet<String>;

/// The words on `line` of [`WORD_MIN`] chars or more that don't start with a digit, each
/// given once to `add` (in the order they come) unless it is in `seen`; the word that spans
/// char column `skip` (the one being typed) is left out. Stops when `add` says so.
fn line_words(
    line: &str,
    skip: Option<usize>,
    seen: &mut WordSet,
    add: &mut impl FnMut(&str) -> bool,
) -> bool {
    let mut start: Option<(usize, usize)> = None; // (byte, char column)
    let mut col = 0;
    let mut chars = line.char_indices();
    loop {
        let next = chars.next();
        match (next, start) {
            (Some((i, c)), None) if is_word(c) => start = Some((i, col)),
            (Some((_, c)), Some(_)) if is_word(c) => {}
            (next, Some((s, s_col))) => {
                let end = next.map_or(line.len(), |(i, _)| i);
                let word = &line[s..end];
                let spans_skip = skip.is_some_and(|k| s_col <= k && k <= col);
                if !spans_skip
                    && col - s_col >= WORD_MIN
                    && !word.starts_with(|c: char| c.is_ascii_digit())
                    && !seen.contains(word)
                {
                    seen.insert(word.to_owned());
                    if !add(word) {
                        return false;
                    }
                }
                start = None;
            }
            (_, None) => {}
        }
        if next.is_none() {
            return true;
        }
        col += 1;
    }
}

/// The words of `rope` at lines `lines`, after the ones in `seen`, until `out` holds
/// [`WORD_CAP`] or [`WORD_BYTES`] of lines were read. The caret's line leaves out the word
/// being typed. Lines over the code view's `LONG_LINE` are skipped (and not counted).
fn words_of<'a>(
    lines: impl Iterator<Item = (usize, ropey::RopeSlice<'a>)>,
    caret: Option<(usize, usize)>,
    seen: &mut WordSet,
    out: &mut Vec<String>,
) {
    if out.len() >= WORD_CAP {
        return;
    }
    let mut add = |w: &str| {
        out.push(w.to_owned());
        out.len() < WORD_CAP
    };
    let mut read = 0;
    for (l, line) in lines {
        if line.len_chars() > crate::code_view::LONG_LINE {
            continue;
        }
        read += line.len_bytes();
        if read > WORD_BYTES {
            return;
        }
        let text: std::borrow::Cow<str> = line.into();
        let skip = caret.filter(|(cl, _)| *cl == l).map(|(_, c)| c);
        if !line_words(&text, skip, seen, &mut add) {
            return;
        }
    }
}

/// The lines of `rope` nearest line `at` first, with their numbers: `at`, the line above,
/// the line below, and so on, [`WORD_LINES`] of them at most. Walked with two line
/// iterators: looking each line up by number cost 200 ns a line [measured, 2026-11-19].
fn lines_around(
    rope: &ropey::Rope,
    at: usize,
) -> impl Iterator<Item = (usize, ropey::RopeSlice<'_>)> {
    let at = at.min(rope.len_lines().saturating_sub(1));
    let mut down = rope.lines_at(at).enumerate();
    let mut up = rope.lines_at(at);
    let mut above = at;
    // Toggled before each look: the first is `at` itself, below.
    let mut take_up = true;
    std::iter::from_fn(move || {
        for _ in 0..2 {
            take_up = !take_up;
            if !take_up {
                if let Some((k, l)) = down.next() {
                    return Some((at + k, l));
                }
            } else if above > 0
                && let Some(l) = up.prev()
            {
                above -= 1;
                return Some((above, l));
            }
        }
        None
    })
    .take(WORD_LINES)
}

/// Whether two files are of one language for word completion: the same `keywords.rs`
/// language, or, for files it doesn't know, the same ending.
fn same_language(a: &Path, b: &Path) -> bool {
    use crate::keywords::Language;
    match (Language::of(a), Language::of(b)) {
        (Some(x), Some(y)) => x == y,
        (None, None) => {
            let ending = |p: &Path| p.extension().map(|e| e.to_ascii_lowercase());
            ending(a) == ending(b)
        }
        _ => false,
    }
}

fn position(doc: &Document, at: usize) -> Value {
    let (line, character) = doc.position_utf16(at);
    json!({"line": line, "character": character})
}

fn doc_position(path: &Path, doc: &Document, at: usize) -> Value {
    json!({"textDocument": {"uri": path_to_uri(path)}, "position": position(doc, at)})
}

/// A snippet (`${1:name}`, `$1`, `${2|a,b|}`, `$0`, `\$`) as its text and its tab stops
/// (ADR 0012 decision 7): placeholders keep their text, choices their first option.
///
/// The stops are char ranges in the text, in the order Tab visits them: `$1`, `$2`, and so
/// on, then `$0`, or the end of the text when there is no `$0`. A number used more than once
/// gives one stop with several ranges.
pub fn snippet(s: &str) -> (String, Vec<Vec<Range<usize>>>) {
    let (mut out, mut stops) = (String::new(), Vec::new());
    expand_snippet(s, &mut out, &mut stops);
    // A bare `$1` that repeats a `${1:name}` shows the same text. Last first, so the
    // offsets before each one stay right.
    let mut chars: Vec<char> = out.chars().collect();
    let mut bare: Vec<usize> = (0..stops.len())
        .filter(|&i| stops[i].1.is_empty())
        .collect();
    bare.sort_by_key(|&i| std::cmp::Reverse(stops[i].1.start));
    for i in bare {
        let (n, at) = (stops[i].0, stops[i].1.start);
        let Some(named) = stops.iter().find(|(m, r)| *m == n && !r.is_empty()) else {
            continue;
        };
        let text = chars[named.1.clone()].to_vec();
        for (j, (_, r)) in stops.iter_mut().enumerate() {
            if j == i {
                r.end += text.len();
            } else if r.start >= at {
                *r = r.start + text.len()..r.end + text.len();
            } else if r.end > at {
                r.end += text.len();
            }
        }
        chars.splice(at..at, text);
    }
    let out: String = chars.into_iter().collect();
    let ranges = |n: u32| -> Vec<Range<usize>> {
        let of_n = stops.iter().filter(|(m, _)| *m == n);
        of_n.map(|(_, r)| r.clone()).collect()
    };
    let mut numbers: Vec<u32> = stops.iter().map(|(n, _)| *n).filter(|n| *n > 0).collect();
    numbers.sort_unstable();
    numbers.dedup();
    let mut groups: Vec<Vec<Range<usize>>> = numbers.into_iter().map(ranges).collect();
    let end = out.chars().count();
    let mut last = ranges(0);
    if last.is_empty() {
        last.push(end..end);
    }
    groups.push(last);
    (out, groups)
}

/// Appends a snippet's text to `out` and its stops, by number, to `stops`.
fn expand_snippet(s: &str, out: &mut String, stops: &mut Vec<(u32, Range<usize>)>) {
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
            let n: String = chars[i + 1..j].iter().collect();
            let at = out.chars().count();
            stops.extend(n.parse().ok().map(|n| (n, at..at)));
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
            let at = out.chars().count();
            if let Some(p) = inner.strip_prefix(':') {
                expand_snippet(p, out, stops);
            } else if let Some(choices) = inner.strip_prefix('|') {
                out.push_str(
                    choices
                        .trim_end_matches('|')
                        .split(',')
                        .next()
                        .unwrap_or(""),
                );
            }
            // A variable (`${TM_FILENAME}`) has no number: it is no stop.
            stops.extend(n.parse().ok().map(|n| (n, at..out.chars().count())));
            i = k;
        } else {
            out.push(c);
            i += 1;
        }
    }
}

/// AtomaCode's own note on the word at `word` (chars), when it is a keyword of the file's
/// language (`keywords.rs`): what a hover shows when no language server explains the word.
/// Not for the same word inside a string or a comment.
fn keyword_md(b: &Buffer, word: (usize, usize)) -> Option<String> {
    use crate::luau::Tok;
    let class = b.view.tok_at(b.text.rope(), word.0);
    if matches!(class, Some(Tok::Str | Tok::Comment)) {
        return None;
    }
    let text = b.text.rope().slice(word.0..word.1).to_string();
    crate::keywords::card(&b.path, &text)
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

/// The icon of a completion kind (§4.28): what sort of thing the item is.
fn kind_icon(kind: Option<CompletionItemKind>) -> crate::icons::Icon {
    use crate::icons::Icon;
    match kind {
        Some(
            CompletionItemKind::FUNCTION
            | CompletionItemKind::METHOD
            | CompletionItemKind::CONSTRUCTOR,
        ) => Icon::Function,
        Some(
            CompletionItemKind::CLASS
            | CompletionItemKind::MODULE
            | CompletionItemKind::INTERFACE
            | CompletionItemKind::STRUCT
            | CompletionItemKind::ENUM,
        ) => Icon::Class,
        Some(CompletionItemKind::KEYWORD) => Icon::Keyword,
        Some(CompletionItemKind::SNIPPET) => Icon::Snippet,
        Some(
            CompletionItemKind::VARIABLE
            | CompletionItemKind::FIELD
            | CompletionItemKind::PROPERTY
            | CompletionItemKind::CONSTANT
            | CompletionItemKind::ENUM_MEMBER
            | CompletionItemKind::VALUE,
        ) => Icon::Variable,
        _ => Icon::Word,
    }
}

/// The colour of a completion kind's glyph (§4.28).
fn kind_colour(kind: Option<CompletionItemKind>) -> Color32 {
    match kind {
        Some(
            CompletionItemKind::FUNCTION
            | CompletionItemKind::METHOD
            | CompletionItemKind::CONSTRUCTOR,
        ) => theme::SYN_FUNCTION(),
        Some(
            CompletionItemKind::CLASS | CompletionItemKind::MODULE | CompletionItemKind::INTERFACE,
        ) => theme::GLYPH_MODULE(),
        Some(CompletionItemKind::KEYWORD) => theme::SYN_KEYWORD(),
        _ => theme::TEXT_SECONDARY(),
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

/// What marks a completion item as an extension's snippet (in its `data`).
const OWN_SNIPPET: &str = "atomacode-extension-snippet";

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
    /// Made without a server: the extension snippets, and the file's words when `words`.
    local: bool,
    /// Holds the words and keywords of word completion, ordered as [`Completion::filter_words`]
    /// says.
    words: bool,
    /// Opened by Ctrl+Space, not by typing: a word list then also shows only fuzzy matches.
    invoked: bool,
}

impl Completion {
    /// Filters and orders the items by the word typed so far.
    fn filter(&mut self, typed: &str) {
        if self.words {
            self.filter_words(typed);
            return;
        }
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

    /// Word completion's order (§4.28): a snippet named as the typed text, then the word the
    /// same as the typed text (Enter on it starts a new line, [`Intel::keys`]), then words
    /// that start with the typed text in its case, then in any case, then the other fuzzy
    /// matches; within each the better fuzzy score, then the nearer word (a word of this file
    /// by its distance from the caret, then other files' words, then keywords, then built-in
    /// names, then snippets: their `sort_text`). At most [`WORD_SHOWN`] rows are kept.
    ///
    /// A list that opened by itself shows nothing (so it closes) unless some row offers more
    /// than the typed text: a snippet of that name, or a longer word that starts with it. So a
    /// whole word typed, or one only fuzzy matches resemble, leaves Enter its new line.
    fn filter_words(&mut self, typed: &str) {
        use crate::commands::fold;
        let n = typed.chars().count();
        let mut scored: Vec<(u8, i32, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, it)| {
                let key = it.filter_text.as_deref().unwrap_or(&it.label);
                let (score, _) = crate::commands::fuzzy(typed, key)?;
                let snippet = it.kind == Some(CompletionItemKind::SNIPPET);
                let class = if it.label == typed {
                    if snippet { 0 } else { 1 }
                } else if key.starts_with(typed) {
                    2
                } else if key.chars().take(n).map(fold).eq(typed.chars().map(fold)) {
                    3
                } else {
                    4
                };
                Some((class, score, i))
            })
            .collect();
        if !self.invoked
            && !scored
                .iter()
                .any(|&(class, _, _)| matches!(class, 0 | 2 | 3))
        {
            scored.clear();
        }
        let sort_key = |i: usize| self.items[i].sort_text.as_deref().unwrap_or("");
        scored.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(b.1.cmp(&a.1))
                .then_with(|| sort_key(a.2).cmp(sort_key(b.2)))
        });
        scored.truncate(WORD_SHOWN);
        self.shown = scored.into_iter().map(|(_, _, i)| i).collect();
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
    /// Extension snippets (ADR 0020 decision 9) as completion items, by file ending.
    snippets: HashMap<String, Vec<CompletionItem>>,
    /// `[editor] word_completion = false`: a file no server completes offers no words.
    words_off: bool,
    /// The words of the other open files, with the document (`Document::id`) and revision
    /// they were read at.
    word_index: HashMap<PathBuf, (u64, u64, Vec<String>)>,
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
    /// The palette's symbol modes (Ctrl+Shift+O, Ctrl+T): their rows, and a number that
    /// changes with them.
    pub symbols: Vec<Symbol>,
    pub symbols_gen: u64,
    /// The symbol question out, and whether it is the folder's.
    sym_asked: Option<(ReqId, bool)>,
    /// The folder query last typed, when, and whether it was asked yet.
    sym_query: Option<(String, f64, bool)>,
    rename: Option<RenameField>,
    /// The rename asked, with the old and new names.
    rename_asked: Option<(ReqId, String, String)>,
    /// The formatting asked of the server: the file, and the revision it was asked about.
    format_asked: Option<(ReqId, PathBuf, u64)>,
    actions: Option<Actions>,
    actions_asked: Option<ReqId>,
    /// A picked action being resolved, and whether a resolved one is being run.
    resolve_asked: Option<ReqId>,
    resolving: bool,
    /// The light bulb's file and 0-based line, once the server said it has actions there.
    pub bulb: Option<(PathBuf, usize)>,
    bulb_asked: Option<(ReqId, PathBuf, usize)>,
    /// Since when the caret has rested, and whether the bulb was asked for that rest.
    rest: (f64, bool),
    /// Events from key handling, given out by the next [`Intel::frame`].
    pending: Vec<IntelEvent>,
    /// Folding ranges (§4.29): the question out, and the file and revision last asked about.
    fold_asked: Option<(ReqId, PathBuf)>,
    fold_for: Option<(PathBuf, u64)>,
    /// Semantic tokens (M12): the question out with the server's legend, and the file and
    /// revision last asked about.
    sem_asked: Option<(ReqId, PathBuf, Legend)>,
    sem_for: Option<(PathBuf, u64)>,
}

/// A server's semantic token legend: type names, then modifier names.
type Legend = (Vec<String>, Vec<String>);

/// The legend, when the server answers whole-document semantic token requests.
fn semantic_legend(c: &lsp_types::SemanticTokensServerCapabilities) -> Option<Legend> {
    use lsp_types::SemanticTokensServerCapabilities as S;
    let o = match c {
        S::SemanticTokensOptions(o) => o,
        S::SemanticTokensRegistrationOptions(r) => &r.semantic_tokens_options,
    };
    o.full.as_ref()?;
    Some((
        o.legend
            .token_types
            .iter()
            .map(|t| t.as_str().to_owned())
            .collect(),
        o.legend
            .token_modifiers
            .iter()
            .map(|m| m.as_str().to_owned())
            .collect(),
    ))
}

/// The colour a semantic token gets over the lexer's plain text, if any: functions and
/// types, and the default library (`game`, `math`, `print`).
fn semantic_colour(kind: &str, default_library: bool) -> Option<Color32> {
    match kind {
        // Through `theme::code`: these are drawn in the code view, over its theme.
        _ if default_library => Some(theme::code(theme::Code::Builtin)),
        "function" | "method" => Some(theme::code(theme::Code::Function)),
        "type" | "class" | "interface" | "enum" | "struct" | "typeParameter" | "namespace" => {
            Some(theme::code(theme::Code::Type))
        }
        _ => None,
    }
}

/// Decodes relative semantic tokens into byte spans per line, keyed by the hash of the
/// line's text (so they survive edits elsewhere; an edited line waits for the next answer).
fn decode_semantic(
    doc: &crate::buffer::Document,
    data: &[lsp_types::SemanticToken],
    legend: &Legend,
) -> crate::code_view::Semantic {
    let rope = doc.rope();
    let lib = legend.1.iter().position(|m| m == "defaultLibrary");
    let mut out = crate::code_view::Semantic::new();
    let (mut line, mut col) = (0usize, 0usize);
    let mut cur: Vec<(usize, usize, Color32)> = Vec::new();
    let flush = |line: usize,
                 cur: &mut Vec<(usize, usize, Color32)>,
                 out: &mut crate::code_view::Semantic| {
        if cur.is_empty() || line >= rope.len_lines() {
            cur.clear();
            return;
        }
        let text = crate::code_view::line_text(rope, line);
        out.insert(crate::code_view::text_hash(&text), std::mem::take(cur));
    };
    for t in data {
        if t.delta_line > 0 {
            flush(line, &mut cur, &mut out);
            line += t.delta_line as usize;
            col = 0;
        }
        col += t.delta_start as usize;
        let Some(kind) = legend.0.get(t.token_type as usize) else {
            continue;
        };
        let default_library = lib.is_some_and(|i| t.token_modifiers_bitset & (1 << i) != 0);
        let Some(colour) = semantic_colour(kind, default_library) else {
            continue;
        };
        if line >= rope.len_lines() {
            break;
        }
        let ls = rope.line_to_char(line);
        let a = doc.char_at_utf16(line, col).saturating_sub(ls);
        let b = doc
            .char_at_utf16(line, col + t.length as usize)
            .saturating_sub(ls);
        let text = crate::code_view::line_text(rope, line);
        let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(i, _)| i);
        let (ba, bb) = (byte(a), byte(b));
        if bb > ba {
            cur.push((ba, bb, colour));
        }
    }
    flush(line, &mut cur, &mut out);
    out
}

/// A symbol kind's icon, as for completion kinds (§4.28).
fn symbol_icon(kind: SymbolKind) -> crate::icons::Icon {
    use crate::icons::Icon;
    match kind {
        SymbolKind::FUNCTION | SymbolKind::METHOD | SymbolKind::CONSTRUCTOR => Icon::Function,
        SymbolKind::CLASS
        | SymbolKind::MODULE
        | SymbolKind::INTERFACE
        | SymbolKind::NAMESPACE
        | SymbolKind::STRUCT
        | SymbolKind::ENUM => Icon::Class,
        _ => Icon::Variable,
    }
}

/// The colour of a symbol kind's glyph, as for completion kinds (§4.28).
fn symbol_colour(kind: SymbolKind) -> Color32 {
    match kind {
        SymbolKind::FUNCTION | SymbolKind::METHOD | SymbolKind::CONSTRUCTOR => {
            theme::SYN_FUNCTION()
        }
        SymbolKind::CLASS
        | SymbolKind::MODULE
        | SymbolKind::INTERFACE
        | SymbolKind::NAMESPACE
        | SymbolKind::STRUCT => theme::GLYPH_MODULE(),
        _ => theme::TEXT_SECONDARY(),
    }
}

/// At most this many symbols are kept from one answer.
const MAX_SYMBOLS: usize = 1000;

/// A symbol answer as palette rows: (name, container, kind, location), with columns turned
/// into chars from each file's text.
fn symbol_rows(
    editors: &Editors,
    found: Vec<(String, String, SymbolKind, Location)>,
    file_detail: bool,
) -> Vec<Symbol> {
    let mut texts: HashMap<PathBuf, Option<String>> = HashMap::new();
    found
        .into_iter()
        .take(MAX_SYMBOLS)
        .filter_map(|(name, container, kind, loc)| {
            let path = uri_to_path(loc.uri.as_str())?;
            let text = texts
                .entry(path.clone())
                .or_insert_with(|| text_of(editors, &path));
            let line = loc.range.start.line as usize;
            let col = text
                .as_deref()
                .and_then(|t| t.lines().nth(line))
                .map_or(0, |l| char_col(l, loc.range.start.character));
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let detail = match (file_detail, container.is_empty()) {
                (true, true) => file.into_owned(),
                (true, false) => format!("{container} · {file}"),
                (false, _) => container,
            };
            Some(Symbol {
                name,
                detail,
                icon: symbol_icon(kind),
                colour: symbol_colour(kind),
                path,
                line: line + 1,
                col: col + 1,
            })
        })
        .collect()
}

/// Nested document symbols, flattened in file order with their parent's name.
fn flatten(
    uri: &lsp_types::Uri,
    nested: Vec<DocumentSymbol>,
    parent: &str,
    out: &mut Vec<(String, String, SymbolKind, Location)>,
) {
    for s in nested {
        let loc = Location::new(uri.clone(), s.selection_range);
        out.push((s.name.clone(), parent.to_owned(), s.kind, loc));
        if let Some(children) = s.children {
            flatten(uri, children, &s.name, out);
        }
    }
}

impl Intel {
    /// `Go to symbol in file`: asks for the active file's symbols.
    pub fn document_symbols(&mut self, lsp: &mut Lsp, editors: &Editors) {
        self.symbols.clear();
        self.symbols_gen += 1;
        self.sym_asked = Self::active(editors).and_then(|b| {
            lsp.capabilities(&b.path)?
                .document_symbol_provider
                .as_ref()?;
            let params = json!({"textDocument": {"uri": path_to_uri(&b.path)}});
            Some((
                lsp.request(b, "textDocument/documentSymbol", params)?,
                false,
            ))
        });
    }

    /// Each frame: while `Go to symbol in folder` is open with `query`, asks the server
    /// 150 ms after the last key (§4.28).
    pub fn workspace_symbols(
        &mut self,
        ctx: &egui::Context,
        lsp: &mut Lsp,
        editors: &Editors,
        query: Option<&str>,
    ) {
        let Some(q) = query else {
            self.sym_query = None;
            return;
        };
        let now = ctx.input(|i| i.time);
        if self.sym_query.as_ref().is_none_or(|(last, _, _)| last != q) {
            self.sym_query = Some((q.to_owned(), now, false));
        }
        let Some((_, at, asked)) = &mut self.sym_query else {
            return;
        };
        if *asked {
            return;
        }
        let wait = 0.15 - (now - *at);
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        *asked = true;
        if let Some((old, _)) = self.sym_asked.take() {
            lsp.cancel(&old);
        }
        self.sym_asked = Self::active(editors).and_then(|b| {
            lsp.capabilities(&b.path)?
                .workspace_symbol_provider
                .as_ref()?;
            Some((
                lsp.request(b, "workspace/symbol", json!({"query": q}))?,
                true,
            ))
        });
    }

    /// F2: the rename field over the word at the caret (§4.28).
    pub fn start_rename(
        &mut self,
        ctx: &egui::Context,
        lsp: &mut Lsp,
        editors: &Editors,
    ) -> Option<IntelEvent> {
        let b = Self::active(editors)?;
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.rename_provider.as_ref())
            .is_none()
        {
            return Some(IntelEvent::Status(
                "The language server can't rename.".into(),
                true,
            ));
        }
        let caret = b.text.selections().primary().head;
        let Some((s, e)) = word_at(&b.text, caret) else {
            return Some(IntelEvent::Status(
                "Put the caret on a name to rename it.".into(),
                false,
            ));
        };
        let caret_rect = b.view.caret_screen?;
        let rope = b.text.rope();
        // Over the word: back from the caret by the width of the word's chars before it.
        let before = rope.slice(s..caret).to_string();
        let w = ctx.fonts_mut(|f| {
            f.layout_no_wrap(before, theme::mono(theme::code_size()), Color32::WHITE)
                .size()
                .x
        });
        self.close_all();
        self.rename = Some(RenameField {
            path: b.path.clone(),
            at: s,
            old: rope.slice(s..e).to_string(),
            text: rope.slice(s..e).to_string(),
            pos: pos2(caret_rect.left() - w - 5.0, caret_rect.top() - 3.0),
            fresh: true,
        });
        None
    }

    /// `Format document` through the file's language server (ADR 0021 decision 3), for a
    /// file with no formatter of its own. `false` when no ready server formats it. The edits
    /// come out of [`Intel::frame`] with the answer.
    pub fn format(&mut self, lsp: &mut Lsp, editors: &Editors) -> bool {
        let Some(b) = Self::active(editors) else {
            return false;
        };
        if !Self::formats(lsp, &b.path) {
            return false;
        }
        // The file's own indentation, so a server with no style file keeps it.
        let rope = b.text.rope();
        let unit = crate::editing::indent_unit(rope);
        let last = rope.len_chars().checked_sub(1).map(|i| rope.char(i));
        let params = json!({
            "textDocument": {"uri": path_to_uri(&b.path)},
            "options": {
                "tabSize": if unit == "\t" { 4 } else { unit.len() },
                "insertSpaces": unit != "\t",
                // Kept: the HTML, CSS and JSON servers drop a final line break without it.
                "insertFinalNewline": matches!(last, Some('\n' | '\r')),
            },
        });
        self.format_asked = lsp
            .request(b, "textDocument/formatting", params)
            .map(|id| (id, b.path.clone(), b.text.revision()));
        self.format_asked.is_some()
    }

    /// `path`'s ready language server offers formatting: [`Intel::format`] would ask it.
    pub fn formats(lsp: &Lsp, path: &Path) -> bool {
        lsp.capabilities(path)
            .and_then(|c| c.document_formatting_provider.as_ref())
            .is_some_and(|p| !matches!(p, OneOf::Left(false)))
    }

    /// The server's formatting of `path` is asked and not answered yet.
    pub fn format_waiting(&self, path: &Path) -> bool {
        self.format_asked
            .as_ref()
            .is_some_and(|(_, p, _)| p == path)
    }

    /// The asked formatting is no longer wanted (format on save stopped waiting for it). Its
    /// server, for the status bar, when one was asked.
    pub fn cancel_format(&mut self, lsp: &mut Lsp) -> Option<String> {
        let (id, _, _) = self.format_asked.take()?;
        lsp.cancel(&id);
        let names = lsp.names();
        let label = names.into_iter().find(|(name, _)| name == id.server());
        Some(label.map_or_else(|| id.server().to_owned(), |(_, l)| l))
    }

    /// Ctrl+.: asks for the code actions at the caret; the menu opens with the answer.
    pub fn code_actions(&mut self, lsp: &mut Lsp, editors: &Editors) -> Option<IntelEvent> {
        let b = Self::active(editors)?;
        if lsp
            .capabilities(&b.path)
            .and_then(|c| c.code_action_provider.as_ref())
            .is_none()
        {
            return Some(IntelEvent::Status(
                "The language server has no code actions.".into(),
                false,
            ));
        }
        let params = action_params(lsp, b, 1);
        self.actions_asked = lsp.request(b, "textDocument/codeAction", params);
        None
    }

    /// Runs a picked code action: its edit goes out as an event, its command after it. An
    /// action with neither is resolved first (`codeAction/resolve`, as luau-lsp's Extract
    /// actions need).
    fn run_action(&mut self, lsp: &mut Lsp, editors: &Editors, item: CodeActionOrCommand) {
        let a = match item {
            CodeActionOrCommand::Command(c) => return self.execute(lsp, editors, c),
            CodeActionOrCommand::CodeAction(a) => a,
        };
        let resolvable = |lsp: &Lsp, b: &Buffer| {
            matches!(
                lsp.capabilities(&b.path)?.code_action_provider.as_ref()?,
                lsp_types::CodeActionProviderCapability::Options(o) if o.resolve_provider == Some(true)
            )
            .then_some(())
        };
        if a.edit.is_none() && a.command.is_none() && !self.resolving {
            if let Some(b) = Self::active(editors)
                && resolvable(lsp, b).is_some()
                && let Ok(params) = serde_json::to_value(&a)
            {
                self.resolve_asked = lsp.request(b, "codeAction/resolve", params);
            }
            if self.resolve_asked.is_none() {
                self.pending.push(IntelEvent::Status(
                    format!("{} can't be applied: the server sent no edit.", a.title),
                    true,
                ));
            }
            return;
        }
        let title = a.title;
        match (a.edit.map(workspace_edits), a.command) {
            (Some(files), then) if !files.is_empty() => {
                let f = plural(files.len(), "file", "files");
                self.pending.push(IntelEvent::Edit {
                    confirm: format!("{title}: change {f}?"),
                    done: String::new(),
                    files,
                    then,
                });
            }
            (_, Some(c)) => self.execute(lsp, editors, c),
            (_, None) => self.pending.push(IntelEvent::Status(
                format!("{title}: nothing to change."),
                false,
            )),
        }
    }

    /// `workspace/executeCommand` for a command the server itself offered in a code action
    /// (ADR 0012 decision 8).
    pub fn execute(&mut self, lsp: &mut Lsp, editors: &Editors, c: lsp_types::Command) {
        if let Some(b) = Self::active(editors) {
            let params =
                json!({"command": c.command, "arguments": c.arguments.unwrap_or_default()});
            let _ = lsp.request(b, "workspace/executeCommand", params);
        }
    }

    fn active(editors: &Editors) -> Option<&Buffer> {
        editors.bufs.get(editors.active?)
    }

    /// Closes an open completion list, signature card, rename field or code actions menu,
    /// with any hover card. Returns whether one was open: Go back closes it first (§7).
    pub fn close_popup(&mut self) -> bool {
        let open = self
            .completion
            .as_ref()
            .is_some_and(|c| !c.shown.is_empty())
            || self.sig.is_some()
            || self.rename.is_some()
            || self.actions.is_some();
        if open {
            self.close_all();
        }
        open
    }

    fn close_all(&mut self) {
        self.completion = None;
        self.asked = None;
        self.sig = None;
        self.sig_asked = None;
        self.hover = None;
        self.hover_asked = None;
        self.rename = None;
        self.actions = None;
        self.actions_asked = None;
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

    /// The snippets of the installed extensions, by file ending (`ext::snippets`). They
    /// join the language server's completions, and are the whole list for a file without one.
    pub fn set_snippets(&mut self, by_ending: HashMap<String, Vec<crate::ext::Snippet>>) {
        let item = |s: crate::ext::Snippet| CompletionItem {
            // After the server's items of the same score.
            sort_text: Some(format!("~{}", s.prefix)),
            label: s.prefix,
            kind: Some(CompletionItemKind::SNIPPET),
            detail: Some(s.name),
            documentation: Some(s.description)
                .filter(|d| !d.is_empty())
                .map(lsp_types::Documentation::String),
            insert_text: Some(s.body),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            data: Some(json!(OWN_SNIPPET)),
            ..Default::default()
        };
        self.snippets = by_ending
            .into_iter()
            .map(|(ending, list)| (ending, list.into_iter().map(item).collect()))
            .collect();
    }

    fn snippets_for(&self, path: &Path) -> &[CompletionItem] {
        let ending = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        ending
            .and_then(|e| self.snippets.get(&e))
            .map_or(&[], Vec::as_slice)
    }

    /// `[editor] word_completion` (§4.28).
    pub fn set_word_completion(&mut self, on: bool) {
        self.words_off = !on;
    }

    /// Opens the list for a file whose language has no server running (or one that doesn't
    /// complete): the extension snippets, after the file's words and keywords when `words`.
    /// The word being completed starts at `start`; `invoked` is Ctrl+Space.
    fn open_local(
        &mut self,
        editors: &Editors,
        b: &Buffer,
        start: usize,
        words: bool,
        invoked: bool,
    ) {
        let caret = b.text.selections().primary().head;
        let typed = b.text.rope().slice(start.min(caret)..caret).to_string();
        let mut items = if words {
            self.word_items(editors, b)
        } else {
            Vec::new()
        };
        items.extend(self.snippets_for(&b.path).iter().cloned());
        let mut c = Completion {
            path: b.path.clone(),
            start,
            items,
            shown: Vec::new(),
            selected: 0,
            incomplete: false,
            docs: None,
            local: true,
            words,
            invoked,
        };
        c.filter(&typed);
        self.completion = (!c.shown.is_empty()).then_some(c);
    }

    /// Word completion's items (§4.28): the words of `b` nearest the caret first, then those
    /// of the other open files of its language, then its language's keywords, then its
    /// common built-in names (`keywords::builtins_of_file`). A word that is also a keyword or
    /// a built-in is shown as one.
    fn word_items(&mut self, editors: &Editors, b: &Buffer) -> Vec<CompletionItem> {
        let rope = b.text.rope();
        let caret = b.text.selections().primary().head.min(rope.len_chars());
        let line = rope.char_to_line(caret);
        let col = caret - rope.line_to_char(line);
        let mut seen = WordSet::default();
        let mut words = Vec::new();
        words_of(
            lines_around(rope, line),
            Some((line, col)),
            &mut seen,
            &mut words,
        );
        // Other files' words: read again only when they changed.
        self.word_index
            .retain(|p, _| editors.bufs.iter().any(|o| o.path == *p));
        for o in &editors.bufs {
            let len = o.text.rope().len_bytes();
            if words.len() >= WORD_CAP
                || o.path == b.path
                || len > WORD_BYTES
                || !same_language(&o.path, &b.path)
            {
                continue;
            }
            // A file closed and opened again is a new document: its revision starts again.
            let key = (o.text.id(), o.text.revision());
            let index = self.word_index.entry(o.path.clone()).or_default();
            if (index.0, index.1) != key {
                let (mut own_seen, mut own) = (WordSet::default(), Vec::new());
                let lines = o.text.rope().lines().take(WORD_LINES).enumerate();
                words_of(lines, None, &mut own_seen, &mut own);
                *index = (key.0, key.1, own);
            }
            for w in &index.2 {
                if words.len() >= WORD_CAP {
                    break;
                }
                if seen.insert(w.clone()) {
                    words.push(w.clone());
                }
            }
        }
        let keywords = crate::keywords::of_file(&b.path);
        let builtins = crate::keywords::builtins_of_file(&b.path);
        let kind_of = |w: &str| {
            use crate::keywords::Builtin;
            if keywords.contains(&w) {
                return CompletionItemKind::KEYWORD;
            }
            match builtins.iter().find(|(n, _)| *n == w).map(|(_, k)| *k) {
                Some(Builtin::Function) => CompletionItemKind::FUNCTION,
                Some(Builtin::Type) => CompletionItemKind::CLASS,
                Some(Builtin::Module) => CompletionItemKind::MODULE,
                Some(Builtin::Value) => CompletionItemKind::VARIABLE,
                None => CompletionItemKind::TEXT,
            }
        };
        let mut items: Vec<CompletionItem> = words
            .into_iter()
            .enumerate()
            .map(|(i, w)| CompletionItem {
                kind: Some(kind_of(&w)),
                sort_text: Some(format!("0{i:05}")),
                label: w,
                ..Default::default()
            })
            .collect();
        let after = keywords
            .iter()
            .map(|k| (*k, '1'))
            .chain(builtins.iter().map(|(n, _)| (*n, '2')));
        for (name, rank) in after {
            if seen.insert(name.to_owned()) {
                items.push(CompletionItem {
                    label: name.to_owned(),
                    kind: Some(kind_of(name)),
                    sort_text: Some(format!("{rank}{name}")),
                    ..Default::default()
                });
            }
        }
        items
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
            let caret = b.text.selections().primary().head;
            self.open_local(
                editors,
                b,
                word_start(&b.text, caret),
                !self.words_off,
                true,
            );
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
        let Some(word) = word_at(&b.text, at) else {
            return;
        };
        let server = lsp
            .capabilities(&b.path)
            .and_then(|c| c.hover_provider.as_ref())
            .is_some();
        if server
            && let Some(id) =
                lsp.request(b, "textDocument/hover", doc_position(&b.path, &b.text, at))
        {
            self.hover_asked = Some((id, b.path.clone(), word, pos));
            return;
        }
        // No server to ask: AtomaCode's own note, when the word is a keyword.
        self.hover = keyword_md(b, word).map(|md| HoverCard {
            path: b.path.clone(),
            word,
            pos,
            md: Markdown::new(&md),
            rect: None,
        });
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
        if let Some(a) = &mut self.actions {
            let (up, down, accept, esc) = ctx.input_mut(|i| {
                (
                    take_bare_key(i, Key::ArrowUp),
                    take_bare_key(i, Key::ArrowDown),
                    take_bare_key(i, Key::Enter) || take_bare_key(i, Key::Tab),
                    take_bare_key(i, Key::Escape),
                )
            });
            let n = a.items.len();
            if up {
                a.selected = (a.selected + n - 1) % n;
            }
            if down {
                a.selected = (a.selected + 1) % n;
            }
            if accept {
                let item = a.items.swap_remove(a.selected);
                self.actions = None;
                self.run_action(lsp, editors, item);
            } else if esc {
                self.actions = None;
            }
            return up || down || accept || esc;
        }
        if let Some(c) = &mut self.completion
            && !c.shown.is_empty()
        {
            // A word list's row that is the word already typed: Enter is left to the code view
            // (a new line, which closes the list), as it would be with no list (§4.28).
            let typed_word = c.words
                && c.shown.get(c.selected).is_some_and(|&i| {
                    let it = &c.items[i];
                    let b = editors.active.and_then(|a| editors.bufs.get(a));
                    it.kind != Some(CompletionItemKind::SNIPPET)
                        && b.is_some_and(|b| {
                            let caret = b.text.selections().primary().head;
                            let rope = b.text.rope();
                            b.path == c.path
                                && c.start <= caret
                                && caret <= rope.len_chars()
                                && rope.slice(c.start..caret) == it.label.as_str()
                        })
                });
            let (up, down, accept, esc) = ctx.input_mut(|i| {
                (
                    take_bare_key(i, Key::ArrowUp),
                    take_bare_key(i, Key::ArrowDown),
                    (!typed_word && take_bare_key(i, Key::Enter)) || take_bare_key(i, Key::Tab),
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
        let len_before = doc.rope().len_chars();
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
        let (text, stops) = if item.insert_text_format == Some(InsertTextFormat::SNIPPET) {
            // An extension's snippet is written from column 0: its later lines take the
            // indentation of the line it lands on. A server's snippet is inserted as it is.
            let own = item.data.as_ref().and_then(|d| d.as_str()) == Some(OWN_SNIPPET);
            let line = doc
                .rope()
                .line(doc.rope().char_to_line(start.min(len_before)));
            let indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            if own && !indent.is_empty() {
                snippet(&new_text.replace('\n', &format!("\n{indent}")))
            } else {
                snippet(&new_text)
            }
        } else {
            let n = new_text.chars().count();
            (new_text, vec![vec![n..n]])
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
        // The first stop is selected; with more than one, Tab goes on through them (§4.28).
        let base = (start as isize + shift) as usize;
        b.view.snippet = crate::editing::Stops::start(doc, base, stops);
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
        let mut out = std::mem::take(&mut self.pending);
        let Some(b) = Self::active(editors) else {
            self.close_all();
            self.seen = None;
            self.bulb = None;
            return out;
        };
        let (path, rev, caret) = (
            b.path.clone(),
            b.text.revision(),
            b.text.selections().primary().head,
        );
        let prev = self.seen.replace((path.clone(), rev, caret));
        let now = ctx.input(|i| i.time);
        if prev.as_ref() != Some(&(path.clone(), rev, caret)) {
            // The bulb belongs to a caret at rest.
            self.rest = (now, false);
            self.bulb = None;
            self.bulb_asked = None;
            self.actions = None;
        }
        match &prev {
            Some((p, _, _)) if *p != path => self.close_all(),
            Some((_, r, _)) if *r != rev => self.typed(lsp, editors, b, *r),
            Some((_, _, c)) if *c != caret => {
                // The caret moved without an edit.
                if self.completion.as_ref().is_some_and(|c| caret < c.start) {
                    self.completion = None;
                }
                self.sig = None;
            }
            _ => {}
        }
        // The light bulb: asked once the caret has rested 300 ms (§4.28).
        if !self.rest.1
            && lsp
                .capabilities(&path)
                .and_then(|c| c.code_action_provider.as_ref())
                .is_some()
        {
            let wait = 0.3 - (now - self.rest.0);
            if wait > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            } else {
                self.rest.1 = true;
                let line = b.text.rope().char_to_line(caret);
                let params = action_params(lsp, b, 2);
                self.bulb_asked = lsp
                    .request(b, "textDocument/codeAction", params)
                    .map(|id| (id, path.clone(), line));
            }
        }
        // Folding ranges, once the text has rested 300 ms since it last changed.
        if now - self.rest.0 >= 0.3
            && self.fold_asked.is_none()
            && self.fold_for.as_ref() != Some(&(path.clone(), rev))
            && lsp
                .capabilities(&path)
                .and_then(|c| c.folding_range_provider.as_ref())
                .is_some()
        {
            self.fold_for = Some((path.clone(), rev));
            let params = json!({"textDocument": {"uri": path_to_uri(&path)}});
            self.fold_asked = lsp
                .request(b, "textDocument/foldingRange", params)
                .map(|id| (id, path.clone()));
        }
        if let Some((id, p)) = self.fold_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.fold_asked = None;
            let ranges: Option<Vec<(usize, usize)>> = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<Vec<FoldingRange>>>(v).ok())
                .flatten()
                .map(|rs| {
                    rs.into_iter()
                        .map(|r| (r.start_line as usize, r.end_line as usize))
                        .filter(|(a, b)| b > a)
                        .collect()
                });
            if let Some(b) = editors.bufs.iter_mut().find(|b| b.path == p) {
                b.view.fold_ranges = ranges;
            }
        }
        // Semantic tokens (M12), the same way: once the text has rested 300 ms.
        if let Some(b) = Self::active(editors) {
            let path = b.path.clone();
            let rev = b.text.revision();
            if now - self.rest.0 >= 0.3
                && self.sem_asked.is_none()
                && self.sem_for.as_ref() != Some(&(path.clone(), rev))
                && let Some(legend) = lsp
                    .capabilities(&path)
                    .and_then(|c| c.semantic_tokens_provider.as_ref())
                    .and_then(semantic_legend)
            {
                self.sem_for = Some((path.clone(), rev));
                let params = json!({"textDocument": {"uri": path_to_uri(&path)}});
                self.sem_asked = lsp
                    .request(b, "textDocument/semanticTokens/full", params)
                    .map(|id| (id, path, legend));
            }
        }
        if let Some((id, p, legend)) = self.sem_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.sem_asked = None;
            let data = answer
                .ok()
                .and_then(|v| {
                    serde_json::from_value::<Option<lsp_types::SemanticTokensResult>>(v).ok()
                })
                .flatten()
                .map(|r| match r {
                    lsp_types::SemanticTokensResult::Tokens(t) => t.data,
                    lsp_types::SemanticTokensResult::Partial(p) => p.data,
                });
            if let (Some(data), Some(b)) = (data, editors.bufs.iter_mut().find(|b| b.path == p)) {
                b.view.semantic = Some(Arc::new(decode_semantic(&b.text, &data, &legend)));
            }
        }
        self.answers(lsp, editors, &mut out);
        let b = match Self::active(editors) {
            Some(b) => b,
            None => return out,
        };
        self.hover_timer(ctx, lsp, b);
        self.rename_ui(ctx, lsp, editors);
        if let Some(r) = Self::active(editors).and_then(|b| b.view.caret_screen)
            && let Some(click) = self.actions_ui(ctx, r)
            && let Some(a) = self.actions.take()
            && let Some(item) = a.items.into_iter().nth(click)
        {
            self.run_action(lsp, editors, item);
            out.append(&mut self.pending);
        }
        let Some(b) = Self::active(editors) else {
            return out;
        };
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
    fn typed(&mut self, lsp: &mut Lsp, editors: &Editors, b: &Buffer, before: u64) {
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
        // Word completion (§4.28): only with no server completing this file, and not by itself
        // inside a string or a comment.
        let words_on = !self.words_off && !has_completion;
        let in_text = |at: usize| {
            use crate::luau::Tok;
            matches!(b.view.tok_at(doc.rope(), at), Some(Tok::Str | Tok::Comment))
        };
        let typed_len = typed.chars().count();
        // Completion: decided first, then done.
        enum Next {
            Close,
            CloseAndAsk(char),
            Refilter,
            AskAgain(usize),
            Open(usize, Option<char>),
            /// No server to ask: the extension snippets, and the file's words when `true`.
            OpenLocal(usize, bool),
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
            // A server that started since replaces the list made without one.
            (Some(c), Some(_)) if c.local && has_completion => Next::Open(c.start, None),
            // A list of snippets alone takes the words in once the word is long enough.
            (Some(c), Some(_))
                if c.local
                    && !c.words
                    && words_on
                    && caret - c.start >= WORD_MIN
                    && !in_text(c.start) =>
            {
                Next::OpenLocal(c.start, true)
            }
            (Some(c), _) if c.incomplete => Next::AskAgain(c.start),
            (Some(_), _) => Next::Refilter,
            (None, Some(ch)) if has_completion && is_trigger(ch, &triggers) && ch != '\n' => {
                Next::Open(caret, Some(ch))
            }
            (None, Some(ch)) if is_word(ch) => {
                let start = word_start(doc, caret);
                let n = caret - start;
                // A word, not a number.
                if n == 0 || doc.rope().char(start).is_ascii_digit() {
                    Next::Nothing
                } else if has_completion {
                    // The first char of a word.
                    if n == 1 {
                        Next::Open(start, None)
                    } else {
                        Next::Nothing
                    }
                } else if words_on
                    && n >= WORD_MIN
                    && n.saturating_sub(typed_len) < WORD_MIN
                    && !in_text(start)
                {
                    Next::OpenLocal(start, true)
                } else if n == 1 && !self.snippets_for(&b.path).is_empty() {
                    Next::OpenLocal(start, false)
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
            Next::OpenLocal(start, words) => self.open_local(editors, b, start, words, false),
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
            let (mut items, incomplete) = match parsed {
                Some(CompletionResponse::Array(a)) => (a, false),
                Some(CompletionResponse::List(l)) => (l.items, l.is_incomplete),
                None => (Vec::new(), false),
            };
            items.extend(self.snippets_for(&path).iter().cloned());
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
                    local: false,
                    words: false,
                    invoked: false,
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
        if let Some((id, old, new)) = self.rename_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.rename_asked = None;
            match answer {
                Err(m) => out.push(IntelEvent::Status(
                    format!("Couldn't rename {old}: {m}"),
                    true,
                )),
                Ok(v) => {
                    let files = serde_json::from_value::<Option<WorkspaceEdit>>(v)
                        .ok()
                        .flatten()
                        .map(workspace_edits)
                        .unwrap_or_default();
                    if files.is_empty() {
                        out.push(IntelEvent::Status(
                            format!("Nothing to rename for {old}."),
                            false,
                        ));
                    } else {
                        let f = plural(files.len(), "file", "files");
                        out.push(IntelEvent::Edit {
                            confirm: format!("Rename {old} to {new} in {f}?"),
                            done: format!("Renamed {old} to {new} in {f}"),
                            files,
                            then: None,
                        });
                    }
                }
            }
        }
        if let Some((id, path, rev)) = self.format_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.format_asked = None;
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let now = editors
                .bufs
                .iter()
                .find(|b| b.path == path)
                .map(|b| b.text.revision());
            match answer {
                Err(m) => out.push(IntelEvent::Status(
                    format!("Couldn't format {name}: {m}"),
                    true,
                )),
                // The edits are for the text that was sent: on other text they would land in
                // the wrong places.
                Ok(_) if now != Some(rev) => out.push(IntelEvent::Status(
                    format!("{name} changed while it was being formatted. Format it again."),
                    false,
                )),
                Ok(v) => {
                    let edits = serde_json::from_value::<Option<Vec<lsp_types::TextEdit>>>(v)
                        .ok()
                        .flatten()
                        .unwrap_or_default();
                    if !edits.is_empty() {
                        out.push(IntelEvent::Edit {
                            confirm: String::new(),
                            done: String::new(),
                            files: vec![FileEdits { path, edits }],
                            then: None,
                        });
                    }
                }
            }
        }
        if let Some(id) = self.actions_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.actions_asked = None;
            let mut items = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<CodeActionResponse>>(v).ok())
                .flatten()
                .unwrap_or_default();
            // Preferred ones first, each group in the server's order.
            items.sort_by_key(|i| {
                !matches!(i, CodeActionOrCommand::CodeAction(a) if a.is_preferred == Some(true))
            });
            if items.is_empty() {
                out.push(IntelEvent::Status("No code actions here.".into(), false));
            } else {
                self.actions = Some(Actions { items, selected: 0 });
            }
        }
        if let Some(id) = self.resolve_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.resolve_asked = None;
            match answer.map(serde_json::from_value::<lsp_types::CodeAction>) {
                Ok(Ok(a)) => {
                    self.resolving = true;
                    self.run_action(lsp, editors, CodeActionOrCommand::CodeAction(a));
                    self.resolving = false;
                    out.append(&mut self.pending);
                }
                Ok(Err(e)) => out.push(IntelEvent::Status(
                    format!("The server's code action couldn't be read: {e}"),
                    true,
                )),
                Err(m) => out.push(IntelEvent::Status(
                    format!("Couldn't apply the code action: {m}"),
                    true,
                )),
            }
        }
        if let Some((id, path, line)) = self.bulb_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.bulb_asked = None;
            // Quick fixes only: luau-lsp offers Sort requires and Extract on every line.
            let fix = |i: &CodeActionOrCommand| {
                matches!(i, CodeActionOrCommand::CodeAction(a)
                    if a.is_preferred == Some(true)
                        || a.kind.as_ref().is_some_and(|k| k.as_str().starts_with("quickfix")))
            };
            let any = answer
                .ok()
                .and_then(|v| serde_json::from_value::<Option<CodeActionResponse>>(v).ok())
                .flatten()
                .is_some_and(|items| items.iter().any(fix));
            self.bulb = any.then_some((path, line));
        }
        if let Some((id, folder)) = self.sym_asked.clone()
            && let Some(answer) = lsp.answer(&id)
        {
            self.sym_asked = None;
            let v = answer.unwrap_or(Value::Null);
            let mut found = Vec::new();
            let flat = |found: &mut Vec<_>, list: Vec<SymbolInformation>| {
                found.extend(list.into_iter().map(|s| {
                    (
                        s.name,
                        s.container_name.unwrap_or_default(),
                        s.kind,
                        s.location,
                    )
                }))
            };
            if folder {
                match serde_json::from_value::<Option<WorkspaceSymbolResponse>>(v)
                    .ok()
                    .flatten()
                {
                    Some(WorkspaceSymbolResponse::Flat(list)) => flat(&mut found, list),
                    Some(WorkspaceSymbolResponse::Nested(list)) => {
                        // shortcut: a WorkspaceSymbol without a range (it needs
                        // `workspaceSymbol/resolve`) is left out; resolve it if a server sends them.
                        found.extend(list.into_iter().filter_map(|s| match s.location {
                            OneOf::Left(loc) => {
                                Some((s.name, s.container_name.unwrap_or_default(), s.kind, loc))
                            }
                            OneOf::Right(_) => None,
                        }))
                    }
                    None => {}
                }
            } else if let Some(b) = Self::active(editors) {
                match serde_json::from_value::<Option<DocumentSymbolResponse>>(v)
                    .ok()
                    .flatten()
                {
                    Some(DocumentSymbolResponse::Flat(list)) => flat(&mut found, list),
                    Some(DocumentSymbolResponse::Nested(list)) => {
                        if let Ok(uri) = path_to_uri(&b.path).parse() {
                            flatten(&uri, list, "", &mut found);
                        }
                    }
                    None => {}
                }
            }
            self.symbols = symbol_rows(editors, found, folder);
            self.symbols_gen += 1;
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
            let said = hover.as_ref().map(hover_markdown).unwrap_or_default();
            if !said.trim().is_empty() {
                text.push_str(&said);
            } else if let Some(b) = Self::active(editors).filter(|b| b.path == path)
                && let Some(md) = keyword_md(b, word)
            {
                // A server says nothing on keywords [measured with pyright]: AtomaCode's note.
                text.push_str(&md);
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
                        if since.is_infinite() {
                            // Already asked during this rest.
                        } else if waited >= HOVER_DELAY {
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
                                    p.rect_filled(r, 0.0, theme::BG_PILL());
                                    resp.scroll_to_me(None);
                                }
                                crate::icons::paint(
                                    p,
                                    pos2(r.left() + 11.0, r.center().y),
                                    kind_icon(item.kind),
                                    kind_colour(item.kind),
                                );
                                p.text(
                                    pos2(r.left() + 22.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    &item.label,
                                    theme::mono(theme::BODY),
                                    theme::TEXT_PRIMARY(),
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
                                        theme::TEXT_MUTED(),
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
        let normal = TextFormat::simple(font.clone(), theme::TEXT_SECONDARY());
        match range {
            Some(r) if r.end <= sig.label.len() => {
                job.append(&sig.label[..r.start], 0.0, normal.clone());
                job.append(
                    &sig.label[r.clone()],
                    0.0,
                    TextFormat::simple(theme::semibold(theme::BODY), theme::TEXT_PRIMARY()),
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
                TextFormat::simple(theme::ui_font(theme::SMALL), theme::TEXT_MUTED()),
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
                    ui.painter().galley(r.min, g, theme::TEXT_SECONDARY());
                });
            });
    }

    /// The rename field (§4.28): Enter asks the server, Esc or a click elsewhere cancels.
    fn rename_ui(&mut self, ctx: &egui::Context, lsp: &mut Lsp, editors: &mut Editors) {
        let Some(r) = &mut self.rename else { return };
        let id = Id::unique("rename-field");
        let enter = ctx.input(|i| i.key_pressed(Key::Enter));
        let mut end = None;
        Area::new(id.with("area"))
            .order(Order::Foreground)
            .fixed_pos(r.pos)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(theme::BG_CODE())
                    .stroke(Stroke::new(1.0, theme::ACCENT()))
                    .corner_radius(0)
                    .inner_margin(Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut r.text)
                                .id(id)
                                .font(theme::mono(theme::code_size()))
                                .text_color(theme::TEXT_PRIMARY())
                                .frame(egui::Frame::NONE)
                                .desired_width(240.0),
                        );
                        crate::paint::name_input(&resp, "New name");
                        // shortcut: the caret goes after the word, not the word selected as
                        // §4.28 asks: egui 0.37 collapsed a preset selection here (tested).
                        if std::mem::take(&mut r.fresh) {
                            resp.request_focus();
                        } else if resp.lost_focus() {
                            end = Some(enter);
                        }
                    });
            });
        let Some(submit) = end else { return };
        let Some(r) = self.rename.take() else { return };
        editors.focus_code();
        let new = r.text.trim();
        if !submit || new.is_empty() || new == r.old {
            return;
        }
        if let Some(b) = editors.bufs.iter().find(|b| b.path == r.path) {
            let mut params = doc_position(&b.path, &b.text, r.at);
            params["newName"] = json!(new);
            self.rename_asked = lsp
                .request(b, "textDocument/rename", params)
                .map(|id| (id, r.old.clone(), new.to_owned()));
        }
    }

    /// The code-action menu below the caret, in the completion popup's frame (§4.28).
    /// Returns the row clicked.
    fn actions_ui(&mut self, ctx: &egui::Context, caret: Rect) -> Option<usize> {
        let a = self.actions.as_ref()?;
        let mut clicked = None;
        Area::new(Id::unique("code-actions"))
            .order(Order::Foreground)
            .fixed_pos(caret.left_bottom() + vec2(0.0, 4.0))
            .show(ctx, |ui| {
                card_frame().inner_margin(Margin::same(4)).show(ui, |ui| {
                    for (row, item) in a.items.iter().enumerate() {
                        let (title, preferred) = match item {
                            CodeActionOrCommand::Command(c) => (&c.title, false),
                            CodeActionOrCommand::CodeAction(c) => {
                                (&c.title, c.is_preferred == Some(true))
                            }
                        };
                        let (r, resp) = ui.allocate_exact_size(vec2(352.0, ROW_H), Sense::click());
                        let p = ui.painter();
                        if row == a.selected {
                            p.rect_filled(r, 0.0, theme::BG_PILL());
                        }
                        if preferred {
                            p.circle_filled(
                                pos2(r.left() + 11.0, r.center().y),
                                3.0,
                                theme::ACCENT(),
                            );
                        }
                        p.text(
                            pos2(r.left() + 22.0, r.center().y),
                            Align2::LEFT_CENTER,
                            title,
                            theme::ui_font(theme::BODY),
                            theme::TEXT_PRIMARY(),
                        );
                        if resp.clicked() {
                            clicked = Some(row);
                        }
                    }
                });
            });
        clicked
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
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
        .corner_radius(0)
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
        theme::TEXT_MUTED(),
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
    use crate::buffer::{Selection, Selections};

    #[test]
    fn snippets_give_their_text_and_stops() {
        // The text, and where the snippet ends: `$0`, else the end of the text.
        let plain = |s: &str| {
            let (text, stops) = snippet(s);
            (text, stops.last().unwrap()[0].start)
        };
        assert_eq!(
            plain("GetService(${1:className})$0"),
            ("GetService(className)".into(), 21)
        );
        assert_eq!(plain("print($1)"), ("print()".into(), 7));
        assert_eq!(
            plain("for ${1:i} = ${2:1}, ${3:10} do\n\t$0\nend"),
            ("for i = 1, 10 do\n\t\nend".into(), 18)
        );
        assert_eq!(plain("${1|a,b|}x"), ("ax".into(), 2));
        assert_eq!(plain(r"cost \$5"), ("cost $5".into(), 7));
        assert_eq!(plain("${1:outer ${2:inner}}"), ("outer inner".into(), 11));
        assert_eq!(plain("plain"), ("plain".into(), 5));
        assert_eq!(plain("${TM_FILENAME} $1"), (" ".into(), 1), "no variables");
        // The stops, in Tab order whatever their order in the text.
        assert_eq!(
            snippet("for ${2:i} = ${1:1}, ${3:10} do\n\t$0\nend").1,
            vec![vec![8..9], vec![4..5], vec![11..13], vec![18..18]]
        );
        assert_eq!(
            snippet("${1:outer ${2:inner}}").1,
            vec![vec![0..11], vec![6..11], vec![11..11]]
        );
        // A number used again is one stop; its bare repeats take the named one's text.
        assert_eq!(
            snippet("$1 = ${1:é} + $1$0"),
            ("é = é + é".into(), vec![vec![0..1, 4..5, 8..9], vec![9..9]])
        );
        assert_eq!(snippet("$1, $1").1, vec![vec![0..0, 2..2], vec![2..2]]);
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
            local: false,
            words: false,
            invoked: false,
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
        // The snippet's first placeholder, `a`, is selected (§4.28).
        assert_eq!(e.bufs[0].text.selections().primary().range(), 25..26);
        // One undo takes the whole insertion away, back to what was typed.
        let _ = e.bufs[0].text.undo();
        assert_eq!(e.bufs[0].text.text(), "local Util = {}\nUtil.ad");
    }

    /// Extension snippets (ADR 0020 decision 9): the whole list for a file with no server,
    /// and joined to a server's answer.
    #[test]
    fn extension_snippets_complete_with_and_without_a_server() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-snippets");
        let snippet = |prefix: &str, body: &str| crate::ext::Snippet {
            prefix: prefix.into(),
            name: "From an extension".into(),
            body: body.into(),
            description: "What it is for".into(),
        };
        let mut intel = Intel::default();
        intel.set_snippets(HashMap::from([
            (
                "toy".to_owned(),
                vec![snippet("each", "for ${1:x} in ${2:list} {\n\t$0\n}")],
            ),
            ("luau".to_owned(), vec![snippet("addall", "-- $0")]),
        ]));
        // The fake server serves `.luau` only: a `.toy` file has no server.
        let (mut e, _) = open(&root, "a.toy", "fn main {\n    \n}\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(14)));
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        // A letter no snippet starts with opens nothing.
        e.bufs[0].text.insert("z", 0.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        assert!(intel.completion.is_none());
        let _ = e.bufs[0].text.undo();
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        // The first letter of a word opens the list; more letters filter it.
        e.bufs[0].text.insert("e", 1.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        let c = intel.completion.as_ref().expect("the snippet list");
        assert_eq!(c.items[c.shown[0]].label, "each");
        e.bufs[0].text.insert("a", 2.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        intel.accept(&mut e, &mut lsp);
        // Its placeholders become their text, its later lines take the line's indentation,
        // and its first stop is selected.
        assert_eq!(
            e.bufs[0].text.text(),
            "fn main {\n    for x in list {\n    \t\n    }\n}\n"
        );
        let b = &mut e.bufs[0];
        assert_eq!(b.text.selections().primary().range(), 18..19);
        // Tab goes on: `list`, then `$0`, where the snippet is done.
        let stops = b.view.snippet.as_mut().expect("the snippet's stops");
        assert!(stops.step(&mut b.text, false));
        assert_eq!(b.text.selections().primary().range(), 23..27);
        assert!(stops.step(&mut b.text, false) && stops.done());
        assert_eq!(b.text.selections().primary(), Selection::caret(35));

        // A Luau file: the server's two items and the snippet, in one list.
        let luau = root.join("M.luau");
        std::fs::write(&luau, "local Util = {}\n").unwrap();
        e.open(&luau).unwrap();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        let i = e.active.unwrap();
        let end = e.bufs[i].text.rope().len_chars();
        e.bufs[i]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[i].text.insert("Util", 3.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        e.bufs[i].text.insert(".", 4.0);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel
                .completion
                .as_ref()
                .is_some_and(|c| c.items.len() == 3)
        });
        let c = intel.completion.as_ref().unwrap();
        let labels: Vec<&str> = c.shown.iter().map(|&i| c.items[i].label.as_str()).collect();
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[2], "addall", "after the server's items: {labels:?}");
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

    /// Go back after Go to definition (§7, user study item edit-02): F12 goes to another
    /// file through the server, as the app's jump does (a mark, the jump, the frame's end);
    /// the default Go back key, through the keymap, returns to the caret it left, and Go
    /// forward goes there again.
    #[test]
    fn go_back_returns_from_a_definition_in_another_file() {
        use crate::buffer::{Selection, Selections};
        use crate::commands::{Command, Keymap, When, entry};
        let ctx = egui::Context::default();
        let root = temp_folder("intel-back");
        std::fs::write(root.join("Other.luau"), "-- other\nlocal Thing = 1\n").unwrap();
        let text = "local a = require(\"Other.luau\")\nprint(a)\n";
        let (mut e, _) = open(&root, "Main.luau", text);
        let caret = text.find("a)").unwrap();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(caret)));
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        assert!(intel.definition(&mut lsp, &e, None).is_none());
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        let Some(IntelEvent::Jump(path, line, col)) = events.first() else {
            panic!("no jump");
        };
        assert_eq!((*line, *col), (2, 7));
        e.nav_mark();
        e.jump_to(path, *line, *col).unwrap();
        e.nav_settle();
        let name = |e: &Editors| e.active_path().unwrap().file_name().unwrap().to_owned();
        assert_eq!(name(&e), "Other.luau");
        let mut keymap = Keymap::default();
        let press = |k: &egui::KeyboardShortcut| egui::Event::Key {
            key: k.logical_key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: k.modifiers,
        };
        let mut ran = Ok(None);
        let input = egui::RawInput {
            events: vec![press(&entry(Command::NavigateBack).keys[0])],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| ran = keymap.dispatch(ui.ctx(), When::Editor));
        out.textures_delta.clear();
        assert_eq!(ran, Ok(Some(Command::NavigateBack)));
        assert_eq!(e.nav_go(true), (true, None));
        assert_eq!(name(&e), "Main.luau");
        let b = &e.bufs[e.active.unwrap()];
        assert_eq!(
            b.text.selections().primary().head,
            caret,
            "the caret it left"
        );
        assert_eq!(e.nav_go(false), (true, None));
        assert_eq!(name(&e), "Other.luau");
        let b = &e.bufs[e.active.unwrap()];
        assert_eq!(crate::code_view::caret(&b.text), (2, 7));
        lsp.shutdown();
    }

    /// Format document through the server (ADR 0021 decision 3): its edits are one undo
    /// step, and an answer for text that changed since is dropped.
    #[test]
    fn the_server_formats_a_document() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-format");
        let (mut e, _) = open(&root, "F.luau", "local  x = 1\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        // No ready server yet: nothing is asked.
        assert!(!intel.format(&mut lsp, &e));
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        assert!(intel.format(&mut lsp, &e));
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        let IntelEvent::Edit { confirm, files, .. } = events.remove(0) else {
            panic!("not an edit")
        };
        assert!(confirm.is_empty());
        assert!(apply_edits(&mut e, &files).is_empty());
        // The file has no indentation yet, so the options say a tab, 4 wide.
        assert_eq!(e.bufs[0].text.text(), "-- 4 false\nlocal x = 1\n");
        assert!(e.bufs[0].text.undo().is_some());
        assert_eq!(e.bufs[0].text.text(), "local  x = 1\n", "one undo step");
        // An edit made before the answer comes: the answer is for other text.
        assert!(intel.format(&mut lsp, &e));
        e.replace_text(0, "local  x = 1\nlocal y = 2\n");
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        assert!(
            matches!(&events[0], IntelEvent::Status(t, false) if t.starts_with("F.luau changed")),
        );
        assert_eq!(e.bufs[0].text.text(), "local  x = 1\nlocal y = 2\n");
    }

    /// The real HTML, CSS and JSON servers format only with `provideFormatter` (user study
    /// item lang-05). `ATOMACODE_LANGSERVERS_BIN` is the folder holding
    /// vscode-langservers-extracted's programs (`npm install --prefix <dir>
    /// vscode-langservers-extracted` puts them in `<dir>/node_modules/.bin`):
    /// `cargo test -p atomacode real_html_css_json -- --ignored`
    #[test]
    #[ignore]
    fn real_html_css_json_servers_format_with_provide_formatter() {
        let bin = PathBuf::from(std::env::var("ATOMACODE_LANGSERVERS_BIN").unwrap());
        let ctx = egui::Context::default();
        let all = crate::ext::builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        let cases = [
            ("html", "a.html", "<div><p>hi</p></div>\n"),
            ("css", "a.css", "a{color:red}\n"),
            ("json", "a.json", "{\"a\":1}\n"),
        ];
        for (name, file, text) in cases {
            for with_option in [false, true] {
                let p = list.programs.iter().find(|p| p.name == name).unwrap();
                let id = file.rsplit('.').next().unwrap().to_owned();
                let mut spec =
                    crate::lsp::ServerSpec::of_extension(list, p, vec![(id.clone(), id)], true);
                let exe = format!(
                    "{}{}",
                    spec.command,
                    if cfg!(windows) { ".cmd" } else { "" }
                );
                spec.command = bin.join(exe).display().to_string();
                spec.optional = false;
                if !with_option {
                    spec.init_options = Value::Null;
                }
                let root = temp_folder(&format!("real-{name}-{with_option}"));
                let (mut e, _) = open(&root, file, text);
                let mut lsp = Lsp::new(None);
                lsp.set_settings(crate::lsp::LspSettings {
                    servers: vec![spec],
                    max_lines: 1_000,
                    off: Vec::new(),
                });
                lsp.set_folder(Some(root.clone()));
                let mut intel = Intel::default();
                until(|| {
                    frame(&ctx, &mut intel, &mut lsp, &mut e);
                    lsp.capabilities(&e.bufs[0].path).is_some()
                });
                let asked = intel.format(&mut lsp, &e);
                assert_eq!(asked, with_option, "{name}: formatting offered");
                if asked {
                    let mut events = Vec::new();
                    until(|| {
                        events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
                        !intel.format_waiting(&e.bufs[0].path)
                    });
                    for ev in events {
                        if let IntelEvent::Edit { files, .. } = ev {
                            assert!(apply_edits(&mut e, &files).is_empty());
                        }
                    }
                    let after = e.bufs[0].text.text();
                    eprintln!("{name}: {text:?} -> {after:?}");
                    assert_ne!(after, text, "{name}: formatted");
                    assert!(
                        after.ends_with('\n'),
                        "{name}: the final line break is kept"
                    );
                }
                lsp.shutdown();
            }
        }
    }

    #[test]
    fn rename_and_code_actions_edit_files() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-edit");
        let (mut e, path) = open(&root, "R.luau", "local Util = {}\nUtil.x = 1\n");
        std::fs::write(root.join("Other.luau"), "Util.y = 2\n").unwrap();
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        // F2 opens the field on the word at the caret.
        e.bufs[0].view.caret_screen = Some(Rect::from_min_size(pos2(100.0, 50.0), vec2(2.0, 20.0)));
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(8)));
        assert!(intel.start_rename(&ctx, &mut lsp, &e).is_none());
        let r = intel.rename.as_ref().unwrap();
        assert_eq!((r.old.as_str(), r.at), ("Util", 6));
        assert!(r.pos.x < 100.0, "back over the word's start");
        // Enter in the field asks the server; its WorkspaceEdit spans two files.
        intel.rename = None;
        let mut params = doc_position(&path, &e.bufs[0].text, 6);
        params["newName"] = json!("Lib");
        intel.rename_asked = lsp
            .request(&e.bufs[0], "textDocument/rename", params)
            .map(|id| (id, "Util".into(), "Lib".into()));
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        let IntelEvent::Edit {
            confirm,
            done,
            files,
            then,
        } = events.remove(0)
        else {
            panic!("not an edit")
        };
        assert_eq!(confirm, "Rename Util to Lib in 2 files?");
        assert_eq!(done, "Renamed Util to Lib in 2 files");
        assert!(then.is_none());
        assert!(apply_edits(&mut e, &files).is_empty());
        assert_eq!(e.bufs[0].text.text(), "local Lib = {}\nUtil.x = 1\n");
        assert!(e.bufs[0].dirty);
        assert_eq!(
            std::fs::read_to_string(root.join("Other.luau")).unwrap(),
            "Lib.y = 2\n",
            "a file that isn't open is written"
        );
        assert!(e.bufs[0].text.undo().is_some());
        assert_eq!(
            e.bufs[0].text.text(),
            "local Util = {}\nUtil.x = 1\n",
            "one undo step"
        );
        // Ctrl+.: the preferred action comes first.
        assert!(intel.code_actions(&mut lsp, &e).is_none());
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.actions.is_some()
        });
        let items = intel.actions.take().unwrap().items;
        let titles: Vec<_> = items
            .iter()
            .map(|i| match i {
                CodeActionOrCommand::CodeAction(a) => a.title.as_str(),
                CodeActionOrCommand::Command(c) => c.title.as_str(),
            })
            .collect();
        assert_eq!(titles, ["Run it", "Add a comment", "Extract"]);
        let mut items = items.into_iter();
        let (run, fix, extract) = (
            items.next().unwrap(),
            items.next().unwrap(),
            items.next().unwrap(),
        );
        intel.run_action(&mut lsp, &e, fix);
        let Some(IntelEvent::Edit { files, .. }) = intel.pending.pop() else {
            panic!("no edit")
        };
        assert!(apply_edits(&mut e, &files).is_empty());
        assert_eq!(
            e.bufs[0].text.text(),
            "local Util = {}\n-- fixed\nUtil.x = 1\n"
        );
        // An action without an edit is resolved first.
        intel.run_action(&mut lsp, &e, extract);
        assert!(intel.pending.is_empty() && intel.resolve_asked.is_some());
        let mut events = Vec::new();
        until(|| {
            events.extend(frame(&ctx, &mut intel, &mut lsp, &mut e));
            !events.is_empty()
        });
        let IntelEvent::Edit { confirm, files, .. } = events.remove(0) else {
            panic!("not an edit")
        };
        assert_eq!(confirm, "Extract: change 1 file?");
        assert!(apply_edits(&mut e, &files).is_empty());
        assert!(e.bufs[0].text.text().starts_with("--x\nlocal Util"));
        intel.run_action(&mut lsp, &e, run);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            seen.lock()
                .unwrap()
                .methods
                .iter()
                .any(|m| m == "workspace/executeCommand")
        });
        // The light bulb, once the caret has rested.
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.bulb.is_some()
        });
        // The caret's line: the resolved edit inserted one above it.
        assert_eq!(intel.bulb, Some((path.clone(), 1)));
        // Folding ranges reach the view, one-line ranges left out.
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            e.bufs[0].view.fold_ranges.is_some()
        });
        assert_eq!(e.bufs[0].view.fold_ranges, Some(vec![(0, 1)]));
        // Semantic tokens (M12) reach the view as spans by line-text hash. The fake's first
        // token lies past the end of `--x` and is dropped; its second, a default-library
        // variable at line 1 column 0, 4 long, takes the builtin colour.
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            e.bufs[0].view.semantic.is_some()
        });
        let sem = e.bufs[0].view.semantic.clone().unwrap();
        let line1 = crate::code_view::line_text(e.bufs[0].text.rope(), 1).into_owned();
        assert_eq!(
            sem.get(&crate::code_view::text_hash(&line1)),
            Some(&vec![(0, 4, theme::SYN_BUILTIN())])
        );
        assert_eq!(sem.len(), 1);
    }

    #[test]
    fn semantic_colours_by_kind() {
        assert_eq!(
            semantic_colour("function", false),
            Some(theme::SYN_FUNCTION())
        );
        assert_eq!(semantic_colour("class", false), Some(theme::SYN_TYPE()));
        assert_eq!(
            semantic_colour("variable", true),
            Some(theme::SYN_BUILTIN())
        );
        assert_eq!(semantic_colour("variable", false), None);
        assert_eq!(semantic_colour("parameter", false), None);
    }

    #[test]
    fn symbols_for_the_file_and_the_folder() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-sym");
        let (mut e, path) = open(&root, "S.luau", "local Util = {}\n😀.add = 1\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !seen.lock().unwrap().texts.is_empty()
        });
        // The file's: nested ones flattened, with their parent as the detail.
        intel.document_symbols(&mut lsp, &e);
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            !intel.symbols.is_empty()
        });
        let got: Vec<_> = intel
            .symbols
            .iter()
            .map(|s| (s.name.as_str(), s.detail.as_str(), s.line, s.col))
            .collect();
        assert_eq!(got, [("Util", "", 1, 7), ("add", "Util", 2, 3)]);
        assert_eq!(intel.symbols[1].path, path);
        // The folder's: asked once the query has rested 150 ms, with the file as detail.
        let before = intel.symbols_gen;
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.workspace_symbols(&ctx, &mut lsp, &e, Some("gree"));
            intel.symbols_gen != before
        });
        assert_eq!(intel.symbols.len(), 1);
        assert_eq!(intel.symbols[0].detail, "Util · S.luau");
        intel.workspace_symbols(&ctx, &mut lsp, &e, None);
        assert!(intel.sym_query.is_none());
    }

    #[test]
    fn the_rename_field_takes_focus_and_esc_cancels() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-field");
        let (mut e, path) = open(&root, "F.luau", "local Util = {}\n");
        let mut lsp = Lsp::new(None);
        let mut intel = Intel {
            rename: Some(RenameField {
                path,
                at: 6,
                old: "Util".into(),
                text: "Util".into(),
                pos: pos2(10.0, 10.0),
                fresh: true,
            }),
            ..Default::default()
        };
        let mut run = |intel: &mut Intel, e: &mut Editors, events| {
            let input = egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| intel.rename_ui(ui.ctx(), &mut lsp, e));
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            run(&mut intel, &mut e, vec![]);
        }
        assert!(ctx.memory(|m| m.has_focus(Id::unique("rename-field"))));
        let esc = egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(&mut intel, &mut e, vec![esc]);
        run(&mut intel, &mut e, vec![]);
        assert!(intel.rename.is_none() && intel.rename_asked.is_none());
    }

    /// As [`frame`], with the active code view shown first, as the app does, so its lines are
    /// lexed (word completion asks whether the caret is in a string).
    fn shown_frame(ctx: &egui::Context, intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors) {
        let mut ev = Vec::new();
        lsp.poll(&mut ev);
        lsp.sync(e, &mut ev);
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(i) = e.active {
                let b = &mut e.bufs[i];
                b.view.show(ui, &mut b.text);
            }
            intel.frame(ui.ctx(), lsp, e);
        });
        full.textures_delta.clear();
    }

    /// Types `s` one char at a time at the caret of the active buffer, a frame after each.
    fn type_in(ctx: &egui::Context, intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors, s: &str) {
        for ch in s.chars() {
            let i = e.active.unwrap();
            e.bufs[i].text.insert(&ch.to_string(), 0.0);
            shown_frame(ctx, intel, lsp, e);
        }
    }

    fn shown_labels(intel: &Intel) -> Vec<String> {
        intel.completion.as_ref().map_or(Vec::new(), |c| {
            c.shown.iter().map(|&i| c.items[i].label.clone()).collect()
        })
    }

    /// Word completion (§4.28): a file no server completes offers its words, then other open
    /// files' words of its language, then its keywords, from the third letter.
    #[test]
    fn a_file_without_a_server_completes_its_words_and_keywords() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-words");
        std::fs::write(root.join("other.py"), "def print_report():\n    pass\n").unwrap();
        std::fs::write(root.join("notes.txt"), "printable_only_in_text\n").unwrap();
        let (mut e, _) = open(
            &root,
            "main.py",
            "print_total = 0\nresult_value = \"pri inside\"\n12345 = 1\n\n",
        );
        // The built-in grammars, as the app has them: Python's strings are strings.
        let (grammars, _) = crate::grammar::Grammars::new(&crate::ext::builtin(), None);
        e.set_grammars(Some(Arc::new(grammars)));
        e.open(&root.join("other.py")).unwrap();
        e.open(&root.join("notes.txt")).unwrap();
        e.open(&root.join("main.py")).unwrap();
        assert_eq!(e.bufs[0].view.lexer_kind(), "grammar");
        let mut lsp = Lsp::new(None);
        let mut intel = Intel::default();
        let i = e.active.unwrap();
        let end = e.bufs[i].text.rope().len_chars();
        e.bufs[i]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        shown_frame(&ctx, &mut intel, &mut lsp, &mut e);
        // Two letters: nothing yet.
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "pr");
        assert!(intel.completion.is_none());
        // The third opens the list: the same word in the string above first (Enter on it is
        // a new line), then this file's word, then the other Python file's; not the Text
        // file's, not the occurrence being typed, not a number.
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "i");
        let labels = shown_labels(&intel);
        assert_eq!(
            labels[..3],
            ["pri", "print_total", "print_report"],
            "{labels:?}"
        );
        assert!(!labels.iter().any(|l| l == "printable_only_in_text"));
        assert_eq!(labels.iter().filter(|l| *l == "pri").count(), 1);
        let c = intel.completion.as_mut().unwrap();
        c.selected = 1;
        assert_eq!(c.items[c.shown[1]].kind, Some(CompletionItemKind::TEXT));
        // Then the built-in `print`, after the words, as a function.
        let print = c
            .shown
            .iter()
            .map(|&i| &c.items[i])
            .find(|it| it.label == "print");
        assert_eq!(
            print.and_then(|it| it.kind),
            Some(CompletionItemKind::FUNCTION),
            "{labels:?}"
        );
        // Enter accepts as one edit.
        intel.accept(&mut e, &mut lsp);
        let text = e.bufs[i].text.text();
        assert!(text.ends_with("\n\nprint_total"), "{text:?}");
        // On a new line: `ret` offers the keyword `return` (a prefix) before the word
        // `result_value` (a fuzzy match).
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "\nret");
        let labels = shown_labels(&intel);
        assert_eq!(
            labels.first().map(String::as_str),
            Some("return"),
            "{labels:?}"
        );
        assert!(labels.contains(&"result_value".to_owned()), "{labels:?}");
        let c = intel.completion.as_ref().unwrap();
        assert_eq!(c.items[c.shown[0]].kind, Some(CompletionItemKind::KEYWORD));
        // Esc's job: closed lists stay closed while the word goes on.
        intel.completion = None;
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "u");
        assert!(intel.completion.is_none());
        // A space ends the word; inside a string the list doesn't open by itself.
        type_in(&ctx, &mut intel, &mut lsp, &mut e, " = \"pri");
        assert!(intel.completion.is_none(), "{:?}", shown_labels(&intel));
        // Ctrl+Space still opens it there.
        intel.complete(&mut lsp, &e);
        assert!(shown_labels(&intel).contains(&"print_total".to_owned()));
    }

    /// A frame that gives `key` to the popups first and then to the code view, as the app
    /// does (`App` calls `Intel::keys` before the code view is shown).
    fn key_frame(ctx: &egui::Context, intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors, key: Key) {
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            focused: true,
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| {
            intel.keys(ui.ctx(), e, lsp);
            if let Some(i) = e.active {
                let b = &mut e.bufs[i];
                b.view.show(ui, &mut b.text);
            }
            intel.frame(ui.ctx(), lsp, e);
        });
        full.textures_delta.clear();
    }

    /// A file of `text` with no server, the caret at its end and the code view focused.
    fn word_file(ctx: &egui::Context, name: &str, text: &str) -> (Editors, Intel, Lsp) {
        let root = temp_folder(&format!("intel-enter-{name}"));
        let (mut e, _) = open(&root, name, text);
        let mut lsp = Lsp::new(None);
        let mut intel = Intel::default();
        let end = e.bufs[0].text.rope().len_chars();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        e.bufs[0].view.request_focus();
        for _ in 0..2 {
            shown_frame(ctx, &mut intel, &mut lsp, &mut e);
        }
        (e, intel, lsp)
    }

    /// The text without the spaces and tabs a new line may have been indented with.
    fn unindented(e: &Editors) -> String {
        e.bufs[0]
            .text
            .text()
            .trim_end_matches([' ', '\t'])
            .to_owned()
    }

    /// A whole word typed and then Enter is a new line, never another word (user study
    /// review of edit-05): the list doesn't open on a word nothing longer starts with, and on
    /// a row that is the typed word Enter is left to the code view.
    #[test]
    fn enter_after_a_whole_word_starts_a_new_line() {
        let ctx = egui::Context::default();
        // Only `render` resembles `end` (a fuzzy match), and `end` is the typed word: no list.
        let (mut e, mut intel, mut lsp) =
            word_file(&ctx, "A.luau", "local function render()\nend\n");
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "end");
        assert!(intel.completion.is_none(), "{:?}", shown_labels(&intel));
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(
            unindented(&e).ends_with("\nend\nend\n"),
            "{:?}",
            unindented(&e)
        );
        // With a longer word, the list opens, the typed word first; Enter is still a new line.
        let (mut e, mut intel, mut lsp) = word_file(&ctx, "B.luau", "local ending = render\nend\n");
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "end");
        assert_eq!(shown_labels(&intel)[..2], ["end", "ending"]);
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(intel.completion.is_none());
        assert!(
            unindented(&e).ends_with("\nend\nend\n"),
            "{:?}",
            unindented(&e)
        );
        // Down to `ending`, and Enter takes it.
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "end");
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::ArrowDown);
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(
            unindented(&e).ends_with("\nend\nending"),
            "{:?}",
            unindented(&e)
        );
        // Python: the keyword `pass` with `password` in the file.
        let (mut e, mut intel, mut lsp) = word_file(&ctx, "a.py", "password = 1\n");
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "pass");
        assert_eq!(shown_labels(&intel)[..2], ["pass", "password"]);
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(unindented(&e).ends_with("pass\n"), "{:?}", unindented(&e));
        // A new name that only fuzzy matches resemble (`for_loop` holds f, o, o): no list.
        let (mut e, mut intel, mut lsp) = word_file(&ctx, "b.py", "for_loop = 1\n");
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "x = foo");
        assert!(intel.completion.is_none(), "{:?}", shown_labels(&intel));
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(
            unindented(&e).ends_with("x = foo\n"),
            "{:?}",
            unindented(&e)
        );
        // Ctrl+Space still shows the fuzzy match.
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "foo");
        intel.complete(&mut lsp, &e);
        assert!(shown_labels(&intel).contains(&"for_loop".to_owned()));
        // Prose: `the` with `then` and `the` elsewhere: the typed word first.
        let (mut e, mut intel, mut lsp) = word_file(&ctx, "n.md", "the end, then more\n");
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "the");
        assert_eq!(shown_labels(&intel)[..2], ["the", "then"]);
        key_frame(&ctx, &mut intel, &mut lsp, &mut e, Key::Enter);
        assert!(
            unindented(&e).ends_with("more\nthe\n"),
            "{:?}",
            unindented(&e)
        );
    }

    /// The word index of another open file is read again when the file is closed and opened
    /// again, also with the same revision and length (review of edit-05).
    #[test]
    fn a_reopened_file_gives_its_new_words() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-words-reopen");
        let other = root.join("other.py");
        std::fs::write(&other, "alpha_one = 1\n").unwrap();
        let (mut e, _) = open(&root, "main.py", "\n");
        e.open(&other).unwrap();
        e.open(&root.join("main.py")).unwrap();
        let mut lsp = Lsp::new(None);
        let mut intel = Intel::default();
        shown_frame(&ctx, &mut intel, &mut lsp, &mut e);
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "alp");
        assert!(shown_labels(&intel).contains(&"alpha_one".to_owned()));
        intel.completion = None;
        // Changed on disk to text of the same length, closed and opened again.
        let k = e.bufs.iter().position(|b| b.path == other).unwrap();
        e.close(k);
        std::fs::write(&other, "alpha_two = 1\n").unwrap();
        e.open(&other).unwrap();
        e.open(&root.join("main.py")).unwrap();
        type_in(&ctx, &mut intel, &mut lsp, &mut e, " alp");
        let labels = shown_labels(&intel);
        assert!(labels.contains(&"alpha_two".to_owned()), "{labels:?}");
        assert!(!labels.contains(&"alpha_one".to_owned()), "{labels:?}");
    }

    /// `[editor] word_completion = false`, and a file a server completes: no words.
    #[test]
    fn word_completion_is_off_by_setting_and_with_a_server() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-words-off");
        let (mut e, _) = open(&root, "a.py", "print_total = 0\n");
        let mut lsp = Lsp::new(None);
        let mut intel = Intel::default();
        intel.set_word_completion(false);
        let end = e.bufs[0].text.rope().len_chars();
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(end)));
        shown_frame(&ctx, &mut intel, &mut lsp, &mut e);
        type_in(&ctx, &mut intel, &mut lsp, &mut e, "pri");
        assert!(intel.completion.is_none());
        intel.complete(&mut lsp, &e);
        assert!(intel.completion.is_none());

        // The fake server completes `.luau`: its answer alone, no words.
        let (mut e, _) = open(&root, "M.luau", "local Utility = {}\n");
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
        // The first letter asks the server.
        e.bufs[0].text.insert("U", 0.0);
        frame(&ctx, &mut intel, &mut lsp, &mut e);
        assert!(intel.asked.is_some(), "the server is asked");
        until(|| {
            frame(&ctx, &mut intel, &mut lsp, &mut e);
            intel.asked.is_none()
        });
        // Its answer has no `Utility`; the third letter opens no word list.
        for ch in ["t", "i"] {
            e.bufs[0].text.insert(ch, 1.0);
            frame(&ctx, &mut intel, &mut lsp, &mut e);
        }
        assert!(intel.completion.as_ref().is_none_or(|c| !c.local));
        intel.complete(&mut lsp, &e);
        assert!(intel.asked.is_some(), "Ctrl+Space asks the server");
        assert!(intel.completion.as_ref().is_none_or(|c| !c.local));
    }

    /// The word index: the nearest words first, the caret's word left out, at most
    /// [`WORD_CAP`] words, Unicode words, long lines skipped.
    #[test]
    fn the_word_index_is_nearest_first_and_capped() {
        let rope = ropey::Rope::from_str("alpha beta\ngamma\nzeta épée_un\n");
        let mut seen = WordSet::default();
        let mut out = Vec::new();
        // The caret at the end of `gamma`, on line 1.
        words_of(lines_around(&rope, 1), Some((1, 5)), &mut seen, &mut out);
        assert_eq!(out, ["alpha", "beta", "zeta", "épée_un"]);
        let five = ropey::Rope::from_str("0\n1\n2\n3\n4");
        let lines: Vec<(usize, String)> = lines_around(&five, 2)
            .map(|(l, s)| (l, s.to_string()))
            .collect();
        let numbers: Vec<usize> = lines.iter().map(|(l, _)| *l).collect();
        assert_eq!(numbers, [2, 1, 3, 0, 4]);
        assert!(
            lines.iter().all(|(l, s)| s.trim() == l.to_string()),
            "{lines:?}"
        );
        assert_eq!(lines_around(&five, 0).count(), 5);
        assert_eq!(lines_around(&five, 4).count(), 5);
        // Many distinct words: the cap.
        let many: String = (0..WORD_CAP + 100).map(|k| format!("word{k}\n")).collect();
        let long = format!("{}\n", "x".repeat(crate::code_view::LONG_LINE + 1));
        let rope = ropey::Rope::from_str(&format!("{long}{many}\n"));
        let (mut seen, mut out) = (WordSet::default(), Vec::new());
        words_of(rope.lines().enumerate(), None, &mut seen, &mut out);
        assert_eq!(out.len(), WORD_CAP);
        assert_eq!(out[0], "word0", "the long line gives nothing");
        // Few words on long lines: reading stops after WORD_BYTES.
        let line = format!("{} w", "12345,".repeat(166));
        let numbers: String = (0..3_000).map(|k| format!("{line}{k}x\n")).collect();
        let rope = ropey::Rope::from_str(&numbers);
        let (mut seen, mut few) = (WordSet::default(), Vec::new());
        words_of(lines_around(&rope, 0), None, &mut seen, &mut few);
        // About 1,000 bytes a line, one word each.
        assert!((1_000..1_100).contains(&few.len()), "{} words", few.len());
        // Fifty rows at most.
        let mut c = Completion {
            path: PathBuf::new(),
            start: 0,
            items: out
                .iter()
                .map(|w| CompletionItem {
                    label: w.clone(),
                    kind: Some(CompletionItemKind::TEXT),
                    ..Default::default()
                })
                .collect(),
            shown: vec![],
            selected: 0,
            incomplete: false,
            docs: None,
            local: true,
            words: true,
            invoked: false,
        };
        c.filter("wor");
        assert_eq!(c.shown.len(), WORD_SHOWN);
        // Exact case first.
        c.items = ["Print", "print_x", "xprint"]
            .iter()
            .map(|w| CompletionItem {
                label: (*w).into(),
                kind: Some(CompletionItemKind::TEXT),
                ..Default::default()
            })
            .collect();
        c.filter("Pri");
        let order: Vec<&str> = c.shown.iter().map(|&i| c.items[i].label.as_str()).collect();
        assert_eq!(order, ["Print", "print_x", "xprint"]);
    }

    /// With no language server, a hover on a keyword shows AtomaCode's own note; a name
    /// shows nothing (owner, 2026-11-15).
    #[test]
    fn a_keyword_has_a_note_with_no_server() {
        let root = temp_folder("intel-keyword");
        let (e, _) = open(
            &root,
            "bot.py",
            "async def setup_hook(self):\n    await self.load()\n",
        );
        let mut lsp = Lsp::new(None);
        let mut intel = Intel::default();
        let b = &e.bufs[0];
        // `async` at 0, `def` at 6, the name at 10, `await` on the second line.
        for (at, word) in [
            (2, Some((0, 5))),
            (7, Some((6, 9))),
            (12, None),
            (33, Some((32, 37))),
        ] {
            intel.hover = None;
            intel.ask_hover(&mut lsp, b, at, pos2(10.0, 10.0));
            assert_eq!(intel.hover.as_ref().map(|h| h.word), word, "at {at}");
            assert!(intel.hover_asked.is_none());
        }
        let md = keyword_md(b, (0, 5)).unwrap();
        assert!(md.starts_with("`async` · Python keyword"), "{md}");
        assert_eq!(keyword_md(b, (10, 20)), None);
    }

    /// The mouse still resting where a hover was already asked: no new question, and no
    /// panic (it was `Duration::from_secs_f64(inf)`).
    #[test]
    fn a_rest_already_asked_waits_quietly() {
        let ctx = egui::Context::default();
        let root = temp_folder("intel-rest");
        let (mut e, path) = open(&root, "H.luau", "local x = 1\n");
        let mut lsp = Lsp::new(None);
        let mut intel = Intel {
            resting: Some((path, 3, f64::INFINITY)),
            ..Default::default()
        };
        e.bufs[0].view.hovered = Some((3, pos2(10.0, 10.0)));
        intel.hover_timer(&ctx, &mut lsp, &e.bufs[0]);
        assert!(intel.hover_asked.is_none());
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
