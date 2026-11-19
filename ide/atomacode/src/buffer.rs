//! The code buffer model (ADR 0006): a rope, `ChangeSet` edits, selections and undo.
//!
//! No egui here, so all of it is unit-testable without a UI. Positions are char indices
//! into the rope unless a name says otherwise. Every text change goes through
//! [`Document::edit`] (or [`Document::insert`], undo and redo, which use the same path), so
//! every change yields its inverse for undo and the exact changed ranges ([`Edit`]) that LSP
//! sync and tree-sitter need.

use std::collections::VecDeque;
use std::ops::Range;

use ropey::Rope;

/// Which side of an insertion made exactly at a position the position ends up on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Op {
    Retain(usize),
    Delete(usize),
    Insert(String),
}

/// A change to a whole document: retain, delete and insert runs over its chars, in order.
/// Canonical form: no empty runs, no two adjacent runs of the same kind, and a delete always
/// comes before an insert at the same position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSet {
    ops: Vec<Op>,
    len_before: usize,
    len_after: usize,
}

/// One changed range of a [`ChangeSet`]: the chars `start..old_end` of the old document are
/// replaced by `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub old_end: usize,
    pub text: String,
}

impl ChangeSet {
    fn new() -> Self {
        ChangeSet {
            ops: Vec::new(),
            len_before: 0,
            len_after: 0,
        }
    }

    fn retain(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        self.len_after += n;
        match self.ops.last_mut() {
            Some(Op::Retain(m)) => *m += n,
            _ => self.ops.push(Op::Retain(n)),
        }
    }

    fn delete(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.len_before += n;
        // Keep the delete before an insert at the same position (canonical order).
        let insert = match self.ops.last() {
            Some(Op::Insert(_)) => self.ops.pop(),
            _ => None,
        };
        match self.ops.last_mut() {
            Some(Op::Delete(m)) => *m += n,
            _ => self.ops.push(Op::Delete(n)),
        }
        self.ops.extend(insert);
    }

    fn insert(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.len_after += s.chars().count();
        match self.ops.last_mut() {
            Some(Op::Insert(t)) => t.push_str(s),
            _ => self.ops.push(Op::Insert(s.to_owned())),
        }
    }

    /// Replaces each char range of a document of `len` chars with its text. The ranges must
    /// be sorted and must not overlap (touching is fine). Returns `None` when they are not,
    /// or when a range is reversed or out of bounds.
    pub fn replace<S: AsRef<str>>(
        len: usize,
        edits: impl IntoIterator<Item = (Range<usize>, S)>,
    ) -> Option<Self> {
        let mut cs = Self::new();
        let mut pos = 0;
        for (r, s) in edits {
            if r.start < pos || r.end < r.start || r.end > len {
                return None;
            }
            cs.retain(r.start - pos);
            cs.delete(r.end - r.start);
            cs.insert(s.as_ref());
            pos = r.end;
        }
        cs.retain(len - pos);
        Some(cs)
    }

    pub fn is_empty(&self) -> bool {
        self.ops.iter().all(|op| matches!(op, Op::Retain(_)))
    }

    /// The first char it changes, in the document before it; `None` when it changes nothing.
    fn start(&self) -> Option<usize> {
        match self.ops.first()? {
            // Canonical form: what follows a retain is a delete or an insert.
            Op::Retain(n) => (self.ops.len() > 1).then_some(*n),
            _ => Some(0),
        }
    }

