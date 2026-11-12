//! Line diffs (ADR 0009 decision 7): `imara-diff`'s histogram diff of two texts, as hunks of
//! lines (the agent review in M5, the git gutter in M9) and as a [`ChangeSet`] that turns the
//! old text into the new one (an agent's write applied to a buffer as one undo step, M5).
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the agent harness (roadmap M5) and the git gutter (M9)"
    )
)]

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{Document, EditKind};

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
