//! Folding (ADR 0006 amendment 2026-11-13, design §4.29): the folded ranges of one document,
//! kept in step with its edits, and the map between screen rows and document lines.

use ropey::Rope;

use crate::buffer::{Assoc, Document};

/// The folds of one document and the row map they give.
#[derive(Default)]
pub struct Folds {
    /// Hidden char ranges: from the start of the first hidden line to the end of the last
    /// hidden line's text. Sorted by start; nested ones may overlap.
    hidden: Vec<(usize, usize)>,
    /// The document revision they were last mapped to.
    rev: u64,
    /// Top-level hidden line intervals (first, last), sorted and disjoint.
    lines: Vec<(usize, usize)>,
    /// Hidden lines before each interval.
    before: Vec<usize>,
    /// The row each interval's first hidden line would have had: rows from there on skip it.
    start_rows: Vec<usize>,
}

/// The visible width of a line's indentation (a tab counts 4), or `None` for a blank line.
fn indent(rope: &Rope, l: usize) -> Option<usize> {
    let mut w = 0;
    for c in rope.line(l).chars() {
        match c {
            ' ' => w += 1,
            '\t' => w += 4,
            '\n' | '\r' => return None,
            _ => return Some(w),
        }
    }
    None
}

/// The indentation fold starting at line `l`: its last line, when the next non-blank line is
/// indented deeper than `l`. The fold runs to the last line indented deeper than `l`.
pub fn indent_range(rope: &Rope, l: usize) -> Option<usize> {
    let base = indent(rope, l)?;
    let n = rope.len_lines();
    let mut last = None;
    for k in l + 1..n {
        match indent(rope, k) {
            None => {}
            Some(w) if w > base => last = Some(k),
            Some(_) => break,
        }
    }
    last
}

/// Whether line `l` heads an indentation fold: the next non-blank line (within 1,000) is
/// indented deeper. Cheaper than [`indent_range`], for the gutter's chevrons.
pub fn starts_indent_fold(rope: &Rope, l: usize) -> bool {
    let Some(base) = indent(rope, l) else {
        return false;
    };
    (l + 1..rope.len_lines())
        .take(1_000)
        .find_map(|k| indent(rope, k))
        .is_some_and(|w| w > base)
}

/// The innermost fold range around line `l`: from the server's `ranges` (header, last) when
/// given, else by indentation, looking at most 5,000 lines up.
pub fn innermost(
    rope: &Rope,
    l: usize,
    ranges: Option<&[(usize, usize)]>,
) -> Option<(usize, usize)> {
    if let Some(rs) = ranges {
        return rs
            .iter()
            .filter(|&&(a, b)| a <= l && l <= b && b > a)
            .max_by_key(|&&(a, _)| a)
            .copied();
    }
    (l.saturating_sub(5_000)..=l).rev().find_map(|h| {
        indent_range(rope, h)
            .filter(|&last| last >= l)
            .map(|last| (h, last))
    })
}

/// Every top-level fold range: the server's, else by indentation.
pub fn top_level(rope: &Rope, ranges: Option<&[(usize, usize)]>) -> Vec<(usize, usize)> {
    let mut all: Vec<(usize, usize)> = match ranges {
        Some(rs) => rs.iter().copied().filter(|&(a, b)| b > a).collect(),
        None => {
            let mut v = Vec::new();
            let mut l = 0;
            while l < rope.len_lines() {
                match indent_range(rope, l) {
                    Some(last) => {
                        v.push((l, last));
                        l = last + 1;
                    }
                    None => l += 1,
                }
            }
            v
        }
    };
    all.sort();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (a, b) in all {
        if out.last().is_none_or(|&(_, pb)| a > pb) {
            out.push((a, b));
        }
    }
    out
}

/// The closed folds alone: what the session keeps of them (`closed`).
impl std::hash::Hash for Folds {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.hidden.hash(h);
    }
}

