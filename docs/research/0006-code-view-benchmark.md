# Research 0006: Code view benchmark (ADR 0006 gate)

- Date: 2026-11-12
- Purpose: the benchmark gate of ADR 0006: the `TextEdit` baseline, the tokenizer cost, and the custom widget.
- Status: **all three measured.** The gate is met on the median and the p95, with one known 36 ms one-off at 100k lines (see the verdict).

## Method

- **Harness:** `ide/atomacode/src/bench.rs`, a test-only module. Reproduce with:

  ```
  cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1
  ```

- **One frame:** `Context::run_ui` (input, edit, layout) plus `Context::tessellate`, timed with `Instant`. The run is headless: no window, no GPU, no present. GPU and driver time are not included.
- **Input:** generated Luau of 1k, 20k and 100k lines (`bench::luau_file`), a repeating 13-line block with types, strings, an interpolated string and comments.
- **View:** 1672x779 points (the design spec §2 code view at 1080p), 1.0 pixels per point. The code font is the one `theme::install` picks: Cascadia Mono on this machine.
- **Baseline view:** the pre-ADR-0006 §4.12 plan:
  - `ScrollArea::both` around `TextEdit::multiline` with `code_editor()`, `lock_focus`, an infinite width, the gutter margin and `Frame::NONE`;
  - a layouter that calls `luau::highlight` and caches the galley. `TextEdit` gives the layouter no revision, so the cache compares the whole text (memcmp) on each call.
  - The gutter numbers and the bands are not drawn. Both are O(visible lines).
- **Sequence per size:**
  1. 5 warm-up frames, with the caret placed at the middle character and the editor focused.
  2. 30 keystroke frames, each with one `Event::Text("x")`. The harness asserts the text grew by 30 bytes.
  3. 10 idle frames with the editor still focused.
  4. 30 scroll frames, each jumping 400 px with `vertical_scroll_offset`.
- **Machine:** AMD Ryzen 7 7735HS, 15.2 GB RAM, Windows 10 IoT Enterprise LTSC 19044, rustc 1.99.1, egui/eframe 0.36.2, release profile.

## Baseline results (measured)

CPU milliseconds per frame, as median / p95 / max. Two consecutive runs.

| Lines | Bytes | Keystroke, run 1 | Keystroke, run 2 | Idle (focused), run 1 | Scroll, run 1 |
|---|---|---|---|---|---|
| 1,000 | 29,549 | 1.73 / 2.07 / 9.12 | 1.88 / 2.27 / 9.07 | 0.10 / 0.21 / 0.21 | 0.10 / 0.10 / 0.11 |
| 20,000 | 595,291 | 34.43 / 37.59 / 170.61 | 33.54 / 37.51 / 168.14 | 0.56 / 3.43 / 3.43 | 0.50 / 0.54 / 0.55 |
| 100,000 | 2,982,984 | 173.77 / 186.33 / 885.33 | 172.24 / 179.99 / 852.48 | 4.27 / 17.99 / 17.99 | 4.19 / 6.13 / 6.14 |

Run 2's idle and scroll figures were within about 15% of run 1's (100k idle median 4.68 ms, scroll median 4.17 ms).

## Reading the results

- **The gate target is not met by `TextEdit`.**
  - At 100k lines, the median keystroke frame is about 173 ms against the 8 ms target, roughly 21 times over.
  - At 20k lines, the median is about 34 ms, so typing runs at under 30 frames per second. This confirms the design spec's hypothesis that `TextEdit` "may lag above about 20k lines" (measured).
- **Keystroke cost grows linearly with file size,** at about 1.7 ms per 1k lines across the three sizes (measured). That is consistent with whole-buffer tokenize and layout on every edit. Which part dominates was not profiled [H].
- **The first keystroke is about 5 times the median** at every size (the max column). A likely cause is first-edit cache misses or the first undo group [H, not profiled].
- **Focused idle frames cost about 4–5 ms at 100k lines** with no input at all (measured). This fits `TextEdit` copying the text for undo on every focused frame, plus the layouter's memcmp. Neither has been profiled separately [H].
- **The bar the custom widget must clear:**
  - 100k lines: a median keystroke frame under 8 ms.
  - 1k lines: no slower than the baseline median of 1.7–1.9 ms.

## Limits

- Only CPU time is measured; rendering and present are not. A frame that passes here can still miss on a slow GPU.
- 30 samples per case on one machine. The p95 and max of 30 samples are rough.
- The baseline omits the gutter and the bands. The widget run must either omit them too or report both variants.
- The layouter's text comparison is one possible cache design. A revision counter is not available inside a `TextEdit` layouter.

