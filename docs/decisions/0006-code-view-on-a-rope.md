# ADR 0006: The code view is a custom egui widget on a rope, not `TextEdit`

- Status: **accepted**. The owner approved it as written on 2026-11-12, including the `ropey` dependency and the proposed benchmark pass condition.
- Date: 2026-11-12
- Decided by: project owner
- Evidence:
  - `docs/research/0005-ide-and-harness-needs.md`, Part A §4 (egui `TextEdit` read in source) and synthesis §3 (milestone M1).
  - `docs/research/0006-code-view-benchmark.md`, the measured `TextEdit` baseline: a 173 ms median keystroke frame at 100k lines, and 1.7–1.9 ms at 1k lines.
- Amends: ADR 0005 and `docs/ATOMACODE_DESIGN.md` §4.12, but only how the code view is built. The visual design is unchanged.

## Context

- **What is planned today.** ADR 0005 and design spec §4.12 build the code view on `egui::TextEdit` with a layouter. That code view does not exist yet: `Editors::code_ui` in `ide/atomacode/src/editor.rs` and both functions in `luau.rs` are `todo!()`. So the choice made now replaces a plan, not working code.
- **What changed.** On 2026-11-12 the owner made AtomaCode the main priority, to become a full IDE and an agent harness. Every feature that comes after the code view needs to know exactly which text changed:
  - LSP incremental sync;
  - tree-sitter reparsing;
  - the git gutter;
  - agent edits applied to open buffers and reviewed hunk by hunk;
  - multi-cursor editing.
- **What `TextEdit` cannot do.** This was read in the egui source; research 0005 Part A §4 has the file references.
  - Its `TextBuffer` trait requires one contiguous `&str`, so a rope cannot back it.
  - It has one cursor range per widget. No multi-cursor exists.
  - Its undo stores whole `(CCursorRange, String)` snapshots, grouped by a 1 s timer. It copies the whole text for undo on every frame the editor has focus.
  - It lays out the whole buffer every frame. The paragraph cache is still O(N).
  - It reports no edit ranges, only the mutated `String`.
- **The spec already flagged the risk.** Design spec, verification notes: relaying out the whole galley on every keystroke "may lag above about 20k lines" (an untested hypothesis).

## Decision

1. **Buffer.** `Buffer.text` becomes a `ropey::Rope` (ropey 1.x, pinned to 1.6).
   - Line endings and the final newline are kept exactly as read. The existing rule stands: saving an unedited buffer writes the bytes it read.
   - ropey indexes by char, which matches egui's char-based cursors. It converts char, byte, line and UTF-16 positions in O(log n).
2. **One edit primitive.** All text changes are a `ChangeSet`: a sequence of retain, delete and insert over chars, in the style of Helix's `Transaction`. One `apply` function mutates the rope and returns:
   - the inverse change, for undo;
   - the changed ranges, from which LSP (UTF-16) and tree-sitter (byte and point) events are derived later.

   Every edit source goes through `apply`:
   - typing, paste and cut;
   - undo and redo;
   - find/replace;
   - reload from disk;
   - later, LSP workspace edits and agent writes. An ACP `fs/write_text_file` call is diffed against the buffer into a `ChangeSet`.
3. **Selections.** The model holds `Vec<Selection>` plus a primary index from the start. v1 may expose a single cursor in the UI. Adding multi-cursor later is then a UI change, not a model rewrite.
4. **Undo.**
   - v1 uses linear undo and redo stacks of (change, inverse, selections before and after).
   - Grouping is explicit. Consecutive typed word characters merge. A group breaks on a newline, a caret jump, a paste, a command, or a pause longer than 1 s.
   - An undo tree is a later, additive change.
5. **Rendering.**
   - The code view is a custom widget inside `ScrollArea::both().show_viewport`.
   - Only visible lines are laid out. Each line gets its own `LayoutJob`, built from the rope slice and the cached token spans. The galley is cached per line by (line revision, `pixels_per_point`, font size).
   - Caret, selections, bands and the pinned gutter are painted with `Painter`.
   - Line height stays fixed and wrap stays off, so §4.12 rule 4 (one row per line) still holds. All §4.12 visuals, colours and metrics are unchanged.
