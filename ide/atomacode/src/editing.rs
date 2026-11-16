//! Editing beyond plain typing (roadmap M7, design §4.29): auto-indent, Luau dedent,
//! bracket and quote pairs, comment toggle, and line commands. Each works on every
//! selection at once and is one undo step.

use std::ops::Range;

use ropey::Rope;

use crate::buffer::{Assoc, ChangeSet, Document, EditKind, Selection, Selections};
use crate::luau::{self, LexState, Tok};

/// Brackets and quotes typed in pairs.
const PAIRS: [(char, char); 6] = [
    ('(', ')'),
    ('[', ']'),
    ('{', '}'),
    ('"', '"'),
    ('\'', '\''),
    ('`', '`'),
];

fn closer_of(c: char) -> Option<char> {
    PAIRS.iter().find(|(o, _)| *o == c).map(|(_, cl)| *cl)
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Line `l` from its start to its end, line break included.
fn line_span(rope: &Rope, l: usize) -> Range<usize> {
    let end = if l + 1 < rope.len_lines() {
        rope.line_to_char(l + 1)
    } else {
        rope.len_chars()
    };
    rope.line_to_char(l)..end
}

/// Line `l` without its line break.
fn line_body(rope: &Rope, l: usize) -> String {
    let s = rope.line(l).to_string();
    s.trim_end_matches(['\n', '\r']).to_owned()
}

fn leading_ws(s: &str) -> &str {
    &s[..s.len() - s.trim_start_matches([' ', '\t']).len()]
}

/// The indentation of a file that has none yet, as its number of spaces; 0 is a tab, StyLua's
/// default. One for every file: `[editor] indent` sets it (ADR 0023).
static DEFAULT_INDENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets the indentation of files that have none yet: 2 or 4 spaces, or 0 for a tab.
pub fn set_default_indent(spaces: u8) {
    DEFAULT_INDENT.store(spaces, std::sync::atomic::Ordering::Relaxed);
}

/// The indentation a file uses: a tab, or 2 or 4 spaces, from how its first 2,000 lines
/// step in. A file with no indentation yet gets the default one.
pub fn indent_unit(rope: &Rope) -> &'static str {
    let default = match DEFAULT_INDENT.load(std::sync::atomic::Ordering::Relaxed) {
        2 => "  ",
        4 => "    ",
        _ => "\t",
    };
    indent_unit_or(rope, default)
}

/// [`indent_unit`], with what a file that has no indentation yet gets.
fn indent_unit_or(rope: &Rope, default: &'static str) -> &'static str {
    let (mut tabs, mut two, mut four) = (0, 0, 0);
    let mut prev = 0usize;
    for line in rope.lines().take(2_000) {
        let lead: String = line
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let rest_blank = line
            .chars()
            .skip(lead.chars().count())
            .all(char::is_whitespace);
        if rest_blank {
            continue;
        }
        if lead.starts_with('\t') {
            tabs += 1;
            continue;
        }
        let n = lead.len();
        match n.abs_diff(prev) {
            2 => two += 1,
            4 => four += 1,
            _ => {}
        }
        prev = n;
    }
    if tabs + two + four == 0 {
        default
    } else if tabs >= two + four {
        "\t"
    } else if two > four {
        "  "
    } else {
        "    "
    }
}

/// `text` as Save tidies it (`[editor]`, ADR 0023): with `trim`, no spaces or tabs at the
/// ends of lines; with `final_newline`, a line break after the last line, the kind the file
/// already uses. Every line break stays as it is.
pub fn tidied(text: &str, trim: bool, final_newline: bool) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let kept = if trim {
            body.trim_end_matches([' ', '\t'])
        } else {
            body
        };
        out.push_str(kept);
        out.push_str(&line[body.len()..]);
    }
    if final_newline && !out.is_empty() && !out.ends_with(['\n', '\r']) {
        out.push_str(if text.contains("\r\n") { "\r\n" } else { "\n" });
    }
    out
}

/// The Luau tokens of one line's text.
fn tokens(line: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    luau::lex_line(line, &mut LexState::default(), &mut out);
    out
}

/// How Enter and a typed closer read the file's language (§4.29).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Indent {
    /// Luau: its block keywords, read with its lexer.
    #[default]
    Luau,
    /// A bracket opens a block, and so does a line that ends in `:` (Python).
    Colon,
    /// A bracket opens a block: every other language.
    Brackets,
}

/// Whether a line ending at the caret opens a block. In Luau its last block keyword is
/// `function`, `then`, `do`, `else` or `repeat` with no `end` or `until` after it, or it
/// ends with an open bracket; comments and strings don't count.
fn opens_block(before: &str, lang: Indent) -> bool {
    if lang != Indent::Luau {
        // shortcut: a bracket or a colon that ends a comment counts too; read the language
        // configuration's onEnterRules if that misleads.
        let t = before.trim_end();
        return t.ends_with(['(', '[', '{']) || (lang == Indent::Colon && t.ends_with(':'));
    }
    let toks: Vec<(Range<usize>, Tok)> = tokens(before)
        .into_iter()
        .filter(|(_, t)| !matches!(t, Tok::Comment | Tok::Str))
        .collect();
    let Some((last, _)) = toks.last() else {
        return false;
    };
    if matches!(&before[last.clone()], "(" | "[" | "{") {
        return true;
    }
    toks.iter()
        .rev()
        .map(|(r, _)| &before[r.clone()])
        .find(|w| {
            matches!(
                *w,
                "function" | "then" | "do" | "else" | "repeat" | "end" | "until"
            )
        })
        .is_some_and(|w| !matches!(w, "end" | "until"))
}

/// Whether the caret at the end of `before` sits in a comment or an unclosed string.
fn in_text(before: &str) -> bool {
    match tokens(before).last() {
        Some((r, Tok::Comment)) => r.end == before.len(),
        Some((r, Tok::Str)) => {
            let s = &before[r.clone()];
            r.end == before.len() && (s.chars().count() < 2 || s.chars().next() != s.chars().last())
        }
        _ => false,
    }
}

/// Enter: a line break at each selection, carrying the line's indentation, one unit more
/// after a block opener; between a bracket pair the closer goes to a line of its own.
pub fn newline(doc: &mut Document, lang: Indent, now: f64) {
    let rope = doc.rope();
    let unit = indent_unit(rope);
    let nl = doc.newline();
    let mut edits: Vec<(Range<usize>, String, usize)> = Vec::new();
    for s in doc.selections().iter() {
        let r = s.range();
        let l = rope.char_to_line(r.start);
        let before = rope.slice(rope.line_to_char(l)..r.start).to_string();
        let indent = leading_ws(&before).to_owned();
        let prev = before.chars().last();
        let next = rope.get_char(r.end);
        let split = prev
            .and_then(closer_of)
            .is_some_and(|c| !is_quote(prev.unwrap_or(' ')) && Some(c) == next);
        let deeper = split || opens_block(&before, lang);
        let inner = format!("{nl}{indent}{}", if deeper { unit } else { "" });
        let caret = inner.chars().count();
        let text = if split {
            format!("{inner}{nl}{indent}")
        } else {
            inner
        };
        edits.push((r, text, caret));
    }
    let Some(cs) = ChangeSet::replace(
        rope.len_chars(),
        edits.iter().map(|(r, t, _)| (r.clone(), t.as_str())),
    ) else {
        return;
    };
    doc.edit_with(cs, EditKind::Other, now, |cs, _| {
        edits
            .iter()
            .map(|(r, _, caret)| {
                Selection::caret(cs.map_pos(r.start, crate::buffer::Assoc::Before) + caret)
            })
            .collect()
    });
}