    /// Applies the change. The rope must be `len_before` chars long.
    fn apply(&self, rope: &mut Rope) {
        let mut pos = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => pos += n,
                Op::Delete(n) => rope.remove(pos..pos + n),
                Op::Insert(s) => {
                    rope.insert(pos, s);
                    pos += s.chars().count();
                }
            }
        }
    }

    /// The change that undoes this one. `original` is the document before this change.
    fn invert(&self, original: &Rope) -> Self {
        let mut inv = Self::new();
        let mut pos = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => {
                    inv.retain(*n);
                    pos += n;
                }
                Op::Delete(n) => {
                    inv.insert(&original.slice(pos..pos + n).to_string());
                    pos += n;
                }
                Op::Insert(s) => inv.delete(s.chars().count()),
            }
        }
        inv
    }

    /// Where position `pos` of the old document is in the new one. A position inside a
    /// deleted range moves to the start of the deletion. A position where text is inserted
    /// stays before it (`Before`) or moves after it (`After`).
    pub fn map_pos(&self, pos: usize, assoc: Assoc) -> usize {
        let (mut old, mut new) = (0, 0);
        for op in &self.ops {
            match op {
                Op::Retain(n) => {
                    if pos < old + n {
                        return new + pos - old;
                    }
                    old += n;
                    new += n;
                }
                Op::Delete(n) => {
                    if pos < old + n {
                        return new;
                    }
                    old += n;
                }
                Op::Insert(s) => {
                    if pos == old && assoc == Assoc::Before {
                        return new;
                    }
                    new += s.chars().count();
                }
            }
        }
        (new + pos.saturating_sub(old)).min(self.len_after)
    }

    /// Roughly the heap it holds: its runs and the text it inserts. For the history caps.
    fn bytes(&self) -> usize {
        let text: usize = self
            .ops
            .iter()
            .map(|op| match op {
                Op::Insert(s) => s.len(),
                _ => 0,
            })
            .sum();
        self.ops.len() * std::mem::size_of::<Op>() + text
    }

    /// The change that turns `rope` into `text`, one replaced range between their common
    /// start and common end, and that range in `rope`'s chars. Bytes are compared, not lines,
    /// so it costs one pass however large the text, and an append is an insertion at the end.
    fn spanning(rope: &Rope, text: &str) -> (Self, Range<usize>) {
        let new = text.as_bytes();
        let mut pre = 0;
        for chunk in rope.chunks() {
            let c = chunk.as_bytes();
            let n = common_prefix(c, &new[pre..]);
            pre += n;
            if n < c.len() {
                break;
            }
        }
        // The bytes before agree, so a char boundary of `text` is one of the rope too.
        while !text.is_char_boundary(pre) {
            pre -= 1;
        }
        let room = rope.len_bytes().min(new.len()) - pre;
        let mut suf = 0;
        for chunk in rope.chunks_at_byte(rope.len_bytes()).0.reversed() {
            let c = chunk.as_bytes();
            let n = common_suffix(c, &new[..new.len() - suf]);
            suf += n;
            if n < c.len() || suf >= room {
                break;
            }
        }
        let mut suf = suf.min(room);
        while !text.is_char_boundary(new.len() - suf) {
            suf -= 1;
        }
        let span = rope.byte_to_char(pre)..rope.byte_to_char(rope.len_bytes() - suf);
        let mid = &text[pre..new.len() - suf];
        let cs = Self::replace(rope.len_chars(), [(span.clone(), mid)])
            .expect("one range inside the text");
        (cs, span)
    }

    /// The changed ranges, last first, in the coordinates of the document before the change.
    /// Applied one by one in this order to the old text, they give the new text, so each can
    /// go as it is to a consumer that applies changes in sequence (LSP `didChange`,
    /// tree-sitter `Tree::edit`).
    pub fn edits(&self) -> Vec<Edit> {
        let mut out: Vec<Edit> = Vec::new();
        let mut old = 0;
        for op in &self.ops {
            match op {
                Op::Retain(n) => old += n,
                Op::Delete(n) => {
                    match out.last_mut() {
                        Some(e) if e.old_end == old => e.old_end += n,
                        _ => out.push(Edit {
                            start: old,
                            old_end: old + n,
                            text: String::new(),
                        }),
                    }
                    old += n;
                }
                Op::Insert(s) => match out.last_mut() {
                    Some(e) if e.old_end == old => e.text.push_str(s),
                    _ => out.push(Edit {
                        start: old,
                        old_end: old,
                        text: s.clone(),
                    }),
                },
            }
        }
        out.reverse();
        out
    }
}

/// One selection: `head` is where the caret is, `anchor` the other end. Equal means a caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
}

impl Selection {
    pub fn caret(at: usize) -> Self {
        Selection {
            anchor: at,
            head: at,
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
}

/// The selections of a document: never empty, sorted, not overlapping, with one primary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selections {
    ranges: Vec<Selection>,
    primary: usize,
}

impl Selections {
    pub fn single(s: Selection) -> Self {
        Selections {
            ranges: vec![s],
            primary: 0,
        }
    }

    /// Sorts the ranges and merges overlapping ones, carets at the same position, and a caret
    /// that touches a range. Two ranges that only touch stay separate.
    /// `primary` indexes `ranges` and follows its range into a merge. No ranges gives a caret
    /// at 0.
    pub fn new(ranges: Vec<Selection>, primary: usize) -> Self {
        if ranges.is_empty() {
            return Self::single(Selection::caret(0));
        }
        let primary = primary.min(ranges.len() - 1);
        let mut tagged: Vec<(Selection, bool)> = ranges
            .into_iter()
            .enumerate()
            .map(|(i, s)| (s, i == primary))
            .collect();
        tagged.sort_by_key(|(s, _)| (s.range().start, s.range().end));
        let mut out: Vec<(Selection, bool)> = Vec::with_capacity(tagged.len());
        for (s, p) in tagged {
            let r = s.range();
            match out.last_mut() {
                Some((last, lp))
                    if r.start < last.range().end
                        || r.start == last.range().start
                        || (r.is_empty() && r.start == last.range().end) =>
                {
                    let (start, end) = (last.range().start, last.range().end.max(r.end));
                    *last = if last.head < last.anchor {
                        Selection {
                            anchor: end,
                            head: start,
                        }
                    } else {
                        Selection {
                            anchor: start,
                            head: end,
                        }
                    };
                    *lp |= p;
                }
                _ => out.push((s, p)),
            }
        }
        Selections {
            primary: out.iter().position(|(_, p)| *p).unwrap_or(0),
            ranges: out.into_iter().map(|(s, _)| s).collect(),
        }
    }

    pub fn primary(&self) -> Selection {
        self.ranges[self.primary]
    }

    pub fn primary_index(&self) -> usize {
        self.primary
    }

    pub fn iter(&self) -> impl Iterator<Item = &Selection> {
        self.ranges.iter()
    }

    fn map(&self, change: &ChangeSet) -> Self {
        let ranges = self
            .ranges
            .iter()
            .map(|s| Selection {
                anchor: change.map_pos(s.anchor, Assoc::After),
                head: change.map_pos(s.head, Assoc::After),
            })
            .collect();
        Self::new(ranges, self.primary)
    }
}

/// Whether an edit may join the previous undo group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// A typed word character: joins the previous typing group unless the caret moved or
    /// more than [`GROUP_PAUSE`] seconds passed.
    Typing,
    /// One char deleted by Backspace with no selection: joins the previous deleting group
    /// on the same terms as typing.
    Deleting,
    /// The same for Delete, which takes the char after the caret: a run of its own, so a
    /// Backspace run and a Delete run undo apart.
    DeletingAhead,
    /// Anything else (newline, paste, a deleted word or selection, command, reload): always
    /// its own group.
    Other,
}