6. **Input.** The widget handles egui `Event`s directly: `Text`, `Key`, `Copy`, `Cut`, `Paste` and `Ime`. It sets `PlatformOutput.ime` itself.
   - It supports at least the keys of design §7, row "Editor".
   - It adds Up, Down, PageUp and PageDown, Shift+Tab to outdent, and mouse click, drag and double-click to select a word.
   - Esc keeps the §7 behaviour: the first Esc leaves the editor, and with nothing focused, Esc returns to it.
7. **Highlighting in v1.** v1 keeps the hand-written tokenizer in `luau.rs`.
   - ~~It runs over the whole text once per buffer revision, not once per frame, and stores the token spans.~~ **Amended 2026-11-12 after measurement:** whole-text tokenizing costs 15–18 ms at 100k lines (research 0006), which alone breaks the gate. Instead, the lexer runs one line at a time and carries its state (open long bracket, open interpolation, pending `function`/`type`) to the next line. The code view caches lexed lines, drops the cache from the first changed line (`Document::take_changed_from`), and re-lexes lazily only up to the last visible line.
   - tree-sitter is a separate, later decision. Its Luau grammar has not been compile-tested with tree-sitter 0.27 (research 0005 §5).
8. **`TextEdit` stays** for single-line inputs: the command palette, search fields, rename and commit boxes.
9. **Module layout.** Two modules in `ide/atomacode/src/`. No new crate or directory.
   - `buffer.rs`: the rope, `ChangeSet`, selections and history. It has no egui dependency, so it can be unit-tested without a UI.
   - `code_view.rs`: the egui widget.

   `editor.rs` keeps its public `Editors` interface. `Buffer.text` changes type inside the binary crate.

## Amendment 2026-11-13: folding (roadmap M7c)

Approved by the owner on 2026-11-13: folding by indentation and by the language server's folding ranges.

1. **Rows, not lines.** Decision 5's "one row per line" becomes "one row per visible line". Wrap stays off. A fold hides the lines after its header line, up to its last line. Every place that turned a line into a y (painting, the gutter, hit-testing, following the caret, jumps, Up and Down, PageUp and PageDown) goes through a row map instead.
2. **The row map.** The folded ranges are merged into sorted top-level intervals of hidden lines, with a prefix sum of hidden lines. Line to row and row to line are a binary search: O(log f) for f folds. Nested folds inside a folded one stay folded, but only the outer one hides lines.
3. **Folds follow edits.** A fold is stored as the char range of its hidden lines and mapped through each change in the edit journal (`Document::changes_since`, `ChangeSet::map_pos`). An edit inside a hidden range unfolds that fold. So does a caret or a jump landing in it. If the journal has moved on, every fold opens.
4. **Where folds come from.** The language server's `textDocument/foldingRange` when it offers it. Otherwise, indentation: a line is a fold header when the next non-blank line is indented deeper, and the fold runs to the last line indented deeper than the header.
5. **Module.** `folds.rs` holds the fold set, the row map and the indentation ranges. It has no egui dependency and is unit-tested on its own. `code_view.rs` draws the chevrons and the `⋯` marker and handles the keys.
6. **Gate** (roadmap M7): a benchmark with 5,000 folds in the 100k-line file, keystroke median under 8 ms; row/line round-trip tests; fold mapping through edits.

## Amendment 2026-11-15: soft wrap and the minimap

The owner's word to build what was not built: soft wrap and a minimap, both off by default (`[editor] wrap`, `[editor] minimap`; ADR 0023).

