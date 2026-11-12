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
  - Each query or text change rescans the whole file, line by line, so there is no incremental search yet.
  - Replace all replaces at most the first 10,000 matches (`find.rs`, `MAX_MATCHES`).
  - A match never spans a line break, in regex mode too. That is by design (§4.21), but a pattern like `a\nb` finds nothing.

## AtomaCode search, Go to file and layout v2 (ADR 0008)

- **The first time search results are drawn, one frame takes about 20 ms.** egui rasterizes the glyphs of the new text in that frame. Measured: 19.1 and 20.7 ms on the first draw. Once the glyphs are rasterized, the worst frame while 10,000 results stream in is 10.9 ms (`search.rs`, `bench_search_10k_files`).
- **No loading orb:** `Searching… {n} results` and `Indexing… {n} files` are text only; §5 and §6 call for the 14px orb.
- **Search results are not live.** A change on disk to a file in the results only offers `Search again`.
- **Replace all refuses when the results hit the 10,000 cap,** and asks you to narrow the search.
- **Files that aren't open have no undo after Replace all** (ADR 0008, by design); the confirmation says so.
- **Every new file in the folder starts a fresh walk for Go to file,** so ignore rules apply to it. A folder whose build writes many files that `.gitignore` does not exclude repeats the walk. Not measured: a walk of 10,000 files took about 50 ms in the search benchmark.
- **The bottom panel tabs and the agent panel slot are not built.** With only Output shipped, the header looks as before (ADR 0008 decision 4).

## AtomaCode processes and foundations (ADR 0009)

- **On macOS and Linux, a crash of AtomaCode can leave grandchildren running.** Children lead their own process group, which a normal stop or kill ends. But nothing kills the group when AtomaCode dies. Agents exit when their stdin closes (S1, on Windows); a shell tool they started may not. Windows is covered by the kill-on-close Job Object, tested.
- **Killing a Unix process group after all of it has exited** could in theory signal a new group that reused the id (`proc.rs`, `shortcut:` on `kill`).
- **The login-shell environment** (macOS and Linux GUI launches) needs `env -0`. A shell slower than 10 s is skipped, and programs then get AtomaCode's own environment. The first program started can wait up to that long.
- **Markdown (`markdown.rs`):**
  - Links are coloured and underlined but not clickable yet.
  - Images show their alt text.
  - Tables are monospace rows with `│` between cells, not aligned columns.
  - Streaming re-parses only the last two top-level blocks. A link whose reference definition arrives later stays unresolved in earlier blocks.
- **Line diffs (`diff.rs`)** split lines at `\n`. A file with only CR line breaks diffs as one line, which is correct but coarse.
- **The edit journal keeps the last 1,024 changes,** including whole-file ones such as a reload. A large reloaded file is held there, as well as in undo.
- **The shown Output channel is not remembered across restarts.** AtomaCode channel rows have no time in the panel; the log file has UTC times.
- **`proc.rs`, `rpc.rs`, `diff.rs`, `markdown.rs` and the edit journal have no user yet.** They are the seams M5, M6 and M9 build on, tested on their own.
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