/// Seconds of pause after which typing starts a new undo group.
pub const GROUP_PAUSE: f64 = 1.0;

/// Undo groups kept; the oldest go first.
const UNDO_CAP: usize = 10_000;

/// Bytes the undo and redo history may hold ([`ChangeSet::bytes`] of every step); past it
/// the oldest groups go first. The newest group is kept whatever its size, so the last edit
/// can always be undone.
const UNDO_BYTES: usize = 64 << 20;

struct Step {
    change: ChangeSet,
    inverse: ChangeSet,
}

/// One undo unit: steps applied in order, with the selections around them.
struct Group {
    steps: Vec<Step>,
    before: Selections,
    after: Selections,
    kind: EditKind,
    last: f64,
    /// The bytes of its steps.
    bytes: usize,
}

/// The text of one open file with its selections and undo history.
pub struct Document {
    rope: Rope,
    selections: Selections,
    undo: Vec<Group>,
    redo: Vec<Group>,
    /// Set by undo and redo: the next edit starts a new group.
    sealed: bool,
    revision: u64,
    newline: &'static str,
    /// Every change applied, oldest first, with the revision it produced: the edit seam LSP
    /// sync, the agent action log and the git gutter read (ADR 0009 decision 7).
    journal: VecDeque<(u64, ChangeSet)>,
    /// Every change after this revision is still in the journal.
    journal_floor: u64,
    /// The bytes held by `undo` and `redo`, and by `journal`.
    history_bytes: usize,
    journal_bytes: usize,
    /// This document's own number, different for every document made in this process.
    id: u64,
}

/// The next [`Document::id`].
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Changes kept in the journal; a reader further behind resyncs from the whole text.
const JOURNAL_CAP: usize = 1024;

/// Bytes the journal may hold. A change bigger than this leaves at once, and every reader
/// resyncs from the whole text, as it would after replacing that much anyway.
const JOURNAL_BYTES: usize = 16 << 20;