1. **Screen rows over folded rows.** The fold row map stays as it is. With wrap on, each document line has a number of screen rows, and each folded row a start counted in screen rows (`Wrap::starts`, a prefix sum). A y on screen maps to a folded row by a binary search in it, and back by an index. Without wrap a folded row is one screen row, as before, and none of this is kept.
2. **A line's rows are estimated, then measured.** A line is first counted as its chars at one width, at the text's width (the view's, less the gutter, the margins, the scroll bar and the minimap). When the line is laid out, egui's own word wrap (`LayoutJob::wrap.max_width`) gives its real rows, which replace the estimate. The estimate is made again from the first line an edit changed, and for every line when the width changes; the starts are made again only when a line's rows or the folds changed.
3. **Painting walks a line's rows.** The selection, find matches, the bracket outline and squiggles are drawn per galley row (`CodeView::spans`); the caret, the current-line band and the gutter's bands cover the rows the line shows; the number is on its first row. Without wrap a galley has one row and the result is the old one.
4. **Up and Down step screen rows,** keeping the preferred x. A caret exactly where a line wraps shows at the start of the next row (`prefer_next_row`), so Down from there goes on. Home and End stay at the line's start and end.
5. **Nothing scrolls sideways** while wrapping.
6. **The minimap** is 96 px at the view's right edge, over the text: each folded row 2 px tall, each char 1 px wide in its token's colour, gaps for spaces, tabs 4 wide, a band over the rows on screen. It scrolls with the view when the file is taller than it. A press or a drag in it puts that row in the middle of the view; the text under it takes no mouse. Lines not lexed yet are drawn in the text's colour.
7. **Gate:** the benchmark with each one on (`bench_code_view_wrap_and_minimap`), keystroke median under 8 ms at 100,000 lines, and the benchmark with both off unchanged (STATUS, 2026-11-15).

## Amendment 2026-11-16: very long lines (user study item B3)

Two testers measured that a line was laid out and drawn whole however long it was: a 4 MB one-line file made AtomaCode panic (exit code 101) after taking about 2.5 GB, because egui's vertex buffer for the line (335,592,000 bytes) went over wgpu's 256 MiB limit; a 1 MB line took 750 to 880 MB and drew at about 6 frames a second. A session that lists such a tab crashed again on every start. Minified files, one-line logs, hex dumps and base64 blobs are everyday files.

1. **A long line is laid out only where it shows.** A line over 10,000 chars (`LONG_LINE`, the same number as VS Code's `editor.stopRenderingLineAfter`) is laid out as galleys of its part on screen, never whole. Below it a line stays one galley, at most about 800 KB of vertices, which egui caches. Unwrapped, the slice is cut at multiples of 1,024 chars (`SLICE`), with 512 to 1,536 chars beyond each side of the view, so it changes, and egui lays it out again, once per 1,024 chars of scrolling. Wrapped, it is each screen row on screen and one more above and below.
2. **Columns map to x by the advance of `0`.** Column `c` of a long line is at `c * advance`; wrapped, at row `c / cols`, x `(c % cols) * advance`, where `cols` is the text's width over the advance. Inside the slice, the slice's galley places each char, so the caret, clicks, the selection, find matches, the bracket outline and squiggles agree with what is drawn. A tab or a wide char inside the slice is drawn at its own width, so the text after it in the slice sits further right than its column says, and moves back when the slice moves on (KNOWN_ISSUES). The scroll width of such a line is its chars times the advance.
3. **Positions are measured from the slice.** 10 MB of chars is about 80 million points, where an `f32` is exact only to 8 points. A long line's positions are kept relative to the slice's first column (`Shaped::x0`), and the slice's offset is added in `f64` where it meets the screen (painting, clicks), so every char lands on its pixel.
4. **Wrapping a long line breaks every `cols` chars,** not at word breaks: the count is exact, so its rows need no layout to be known. Lines up to 10,000 chars wrap at word breaks as before.
5. **Colours.** A line over 20,000 bytes is drawn plain under every lexer, Luau's too, as grammars already did (`grammar::MAX_LINE`, VS Code's `maxTokenizationLineLength`); the state the line starts in carries over it, and it is not hashed, since hashing 10 MB cost about 11 ms a keystroke [measured]. Semantic colours are not drawn on a line over 10,000 chars.
6. **Nothing else reads the whole line each frame:** the minimap reads only the chars it has room for, Left, Right, Backspace and Delete look 128 chars around the caret for graphemes, and screen readers get the slice on screen.
7. **Gate:** `bench_code_view_long_line`, one line of 1 MB and of 10 MB, unwrapped and wrapped: every frame bounded whatever the line's length, the process far under 1 GB, and the other code view benchmarks unchanged (STATUS, 2026-11-16).

## Amendment 2026-11-16 (second): every char of a long line in one cell

A review of the amendment above found, by reading the code, that decision 2 broke down on tabs and wide chars: drawn at their own width inside the slice while columns elsewhere were placed by the advance, one tab in the last slice of an unwrapped line put the End caret past the scroll width, out of reach [confirmed by a test: x 2,328 in an 800-point view]; much CJK text could leave the followed caret off screen once the slice moved; and wrapped, rows with tabs or wide chars ran past the text's width and were cut off.

1. **Decision 2 is replaced: each char of a long line takes one cell, one advance of `0` wide** (`in_cells`), so the galley of any piece agrees with `c * advance` wherever the line is cut. A tab is laid out as a space. A char whose `glyph_width` is not the advance gets a section of its own, its font scaled to the advance if it is wider. A combining mark (a char that extends the grapheme before it) stays in its base's section, as alone the shaper would give it a dotted circle, a glyph with no char of its own; one with no char before it in its section is drawn as a space. The piece is laid out, each section's first glyph compared with its cell, and, if any is off, laid out again with each section's `leading_space` moving it there. Rejected: wide chars over two cells, as terminals do, since a column would no longer be at `c * advance` and placing one would need the widths of every char before it.
2. **The scroll width** of an unwrapped long line is at least where its slice's galley ends, so a glyph that still overruns its cell cannot put the line's end out of reach.
3. **Gate:** the existing tests, a new one with tabs, CJK, an emoji, a wider icon, a narrower square and a combining mark (End, following the caret, clicks, every char within 1.5 points of its cell, wrapped rows within the view), and `bench_code_view_long_line` with a mixed line beside the hex one: hex unchanged, mixed bounded (5.4 ms a keystroke at 10 MB; STATUS, 2026-11-16).

## Amendment 2026-11-16 (third): a growing file keeps memory bounded (user study item B4)

A tester kept a 50 MB serial log open while appending a line every 150 ms: private memory went from 511 MB to 1,191 MB in about 1.2 s, and he killed it [measured by the tester; reproduced: the old build passed 1.5 GB after 8 appends]. Decision 2 sent a reload through `apply` as one whole-text change, so each reload kept the old text in undo (the inverse), the new text in undo (the change) and again in the edit journal. Undo was capped only by count (10,000 groups) and the journal by count (1,024 changes), so nothing bounded the bytes.

1. **A reload changes only what differs** (`Document::reload`, `ChangeSet::spanning`): one replaced range between the common start and the common end of the old and new text, found by comparing bytes chunk by chunk (one pass, no line diff: a histogram diff of 470,000 lines on every append would likely cost far more than the read [hypothesis, not measured]). An append is an insertion at the end, so undo and the journal hold the appended text and nothing else. The reload stays one undo step, as decision 2 said, and every reader (views, folds, the LSP client, snippets) gets an exact incremental change from the journal.
2. **Carets:** a selection outside the replaced range is mapped through the change, so it keeps its text, and a caret at the end follows an append. One inside the range keeps its line, at the line's start, clamped (the old behaviour, which applied to every caret before). When the primary caret was at the end, the view scrolls to it (tail -f, as in VS Code); otherwise the scroll offset is left as it was.
3. **Undo has a byte cap as well as the count cap:** about 64 MB of changed text (`UNDO_BYTES`, counting each step's inserted text in its change and its inverse, plus its runs). Past it the oldest groups go first, but the newest group is kept whatever its size, so the last edit can always be undone.
4. **The journal has a byte cap too:** 16 MB (`JOURNAL_BYTES`). A change over it leaves the journal at once; a reader behind it resyncs from the whole text, as it already did when it fell behind the count cap, which is what a change that size costs anyway.
5. **Rejected:** replacing the document wholesale with no undo on a silent reload. It frees the most memory for a rewritten file, but every reload would make every view re-lex from line 0, open every fold and send the language server the whole text, and Ctrl+Z after a reload would stop working. With decision 1 an append costs what it appends, and decisions 3 and 4 bound the worst case.
6. **Gate:** a unit test reloads a 5 MB document 50 times by appends (history and journal under 1 MB) and 50 times by whole-text rewrites (both under their caps, the running counts equal to the sums, the last reload undoable); a 50 MB log in the release build with a line appended every 150 ms for 30 s stays flat (STATUS, 2026-11-16).

**Amended 2026-11-16 (review of B4): following needs the end on screen.** Decision 2 scrolled to the end whenever the primary caret was there. Scrolling with the wheel or the scroll bar does not move the caret, so someone following a log who scrolled up to read an earlier line was pulled back to the bottom on every append. Now the view follows only when the caret is at the end and the document's last row is on screen (`CodeView::reload`, `shows_end`): in the viewport the view last laid out, or in the one a pending scroll or reveal will show, so several appends between two frames still follow. Otherwise the caret is still mapped to the new end but the scroll is left as it was; scrolling back to the end resumes following. A restored tab not shown yet is judged by its restored scroll offset and a default view 600 points tall, so it may not follow until it is first shown (KNOWN_ISSUES).

## Verification gate

**Result (2026-11-12, research 0006):** items 1 and 3 hold. Item 2 holds on the median (0.16 ms at 100k lines) and the p95 (2.7 ms). The max misses at 100k lines: 36 ms, once, when the view first scrolls past 50k unlexed lines. That is listed in `docs/KNOWN_ISSUES.md`.

The decision is confirmed only if all three hold:

1. **Correctness tests in `buffer.rs`:**
   - applying a change and then its inverse gives back the original text, as a property test over random edits;
   - an unedited buffer saves byte-identical text, for LF, CRLF, mixed endings and no final newline;
   - char↔UTF-16 conversion is right for surrogate pairs;
   - selections map correctly through edits before, after and across them.
2. **A reproducible benchmark with a recorded baseline** (AGENTS.md performance rule):
   - Input: a generated Luau file at 1k, 20k and 100k lines.
   - Measurement: CPU time per frame for one keystroke (edit, layout and tessellation), and per frame while scrolling.
   - Baseline: a throwaway `TextEdit` + layouter harness built to the §4.12 plan. Record it before the widget is built.
   - Pass condition (approved with this ADR; the numbers are an estimate, not derived from measurement) [H]: at 100k lines, under 8 ms per keystroke frame (one 120 Hz frame), and no slower than the baseline at 1k lines.
3. **`cargo fmt`, `cargo clippy` and the build pass**, and the installers' smoke tests still pass.

## Consequences

- **AtomaCode owns text editing behaviour.** That covers caret movement, word boundaries, clipboard, IME and tab/column maths.
- **Known limits in v1.** These go to `docs/KNOWN_ISSUES.md` when the code lands.
  - The caret moves by char, not grapheme, as `TextEdit` also does. Moving by grapheme needs `unicode-segmentation` later.
  - There is no bidi support.
  - Screen readers lose the AccessKit text node that `TextEdit` provides. A custom AccessKit node for the code view is follow-up work. This is a real accessibility regression the owner must accept or schedule.
- **v1 ships later than a `TextEdit` code view would** [H: research 0005 estimates 2–4k LOC for the widget baseline]. The code view is not built twice, and LSP and the harness can build on exact edit ranges from the start.
- **Design spec edits** (applied on acceptance):
  - §2 (layout table, code view row);
  - §4.2 (Ln/Col comes from the model, not `cursor_range`);
  - §4.12 egui notes 1, 3, 5 and 6;
  - §7 (Editor and Esc rows);
  - the verification notes.

  The visual design does not change.
- **New dependency:** `ropey` 1.6 (MIT OR Apache-2.0). Measurable reason: O(log n) line and position conversion and O(1) snapshot clones, which background LSP and agent work need. Helix uses it.
- **ADR 0005's fallback still stands, narrowed.** ADR 0005 said that if egui's text editing is too slow, that gets measured before switching frameworks. This ADR stays on egui and replaces only the widget.

## Alternatives considered

- **Build v1 on `TextEdit` as planned and replace it later.** Fastest to v1. But the code view, gutter, bands and jump would be written twice. Until the replacement, LSP would have to send the whole document on every change, multi-cursor would be impossible, and agent edits could not be mapped to ranges. Rejected, because LSP and the harness come right after v1.
- **`egui_code_editor`.** It wraps `TextEdit`, so it has the same limits, and its current release needs egui 0.37.
- **Wrap or fork `TextEdit` to take a rope.** The `as_str` requirement and whole-galley layout run through the whole widget. Removing them amounts to the rewrite chosen here, plus a fork to maintain.
- **Switch UI framework** (GPUI from Zed, floem from Lapce). It would redo all the approved chrome and reverse ADR 0005. Zed's editor crates are GPL-family [U], so their code could not be reused.
- **`crop` or ropey 2.0 instead of ropey 1.x.** Both index by byte. crop's own benchmarks claim it is faster, and ropey 2.0 is still a beta. ropey 1.x indexes by char like egui, is stable, and is proven in Helix. The buffer is behind `buffer.rs`, so the rope can be swapped later.

## Open questions

- **egui 0.37 upgrade** (research 0005, decision 2). The widget uses only basic APIs: `ScrollArea::show_viewport`, `Painter`, `Event` and `PlatformOutput.ime`. Whether those are unchanged in 0.37 is not checked [U]. Decide on the upgrade before or right after this work, not during it.