impl Folds {
    /// The hidden line ranges, in order: what row maps are made from.
    pub fn hidden_lines(&self) -> &[(usize, usize)] {
        &self.lines
    }

    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }

    /// Maps the folds through the document's changes since the last call. A fold an edit
    /// touches opens; if the journal moved on, all open.
    pub fn sync(&mut self, doc: &Document) {
        if doc.revision() == self.rev {
            return;
        }
        if !self.hidden.is_empty() {
            match doc.changes_since(self.rev) {
                Some(changes) => {
                    for cs in changes {
                        let edits = cs.edits();
                        self.hidden.retain(|&(a, b)| {
                            !edits.iter().any(|e| e.start <= b && e.old_end >= a)
                        });
                        for f in &mut self.hidden {
                            *f = (
                                cs.map_pos(f.0, Assoc::Before),
                                cs.map_pos(f.1, Assoc::Before),
                            );
                        }
                    }
                }
                None => self.hidden.clear(),
            }
        }
        self.rev = doc.revision();
        self.rebuild(doc.rope());
    }

    /// Recomputes the row map from the hidden char ranges.
    fn rebuild(&mut self, rope: &Rope) {
        self.hidden.sort();
        let mut lines: Vec<(usize, usize)> = Vec::new();
        for &(a, b) in &self.hidden {
            let (first, last) = (rope.char_to_line(a), rope.char_to_line(b));
            if last < first {
                continue;
            }
            match lines.last_mut() {
                Some(p) if first <= p.1 + 1 => p.1 = p.1.max(last),
                _ => lines.push((first, last)),
            }
        }
        let mut before = Vec::with_capacity(lines.len());
        let mut sum = 0;
        for &(a, b) in &lines {
            before.push(sum);
            sum += b - a + 1;
        }
        self.start_rows = lines
            .iter()
            .zip(&before)
            .map(|(&(a, _), &n)| a - n)
            .collect();
        self.lines = lines;
        self.before = before;
    }

    /// Folds header line `h` down to line `last`.
    pub fn fold(&mut self, doc: &Document, h: usize, last: usize) {
        self.fold_many(doc, &[(h, last)]);
    }

    /// Folds each (header, last line), rebuilding the row map once.
    pub fn fold_many(&mut self, doc: &Document, ranges: &[(usize, usize)]) {
        self.sync(doc);
        let rope = doc.rope();
        for &(h, last) in ranges {
            if last <= h || last >= rope.len_lines() {
                continue;
            }
            let a = rope.line_to_char(h + 1);
            let b = rope.line_to_char(last) + line_text_len(rope, last);
            self.hidden.push((a, b));
        }
        self.hidden.sort();
        self.hidden.dedup();
        self.rebuild(rope);
    }

    /// The closed folds as (header line, last hidden line), for the session. None when the
    /// document changed since they were mapped: a tab not shown since an edit.
    pub fn closed(&self, doc: &Document) -> Vec<(usize, usize)> {
        if self.rev != doc.revision() {
            return Vec::new();
        }
        let rope = doc.rope();
        self.hidden
            .iter()
            .map(|&(a, b)| (rope.char_to_line(a).saturating_sub(1), rope.char_to_line(b)))
            .collect()
    }

    /// How many folds are closed (the benchmark's report).
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.hidden.len()
    }

    /// Opens the folds whose header is line `h`, or that hide it. Returns whether any opened.
    pub fn unfold(&mut self, doc: &Document, h: usize) -> bool {
        let rope = doc.rope();
        let n = self.hidden.len();
        self.hidden.retain(|&(a, b)| {
            let first = rope.char_to_line(a);
            let last = rope.char_to_line(b);
            !(first == h + 1 || (first..=last).contains(&h))
        });
        let changed = self.hidden.len() != n;
        if changed {
            self.rebuild(rope);
        }
        changed
    }

    /// Opens every fold that hides char `p`, so a caret or a jump there shows.
    pub fn reveal(&mut self, rope: &Rope, p: usize) -> bool {
        let n = self.hidden.len();
        self.hidden.retain(|&(a, b)| !(a <= p && p <= b));
        let changed = self.hidden.len() != n;
        if changed {
            self.rebuild(rope);
        }
        changed
    }

    pub fn clear(&mut self, rope: &Rope) {
        self.hidden.clear();
        self.rebuild(rope);
    }

    /// Whether line `l` is the header of a folded range (it shows the `⋯` marker).
    pub fn is_folded_header(&self, l: usize) -> bool {
        let i = self.lines.partition_point(|&(a, _)| a <= l + 1);
        i > 0 && self.lines[i - 1].0 == l + 1
    }

    /// Whether line `l` is hidden.
    pub fn is_hidden(&self, l: usize) -> bool {
        let i = self.lines.partition_point(|&(a, _)| a <= l);
        i > 0 && l <= self.lines[i - 1].1
    }

    /// The row line `l` shows on; a hidden line gives its header's row.
    pub fn row_of(&self, l: usize) -> usize {
        let i = self.lines.partition_point(|&(a, _)| a <= l);
        if i == 0 {
            return l;
        }
        let (a, b) = self.lines[i - 1];
        if l <= b {
            // Hidden: the header just above the interval.
            a - 1 - self.before[i - 1]
        } else {
            l - self.before[i - 1] - (b - a + 1)
        }
    }

    /// The line shown on row `r`.
    pub fn line_of(&self, r: usize) -> usize {
        // Intervals starting at or before the line that row `r` would land on.
        let i = self.start_rows.partition_point(|&s| s <= r);
        match i {
            0 => r,
            _ => {
                let (a, b) = self.lines[i - 1];
                r + self.before[i - 1] + (b - a + 1)
            }
        }
    }

    /// Rows for a document of `n_lines` lines.
    pub fn rows(&self, n_lines: usize) -> usize {
        let hidden: usize = self.lines.iter().map(|&(a, b)| b - a + 1).sum();
        n_lines - hidden
    }
}