impl Document {
    /// A document holding `text` exactly as read, line endings included.
    pub fn new(text: &str) -> Self {
        Document {
            rope: Rope::from_str(text),
            selections: Selections::single(Selection::caret(0)),
            undo: Vec::new(),
            redo: Vec::new(),
            sealed: false,
            revision: 0,
            newline: detect_newline(text),
            journal: VecDeque::new(),
            journal_floor: 0,
            history_bytes: 0,
            journal_bytes: 0,
            id: NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// The changes that turn the text at `revision` into the current text, in the order to
    /// apply them; `None` when `revision` is older than the journal keeps (or newer than the
    /// document), so the reader must start again from [`Document::text`].
    pub fn changes_since(&self, revision: u64) -> Option<impl Iterator<Item = &ChangeSet>> {
        (self.journal_floor..=self.revision)
            .contains(&revision)
            .then(|| {
                self.journal
                    .iter()
                    .filter(move |(r, _)| *r > revision)
                    .map(|(_, c)| c)
            })
    }

    fn record(&mut self, change: ChangeSet) {
        self.journal_bytes += change.bytes();
        self.journal.push_back((self.revision, change));
        while self.journal.len() > JOURNAL_CAP || self.journal_bytes > JOURNAL_BYTES {
            // Drop a whole revision at a time: an undo can apply several changes as one.
            let Some((r, c)) = self.journal.pop_front() else {
                break;
            };
            self.journal_bytes -= c.bytes();
            while self.journal.front().is_some_and(|(f, _)| *f == r) {
                if let Some((_, c)) = self.journal.pop_front() {
                    self.journal_bytes -= c.bytes();
                }
            }
            self.journal_floor = r;
        }
    }

    /// Replaces the whole text with `text`, a file reloaded from disk, as one undo group that
    /// holds only what differs: the span between the two texts' common start and common end
    /// ([`ChangeSet::spanning`]). So a growing log costs what it grew by, not its size.
    /// Selections outside the span keep their text, and a caret at the end follows an
    /// append; one inside the span keeps its line, at the line's start.
    pub fn reload(&mut self, text: &str, now: f64) {
        let (change, span) = ChangeSet::spanning(&self.rope, text);
        let line = |p: usize| (span.start < p && p < span.end).then(|| self.rope.char_to_line(p));
        let marks: Vec<_> = self
            .selections
            .iter()
            .map(|s| (s.anchor, line(s.anchor), s.head, line(s.head)))
            .collect();
        self.edit_with(change, EditKind::Other, now, move |cs, next| {
            let put = |p: usize, line: Option<usize>| match line {
                Some(l) => next.line_to_char(l.min(next.len_lines() - 1)),
                None => cs.map_pos(p, Assoc::After),
            };
            marks
                .iter()
                .map(|&(a, la, h, lh)| Selection {
                    anchor: put(a, la),
                    head: put(h, lh),
                })
                .collect()
        });
    }

    /// The lowest char index any change after `revision` touched: everything before it is
    /// unchanged, so caches of earlier lines stay valid. `Some(None)` when nothing changed,
    /// and `None` when the journal no longer reaches back to `revision`, so a cache starts
    /// again. A view asks with the revision it last saw, so two views of one document (the
    /// editor's and the agent window's, ADR 0022) each get their own answer.
    pub fn changed_from(&self, revision: u64) -> Option<Option<usize>> {
        Some(
            self.changes_since(revision)?
                .filter_map(ChangeSet::start)
                .min(),
        )
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The exact text, for saving: an unedited document gives back the text it was made from.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Counts every change, including undo and redo. For caches.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Different for every document made in this process: with [`Document::revision`], what a
    /// cache of a document's text is keyed on. A file closed and opened again is a new
    /// document, whose revision starts again at 0.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The line ending Enter inserts: CRLF when most of the loaded text's line endings were
    /// CRLF, LF otherwise.
    pub fn newline(&self) -> &'static str {
        self.newline
    }

    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// Replaces the selections, clamped to the document.
    pub fn set_selections(&mut self, s: Selections) {
        let len = self.rope.len_chars();
        let ranges = s
            .ranges
            .iter()
            .map(|r| Selection {
                anchor: r.anchor.min(len),
                head: r.head.min(len),
            })
            .collect();
        self.selections = Selections::new(ranges, s.primary);
    }

    /// Applies `change` and maps the selections through it. Returns the changed ranges
    /// ([`ChangeSet::edits`]), or `None` without changing anything when the change was made
    /// for a document of another length.
    pub fn edit(&mut self, change: ChangeSet, kind: EditKind, now: f64) -> Option<Vec<Edit>> {
        if change.len_before != self.rope.len_chars() {
            return None;
        }
        let after = self.selections.map(&change);
        Some(self.commit(change, after, kind, now))
    }

    /// Replaces every selection with `text` and leaves a caret after each insertion: typing,
    /// paste and Enter. A single word character counts as [`EditKind::Typing`].
    pub fn insert(&mut self, text: &str, now: f64) -> Vec<Edit> {
        let ranges: Vec<Range<usize>> = self.selections.iter().map(Selection::range).collect();
        // Selections are sorted, disjoint and clamped, so this cannot fail.
        let Some(change) = ChangeSet::replace(
            self.rope.len_chars(),
            ranges.iter().map(|r| (r.clone(), text)),
        ) else {
            return Vec::new();
        };
        let carets = ranges
            .iter()
            .map(|r| Selection::caret(change.map_pos(r.end, Assoc::After)))
            .collect();
        let after = Selections::new(carets, self.selections.primary);
        let mut chars = text.chars();
        let kind = match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_alphanumeric() || c == '_' => EditKind::Typing,
            _ => EditKind::Other,
        };
        self.commit(change, after, kind, now)
    }

    fn commit(
        &mut self,
        change: ChangeSet,
        after: Selections,
        kind: EditKind,
        now: f64,
    ) -> Vec<Edit> {
        if change.is_empty() {
            self.selections = after;
            return Vec::new();
        }
        let inverse = change.invert(&self.rope);
        let edits = change.edits();
        change.apply(&mut self.rope);
        let before = std::mem::replace(&mut self.selections, after);
        self.revision += 1;
        self.record(change.clone());
        self.history_bytes -= self.redo.drain(..).map(|g| g.bytes).sum::<usize>();
        let bytes = change.bytes() + inverse.bytes();
        self.history_bytes += bytes;
        let step = Step { change, inverse };
        let sealed = std::mem::take(&mut self.sealed);
        match self.undo.last_mut() {
            Some(g)
                if !sealed
                    && kind != EditKind::Other
                    && g.kind == kind
                    && now - g.last <= GROUP_PAUSE
                    && g.after == before =>
            {
                g.steps.push(step);
                g.after = self.selections.clone();
                g.last = now;
                g.bytes += bytes;
            }
            _ => self.undo.push(Group {
                steps: vec![step],
                before,
                after: self.selections.clone(),
                kind,
                last: now,
                bytes,
            }),
        }
        self.trim_undo();
        edits
    }

    /// Drops the oldest undo groups past [`UNDO_CAP`] or [`UNDO_BYTES`], keeping the newest.
    /// Redo is empty here: every new edit clears it.
    fn trim_undo(&mut self) {
        let mut drop = self.undo.len().saturating_sub(UNDO_CAP);
        let mut bytes =
            self.history_bytes - self.undo[..drop].iter().map(|g| g.bytes).sum::<usize>();
        while bytes > UNDO_BYTES && drop + 1 < self.undo.len() {
            bytes -= self.undo[drop].bytes;
            drop += 1;
        }
        if drop > 0 {
            self.undo.drain(..drop);
        }
        self.history_bytes = bytes;
    }

    /// Applies `change` and sets the selections that `after` gives for the new text, for
    /// edits whose carets don't follow from mapping (a moved line, a split bracket pair).
    /// `after` gets the change, to map positions, and the text after it. The primary stays
    /// at its index.
    pub fn edit_with(
        &mut self,
        change: ChangeSet,
        kind: EditKind,
        now: f64,
        after: impl FnOnce(&ChangeSet, &Rope) -> Vec<Selection>,
    ) -> Option<Vec<Edit>> {
        if change.len_before != self.rope.len_chars() {
            return None;
        }
        let mut next = self.rope.clone();
        change.apply(&mut next);
        let len = next.len_chars();
        let ranges = after(&change, &next)
            .into_iter()
            .map(|s| Selection {
                anchor: s.anchor.min(len),
                head: s.head.min(len),
            })
            .collect();
        let after = Selections::new(ranges, self.selections.primary);
        Some(self.commit(change, after, kind, now))
    }

    /// Undoes the last group and restores the selections before it. The changed ranges are
    /// listed step by step, in the order they were applied.
    pub fn undo(&mut self) -> Option<Vec<Edit>> {
        let g = self.undo.pop()?;
        let mut edits = Vec::new();
        for s in g.steps.iter().rev() {
            edits.extend(s.inverse.edits());
            s.inverse.apply(&mut self.rope);
        }
        self.selections = g.before.clone();
        self.finish_history_move();
        for s in g.steps.iter().rev() {
            self.record(s.inverse.clone());
        }
        self.redo.push(g);
        Some(edits)
    }

    /// Redoes the last undone group and restores the selections after it.
    pub fn redo(&mut self) -> Option<Vec<Edit>> {
        let g = self.redo.pop()?;
        let mut edits = Vec::new();
        for s in &g.steps {
            edits.extend(s.change.edits());
            s.change.apply(&mut self.rope);
        }
        self.selections = g.after.clone();
        self.finish_history_move();
        for s in &g.steps {
            self.record(s.change.clone());
        }
        self.undo.push(g);
        Some(edits)
    }

    fn finish_history_move(&mut self) {
        self.revision += 1;
        self.sealed = true;
    }

    /// The LSP position of a char index: zero-based line, and column in UTF-16 code units.
    pub fn position_utf16(&self, char_idx: usize) -> (usize, usize) {
        let c = char_idx.min(self.rope.len_chars());
        let line = self.rope.char_to_line(c);
        let start = self.rope.line_to_char(line);
        let col = self.rope.char_to_utf16_cu(c) - self.rope.char_to_utf16_cu(start);
        (line, col)
    }

    /// The char index of an LSP position. A column past the end of the line means the end of
    /// the line (before its line break), as LSP specifies. A column inside a surrogate pair
    /// means the start of that char. A line past the end means the end of the document.
    pub fn char_at_utf16(&self, line: usize, col: usize) -> usize {
        if line >= self.rope.len_lines() {
            return self.rope.len_chars();
        }
        let start = self.rope.line_to_char(line);
        let end = start + content_len(&self.rope.line(line));
        let target = self.rope.char_to_utf16_cu(start) + col;
        if target >= self.rope.char_to_utf16_cu(end) {
            end
        } else {
            self.rope.utf16_cu_to_char(target)
        }
    }
}

/// How many bytes two slices share from their start.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    // One memcmp for the usual whole-chunk match; byte by byte only where they differ.
    if a[..n] == b[..n] {
        return n;
    }
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// How many bytes two slices share from their end.
fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    if a[a.len() - n..] == b[b.len() - n..] {
        return n;
    }
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

/// Chars in a line without its line break (LF, CRLF or CR).
fn content_len(line: &ropey::RopeSlice) -> usize {
    let mut n = line.len_chars();
    if n > 0 && line.char(n - 1) == '\n' {
        n -= 1;
    }
    if n > 0 && line.char(n - 1) == '\r' {
        n -= 1;
    }
    n
}

fn detect_newline(text: &str) -> &'static str {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    if crlf > lf { "\r\n" } else { "\n" }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator, so failures reproduce.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }

