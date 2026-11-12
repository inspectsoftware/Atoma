# Known issues

Each entry gives the issue, where it is in the code, and when it would be worth fixing.

## AtomaCode code view (ADR 0006)

- **Screen readers cannot read the code view.**
  - The custom widget does not yet expose an AccessKit text node; `TextEdit` did.
  - This is an accessibility regression the owner accepted with ADR 0006.
  - Fix: add an AccessKit node for the code view.
- **The caret moves by character, not by grapheme.**
  - An emoji with a skin-tone modifier takes several steps. `TextEdit` behaves the same way.
  - Fix: use `unicode-segmentation` when it matters.
- **There is no bidi support.**
- **IME composition is not shown inline.**
  - Committed text is inserted, and the candidate window is placed at the caret.
  - The preedit text itself is not drawn in the code view (`code_view.rs`, `keyboard`).
- **One-off lexing stall on large files.**
  - The first scroll or jump deep into a large file lexes every line above the viewport in one frame, as does an edit far above the viewport.
  - That takes about 36 ms for 50k lines (research 0006).
  - Fix: stop re-lexing once a line's end state matches the cached one (`code_view.rs`, `shortcut:` on `valid`).
- **A `\` at the end of a line does not continue a string onto the next line** for highlighting (`luau.rs`, `lex_line`).
- **The horizontal scroll width only grows.**
  - It is the widest line laid out so far, so deleting a long line leaves extra scroll room (`code_view.rs`, `max_width`).
- **Drag-selecting does not scroll at the edges.**
  - Dragging past the edge of the view does not auto-scroll.
  - Triple-click does not select a line.
- **The tab strip scrolls only with a horizontal wheel or Shift+wheel.** A plain vertical wheel does not scroll it (§4.9).
- **The Output separator rows have no time.**
  - `app.rs` passes an empty `at`, because std has no local time and no date crate is in the build.
  - The rows read `RUSTUDIO CONNECTED · {PROJECT}` without `· hh:mm:ss`.
- **No "Reading folder…" or "Reading sourcemap.json…" loading rows.**
  - Folders and the sourcemap are read synchronously on the UI thread, so the 150 ms loading orb (§5) never shows.
  - A very large folder or sourcemap would stall a frame instead.
- **Deeply nested sourcemaps fail to load.**
  - Sourcemap nesting is limited by serde_json's recursion limit, about 63 instance levels, not the 256 the skeleton's doc comment named.
  - Deeper sourcemaps show the SOURCEMAP ERROR state.
- **Clicking a file in the Files tree keeps keyboard focus in the tree.** Press Esc or click the code to type (§7 does not say which should happen).
- **Find (§4.21) is limited:**
  - It searches literal text only; regex would need the `regex` crate.
  - Each query or text change rescans the whole file, so there is no incremental search yet.
  - Replace all replaces at most the first 10,000 matches (`find.rs`, `MAX_MATCHES`).
- **Undo is limited:**
  - The history has no size limit.
  - Every Backspace or Delete press is its own undo step. Only typed word characters group, per ADR 0006.

## AtomaCode settings, keymap, sessions and saving (ADR 0007)

- **A save replaces the file, so hard links to it keep the old content.**
  - On Unix the new file also gets the saving user as owner, and loses extended attributes. Only the permissions are copied.
  - Read-only files and files that can't be renamed over are written in place instead (`files.rs`, `write_atomic`).
  - Fix: write in place when a file has more than one link, if this comes up.
- **Keymap limits:**
  - On macOS, `ctrl` in `keymap.toml` means ⌘, as in the defaults. The Control key itself can't be bound.
  - Key names are egui's names in any case (`Escape`, `PageDown`, `F3`) or egui's own aliases in their exact case (`Esc`, `Down`). `esc` in lower case is not recognised.
  - Widget keys (tree, Output, banner, sheet, editor editing keys) can't be rebound.
- **Opening another folder still needs dirty files saved or closed first,** even with hot exit on (`app.rs`, `open_folder`).
- **`after_delay` auto-save leaves a restored unsaved buffer alone until it is edited again** (`editor.rs`, `auto_save`).
- **Settings problem rows stay in Output after the file is fixed,** since Output is a log. They have no time, like the separator rows.
- **Each session write copies the full text of every unsaved buffer on the UI thread.**
  - The file write itself runs on a background thread. A write happens at most every 2 s while something changes.
  - Not measured. A very large unsaved file could cost a few milliseconds per write.
  - Fix: copy only buffers whose revision changed since the last write.