/// What typing one char does at one selection.
enum Plan {
    /// Insert the char as typed.
    Plain,
    /// Insert the pair; the caret between.
    Pair(char),
    /// Wrap the selection in the pair; the selection stays on the text.
    Wrap(char),
    /// The next char is the one typed: step over it.
    Over,
}

/// Typing `c` with pairs: an open bracket or a quote adds its closer (or wraps a selection),
/// and a closer steps over the same char after the caret. `false` when every selection
/// just types `c`, so the caller inserts it as plain typing.
///
/// No closer is added inside a string or a comment. `text_at` says whether a caret is in
/// one; `None` reads the line as Luau.
pub fn type_char(
    doc: &mut Document,
    c: char,
    now: f64,
    text_at: Option<&dyn Fn(usize) -> bool>,
) -> bool {
    let rope = doc.rope();
    let plans: Vec<(Range<usize>, Plan)> = doc
        .selections()
        .iter()
        .map(|s| {
            let r = s.range();
            let l = rope.char_to_line(r.start);
            let before = rope.slice(rope.line_to_char(l)..r.start).to_string();
            let next = rope.get_char(r.end);
            let prev = before.chars().last();
            let closer = closer_of(c);
            let plan = if !r.is_empty() {
                match closer {
                    Some(cl) => Plan::Wrap(cl),
                    None => Plan::Plain,
                }
            } else if next == Some(c) && (is_quote(c) || PAIRS.iter().any(|(_, cl)| *cl == c)) {
                Plan::Over
            } else if let Some(cl) = closer {
                let free = next.is_none_or(|n| n.is_whitespace() || ")]},;".contains(n));
                let quote_ok = !is_quote(c) || !prev.is_some_and(|p| is_word(p) || p == c);
                let texty = text_at.map_or_else(|| in_text(&before), |f| f(r.start));
                if free && quote_ok && !texty {
                    Plan::Pair(cl)
                } else {
                    Plan::Plain
                }
            } else {
                Plan::Plain
            };
            (r, plan)
        })
        .collect();
    if plans.iter().all(|(_, p)| matches!(p, Plan::Plain)) {
        return false;
    }
    let texts: Vec<String> = plans
        .iter()
        .map(|(r, p)| match p {
            Plan::Plain => c.to_string(),
            Plan::Pair(cl) => format!("{c}{cl}"),
            Plan::Wrap(cl) => format!("{c}{}{cl}", rope.slice(r.clone())),
            Plan::Over => String::new(),
        })
        .collect();
    let edits = plans.iter().zip(&texts).map(|((r, p), t)| {
        // Stepping over changes nothing at that caret.
        let r = if matches!(p, Plan::Over) {
            r.start..r.start
        } else {
            r.clone()
        };
        (r, t.as_str())
    });
    let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) else {
        return false;
    };
    let sels: Vec<Selection> = doc.selections().iter().copied().collect();
    doc.edit_with(cs, EditKind::Other, now, |cs, _| {
        plans
            .iter()
            .zip(sels)
            .map(|((r, p), s)| {
                let at = cs.map_pos(r.start, crate::buffer::Assoc::Before);
                match p {
                    Plan::Plain | Plan::Pair(_) | Plan::Over => Selection::caret(at + 1),
                    Plan::Wrap(_) => {
                        let n = r.len();
                        if s.head >= s.anchor {
                            Selection {
                                anchor: at + 1,
                                head: at + 1 + n,
                            }
                        } else {
                            Selection {
                                anchor: at + 1 + n,
                                head: at + 1,
                            }
                        }
                    }
                }
            })
            .collect()
    });
    true
}

/// How far bracket matching looks, in chars.
const MATCH_REACH: usize = 50_000;

/// The bracket next to the caret (the one before it first) and its partner, for the match
/// outline (§4.29). `in_text` says whether a char is in a string or a comment: a bracket
/// there pairs only with another one there, and a bracket in code only with one in code.
pub fn matching_bracket(
    rope: &Rope,
    caret: usize,
    in_text: impl Fn(usize) -> bool,
) -> Option<(usize, usize)> {
    const BRACKETS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let at = [caret.checked_sub(1), Some(caret)]
        .into_iter()
        .flatten()
        .find(|&p| {
            rope.get_char(p)
                .is_some_and(|c| BRACKETS.iter().any(|(o, cl)| c == *o || c == *cl))
        })?;
    let c = rope.char(at);
    let (open, close, forward) = BRACKETS.iter().find_map(|&(o, cl)| {
        (c == o)
            .then_some((o, cl, true))
            .or((c == cl).then_some((o, cl, false)))
    })?;
    let text = in_text(at);
    // Asked only at this pair's brackets, so the scan stays cheap.
    let other = |ch: char, p: usize| (ch == open || ch == close) && in_text(p) != text;
    let mut depth = 0usize;
    if forward {
        for (i, ch) in rope.chars_at(at).enumerate().take(MATCH_REACH) {
            if other(ch, at + i) {
                continue;
            }
            if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    return Some((at, at + i));
                }
            }
        }
    } else {
        let mut chars = rope.chars_at(at + 1);
        for i in 0..MATCH_REACH.min(at + 1) {
            match chars.prev() {
                Some(ch) if other(ch, at - i) => {}
                Some(ch) if ch == close => depth += 1,
                Some(ch) if ch == open => {
                    depth -= 1;
                    if depth == 0 {
                        return Some((at - i, at));
                    }
                }
                Some(_) => {}
                None => break,
            }
        }
    }
    None
}

/// Whether the caret at `at` sits inside an empty pair, such as `(|)`: Backspace then
/// removes both.
pub fn in_empty_pair(rope: &Rope, at: usize) -> bool {
    at > 0
        && rope
            .get_char(at - 1)
            .and_then(closer_of)
            .is_some_and(|cl| rope.get_char(at) == Some(cl))
}

/// After typing a char: a line that now reads only a closing bracket (or, in Luau, `end`,
/// `else` or `until`), and is indented at least as deep as the line above, steps out by
/// one unit.
pub fn dedent_closer(doc: &mut Document, lang: Indent, now: f64) {
    let rope = doc.rope();
    let unit = indent_unit(rope);
    let mut lines: Vec<usize> = doc
        .selections()
        .iter()
        .filter(|s| s.range().is_empty())
        .map(|s| rope.char_to_line(s.head))
        .collect();
    lines.dedup();
    let edits: Vec<(Range<usize>, &str)> = lines
        .into_iter()
        .filter_map(|l| {
            let body = line_body(rope, l);
            let indent = leading_ws(&body);
            let closer = match body.trim() {
                "}" | ")" | "]" => true,
                "end" | "else" | "until" => lang == Indent::Luau,
                _ => false,
            };
            if indent.is_empty() || !closer {
                return None;
            }
            let above = (0..l)
                .rev()
                .map(|k| line_body(rope, k))
                .find(|b| !b.trim().is_empty())?;
            let width = |s: &str| {
                s.chars()
                    .map(|c| if c == '\t' { 4 } else { 1 })
                    .sum::<usize>()
            };
            if width(indent) < width(leading_ws(&above)) {
                return None;
            }
            let n = if indent.ends_with('\t') {
                1
            } else {
                indent
                    .chars()
                    .rev()
                    .take(unit.len().max(1))
                    .take_while(|c| *c == ' ')
                    .count()
            };
            let start = rope.line_to_char(l) + indent.chars().count() - n;
            Some((start..start + n, ""))
        })
        .collect();
    if let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) {
        doc.edit(cs, EditKind::Other, now);
    }
}