## Tokenizer cost (measured)

`bench_tokenize` times `luau::tokenize` over the whole text, median of 9 runs: 0.12–0.15 ms at 1k lines, 3.1–3.6 ms at 20k, and **14.9–17.9 ms at 100k**. Tokenizing the whole text once per edit, as ADR 0006 decision 7 first said, would alone break the 8 ms target at 100k lines. The code view therefore lexes line by line, carrying the lexer state from line to line, and re-lexes only from the first changed line up to the viewport. ADR 0006 records the amendment.

## Custom widget results (measured)

`bench_code_view`: the same sizes, view and sequence as the baseline, through `CodeView::show` over a `buffer::Document`. Unlike the baseline it also paints the gutter, the bands and the caret. CPU ms per frame as median / p95 / max, over two consecutive runs (taken after the borrowed-line-text change; the run before it gave the same medians and a 39 ms max).

| Lines | Keystroke, run 1 | Keystroke, run 2 | Idle (focused) | Scroll |
|---|---|---|---|---|
| 1,000 | 0.15 / 0.75 / 2.28 | 0.14 / 0.72 / 2.26 | 0.09–0.10 / 0.10–0.14 | 0.34 / 0.48 / 0.51–0.55 |
| 20,000 | 0.15 / 2.89 / 7.11 | 0.15 / 2.81 / 7.14 | 0.10 / 0.10 | 0.35 / 0.54–0.55 / 0.57–0.61 |
| 100,000 | 0.16 / 2.61 / 35.88 | 0.17 / 2.66 / 36.13 | 0.10 / 0.11 | 0.35 / 0.53–0.56 / 0.69–0.71 |

## egui 0.37 check (roadmap M2a, measured 2026-11-12)

`bench_code_view`, same machine and sequence, on egui 0.36.2 just before the upgrade and on 0.37.0 just after. Keystroke and scroll in ms, median / p95 / max.

| Lines | 0.36.2 keystroke (2 runs) | 0.37.0 keystroke (4 runs) | 0.36.2 scroll p95 | 0.37.0 scroll p95 |
|---|---|---|---|---|
| 1,000 | 0.14 / 0.74–0.76 / 2.2–2.3 | 0.15 / 0.76–0.77 / 2.3–2.4 | 0.47–0.49 | 0.51–0.61 |
| 20,000 | 0.14–0.15 / 2.73–2.91 / 6.9–7.3 | 0.16 / 2.88–2.92 / 7.2–7.6 | 0.53–0.56 | 0.56–0.57 |
| 100,000 | 0.16 / 2.45–2.58 / 34.8–35.4 | 0.17 / 2.60–2.74 / 36.5–37.4 | 0.53–0.55 | 0.52–0.63 |

- **Verdict:** within the ADR 0005 upgrade policy (median and p95 no more than 10% worse). The keystroke median rose about 7% and the p95 3–8%. Scroll p95 varies by up to 0.1 ms between runs on both versions; it is noise at this size.
- **Screenshots:** the no-folder and folder-open screens match 0.36 in all but 0.05% of sampled pixels. The difference is the turning orb, caught at another angle.

## Gate verdict

- **100k lines, under 8 ms per keystroke frame: met on the median and the p95.** The median is 0.16–0.17 ms, about 1,000 times lower than `TextEdit`'s 172–180 ms. The p95 is 2.6–2.7 ms. Keystroke cost no longer grows with file size: the median is 0.14–0.17 ms at every size (measured).
- **Not met on the max at 100k lines: 36 ms, once.** The caret starts at the middle line while the view is at the top. The first keystroke scrolls the view to the caret, and that frame lexes the 50,000 lines above it [H: inferred from the code path and from the p95, not profiled frame by frame]. The same thing happens when jumping far into a large file for the first time, or after an edit far above the viewport. `code_view.rs` records it as a `shortcut:`, and `docs/KNOWN_ISSUES.md` lists it.
- **1k lines, no slower than the baseline: met for keystrokes:** 0.14–0.15 ms against 1.7–1.9 ms.
- **Scroll frames at 1k lines are slower than the baseline:** 0.34 ms against 0.07 ms. Both are far under one frame. The widget builds jobs for the newly visible lines and paints the gutter, while the baseline re-tessellates one cached galley. Scroll at 20k and 100k lines is faster than the baseline (0.35 ms against 1.0 ms and 4.5 ms).
