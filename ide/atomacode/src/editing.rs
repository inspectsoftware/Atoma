//! Editing beyond plain typing (roadmap M7, design §4.29): auto-indent, Luau dedent,
//! bracket and quote pairs, comment toggle, and line commands. Each works on every
//! selection at once and is one undo step.

use std::ops::Range;

use ropey::Rope;

use crate::buffer::{ChangeSet, Document, EditKind, Selection};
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

/// The indentation a file uses: a tab, or 2 or 4 spaces, from how its first 2,000 lines
/// step in. A file with no indentation yet gets a tab (StyLua's default).
pub fn indent_unit(rope: &Rope) -> &'static str {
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
    if tabs >= two + four {
        "\t"
    } else if two > four {
        "  "
    } else {
        "    "
    }
}

/// The Luau tokens of one line's text.
fn tokens(line: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    luau::lex_line(line, &mut LexState::default(), &mut out);
    out
}

/// Whether a line ending at the caret opens a Luau block: its last block keyword is
/// `function`, `then`, `do`, `else` or `repeat` with no `end` or `until` after it, or it
/// ends with an open bracket. Comments and strings don't count.
fn opens_block(before: &str) -> bool {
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
pub fn newline(doc: &mut Document, now: f64) {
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
        let deeper = split || opens_block(&before);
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
pub fn type_char(doc: &mut Document, c: char, now: f64) -> bool {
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
                if free && quote_ok && !in_text(&before) {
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
/// outline (§4.29).
/// shortcut: brackets inside strings and comments count too; use the lexer's tokens if that
/// misleads in real code.
pub fn matching_bracket(rope: &Rope, caret: usize) -> Option<(usize, usize)> {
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
    let mut depth = 0usize;
    if forward {
        for (i, ch) in rope.chars_at(at).enumerate().take(MATCH_REACH) {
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

/// After typing a char: a line that now reads only `end`, `else`, `until` or a closing
/// bracket, and is indented at least as deep as the line above, steps out by one unit.
pub fn dedent_closer(doc: &mut Document, now: f64) {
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
            if indent.is_empty()
                || !matches!(body.trim(), "end" | "else" | "until" | "}" | ")" | "]")
            {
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

/// Ctrl+/: comments out every line the selections touch with `token`, or uncomments them
/// when every non-blank one already starts with it.
pub fn toggle_comment(doc: &mut Document, token: &str, now: f64) {
    let rope = doc.rope();
    let lines: Vec<usize> = blocks(doc, false)
        .into_iter()
        .flat_map(|(a, b)| a..=b)
        .filter(|&l| !line_body(rope, l).trim().is_empty())
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Selections;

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
            newline(&mut d, 0.0);
            assert_eq!(shown(&d), want, "{input:?}");
        }
        let mut d = Document::new("if x then\r\nend");
        d.set_selections(Selections::single(Selection::caret(9)));
        newline(&mut d, 0.0);
        assert_eq!(d.text(), "if x then\r\n\t\r\nend", "the file's line ending");
    }

    #[test]
    fn closers_dedent_once() {
        let mut d = doc("if x then\n\tprint(1)\n\ten|");
        d.insert("d", 0.0);
        dedent_closer(&mut d, 0.0);
        assert_eq!(shown(&d), "if x then\n\tprint(1)\nend|");
        // Already out: a second closer below doesn't go further than the line above allows.
        let mut d = doc("if x then\n\tif y then\n\tend\n\ten|");
        d.insert("d", 0.0);
        dedent_closer(&mut d, 0.0);
        assert_eq!(shown(&d), "if x then\n\tif y then\n\tend\nend|");
        let mut d = doc("\tlocal ok = 1\n\tlocal endx|");
        dedent_closer(&mut d, 0.0);
        assert_eq!(
            shown(&d),
            "\tlocal ok = 1\n\tlocal endx|",
            "not just a closer"
        );
        let mut d = doc("{\n    a,\n    }|");
        dedent_closer(&mut d, 0.0);
        assert_eq!(shown(&d), "{\n    a,\n}|");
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
            if !type_char(&mut d, c, 0.0) {
                d.insert(&c.to_string(), 0.0);
            }
            assert_eq!(shown(&d), want, "{input:?} + {c:?}");
        }
        let r = Rope::from_str("f(a[1], {b})");
        assert_eq!(matching_bracket(&r, 2), Some((1, 11)), "after the `(`");
        assert_eq!(matching_bracket(&r, 12), Some((1, 11)), "after the `)`");
        assert_eq!(matching_bracket(&r, 6), Some((3, 5)), "after the `]`");
        assert_eq!(matching_bracket(&r, 0), None);
        assert_eq!(matching_bracket(&Rope::from_str("(()"), 1), None);
        assert!(in_empty_pair(&Rope::from_str("f()"), 2));
        assert!(!in_empty_pair(&Rope::from_str("f(x)"), 2));
        // One undo step.
        let mut d = doc("f|");
        type_char(&mut d, '(', 0.0);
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
    fn select_lines_grows() {
        let mut d = doc("a\nb|b\nc");
        select_lines(&mut d);
        assert_eq!(shown(&d), "a\n«bb\n»c");
        select_lines(&mut d);
        assert_eq!(shown(&d), "a\n«bb\nc»");
    }
}