/// The lines each selection touches, as (first, last). A selection ending at the start of a
/// line does not touch that line. With `merge`, blocks that touch or overlap become one.
fn blocks(doc: &Document, merge: bool) -> Vec<(usize, usize)> {
    let rope = doc.rope();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for s in doc.selections().iter() {
        let r = s.range();
        let first = rope.char_to_line(r.start);
        let mut last = rope.char_to_line(r.end);
        if last > first && rope.line_to_char(last) == r.end {
            last -= 1;
        }
        match out.last_mut() {
            Some(b) if first <= b.1 || (merge && first == b.1 + 1) => b.1 = b.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

/// A language's comment syntax (§4.29): a line token, a block pair, or both. Ctrl+/ takes
/// the line token when there is one, else wraps each line in the block pair.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comments {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
}

/// The non-blank lines the selections touch, in order.
fn touched_lines(doc: &Document) -> Vec<usize> {
    let rope = doc.rope();
    blocks(doc, false)
        .into_iter()
        .flat_map(|(a, b)| a..=b)
        .filter(|&l| !line_body(rope, l).trim().is_empty())
        .collect()
}

/// The refusal when a block comment would hold one of its own markers: a closer ends it
/// early, and an opener is often the start of a comment that ends further on.
fn nested(text: &str, open: &str, close: &str) -> Option<String> {
    [close, open]
        .into_iter()
        .find(|m| text.contains(m))
        .map(|m| {
            format!("Not commented: the text already holds {m}, and block comments don't nest.")
        })
}

/// Ctrl+/: comments out every line the selections touch with `token`, or uncomments them
/// when every non-blank one already starts with it.
pub fn toggle_comment(doc: &mut Document, token: &str, now: f64) {
    let rope = doc.rope();
    let lines = touched_lines(doc);
    if lines.is_empty() {
        return;
    }
    let commented = lines
        .iter()
        .all(|&l| line_body(rope, l).trim_start().starts_with(token));
    let tok = token.chars().count();
    let min_indent = lines
        .iter()
        .map(|&l| leading_ws(&line_body(rope, l)).chars().count())
        .min()
        .unwrap_or(0);
    let add = format!("{token} ");
    let edits: Vec<(Range<usize>, &str)> = lines
        .iter()
        .map(|&l| {
            let body = line_body(rope, l);
            let start = rope.line_to_char(l);
            if commented {
                let at = start + leading_ws(&body).chars().count();
                let space = body.trim_start()[token.len()..].starts_with(' ') as usize;
                (at..at + tok + space, "")
            } else {
                (start + min_indent..start + min_indent, add.as_str())
            }
        })
        .collect();
    if let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) {
        doc.edit(cs, EditKind::Other, now);
    }
}

/// Where `open … close` sits in `text` with the spaces and line breaks around it left out,
/// as char ranges: the opener with one space after it, and the closer with one space before.
/// Text with another marker inside (`/* a */ b /* c */`) is not one comment.
fn wrapped_in(text: &str, open: &str, close: &str) -> Option<(Range<usize>, Range<usize>)> {
    let body = text.trim_start();
    let lead = text.chars().count() - body.chars().count();
    let body = body.trim_end();
    let inner = body.strip_prefix(open)?.strip_suffix(close)?;
    if inner.contains(open) || inner.contains(close) {
        return None;
    }
    let a = open.chars().count() + inner.starts_with(' ') as usize;
    let rest = &inner[(a - open.chars().count())..];
    let b = close.chars().count() + rest.ends_with(' ') as usize;
    let n = body.chars().count();
    Some((lead..lead + a, lead + n - b..lead + n))
}

/// Ctrl+/ in a language with block comments only (§4.29), as VS Code does in CSS: wraps
/// each non-blank line the selections touch in `open … close` at its indentation, or
/// unwraps them when every one is wrapped already. A line to wrap that holds `open` or
/// `close` is refused, and the whole change with it.
pub fn toggle_line_blocks(
    doc: &mut Document,
    open: &str,
    close: &str,
    now: f64,
) -> Result<(), String> {
    let rope = doc.rope();
    let lines = touched_lines(doc);
    let found: Vec<(usize, String, Option<_>)> = lines
        .into_iter()
        .map(|l| {
            let body = line_body(rope, l);
            let w = wrapped_in(&body, open, close);
            (l, body, w)
        })
        .collect();
    let unwrap = found.iter().all(|(_, _, w)| w.is_some());
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for (l, body, w) in &found {
        let start = rope.line_to_char(*l);
        match w {
            Some((a, b)) if unwrap => {
                edits.push((start + a.start..start + a.end, String::new()));
                edits.push((start + b.start..start + b.end, String::new()));
            }
            // Mixed: the wrapped lines stay as they are, the others are wrapped.
            Some(_) => {}
            None => {
                if let Some(e) = nested(body, open, close) {
                    return Err(e);
                }
                let indent = leading_ws(body).chars().count();
                let end = body.trim_end().chars().count();
                edits.push((start + indent..start + indent, format!("{open} ")));
                edits.push((start + end..start + end, format!(" {close}")));
            }
        }
    }
    if let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) {
        doc.edit(cs, EditKind::Other, now);
    }
    Ok(())
}

/// Shift+Alt+A (§4.29): wraps each selection in `open … close`, or unwraps a selection that
/// is one block comment already (the spaces and line breaks around it don't count) or is
/// the text right inside one. A caret gets an empty comment with the caret inside, and in
/// an empty one removes it. A selection to wrap that holds `open` or `close` is refused,
/// and the whole change with it.
pub fn toggle_block_comment(
    doc: &mut Document,
    open: &str,
    close: &str,
    now: f64,
) -> Result<(), String> {
    let rope = doc.rope();
    let sels: Vec<Selection> = doc.selections().iter().copied().collect();
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // Whether `s` sits in `rope` just before (`before`) or just after `at`.
    let at = |at: usize, s: &str, before: bool| {
        let n = s.chars().count();
        let r = if before {
            at.checked_sub(n).map(|a| a..at)
        } else {
            Some(at..at + n).filter(|r| r.end <= rope.len_chars())
        };
        r.filter(|r| rope.slice(r.clone()).chars().eq(s.chars()))
    };
    let (spaced_open, spaced_close) = (format!("{open} "), format!(" {close}"));
    let mut fresh = Vec::new();
    for s in &sels {
        let r = s.range();
        let text = rope.slice(r.clone()).to_string();
        // The markers just outside the selection: the text of a comment, or the caret
        // inside an empty one. Text with a marker inside is two comments, not one.
        let marked = nested(&text, open, close);
        let outside = at(r.start, &spaced_open, true)
            .or_else(|| at(r.start, open, true))
            .zip(at(r.end, &spaced_close, false).or_else(|| at(r.end, close, false)))
            .filter(|_| marked.is_none());
        fresh.push(outside.is_none() && r.is_empty());
        if let Some((a, b)) = outside {
            edits.push((a, String::new()));
            edits.push((b, String::new()));
        } else if r.is_empty() {
            edits.push((r.clone(), format!("{open}  {close}")));
        } else if let Some((a, b)) = wrapped_in(&text, open, close) {
            edits.push((r.start + a.start..r.start + a.end, String::new()));
            edits.push((r.start + b.start..r.start + b.end, String::new()));
        } else if let Some(e) = marked {
            return Err(e);
        } else {
            let body = text.trim_start();
            let lead = text.chars().count() - body.chars().count();
            let end = lead + body.trim_end().chars().count();
            edits.push((r.start + lead..r.start + lead, format!("{open} ")));
            edits.push((r.start + end..r.start + end, format!(" {close}")));
        }
    }
    let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) else {
        return Ok(());
    };
    let inside = open.chars().count() + 1;
    doc.edit_with(cs, EditKind::Other, now, |cs, _| {
        sels.iter()
            .zip(fresh)
            .map(|(s, fresh)| {
                let r = s.range();
                if fresh {
                    let at = cs.map_pos(r.start, crate::buffer::Assoc::Before);
                    return Selection::caret(at + inside);
                }
                // The selection keeps the text it had, without the markers at its ends.
                let a = cs.map_pos(r.start, crate::buffer::Assoc::After);
                let b = cs.map_pos(r.end, crate::buffer::Assoc::Before);
                if s.head >= s.anchor {
                    Selection { anchor: a, head: b }
                } else {
                    Selection { anchor: b, head: a }
                }
            })
            .collect()
    });
    Ok(())
}

