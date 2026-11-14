# Status

**Phase 0: research and architecture.** No compiler code yet. The AtomaCode skeleton exists (ADR 0005).

## Done

- Masterplan written (`docs/MASTERPLAN.md`).
- Repository created with `AGENTS.md`.
- Vision draft (`docs/VISION.md`).
- ADR 0001, language direction: systems language, ownership with no GC, novel syntax, original design in memory, concurrency, effects and tooling.
- Week 1 technology survey (`docs/research/0001-technology-survey.md`).
- Masterplan updated for ADR 0001: VM role, memory model, Phase 4 scope, benchmark competitors.
- Memory model paper experiment (`docs/research/0002-memory-model-experiment.md`). The candidate model survives with six added rules. ADR 0002 is **accepted, conditional** on a formal core of the rules and a prototype checker.
- Errors and effects paper experiment (`docs/research/0003-effects-experiment.md`). ADR 0003 is **accepted**: failure plus suspension as effects, and allocators as values, not an effect.
- ADR 0004, syntax foundations (**accepted**): ownership sigils (`~` mutable, `^` move, plain read) and braces.
- Syntax sketch (`docs/research/0004-syntax-sketch.md`): the test programs written in draft Atom syntax. The owner accepted all 8 surface proposals.
- `docs/LANGUAGE_SPEC.md` 0.1 draft: lexical and syntactic grammar, semantics summary, and subset S0 for the Week 4 prototype. The owner accepted the 10 formalization decisions.
- AtomaCode skeleton (ADR 0005, `ide/atomacode`): the design spec, the app shell and theme, and module interfaces. Most module bodies are still `todo!()`: the editor, Luau highlighting, the trees, Output and the link.
- ADR 0006 (**accepted** 2026-11-12): the code view is a custom egui widget on a `ropey` rope, not `TextEdit`. Design spec §4.12 and §7 are updated to match.
- Research 0005 (`docs/research/0005-ide-and-harness-needs.md`): what AtomaCode needs as a full IDE and as an agent harness like T3 Code. It includes a gap analysis, a proposed build order and the decisions that need the owner.

## Open decisions for Phase 0

Record each decision as an ADR in `docs/decisions/`.

- Soundness check for ADR 0002: a formal core of the rules plus a prototype checker that accepts the seven programs and rejects known-unsound variants.
- Restricted contexts (`noalloc`, `nopanic`, real-time): a later ADR.
- Syntax: the items not designed yet are listed in research 0004, section 7.
- VM: register-based bytecode is recommended; not yet decided.
- Backend: Cranelift first is recommended; not yet decided.
- IDE UI framework: GPUI or egui, chosen with a small prototype.

## Next

**Priority (owner, 2026-11-12):** AtomaCode comes first, as a full IDE and as an agent harness. Language work resumes after the IDE.

