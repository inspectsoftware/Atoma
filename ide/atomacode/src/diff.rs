//! Line diffs (ADR 0009 decision 7): `imara-diff`'s histogram diff of two texts, as hunks of
//! lines (the agent review in M5, the git gutter in M9) and as a [`ChangeSet`] that turns the
//! old text into the new one (an agent's write applied to a buffer as one undo step, M5).

use std::ops::Range;

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::buffer::ChangeSet;

/// Lines `before` of the old text became lines `after` of the new one. Either range may be
/// empty (a pure insertion or deletion). Lines split after each `\n` and keep it, so a CRLF
/// file diffs by line too; a file with only CR line breaks is one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub before: Range<usize>,
    pub after: Range<usize>,
}

/// The changed lines, in order, after git's indent heuristic places ambiguous hunks the way
/// people read them.
pub fn hunks(before: &str, after: &str) -> Vec<Hunk> {
    let input = InternedInput::new(before, after);
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    diff.hunks()
        .map(|h| Hunk {
            before: h.before.start as usize..h.before.end as usize,
            after: h.after.start as usize..h.after.end as usize,
        })
        .collect()
}

/// The char offset where each line of `text` starts, plus the end (lines as [`hunks`] counts
/// them).
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut chars = 0;
    for line in text.split_inclusive('\n') {
        chars += line.chars().count();
        starts.push(chars);
    }
    starts
}

/// The change that turns `before` into `after`, one replaced line range per hunk.
pub fn change_set(before: &str, after: &str) -> ChangeSet {
    let old = line_starts(before);
    let new_lines: Vec<&str> = after.split_inclusive('\n').collect();
    let edits: Vec<(Range<usize>, String)> = hunks(before, after)
        .into_iter()
        .map(|h| {
            let text: String = new_lines[h.after].concat();
            (old[h.before.start]..old[h.before.end], text)
        })
        .collect();
    let len = *old.last().unwrap_or(&0);
    ChangeSet::replace(len, edits).expect("diff hunks are sorted and do not overlap")
}

/// A unified diff for display: `('@', "@@ -a,b +c,d @@")` hunk headers, then `' '`
/// context, `'-'` removed and `'+'` added lines (line breaks dropped), with `context` lines
/// around each hunk.
pub fn unified(before: &str, after: &str, context: usize) -> Vec<(char, String)> {
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    let line = |s: &str| s.trim_end_matches(['\n', '\r']).to_owned();
    let mut out = Vec::new();
    // Old lines already shown, so the context of close hunks is not repeated.
    let mut shown = 0;
    let all = hunks(before, after);
    for (k, h) in all.iter().enumerate() {
        let from = h.before.start.saturating_sub(context).max(shown);
        // Context after a hunk stops where the next one starts: hunks closer than twice the
        // context keep a header each (Reject hunk counts them), without lines shown twice.
        let next = all.get(k + 1).map_or(old.len(), |n| n.before.start);
        let to = (h.before.end + context).min(old.len()).min(next);
        // The context lines before the hunk are the same in both texts.
        let new_from = h.after.start - (h.before.start - from);
        let new_len = (h.before.start - from) + h.after.len() + (to - h.before.end);
        out.push((
            '@',
            format!(
                "@@ -{},{} +{},{} @@",
                from + 1,
                to - from,
                new_from + 1,
                new_len
            ),
        ));
        out.extend(old[from..h.before.start].iter().map(|l| (' ', line(l))));
        out.extend(old[h.before.clone()].iter().map(|l| ('-', line(l))));
        out.extend(new[h.after.clone()].iter().map(|l| ('+', line(l))));
        out.extend(old[h.before.end..to].iter().map(|l| (' ', line(l))));
        shown = to;
    }
    out
}