/// A position as (line, char column).
fn line_col(rope: &Rope, p: usize) -> (usize, usize) {
    let l = rope.char_to_line(p);
    (l, p - rope.line_to_char(l))
}

/// (line, column) back to a position, the column clamped to the line.
fn at_line_col(rope: &Rope, (l, c): (usize, usize)) -> usize {
    let l = l.min(rope.len_lines() - 1);
    rope.line_to_char(l) + c.min(line_body(rope, l).chars().count())
}

/// Alt+Up / Alt+Down: moves the lines each selection touches past the line above or
/// below, the selections with them. Blocks already at the top or bottom stay.
pub fn move_lines(doc: &mut Document, up: bool, now: f64) {
    let rope = doc.rope();
    let nl = doc.newline();
    let n = rope.len_lines();
    let moved: Vec<(usize, usize)> = blocks(doc, true)
        .into_iter()
        .filter(|&(a, b)| if up { a > 0 } else { b + 1 < n })
        .collect();
    if moved.is_empty() {
        return;
    }
    let edits: Vec<(Range<usize>, String)> = moved
        .iter()
        .map(|&(a, b)| {
            let other = if up { a - 1 } else { b + 1 };
            let span = |l| line_span(rope, l);
            let block_text = rope.slice(span(a).start..span(b).end).to_string();
            let other_text = rope.slice(span(other)).to_string();
            let whole = if up {
                span(other).start..span(b).end
            } else {
                span(a).start..span(other).end
            };
            // The last line has no break: the one that ends up last loses it.
            let text = if up {
                if block_text.ends_with('\n') {
                    format!("{block_text}{other_text}")
                } else {
                    format!(
                        "{block_text}{nl}{}",
                        other_text.trim_end_matches(['\n', '\r'])
                    )
                }
            } else if other_text.ends_with('\n') {
                format!("{other_text}{block_text}")
            } else {
                format!(
                    "{other_text}{nl}{}",
                    block_text.trim_end_matches(['\n', '\r'])
                )
            };
            (whole, text)
        })
        .collect();
    let Some(cs) = ChangeSet::replace(
        rope.len_chars(),
        edits.iter().map(|(r, t)| (r.clone(), t.as_str())),
    ) else {
        return;
    };
    let sels: Vec<Selection> = doc.selections().iter().copied().collect();
    let shift = |(l, c): (usize, usize)| {
        let inside = moved.iter().any(|&(a, b)| (a..=b).contains(&l));
        match (inside, up) {
            (true, true) => (l - 1, c),
            (true, false) => (l + 1, c),
            _ => (l, c),
        }
    };
    let before: Vec<_> = sels
        .iter()
        .map(|s| {
            (
                shift(line_col(rope, s.anchor)),
                shift(line_col(rope, s.head)),
            )
        })
        .collect();
    doc.edit_with(cs, EditKind::Other, now, |_, next| {
        before
            .iter()
            .map(|&(a, h)| Selection {
                anchor: at_line_col(next, a),
                head: at_line_col(next, h),
            })
            .collect()
    });
}

/// Shift+Alt+Up / Shift+Alt+Down: copies the lines each selection touches above or below
/// them. The selections land on the copy below for Down, and stay on the upper copy for Up.
pub fn copy_lines(doc: &mut Document, up: bool, now: f64) {
    let rope = doc.rope();
    let nl = doc.newline();
    let bs = blocks(doc, true);
    let edits: Vec<(Range<usize>, String)> = bs
        .iter()
        .map(|&(a, b)| {
            let start = line_span(rope, a).start;
            let text = rope.slice(start..line_span(rope, b).end).to_string();
            let text = if text.ends_with('\n') {
                text
            } else {
                format!("{text}{nl}")
            };
            (start..start, text)
        })
        .collect();
    let Some(cs) = ChangeSet::replace(
        rope.len_chars(),
        edits.iter().map(|(r, t)| (r.clone(), t.as_str())),
    ) else {
        return;
    };
    // Lines added above each position: every block copied before it, plus its own block
    // for Down.
    let sels: Vec<(usize, usize, usize, usize)> = doc
        .selections()
        .iter()
        .map(|s| {
            let (al, ac) = line_col(rope, s.anchor);
            let (hl, hc) = line_col(rope, s.head);
            (al, ac, hl, hc)
        })
        .collect();
    let added = |l: usize| -> usize {
        bs.iter()
            .filter(|&&(a, b)| b < l || (!up && (a..=b).contains(&l)))
            .map(|&(a, b)| b - a + 1)
            .sum()
    };
    doc.edit_with(cs, EditKind::Other, now, |_, next| {
        sels.iter()
            .map(|&(al, ac, hl, hc)| Selection {
                anchor: at_line_col(next, (al + added(al), ac)),
                head: at_line_col(next, (hl + added(hl), hc)),
            })
            .collect()
    });
}

/// Ctrl+Shift+K: deletes the lines the selections touch. Each caret keeps its column on the
/// line that comes up.
pub fn delete_lines(doc: &mut Document, now: f64) {
    let rope = doc.rope();
    let bs = blocks(doc, true);
    let edits: Vec<(Range<usize>, &str)> = bs
        .iter()
        .map(|&(a, b)| {
            let mut r = line_span(rope, a).start..line_span(rope, b).end;
            // The last line has no break to take: take the one before it instead.
            if b + 1 >= rope.len_lines() && a > 0 {
                r.start = line_span(rope, a - 1).end - line_break_len(rope, a - 1);
            }
            (r, "")
        })
        .collect();
    let Some(cs) = ChangeSet::replace(rope.len_chars(), edits) else {
        return;
    };
    let carets: Vec<(usize, usize)> = doc
        .selections()
        .iter()
        .map(|s| {
            let (l, c) = line_col(rope, s.head);
            let removed: usize = bs
                .iter()
                .filter(|&&(_, b)| b < l)
                .map(|&(a, b)| b - a + 1)
                .sum();
            let first = bs
                .iter()
                .find(|&&(a, b)| (a..=b).contains(&l))
                .map_or(l, |&(a, _)| a);
            (first - removed.min(first), c)
        })
        .collect();
    doc.edit_with(cs, EditKind::Other, now, |_, next| {
        carets
            .iter()
            .map(|&lc| Selection::caret(at_line_col(next, lc)))
            .collect()
    });
}

fn line_break_len(rope: &Rope, l: usize) -> usize {
    let s = line_span(rope, l);
    let text = rope.slice(s);
    let n = text.len_chars();
    match (n >= 2).then(|| (text.char(n - 2), text.char(n - 1))) {
        Some(('\r', '\n')) => 2,
        _ if n >= 1 && matches!(text.char(n - 1), '\n' | '\r') => 1,
        _ => 0,
    }
}