1. Milestone M1, the editor core (ADR 0006):
   - ~~record the `TextEdit` baseline benchmark~~: done, research 0006. The 100k-line median keystroke frame is 173 ms, against an 8 ms target.
   - the Luau tokenizer (`luau.rs`): done, with tests;
   - ~~build `buffer.rs` with its correctness tests~~: done. It has the rope (`ropey` 1.6, line breaks LF/CRLF/CR only), `ChangeSet` with inverse, `map_pos` and `edits`, multi-selections, linear undo/redo with typing groups, and UTF-16 positions. 14 tests. It is not yet wired into `editor.rs`.
   - ~~build `code_view.rs`~~: done. The custom egui widget handles:
     - viewport-only layout, the pinned gutter, bands, the caret and IME placement;
     - keyboard: typing, Enter (in the file's line ending), Backspace and Delete (CRLF as one char, Ctrl for words), arrows, Home/End, PageUp/PageDown, Ctrl+A/Z/Y, Tab to indent and Shift+Tab to outdent;
     - the clipboard, with pasted line endings normalised;
     - mouse: click, Shift+click, drag and double-click;
     - jump with the static band.

     Lexing is per line (ADR 0006, amended decision 7). It has 9 tests. `Editors::code_ui` and `focus_code` use it; the other `Editors` methods are still `todo!()`.
   - ~~pass the benchmark gate~~: met on the median and the p95 (research 0006). The 100k-line median keystroke frame is 0.16 ms, against 180 ms for `TextEdit`. There is one 36 ms one-off at 100k lines, listed in `docs/KNOWN_ISSUES.md`.
   - ~~implement the remaining `Editors` methods~~: done. `editor.rs` has no stubs left. It covers:
     - open (with the §5 error texts), save and save-all with exact bytes, the saved check, and failed saves with Retry;
     - close, close requests and tab cycling;
     - disk changes: own saves ignored by hash, clean buffers reloaded silently, Changed and Deleted banners with Reload / Keep mine / Close tab and Alt+R / Alt+K;
     - `jump_to` with the past-the-end status;
     - the tab strip (§4.9) and the banner (§4.10).

     The shared painters it needs are done: `pill`, `micro_job`/`micro_label`, `focus_ring`, `close_x`, `check` and `arc`. It has 7 tests.
   - ~~implement the rest of the skeleton~~: done. There are no `todo!()` left in `ide/atomacode`.
     - `link`: protocol v1, the loopback listener, connection replacement, the 64 KiB line cap, port-busy and retry.
     - `rustudio`: project detection, the `rustudio.toml` sourcemap path, sourcemap parsing, dotted-name resolution, untrusted-path containment, the three location forms, and the Instances tab with its §5 states and legend.
     - `files`: the `notify` watcher, the lazy Files tree, and the tree rows and §7 keys shared by both tabs.
     - `output`: the §4.13–§4.16 panel, the 10,000-row cap, counts, F8, the new-lines chip and the empty states with the orb.
     - `paint`: every shared painter.

     67 tests pass.
   - First visual check, 2026-11-12: the release build was run against a sample rustudio project, with a stand-in rustudio client speaking protocol v1, and checked from screenshots. It covered:
     - the no-folder hero;
     - the folder-open hero;
     - the Files and Instances trees;
     - the code view with tabs and a jump band;
     - Output live with error and warning rows;
     - the status chips, including the connect beam.

     Two layout bugs were found and fixed: the side switch inset, and link styling on unresolvable Output rows.
   - Not checked yet: interactive use by hand (typing, clicking, dragging, resizing), the unsaved-changes sheet, and DPI scaling other than 100%.
- Milestone M2, commands and navigation, has started (2026-11-12):
  - **Find and replace** (Ctrl+F / Ctrl+H, F3, §4.21, `find.rs`): a literal query with case and whole-word options, match outlines in the code view, Replace, and Replace all as one undo step.
  - **Command registry and palette** (Ctrl+Shift+P, §4.20, `commands.rs`): every §7 app shortcut now runs through one registry, which the palette also lists, with fuzzy matching.
  - It has 8 tests and was checked from screenshots.
  - Next in M2: Ctrl+P file finder (reusing the palette and its matcher) and project search. The owner approved the `ignore`, `grep-searcher`, `grep-regex` and `regex` crates on 2026-11-12.
  - **M2b spec accepted (2026-11-12, ADR 0008):** layout v2 (icon side switch, bottom tabs, a right dock for the agent panel, views hidden until shipped), the Search view, Go to file, Go to line, and regex in the find bar (design spec §2, §4.5, §4.13, §4.21, §4.23–§4.25).
- **M2b done (2026-11-12):**
  - **Side panel:** the icon switch (Files, Instances, Search) with tooltips, and view names in the label rows. `paint::segmented` takes N segments.
  - **Search view** (`search.rs`, Ctrl+Shift+F):
    - searches as you type (150 ms debounce) on background threads with the `ignore` crate's parallel walk;
    - respects `.gitignore` in and out of git repositories, skips `.git` and binary files, and reads unsaved buffers from memory;
    - include and exclude globs; results grouped by file with count pills and highlighted previews, capped at 10,000;
    - keyboard navigation; `Search again` after disk changes;
    - Replace all with a confirmation: one undo step per open buffer, crash-safe writes for other files.
  - **Go to file** (Ctrl+P, `index.rs`): a background file index kept current from the watcher; file-name matches rank first; recent files for an empty query; `file:line`.
  - **Go to line** (Ctrl+G).
  - **Regex in the find bar** (`.*`, Alt+E): `$1` and `${name}` in replacements; `Invalid regex` with the parser's message. Literal search now uses the same matcher.
  - **Session:** remembers the side view, the side panel width, the bottom panel height and the recent files.
  - **Crates:** `ignore` 0.4.34 and `regex` 1.13.1. `grep-searcher` and `grep-regex` were approved but are not needed: the benchmark below passes without them.
  - **Benchmarks** (release build, Windows 10, measured 2026-11-12; `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`):

    | Gate | Target | Measured |
    |---|---|---|
    | Go to file, 50,000 paths, per keystroke | under 8 ms | median 3.89 ms, p95 5.67 ms, max 5.80 ms |
    | Project search, 10,000 files, first result | under 200 ms | 1.4–1.7 ms (warm file cache) |
    | Project search, 10,000 files, a full walk with no results | — | 52–61 ms |
    | No frame over 16 ms while 10,000 results stream in | under 16 ms | max 10.9 ms, median 1.25 ms, after glyph warm-up; the very first draw of result text took 19–21 ms (KNOWN_ISSUES) |

    One fix came from the benchmark: results are now taken in at most 4 ms per frame.
  - **Tests:** 97 pass (10 new), 5 benchmarks ignored. `cargo fmt` and clippy `-D warnings` are clean.
  - **Visual check** of the release build on a sample project, from screenshots: the icon switch, the Search view with 6 results in 4 files (a `.gitignore`d file skipped), and Go to file ranking `srvmain` to `Main.server.luau`. One fix came from it: previews now keep 12 characters before the match instead of 24, so the match shows at the default panel width.
  - **Not built yet:** the bottom panel tabs and the agent panel slot, by ADR 0008 decision 4. The loading orb in `Searching…` and `Indexing…`.
  - **Not checked by hand yet:** typing in the Search view, Replace all, and Go to line in the running app (headless tests only).
  - CI run for M2b (commit 23244ad): green on Windows, macOS and Ubuntu, and the xvfb window smoke test passed.
- **M4 done (2026-11-12), ADR 0009 (accepted):**
  - **`proc.rs`:** every child process starts here.
    - Programs are found on `PATH`/`PATHEXT` without a shell. npm `.cmd` shims run as `node <script>`; any other batch file is refused. The format was checked against npm's `cmd-shim` 8.0.0 template.
    - Windows: `CREATE_NO_WINDOW`, started suspended, then put in its own kill-on-close Job Object and resumed. Unix: its own process group.
    - `stop` closes stdin, waits, then kills the tree.
    - macOS and Linux GUI launches read the login shell's environment once.
    - The reviewed `unsafe` is in this file only.
  - **`rpc.rs`:** `Content-Length` framing and a `Connection` (writer thread, reader thread, stderr lines) for LSP (M6) and DAP (M12).
  - **`diff.rs`:** imara-diff histogram line hunks, and a `ChangeSet` from one text to another.
  - **`markdown.rs`:** pulldown-cmark blocks; only visible blocks are laid out; streaming re-parses the tail.
  - **The edit journal on `Document`:** `changes_since(revision)`, the last 1,024 changes, or `None` meaning resync.
  - **Output channels:** `rustudio` and `AtomaCode` behind a chip in the Output header. Settings problems and AtomaCode's errors go to the AtomaCode channel and to `logs/atomacode.log` (UTC, rotated at 5 MB).
  - **Crates:** `imara-diff` 0.2.0 and `pulldown-cmark` 0.13.6, both without default features. `windows-sys` 0.61 and `libc` 0.2 were already in the build and are now direct dependencies.
  - **Gates (measured 2026-11-12, Windows 10):**

    | Gate | Result |
    |---|---|
    | A grandchild dies with its parent | Passes: `ping` started by PowerShell dies on kill; closing only the job handle (the crash case) kills the child and grandchild. Linux and macOS run the same test in CI. |
    | Framing tests | Pass: round trip, any-case headers, missing length, cut-short input, size limit, not JSON; end to end through a real child. |
    | npm shim reading | Passes for the current and the older shim format; other batch files are refused. |
    | `ChangeSet(diff(a, b))` applied to `a` gives `b` | Passes for 2,000 random pairs, including CRLF, wide chars and texts without a final newline. |
    | Markdown, 5,000 lines, under 8 ms per frame | Scrolling median 0.28 ms, max 5.2–5.5 ms; streaming median 0.15 ms, max 0.39 ms; parsing all 5,000 lines takes 2.6 ms (3 runs; every block's text unique, so egui's galley cache cannot help). |
    | Code view, no regression from the journal | 100,000 lines with the journal on and off, A/B in one session: median 0.18 ms, p95 2.6–2.8 ms, max 36–39 ms; matches research 0006's egui 0.37 numbers. |
  - **Tests:** 112 pass (15 new), 6 benchmarks ignored. `cargo fmt` and clippy `-D warnings` are clean on Windows. The Unix code paths are compiled and tested only in CI: no Linux target is installed here.
  - **Visual check:** the Output channel chip, the status message pointing to the AtomaCode channel, and the log file with UTC times, on the release build.
  - **CI run for M4 (commit 11f9131): green on Windows, macOS and Ubuntu.** The grandchild test passed on all three, as did the xvfb window smoke test. Installers from that build: `dist\AtomaCode-Setup-0.1.0.exe` (built locally), plus the `.dmg` and `.deb` from the CI artifacts.
- AtomaCode installers (2026-11-12):
  - **Windows:** `installer/AtomaCode.iss` (Inno Setup, per user by default) and `scripts/build-installer.ps1`. The build uses the static C runtime, so no VC++ DLLs ship, and it is a GUI-subsystem release build.
  - **macOS and Linux:** `scripts/build-installer.sh` builds an unsigned `AtomaCode.app` inside a `.dmg` on macOS, and a `.deb` with a desktop entry on Linux.
  - **Smoke test:** `scripts/smoke-installed.ps1`. The installed binary loads and runs `--help`; the window is not opened, because CI has no reliable GPU.
  - **CI:** `.github/workflows/installers.yml` runs the tests, builds, installs, smoke-tests and uninstalls on Windows, macOS and Ubuntu 22.04 for every push to main, every pull request and every `v*` tag, and attaches the installers to the release on tags.
  - **Checked locally:** the Windows path end to end (build, silent install, smoke test, shortcut, uninstall).
  - **CI:** the repo is on GitHub (`inspectsoftware/Atoma`, private) since 2026-11-12. The first workflow run passed on all three OSes, including the macOS and Linux packaging.
  - **Logo (2026-11-14):** the owner's chrome mark (two rings crossing as an A) is the app icon. The masters live in `ide/atomacode/assets/` (PNGs from 16 to 1024 px, `mark.ico`, the one-colour `mark-flat.svg`).
    - The window and taskbar use the 256 px PNG (`main.rs`; test `bundled_icon_decodes`).
    - Windows: the setup's own icon, and an `atomacode.ico` installed beside the exe for the shortcuts and the uninstall entry.
    - macOS: `AppIcon.icns`, built by `iconutil` from the PNGs.
    - Linux: the hicolor theme from 16 to 512 px, plus `Icon=atomacode` in the desktop entry.
    - Checked locally: the setup compiles and carries the mark. The `.icns` and `.deb` paths run only in CI.
- **v1 roadmap approved (2026-11-12):** `docs/ROADMAP.md`, milestones M2a to M13 with spikes S1–S3 and the definition of "v1 done".
- **M2a done (2026-11-12):**
  - egui/eframe 0.37; ADR 0005 amended with a policy for tracking egui releases.
  - The benchmark stays within 10% (research 0006), and screenshots match.
  - CI now runs `cargo fmt --check` and `clippy -D warnings`, plus an experimental window smoke test under xvfb on Linux, which can't fail the build.
  - Unused code removed: `ChangeSet::len_before`, `FileTree::root`, `Output::is_empty` and `rustudio::find_project_file`, with its test.
  - CI run for M2a: green on Windows, macOS and Ubuntu, and the xvfb window smoke test passed (`window smoke: ok`).
- **M3 done (2026-11-12), ADR 0007, design spec §4.22:**
  - **Settings** (`settings.rs`): TOML layered defaults < user < workspace (`.atomacode/settings.toml`), reloaded live when either file changes. `[editor]` holds `auto_save`, `auto_save_delay_ms` and `hot_exit`. `[lsp]`, `[agents]` and `[terminal]` are reserved for M6, M5 and M8. Problems become Output rows with file:line links.
  - **Workspace trust:** program-running sections in a folder's settings apply only after `Trust this folder`; the list is `trusted-folders.toml`.
  - **Keymap** (`commands.rs`): every command has a stable id; `keymap.toml` `[[bind]]` entries with chords, `when` (editor, tree, output, find) and `-id` removal. The palette shows effective keys. New commands: Trust this folder, Open settings (Ctrl+,), Open folder settings, Open keyboard shortcuts.
  - **Hot exit and session restore** (`session.rs`): tabs, carets, scroll, panels and unsaved text per folder, written on a background thread at most every 2 s and on quit. Quitting with hot exit never asks. Starting without a folder reopens the last one.
  - **Crash-safe save** (`files::write_atomic`): temp file, flush, permissions, rename, in-place fallback. Buffer hashes are FNV-1a.
  - **Auto-save** (`after_delay`, `focus_change`) and tab tooltips relative to the folder.
  - **Tests:** 87 pass, 13 of them new (3 benchmarks stay ignored); `cargo fmt` and clippy `-D warnings` clean. They cover layering, trust, keymap parsing and dispatch, crash-then-restore byte for byte, a crashed save's leftover temp file, and auto-save.
  - **Visual check** of the release build with a hand-made session and broken config files: the last folder reopened, both unsaved tabs came back dirty with CHANGED ON DISK and DELETED ON DISK, and Output showed 2 errors and 1 warning with short links. Quitting rewrote the session with the unsaved text and showed no sheet. One bug found and fixed: problems were shown twice at startup.
  - Not checked by hand yet: chords, `when` and auto-save timing in the running app (headless tests only), and the trust command.
  - CI run for M3 (commit 365c399): green on Windows, macOS and Ubuntu, and the xvfb window smoke test passed.
- **Spikes S1–S3 done (2026-11-12), research docs written:**
  - **S1, ACP on Windows** (`docs/research/0007-acp-spike.md`):
    - The crate runs from a plain thread with no tokio.
    - A Job Object is needed: the crate's own process wrapper orphans grandchildren.
    - Per their source, Claude and Codex write to disk themselves; Gemini uses the client's fs methods.
    - **Not run yet:** the logged-in turns, because no agent was logged in. That run finishes in M5's manual check.
  - **S2, luau-lsp** (`docs/research/0008-luau-lsp-spike.md`):
    - rustudio's sourcemap works as it is.
    - Roblox definitions must be passed on the command line.
    - There is no formatter, so StyLua stays the plan.
    - Two client traps: URI normalisation, and a lone CR not counted as a line break.
  - **S3, Luau debug adapter** (`docs/research/0009-luau-debug-adapter.md`): a conditional go. It needs rustudio-side work with `unsafe` FFI and a prototype first.
- **M5 started (2026-11-13): the harness MVP over ACP.**
  - ADR 0010, harness architecture: **accepted** 2026-11-13.
  - ADR 0011, agent policy: **accepted** 2026-11-13, with ask mode on Windows only (the owner's change).
  - Design spec §4.26, the agent panel.
  - Crates approved: `agent-client-protocol` 5.2.x and `futures` 0.3.
  - Build order: M5a (core, no UI), M5b (the panel), M5c (review and the gates).
  - **M5a done (2026-11-13): the harness core, with no UI yet.**
    - **`agent.rs`:**
      - the Claude, Codex and Gemini presets, plus custom agents from `[agents]`;
      - `wire_log`;
      - detection (not installed, no Claude CLI, no Node.js);
      - the command, with `CLAUDE_CODE_EXECUTABLE` set to the user's own `claude` and the host-session variables removed.
    - **`acp.rs`:**
      - our own line transport over `proc.rs`, and one connection thread per agent running `futures::executor::block_on`;
      - `initialize`, `session/new` or `session/load`, ask mode, prompt, cancel and set mode;
      - permission and file requests handed to the UI with their responders;
      - folder confinement after resolving `..` and symlinks;
      - not-logged-in detected at `session/new` or at the prompt;
      - the opt-in wire log.
    - **`thread.rs`:**
      - the Thread/Item model built from `session/update`;
      - append-only JSONL, written per settled item;
      - recovery from a torn last line and from crash gaps (the file is rewritten once).
    - **`proc.rs`:** `find` and `NODE_MISSING` added, for detection.
    - **Tests:** 141 pass (29 new); 6 benchmarks stay ignored. `cargo fmt` and clippy `-D warnings` are clean, and the release build works, on Windows.
      - The ACP tests run against an in-process fake agent over OS pipes (ADR 0010, Verification). Scenarios:
        - streaming;
        - allow and reject;
        - exact bytes (CRLF and `é`) with a line-range read back;
        - an unsaved buffer read;
        - `..` refused, plus a symlink out of the folder (where creating one is allowed);
        - cancel answering a pending permission;
        - not logged in at `session/new` and at the prompt;
        - the ask mode and a mode change;
        - `session/load` without a duplicated history;
        - a selection sent as an embedded resource.
      - Real processes: one that isn't an agent fails cleanly, with its stderr kept; Kill stops a hung program at once.
      - The new tests passed 10 runs in a row.
    - `cargo tree` shows no tokio.
    - **Not done yet:** none of this is wired to the UI (M5b), so the modules carry `expect(dead_code)` until then. The Unix-only test paths (`sleep`, `symlink`) are compiled and run only in CI.
  - **M5b done (2026-11-13): the agent panel (design §4.26).**
    - **`agent_ui.rs`:** the right dock (Ctrl+Alt+B, `toggle_agent_panel`).
      - **Header:** the agent chip with its state dot, a menu to start a thread with another agent, the thread title, history (this folder's threads) and new thread.
      - **Transcript:** user messages with the attached selection, Markdown agent messages, collapsible thoughts, tool cards (status, location link, text and unified diffs), plans, permission cards with the agent's options, error rows and stop rows.
      - **State cards:** not installed, no Claude CLI, no Node.js, starting, not logged in (with the login command and `Copy`), failed, exited and stopped (with `Restart`), and can't continue.
      - **Composer:** Enter sends and Shift+Enter adds a line. Esc stops a turn or returns to the editor. It has the selection chip, the mode chip (warn colour off the ask mode) and Send / Stop / Stop agent.
    - **Wiring:**
      - The agent's file reads get the open buffer's text. Its writes to an open file go in as one undo step and are saved (`Editors::agent_write`); other files are written with the crash-safe save.
      - Each agent's stderr goes to its own Output channel.
      - The session remembers the panel and its width.
      - Quitting stops the agent and writes the thread out.
      - A new thread starts in the ask mode on Windows, and a reloaded one gets its own mode back.
      - A past thread whose agent has no `session/load` shows that it can't be continued.
    - **`diff.rs`:** `unified`, the display diff with hunk headers.
    - **A bug found by a test:** egui's `consume_key` also takes Shift+Enter, which would have sent the message. The composer now takes the key only with no modifier.
    - **Tests:** 149 pass (8 new); 6 benchmarks stay ignored. `cargo fmt` and clippy `-D warnings` are clean, and the release build works, on Windows. The agent tests passed 10 runs in a row. The new tests are:
      - an agent's write to an open file going through the buffer (exact bytes, saved, one undo);
      - a headless draw of every item kind and every state card;
      - Enter versus Shift+Enter in the composer;
      - the display diff;
      - the can't-continue state;
      - selection lines;
      - a stop recording an open permission as cancelled.
    - **Visual check** of the release build, from screenshots taken with a temporary hook that was reverted afterwards:
      - **A prepared thread:** the header, the user message with its selection, an open thought, Markdown with a code block, a plan, a tool card with its diff and location link, a running tool with the orb, a permission card on a past thread, an error row, `Stopped` and the composer.
      - **The empty thread** (`New thread with Claude`).
      - **A live run against the S1 spike's custom agent:**
        - the agent process starts and its first message streams in;
        - the live permission card shows `Allow` and `Reject`;
        - the mode chip shows `Ask`, and `Stop` replaces `Send`;
        - the thread file is written;
        - the agent's `ping` grandchild is gone after quitting.
      - **Two fixes came from it:** diff paths are now relative to the folder, and an open permission is recorded as cancelled when the agent stops.
    - **Not checked by hand yet:** typing, clicking and the menus in the running app (headless tests and screenshots only), and real Claude, Codex or Gemini (M5c).
    - Not built yet: the Changes card and `Reject file` (M5c). The rest of the gaps are in `docs/KNOWN_ISSUES.md`.
    - **Installer:** `dist\AtomaCode-Setup-0.1.0.exe` built locally (7.5 MB). The smoke script passed on the installer build's executable.
  - **M5c, review and the gates (2026-11-13): built and measured. The manual run with real agents is still open.**
    - **The Changes card** (ADR 0010 decision 8, design §4.26):
      - When a turn ends, `thread.rs` adds a `Changes` item before its `TurnEnd`.
      - It lists AtomaCode's own writes for the agent (exact before and after, recorded in `AgentPanel::poll`) and the diffs the agent reported in its tool calls. AtomaCode's own writes win for the same file.
      - A file keeps its first before and its last after. A change back to the same text is dropped.
      - Each file row has its `+a −d` counts, an expandable diff (400 lines, then a pointer to the file), `Open` (the first changed line) and `Reject file`.
      - The note `Only changes the agent reported are listed.` shows when the agent wrote any file itself.
    - **`Reject file`:**
      - It checks that the file still holds the agent's text, at the click and again at the confirm. If not, the button turns off.
      - It asks with a confirm sheet. `confirm_sheet` in `app.rs` now serves both Replace all and Reject.
      - It puts the old text back: as one undo step and a save for an open file, with the crash-safe save otherwise. A file the turn created is deleted.
      - The thread records `rejected`.
    - **Transcript virtualisation:** only items inside the viewport are laid out and drawn; the others count with cached or estimated heights.
    - **Benchmark** `bench_transcript_2k_items` (release, Windows 10, measured 2026-11-13). The panel is 420x800 with 2,000 items in 250 turns, and every text differs. The transcript is scrolled from the bottom to the top with the mouse wheel over 240 frames.

      | Gate | Target | Before virtualisation | Measured |
      |---|---|---|---|
      | Frame time with 2,000 items | under 8 ms | median 7.16 ms, p95 8.43 ms, max 9.29 ms (failed) | median 0.16–0.17 ms, p95 0.38–0.43 ms, max 1.42–1.66 ms (3 runs) |
      | Zero repaints when idle | none | — | none 29 frames after the last scroll (wheel smoothing), every run |

    - **Tests:** 152 pass (3 new: the turn's changed files, rejecting an open file in one undo step, deleting a created file and refusing a changed one); 7 benchmarks ignored. `cargo fmt` and clippy `-D warnings` are clean. The agent tests passed 10 runs in a row.
    - **Visual check** from a screenshot with a temporary hook (reverted):
      - a Changes card with 4 files: an expanded diff, a created file in a subfolder, a file changed since (Reject off) and a rejected file;
      - the agent-reported note.
    - **Still open for M5's exit gate:** the manual run on Windows 10 19044 with real Claude, Codex and Gemini, which also finishes S1's open rows. It needs the owner to log in to each agent, and it uses their quota.
- **M6 started (2026-11-13): the LSP client.**
  - **ADR 0012, accepted 2026-11-13:**
    - a generic client, which moves the language registry here from M12 (roadmap updated);
    - luau-lsp 1.70.1 bundled;
    - the Roblox definitions downloaded on request;
    - `lsp-types` 0.97.0 and a direct `globset`.
  - **Design spec:** §4.27 Problems tab and §4.28 code intelligence.
  - **M6a done (2026-11-13): the core.**
    - **`lsp.rs`:**
      - `[lsp]` settings: the luau preset plus any `[lsp.<name>]`, and `max_lines`.
      - One server per language, started when its first file opens.
      - The JSON-RPC envelope on the UI thread. It answers `workspace/configuration` (luau-lsp gets rustudio's sourcemap path), register and unregister (an unknown id is accepted), `workDoneProgress/create` and `workspaceFolders`.
      - Sync: incremental UTF-16 `didChange` from the edit journal, through a shadow rope, batched to 100 ms, plus `didSave`.
      - Push diagnostics, keyed by path. luau-lsp's `file:///c%3A/` URIs are normalised, and publishes outside the folder are dropped.
      - Watched files (`globset`) fed from the existing watcher.
      - `$/progress`.
      - Restart after a crash, at most 3 in 60 s.
      - Files over 100,000 lines or with a lone CR get no server.
      - `Download Roblox type definitions` through the system's curl.
    - **`problems.rs`:** the Problems tab, with files and counts, keys, F8 / Shift+F8 while it is shown, and empty states.
    - **The bottom-panel tabs** (ADR 0008 decision 3) are built: `OUTPUT` and `PROBLEMS n`.
    - **The decorations seam** in `code_view.rs` draws squiggles for the active buffer.
    - **The status-bar chip:** progress, stopped and not-found states. A click shows the server's Output channel, or restarts a stopped server.
    - **Palette:** `Show Problems` (Ctrl+Shift+M), `Restart language server` and `Download Roblox type definitions`.
    - **`rpc.rs`:** a connection can run over any streams, and reports when it closed.
    - **A bug found by the property test:** an edit whose end falls between the CR and LF of a CRLF can't be addressed in LSP. Servers clamp such a position to before the CR, so the server's text drifted. Such edits now widen to cover the pair.
    - **Installers bundle luau-lsp 1.70.1:**
      - **Windows:** next to `atomacode.exe`.
      - **macOS:** inside the app (a universal binary).
      - **Linux `.deb`:** `/usr/lib/atomacode/luau-lsp`.
      - Each build downloads the release and checks its SHA-256 against `installer/luau-lsp.txt`.
      - The MIT notices for luau-lsp and Luau ship in `third-party/`.
      - The smoke test checks that the bundled `luau-lsp --version` prints `1.70.1`.
      - The Windows installer is 10.8 MB, up from 7.5 MB.
    - **Tests:** 161 pass (13 new); 8 ignored. `cargo fmt` and clippy `-D warnings` are clean. The LSP tests passed 10 runs in a row.
      - They run against an in-process fake server:
        - lifecycle, configuration, register and unregister, and progress;
        - diagnostics in luau-lsp's URI form, plus one outside the folder that is dropped;
        - an edit clearing a diagnostic, and watched files;
        - close and shutdown;
        - full sync;
        - a crash restart limit;
        - the size and lone-CR limits;
        - the settings, the sourcemap path, and URIs with spaces and non-ASCII;
        - where the bundled server is found.
      - **The property test** (roadmap M6): 300 rounds of random edits and undos with CRLF, `é` and `😀`. The text the server rebuilt equals the buffer byte for byte.
      - **The real luau-lsp 1.70.1** (ignored test, `ATOMACODE_LUAU_LSP`) on the S2 fixture, now in `ide/atomacode/tests/fixtures/luau-project`: the cross-file TypeError through the sourcemap, then an incremental edit that clears it.
    - **Visual check** of the release build with the real luau-lsp, from screenshots taken with a temporary hook (reverted):
      - the squiggle under `"two"`;
      - Problems showing `TypeError: Expected this to be 'number', but got 'string'  Luau 1000  6:26` under `Main.server.luau  src\server`;
      - `PROBLEMS 1` in the tabs, and the Luau chip.
      - No luau-lsp process was left after quitting.
      - One fix came from it: the spacing of the tab's count.
    - **Not checked yet:**
      - typing and clicking in the running app;
      - the definitions download (it fetches from the network);
      - the macOS and Linux installers, which CI covers.
      - The rest is in `docs/KNOWN_ISSUES.md`.
      - M5b adds nothing the installed app needs at run time: agents are the user's own installs (ADR 0011).
      - Not installed on this machine. CI does the install and uninstall on all 3 OSes once the commits are pushed.
  - **M6b done (2026-11-13): code intelligence (§4.28).**
    - **`intel.rs`**, asking only when the server offers each feature and dropping answers the editor has moved past:
      - **Completion:** opens on a trigger character, the first typed word character, or Ctrl+Space. Fuzzy filtering with the palette's matcher, re-asking when the list is incomplete. Kind glyphs, details, and the selected item's documentation beside it. Enter or Tab inserts `textEdit` plus `additionalTextEdits` as one undo step; snippets become plain text.
      - **Signature help:** on the server's trigger characters, with the active parameter in semibold (label strings or UTF-16 offsets), `1/n` and Alt+Up / Alt+Down. Closes on `)`, Esc, or a caret move.
      - **Hover card:** after the mouse rests 500 ms, or `Show hover` at the caret. Diagnostics at that position come first, then the Markdown.
      - **Go to definition** (F12, Ctrl+Click) and **Find references** (Shift+F12, into the Search view as `{n} references to {word}`).
    - **`code_view.rs`** reports the caret's screen rect, the hovered char and Ctrl+Click. **`search.rs`** can show a reference list.
    - **Palette:** `Show completions` (Ctrl+Space), `Show hover`, `Go to definition` (F12), `Find all references` (Shift+F12).
    - **Tests:** 169 pass (8 new); 9 ignored. `cargo fmt` and clippy `-D warnings` are clean. The LSP, intel and Problems tests passed 10 runs in a row.
      - Against the fake server: completion filter and accept as one undo step, signature open and close, hover Markdown, definition jump and references.
      - The active parameter's range from luau-lsp 1.70.1's real answer (UTF-16 offsets) and from a label with an emoji.
      - **The real luau-lsp 1.70.1** (ignored tests): completion lists `add` and `greeting` from the required module, signature help inside a call, definition lands in `Util.luau`, and typing `(` after `Util.add` through `Intel` opens signature help.
    - **Visual check** of the release build with the real luau-lsp, from screenshots taken with a temporary hook (reverted): the completion popup after `Util.`, and the signature card `function Util.add(a: number, b: number): number` with `a: number` in semibold above the caret.
      - Finding: egui counts a widget as focused only while the OS window has focus, so a background window draws no caret and no popups. The first scripted run lacked window focus; that is how the app should behave.
    - **Not checked yet:** the hover card and definition jump in the running app (unit-tested only); typing by hand.
    - `intel.rs` is the roadmap's `completion.rs`: it grew to hold every §4.28 popup.
  - **M6c done (2026-11-13): the rest and the gates.** M6's CI gate runs from this commit on.
    - **Symbols:** `Go to symbol in file` (Ctrl+Shift+O) and `Go to symbol in folder` (Ctrl+T) are palette modes. Nested symbols are flattened with their parent as the detail. The folder is asked 150 ms after the last key.
    - **Rename (F2):** a field over the word. Enter sends `textDocument/rename`. The `WorkspaceEdit` applies as Replace all does (`Editors::change_file`): open buffers get one undo step, other files the crash-safe save. A change to more than one file, or to a file that isn't open, asks first in Replace all's sheet.
    - **Code actions (Ctrl+.):** a menu below the caret, preferred actions first with a mint dot. An action without its edit is resolved (`codeAction/resolve`) when picked, and its command goes out after its edit (`workspace/executeCommand`). The light bulb dot shows in the gutter 300 ms after the caret stops, for quick fixes and preferred actions.
    - **Format document (Shift+Alt+F):** `format.rs` runs `stylua --search-parent-directories -` from the file's folder, through `proc.rs`, stopped after 5 s. The output goes in as one undo step. `[format] on_save` (off by default) and `[format] stylua` are trust-gated like `[lsp]`.
    - **The client now advertises** `documentSymbol` (hierarchical), `rename`, `codeAction` (literals, `isPreferred`, data, resolve of `edit`), `workspace/symbol`, `workspaceEdit.documentChanges` and `executeCommand`.
    - **Bugs found and fixed:**
      - A file of exactly `max_lines` lines with a final line break counted one line more, so a 100,000-line file got no server. It now counts lines as a person does.
      - **A crash from M6b:** with the mouse resting on a char whose hover was already asked, the hover timer computed `Duration::from_secs_f64(inf)` and panicked. The scripted screenshots hit it.
      - The definitions download had no stall guard. curl now gets `--connect-timeout 20 --speed-limit 1024 --speed-time 30`.
    - **What luau-lsp 1.70.1 does** [measured]:
      - it offers document and workspace symbols, rename, and code actions with `resolveProvider`;
      - it renames a local (3 edits for `Util` in the fixture) but answers `Unable to find symbol to rename` for a table field;
      - it offers `Sort requires`, `Sort services`, `Extract to local variable`, `Extract to function` and `Inline variable` without quick fixes, and Extract has its edit only once resolved.
    - **Tests:** 175 pass (6 new); 12 ignored. `cargo fmt` and clippy `-D warnings` are clean. The LSP, intel, Problems, format and palette tests passed 10 runs in a row.
      - Against the fake server: symbols for the file and the folder; rename across an open and a closed file, with one undo step; code actions sorted, applied, resolved and executed; the light bulb; the rename field and Esc.
      - The real StyLua 2.6.0 (ignored, `ATOMACODE_STYLUA`): the project's `stylua.toml` from a subfolder, a parse error's message, and 240 KB through the pipes.
      - **The real luau-lsp 1.70.1** (ignored, run locally, and in CI from now on): everything M6b checked, plus symbols, renaming a local, a resolved Extract, and `game:` completing `GetService` with the Roblox definitions that `download_definitions` fetched.
        - Locally the 7.4 MB docs file failed to download on this network (`Connection was reset` after 9.5 min). The test ran with the definitions file from the same function (`ATOMACODE_LUAU_STATE`).
    - **Benchmark** (roadmap M6 gate, `bench_code_view_with_lsp`, release, this machine), CPU ms per frame. Each frame also polls and syncs the server and runs `Intel::frame`:

      | 100k lines | keystroke median | p95 | max |
      |---|---|---|---|
      | no server | 0.20 | 3.03 | 44.86 |
      | fake server | 0.27 | 3.73 | 47.31 |
      | luau-lsp 1.70.1 | 0.24 | 3.41 | 49.65 |

      The gate is a median under 8 ms. The max is the first keystroke, with or without a server. Not covered: diagnostics arriving while typing (the run is under a second; a luau-lsp recheck at this size takes about 1.2 s).
    - **CI:** a `Real luau-lsp tests` step runs the ignored real-server tests on the luau-lsp each build downloads and checks against `installer/luau-lsp.txt`, on all 3 OSes.
    - **Visual check** of the release build with the real luau-lsp, from screenshots taken with a temporary hook (reverted): the rename field over `Util`, the code-action menu with luau-lsp's 4 actions, and `Go to symbol in file` with the fixture's 7 symbols.
      - Finding: the rename field opens with the caret after the word, not the word selected. egui 0.37 collapsed a preset selection, both before and after the field took focus (tested headless). It's in `docs/KNOWN_ISSUES.md`.
    - **CI run 43488574290** (after a fix to the step's binary lookup): the 3 real luau-lsp tests pass on Windows, macOS and Linux, including the full definitions download and `game:` completion. Installers built, installed and smoke-tested on all 3. **M6's exit gate is met.**
    - **Not checked yet:** typing a rename and applying a code action by hand; format on save in the running app.
- **M7 started (2026-11-13): editing completeness.**
  - **Owner decisions:** folding by indent and by language-server ranges (amending ADR 0006 and §4.12, in M7c); `unicode-segmentation` 1.13.3 approved and added; tree-sitter stays out of v1. Roadmap updated with the M7a/b/c order.
  - **Design spec:** §4.29 Editing, and the §7 editor row.
  - **M7a done (2026-11-13): typing aids and line commands.**
    - **`editing.rs`:** pure operations on a `Document`. Each works at every caret and is one undo step:
      - the file's indent unit;
      - Enter with auto-indent after Luau block openers (Luau-lexer aware, so comments and strings don't count), with a bracket pair split onto three lines;
      - dedent on `end`, `else`, `until` and closing brackets;
      - bracket and quote pairs: wrap, step over, Backspace inside an empty pair;
      - bracket matching;
      - comment toggle with the file type's token;
      - move, copy and delete lines; select line (Ctrl+L and triple-click).
    - **`buffer.rs`:** `Document::edit_with` sets the carets for edits that mapping can't place. Backspace runs group like typing (`EditKind::Deleting`), and history keeps 10,000 groups.
    - **`code_view.rs`:** the keys; Left, Right, Backspace and Delete by grapheme; Tab inserts the file's unit; the bracket-match outline.
    - **Tests:** 183 pass (8 new); 12 ignored. `cargo fmt` and clippy `-D warnings` are clean. The editing tests use marked text (`|` carets, `«…»` selections), and cover CRLF files, multiple carets and single undo steps. A code-view test drives the keys end to end.
    - **Benchmark** (release, this machine): 100k lines, keystroke median 0.21 ms, p95 3.47 ms, against 0.20 and 3.03 before M7a. No regression; the gate is 8 ms.
    - **Not checked yet:** typing in the running app; the Japanese IME (M7b).
    - CI run 43499831488 passed on all 3 OSes.
  - **M7b done (2026-11-13): multi-cursor and the code view's mouse, IME and tab-strip issues.**
    - **`editing.rs`:**
      - add a caret (Alt+Click) or one on the line above or below (Ctrl+Alt+Up/Down);
      - next occurrence (Ctrl+D) and all occurrences (Ctrl+Shift+L);
      - keep only the primary (Esc).
    - **`code_view.rs`:**
      - column select (Shift+Alt+drag) by x;
      - drag auto-scroll past the top or bottom edge;
      - Esc belongs to the view only while there are extra carets;
      - the IME's composing text drawn at the caret;
      - after an edit the scroll width shrinks to the widest visible line.
    - **`editor.rs`:** a vertical wheel over the tab strip scrolls it sideways.
    - **Lexing:** each cached line keeps its text hash and start state. An unchanged line is kept instead of lexed again, walked in order with `lines_at`. This fixed a gate miss the new benchmark found: 100 carets at 100k lines took a 42 ms median per keystroke before, 4.7 ms after.
    - **Tests:** 186 pass (3 new); 13 ignored.
      - A property test: N carets typing equals N independent inserts, 200 random cases with `é`, `😀` and line breaks.
      - Carets and occurrences.
      - Alt+Click, Esc, Ctrl+D and IME preedit through the code view.
    - **Benchmarks** (release, this machine), CPU ms per frame:

      | 100k lines | keystroke median | p95 | max |
      |---|---|---|---|
      | 1 caret | 0.19 | 2.98 | 48.21 |
      | 100 carets | 4.71 | 7.30 | 57.74 |

      The max is the first keystroke after the warm-up. The first deep lex is in KNOWN_ISSUES, due in M7c.
    - **Not checked yet:** the Japanese IME by hand; Shift+Alt drag and the auto-scroll in the running app.
  - **M7c done (2026-11-13): folding, the lexing budget, and the rest of M7.**
    - **ADR 0006 amended** (folding, approved by the owner): one row per visible line, through a row map. Design spec §4.12 rule 4 and §4.29 updated.
    - **`folds.rs`:**
      - closed folds as hidden char ranges, mapped through the edit journal, opening when an edit touches them;
      - top-level line intervals with prefix sums, so rows and lines convert both ways in O(log f);
      - indentation ranges.
    - **`code_view.rs`:**
      - painting, the gutter, hit-testing, Up/Down/PageUp/PageDown, jumps and following the caret go through rows;
      - a chevron column and the `⋯` marker; Ctrl+Shift+[ and ];
      - carets a fold hides go to its header, and a caret landing in a fold opens it.
    - **`intel.rs` and `lsp.rs`:** the client advertises `foldingRange` and asks for it once the text rests. luau-lsp 1.70.1 answers [measured; asserted in the real-server test].
    - **Palette:** `Fold all`, `Unfold all`.
    - **Lexing budget:** 4 ms per frame, with lines not reached yet drawn plain, checked on entry to `lex_to` too. The first deep jump went from about 40 ms in one frame to 18 frames of at most 6.6 ms.
    - **`luau.rs`:** a `"` or `'` string ending its line with `\` or `\z` goes on to the next line.
    - **Ctrl+Tab** by most recent use while Ctrl is held (`recent_tab`, `recent_tab_back`). Ctrl+PageDown and Ctrl+PageUp keep `next_tab` and `prev_tab` in strip order.
    - **Status bar:** encoding, line ending and indentation.
    - **Tests:** 191 pass (5 new); 15 ignored. `cargo fmt` and clippy `-D warnings` are clean. 5 runs in a row passed.
      - Folds: indentation ranges, the row/line round trip, mapping through edits.
      - Folding through the code view: keys, Down, typing on a header, Fold all, a jump opening a fold.
      - String continuation, MRU switching, and folding ranges from the fake server.
    - **Benchmarks** (release, this machine), CPU ms per frame at 100k lines:

      | Case | keystroke median | p95 | max |
      |---|---|---|---|
      | 1 caret | 0.23 | 5.71 | 7.95 |
      | 100 carets | 4.99 | 8.54 | 9.23 |
      | all folded (7,693 folds) | 4.54 | 6.78 | 8.80 |
      | with a server (fake) | 0.26 | 4.76 | 7.49 |
      | first jump to line 60,000 | 4.37 (18 frames) | | 6.60 |

      Gates: medians under 8 ms and the first jump's max under 16 ms are all met. The 100-caret and folded keystroke frames also carry the lexing that catches up after the 5-frame warm-up, up to 4 ms each.
    - **Visual check** of the release build from a screenshot with a temporary hook (reverted): `Fold all` on a Luau file, with chevrons and `⋯` markers on three headers and the line numbers skipping the hidden lines; the status bar reading `UTF-8 · LF · Tabs · Ln 1, Col 1`.
    - **M7's exit gate:** met except the manual check with the Japanese IME, which needs the owner.
    - CI run 43504350033 passed on all 3 OSes.
- **M8 started (2026-11-13): the terminal.**
  - **ADR 0013 accepted:** `alacritty_terminal` 0.26.0 without serde; pwsh first; the shell's Job Object; agents' commands through pipes.
  - **Design spec:** §4.30 and §7.
  - **M8a done (2026-11-13): the terminal core and the Terminal tab.**
    - **`terminal.rs`:**
      - **Shell:** `Terminal::start` runs it in `alacritty_terminal`'s pseudo-terminal, with TERM and COLORTERM set for the shell only (not through `tty::setup_env`, which would set them in AtomaCode's own environment).
      - **Events:** an `EventListener` wakes the UI on every event. `poll` answers the shell's queries (`PtyWrite`, size and colour requests) and takes titles and exits.
      - **Drawing:** our renderer, with runs of cells per row, colours and attributes, the cursor, selection, the scrollback wheel and resize.
      - **Input:** keys as xterm sequences, Ctrl+C copy-or-interrupt, and bracketed paste.
      - **Tab:** `Terminals` holds the tab's chips, `+` and `×`; `[terminal]` comes from settings.
    - **`proc.rs`:** `Adopted` puts a process another library started into a kill-on-close Job Object. It is the new `unsafe` the owner approved, one call, with its SAFETY comment.
    - **`output.rs` and `app.rs`:** the `TERMINAL` tab; `Show terminal`, `New terminal`, `Kill terminal`.
    - **Tests:** 194 pass (3 new); 16 ignored.
      - VT bytes to grid (text, cursor moves, erase, colours, wide chars, scrollback).
      - Key sequences, paste, and settings.
      - **The default shell round trip:** it starts, types `echo atoma-$((6*7))-ok`, reads `atoma-42-ok` back, resizes to 150 columns, and reads a 120-char line back on one row. This test runs in CI on all 3 OSes.
    - **Benchmark** (`bench_terminal_burst`, release, this machine): 200,000 lines through Windows PowerShell's ConPTY in 10.5 s, over 4,283 frames. CPU ms per frame: median 2.43, p95 2.97, max 10.97 (gate 33). Idle afterwards, no repaint was requested (gate: zero).
    - **Visual check** from screenshots with a temporary hook (reverted): the `TERMINAL` tab with the chip `1 powershell`, and the prompt in the open folder at full width.
      - **Bug found and fixed:** the prompt first wrapped at 80 columns. The size is now sent again on the shell's first output.
      - No shell process was left after quitting [checked].
    - **Not checked yet:** typing in the running app by hand; pwsh (not installed here, so the fallback to Windows PowerShell was what ran); macOS and Linux, which CI covers.
    - CI run 43511106888 passed on all 3 OSes, with the shell round trip on each.
  - **M8b done (2026-11-13): links, agents' commands and `Log in`.**
    - **ACP `terminal/*`** in `acp.rs` (ADR 0013 decision 6). The client advertises `terminal: true`.
      - `create` runs the command through `proc.rs` with pipes, in a Job Object. A command line with no args goes to the platform shell. Its working folder must be inside the thread's folder.
      - Output is cut from the front to the agent's `outputByteLimit`.
      - `output`, `wait_for_exit` (answered when `poll` sees the exit), `kill` and `release`. Releasing, or the agent exiting, ends the command.
    - **Tool cards** (`agent_ui.rs`) show a command's output live, then its exit.
    - **`Log in`:** a pill on the not-logged-in card opens a terminal tab and runs the agent's login command in it.
    - **Terminal links:** Ctrl+Click on `path:line:col` opens it (`terminal::link_at`).
    - **Tests:** 195 pass (2 new: link parsing joined the key test); 16 ignored. Clippy and fmt are clean.
      - The fake agent's `term` prompt runs a command line through the client. It shows it in a tool card, waits, reads back the last 12 bytes (`truncated`), has a cwd outside the folder refused, and releases.
    - **Not checked yet:** a real agent running a command through ACP terminals (part of the M5 exit-gate run, which needs the owner's logins); `Log in` with a real agent; Ctrl+Click in the running app.
    - CI run 43512994704 passed on all 3 OSes.
- **M9 started (2026-11-14): git through the CLI.**
  - **ADR 0014 accepted:** the user's git, 2.25 or later, never bundled; an installer notice that doesn't block; remotes in the background with a terminal fallback.
  - **Design spec:** §4.31 and §7.
  - **M9a done (2026-11-14): status, the Source control view, staging files, commits, the gutter.**
    - **`git.rs`:**
      - git's version and the repository (`rev-parse --show-toplevel --show-prefix`);
      - a worker thread per folder that runs `git` through `proc.rs` with no prompts, no optional locks, `quotepath` off;
      - `status --porcelain=v1 -z --branch` parsed, renames included;
      - stage and unstage, falling back to `rm --cached` before the first commit, when there is no HEAD to restore from;
      - commit and amend with the message on stdin;
      - the index's text (`show :path`);
      - the gutter: `diff.rs` hunks with line breaks compared as LF.
    - **`scm.rs`:** the Source control view (§4.31).
    - **`files.rs`:** status letters and colours in the tree.
    - **`code_view.rs`:** gutter marks through the decorations seam.
    - **`app.rs`:** a git per folder; refresh 300 ms after the watcher sees changes and when the window gets focus; the gutter computed on a thread; the branch chip; a `Git` Output channel; `Show source control` (Ctrl+Shift+G); the side switch's fourth segment and its glyph (`paint.rs`).
    - **Tests:** 198 pass (3 new); 16 ignored. Clippy and fmt are clean.
      - Version and porcelain parsing: renames, spaces, non-ASCII, conflicts, branch headers.
      - The gutter: autocrlf gives no marks; added, changed and deleted lines.
      - **A temp repository through the real git, with `core.autocrlf=true`:** status, stage, unstage before the first commit, commit, amend, and the index text. It runs in CI on all 3 OSes.
    - **Visual check** of the release build on a scratch repository, from screenshots with a temporary hook (reverted):
      - Source control showing `STAGED 1` and `CHANGES 2`;
      - the gutter's added, changed and deleted marks;
      - the `main` chip;
      - the tree's amber `M`.
    - **Not checked yet:** committing by hand in the running app; macOS and Linux (CI runs the temp-repo test).
  - **M9b, 2026-11-14** (parked during the redesign, then finished on main):
    - **Commands:** `Stage hunk` and `Discard hunk` at the caret (`git apply --cached --unidiff-zero` patches). `Switch branch`, with a picker of local branches that can also create one. `Git: Fetch`, `Git: Pull` and `Git: Push`, run in the background; an authentication failure offers to run the command in a terminal. `Blame line`, and `Diff against HEAD`.
    - **The branch chip** opens the branch picker.
    - **Source control's list** is one virtualised list (`ScrollArea::show_rows`); the "all" button copies its paths only when clicked.
    - **Installers:** the Windows setup shows a notice after installing when no `git.exe` is on PATH. It doesn't block, and `/SUPPRESSMSGBOXES` skips it. The `.deb` adds `Recommends: git`.
    - **Gate, measured** (`bench_git_status_50k`, release, this machine): a real repository with 50,000 untracked files, every frame while the status arrives on git's thread and the view scrolls. Before: median 94.67 ms, max 122.06 ms. After: median 0.78 ms, p95 0.93 ms, max 8.17 ms. The gate is under 16 ms: **met**.
    - **Tests:** 202 pass, 16 ignored, including the blame and auth-error parsing and the hunk, branch and missing-git tests. Clippy and fmt are clean. The `.iss` compiles with its new `[Code]` section.
    - **Not checked on screen:** the branch picker, the diff view, the auth prompt and the installer notice.
  - **M10a, checkpoints (ADR 0016), 2026-11-14:**
    - **`checkpoint.rs`:** snapshots on a hidden ref per thread, with `hash-object --no-filters`, a temporary `GIT_INDEX_FILE`, `commit-tree` and `update-ref`. Hashes are reused by size and modified time; `diff-tree` gives the changes and `cat-file --batch` the blobs; `restore`, `file_at`.
    - **`acp.rs`:** snapshots before `session/prompt` and after its answer, on the connection thread. `TurnEnded` carries the turn.
    - **`thread.rs`:** the Changes item comes from the checkpoint diff, with `binary` and `deleted` flags and the turn's refs, plus a one-time `Notice` item. Old thread files still load (serde defaults).
    - **`agent_ui.rs`:** Reject file handles deleted and binary files (binary through the checkpoint). "Restore all" puts the whole turn back, after one confirmation, skipping files changed since.
    - **Tests:** 206 pass (4 new), 17 ignored. They cover the user's index, HEAD, branch and status left alone; disk writes seen; byte-exact restore for CRLF, binary, deleted and new files; the notice once per repository; no repository, no checkpoints; and a fake ACP agent writing straight to disk getting a Changes card. Clippy and fmt are clean.
  - **M10b, worktrees and per-hunk review (ADR 0016 decisions 7–8), 2026-11-14:**
    - **`worktree.rs`:** `create` (the folder's checkpoint as the base, then a worktree made to match it), `apply` (one `git apply` of the binary diff, all or nothing) and `remove`.
    - **`Meta`:** gains `worktree`, `worktree_base` and `work_folder()`, used for the agent's `cwd`, write boundary, terminals and checkpoints.
    - **`diff::revert_hunk`**, and `Reject hunk` on each hunk header (`AgentPanel::reject_hunk`).
    - **Panel:** the agent menu's "New thread in a worktree", and a worktree strip with Apply to folder and Remove.
    - **Tests:** 209 pass, 17 ignored. They cover:
      - a worktree that copies uncommitted work byte for byte;
      - applying back an edit, a new binary file and a deletion, with CRLF, under `core.autocrlf=true`, HEAD unchanged;
      - removing the worktree;
      - reverting one hunk of two;
      - Reject hunk through the panel as one undo step, and refused once the text changed.
    - Clippy and fmt are clean.
    - **M10's roadmap checks:** user state untouched, byte-exact restore and the fake agent's disk writes are all covered by tests. **Not run:** the harness checklist with real agents (it needs the owner's logins).
  - **M11a, AtomaCode as an MCP server (ADR 0017), 2026-11-14:**
    - **`mcp.rs`:** the protocol subset, the loopback server with per-session `getrandom` tokens, the `--mcp-stdio` bridge, and offline mode.
    - **`acp.rs`:** passes the bridge in `mcpServers` for `session/new` and `session/load`.
    - **`app.rs`:** answers `get_diagnostics`, `get_open_editors`, `get_selection` and `reveal` on the UI thread, with paths confined to the folder.
    - **Installers:** the smoke test adds the `--mcp-stdio` handshake. It found that .NET's stdin starts with a byte-order mark, so the server now strips one.
    - **Tests:** 212 unit tests plus 2 integration tests (`tests/mcp_bridge.rs`, which runs the real binary offline and through a test listener). They cover the handshake, the version choice, the tool list, calls, errors and bad JSON; a wrong token dropped; and `mcpServers` carrying the bridge. Clippy and fmt are clean.
    - **Not run:** real agents calling the tools (needs the owner's logins).
  - **M11b, parallel threads, 2026-11-14:**
    - **Background threads:** a new or opened thread parks the shown one instead of stopping it, and every live thread is polled each frame through one `poll_session`.
    - **Attention:** a background thread that starts waiting for permission, finishes, or fails gets a badge and a status message.
    - **Strip:** a row of chips under the panel header, one per live thread, switches between them. Opening a thread that is live in the background shows that one.
    - **Shutdown** stops them all. Removing a worktree stops only its own thread's agent.
    - **Test:** four fake agents at once, with no cross-talk; the background ones marked finished; one killed while the other three finish their next turn; switching and shutdown.
  - **M11c, turn controls, 2026-11-14:**
    - **Queuing:** a message sent while a turn runs (Enter, or the Queue button) waits, and goes out in order as each turn ends well. Stop or a failed turn drops the queue; the composer shows "N queued".
    - **Slash commands** (`available_commands_update`): typing `/` lists the agent's commands under the composer (click, or Tab for the first). The palette has "Agent: Run a slash command".
    - **Model and config pickers:** the agent's session options (`config_options` from `session/new` and `session/load`, and `config_option_update`) as chips beside the mode chip. Select options open a menu; boolean ones toggle. Both go through `session/set_config_option`.
    - **Usage:** `usage_update` shown as context in use / window, plus cost, beside Send.
    - **Plan:** the running turn's latest plan pinned above the composer, as "Plan · n of m" and the step in progress.
    - **Tests:** 216 pass. New ones: the queue sends in order, commands, usage and config reach the session through a fake agent, a set option round-trips, plus the command filter and usage text. 17 ignored. Clippy and fmt are clean.
  - **M11d, context, follow and resume, 2026-11-14:**
    - **Mentions:** typing `@` in the composer lists `@problems`, `@selection`, and folder files ranked by the Go to file index (only when the query changes). Click or Tab completes one.
    - **What mentions send:**
      - `@path` or `@path:line` sends the file, embedded when the agent takes embedded context and it is 256 KB or less, else as a resource link;
      - `@problems` sends the diagnostics list;
      - `@selection` attaches the selection.
    - **Images:** dropped on the panel (PNG, JPEG, GIF or WebP, up to 8 MB), shown as chips, and sent base64 only to agents whose `promptCapabilities.image` is set.
    - **Follow:** with the Follow chip on, each new tool location opens in the editor, once.
    - **Resume:** the shown thread's file is saved in the session and reopened with the folder. Sending re-attaches it through `session/load`.
    - **Tests:** 220 pass (4 new: mention parsing and completion, attachment blocks, follow, resume; the session round trip now carries the thread); 17 ignored. Clippy and fmt are clean.
    - **M11 roadmap checks not run:** the three real agents calling `get_diagnostics`, and the harness checklist (they need the owner's logins).
  - **M12a, tasks (ADR 0018), 2026-11-14:**
    - **`tasks.rs`:** parses and checks `.atomacode/tasks.toml`; orders the run (dependencies first); builds the shell or program spec; and has the `luau`, `selene`, `generic` and regex matchers.
    - **Running:** each step is its own terminal tab (`Terminals::start_task`). The exit code and the full scrollback (`Terminal::all_text`) feed the matcher, and the findings go to Problems through `Lsp::set_external`.
    - **Commands:** "Run task" (palette) and "Run build task" (Ctrl+Shift+B). Tasks are behind the trust gate.
    - **DAP is out of v1:** spike S3 found no adapter for rustudio, so it is on the post-v1 list.
    - **Tests:** 224 pass (4 new). They cover parsing and every rule; run order; specs per shell; each matcher; and a task run through the real default shell in a terminal, with output matched and exit codes 0 and 3. 17 ignored. Clippy and fmt are clean.
  - **M14e, colour themes from extensions, 2026-11-14** (ADR 0020 decision 8):
    - **`theme::Code`:** thirteen code-view colours (the sheet's background, foreground, current line, selection and line numbers, and the eight syntax classes) are read through `theme::code`. A colour theme replaces any of them with `theme::set_code_colours`; every other surface keeps its own tokens.
      - The code view now paints its own sheet. Luau's colours and the language server's semantic colours go through the same hook, so a theme recolours them too.
    - **`grammar::load_theme`:** reads a theme file with its `include` chain (comments and trailing commas allowed), and builds the engine's theme and the code-view colours. Alpha colours are laid on the background. A rule without a scope gives an older theme's default colours.
    - **Tokens under a theme** are `Tok::Themed`: the theme's own colour and italics. A token in the theme's default colour stays plain, so semantic colours still land on it.
    - **Choosing:** the Extensions view lists each theme with **Use**, shows the one in use, and offers **Use AtomaCode's colours**. The choice is in `colour-theme.toml` in the config folder. The code is recoloured at once.
    - **AtomaCode's own look follows the theme's kind at start:** a dark theme gives the dark print, before the `theme` setting. Until the next start the status bar says `The rest of AtomaCode turns dark when it next starts.`
    - **Tests:** 265 pass (4 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. They cover the manifest's themes and the saved choice, a two-file theme with an include, an alpha colour and both hex forms, five themes that can't be used, themed tokens from a grammar, and the colour hook.
    - **Benchmark** (release, this machine; the code view's paint changed): a Luau keystroke at 100,000 lines is median 0.19 ms, p95 4.88 ms, max 5.99 ms (0.21, 4.47 and 5.12 ms before; inside the run-to-run spread seen in M13). With the Rust grammar: a keystroke 0.23 ms median, and the jump to the middle 209 frames, max 6.38 ms. Both gates hold.
    - **Checked in the running app:** VS Code's Monokai theme (`vscode.theme-monokai` 1.95.3 from Open VSX) on a Rust file: its background, pink keywords, italic storage words, yellow strings, purple numbers and orange `self`, with the view showing it in use (a `--screenshot` capture).
    - **Not checked by hand:** clicking **Use** in the running app, and a light theme.
    - **Not built:** bold and underline, `.tmTheme` colours, a theme's other UI colours.
  - **M14c, language servers and formatters from extensions, 2026-11-14** (ADR 0020 decisions 3 and 4):
    - **The `atomacode` entry** (`ext.rs`): an extension's `package.json` may name `languageServers` and `formatters`. Each has a command, arguments, and the files it is for, as `languages` (language ids) or `extensions` (file endings with their LSP language ids).
      - A command must be a program name or an absolute path. A relative path is refused and reported.
    - **The user allows an installed extension's programs first** (`extension-programs.toml` in the config folder, keyed by extension id and command line). The Extensions view lists them as `Wants to start: …` with **Allow**, then `May start: …` with **Stop allowing**. The status bar points there after an install.
    - **Known language servers** (`builtin/servers/package.json`): a built-in extension with 13 servers, each command line checked against Helix's `languages.toml`: rust-analyzer, gopls, clangd, pyright, typescript-language-server, the JSON, HTML and CSS servers, yaml-language-server, taplo, zls, marksman and bash-language-server.
      - They are added after the servers from the settings, which keep their names and file types.
      - A known server never complains: a missing program is looked for once and then left alone; one that exits before `initialize` gets one Output row and no restart, error or chip (`ServerSpec.optional`).
    - **`[lsp.<name>] enabled = false`** turns off a server by name, built-in luau included.
    - **`languageId`:** a file is opened with its ending's language id (`typescriptreact` for `.tsx`), where it was the server's name.
    - **Formatters:** `format::run` runs any stdin-to-stdout formatter. **Format document** uses StyLua for Luau and an allowed extension's formatter for its file types. On any other file it now says `There is no formatter for {name}.`; it used to run StyLua on it. `[format] on_save` applies to every file that has a formatter.
    - **Tests:** 261 pass (5 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. They cover the manifest entry and its four refusals, the allow list, the built-in list (13 servers, no file type twice, none for Lua), the language id on `didOpen`, the quiet missing and unusable server, `enabled = false`, and a formatter run through `git stripspace`.
    - **Checked in the running app:** on this machine `rust-analyzer` is a rustup stub without its component. Opening a `.rs` file showed no error and no server chip (a `--screenshot` capture).
    - **Not checked:** a known server that really runs. None of the 13 is installed here.
    - **Not built:** formatting through a language server; tasks from extensions (M14d).
  - **M14b part 3, built-in grammars for JSON, Markdown, YAML and TOML, 2026-11-14** (ADR 0020 decision 11, at the owner's request):
    - **Owner decisions (2026-11-14):** bundle these grammars after a licence check; and, for M14c, AtomaCode's own manifest entries with programs on `PATH` only, plus a built-in list of known language servers that start when found. ADR 0020 is now accepted in full.
    - **Licence check** [verified from primary sources, listed in `ide/atomacode/builtin/README.md`]: all four allow redistribution.
      - JSON, Markdown and YAML are from VS Code's extensions 1.95.3 (MIT, Microsoft). The Markdown grammar builds on markdown.tmbundle; the YAML grammar is converted from yaml.tmbundle (MIT, FichteFoll).
      - TOML is from Even Better TOML 0.21.2 (MIT, Ferenc Tamás).
    - **`ext.rs`:** `BUILTIN` holds four extensions compiled in with `include_str!`. Each manifest is AtomaCode's own; the grammar and language-configuration files are unchanged copies. `load` now reads an extension from a folder or from that table.
    - **They come after the installed extensions,** so an installed one for the same language wins. They load even with no state folder.
    - **Extensions view:** a built-in row reads `Built into AtomaCode.` and has no Uninstall. `INSTALLED · {n}` counts installed ones only.
    - **Notices:** `scripts/third-party-notices.ps1` now also writes `installer/third-party/grammars.txt` from the licence files next to the grammars. All three installers already ship every `.txt` in that folder.
    - **Tests:** 256 pass (1 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. The new test loads the four and checks a coloured token in a TOML, a JSON, a YAML and a Markdown line, and `Cargo.lock` and `tsconfig.jsonc` by name.
    - **Checked in the running app:** a debug build with nothing installed colours a `.toml` file (comment, strings, numbers, booleans, a date), and the Extensions view lists the built-in ones under the empty text (a `--screenshot` capture; the string and number pixels are `SYN_STRING` and `SYN_NUMBER`).
  - **M14b part 2, Open VSX search and install, 2026-11-14** (ADR 0020 decisions 5 and 6):
    - **`openvsx.rs`:** one worker thread, started on the first search or install, asks open-vsx.org through the system's `curl`.
      - Requests are at least 400 ms apart. Of the searches waiting, only the newest is sent.
      - `curl` is limited to HTTPS, redirects too, and to 512 MB a download. A JSON answer is read up to 8 MB.
      - **Search:** `GET /api/-/search?query=…&size=30&sortBy=relevance`.
      - **Install:** `GET /api/{namespace}/{name}`, then the download. The universal build is taken first, then this platform's, then the registry's default: AtomaCode runs nothing from an extension, so a platform build only adds programs it won't use.
      - The download address must start with `https://`, because it becomes a `curl` argument. The namespace and name are checked before they go into an address. The installed id must be the one asked for.
    - **The Extensions view** gained a search field, `Search Open VSX`. With two or more characters in it, the list shows results in place of what is installed.
      - A search goes out when typing has rested for 500 ms. An answer to an older query is dropped.
      - A result shows its name, id, version, download count and description, a warning for an unverified publisher or a deprecated extension, and **Install**, **Update**, or a disabled **Installed** or **Installing…**.
    - **A file that no grammar claims is now drawn plain** (ADR 0020 decision 6). It was coloured as Luau. `.luau` and `.lua` keep the Luau lexer.
    - **Tests:** 255 pass (4 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. The parser tests use two results that open-vsx.org sent on 2026-11-14. No test in the normal run contacts the network.
    - **Checked against the real registry** with the ignored `searches_and_installs_from_open_vsx`, once: a search answered in 0.25 s with 30 of 2,840 results, and `vscode.rust` 1.95.3 was installed 1.5 s after the start, in three requests [measured].
    - **Not checked by hand:** typing in the search field and clicking **Install** in the running app.
    - **M14b is complete.** Next is M14c, after the owner confirms the manifest format (ADR 0020 decisions 3 and 4).
  - **M14b part 1, install from a file and the Extensions view, 2026-11-14** (ADR 0020 decision 5):
    - **`vsix.rs`:** installs a `.vsix` with AtomaCode's own zip reader over `flate2`. It is a trust boundary:
      - it reads stored and deflated entries, and checks each one's length and CRC against the archive's list;
      - only files under `extension/` are written; a name with `..`, `\`, `:`, a control character or an empty part fails the install;
      - at most 20,000 entries and 512 MB; a file that unpacks to more than the list says fails;
      - zip64 and encrypted archives are refused;
      - the files go to a `.installing-…` folder, which is renamed into place only when all were written; another version of the same extension is removed first;
      - the id and version from `package.json` name the folder, so their characters are limited (`ext::identity`).
    - **The Extensions view** (`ext_ui.rs`, §4.33): the fifth side view, Ctrl+Shift+X, shown with or without an open folder. It lists each extension's name, id, version, description and languages, with **Uninstall**, and has **Install from VSIX…**. An extension that has code is marked `Has code that AtomaCode doesn't run.`
      - Names and descriptions written as `%key%` are read from `package.nls.json`.
    - **Commands:** `Install extension from VSIX…` (File menu) and `Show extensions` (View menu).
    - **No restart:** after an install or an uninstall the extensions are read again, and open files take or lose their grammar at once. The install runs on a thread.
    - **Crate:** `flate2` is now a direct dependency. It was already in the build through egui's `png` [measured: no package added to `Cargo.lock`].
    - **Tests:** 251 pass (4 new), 20 ignored, plus 2 integration tests. Clippy and fmt are clean.
      - The archive tests build zips by hand: a good one, an upgrade, and 15 bad shapes (not a zip, cut off, damaged data, a lying length, a declared size over the limit, too many entries, five unsafe names, no manifest, a bad id, a bad version). Each bad one leaves the folder as it was.
      - The ignored `installs_real_vsix_files` installed the 15 real VS Code archives of spike S4: all 15 load, and 23 of their languages get a working grammar. One grammar is plist and is reported.
    - **Checked in the running app:** the view listing four real extensions (a `--screenshot` capture).
    - **Not checked by hand:** clicking **Install from VSIX…** (an OS dialog) and **Uninstall** in the running app.
    - **Not built yet:** Open VSX search and install (M14b part 2).
  - **M14a, grammar highlighting from extensions, 2026-11-14** (scope added to v1 by the owner; ADR 0020, research 0010):
    - **Owner decisions:** extensions are VS Code packages used as data only; they come from Open VSX or a `.vsix` file; the first version covers languages, language servers and formatters, snippets, colour themes, and problem matchers and tasks; the engine is `irosashi` 0.3.1.
    - **Spike S4** (research 0010 §8) [measured]:
      - `irosashi` and `ferriki-textmate` equal VS Code's own tokenizer on 100% of 165,095 lines in 16 languages;
      - `fancy-regex` took 10.5 GB on one real grammar pattern, so a hand-written engine on it is ruled out.
    - **`ext.rs`:** reads each folder under `extensions/` in the state folder.
      - From `package.json`: the id, the version, the languages, the grammars, and whether it has code.
      - From the language configuration: the line-comment token. That file may hold comments and trailing commas.
      - A manifest path that leaves its folder is refused. A broken extension is skipped and reported in Output.
    - **`grammar.rs`:** the only module that calls the engine.
      - It registers every JSON grammar, and finds a file's language by its whole name, then by its longest ending (`.d.ts` before `.ts`).
      - It tokenizes one line from the state of the line before.
      - Colours come from theme matching against a built-in class theme: each token gets one of AtomaCode's nine classes, so Paper and Ink keep their own colours.
      - Lines over 20,000 bytes are drawn plain.
    - **Code view:** `Lexer::Luau` or `Lexer::Grammar`, on the same per-line cache and per-frame budget. The deadline is read after every line a grammar lexed.
    - **Editors:** a file gets its grammar and comment token when it opens, when extensions load, and when its tab is renamed.
      - `.luau` and `.lua` keep the Luau lexer.
      - A file no grammar claims is still coloured as Luau. It turns plain in M14b, when extensions can be installed from the app.
    - **Installing is by hand in this step:** copy the `extension` folder of an unpacked `.vsix` into `extensions/<name>/` (`docs/USER_GUIDE.md`).
    - **Crates:** `irosashi` =0.3.1 (MIT) without default features, and `ferroni` 2.8.0 (BSD-2-Clause) with it; the owner approved both. They are the only 2 packages added to `Cargo.lock` [measured]. The licence notices were regenerated. `irosashi` ships no licence file, so `scripts/third-party-notices.ps1` now adds its copyright line.
    - **Benchmark** (release, this machine; VS Code's Rust grammar 1.95.3 on 100,001 lines of Rust; `bench_code_view_grammar`):
      - a jump to the middle: 200 frames and 820 ms of CPU in all; per frame median 4.14 ms, p95 4.18 ms, max 6.97 ms (gate: 16 ms);
      - a keystroke there: median 0.21 ms, p95 0.28 ms, max 0.31 ms (gate: 8 ms median);
      - Luau did not change: a keystroke at 100,000 lines is median 0.21 ms, p95 4.47 ms, max 5.12 ms, against 0.19–0.21, 4.46–5.20 and 5.26–5.79 ms before.
    - **Tests:** 247 pass (10 new), 19 ignored (one is the new benchmark), plus 2 integration tests. Clippy and fmt are clean.
    - **Checked in the running app:** a debug build with VS Code's Rust extension copied in colours a Rust file: keywords, types, functions, strings, numbers and a block comment over two lines (a `--screenshot` capture).
    - **Not built yet:** installing from the app and the Extensions view (M14b), language servers and formatters from extensions (M14c), snippets and problem matchers (M14d), colour themes (M14e).
  - **Basic IDE controls (§4.32), 2026-11-14, at the owner's request** (scope added to v1 by the owner):
    - **Visible buttons:**
      - a menu bar (`File Edit View Go Run Git Agent Help`) built from the registry;
      - an `AGENT` button in the header;
      - panel toggles in the status bar;
      - a Files toolbar (New file, New folder, Refresh, Collapse all);
      - New file, Open file and Go to file buttons in the "Nothing open" hero.
    - **File operations** (`fileops.rs`): create, rename, move, copy or duplicate, delete to the Recycle Bin or Trash, reveal in the file manager. They run from a name field in the tree, right-click menus on rows, empty space and tabs, drag and drop, and F2, Delete and Ctrl+X/C/V in the tree. Tabs follow renames and moves with their unsaved edits.
    - **Commands:** New file (Ctrl+N), New folder, Open file…, Save as… (Ctrl+Shift+S), Close other tabs, Close all tabs, Rename file…, Reveal in Files or in the file manager, Copy path, Copy relative path, Exit.
    - **Output:** the AtomaCode channel is now the first and default channel; rustudio is second.
    - **Crate:** `trash` 5.3.0 (MIT), approved by the owner, without default features (`coinit_apartmentthreaded`, `freedesktop`). Its dependencies were already in the build. `installer/third-party/rust-crates.txt` was regenerated.
    - **Tests:** 237 pass (5 new: names, create/rename/move/copy, the tree's name field and clipboard, tabs following a move with Close all and Save as, and the menus naming registry commands), 18 ignored, plus 2 integration tests. Clippy and fmt are clean. The ignored Recycle Bin test passed once by hand on this machine.
    - **Visual check** of the release build from `--screenshot` captures (one with a temporary hook, reverted): the menu bar, command field and Agent button; the Files toolbar; the panel toggles; the hero buttons; the name field in `src/server`; the Delete sheet.
    - **Not checked by hand:** opening the menus, right-click menus, drag and drop, and the OS dialogs in the running app. The limits are in `docs/KNOWN_ISSUES.md`.
  - **M13d, local times in Output, 2026-11-14:**
    - **What:** `output::local_hms()` asks the OS for the local `hh:mm:ss`: `GetLocalTime` on Windows (windows-sys gains the `Win32_System_SystemInformation` feature), `localtime_r` on macOS and Linux (libc). It uses two small `unsafe` blocks, which the owner approved in place of a time crate.
    - **Where:** rustudio's connected and disconnected separator rows, AtomaCode channel rows, settings problems and program channels now show it. The log file keeps UTC.
    - **Tests:** 232 pass (1 new, checking the format), 17 ignored, plus 2 integration tests. A one-off run matched the OS clock (15:52:17 both). Clippy and fmt are clean.
    - **M13's remaining known issues are fixed.** What is left of M13 needs the owner: billing for CI, the certificates, the checklists and the soak. `docs/RELEASE_CHECKLIST.md` lists each step.
  - **M13c, accessibility basics, 2026-11-14:**
    - **Code view:** an AccessKit `MultilineTextInput` node named after the file. The rows on screen are its text runs (through egui's `update_accesskit_for_text_widget`), with the primary selection on them. It is built only while a screen reader has turned AccessKit on.
    - **Names:**
      - `paint::named` gives pills and chips the Button role, editor tabs the Tab role, tree rows the TreeItem role, and the segmented switch the TabList role. Each takes its own label as its name.
      - The close × reads `Close {file}`, and the banner × reads `Dismiss`.
      - `paint::name_input` names the six text fields (agent composer, palette, find, search, commit message, rename): egui passes a hint only as a placeholder.
    - **Benchmark (release, this machine, 100k lines):** keystroke median 0.19–0.21 ms, p95 4.87–5.20 ms, max 5.35–5.60 ms. Without the change: 0.21–0.22, 4.46–5.17 and 5.26–5.79 ms. No regression; the gate is 8 ms. Two runs straight after the build read a 4.4 ms median, and the four after them didn't, so those two are counted as noise.
    - **Tests:** 231 pass (2 new: the code view's node, runs and caret, and the names of a pill and a field), 17 ignored, plus 2 integration tests. Clippy and fmt are clean.
    - **Owner checks still to do:** Narrator and NVDA, and DPI at 100, 125 and 150%.
  - **M13b, loading off the UI thread, 2026-11-14:**
    - **Files tree:** each directory is read on a background thread.
      - The root shows `Reading folder…` with the 14px orb once its read takes 150 ms (§4.16, §5). The orb freezes at 8 s.
      - A watcher change marks a listing stale; the old rows stay until the re-read lands.
    - **Instances:** the sourcemap is read and parsed on a background thread, with `Reading sourcemap.json…` after 150 ms. A reload keeps the old tree on screen.
    - **Deep sourcemaps:**
      - Instances now nest up to 256 levels, up from about 63.
      - A byte scan bounds the JSON depth first. serde_json's recursion limit is then off (its `unbounded_depth` feature, no new crate), and the parse runs on a thread with a 64 MB stack reservation.
    - **Tests:** 229 pass (2 new), 17 ignored, plus 2 integration tests. Clippy and fmt are clean. The tests cover:
      - background reads with a stale listing kept;
      - the loading row's 150 ms delay;
      - 256 levels parsing and 257 refused, with brackets in names and a 100,000-level hostile file;
      - the Reading state and a reload that keeps the tree.
    - **Not measured:** no benchmark covers opening a folder; the change moves disk reads off the frame, it does not speed them up.
  - **M13a, release preparation, 2026-11-14:**
    - **Third-party notices:** `scripts/third-party-notices.ps1` writes `installer/third-party/rust-crates.txt`: the 464 crates compiled into the binary, each with its licence expression, and the 222 distinct licence texts. Every installer ships it with the other notices. Run it again whenever a dependency changes.
    - **Signing (ADR 0019):** wired in and off until the owner adds the certificates as CI secrets.
      - **Windows:** `build-installer.ps1` signs the exe and the setup with signtool when `WINDOWS_SIGN_PFX` is set.
      - **macOS:** `build-installer.sh` codesigns with the hardened runtime and notarises when `MACOS_SIGN_IDENTITY` and the Apple credentials are set.
      - **Not tested:** nothing has been signed yet (no certificates), and CI cannot run until GitHub billing is fixed.
    - **User guide:** `docs/USER_GUIDE.md` covers prerequisites, settings, tasks, agents and where state is kept.
  - **M12b, language registry, 2026-11-14:**
    - **Comment tokens:** `[lsp.<name>] comment = "//"` sets Ctrl+/'s line-comment token for that server's extensions, for open buffers too. The built-in table covers the rest. `CodeView.comment` is now a `String`.
    - **Semantic tokens:** the client declares `textDocument.semanticTokens` (full, relative). Once the text has rested 300 ms, `semanticTokens/full` is asked for when the server has a full legend.
      - **Spans:** decoded through UTF-16 positions into byte spans per line, keyed by the line text's FNV hash (`code_view::Semantic`), so they survive edits elsewhere.
      - **Colours:** functions and methods take the function colour, type-like kinds the type colour, and the default library (`game`, `math`, `print`) the builtin colour. They land only on the lexer's plain spans.
    - **Tests:** 227 pass (3 new), 17 ignored. They cover registry comment tokens for new and open buffers; the overlay's sections; and semantic tokens end to end through the fake server, with the legend, a token past the line's end dropped, and the default-library colour. Clippy and fmt are clean.
    - **M12 is done** except DAP, which is out of v1 (ADR 0018).
  - **Redesign check, 2026-11-14:** `--screenshot` with a restored session showed two tabs, the code view and the agent panel in both prints. The active tab opens into the sheet under its ink line.
  - **Redesign R1 (ADR 0015), 2026-11-14:**
    - **Prints:** the Paper and Negative palettes. Tokens are functions over one flag.
    - **Setting:** `[editor] theme = "system" | "light" | "dark"` (`settings.rs`). The print is chosen on the first frame, and the app is built on the second (`main.rs`, `Boot`).
    - **Fonts:** Geist, Geist Mono, Martian Mono and Grenze Gotisch, bundled (`assets/fonts`), with their OFL notices in `installer/third-party`.
    - **Labels and terminal:** micro labels in Martian Mono, and the terminal's Paper ANSI palette.
    - **egui widgets** have square corners.
    - **Tests:** 200 pass (1 new: the bundled fonts load); 16 ignored. Clippy and fmt are clean.
    - **Visual check:** `--screenshot` captures of a scratch project in both prints, with the theme forced through `ATOMACODE_CONFIG_DIR`.
  - **Redesign R2 (ADR 0015 decision 6), 2026-11-14:**
    - **Header band** (`app.rs`, `header`): the mark, the wordmark, the notched frame edge, and the command field.
    - **Controls:** square buttons with uppercase Martian labels, using the new colour table (`paint.rs`). Square chips, view switch, cards, sheets and Output edge.
    - **Tabs and empty states:** square tabs that open into the code sheet; empty states with the mark, and no warm arcs (the arc painter is removed).
    - **Tests:** 200 pass (the button colour test now checks the new table); 16 ignored. Clippy and fmt are clean.
    - **Visual check:** `--screenshot` in both prints. It showed the header, the folder-open empty state and the square Output pieces.
    - **Not checked:** the modal sheets on screen.
2. Owner decisions from research 0005, section 4: all settled.
   - egui 0.37: M2a.
   - The async runtime: ADR 0009, none in the UI process.
   - The agent model: ADR 0010.
   - Claude subscription use: ADR 0011 decision 3.

Paused: `ARCHITECTURE.md` for the Week 4 prototype (subset S0).