        fn text(&mut self, len: usize) -> String {
            let alphabet: Vec<char> = "ab \t\n\r😀é_".chars().collect();
            (0..len)
                .map(|_| alphabet[self.below(alphabet.len())])
                .collect()
        }

        /// Sorted, non-overlapping replacements for a text of `len` chars.
        fn replacements(&mut self, len: usize) -> Vec<(Range<usize>, String)> {
            let mut out = Vec::new();
            let mut pos = 0;
            for _ in 0..self.below(4) {
                let start = pos + self.below(len - pos + 1);
                let end = start + self.below(len - start + 1).min(3);
                let n = self.below(4);
                out.push((start..end, self.text(n)));
                pos = end;
            }
            out
        }
    }

    /// Reference implementation: apply replacements to a `String`, last first.
    fn replaced(text: &str, reps: &[(Range<usize>, String)]) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for (r, s) in reps.iter().rev() {
            chars.splice(r.clone(), s.chars());
        }
        chars.into_iter().collect()
    }

    fn apply_edits(text: &str, edits: &[Edit]) -> String {
        let mut chars: Vec<char> = text.chars().collect();
        for e in edits {
            chars.splice(e.start..e.old_end, e.text.chars());
        }
        chars.into_iter().collect()
    }

    #[test]
    fn change_then_inverse_restores_text() {
        let mut rng = Rng(7);
        for _ in 0..2000 {
            let n = rng.below(12);
            let text = rng.text(n);
            let len = text.chars().count();
            let reps = rng.replacements(len);
            let cs = ChangeSet::replace(len, reps.iter().map(|(r, s)| (r.clone(), s))).unwrap();
            let mut rope = Rope::from_str(&text);
            let inv = cs.invert(&rope);
            cs.apply(&mut rope);
            let expected = replaced(&text, &reps);
            assert_eq!(rope.to_string(), expected, "{text:?} {reps:?}");
            assert_eq!(cs.len_after, expected.chars().count());
            // The changed ranges, applied in order, give the same new text.
            assert_eq!(apply_edits(&text, &cs.edits()), expected, "{reps:?}");
            inv.apply(&mut rope);
            assert_eq!(rope.to_string(), text, "inverse of {reps:?}");
        }
    }

    #[test]
    fn retained_chars_map_to_themselves() {
        let mut rng = Rng(11);
        for _ in 0..1000 {
            let n = rng.below(12);
            let text = rng.text(n);
            let old: Vec<char> = text.chars().collect();
            let reps = rng.replacements(old.len());
            let cs =
                ChangeSet::replace(old.len(), reps.iter().map(|(r, s)| (r.clone(), s))).unwrap();
            let new: Vec<char> = replaced(&text, &reps).chars().collect();
            for p in 0..old.len() {
                if reps.iter().any(|(r, _)| r.contains(&p)) {
                    continue;
                }
                assert_eq!(
                    new[cs.map_pos(p, Assoc::After)],
                    old[p],
                    "{text:?} {reps:?} at {p}"
                );
            }
            assert_eq!(cs.map_pos(old.len(), Assoc::After), new.len());
        }
    }

    #[test]
    fn replace_rejects_bad_ranges() {
        assert!(ChangeSet::replace(5, [(3..4, "x"), (1..2, "y")]).is_none());
        assert!(ChangeSet::replace(5, [(1..3, "x"), (2..4, "y")]).is_none());
        assert!(ChangeSet::replace(5, [(4..6, "x")]).is_none());
        #[allow(clippy::reversed_empty_ranges)]
        let reversed = ChangeSet::replace(5, [(3..2, "x")]);
        assert!(reversed.is_none());
        assert!(ChangeSet::replace(5, [(1..2, "x"), (2..3, "y")]).is_some());
        assert!(ChangeSet::replace(0, [(0..0, "x")]).is_some());
    }

    #[test]
    fn edits_are_last_first_in_old_coordinates() {
        let cs = ChangeSet::replace(10, [(1..2, "AB"), (5..5, "C"), (8..10, "")]).unwrap();
        let e = |start, old_end, text: &str| Edit {
            start,
            old_end,
            text: text.into(),
        };
        assert_eq!(cs.edits(), vec![e(8, 10, ""), e(5, 5, "C"), e(1, 2, "AB")]);
    }

    #[test]
    fn unedited_text_round_trips_exactly() {
        for text in [
            "",
            "a\nb\n",
            "a\r\nb\r\n",
            "a\r\nb\nc\rd",
            "no final newline",
            "\r",
            "😀\r\n",
        ] {
            assert_eq!(Document::new(text).text(), text);
        }
    }

    #[test]
    fn newline_follows_the_file() {
        assert_eq!(Document::new("a\r\nb\r\nc\n").newline(), "\r\n");
        assert_eq!(Document::new("a\nb\r\n").newline(), "\n");
        assert_eq!(Document::new("").newline(), "\n");
    }

    #[test]
    fn utf16_positions() {
        // 😀 is two UTF-16 code units.
        let d = Document::new("a😀b\r\n😀x\n");
        assert_eq!(d.position_utf16(2), (0, 3)); // b
        assert_eq!(d.position_utf16(5), (1, 0)); // second 😀
        assert_eq!(d.position_utf16(6), (1, 2)); // x
        assert_eq!(d.char_at_utf16(0, 3), 2);
        assert_eq!(
            d.char_at_utf16(0, 2),
            1,
            "inside a surrogate pair: that char"
        );
        assert_eq!(d.char_at_utf16(0, 99), 3, "past the line end: before CRLF");
        assert_eq!(d.char_at_utf16(1, 2), 6);
        assert_eq!(d.char_at_utf16(2, 0), 8, "the empty last line");
        assert_eq!(d.char_at_utf16(9, 0), 8, "past the last line");
        for c in 0..=d.rope().len_chars() {
            // Between the CR and LF of a CRLF has no LSP position.
            if c > 0 && d.rope().char(c - 1) == '\r' && d.rope().get_char(c) == Some('\n') {
                continue;
            }
            let (l, col) = d.position_utf16(c);
            assert_eq!(d.char_at_utf16(l, col), c, "round trip of {c}");
        }
    }

    #[test]
    fn only_lf_crlf_and_cr_break_lines() {
        // U+2028 and form feed are not LSP line breaks.
        assert_eq!(Document::new("a\u{2028}b\u{000C}c\n").rope().len_lines(), 2);
        assert_eq!(Document::new("a\rb\r\nc\nd").rope().len_lines(), 4);
    }

    fn sel(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head }
    }

    #[test]
    fn selections_follow_edits() {
        let mut d = Document::new("hello world");
        d.set_selections(Selections::new(vec![sel(6, 6), sel(2, 4), sel(10, 8)], 0));
        // Insert before all of them.
        let cs = ChangeSet::replace(11, [(0..0, "XX")]).unwrap();
        d.edit(cs, EditKind::Other, 0.0).unwrap();
        let got: Vec<_> = d.selections().iter().copied().collect();
        assert_eq!(got, vec![sel(4, 6), sel(8, 8), sel(12, 10)]);
        assert_eq!(d.selections().primary(), sel(8, 8));
        // Delete across the first one and the caret: both collapse onto the cut.
        let cs = ChangeSet::replace(13, [(5..9, "")]).unwrap();
        d.edit(cs, EditKind::Other, 0.0).unwrap();
        let got: Vec<_> = d.selections().iter().copied().collect();
        assert_eq!(got, vec![sel(4, 5), sel(8, 6)]);
        assert_eq!(d.text(), "XXhelorld");
    }

    #[test]
    fn selections_merge_overlaps_and_keep_primary() {
        let s = Selections::new(vec![sel(5, 5), sel(0, 3), sel(2, 6), sel(5, 5)], 0);
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), vec![sel(0, 6)]);
        assert_eq!(s.primary(), sel(0, 6));
        let s = Selections::new(vec![sel(3, 3), sel(1, 1)], 1);
        assert_eq!(s.primary(), sel(1, 1));
        assert_eq!(Selections::new(vec![], 3).primary(), sel(0, 0));
    }

    #[test]
    fn typing_groups_until_pause_space_or_caret_move() {
        let mut d = Document::new("");
        for (i, c) in "ab".chars().enumerate() {
            d.insert(&c.to_string(), i as f64 * 0.5);
        }
        d.insert(" ", 1.0); // not a word char: its own group
        d.insert("c", 1.2);
        d.insert("d", 3.0); // pause > 1 s
        assert_eq!(d.text(), "ab cd");
        let mut texts = vec![];
        while d.undo().is_some() {
            texts.push(d.text());
        }
        assert_eq!(texts, ["ab c", "ab ", "ab", ""]);

        // Moving the caret between keystrokes splits the group.
        let mut d = Document::new("xy");
        d.set_selections(Selections::single(Selection::caret(1)));
        d.insert("a", 0.0);
        d.set_selections(Selections::single(Selection::caret(0)));
        d.insert("b", 0.1);
        assert_eq!(d.text(), "bxay");
        d.undo();
        assert_eq!(d.text(), "xay");
    }

    #[test]
    fn undo_redo_restore_text_and_selections() {
        let mut d = Document::new("a\nb\nc");
        d.set_selections(Selections::new(vec![sel(0, 0), sel(2, 2), sel(4, 4)], 1));
        let before = d.selections().clone();
        d.insert("-", 0.0);
        assert_eq!(d.text(), "-a\n-b\n-c");
        let after = d.selections().clone();
        assert_eq!(
            after.iter().copied().collect::<Vec<_>>(),
            vec![sel(1, 1), sel(4, 4), sel(7, 7)]
        );
        assert_eq!(after.primary(), sel(4, 4));
        let r0 = d.revision();

        let undone = d.undo().unwrap();
        assert_eq!(apply_edits("-a\n-b\n-c", &undone), "a\nb\nc");
        assert_eq!(d.text(), "a\nb\nc");
        assert_eq!(d.selections(), &before);
        assert!(d.revision() > r0);

        let redone = d.redo().unwrap();
        assert_eq!(apply_edits("a\nb\nc", &redone), "-a\n-b\n-c");
        assert_eq!(d.selections(), &after);

        // Typing right after a redo does not join the redone group.
        d.insert("z", 0.1);
        d.undo();
        assert_eq!(d.text(), "-a\n-b\n-c");

        // A new edit clears redo.
        d.insert("q", 5.0);
        assert!(d.redo().is_none());
    }

    #[test]
    fn typing_over_a_selection_replaces_it() {
        let mut d = Document::new("hello");
        d.set_selections(Selections::single(sel(4, 1)));
        d.insert("i", 0.0);
        assert_eq!(d.text(), "hio");
        assert_eq!(d.selections().primary(), Selection::caret(2));
    }

    #[test]
    fn journal_replays_edits_undo_and_redo_or_says_resync() {
        let mut d = Document::new("hello\nworld\n");
        let start = (d.revision(), d.rope().clone());
        d.insert("X", 0.0);
        d.set_selections(Selections::single(Selection {
            anchor: 6,
            head: 11,
        }));
        d.insert("there", 5.0);
        let mid = (d.revision(), d.rope().clone());
        d.undo();
        d.undo();
        d.redo();
        let replay = |(rev, mut rope): (u64, Rope), d: &Document| {
            for c in d.changes_since(rev).expect("in the journal") {
                c.apply(&mut rope);
            }
            rope.to_string()
        };
        assert_eq!(replay(start, &d), d.text(), "from the start");
        assert_eq!(
            replay(mid, &d),
            d.text(),
            "from the middle, through undo and redo"
        );
        assert_eq!(d.changes_since(d.revision()).unwrap().count(), 0);
        assert!(
            d.changes_since(d.revision() + 1).is_none(),
            "from the future"
        );
        for i in 0..JOURNAL_CAP + 5 {
            d.insert("z", i as f64 * 10.0);
        }
        assert!(d.changes_since(0).is_none(), "fell behind: resync");
        let recent = d.revision() - 3;
        assert_eq!(d.changes_since(recent).unwrap().count(), 3);
    }

    #[test]
    fn changed_from_gives_each_reader_the_lowest_change() {
        let mut d = Document::new("abcdef");
        assert_eq!(d.changed_from(0), Some(None));
        d.set_selections(Selections::single(Selection::caret(4)));
        d.insert("x", 0.0);
        let cs = ChangeSet::replace(7, [(1..2, "")]).unwrap();
        d.edit(cs, EditKind::Other, 0.0).unwrap();
        assert_eq!(d.changed_from(0), Some(Some(1)));
        assert_eq!(
            d.changed_from(1),
            Some(Some(1)),
            "a reader one change behind"
        );
        assert_eq!(
            d.changed_from(2),
            Some(None),
            "a reader that has seen it all"
        );
        d.undo();
        assert_eq!(d.changed_from(2), Some(Some(1)));
        d.redo();
        assert_eq!(d.changed_from(3), Some(Some(1)));
        assert_eq!(d.changed_from(99), None, "a revision it never had");
    }

    #[test]
    fn spanning_change_replaces_only_what_differs() {
        let mut rng = Rng(23);
        for _ in 0..3000 {
            let (n, m) = (rng.below(14), rng.below(14));
            let (a, b) = (rng.text(n), rng.text(m));
            // Often share a start or an end, so the trimming has work to do.
            let b = match rng.below(3) {
                0 => format!("{a}{b}"),
                1 => format!("{b}{a}"),
                _ => b,
            };
            let rope = Rope::from_str(&a);
            let (cs, span) = ChangeSet::spanning(&rope, &b);
            let mut r = rope.clone();
            cs.apply(&mut r);
            assert_eq!(r.to_string(), b, "{a:?} -> {b:?}");
            let old: Vec<char> = a.chars().collect();
            let new: Vec<char> = b.chars().collect();
            let suf = old.len() - span.end;
            assert!(span.start + suf <= new.len(), "{a:?} -> {b:?}");
            assert_eq!(old[..span.start], new[..span.start]);
            assert_eq!(old[span.end..], new[new.len() - suf..]);
        }
        // An append to a text bigger than one rope chunk is a plain insertion at the end.
        let big = "line of a log\n".repeat(10_000);
        let (cs, span) = ChangeSet::spanning(&Rope::from_str(&big), &format!("{big}more\n"));
        assert_eq!(span, big.len()..big.len());
        assert!(cs.bytes() < 100, "only the appended text: {}", cs.bytes());
    }

    #[test]
    fn reload_keeps_carets_and_follows_an_append() {
        let mut d = Document::new("a\nb\nc\nd\n");
        d.set_selections(Selections::new(vec![sel(2, 2), sel(8, 8)], 1));
        d.reload("a\nb\nc\nd\ne\n", 0.0);
        let got: Vec<_> = d.selections().iter().copied().collect();
        assert_eq!(got, vec![sel(2, 2), sel(10, 10)], "the end caret follows");
        // A caret inside a replaced span keeps its line.
        let mut d = Document::new("a\nb\nc\nd\n");
        d.set_selections(Selections::single(Selection::caret(4)));
        d.reload("1\n2\n3\n4\n", 0.0);
        assert_eq!(d.selections().primary(), Selection::caret(4));
        d.undo();
        assert_eq!(d.text(), "a\nb\nc\nd\n", "a reload undoes like an edit");
    }

    /// A 5 MB file reloaded 50 times, appended to and rewritten whole: what the undo history
    /// and the journal hold stays under their byte caps (B4 of the user study).
    #[test]
    fn reloads_keep_the_history_bounded() {
        let base = "0123456789abcdef serial log line\n".repeat(5 << 20 >> 5);
        let mut d = Document::new(&base);
        let mut text = base.clone();
        for i in 0..50 {
            text.push_str(&format!("appended record {i}\n"));
            d.reload(&text, i as f64);
            assert_eq!(d.rope().len_bytes(), text.len());
        }
        assert!(
            d.history_bytes < 1 << 20 && d.journal_bytes < 1 << 20,
            "appends hold only what they add: {} {}",
            d.history_bytes,
            d.journal_bytes
        );
        let body = &base[1..base.len() - 1];
        let mut prev = String::new();
        for i in 0..50 {
            // A new first and last byte: the whole text differs, as when a log is rotated.
            let c = if i % 2 == 0 { "X" } else { "Y" };
            prev = std::mem::replace(&mut text, format!("{c}{body}{c}"));
            d.reload(&text, 100.0 + i as f64);
        }
        assert_eq!(d.text(), text);
        let held: usize = d.undo.iter().chain(&d.redo).map(|g| g.bytes).sum();
        assert_eq!(held, d.history_bytes, "the running count is right");
        let journal: usize = d.journal.iter().map(|(_, c)| c.bytes()).sum();
        assert_eq!(journal, d.journal_bytes);
        let newest = d.undo.last().map_or(0, |g| g.bytes);
        assert!(
            d.history_bytes <= UNDO_BYTES + newest,
            "{}",
            d.history_bytes
        );
        assert!(d.journal_bytes <= JOURNAL_BYTES, "{}", d.journal_bytes);
        assert!(d.undo.len() < 20, "older rewrites let go: {}", d.undo.len());
        // A reader the trimmed journal no longer reaches resyncs from the text.
        assert!(d.changes_since(1).is_none());
        // The newest reload can still be undone.
        d.undo();
        assert!(d.text() == prev);
    }

    #[test]
    fn undo_history_is_capped_by_bytes_and_keeps_the_newest() {
        // Each whole-text swap holds both texts: just under 2 x 4 MB a group.
        let n = UNDO_BYTES / 16 - 1024;
        let (a, b) = ("a".repeat(n), "b".repeat(n));
        let mut d = Document::new(&a);
        for i in 0..20 {
            d.reload(if i % 2 == 0 { &b } else { &a }, 0.0);
        }
        assert!(d.history_bytes <= UNDO_BYTES, "{}", d.history_bytes);
        let mut undone = 0;
        while d.undo().is_some() {
            undone += 1;
        }
        assert_eq!(undone, 8, "as many groups as fit");
        assert_eq!(d.text(), a, "an even number of swaps back");
        // A group bigger than the cap is kept while it is the newest.
        let mut d = Document::new("");
        d.insert("x", 0.0);
        d.insert(&"c".repeat(UNDO_BYTES + 1), 10.0);
        assert_eq!(d.undo.len(), 1, "the older group let go");
        assert!(d.undo().is_some());
        assert_eq!(d.text(), "x");
    }

    #[test]
    fn stale_change_is_refused() {
        let mut d = Document::new("abc");
        let cs = ChangeSet::replace(4, [(0..1, "x")]).unwrap();
        assert!(d.edit(cs, EditKind::Other, 0.0).is_none());
        assert_eq!(d.text(), "abc");
        assert!(d.undo().is_none());
        assert_eq!(d.revision(), 0);
    }
}