/// Ctrl+L and triple-click: each selection grows to the whole lines it touches, line break
/// included; pressed again, one more line.
pub fn select_lines(doc: &mut Document) {
    let rope = doc.rope();
    let out: Vec<Selection> = doc
        .selections()
        .iter()
        .map(|s| {
            let r = s.range();
            let first = rope.char_to_line(r.start);
            let start = rope.line_to_char(first);
            let mut last = rope.char_to_line(r.end);
            let ends_at_line_start = last > first && rope.line_to_char(last) == r.end;
            // Already whole lines: take the next one too. Otherwise a selection ending at a
            // line's start doesn't touch that line.
            if ends_at_line_start && r.start != start {
                last -= 1;
            }
            Selection {
                anchor: start,
                head: line_span(rope, last).end,
            }
        })
        .collect();
    let primary = doc.selections().primary_index();
    doc.set_selections(crate::buffer::Selections::new(out, primary));
}

/// The selections with `added` put in, as the primary.
fn with_primary(doc: &mut Document, added: Selection) {
    let mut all: Vec<Selection> = doc.selections().iter().copied().collect();
    all.push(added);
    let n = all.len() - 1;
    doc.set_selections(crate::buffer::Selections::new(all, n));
}

/// Alt+Click: one more caret at `at`.
pub fn add_caret(doc: &mut Document, at: usize) {
    with_primary(doc, Selection::caret(at));
}

/// Ctrl+Alt+Up / Down: a caret on the line above the first selection, or below the last. Its
/// char column is that of the caret the run started from (the last one for Up, the first for
/// Down), so a short line in between doesn't pull it in. It becomes the primary.
/// shortcut: the column counts chars, so tabs and wide chars put it off visually; use the
/// view's x if that bothers.
pub fn add_caret_line(doc: &mut Document, up: bool) {
    let rope = doc.rope();
    let sels: Vec<&Selection> = doc.selections().iter().collect();
    let from = if up { sels[sels.len() - 1] } else { sels[0] };
    let (_, col) = line_col(rope, from.head);
    let line = if up {
        let first = rope.char_to_line(sels[0].head);
        let Some(l) = first.checked_sub(1) else {
            return;
        };
        l
    } else {
        let last = rope.char_to_line(sels[sels.len() - 1].head);
        if last + 1 >= rope.len_lines() {
            return;
        }
        last + 1
    };
    let at = at_line_col(rope, (line, col));
    with_primary(doc, Selection::caret(at));
}

/// The word around `p` (word chars only), if `p` touches one.
fn word_around(rope: &Rope, p: usize) -> Option<Range<usize>> {
    let len = rope.len_chars();
    let mut a = p;
    while a > 0 && is_word(rope.char(a - 1)) {
        a -= 1;
    }
    let mut b = p;
    while b < len && is_word(rope.char(b)) {
        b += 1;
    }
    (a < b).then_some(a..b)
}

/// Ctrl+D: a lone caret selects its word. Then each press adds the next occurrence of the
/// primary's text after it, wrapping round, as the new primary. `false` once every
/// occurrence is selected.
pub fn add_next_occurrence(doc: &mut Document) -> bool {
    let rope = doc.rope();
    let primary = doc.selections().primary();
    if primary.range().is_empty() {
        let Some(w) = word_around(rope, primary.head) else {
            return false;
        };
        let mut all: Vec<Selection> = doc.selections().iter().copied().collect();
        let i = doc.selections().primary_index();
        all[i] = Selection {
            anchor: w.start,
            head: w.end,
        };
        doc.set_selections(crate::buffer::Selections::new(all, i));
        return true;
    }
    let needle = rope.slice(primary.range()).to_string();
    let text = rope.to_string();
    let from = rope.char_to_byte(primary.range().end);
    let found = text[from..]
        .find(&needle)
        .map(|b| b + from)
        .or_else(|| text[..from].find(&needle));
    let Some(b) = found else { return false };
    let start = rope.byte_to_char(b);
    let r = start..start + needle.chars().count();
    if doc.selections().iter().any(|s| s.range() == r) {
        return false;
    }
    with_primary(
        doc,
        Selection {
            anchor: r.start,
            head: r.end,
        },
    );
    true
}

/// Ctrl+Shift+L: every occurrence of the primary's text, or of the word at a lone caret.
pub fn select_all_occurrences(doc: &mut Document) {
    let rope = doc.rope();
    let primary = doc.selections().primary();
    let range = if primary.range().is_empty() {
        match word_around(rope, primary.head) {
            Some(w) => w,
            None => return,
        }
    } else {
        primary.range()
    };
    let needle = rope.slice(range.clone()).to_string();
    let text = rope.to_string();
    let n = needle.chars().count();
    let mut out = Vec::new();
    let mut primary_at = 0;
    let mut from = 0;
    while let Some(b) = text[from..].find(&needle) {
        let start = rope.byte_to_char(from + b);
        if start == range.start {
            primary_at = out.len();
        }
        out.push(Selection {
            anchor: start,
            head: start + n,
        });
        from += b + needle.len().max(1);
    }
    doc.set_selections(crate::buffer::Selections::new(out, primary_at));
}

/// Esc with several selections: only the primary stays. `false` when there was one.
pub fn keep_primary(doc: &mut Document) -> bool {
    if doc.selections().iter().count() < 2 {
        return false;
    }
    let p = doc.selections().primary();
    doc.set_selections(crate::buffer::Selections::single(p));
    true
}

/// A snippet's tab stops once it is in the text (§4.28): Tab selects the next one and
/// Shift+Tab the one before, until the last is reached or the caret leaves the snippet.
pub struct Stops {
    /// Each stop's char ranges (several when the snippet repeats its number), in Tab
    /// order. The last is where the snippet ends.
    groups: Vec<Vec<Range<usize>>>,
    /// The stop the selections were last put on.
    cur: usize,
    /// The document revision the ranges are mapped to.
    rev: u64,
}

impl Stops {
    /// Selects the first of `stops`, the ranges within a snippet that starts at char
    /// `base`. With more than one stop, it returns what Tab goes on with.
    pub fn start(doc: &mut Document, base: usize, stops: Vec<Vec<Range<usize>>>) -> Option<Self> {
        let at = |r: Range<usize>| r.start + base..r.end + base;
        let groups = stops
            .into_iter()
            .map(|g| g.into_iter().map(at).collect())
            .collect();
        let s = Stops {
            groups,
            cur: 0,
            rev: doc.revision(),
        };
        s.select(doc);
        (s.groups.len() > 1).then_some(s)
    }

    fn select(&self, doc: &mut Document) {
        let sels = self.groups[self.cur].iter().map(|r| Selection {
            anchor: r.start,
            head: r.end,
        });
        doc.set_selections(Selections::new(sels.collect(), 0));
    }

    /// Maps the stops through the document's changes since the last call. `false` when the
    /// snippet is left behind: the primary caret is outside it, its text is gone (an undo),
    /// or the changes are no longer known.
    pub fn sync(&mut self, doc: &Document) -> bool {
        let Some(changes) = doc.changes_since(self.rev) else {
            return false;
        };
        for cs in changes {
            for (i, g) in self.groups.iter_mut().enumerate() {
                for r in g {
                    // Typing grows the stop it is in, and pushes the others along.
                    let (a, b) = if i == self.cur {
                        (Assoc::Before, Assoc::After)
                    } else if r.start == r.end {
                        (Assoc::After, Assoc::After)
                    } else {
                        (Assoc::After, Assoc::Before)
                    };
                    let start = cs.map_pos(r.start, a);
                    *r = start..cs.map_pos(r.end, b).max(start);
                }
            }
        }
        self.rev = doc.revision();
        let all = || self.groups.iter().flatten();
        let lo = all().map(|r| r.start).min().unwrap_or(0);
        let hi = all().map(|r| r.end).max().unwrap_or(0);
        lo < hi && (lo..=hi).contains(&doc.selections().primary().head)
    }