fn line_text_len(rope: &Rope, l: usize) -> usize {
    let line = rope.line(l);
    let mut n = line.len_chars();
    if n > 0 && line.char(n - 1) == '\n' {
        n -= 1;
    }
    if n > 0 && line.char(n - 1) == '\r' {
        n -= 1;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::{ChangeSet, EditKind};

    const SRC: &str =
        "local a = 1\nif a then\n\tprint(1)\n\tif b then\n\t\tprint(2)\n\tend\nend\nreturn a\n";

    #[test]
    fn indentation_ranges() {
        let r = Rope::from_str(SRC);
        assert_eq!(indent_range(&r, 0), None);
        assert_eq!(indent_range(&r, 1), Some(5), "the body, not the `end`");
        assert_eq!(indent_range(&r, 3), Some(4));
        assert_eq!(innermost(&r, 4, None), Some((3, 4)));
        assert_eq!(innermost(&r, 2, None), Some((1, 5)));
        assert_eq!(innermost(&r, 7, None), None);
        assert_eq!(top_level(&r, None), vec![(1, 5)]);
        let lsp = [(1, 6), (3, 5)];
        assert_eq!(innermost(&r, 4, Some(&lsp)), Some((3, 5)));
        assert_eq!(top_level(&r, Some(&lsp)), vec![(1, 6)]);
    }

    #[test]
    fn rows_and_lines_round_trip() {
        let d = Document::new(SRC);
        let mut f = Folds::default();
        f.fold(&d, 3, 4);
        f.fold(&d, 1, 5);
        // Lines 2..=5 hidden (the inner fold is inside the outer).
        assert!(f.is_folded_header(1) && !f.is_folded_header(3));
        assert!(f.is_hidden(2) && f.is_hidden(5) && !f.is_hidden(6));
        assert_eq!(f.rows(d.rope().len_lines()), 9 - 4);
        let shown: Vec<usize> = (0..f.rows(9)).map(|r| f.line_of(r)).collect();
        assert_eq!(shown, [0, 1, 6, 7, 8]);
        for (r, &l) in shown.iter().enumerate() {
            assert_eq!(f.row_of(l), r);
        }
        assert_eq!(f.row_of(4), 1, "hidden: its header's row");
        // Opening the outer leaves the inner folded.
        assert!(f.unfold(&d, 1));
        let shown: Vec<usize> = (0..f.rows(9)).map(|r| f.line_of(r)).collect();
        assert_eq!(shown, [0, 1, 2, 3, 5, 6, 7, 8]);
    }

    #[test]
    fn folds_follow_edits_and_open_when_touched() {
        let mut d = Document::new(SRC);
        let mut f = Folds::default();
        f.fold(&d, 3, 4);
        // A line added at the top: the fold moves down with its text.
        let cs = ChangeSet::replace(d.rope().len_chars(), [(0..0, "-- x\n")]).unwrap();
        d.edit(cs, EditKind::Other, 0.0);
        f.sync(&d);
        assert!(f.is_folded_header(4) && f.is_hidden(5));
        // An edit inside the hidden line opens it.
        let at = d.rope().line_to_char(5) + 2;
        let cs = ChangeSet::replace(d.rope().len_chars(), [(at..at, "z")]).unwrap();
        d.edit(cs, EditKind::Other, 0.0);
        f.sync(&d);
        assert!(f.is_empty());
        // Reveal opens what hides a position.
        f.fold(&d, 2, 6);
        assert!(f.reveal(d.rope(), d.rope().line_to_char(4)));
        assert!(f.is_empty());
    }
}