/// `after` with hunk `k` of [`hunks`]`(before, after)` put back to its `before` lines: one
/// hunk of an agent's change rejected (ADR 0016). `None` when there is no hunk `k`.
pub fn revert_hunk(before: &str, after: &str, k: usize) -> Option<String> {
    let h = hunks(before, after).into_iter().nth(k)?;
    let old: Vec<&str> = before.split_inclusive('\n').collect();
    let new: Vec<&str> = after.split_inclusive('\n').collect();
    Some(new[..h.after.start].concat() + &old[h.before].concat() + &new[h.after.end..].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{Document, EditKind};

    /// Two hunks closer than the context: no line twice, a header each, no panic.
    #[test]
    fn close_hunks_share_their_context() {
        let rows = unified(
            "a
b
c
d
e
",
            "A
b
C
d
e
",
            3,
        );
        let text: Vec<String> = rows.iter().map(|(k, t)| format!("{k}{t}")).collect();
        assert_eq!(
            text,
            [
                "@@@ -1,2 +1,2 @@",
                "-a",
                "+A",
                " b",
                "@@@ -3,3 +3,3 @@",
                "-c",
                "+C",
                " d",
                " e"
            ]
        );
    }

    #[test]
    fn reverting_one_hunk_keeps_the_others() {
        let before = "a\r\nb\r\nc\r\nd\r\ne\r\nf\r\n";
        let after = "a\r\nB\r\nc\r\nd\r\ne\r\nF\r\nnew\r\n";
        assert_eq!(hunks(before, after).len(), 2);
        let first = revert_hunk(before, after, 0).unwrap();
        assert_eq!(first, "a\r\nb\r\nc\r\nd\r\ne\r\nF\r\nnew\r\n");
        let both = revert_hunk(before, &first, 0).unwrap();
        assert_eq!(both, before);
        assert_eq!(revert_hunk(before, after, 2), None);
    }

    #[test]
    fn unified_diffs_read_like_git() {
        let u = unified("a\nb\nc\nd\n", "a\nB\nc\nd\n", 1);
        let want: Vec<(char, String)> = [
            ('@', "@@ -1,3 +1,3 @@"),
            (' ', "a"),
            ('-', "b"),
            ('+', "B"),
            (' ', "c"),
        ]
        .iter()
        .map(|(k, s)| (*k, s.to_string()))
        .collect();
        assert_eq!(u, want);
        // A new file: everything added, CRLF dropped from the text.
        assert_eq!(
            unified("", "x\r\ny", 3),
            [
                ('@', "@@ -1,0 +1,2 @@".to_string()),
                ('+', "x".to_string()),
                ('+', "y".to_string())
            ]
        );
        assert!(unified("same\n", "same\n", 3).is_empty());
    }

    fn apply(before: &str, after: &str) -> String {
        let mut d = Document::new(before);
        d.edit(change_set(before, after), EditKind::Other, 0.0)
            .expect("the change fits the text");
        d.text()
    }

    #[test]
    fn hunks_and_changes_for_simple_edits() {
        let a = "local a = 1\nlocal b = 2\nreturn a\n";
        let b = "local a = 1\nlocal b = 3\nlocal c = 4\nreturn a\n";
        assert_eq!(
            hunks(a, b),
            [Hunk {
                before: 1..2,
                after: 1..3
            }]
        );
        assert_eq!(apply(a, b), b);
        assert!(hunks(a, a).is_empty());
        assert!(change_set(a, a).is_empty());
        assert_eq!(apply("", "new\n"), "new\n");
        assert_eq!(apply("gone\n", ""), "");
        assert_eq!(apply("a\r\nb\r\n", "a\r\nB\r\n"), "a\r\nB\r\n", "CRLF kept");
        assert_eq!(
            apply("é😀\nx", "é😀\ny"),
            "é😀\ny",
            "char offsets past wide chars"
        );
    }

    /// The roadmap M4 property: applying `change_set(a, b)` to `a` gives `b`, over random
    /// texts built from a few lines (so they share lines and the diff has real work to do).
    #[test]
    fn change_set_turns_a_into_b_for_random_texts() {
        let pieces = [
            "a\n",
            "b\n",
            "c\n",
            "local x = 1\n",
            "\n",
            "é😀\n",
            "end",
            "\r\n",
            "x\r\n",
        ];
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            // xorshift64: deterministic, so a failure reproduces.
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2_000 {
            let (la, lb) = (next() % 30, next() % 30);
            let mut text = |n: u64| -> String {
                (0..n)
                    .map(|_| pieces[(next() % pieces.len() as u64) as usize])
                    .collect()
            };
            let (a, b) = (text(la), text(lb));
            assert_eq!(apply(&a, &b), b, "a = {a:?}");
        }
    }
}