    /// Tab, or Shift+Tab (`back`): selects the next stop, or the one before. `false` when
    /// the snippet is left behind ([`Stops::sync`]): the key then does its usual work.
    pub fn step(&mut self, doc: &mut Document, back: bool) -> bool {
        if !self.sync(doc) {
            return false;
        }
        let next = if back {
            self.cur.checked_sub(1)
        } else {
            Some(self.cur + 1)
        };
        if let Some(n) = next.filter(|n| *n < self.groups.len()) {
            self.cur = n;
            self.select(doc);
        }
        true
    }

    /// Whether the last stop is reached: the snippet is done.
    pub fn done(&self) -> bool {
        self.cur + 1 >= self.groups.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document from text with `|` marking carets (and `[`…`]` a selection, anchor first).
    fn doc(marked: &str) -> Document {
        let mut text = String::new();
        let mut sels = Vec::new();
        let mut anchor = None;
        for c in marked.chars() {
            let at = text.chars().count();
            match c {
                '|' => sels.push(Selection::caret(at)),
                '«' => anchor = Some(at),
                '»' => sels.push(Selection {
                    anchor: anchor.take().unwrap(),
                    head: at,
                }),
                _ => text.push(c),
            }
        }
        let mut d = Document::new(&text);
        d.set_selections(Selections::new(sels, 0));
        d
    }

    /// The text with carets and selections marked back in.
    fn shown(d: &Document) -> String {
        let mut marks: Vec<(usize, char)> = Vec::new();
        for s in d.selections().iter() {
            if s.anchor == s.head {
                marks.push((s.head, '|'));
            } else {
                marks.push((s.anchor, '«'));
                marks.push((s.head, '»'));
            }
        }
        marks.sort_by_key(|(p, c)| (*p, *c == '|'));
        let mut out = String::new();
        let chars: Vec<char> = d.rope().chars().collect();
        let mut m = marks.iter().peekable();
        for (i, c) in chars.iter().enumerate() {
            while let Some((p, mk)) = m.peek() {
                if *p == i {
                    out.push(*mk);
                    m.next();
                } else {
                    break;
                }
            }
            out.push(*c);
        }
        for (_, mk) in m {
            out.push(*mk);
        }
        out
    }

    #[test]
    fn indent_unit_from_the_file() {
        assert_eq!(indent_unit(&Rope::from_str("a\n\tb\n")), "\t");
        assert_eq!(indent_unit(&Rope::from_str("a\n  b\n    c\n")), "  ");
        assert_eq!(
            indent_unit(&Rope::from_str("a\n    b\n        c\n")),
            "    "
        );
        assert_eq!(indent_unit(&Rope::from_str("a\nb\n")), "\t");
        // A file with no indentation yet takes the default; an indented one keeps its own.
        assert_eq!(indent_unit_or(&Rope::from_str("a\nb\n"), "    "), "    ");
        assert_eq!(indent_unit_or(&Rope::from_str(""), "  "), "  ");
        assert_eq!(indent_unit_or(&Rope::from_str("a\n\tb\n"), "  "), "\t");
    }

    #[test]
    fn save_tidies_line_ends_and_the_last_line() {
        // Spaces and tabs at line ends go; each line break stays the kind it was.
        assert_eq!(
            tidied("a  \r\n\tb\t \n\n  c ", true, false),
            "a\r\n\tb\n\n  c"
        );
        assert_eq!(tidied("a  \nb", false, false), "a  \nb", "nothing asked");
        // The last line gets a break of the file's own kind; one that has it gets no other.
        assert_eq!(tidied("a\r\nb", false, true), "a\r\nb\r\n");
        assert_eq!(tidied("a\nb ", true, true), "a\nb\n");
        assert_eq!(tidied("a\n", true, true), "a\n");
        assert_eq!(tidied("", true, true), "", "an empty file stays empty");
    }

    #[test]
    fn enter_keeps_and_deepens_indentation() {
        let cases = [
            ("\tlocal x = 1|", "\tlocal x = 1\n\t|"),
            ("if x then|", "if x then\n\t|"),
            ("\tfor i = 1, 3 do|", "\tfor i = 1, 3 do\n\t\t|"),
            ("local f = function(a)|", "local f = function(a)\n\t|"),
            ("if x then return end|", "if x then return end\n|"),
            ("-- then|", "-- then\n|"),
            ("local s = \"do|", "local s = \"do\n|"),
            ("t = {|}", "t = {\n\t|\n}"),
            ("\tf(|)", "\tf(\n\t\t|\n\t)"),
            ("a|\nb|", "a\n|\nb\n|"),
        ];
        for (input, want) in cases {
            let mut d = doc(input);
            newline(&mut d, Indent::Luau, 0.0);
            assert_eq!(shown(&d), want, "{input:?}");
        }
        let mut d = Document::new("if x then\r\nend");
        d.set_selections(Selections::single(Selection::caret(9)));
        newline(&mut d, Indent::Luau, 0.0);
        assert_eq!(d.text(), "if x then\r\n\t\r\nend", "the file's line ending");
    }

    #[test]
    fn closers_dedent_once() {
        let mut d = doc("if x then\n\tprint(1)\n\ten|");
        d.insert("d", 0.0);
        dedent_closer(&mut d, Indent::Luau, 0.0);
        assert_eq!(shown(&d), "if x then\n\tprint(1)\nend|");
        // Already out: a second closer below doesn't go further than the line above allows.
        let mut d = doc("if x then\n\tif y then\n\tend\n\ten|");
        d.insert("d", 0.0);
        dedent_closer(&mut d, Indent::Luau, 0.0);
        assert_eq!(shown(&d), "if x then\n\tif y then\n\tend\nend|");
        let mut d = doc("\tlocal ok = 1\n\tlocal endx|");
        dedent_closer(&mut d, Indent::Luau, 0.0);
        assert_eq!(
            shown(&d),
            "\tlocal ok = 1\n\tlocal endx|",
            "not just a closer"
        );
        let mut d = doc("{\n    a,\n    }|");
        dedent_closer(&mut d, Indent::Luau, 0.0);
        assert_eq!(shown(&d), "{\n    a,\n}|");
    }

    #[test]
    fn tab_steps_through_a_snippets_stops() {
        // `for i = 1, 10 do … end`, inserted at char 2: its stops are `i`, `1`, `10`, `$0`.
        let mut d = Document::new("  for i = 1, 10 do\n\t\nend\n");
        let stops = vec![vec![4..5], vec![8..9], vec![11..13], vec![18..18]];
        let mut s = Stops::start(&mut d, 2, stops).expect("more than one stop");
        assert_eq!(shown(&d), "  for «i» = 1, 10 do\n\t\nend\n");
        // Typing replaces the stop; the others move along.
        d.insert("n", 0.0);
        d.insert("o", 0.0);
        assert!(s.step(&mut d, false));
        assert_eq!(shown(&d), "  for no = «1», 10 do\n\t\nend\n");
        assert!(s.step(&mut d, true), "Shift+Tab goes back");
        assert_eq!(
            shown(&d),
            "  for «no» = 1, 10 do\n\t\nend\n",
            "what was typed"
        );
        assert!(s.step(&mut d, true) && !s.done(), "the first stop stays");
        assert!(s.step(&mut d, false) && s.step(&mut d, false));
        assert_eq!(shown(&d), "  for no = 1, «10» do\n\t\nend\n");
        assert!(s.step(&mut d, false) && s.done());
        assert_eq!(shown(&d), "  for no = 1, 10 do\n\t|\nend\n");

        // A repeated number is typed at every place at once.
        let mut d = Document::new("a = a + 1");
        let mut s = Stops::start(&mut d, 0, vec![vec![0..1, 4..5], vec![9..9]]).unwrap();
        d.insert("x", 0.0);
        assert_eq!(d.text(), "x = x + 1");
        // The caret outside the snippet, or its text undone, leaves it behind.
        d.set_selections(Selections::single(Selection::caret(9)));
        assert!(s.sync(&d), "the end is still inside");
        let mut d = Document::new("f(x) tail");
        let mut s = Stops::start(&mut d, 0, vec![vec![2..3], vec![4..4]]).unwrap();
        d.set_selections(Selections::single(Selection::caret(8)));
        assert!(!s.step(&mut d, false), "Tab is Tab again");
        // One stop only is no session: the caret just goes there.
        let mut d = Document::new("print()");
        assert!(Stops::start(&mut d, 0, vec![vec![6..6]]).is_none());
        assert_eq!(shown(&d), "print(|)");
    }

    /// Luau's keywords mean nothing in another language's file.
    #[test]
    fn other_languages_indent_by_brackets_and_colons() {
        let cases = [
            ("the work we do|", Indent::Brackets, "the work we do\n|"),
            ("\tif (x) {|}", Indent::Brackets, "\tif (x) {\n\t\t|\n\t}"),
            ("items = [|", Indent::Brackets, "items = [\n\t|"),
            ("def f():|", Indent::Brackets, "def f():\n|"),
            ("def f():|", Indent::Colon, "def f():\n\t|"),
            ("    x = 1|", Indent::Colon, "    x = 1\n    |"),
        ];
        for (input, lang, want) in cases {
            let mut d = doc(input);
            newline(&mut d, lang, 0.0);
            assert_eq!(shown(&d), want, "{input:?}");
        }
        let mut d = doc("fn f() {\n\tthe end\n\tend|");
        dedent_closer(&mut d, Indent::Brackets, 0.0);
        assert_eq!(shown(&d), "fn f() {\n\tthe end\n\tend|", "`end` is a word");
        let mut d = doc("fn f() {\n\tg();\n\t}|");
        dedent_closer(&mut d, Indent::Brackets, 0.0);
        assert_eq!(shown(&d), "fn f() {\n\tg();\n}|");
        // An apostrophe is no string here: the view's tokens say what is text.
        let (code, text): (&dyn Fn(usize) -> bool, &dyn Fn(usize) -> bool) =
            (&|_| false, &|_| true);
        let mut d = doc("fn f<'a>|");
        assert!(type_char(&mut d, '(', 0.0, Some(code)));
        assert_eq!(shown(&d), "fn f<'a>(|)");
        let mut d = doc("// see |");
        assert!(
            !type_char(&mut d, '(', 0.0, Some(text)),
            "no pair in a comment"
        );
    }

    #[test]
    fn pairs_wrap_and_step_over() {
        let cases = [
            ("f|", '(', "f(|)"),
            ("f(|)", ')', "f()|"),
            ("|x", '(', "(|x"),
            ("«ab»", '"', "\"«ab»\""),
            ("don|", '\'', "don'|"),
            ("s = \"a|\"", '"', "s = \"a\"|"),
            ("-- note|", '(', "-- note(|"),
            ("x = |", '{', "x = {|}"),
        ];
        for (input, c, want) in cases {
            let mut d = doc(input);
            if !type_char(&mut d, c, 0.0, None) {
                d.insert(&c.to_string(), 0.0);
            }
            assert_eq!(shown(&d), want, "{input:?} + {c:?}");
        }
        let code = |_| false;
        let r = Rope::from_str("f(a[1], {b})");
        assert_eq!(
            matching_bracket(&r, 2, code),
            Some((1, 11)),
            "after the `(`"
        );
        assert_eq!(
            matching_bracket(&r, 12, code),
            Some((1, 11)),
            "after the `)`"
        );
        assert_eq!(matching_bracket(&r, 6, code), Some((3, 5)), "after the `]`");
        assert_eq!(matching_bracket(&r, 0, code), None);
        assert_eq!(matching_bracket(&Rope::from_str("(()"), 1, code), None);
        // A bracket in a string pairs with one in that string, not with the code's.
        let r = Rope::from_str("f(\"(\", x)");
        let text = |p: usize| (2..=4).contains(&p);
        assert_eq!(
            matching_bracket(&r, 2, text),
            Some((1, 8)),
            "past the string's"
        );
        assert_eq!(matching_bracket(&r, 9, text), Some((1, 8)));
        assert_eq!(
            matching_bracket(&r, 4, text),
            None,
            "the string's has no partner"
        );
        assert_eq!(matching_bracket(&r, 2, code), None, "what it did before");
        assert!(in_empty_pair(&Rope::from_str("f()"), 2));
        assert!(!in_empty_pair(&Rope::from_str("f(x)"), 2));
        // One undo step.
        let mut d = doc("f|");
        type_char(&mut d, '(', 0.0, None);
        d.undo();
        assert_eq!(shown(&d), "f|");
    }

    #[test]
    fn comments_toggle_at_the_shallowest_indent() {
        let mut d = doc("«\tlocal a = 1\n\n\t\tlocal b = 2»\n");
        toggle_comment(&mut d, "--", 0.0);
        assert_eq!(d.text(), "\t-- local a = 1\n\n\t-- \tlocal b = 2\n");
        toggle_comment(&mut d, "--", 0.0);
        assert_eq!(d.text(), "\tlocal a = 1\n\n\t\tlocal b = 2\n");
        let mut d = doc("--x|\n");
        toggle_comment(&mut d, "--", 0.0);
        assert_eq!(d.text(), "x\n");
    }

    /// Ctrl+/ in a block-only language (§4.29): each line wrapped at its indentation, then
    /// unwrapped; one undo step; CRLF kept; a selection ending at column 0 leaves that line.
    #[test]
    fn block_only_languages_wrap_each_line() {
        let block = |d: &mut Document| toggle_line_blocks(d, "/*", "*/", 0.0);
        let mut d = doc("«a { }\r\n\r\n  b: 1;  \r\n»c\r\n");
        block(&mut d).unwrap();
        assert_eq!(d.text(), "/* a { } */\r\n\r\n  /* b: 1; */  \r\nc\r\n");
        block(&mut d).unwrap();
        assert_eq!(d.text(), "a { }\r\n\r\n  b: 1;  \r\nc\r\n");
        block(&mut d).unwrap();
        d.undo();
        assert_eq!(d.text(), "a { }\r\n\r\n  b: 1;  \r\nc\r\n", "one undo step");
        // Mixed lines: the unwrapped ones are wrapped, the wrapped ones stay.
        let mut d = doc("«<!-- a -->\nb»");
        toggle_line_blocks(&mut d, "<!--", "-->", 0.0).unwrap();
        assert_eq!(d.text(), "<!-- a -->\n<!-- b -->");
        // Multi-caret: each caret's line.
        let mut d = doc("a|\nb\nc|");
        block(&mut d).unwrap();
        assert_eq!(d.text(), "/* a */\nb\n/* c */");
        // A line holding the closer is refused, and nothing changes.
        let mut d = doc("«a */ b\nc»");
        assert!(block(&mut d).unwrap_err().contains("*/"));
        assert_eq!(d.text(), "a */ b\nc");
        // Two comments on one line are not one to unwrap; the first line of a comment
        // that ends further on is not wrapped either.
        for text in ["/* a */ b /* c */", "/* start\n   a */"] {
            let mut d = doc(&format!("«{text}»"));
            assert!(block(&mut d).unwrap_err().contains("don't nest"), "{text}");
            assert_eq!(d.text(), text);
        }
        let mut d = doc("«<!-- a --> <p/> <!-- b -->»");
        assert!(toggle_line_blocks(&mut d, "<!--", "-->", 0.0).is_err());
        // `/**/` and `/* */` unwrap to nothing.
        let mut d = doc("«/**/\n/* */»");
        block(&mut d).unwrap();
        assert_eq!(d.text(), "\n");
    }

    /// Shift+Alt+A (§4.29): the exact selection is wrapped and stays on its text; again
    /// unwraps; a caret gets an empty comment with the caret inside; the closer inside a
    /// selection is refused.
    #[test]
    fn block_comment_wraps_the_selection() {
        let block = |d: &mut Document| toggle_block_comment(d, "/*", "*/", 0.0);
        let mut d = doc("f(«a, b»)");
        block(&mut d).unwrap();
        assert_eq!(shown(&d), "f(/* «a, b» */)");
        block(&mut d).unwrap();
        assert_eq!(shown(&d), "f(«a, b»)");
        // The whole comment selected unwraps too, line breaks around it ignored.
        let mut d = doc("«/* x */\r\n»y");
        block(&mut d).unwrap();
        assert_eq!(d.text(), "x\r\ny");
        // Carets and a selection at once, one undo step.
        let mut d = doc("a| «b» c|");
        block(&mut d).unwrap();
        assert_eq!(shown(&d), "a/* | */ /* «b» */ c/* | */");
        // Again: the carets are in empty comments and the selection's text in one.
        block(&mut d).unwrap();
        assert_eq!(shown(&d), "a| «b» c|");
        block(&mut d).unwrap();
        d.undo();
        assert_eq!(d.text(), "a b c");
        // A closer inside: refused, nothing changes.
        let mut d = doc("«a */ b» «c»");
        assert!(block(&mut d).is_err());
        assert_eq!(d.text(), "a */ b c");
        // Two comments selected, or the text between them, are not one comment: refused.
        for text in [
            "«/* header */\nint x;\n/* footer */»",
            "/* «a */ /* b» */",
            "«x /* a»",
        ] {
            let mut d = doc(text);
            let before = d.text();
            assert!(block(&mut d).unwrap_err().contains("don't nest"), "{text}");
            assert_eq!(d.text(), before);
        }
    }

    #[test]
    fn lines_move_copy_and_delete() {
        let mut d = doc("a\nb|\nc");
        move_lines(&mut d, true, 0.0);
        assert_eq!(shown(&d), "b|\na\nc");
        move_lines(&mut d, true, 0.0);
        assert_eq!(shown(&d), "b|\na\nc", "already at the top");
        let mut d = doc("a\nb|\nc");
        move_lines(&mut d, false, 0.0);
        assert_eq!(shown(&d), "a\nc\nb|", "the last line keeps no break");
        let mut d = doc("a\r\nb\r\nc|");
        move_lines(&mut d, true, 0.0);
        assert_eq!(d.text(), "a\r\nc\r\nb");
        // Two carets on adjacent lines move as one block.
        let mut d = doc("x\na|\nb|\ny");
        move_lines(&mut d, false, 0.0);
        assert_eq!(shown(&d), "x\ny\na|\nb|");
        d.undo();
        assert_eq!(shown(&d), "x\na|\nb|\ny", "one undo step");

        let mut d = doc("a|\nb");
        copy_lines(&mut d, false, 0.0);
        assert_eq!(shown(&d), "a\na|\nb");
        let mut d = doc("a\nb|");
        copy_lines(&mut d, true, 0.0);
        assert_eq!(shown(&d), "a\nb|\nb");

        let mut d = doc("a\nbb|b\nc");
        delete_lines(&mut d, 0.0);
        assert_eq!(shown(&d), "a\nc|");
        let mut d = doc("a\nb|");
        delete_lines(&mut d, 0.0);
        assert_eq!(shown(&d), "a|");
    }

    #[test]
    fn carets_and_occurrences() {
        let mut d = doc("ab|c\nx\nlonger");
        add_caret_line(&mut d, false);
        add_caret_line(&mut d, false);
        assert_eq!(shown(&d), "ab|c\nx|\nlo|nger");
        assert_eq!(
            d.selections().primary().head,
            8,
            "the new caret is the primary"
        );
        add_caret_line(&mut d, false);
        assert_eq!(d.selections().iter().count(), 3, "no line below");
        assert!(keep_primary(&mut d));
        assert_eq!(shown(&d), "abc\nx\nlo|nger");
        assert!(!keep_primary(&mut d));

        let mut d = doc("foo bar fo|o foo");
        assert!(add_next_occurrence(&mut d));
        assert_eq!(shown(&d), "foo bar «foo» foo");
        assert!(add_next_occurrence(&mut d));
        assert_eq!(shown(&d), "foo bar «foo» «foo»");
        assert!(add_next_occurrence(&mut d), "wraps round");
        assert_eq!(shown(&d), "«foo» bar «foo» «foo»");
        assert!(!add_next_occurrence(&mut d), "all of them");
        // Typing at every one is one undo step.
        d.insert("x", 0.0);
        assert_eq!(d.text(), "x bar x x");
        d.undo();
        assert_eq!(d.text(), "foo bar foo foo");

        let mut d = doc("a = a + a|");
        select_all_occurrences(&mut d);
        assert_eq!(shown(&d), "«a» = «a» + «a»");
        add_caret(&mut d, 2);
        assert_eq!(d.selections().iter().count(), 4);
    }

    /// N carets typing make the same text as N independent inserts (roadmap M7).
    #[test]
    fn many_carets_type_like_independent_inserts() {
        let mut seed = 0x9e37_79b9_u64;
        let mut rand = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..200 {
            let len = 1 + rand(40);
            let text: String = (0..len)
                .map(|_| ['a', 'b', '\n', 'é', '😀'][rand(5)])
                .collect();
            let n = text.chars().count();
            let mut carets: Vec<usize> = (0..1 + rand(6)).map(|_| rand(n + 1)).collect();
            carets.sort();
            carets.dedup();
            let typed = ["x", "yz", "\n", "😀"][rand(4)];
            let mut d = Document::new(&text);
            d.set_selections(Selections::new(
                carets.iter().map(|&c| Selection::caret(c)).collect(),
                0,
            ));
            d.insert(typed, 0.0);
            // The same inserts one at a time, last first so earlier offsets hold.
            let mut want: Vec<char> = text.chars().collect();
            for &c in carets.iter().rev() {
                for (k, ch) in typed.chars().enumerate() {
                    want.insert(c + k, ch);
                }
            }
            assert_eq!(
                d.text(),
                want.into_iter().collect::<String>(),
                "{text:?} {carets:?}"
            );
            let k = typed.chars().count();
            let heads: Vec<usize> = d.selections().iter().map(|s| s.head).collect();
            let want_heads: Vec<usize> = carets
                .iter()
                .enumerate()
                .map(|(i, &c)| c + k * (i + 1))
                .collect();
            assert_eq!(heads, want_heads);
        }
    }

    #[test]
    fn select_lines_grows() {
        let mut d = doc("a\nb|b\nc");
        select_lines(&mut d);
        assert_eq!(shown(&d), "a\n«bb\n»c");
        select_lines(&mut d);
        assert_eq!(shown(&d), "a\n«bb\nc»");
    }
}
