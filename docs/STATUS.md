# Status

**Phase 0: research and architecture.** No compiler code yet. AtomaCode comes first (owner, 2026-11-12): its v1 milestones M1 to M15 are built, M16, the gap fixes, is in progress, and M17 and M18 (the agent window; the Settings window, an extension's page and Run for more languages) were added by the owner on 2026-11-15 (`docs/ROADMAP.md`).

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
  - **Logo (2026-11-14, redrawn 2026-11-16):** the owner's mark (two rings crossing as an A, white fading to black) is the app icon. The masters live in `ide/atomacode/assets/` (PNGs from 16 to 1024 px, `mark.ico`, the one-colour `mark-flat.svg`).
    - The PNGs and `mark.ico` are white with alpha, unblended from the owner's black-background image: over black they are the original exactly, and the rings' dark ends fade out. The app tints the mark with `TEXT_PRIMARY` (`paint_mark`), so it reads on Paper as well as on Negative. Shortcuts and the taskbar draw it untinted: white, faint on a light taskbar.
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
  - **Owner decisions, 2026-11-15** (`docs/ROADMAP.md`): the gaps get fixed before v1 (M16); the release is on GitHub only and open source; the run with real agents comes last; the agent panel becomes a window of its own, as in T3 Code (M17, not designed yet).
  - **Design, 2026-11-19: the agent's options under the message box are named** (ADR 0027, amended; the owner: "it's a complete mess, no idea what i'm even supposed to be picking", then picked variant B of three prototypes).
    - Before: a row of chips with values only (`Off`, `Off`, `Default`), the mode twice, and a 14-line model menu without a word about any model.
    - Now (`agent_ui/options.rs`, `soft::field_menu`, `field_levels`, `field_switch`, `menu_item`): each option has its name before it. A list is a menu whose rows carry the agent's description, the first 5 and then `More (n)`; a default that stands for something says what (`Opus 5.5`, not `Default (recommended)`). Levels (the effort) are segments. On and off are a switch. An option of the `mode` category is left out when the agent also reports its modes. The row wraps; the agent chip stays at the right.
    - **Tests:** 449 pass, 37 ignored, plus 2 integration tests; the new one gives each of `claude-agent-acp` 0.109.0's options its control. Clippy and fmt are clean.
    - **Seen:** a picture of Atoma Code's own window with that adapter's real option list (read with `session/new`, no prompt), with the Environment card and with the Code column (the row wraps to three lines there).
    - **Not checked:** a click on each control with a real agent; Paper; Codex's and Gemini's options.
    - **The prototype** (three variants, one HTML file) is on the branch `prototype/composer-options`, not on `main`.
  - **Fix, 2026-11-19: Claude starts when `claude` is an npm shim** (owner report: `Internal error`, `Couldn't start Claude: Internal error`). The wire log had `spawn EINVAL`: `CLAUDE_CODE_EXECUTABLE` was `claude.cmd`, and the adapter starts it without a shell, which Node on Windows refuses for a `.cmd`. `agent::past_shim` now gives it what the shim runs (the package's `bin/claude.exe` here). **Checked with the real adapter** (`claude-agent-acp` 0.109.0, `session/new` only, no prompt): the `.cmd` path answers `spawn EINVAL`, the program's path answers a session with `model`, `effort`, `fast` and `mode` options. Not checked: a whole turn in Atoma Code.
  - **Fix, 2026-11-19: the agent window no longer opens with Atoma Code** (owner: "the Agent window launches with the IDE, which isnt supposed to be happening"). The session's `show_agent` is no longer applied at startup; its size and the shown thread still come back when it is opened.
  - **Fix, 2026-11-19: a new thread's agent starts with the thread** (owner: "where's the model selection thing?"). The mode and option chips (the model) come from the agent's session, which started only with the first message. `AgentPanel::start_early` now starts a new, empty thread's agent when the agent window shows it: in a trusted folder only (an agent reads the folder's configuration as it starts), only an agent found ready, and once. `park` no longer keeps a live thread nothing was said in. 447 tests pass (one new, for `park` and for starting nothing in an untrusted folder). **Not checked:** the chips appearing with a real agent; `claude-agent-acp` 0.109.0's files name `model` options, read here.
  - **Fix, 2026-11-19: Install and Log in commands run npm as `npm.cmd` on Windows** (owner report: `npm.ps1 cannot be loaded because running scripts is disabled on this system`). PowerShell picks Node's `npm.ps1`, which Windows' default script policy refuses; `Terminals::run_line` now types `npm.cmd` and `npx.cmd` (`npm_cmd`, with a test). A command the user types themselves is as before.
  - **Fix, 2026-11-19: the agent window's terminal keeps the height it is dragged to** (owner report: "won't let me drag up or down without it snapping back"). The terminal painted into the panel without taking its space, so the panel was only as tall as its header and each drag snapped back; `terminal_panel` now takes the rect. A test drags the edge 100px and checks the height holds; it fails without the fix. 445 tests pass.
  - **Feature, 2026-11-19: agents' edits show in the editor as they land** (ADR 0028; the owner: "how about viewing changes done in real-time by the agents in the IDE itself?").
    - The lines a write changed are tinted for 4 seconds, fading, in the main window's active file and the agent window's file view (`Decorations.live`, `AgentPanel::live_bands`). With Follow on, the shown thread's write opens the file at its first changed line.
    - **Tests:** 444 pass, 37 ignored, plus 2 integration tests; the write test now also checks the tinted line, that another file has none, and that it ends. Clippy and fmt are clean.
    - **Not checked:** the tint on screen (no picture taken); with a real agent; an agent that writes through its own tools instead of Atoma Code.
  - **Design, 2026-11-19: the agent window's new look** (ADR 0027; the owner: "time to re-design the Agents window", after a picture of Claude Code+'s window). No feature added or removed.
    - **Its own controls** (`agent_ui/soft.rs`): rounded, sentence case, line icons; the theme's colours. The main window is as it was.
    - **Frame** (`agent_ui/shell.rs`): an icon rail for the pages, the Threads column with one-line rows (`Pinned`, `Threads`, `Earlier`, `Show n more`), a bar over the conversation (find, terminal, side panel, `···`), the conversation and composer in a centred 760px column, the composer as a card with `+` and a round send or stop button, the agent chip under it, and an Environment card at the right (Changes, where, branch, Commit & push, Terminal, Browser, other threads, subagents, usage, Editor view). The Code column opens when a file, the diff, the browser or a second thread is shown.
    - **Tests:** 444 pass, 37 ignored, plus 2 integration tests; the new one reads a branch from `.git` (a folder, a subfolder, a detached HEAD, a worktree). Clippy and fmt are clean.
    - **Benchmark:** the 2,000-item transcript draws in a median 0.19 ms (p95 0.34), as before the change.
    - **Seen:** pictures of Atoma Code's own window in Negative, 1440x900, with prepared threads: the conversation with the card and with the Code column, find, the diff, side by side, an empty thread, and each page.
    - **Not checked:** Paper (the light print); a window near its smallest size; by hand; with a real agent.
  - **Feature, 2026-11-19: the rest of Claude Code+ in the agent window** (ADR 0026; the owner: "begin work on the things you left out + terminal and everything else that needs to be added", and approved the browser, computer use and App Snap, keep-awake and notifications, and remote access).
    - **Terminal** (`agent_ui/term.rs`): a shell per thread in its work folder, Ctrl+` or the `Terminal` chip; `Send output` attaches its last 200 lines.
    - **Snooze, tabs, search inside threads, pinned messages, Quote in reply, Continue, Continue with another agent, `@agent`, Resume after a quit** (`agent_ui/more.rs`; `Thread::search_text`; `Meta.snooze_until`, `pins`, `resume`).
    - **Inbox and Usage** (`agent_ui/inbox.rs`): questions answered in place (`Click::AnswerIn`), to-dos to review, today's threads; each thread's cost and context (`Meta.cost` in millionths, `Meta.context`).
    - **Agent tools and hubs** (`agent_ui/tools.rs`; `mcp.rs` now lists 21 tools and says who calls by the session token, `Query.caller`): `threads_list`, `thread_create`, `thread_read`, `thread_send`, `todo_add`, `show_visual` (`Item::Visual`, choices answer as a message). `New hub…`: a coordinator with 1 to 8 workers (`Meta.hub`, `Meta.worker`).
    - **GitHub** (`github.rs`, `agent_ui/github_ui.rs`): `gh pr list` and `gh issue list` as JSON on a thread, the checks' verdict, `Send to agent`, `Ask`, `Auto-fix CI` (`board.json`'s `autofix`, every 2 minutes while one is on). Checked against this repository's `gh` (logged in; no open pull requests).
    - **All folders** (`agent_ui/folders.rs`): every folder's threads; another folder's opens it first (`PanelEvent::OpenFolder`), not with unsaved files.
    - **Keep awake** (`awake.rs`, `agents.keep_awake`) and **notifications** (`toast.rs`, `agents.notifications`; the installer's shortcuts carry `AppUserModelID: "Atoma.AtomaCode"`).
    - **Computer use and App Snap** (`screen.rs`: GDI capture, `EnumWindows`, `SendInput`): five `computer_` tools, off per thread until turned on in the Thread menu, every action logged in the thread; `Snap` in the composer.
    - **Browser** (`browser.rs`, `agent_ui/browser_ui.rs`, `wry` 0.57): WebView2 in the Code column with its own profile, `Send page`, five `browser_` tools answered when the page answers.
    - **Remote access** (`remote.rs`, `agent_ui/remote_ui.rs`): an opt-in HTTP page for another device, a fresh 256-bit token per start, `state`, `answer` and `send`.
    - **Tests:** 443 pass, 37 ignored, plus 2 integration tests. Clippy and fmt are clean. New ones cover search, snooze, pins, quote, `@agent` and handoff; the Inbox and Usage; every agent tool and a card; All folders; computer use refusing until on; key names; toasts' XML; gh's JSON and the CI verdict; the remote API with and without its token; addresses and the browser's scripts.
    - **Seen working here:** a real screen capture and window list (`cargo test -p atomacode the_screen_and_its_windows -- --ignored`); a real WebView2 view in Atoma Code loading example.com, read back through `browser_read` (its title and text); `gh pr list` against this repository.
    - **Not checked:** anything by hand; a real agent using the tools, hubs, keep going or computer use; a toast (it needs the installed shortcut); Auto-fix against a failing pull request; remote access from another device; a picture of the browser in the window (a capture of the screen caught the user's own windows instead, so it was deleted and not tried again).
  - **Feature, 2026-11-19: the agent window takes Claude Code+'s features** (ADR 0025; design spec §4.35, "What came from Claude Code+"; the owner: "combine Claude Code+ we have with the current Agents window… just enough to be usable and have all the same features", all four groups picked, and "ACP, degrade" for what ACP can't do).
    - **Tasks column:** pages Threads, Board, Automations; search; Rename, Pin, Archive (`Show archived`), Show side by side, Delete on a row's menu; live threads by need (Needs you, failed, done, working, idle); side chats under their thread. The fields are in the thread's file (`Meta`: `pinned`, `archived`, `goal`, `keep_going`, `parent`, `side`, `seed`, `draft`, `automation`; all optional, so old files load).
    - **Transcript:** a finished turn's steps fold under `Worked for … · n steps` (`TurnEnd.secs` is new); Ctrl+F finds in the thread with Next and Previous; a message's `···` menu has Copy, Edit and resend, Fork from here, Revert files to here…. The shown thread and the side-by-side one are drawn by one function (`items_ui`).
    - **Fork, edit and resend, side chats** (`Thread::fork`): a new thread with the items before the point, and the conversation as Markdown (`thread::transcript_text`) sent once with its first message, since ACP has no fork.
    - **Composer:** a draft per thread; `Attach` (files and images, `rfd`); Ctrl+V pastes an image (egui's `Event::PasteImage`, encoded as PNG); queued messages listed with Edit and Remove (`Session::queued_texts`, `unqueue`); a subagents line (Claude's `Task`/`Agent` tool titles); `Working for …` beside Stop.
    - **Review and git:** the Code column's `Diff` (last turn or all turns) with numbered lines; a click writes a review comment, sent with the next message. The `Thread` menu: Side chat, Set goal…, Export… (Markdown), Commit all…, Pull, Push, Create pull request (`gh pr create --fill` in a terminal). Git asks go to the main window (`PanelEvent::Git`, `App::agent_git`) and need a trusted folder. Revert files to here asks first (`App::confirm_revert_ui`) and runs Restore all on each turn from there, newest first (`AgentPanel::revert_to`).
    - **Goals:** a goal strip; Keep going starts the next turn when one ends well, until `GOAL MET`, a question, an error, Stop or 20 turns.
    - **Board and automations** (`board.rs`, new, `board.json` beside the folder's threads; `agent_ui/work.rs` and `agent_ui/pages.rs`, new): to-dos in To do, Running, Needs you, Review, Done, the started ones following their thread; automations every N minutes or daily at HH:MM, a new thread per run or one thread, Run now, Pause, Open last run. `AgentPanel::tick`, called each frame, looks every 20 s; the first run is at the first due time after it was made.
    - **Notifications:** a background thread that needs you, finishes or fails while neither window has the focus flashes the taskbar (`PanelEvent::Attention`, `RequestUserAttention`).
    - **Fix found on the way** (pre-existing): `diff::unified` panicked (`attempt to subtract with overflow`) when two hunks were closer than twice the context, and could show a line as context and again as removed. The context after a hunk now stops where the next starts, one header each, so Reject hunk still counts hunks the same way. It hit any expanded Changes card with close hunks; it showed up in the new Diff.
    - **Tests:** 431 pass, 36 ignored (10 new: folding, find, a fork and a side chat carrying the conversation once, the thread's fields and a draft, the board, the schedule and the form, a diff row's line, close hunks), plus 2 integration tests. One run had `tasks::tests::a_rust_file_is_built_and_run` time out at 120 s under the full load; it passes alone. Clippy and fmt are clean.
    - **Measured** (release build, this machine, the transcript benchmark, 2,000 items, scrolling, CPU ms per frame):

      | | median | p95 | max |
      |---|---|---|---|
      | before (HEAD `df8b20f`) | 0.16 | 0.33 | 0.70 |
      | now, every turn unfolded (2 runs) | 0.20, 0.22 | 0.38, 0.40 | 0.60, 0.63 |
      | now, folded (the default) | 0.19 | 0.26 | 0.56 |

      About 0.05 ms more per frame (the folds and find are worked out each frame), against the 8 ms gate. The benchmark now unfolds every turn, so it draws what it drew before.
    - **Checked in pictures** [debug build, 100% scaling, a prepared thread; the window was drawn in the main window by a temporary hook, removed, since egui photographs the main window only]: the window with a goal strip, folded turn, chips and timer; Find with a match; the Diff with a comment field and a commented line; side by side; the Board; Automations. Two changes came from them: the find bar's Close was cut off, and the Automations pill didn't fit the Tasks column (now 310px by default, 300 to 420).
    - **Not checked:** anything by hand; a real agent (fork, side chat, keep going, automations and subagents need one); a pasted image from the real clipboard; Commit all, Push and Create pull request against a repository.
  - **Change, 2026-11-18: the Discord card idles after 10 minutes without interaction with the code, not 5** (ADR 0024 decision 2, amended; the owner). `presence::IDLE`; the Settings page's note and the user guide say so. Interaction is a change of the folder, the file or the caret: typing and clicks count, scrolling alone doesn't. **Tests:** the presence tests don't depend on the time. Full run: 421 passed, 36 ignored (`--test-threads=4`); `tests/mcp_bridge.rs` 2 passed. Clippy and fmt are clean. Not tried: waiting the 10 minutes in the app.
  - **Change, 2026-11-18: on the Discord card, Atoma Code's logo is the big picture and the language's the small one** (ADR 0024 decision 2, amended; the owner, seeing the card: "the language image is supposed to be the small icon"). `presence::activity` always sends `atoma-code` as `large_image` and the language's key as `small_image`. The card the owner saw had the application's icon big and no small picture because none of the 18 pictures was uploaded yet (Discord's asset list for the application held only `atoma-mark-discord`), not because of the code. **Tests:** `the_card_shows_what_the_settings_allow` updated; `real_discord_takes_the_card_and_clears_it` run against the Discord app here: taken, with `large_text` "Atoma Code" and `small_text` "Rust". Full run: 421 passed, 36 ignored (`--test-threads=4`); `tests/mcp_bridge.rs` 2 passed. Clippy and fmt are clean.
  - **Feature, 2026-11-18: Discord Rich Presence, a switch in Settings** (ADR 0024; the owner: "in settings, add a discord rich presence toggle", "Settings lets you select what you want visible, it can also be just Idling...").
    - **Now:** `presence.rs` (new) shows on the user's Discord profile `In <folder>`, `Working on <file>:<line>:<col>`, the time since the app started, the language's logo as the big picture with the Atoma Code logo as the small one, and a `View Repository` button. `Idling...` with no file open, or after 5 minutes without a change. One worker thread talks to the Discord app over its pipe (`\\?\pipe\discord-ipc-N`, a Unix socket elsewhere): handshake with the owner's application id `1572659930601623705`, then `SET_ACTIVITY` at most every 15 s, the newest card winning; while Discord isn't running it tries again every 15 s, silently. `App::tick_presence` builds the card each frame from the folder, the active tab, the caret and the language (`presence::language`, the same endings as `Icon::for_path`) and hands it over only when it changed. `[discord]` (`settings.rs`, `Discord`) has `presence` (off by default) and `folder`, `file`, `position`, `language`, `repository`, `elapsed` (on), each a switch on the new Settings page **Discord** between Agents and Keyboard. A folder's own `[discord]` waits for trust (`needs_trust`). The git worker reads `remote.origin.url` once (`Done::Remote`), and `presence::repo_url` makes it `https://host/path` without a user name, password, token, query or `.git`; anything not `https`, `ssh` or `git@host:` gives no button. Discord's refusals and each connection go to Output › Atoma Code.
    - **Seen:** `real_discord_takes_the_card_and_clears_it` (ignored; `cargo test -p atomacode real_discord -- --ignored --nocapture`) against the Discord app on this machine: Discord answered with the application named "Atoma Code", type Playing, the details, state, timer and button, and dropped the two pictures (none uploaded yet); the clear was answered with `"data": null`. A debug build with scratch config and state folders (`ATOMACODE_CONFIG_DIR`, `ATOMACODE_STATE_DIR`) and `presence = true` logged `Discord: connected.` and no refusal, and kept running when the file was changed to `presence = false`. The card on a profile was not seen.
    - **Tests:** 421 passed, 36 ignored (with `--test-threads=4`); `tests/mcp_bridge.rs` 2 passed. New: `a_frame_reads_back_and_a_huge_one_is_refused`, `a_remote_becomes_a_link_without_its_secrets` (13 remotes, a token among them), `the_card_shows_what_the_settings_allow` (every switch, idling, the 128-character cut, a one-letter language), `the_worker_shakes_hands_shows_the_card_and_clears_it` (the bytes on a fake pipe), `a_refusal_is_not_lost_behind_pipes_that_are_not_there` (found in review: Discord's refusal on pipe 0 was replaced by the "not found" of pipe 9, and so never reached Output), `workspace_discord_needs_trust`. `an_untrusted_folder_runs_no_git_until_trusted` now also checks the remote arrives without its password and goes with trust. The Settings tests cover the new page and rows. Clippy and fmt are clean. No new crate and no `unsafe`.
    - **Not measured:** no benchmark. While off, the frame does one comparison; while on, it copies two names and compares them, as `update_title` already does.
    - **Not done:** the pictures are uploaded by the owner to the Discord application (`atoma-code` and one per language key, ADR 0024 decision 7). Limits are in `KNOWN_ISSUES.md` (Discord).
  - **Change, 2026-11-18: the name is "Atoma Code" wherever a user reads it** (the owner: "name it Atoma Code, not AtomaCode").
    - **Now:** the window's title, the start screen, About, the Output channel, every message, the MCP tools' descriptions, the help pages, the README, the third-party notices, the installer's name, its Start menu and desktop shortcuts, its last page and message, the macOS and Linux display names and the release title say "Atoma Code". The installer deletes the `AtomaCode.lnk` shortcuts an earlier install made. Kept as they were, so nothing moves: the exe, the setup file's name, the install folder, `%APPDATA%\AtomaCode`, `%LOCALAPPDATA%\AtomaCode`, `.atomacode`, the `ATOMACODE_*` variables, eframe's app id, the names sent to language servers, debuggers and git, and the docs' history.
    - **Tests:** 415 passed, 35 ignored, `tests/mcp_bridge.rs` 2 passed (with `--test-threads=4`; a run with the default threads timed out `acp::disk_writes_show_through_checkpoints` and `code_view::a_grammar_colours_the_view_and_follows_edits`, which passed alone). The Windows installer of `7851a92` passed `smoke-installed.ps1`. Not tried: installing over an older install to see the old shortcuts go.
  - **Fix, 2026-11-18: `${file}` is quoted for the shell it goes to, and a batch program refuses cmd.exe's signs in its arguments** (ADR 0021 decision 4, amended 2026-11-18; user study item lang-13).
    - **The faults** (expert-2): `tasks::fill` put the open file's path raw into a task's `command`, so `python ${file}` broke on `C:/My Code/a.py`, and a file named `a';calc;'.py` ran `calc` in PowerShell. A `program` that is a batch file was called from PowerShell with each argument in single quotes, but cmd.exe, which runs the batch file, still reads `& | < > ^ % !` in them (the "BatBadBut" class); only Run's own file steps checked for that, not written, detected or test tasks.
    - **Now:** in a `command`, `fill` marks the path (a NUL on each side, with the user's own quotes right around `${file}` dropped) and `tasks::spec`, which knows the shell, makes it one word: PowerShell (pwsh and Windows PowerShell 5.1) `'…'` with `'` and the typographic single quotes doubled, and `& ` in front when the line starts with the path; cmd `"…"`, refusing a path with `"`, `%`, `!` or a line break; fish `'…'` with `\` and `'` escaped; any other shell `'…'` with `'` as `'\''`. In `program`, `args`, `cwd` and `env` the path stays raw (one argument already). `${input:Label}` answers are unchanged. `spec` now returns a `Result`: a program that resolves to a batch file is refused any argument with `& | < > ^ % !` or a line break, with a message that names the batch file and the argument, for every task that goes through `tasks::Runner`. cmd is started as `cmd /d /s /c "line"`, and `terminal::cmd_reads_line` passes that line to it without C-style escaping (escaped, each `"` in the line got a `\` cmd doesn't read; this also fixes a written cmd `command` with quotes of its own). The `asks` doc comment, which had lost its `${file}`, says it again.
    - **Tests:** `the_open_file_is_quoted_for_the_shell` (new: pwsh and the full `powershell.exe` path, cmd, sh, bash, zsh, fish; a path with a space, `'`, `$`, `;`, a typographic `'` and non-ASCII; the path at the line's start; `'${file}'` and `"${file}"` give the same line as `${file}`; cmd refuses `%`, `!`, `"`; `args` stay raw; an answer that reads `${file}` stays as typed), `a_batch_program_refuses_cmds_signs` (new: the `show.cmd` fixture refuses each of the eight signs, and takes `it's a (b)`), `the_open_file_reaches_each_real_shell_whole` (new: a temp file named `it's a ’b $x; calc.txt` is printed through each shell found here: Windows PowerShell 5.1 and cmd on this machine, no pwsh; sh and bash elsewhere). `shell_and_program_specs` and `a_task_takes_env_inputs_and_the_open_file` were updated for `/s` and the marks. Checked by mutation: with the marking turned off, all three `${file}` tests fail; with cmd's line escaped again, the real-shell test fails on cmd. Full run: 415 passed, 35 ignored; `tests/mcp_bridge.rs` 2 passed. Clippy and fmt are clean. No new crate and no `unsafe`.
    - **Not measured:** no benchmark: the change is in building a task's command line, once per step, not a per-frame path.
    - **Not done:** `${file}` glued to other text is quoted as it stands, a batch file named inside a `command` is not checked, and the test runner's Node line puts the file in unquoted (`KNOWN_ISSUES.md`, tasks).
  - **Fix, 2026-11-18: a sheet over a help page keeps its Esc, and a help page gives way to a folder or another tab** (§4.32, §4.33; review follow-up to user study item help-01).
    - **The faults** (review of the help-01 commit): the page is drawn before the sheets, and it took Esc and PageUp, PageDown, Home and End whenever nothing had the keyboard. On the first start, Esc for `Not now` on the trust question shut Getting started with it, and the page keys scrolled the page behind any sheet. Opening a folder, Ctrl+Tab or a new file left the page over the code, so nothing seemed to happen. Getting started told the reader to click OPEN FOLDER "in the middle of the window", where the page itself is; the button is on the left. The design spec dated the change 2026-11-17, STATUS 2026-11-18.
    - **Now:** the help page takes its keys and Esc, and an extension's page its Esc, only while no egui Modal (every sheet, Settings and the palette are Modals) was over it on the last frame (`Memory::is_above_modal_layer`), so no list of sheet flags has to be kept in step. `open_folder` closes either page, and `central` closes it when the active tab changes (`page_tab`). Getting started step 1 points at OPEN FOLDER on the left, under NO FOLDER. The design spec uses 2026-11-18. The menu titles keep the `Help: ` prefix (listed in `KNOWN_ISSUES.md`).
    - **Tests:** `a_sheet_over_the_page_keeps_the_keys` (new): with a Modal drawn after the page, End and PageDown leave it at the top and Esc closes the sheet, not the page; with the Modal gone, End scrolls and Esc closes. It fails with the check removed (run). `the_page_draws_jumps_switches_and_closes` now also clicks `Source control`, a heading in the middle, and checks it lands at the top of the page area (71 points down, under the 57-point head and the 16-point margin), not merely in view. Full run: 412 passed, 35 ignored (447 in the binary); `tests/mcp_bridge.rs` 2 passed. Clippy and fmt are clean. No new crate and no `unsafe`. Not seen in the running app: the trust-sheet-then-Esc path is covered by the headless test with an egui Modal, not by a screenshot.
  - **Feature, 2026-11-18: help inside the app: a Getting started page and the user guide, built into the exe, in the Help menu and the empty states** (§4.32; user study item help-01).
    - **The faults** (beginner-1, beginner-2): nothing inside the app pointed to any help. The Help menu held the palette, the keyboard shortcuts, Restart language server and Download Roblox type definitions; no source mentioned the user guide, and the installer ships no guide.
    - **Now:** `docs/GETTING_STARTED.md` (new) explains, in plain words, opening a folder, the trust question, F5, where errors show and how to reach them, what a language server is and its status-bar chip, text size and light or dark, what the agent window needs (an agent program, Node.js, an account that may cost money) and where help is. It and `USER_GUIDE.md` are compiled in with `include_str!` (`help.rs`) and shown in the place of the code as a read-only page in the rich Markdown view, with their `##`/`###` headings listed on the left to jump to, a pill per page, and × or Esc to close. A link to a heading or to the other page opens it there; web links open in the browser. PageUp, PageDown, Home and End move the page while nothing outside it has the keyboard. The Help menu starts with `Help: Getting started` and `Help: User guide` (palette ids `help_getting_started`, `help_user_guide`), then `Open keyboard shortcuts`; the palette moved below a separator. Both empty-state heroes end with a `Getting started` link. On the first start ever (no settings file, no folder from last time, no folder given) Getting started opens once; a `getting-started-shown` mark in the state folder stops it opening again. `markdown.rs`: blocks know their heading level (`headings`, `anchor`, GitHub-style `slug`), `jump_to` scrolls a block to the top (laying out the blocks above it first, so it lands where it is), `with_local_links` keeps links that are not to the web and hands a click on one to the owner, and each block of a rich view is a screen-reader node (a heading, or a label with its text), so an extension's README is read out too. The README has an AtomaCode section pointing at both guides.
    - **Seen:** screenshots of a debug build with an empty scratch config and state folder: the first start shows Getting started (dark), the second the no-folder hero with the link and no page.
    - **Not done:** the installer still ships no guide file; the pages in the exe stand in for it. The menu items keep the registry's `Help: ` prefix, as `Git: Fetch` does in the Git menu. No test builds an `App` (none does), so the command-to-page wiring in `App::run` is checked by the screenshot, not a test. Limits are in `KNOWN_ISSUES.md` (help pages).
    - **Measured** (`bench_markdown_5k_lines`, release, this machine, three runs each): before, scrolling median 0.32 to 0.33 ms (max 5.2 to 5.5 ms), streaming median 0.17 to 0.18 ms (max 0.46 to 0.48 ms), parse 2.7 to 3.1 ms; after, scrolling median 0.32 to 0.33 ms (max 5.3 to 7.6 ms, the 7.6 ms in the first run only), streaming median 0.17 to 0.18 ms (max 0.47 to 0.51 ms), parse 2.8 to 3.7 ms. No change beyond noise; the agent's messages, which that benchmark stands for, are plain views and get none of the new per-block work.
    - **Tests:** 446 in the binary, 35 ignored (4 new): `every_link_between_the_pages_resolves` (every non-web link in both pages goes to the other page or a heading that exists; links to other files or missing headings are refused), `the_page_draws_jumps_switches_and_closes` (both pages in both prints; AccessKit has the title as a heading, a paragraph as a label with its text and the heading list's buttons; a click on the list's last heading scrolls to it; Home to the top, PageDown a screen, End to the end; Esc closes), `getting_started_opens_on_the_first_start_only` (temp folders: once, not again, not with a settings file or a folder from last time, not without a state folder) and `the_help_pages_are_in_the_help_menu_and_the_palette`. Full run: 410 passed and `tasks::tests::a_rust_file_is_built_and_run` failed (the known flaky one under load); it passed alone. `tests/mcp_bridge.rs`: 2 passed. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: a half-finished Roblox types download is offered again, the palette command undoes `Not a Roblox project`, and a folder with a sourcemap keeps luau-lsp's sourcemap errors** (ADR 0012 decision 9 and the sourcemap amendment, corrected 2026-11-16; review follow-up to user study item lang-09).
    - **The faults** (found by a review): only `globalTypes.None.d.luau` was checked. The download saves it first and then the 7.4 MB `en-us.json`, so a stall on the large file left the definitions without the docs; after the next folder open the chip and the Info row were gone for good, luau-lsp ran without `--docs`, and hover had no documentation. `Not a Roblox project` could not be undone, and nothing said so. In a folder with a `sourcemap.json` but no `rustudio.toml` and no root `*.project.json` (Rojo run on a project file in a subfolder, or another tool), luau-lsp's `failed to parse sourcemap.json` error was turned into a quiet Info row. The guide said the chip shows curl's message; the chip says `Roblox types download failed · Retry` and the message is in its tooltip.
    - **Now:** `ServerSpec::definitions_missing` is set when either file is missing from the state folder: the definitions, or the docs unless `[lsp.luau] docs` or a `--docs` argument is set. Definitions set by hand still turn it off. `App::download_definitions` (the chip and the palette command) clears `not_roblox`, so the chip shows the download and its Retry again. `roblox_project` also counts the sourcemap file luau-lsp reads (`rustudio::sourcemap_path`: `sourcemap.json`, or rustudio's configured path); such a folder keeps luau-lsp's error status, and the `No sourcemap.json` fix row is not added while that file exists. `USER_GUIDE.md` says the message is in the chip's tooltip, that the chip comes back after a partial download, and that the palette command brings it back.
    - **Not done:** after a partial download the Info row still says `No Roblox type definitions`, although only the docs are missing (`KNOWN_ISSUES.md`). The chip has no menu item to undo `Not a Roblox project`; the palette command is the way back.
    - **Not measured:** no benchmark: the change is in reading the settings and in handling luau-lsp's log messages, not a per-frame path.
    - **Tests:** 442 in the binary, 35 ignored, no new test functions; two were extended. `definitions_are_missing_only_when_a_download_would_help` now also checks: the definitions without the docs (offered), the docs set by hand or by `--docs` (not offered), both files (not offered), the docs without the definitions (offered, also with the docs set by hand). `a_missing_sourcemap_matters_only_in_a_roblox_project` now also checks a folder with only a broken `sourcemap.json`: luau-lsp's parse error gives an error status and an Error row, and no `No sourcemap.json` row. Full run: 406 passed and `acp::tests::disk_writes_show_through_checkpoints` failed (its 10-second wait under load, as at the previous commit); it passed alone. `tests/mcp_bridge.rs`: 2 passed. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: the Roblox type definitions are one visible click away, the guide says how, and a plain Luau folder gets no red sourcemap error** (ADR 0012 decision 9, amended 2026-11-16; user study item lang-09).
    - **The faults** (beginner-1, junior-2): `USER_GUIDE.md` said the definitions download the first time a folder opens; they download only from the palette command `Download Roblox type definitions`, and nothing pointed to it (the design spec's Output Info row was not built). luau-lsp's `Failed to load sourcemap.json ... Studio Plugin` showMessage became a red status in any folder, followed by `Turn on [sourcemap] in rustudio.toml.`, also in folders that have nothing to do with rustudio.
    - **Now:** `ServerSpec::definitions_missing` is set for the built-in Luau when the state folder has no `globalTypes.None.d.luau` and neither `[lsp.luau] definitions` nor a `--definitions` argument is set by hand. When such a server starts for the first `.luau`/`.lua` file, Output › Luau gets the Info row `No Roblox type definitions: ...`, once per folder (`Lsp::said_definitions`). For a file it serves, the status bar shows the chip `Roblox types missing · Download` after the Luau chip, in the `not installed` chip's style; a click runs the existing download (`Downloading Roblox types…` while it runs), and its success restarts luau-lsp and the chip goes, as before. A failed download keeps the chip in error colours, `Roblox types download failed · Retry`, with curl's message in its tooltip, until the next try (`App::definitions_error`); nothing retries by itself. Right-click: `Not a Roblox project` hides it for the folder, kept in the session (`Session::not_roblox`). In a folder with no `rustudio.toml` and no `*.project.json` at its root, luau-lsp's sourcemap message is an Info row only, with no status; in a rustudio or Rojo folder it stays an error, and the row naming the fix is now `... rustudio writes sourcemap.json when [sourcemap] is on in rustudio.toml; with Rojo, run rojo sourcemap -o sourcemap.json.`
    - **Not done:** the download still waits for the click; downloading without asking is the owner's decision (`not_fixable` in the plan). The chip's text in error colours is not checked by a test that builds an `App` (none does); its choice is (`roblox_chip`). Seen in a screenshot of a debug build on a folder with one `init.luau`: the chip shows after the Luau chip, and no red status.
    - **Not measured:** no benchmark: the chip adds one extension lookup per frame in the status bar, not on the code view's path.
    - **Tests:** 407, 35 ignored (4 new); 406 passed in each full run, the other alone (below): `definitions_are_missing_only_when_a_download_would_help` (state folder with and without the file, no state folder, `definitions` and `--definitions` set by hand); `missing_definitions_are_said_once_per_folder` (fake server: not when present, once when missing, not again on a restart, again after `set_folder`); `a_missing_sourcemap_matters_only_in_a_roblox_project` (luau-lsp's message in a plain folder gives no status and one Info row; with `default.project.json`, an error status and the fix row once for two messages); `the_roblox_types_chip_shows_only_while_it_helps`. The session round trip carries `not_roblox`. In both full runs `acp::tests::disk_writes_show_through_checkpoints` failed (its 10-second wait, under load) and passed alone; it fails the same way at HEAD without this change. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: the Store note outlives the stand-in's failure, only Python is passed over, and `py` in the Store's folder counts** (ADR 0021 decision 2, corrected 2026-11-16; review follow-up to user study item lang-01).
    - **The faults** (found by a review): the note was set in the status bar when the run started, and the once-a-session flag with it; the stand-in exits with code 9009 at once [the review's report; the machine has no stand-in, so not run here], so `Task Run a.py failed with code 9009` replaced the note a frame or so later and it never showed again. `tasks::pick` passed over every program in `%LOCALAPPDATA%\Microsoft\WindowsApps` for every language: PowerShell 7 from the Store is a `pwsh` alias there, so F5 on a `.ps1` file would have run Windows PowerShell 5.1. python.org's Python install manager puts `python`, `python3` and `py` there; F5 ran its `python` (which works) and gave the false note.
    - **Now:** `tasks::stand_in` is a `python` or `python3` found in that folder, and only those are passed over; `py` there counts as found, so the order is the spec's: `python`/`python3` outside, `py`, then the folder's. `Lang::store_note` is gone; the note comes with a stand-in. `tasks::Runner::note` gives a running chain the note, once per runner (once a session), and the chain's failure message ends with it: `Task Run a.py failed with code 9009. The python on your PATH may be ...`. F5 while the chain runs gives no note and doesn't use it up. The note now says `If the terminal says Python was not found`, the stand-in's own words [the review's report], instead of `asks you to install Python`.
    - **Not measured:** no benchmark: the change is in F5's, Debug's and Test's start and in a chain's end, not a per-frame path.
    - **Tests:** 403, 35 ignored; 402 passed in each full run, the other alone (below). New `a_chain_that_fails_at_once_keeps_its_note` (two chains of `exit 3` through the real default shell: the noted one fails with the note, the second note is refused, a note for no running chain is refused). `python_is_not_the_store_stand_in` adds: `python`, `python3` and `py` all in the folder gives `py` and no note; a `pwsh` in the folder still beats `powershell` for `.ps1`. The App's skip of the note while the chain runs (`run_file`) has no test: no test builds an `App`. In both full runs `acp::tests::disk_writes_show_through_checkpoints` failed (its 10-second wait, under load, as before) and passed alone, with and without this change. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: F5, the debugger and pytest pick a Python that works, not the Microsoft Store stand-in** (ADR 0021 decision 2 amended 2026-11-16; user study item lang-01).
    - **The fault** (beginner-1): F5 on a `.py` file tried `python`, `python3`, `py` in that order, and the debugger and pytest tried `python`, `python3` only. With a python.org Python installed without "Add to PATH", the first `python` on `PATH` is the Store's stand-in in `%LOCALAPPDATA%\Microsoft\WindowsApps`, which only offers to install Python, so F5 opened the Store's message although `py` worked.
    - **Now:** `tasks::pick` chooses the tool for Run and, through `tasks::python`, the Python of debugpy and pytest: the first command line whose program is found outside that folder (compared by its start, ignoring case, from `LOCALAPPDATA`), else the first found in it. For Python that is `python`, `python3`, `py`, then a `python` or `python3` from the folder, which may be a real Store Python, so it still runs. When it does, F5 says once a session in the status bar to install Python from python.org with "Add python.exe to PATH" (`Lang::store_note`, Python's only). Off Windows nothing is passed over. `file_runner` now returns the note beside the steps. A task of the user's that names `python` is not changed; the alias's reparse data is not read (no `unsafe`).
    - **Measured [2026-11-16, this machine]:** Rust's `Path::is_file` is true for an app execution alias (`WindowsApps\store.exe`, a one-off program in the scratch folder), so the stand-in is found on `PATH`. The machine has no `python` alias, so the stand-in itself was not run [not measured].
    - **Not measured:** no benchmark: the change is in F5's, Debug's and Test's start, not a per-frame path.
    - **Tests:** 402 pass, 35 ignored. New `python_is_not_the_store_stand_in` (a fake `PATH`): the stand-in alone runs with the note; with `py` it is `py`; a venv's `python` first wins; `py` alone; a real `python`; none names all three; `pick` gives Debug and Test the same choice; a folder named `WindowsAppsX` is not the Store's. `each_adapter_gets_its_own_launch_arguments` checks debugpy starts in `tasks::python()`. In the full run `tasks::tests::a_rust_file_is_built_and_run` (known flaky) and `acp::tests::disk_writes_show_through_checkpoints` (seen timing out before, under load) failed and passed on a rerun. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: a server's fix comes first in the status and stays on its stopped chip** (§4.28, ADR 0020 decision 4 amended again 2026-11-16; review follow-up to user study item lang-03).
    - **The faults** (found by a review): with a known fix the status was `{label} couldn't start. {fix}. See Output › {label}.`, about 150 characters with the command in the middle, and an error status lasts 4 seconds; after that the stopped chip's tooltip said only its command and `Click to restart it.` The TypeScript fix said `TypeScript 7 has no tsserver yet` also when no TypeScript was installed at all, which typescript-language-server 6.1.0 words the same way. `workspace/workspaceFolders` was answered with the server's label as the folder's name (`initialize` sent the real one). The review also expected the status to be cut before the command at the default 1440-wide window; that is not so on this machine: the earlier 1800-pixel-wide screenshot, cut at `See Outp…`, was the default window, 1440 points wide at 125% scaling [checked: the app was run with no size set, and 1440 × 1.25 = 1800; why its height is 1080 rather than 1125 was not checked]. A smaller window would have cut before the command.
    - **Now:** with a known fix the status is the fix alone, its command first (`lsp::Server::failed_to_start`): `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).`, or `Run npm install -g typescript@6: TypeScript 7 has no tsserver yet.` when the message says the workspace's TypeScript `provides no tsserver`. The channel's row is unchanged. A server keeps why it stopped (`Server::last_failure`: the fix, else its words, or its last stderr line after three crashes), carried in `Chip::failure` and shown in a stopped chip's tooltip until a restart. `workspace/workspaceFolders` answers with the folder's own name. KNOWN_ISSUES' 200 ms entry now names the other case where the wait runs its full length: a malformed or over-limit message from a server that keeps running.
    - **Seen [2026-11-16]:** the ignored `real_typescript_7_is_refused_with_the_fix`, against typescript-language-server 6.1.0 beside TypeScript 7.0.2 in a scratch folder, passed with the status `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).` In the running app at the default window size, with that install first on `PATH`, the whole status fits between the chip `JavaScript and TypeScript stopped` and the encoding [screenshot]. The tooltip was not seen in a screenshot (the harness doesn't hover); the test checks `Chip::failure`.
    - **Not measured:** no benchmark was run. Per frame the change adds one `Option<String>` clone per server chip in the status bar, not in the code view.
    - **Tests:** 401 pass, 35 ignored. `a_known_server_that_cannot_start_says_why` now checks that the status is the fix and starts with the command, that the stopped chip keeps the fix and a restart forgets it, and both TypeScript wordings; `lifecycle_sync_diagnostics_and_server_requests` checks the `workspace/workspaceFolders` answer. `acp::tests::disk_writes_show_through_checkpoints` timed out in both full runs (its 10-second wait, under load) and passed alone; the review saw the same at the previous commit [not investigated; not touched by this change]. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: the JavaScript and TypeScript server install works, the chip says `JavaScript and TypeScript`, and a server that can't start says why** (§4.2, §4.28, ADR 0020 decision 4 amended 2026-11-16, ADR 0007's wording follows; user study item lang-03, findings beginner-2 (twice) and junior-1).
    - **The faults** (found by testers, confirmed): the install line `npm install -g typescript-language-server typescript` takes npm's `latest` TypeScript, 7.0.2, which has no `lib/tsserver.js` [measured with `npm view typescript dist-tags` and an install, 2026-11-16]; typescript-language-server 6.1.0 then answers `initialize` with `Could not find a valid TypeScript installation. ... Exiting.` and keeps running [measured]. AtomaCode logged that to the server's Output channel only and left the process running. The chip on a plain `.js` file said `typescript not installed`. No TypeScript server had ever been run with AtomaCode.
    - **Now:** the line is `npm install -g typescript-language-server typescript@6` (`builtin/README.md` says why). Each known server has a `label` in `builtin/servers/package.json` (`JavaScript and TypeScript`, `Python (pyright)`, `Rust (rust-analyzer)`...), carried by `ext::Program::label` and `ServerSpec::label`; the chips (`{label} server not installed`, `{label} server waits for trust`), the install sheet, the "installed" status and the Output channel use it, and `name` stays the `[lsp.<name>]` key. A server that answers `initialize` with an error is stopped and sets the error status `{label} couldn't start: {reason}`; a known server that exits before `initialize` having written on stderr sets it with its last stderr line (poll waits up to 200 ms for the last lines once the output closes); a server stopped after three crashes adds `It said: {line}`. typescript's reason gets `TypeScript 7 has no tsserver yet: run npm install -g typescript@6` instead of the 215-character reason, which stays in the channel (`lsp::start_fix`, keyed on the name and the words `valid TypeScript installation`, checked in typescript-language-server 6.1.0's `lib/cli.mjs`). The status bar's message slot now ends where its right side starts: a long status is cut with `…`, the whole of it on hover, instead of running under Ln/Col.
    - **Real runs [measured, 2026-11-16, Node 24.22.2, npm 11.19.1]:** typescript-language-server 6.1.0 with TypeScript 6.0.3 (`npm install --prefix <scratch> typescript-language-server typescript@6`), through the built-in entry, on a two-file TypeScript project: hover (`(alias) greet(name: string): string` and its doc comment), completion after `message.`, the diagnostic for a string given to a number, go to definition into the other file, and a rename at the definition that edits both files (`real_typescript_language_server_hovers_completes_reports_and_renames`, 4.5 s with the next test). Beside TypeScript 7.0.2 the status is `JavaScript and TypeScript couldn't start. TypeScript 7 has no tsserver yet: run npm install -g typescript@6. See Output › JavaScript and TypeScript.` and the server is stopped (`real_typescript_7_is_refused_with_the_fix`). In the running app, a trusted folder with `app.js` and the TypeScript 7 install first on `PATH`: the chip `JavaScript and TypeScript stopped` and that status, cut at `See Outp…` at 1800px [screenshot]. A project's own TypeScript 7 in `node_modules` beside a server with TypeScript 6: the server uses its 6.0.3 and warns `The TypeScript of the workspace (TypeScript 7.0.2 ...) provides no tsserver.js` [measured with a probe script]. pnpm and yarn globals were not tried.
    - **Measured (release, this machine), before → after:** `bench_code_view_with_lsp` (fake server), 100k lines, keystroke CPU ms median/p95/max 4.55/5.38/6.52 → 4.60/5.64/6.29; idle 0.40 → 0.25; scroll 0.78 → 0.68. Within run-to-run noise: poll's new work is a trim per stderr line, and the status bar measures its right side only while a message shows.
    - **Tests:** 401 pass, 35 ignored (3 new: `a_known_server_that_cannot_start_says_why` (a stand-in that writes typescript-language-server's words on stderr and exits before `initialize`: the status gives the fix, the channel the words, no chip; one with no known fix gives the words; one that refuses `initialize` and stays running is stopped with its chip `JavaScript and TypeScript` stopped; the workspace-TypeScript-7 wording also gets the fix), `a_server_is_shown_by_its_label` (every known server has a label, `name` kept, a blank label falls back to the name), `a_missing_server_chip_names_it_by_its_label`; `each_known_server_says_how_to_install_it` asserts the pinned line; 2 new ignored real-server tests, gated on `ATOMACODE_TEST_TSLS` and `ATOMACODE_TEST_TSLS7`, both run here and passed). `code_view::tests::a_grammar_colours_the_view_and_follows_edits` failed once in a full run and passed alone and in the next full run [not investigated; not touched by this change]. Clippy and fmt are clean. No new crate and no `unsafe`.
  - **Fix, 2026-11-16: status warnings are logged as they appear, and Unstage with no paths does nothing** (§4.31, ADR 0014 decision 3 amended again 2026-11-16; review follow-up to user study item tools-02).
    - **The faults** (found by a review, checked with git 2.56.0.windows.4 in a scratch repo): under `core.autocrlf=true`, Git for Windows' default, `git status` prints `warning: in the working copy of 'a.txt', LF will be replaced by CRLF the next time Git touches it` for each modified file with LF endings; the set changed whenever a file became modified, staged or clean, and each change logged the whole set to Output › Git again, so with a few hundred such files every save or stage repeated hundreds of lines. `git::unreadable` parsed every warning on every frame the Source control view drew. And `Git::unstage(vec![])` ran `git reset -q --pathspec-from-file=-` with nothing on stdin, a plain reset that unstages everything (the UI never sends an empty list, but the method is public).
    - **Now:** `git::new_warnings` gives only the lines the last status didn't have; line-ending lines (`will be replaced by`) past the first 5 become `… and N more line-ending warnings like these`. `Status::unreadable` holds the folder counts, worked out on the worker thread when the status is read; `scm.rs` reads it. `Git::stage` and `Git::unstage` return at once for an empty list, with no job and no busy count.
    - **Measured (release, this machine):** `bench_git_status_50k` CPU ms per frame, median 0.81, 0.72, 0.86, max 9.10, 7.84, 8.86, status after 3.6 to 3.7 s; the last item's after-numbers on HEAD were median 0.84, 0.85, 0.84, max 9.33, 9.30, 7.93 (taken from its entry, not rerun). Within run-to-run noise; the benchmark's status has no warnings, so it doesn't exercise the warning path either way.
    - **Tests:** 398 pass, 33 ignored (none new; three extended). `status_warnings_are_counted_and_logged_once`: a set that grows by one line logs just that line, a line that goes logs nothing, 300 line-ending warnings log 5 and `… and 295 more`, and one more modified file then logs one line. `stage_and_unstage_any_number_of_paths`: empty Stage and Unstage send no job. `a_folder_past_max_path_is_a_warning_until_long_paths_are_on` and `unreadable_folders_have_a_row` read `Status::unreadable`. Clippy and fmt are clean.
  - **Fix, 2026-11-16: git never silently drops files or errors: any number of files staged, warnings kept, whole errors, and a diverged pull asks Merge or Rebase** (§4.31, ADR 0014 decisions 2, 3, 5 and 8 amended 2026-11-16; user study item tools-02, findings gap-2, gap-3 and junior-1, and junior-1's must-have of a pull with a merge or rebase choice).
    - **The faults** (found by testers, confirmed in the code): Stage and Unstage put every path on the command line, so staging all of 5,000 changes failed on Windows (155,060 chars, over 32,767; measured by the tester); git's stderr was read only on failure, so a successful `status` that warned `could not open directory '...': Filename too long` hid the files under that folder with nothing said; a failure kept its first three stderr lines, so a diverged `pull --ff-only` showed fetch noise and a hint while the `fatal:` line (the 11th) was lost; and Pull could only fast-forward.
    - **Now:** one `git::exec` runs every command and keeps stdout and stderr both ways; `git::run_env` (checkpoints, worktrees) keeps its old three-line error. Stage is `git add` and Unstage `git reset -q`, each with the paths on stdin (`--pathspec-from-file=- --pathspec-file-nul`, `GIT_LITERAL_PATHSPECS=1`); both have the option at git 2.25 (checked in git's docs at the v2.25.0 tag), and `reset` needs no commit, so the `rm --cached` fallback is gone. `Status::warnings` holds status's stderr lines; `Git::poll` logs them to Output › Git when the set changes; Source control shows `Git couldn't read 1 folder (Filename too long). Files under it are not listed.` per reason, and on Windows **Turn on long paths for this repository** (asks, then `git config core.longpaths true`, then refreshes). A failed action logs all it wrote and shows `git: {line} See Output › Git.` (`git::why`: first `fatal:`/`error:` line, else the last non-`hint:` line, else stdout's last). Pull on a branch with an upstream runs `git fetch`, counts with `rev-list --left-right --count HEAD...@{upstream}`, and when both sides have commits sends `GitEvent::Diverged`: a sheet `main and origin/main have diverged (2 and 3 commits).` with Merge (`pull --no-rebase --ff`), Rebase (`pull --rebase`) and Cancel; else `merge --ff-only @{upstream}`. A merge or rebase that stops on conflicts says so, and the tools-01 banner takes over. The auth fallback to a terminal is kept.
    - **Measured (release, this machine), before → after:** `bench_git_status_50k` CPU ms per frame, median 0.70, 0.91, 0.78 (three runs on HEAD) → 0.84, 0.85, 0.84; max 8.75, 9.50, 8.91 → 9.33, 9.30, 7.93; status arrived after 3.7 to 3.9 s both ways. Within run-to-run noise: the view's only new per-frame work is a scan of an empty warnings list.
    - **Tests:** 398 pass, 33 ignored (7 new: `stage_and_unstage_any_number_of_paths` (real git, 705 untracked paths of up to 50 chars, over 35,000 chars as a command line, staged and unstaged in one action each with and without a commit; names with a space, non-ASCII, a leading `-`, and `[a]1.txt` taken literally, not as a pattern), `a_diverged_pull_asks_and_then_merges_or_rebases` (two clones of a bare repository: plain `pull --ff-only` fails; Pull sends `Diverged {main, origin/main, 2, 3}` with no error and HEAD unchanged; Rebase ends linear with the remote's commits; Merge, with `pull.ff=only` set, ends with one merge commit; a behind-only Pull fast-forwards with no question; a conflicting rebase says it stopped and shows the banner), `a_folder_past_max_path_is_a_warning_until_long_paths_are_on` (Windows only: a folder made through a `\\?\` path over 300 chars with `core.longpaths=false`; the warning reaches `GitEvent::Log` and `Status::warnings`, the file isn't listed, and after `long_paths()` it is), `the_error_line_is_the_one_that_says_why` (junior-1's pull stderr, a rejected push, a hook, stdout only, nothing), `status_warnings_are_counted_and_logged_once`, `unreadable_folders_have_a_row` (headless egui: the long-paths pill on Windows only, none for another reason) and `the_diverged_pull_sheet_words`). Clippy and fmt are clean.
    - **Not checked:** the new rows and sheets were not looked at in the running app (the headless tests read them through AccessKit); a hook's stderr on success was not tried with a real hook; a git that speaks another language was not tried.
  - **Fix, 2026-11-16: the conflict banner names a pull's branch, and an aborted merge's message leaves the box** (§4.31, ADR 0014 decision 3 amendment of 2026-11-16 extended; review follow-up to user study item tools-01).
    - **The faults** (found by a review, checked with real git in scratch repos): after a conflicting `git pull --rebase` in a clone the banner said `Rebasing main onto origin`, because `for-each-ref --points-at` also lists the symbolic `refs/remotes/origin/HEAD`, whose short name sorts first; after a merge-mode `git pull` it said `Merging main into main`, because `MERGE_MSG` reads `Merge branch 'main' of <url>`; after Abort the message box kept the merge's subject, so the next ordinary commit could take it; a conflicted file closed as the only tab and opened again with no git refresh in between showed no bands (the cache key, path, revision and git generation, matched the new buffer at revision 0; the change gutter's cache had the same hole); Accept on a block that ended the file with no line break took off every trailing line break of the kept side, not just one; and Stage hunk on a conflicted file still said it wasn't in the index.
    - **Now:** symbolic refs are left out (`%(symref)` in the format), so the banner says `Rebasing main onto origin/main`. A pull's merge shows `Merging main of origin into main`: the url is matched against `remote.*.url` (one `git config --get-regexp` call, only while such a merge is stopped; trailing `/` and `.git` ignored), else its last part is shown. The box remembers the message it put in and clears it when the merge is no longer in progress and the text is unchanged; edited text stays. Both caches are reset when no tab is active. `git::accept` strips exactly one line break. Stage hunk on a conflicted file says `{name} is in conflict: resolve it, then mark it resolved with + in Source control.`
    - **Tests:** 391 pass, 33 ignored (1 new: `a_conflicting_pull_names_the_remote_branch`, real git in a clone, both pull modes; extended: `merge_name`'s `of <url>` forms in the parser test, a kept blank line at the end of the file with LF and CRLF, and `the_banner_and_a_merge_commit` checks the box empties after an abort and keeps edited text). Clippy and fmt are clean. Not covered by a test: the cache reset and the Stage hunk message (the App can't be built in a test). Not measured: no per-frame path changed beyond two assignments when no tab is open.
  - **Fix, 2026-11-16: a merge, rebase, cherry-pick or revert conflict can be resolved, finished or aborted from the UI** (§4.31, ADR 0014 decisions 3 and 5 amended 2026-11-16; user study item tools-01, finding junior-1, and the merge-message part of junior-1's commit nits).
    - **The fault** (found by a tester, confirmed in the code): the Conflicts rows had no button, Commit stayed disabled with nothing staged, Stage hunk on a conflicted file said it wasn't in the index, nothing read `MERGE_HEAD` or `MERGE_MSG`, and there was no abort, so a merge could only be finished in a terminal, with nothing on screen saying the repository was merging.
    - **Now:** `git::Status::progress` (`Progress::{Merging, Rebasing, CherryPicking, Reverting}`) is read with each status refresh from the files git keeps, found once with `rev-parse --git-path` (`GitPaths`); a rebase's target takes one `for-each-ref --points-at` call while rebasing. Source control shows a banner above the message box with Abort (asks), Continue (rebase, cherry-pick, revert; once no conflict is left) and Skip (rebase; asks), run as `Job::Step` with `GIT_EDITOR=true`. Each Conflicts row has `+` (`Job::Resolve`: `git add`, or `git rm` for Delete file), which asks when markers are left (`git::marker_count` over the open tab's text, else the disk's; a dirty tab must be saved first) and asks Keep or Delete for `DU`/`UD`. While merging, an empty message box takes `MERGE_MSG` without `#` lines once per merge, and Commit works with nothing new staged once no conflict is left. In the editor, a file git lists as conflicted gets tinted bands (`Decorations::bands`, from `git::conflict_blocks` and `conflict_bands`, redone when the text or the git generation changes), and five new commands, Accept current/incoming/both change and Next/Previous conflict (palette and Git menu, no default keys), use `git::accept`: one `ChangeSet`, so one undo step, with the block's own line breaks. Every new git call goes through `run_env_with`, so an untrusted folder runs none, and the new commands ask the trust question there. No new crate and no `unsafe`.
    - **Checked in the app** (debug build, scratch config and state, `--screenshot`): a repository mid-merge showed `Merging feature/discount into main`, `Resolve the conflicts, then commit.`, Abort, the merge message in the box, Commit disabled, and the conflict block in `cart.js` with green and indigo bands. Clicks and the sheets were not driven by hand.
    - **Measured (release, this machine), before → after:** `bench_code_view` keystroke median/p95/max at 100,000 lines 0.24/5.22/5.44 ms → 0.20/4.48/5.14 ms, idle 0.15 → 0.12 ms median, scroll 0.40 → 0.35 ms median (no band in the benchmark file: this is the cost of the empty check, within run-to-run noise); `bench_git_status_50k` max frame 10.74 → 10.54 ms, median 0.90 → 0.84 ms, status arriving after 3.6 → 3.7 s (the extra `rev-parse` runs once per folder).
    - **Tests:** 390 pass, 33 ignored (4 new: `conflict_blocks_two_way_diff3_crlf_and_malformed` (two-way, two blocks, diff3, CRLF, a block ending the file with no line break, non-ASCII, three malformed blocks and a restart, the bands' lines), `a_conflicting_merge_is_resolved_or_aborted` (real git through the worker: the banner's names, accept incoming, Mark resolved, a commit with `MERGE_MSG`'s message and two parents, then `merge --abort` back to the same HEAD), `a_rebase_and_a_cherry_pick_continue_after_a_conflict` (`Rebasing feature/discount onto main (step 1 of 1)`, Continue finishing within the 30 s bound; `Cherry-picking {hash}`, Continue), and `scm::tests::the_banner_and_a_merge_commit` (headless, AccessKit: which banner buttons show and are enabled, Commit enabled for a resolved merge with nothing staged, the message filled once)). Clippy and fmt are clean. Not covered by a test: the App's sheets and `conflict_command` (the App can't be built in a test), and a revert, which shares the cherry-pick path.
  - **Fix, 2026-11-16: one window owns a folder's session, so two AtomaCode windows can't write over each other's unsaved work** (§4.22, §4.19, ADR 0007 decision 4 amendment of 2026-11-16; user study item agent-03, findings senior-2 and the lock part of gap-2).
    - **The fault** (found from the code by a tester, not reproduced): `session.rs` had no lock; two windows on one folder both wrote its one session every 2 s and on quit, and with hot exit neither asked, so the last to quit wrote over the unsaved edits the other had kept.
    - **Now:** `session::lock(state, folder) -> Result<Lock, Held>` takes an exclusive `File::try_lock` on `sessions/<hash>.lock` (the session's hash, so spellings of one folder share it) and writes the pid into it. `App::open_folder` (start-up, Open folder, recent folder) releases the old folder's lock after its session is written and takes the new one's. A window that finds it held (`App::session_shared`) still opens the folder, but `restore_session` drops the unsaved texts (tabs reopen from disk), `session()` returns nothing so neither the periodic writer nor quit writes the session or `last-folder.json`, and `App::hot_exit` (`session::hot_exit(setting, held_elsewhere)`) is off, so quitting dirty opens the quit sheet (`app::quit_asks`). It says so once: an Output warn row and the status `{folder} is open in another AtomaCode window, so this one won't keep unsaved edits for next time.` A lock that can't be made (a state folder that can't hold it, locks unsupported) is a `Lock` with a `problem`, logged once per process; the window behaves as before. No takeover when the first window closes; opening the folder again takes the lock. `session::lock_holder(state, folder)` (a shared-lock probe) is there for user study item edit-31 and not used yet. No new crate and no `unsafe`: `File::try_lock` is in std since Rust 1.89. Opening another folder already refused while files were dirty, so the folder-switch half needed no change. There is no `--wait` window yet (edit-06), so nothing skips the lock.
    - **Manual two-process check (2026-11-16, debug build, scratch `ATOMACODE_STATE_DIR` and `ATOMACODE_CONFIG_DIR`):** window A opened a folder and wrote its session; the session and `last-folder.json` were deleted while A ran; window B on the same folder (`--screenshot`) showed the status and the Output row and quit without writing either file. With A stopped, window C alone wrote both. Then, with a session holding unsaved text for `main.lua` and A running, B opened `main.lua` from disk, not dirty, and the session still held the unsaved text after B quit.
    - **Measured:** nothing else; the lock is taken when a folder opens, not per frame.
    - **Tests:** 386 pass, 33 ignored (4 new: `a_folder_has_one_lock_whatever_its_spelling` (a second handle in the same process is refused while the first lives, also for `C:\GAME` against `C:/game` on Windows, and gets it after the drop; `lock_holder`; another folder unaffected; the pid in the file), `a_lock_that_cant_be_made_is_a_problem_not_held`, `hot_exit_only_where_the_lock_is_not_held_elsewhere`, and `quitting_dirty_asks_where_another_window_owns_the_session` (app: a real held lock makes quitting with a changed file ask)). `tasks::tests::a_rust_file_is_built_and_run` failed once under load and passed on the rerun. Clippy and fmt are clean. The App's wiring in `open_folder`, `restore_session` and `handle_close_request` has no headless test (the App can't be built in a test); it was checked by the two-process run above, and the quit sheet in the second window was not driven by hand.
  - **Fix, 2026-11-16: worktree Remove, after its review: the question names its thread, and a deleted subfolder takes its worktree with it** (§4.35, ADR 0016 amendment agent-02, follow-up; review of user study item agent-02).
    - **The faults** (found by review from the code): the Remove sheet kept only its count, and its answer acted on whatever thread was shown then. The main window still takes clicks while the sheet is up in the agent window, so opening another folder could bring back that folder's worktree thread, and `Remove worktree` would have force-deleted it, with the old thread's count (perhaps `Everything in it has been applied.`). Opening a folder didn't drop the question. Also: a thread opened in a subfolder works in `<worktrees>/<id>/<sub>`; with only that subfolder deleted by hand, Remove ran only `git worktree prune`, which keeps the record while the root exists, and the rest of the worktree stayed on disk with nothing pointing at it.
    - **Now:** `PanelEvent::ConfirmRemoveWorktree` and `App::confirm_worktree` carry the thread's id, and `AgentPanel::remove_worktree_confirmed(id, apply)` removes nothing unless the shown thread has it, saying `Another thread is shown now, so no worktree was removed`. `App::open_folder` drops an open Remove or Reject question (Reject's answer is by item index, so it had the same fault). `worktree::remove`, when the thread's folder is missing, looks up the linked worktree holding it in `git worktree list --porcelain` (never the main one) and removes it with `--force` if its root still exists. Docs: the USER_GUIDE says Apply and Remove are off during a turn (not that they wait); KNOWN_ISSUES gains the UI-thread snapshot pause and the `core.autocrlf=true` line-ending limit. Remove's full snapshot is kept: a `git diff --name-only` count would leave out untracked files, the new files an agent makes.
    - **Measured:** nothing; not in a per-frame path.
    - **Tests:** 382 pass, 33 ignored (none new; two extended: `worktree_apply_moves_its_base_and_remove_asks_first` checks that an answer about another thread removes nothing and applies nothing, and `a_worktree_deleted_by_hand_is_forgotten` deletes only a subfolder thread's folder and checks the worktree and git's record are gone). `tasks::tests::a_rust_file_is_built_and_run` failed once under load and passed on the rerun. Clippy and fmt are clean. The App's sheet and `open_folder` wiring has no headless test and was checked by reading the code, not driven.
  - **Fix, 2026-11-16: worktree threads: Apply to folder works every time, and Remove asks before deleting un-applied work** (§4.26 worktree strip, §4.35, ADR 0016 amendment agent-02 of 2026-11-16; user study item agent-02, two gap-1 findings).
    - **The faults** (found by a tester's replay, confirmed from the code): `worktree::apply` diffed the worktree's first base against now every time and the base never moved, so the second Apply re-sent the first one's hunks and `git apply` refused them. `Remove` ran `git worktree remove --force` on the first click, deleting work never applied.
    - **Now:** `worktree::apply` returns the snapshot it applied with the file count; the thread keeps it in its file (`Meta::worktree_applied`, `Thread::set_applied`), and Apply and Remove measure from `Meta::worktree_from` (that, else `worktree_base`, so old thread files work). With nothing new, Apply says `Nothing new to apply since the last Apply`. `Checkpoints::snapshot` now reads the thread's ref each time instead of keeping its own last commit (same number of git runs: the ref and its tree in one `rev-parse`), so the agent session's next checkpoint chains on the applied snapshot and git keeps it. Remove counts the files not applied (`worktree::unapplied`, a snapshot and `diff-tree --name-only`) and asks in the agent window (`app::remove_worktree_sheet`): `Remove worktree` (danger), `Apply, then remove` (only when something isn't applied), `Cancel`; Enter answers nothing. A worktree folder deleted by hand: Apply says `The worktree is gone`, Remove forgets it without asking. Both do nothing during a turn, and ask the trust question in a folder that isn't trusted. A failed snapshot opens no sheet and removes nothing.
    - **Measured:** nothing. Apply and Remove run on a click, not per frame; a snapshot makes the same number of git calls as before.
    - **Tests:** 382 pass, 33 ignored (4 new: `worktree_apply_moves_its_base_and_remove_asks_first` (headless panel: three Applies, the base saved in the thread file, Remove's question and nothing removed, `Apply, then remove`, `Remove worktree`, a running turn, an untrusted folder, a folder deleted by hand); `a_worktree_deleted_by_hand_is_forgotten`; `the_applied_worktree_base_round_trips` (and an old file without the field); `the_remove_worktree_question_counts_and_ignores_enter`). `a_worktree_applies_back_and_is_removed` is extended: apply, edit, apply again, the main folder has both, a third Apply sends nothing, a session's checkpoint opened before the Apply chains on the applied one, the old base no longer applies, and a main-folder conflict changes nothing. Clippy and fmt are clean. `App`'s sheet wiring (the event, the gate on shortcuts, the answer) has no headless test and was checked by reading the code, not driven.
  - **Fix, 2026-11-16: the conflict sheet, after its review: it is modal for keys and the close button too** (§4.19, ADR 0007 decision 5 amendment of 2026-11-16, follow-up; review of user study item agent-01).
    - **The faults** (found by review from the code): shortcuts still ran while the sheet was up, as `egui::Modal` blocks only the pointer and `shortcuts()` didn't count the sheet among the open modals. Ctrl+W on the dirty tab drew the unsaved sheet with it, Ctrl+Shift+P opened the palette over it, and F5 or Ctrl+S replaced its pending answer, so a run's sheet became a plain save and `Not run` was never said. Ctrl+S in the main window moved a sheet from the agent window there and lost an open Compare. With hot exit off, the close button opened the quit sheet over it. No data was lost: those saves were still checked. Also: a single deleted file from Save all or the quit sheet was titled `changed on disk since you started editing it`, and the tag said `Changed on disk` for a deleted file; every Ctrl+S read the file twice, not only with format on save; and the agent window's Save drew its sheet there only when the pane spelled the path as the tab did.
    - **Now:** `shortcuts()` returns while `disk_conflict` is set. A close request with the sheet up is cancelled and opens no quit sheet (`App::ask_quit`); with hot exit on, quitting goes on as before and the session keeps the unsaved text. `ask_conflict` leaves a pending sheet as it is and says `Answer the question about {name} first` (a toolbar button in the main window still reaches it while the sheet is in the agent window). The title and tag come from `app::conflict_title`: one deleted file reads `{name} was deleted on disk.` in every form, and the tag is `Deleted on disk` when every file in it was deleted. Ctrl+S checks before the formatter only when format on save will run; otherwise `save_active`'s own check is the only read. The agent window's Save marks the sheet it raised (none before, one after) for that window, whatever the path's spelling.
    - **Tests:** 378 pass, 33 ignored (1 new: `the_conflict_sheet_names_a_deleted_file_as_deleted`). Clippy and fmt are clean. The shortcut gate, the close request and the agent window's sheet are in `App`, which has no headless test, so they were checked by reading the code, not driven. Not in the per-frame path, so no benchmark.
  - **Fix, 2026-11-16: block comments, after their review: two comments are not one, and an opener is refused too** (§4.29, ADR 0020 amendment of 2026-11-16, follow-up; review of user study item edit-01).
    - **The faults** (found by review from the code; each is a new test case): text counted as one block comment whenever it started with the opener and ended with the closer. Shift+Alt+A over the lines `/* header */`, `int x;`, `/* footer */`, or Ctrl+/ on `/* a */ .x { } /* b */` or `<!-- a --> <p/> <!-- b -->`, unwrapped them to `header */ … /* footer` and broke the file. Shift+Alt+A on `a */ /* b`, selected inside `/* a */ /* b */`, took the markers around it off the same way. And a line holding only an opener, such as `/* start`, the first line of a comment that ends further on, was wrapped to `/* /* start */`, which closes that comment early.
    - **Now:** `editing::wrapped_in` doesn't count text with another opener or closer between its own as one comment, and Shift+Alt+A doesn't take off the markers around a selection that holds one. Such text is then refused like any text to wrap that holds a marker: the refusal (`editing::nested`) now covers the opener as well as the closer, with the same status, `Not commented: the text already holds /*, and block comments don't nest.` The Edit menu's Toggle block comment queues its Shift+Alt+A through `CodeView::queue_block_comment`, so the menu and the key can't drift apart.
    - **Tests:** 371 pass, 33 ignored (none new; three extended: `block_only_languages_wrap_each_line` and `block_comment_wraps_the_selection` with the cases above, and `queued_events_run_like_keys` with the menu's block comment). Clippy and fmt are clean. Not touched in the per-frame path, so no benchmark.
  - **Fix, 2026-11-16: saves never write over a file that changed on disk** (§4.10, §4.19, ADR 0007 decision 5 amendment of 2026-11-16; user study item agent-01, findings gap-1, gap-2 and senior-2).
    - **The fault** (found by three testers, confirmed from the code): `write_buffer` wrote whatever the buffer held, and `on_disk_changed` set the dirty buffer's hash to the new bytes, so the text's base was lost. Ctrl+S, Save all, the quit sheet's Save, auto-save, the agent window's Save and the save before Run, Build, Debug and the tests wrote over an agent's or another program's edit without a word, also when the watcher never reported it.
    - **Now:** a buffer keeps `base`, the hash of the disk bytes its text is based on (open, reload, Reload and discard, save, Keep mine, restore), apart from the hash last seen. Each of those saves reads the file first (`Editors::check`); a changed or missing file is not written, its tab shows the banner, and the conflict sheet asks (`app::conflict_sheet`): Overwrite, Compare (`app::compare_window`, the disk against the buffer through `diff::unified`), Reload and discard, Cancel. Save all and the quit sheet check every file before writing any, and list the conflicts with Overwrite all, Save the others, Cancel (`SaveAll`, `save_all(skip)`). Tidying and format on save run only after the check. Run, Build, Debug and the tests stop and go on after Overwrite or Reload (`Then::Run`); Cancel says `Not run: {name} changed on disk`. Auto-save skips the file and shows the banner. A sheet raised from the agent window is drawn there. Enter doesn't answer the sheet (`choice_sheet`, which `sheet_with` now uses for its two buttons). A file that can't be read is saved as before, with a status saying it couldn't be checked; Save as and the agent's own writes are not checked. Retry on the NOT SAVED banner checks too, and shows CHANGED ON DISK instead of writing.
    - **Seen:** the three sheet variants and the Compare window were drawn in the real app through `--screenshot` with a temporary start-up switch (removed before the commit).
    - **Not done** (KNOWN_ISSUES): the check and the write are two steps, so a write between them is still lost; the banner's Compare, clearing on return to the base, the agent Code column's strip and watcher overflow are user study item edit-27.
    - **Measured:** nothing. The change adds a file read to each save and touches no per-frame path, so no benchmark was run.
    - **Tests:** 377 pass, 33 ignored (6 new: `a_save_never_writes_over_a_change_on_disk` covers an unreported and a reported change, no tidying or undo step on a refused save, CRLF bytes, Keep mine then save, a file now holding the text, a deleted file recreated by Overwrite, Compare's texts and Reload and discard; `auto_save_skips_an_unreported_change_and_shows_it`; `save_all_writes_nothing_while_a_file_conflicts` with Save the others and Overwrite all; `a_restored_tab_still_conflicts_with_a_changed_file`; `the_save_before_a_run_stops_on_a_change_on_disk` (the gate `save_first` the runs return on; `App` itself has no headless test, so the sheet's answers and the runs going on were not driven); `enter_never_overwrites_a_file_that_changed_on_disk` for the single, list and Compare forms). Clippy and fmt are clean.
  - **Fix, 2026-11-16: Ctrl+/ uses the file's own comment syntax, block comments included; Shift+Alt+A toggles a block comment** (§4.29, ADR 0020 amendment of 2026-11-16; user study item edit-01).
    - **The fault** (found by two testers, confirmed from the code): any file type outside a short table got Luau's `--` (`apply_language`'s `_ => "--"`). Ctrl+/ in HTML, CSS, Markdown, Makefiles, `.S`, `.asm`, `.ld` and every unknown type wrote `-- ` and broke the file. Only `comments.lineComment` was read, and HTML, CSS and Markdown have block comments only.
    - **Now:** a view carries `editing::Comments`, an optional line token and an optional block pair (`CodeView.comments`, was `comment: String`). They come from an extension's language configuration (`comments.blockComment` is read too, `ext::comments`), else from the built-in table (`editor::builtin_comments`), which matches file names (`Makefile`, `Dockerfile`, `CMakeLists.txt`, `.gitignore`, `.env`) as well as extensions and tells `.S` (C preprocessor, `//`) from `.s` (GNU as, `#`). `[lsp.<name>] comment` still wins for the line token. With a line token Ctrl+/ works as before. With a block pair only, it wraps each non-blank line at its indentation (`/* a */`), or unwraps them all; when only some are wrapped, the others are wrapped too (`editing::toggle_line_blocks`). A file type with neither is left as it is, and the status bar says `AtomaCode doesn't know how a.xyz comments. Install its language extension.`
    - **Shift+Alt+A** (`toggle_block_comment` in the registry, the Edit menu and the palette; the key is the code view's, like Ctrl+Z): wraps each selection in the block pair, or unwraps one that is a comment or sits in one; a caret gets an empty comment with the caret inside, and in one it is removed (`editing::toggle_block_comment`). Text that already holds the closer (`*/`, `-->`) is refused with a status, as comments don't nest. Each is one undo step. egui also sends the letter of an Alt shortcut as text; the view drops it after Shift+Alt+A.
    - **Not done:** HTML's `<style>` and `<script>` get `<!-- -->` too, as the code view keeps token classes, not grammar scopes (KNOWN_ISSUES). No settings key for a block pair: `[lsp.<name>] comment` sets the line token only.
    - **Measured** (release, `bench_code_view`, one run each, same machine): before, keystroke median 0.17 to 0.23 ms, p95 0.68 to 4.52 ms; after, median 0.17 to 0.19 ms, p95 0.75 to 4.53 ms, for 1k to 100k lines [measured]. No change beyond noise.
    - **Tests:** 371 pass, 33 ignored (4 new: `block_only_languages_wrap_each_line` covers CRLF, indentation and trailing spaces, mixed lines, multi-caret, a nested `*/` refused, one undo step and a selection ending at column 0; `block_comment_wraps_the_selection`; `built_in_comment_syntax` for Makefile, x.mk, a.S, a.s, a.asm, a.ld, a.css, a.html, unknown types and more; `ctrl_slash_uses_the_files_syntax` through the view, with the status note). The registry, extension and grammar tests now check the block pair, and the view's key test covers Shift+Alt+A with egui's extra letter. Clippy and fmt are clean. In one of three full runs `a_grammar_colours_the_view_and_follows_edits` (not touched) failed with an index out of range at its first span check; it passed alone and in the two later runs. A guess, not checked: the per-frame lexing budget ran out under load.
  - **Fix, 2026-11-16: the B6 Changes card, after its review: late reports, outside writes, the bin, command files** (ADR 0016, amendment B6 follow-up of 2026-11-16; review of user study item B6).
    - **The faults** (found by review from the code; the first is reproduced by the new test): (1) other threads' reports were passed on only after each session was polled, so when thread A's turn end and thread B's report of a file both had edited came in one poll, A's row was A's own and Restore all on A put back B's edit; the docs said such a file showed as not attributed. (2) A file AtomaCode wrote for the thread stayed its own when something else wrote over it during the turn. (3) Reject file on a not-attributed new file deleted it for good, and the Files tree's New file wasn't the user's. (4) Every file the agent's commands changed was out of Restore all's reach, so with one thread it did less than before B6.
    - **Now:** (1) a thread remembers its last Changes item and when the turn ended; a report of another writer within 10 s marks that file's rows `shared` (`Thread::touched_by_other`, `FileChange::shared`). (2) `checkpoint_changes` makes a row not attributed when the checkpoint's after differs from AtomaCode's write, or from the thread's last whole-file diff (line ends aside). (3) a not-attributed new file goes to the Recycle Bin (`agent_ui::to_bin`, through `fileops::trash`), and its sheet says so; `App::files_changed` counts the Files tree's create, rename, move, copy and delete, and Save as, as the user's writes, and a folder covers the files under it. (4) not-attributed rows no one else is known to have touched are *unclaimed* (`FileChange::unclaimed`); Restore all shows while one is left, and its sheet names them with an unticked `Also put back` checkbox, or asks about them alone when none of the thread's own are left (`EVERY_FILE`, `app::sheet_with`). Enter doesn't confirm that.
    - **Source control's Discard hunk** edits the buffer and the user's save writes it, so it already counted as the user's.
    - **Not done:** an outside write during the turn after a snippet diff isn't seen (KNOWN_ISSUES). The new sheet was drawn only headlessly (`enter_confirms_a_sheet_only_when_it_may` draws its extra content); the agent window can't be screenshotted.
    - **Measured** (release, `bench_transcript_2k_items`, three runs each, same day): before, median 0.15 to 0.16 ms, p95 0.32 to 0.36 ms, max 0.61 to 0.73 ms a frame; after, median 0.15 to 0.17 ms, p95 0.30 to 0.33 ms, max 0.59 to 0.62 ms [measured]. No change beyond noise.
    - **Tests:** 367 pass, 33 ignored (1 new, `a_report_heard_as_the_turn_ends_still_counts`: A active, B parked, A's turn end and B's report in one poll, Restore all leaves B's edit; `restore_all_takes_back_only_this_threads_changes` now also checks the sheet's unclaimed names, that a confirmed Reject file sends the user's new file to the bin, and that the unclaimed choice puts back the command's file only; `checkpoint_rows_are_attributed_to_the_thread` now covers overwritten writes, whole-file diffs, a folder the user renamed and a late report). Clippy and fmt are clean.
  - **Fix, 2026-11-16: the Changes card, Reject and Restore all act only on the thread's own changes** (ADR 0016, amendment B6 of 2026-11-16; user study item B6).
    - **The fault** (found by a tester from the code and a replay of the git commands, confirmed by review): a turn's Changes rows were the whole diff of its two checkpoints, which hold every writer's changes. With two threads in one folder, or the user editing, Restore all on one thread put back the other thread's edits and the user's saves, and deleted a file the user made during the turn. The confirm sheet called that file the agent's.
    - **Now:** each row is sorted when the turn ends (`thread.rs`, `checkpoint_changes`). It is the thread's own when AtomaCode wrote it for the thread, or the thread's tool calls name it (a diff, or the location of an edit, delete or move), and no one else touched it during the turn. It is left out when only another thread or the user touched it. Anything else, such as a shell command's files, is listed under `Changed during this turn, not attributed` (`FileChange::attributed`).
    - **Who else wrote what:** once a frame, the agent panel tells each live thread what the others wrote or reported (`Thread::take_touched`, `touched_by_other`) and what the user wrote through AtomaCode: saves, Replace all, rename edits (`Editors::take_user_writes`) and the panel's own rejects.
    - **Restore all** puts back only the thread's own files, and its status names what it left and why (changed since the turn, or not attributed). **Reject file** on a not-attributed row asks with its own words; **Reject hunk** is off there. The "changed since the turn" check is unchanged.
    - **Old threads:** a checkpoint row AtomaCode didn't write loads as not attributed.
    - **Not done:** a user's change in another program, the Files tree or Source control counts as not attributed, not as the user's. The agent window can't be screenshotted (`--screenshot` captures the main window), so the card was drawn headlessly in the test only, not looked at.
    - **Measured** (release, `bench_transcript_2k_items`, three runs each, same day): before, median 0.15 ms, p95 0.29 to 0.30 ms, max 0.59 to 0.60 ms a frame; after, median 0.15 ms, p95 0.30 ms, max 0.59 to 0.60 ms [measured]. No change.
    - **Tests:** 366 pass, 33 ignored (5 new: `restore_all_takes_back_only_this_threads_changes`, two threads and the user in one git folder, where A's Restore all puts back only A's file and B's edits, the user's save and the user's new file stay, an unattributed new file asks first, saying so, and its hunk is refused; `checkpoint_rows_are_attributed_to_the_thread`; `rows_saved_before_attribution_load_conservatively`; `path_keys_ignore_how_a_path_is_spelled`; `restore_summary_names_what_it_left`). Clippy and fmt are clean.
  - **Fix, 2026-11-16: a path's last change in a batch wins, and the ignore files above the folder apply to the watcher** (ADR 0007, amendment of 2026-11-16 amended; review of user study item B5).
    - **The faults** (found by review, worked out from the code, not reproduced in the app): `FileIndex::on_changed` checked each change against the entries as they were before the batch, and one UI batch of 1,000 can hold the same path twice from several watcher batches. A file made and removed in one batch went in; a file removed and written again came out. AtomaCode's own staged save (`files::write_atomic`) can do the first: the watch thread stats `.name.atomacode-tmp` while it exists, and its removal comes in the next batch, so the temp file could show in Go to file after Ctrl+S until the next walk. Separately, `files::Rules` read the ignore files from the open folder down only, where Go to file's walk also reads those of every parent folder and their `.git/info/exclude`: in one package of a monorepo, a build writing into a `dist/` the repository's root `.gitignore` names added each file to Go to file and asked git to refresh on every batch.
    - **Now:** `on_changed` applies a batch in order: new entries wait in a map by path, so a later removal of the file or of a folder above it takes them out, and removed old entries are only marked, so a later write unmarks one. A folder whose entries were marked in the same batch and then seen again as a folder walks again, as what it holds is unknown. `Rules::new` reads the `.gitignore` and `.ignore` of each parent folder once (nearest last, so the folder's own files win) and the `.git/info/exclude` of each parent folder holding a `.git`, as `index::walker` does with `WalkBuilder::parents` and `require_git(false)`.
    - **Measured** (release, `bench_watcher_burst_250k_index`, one run each, same day): before, UI thread median 2.62 ms, max 4.92 ms a frame, 249 ms in the index; after, median 2.74 ms, max 3.57 ms, 259 ms in the index [measured]. Within the run-to-run spread recorded below.
    - **Tests:** 361 pass, 33 ignored (2 new: `a_paths_last_change_in_a_batch_wins`, a staged save's temp file made and removed in one batch, a file removed and written back, a new file in a folder that then goes, a folder that goes with one file written back, a folder gone and back that walks; `watcher_rules_read_the_ignore_files_above_the_folder`, a folder two levels inside a repository whose root `.gitignore`, a parent `.ignore` and `.git/info/exclude` apply, the folder's own `!keep.log` winning, and the same files as the walk lists). Only the known flaky `tasks::tests::a_rust_file_is_built_and_run` failed in one full run and passed alone and in the next full run. Clippy and fmt are clean.
  - **Fix, 2026-11-16: a burst of changes on disk no longer freezes the window; `[files] exclude` and `watcher_exclude`** (ADR 0007, amended 2026-11-16; user study item B5).
    - **The fault:** every changed path, ignored ones too, went through the UI thread in one frame: Go to file's index scanned all its paths for each (`any` for a new file, `retain` for a removed one), `Watcher::drain` sorted the whole batch, `Editors::on_disk_changed` and Search's stale check scanned the batch per open tab or result, and the language-server watcher statted each match. A tester's pnpm install on a 250,000-file monorepo froze the window for about 6 minutes, and a branch switch adding thousands of files for 20 to 25 s [measured by the tester]. There was no setting to keep folders out, and `.git` and `node_modules` showed undimmed.
    - **The watcher's own thread** (`files::Watcher`, `Rules`, `sort_path`): `notify` hands the paths to it; it drops repeats, stats each path once and sorts it: dropped when inside `[files] watcher_exclude` (before the stat) or inside `.git` other than the files `git status` reads (`.git/HEAD`, `.git/index` and the rest at the top, `.git/refs/…`, `.git/info/exclude`); otherwise `Listed`, `Hidden` (`[files] exclude`), `Ignored` (each folder's `.gitignore` and `.ignore`, read once and again when it changes, `.git/info/exclude` and the global excludes file; nothing inside an ignored folder comes back, as in git) or `Git`. Each folder's ignore files are read only on the way to a path that is not ignored yet.
    - **The UI thread** takes at most 1,000 changes a frame (`files::CHANGES_PER_FRAME`) and asks for the next frame while more wait. Go to file's index (`FileIndex::on_changed`) uses only `Listed` ones: a binary search each (its entries stay sorted by path), then one pass that takes removed files and folders out and puts new files in at their places (found by binary search, so the pass compares no strings). Entries are boxed so the pass moves 8 bytes each. A new file goes in at once instead of starting a walk; a changed ignore file, or a new folder with nothing listed under it (one moved in), walks again, and a change during a walk walks once more after it (before, it could be missed). Open tabs and Search's results look the batch up in a hash set. Git's refresh is asked for only when a path is not `Ignored`. The language servers get `Kind` from the thread instead of a stat, and no `.git` files.
    - **Settings** (`[files]`, Settings › Files, a new page after Saving): `exclude` (default `**/.git`) leaves globs out of the Files tree, Go to file and Search; `watcher_exclude` (default `**/node_modules/**, **/target/**`: package managers and builds write there by the thousand and nobody edits by hand; `dist` is left watched, since built output is often opened to read) is not followed. Comma-separated, `.gitignore` syntax, as Search's fields; a folder glob covers what is inside. A folder's own file sets them without trust (they run nothing). A bad glob is an error in Output and the value before it stays. A change applies at once: the watcher restarts, the tree is read again and Go to file walks again.
    - **Files tree:** `.git` and `node_modules`, and everything in them, are drawn in text.muted when shown.
    - **Measured** (release, `bench_watcher_burst_250k_index`, new; 250,000 files in the index, 40 open tabs, 100,000 changes: half under an ignored `node_modules`, then edits, new files and removals of indexed files) [measured, five runs of the final code]:
      - UI thread now: 100 frames of 1,000; median 2.6 to 2.7 ms, max 2.92 to 3.95 ms a frame; 261 to 267 ms in all, of which 243 to 247 ms in the index. With 2,000 a frame it was median 4.2, max 5.5 ms, hence 1,000. Without the boxes the pass moved 80 bytes an entry: median 8.0 to 8.4 ms, max 9.4 to 10.8 ms (and 4.6 / 10.3 ms with a reused second buffer).
      - UI thread before (the old `drain`, `FileIndex::on_changed` and `Editors::on_disk_changed`, copied into the benchmark, files on disk for its stats): 13.7 to 14.0 s for the first 400 changes, in one frame; linear in the changes, so about 58 minutes for the 100,000 [extrapolated, not run].
      - The watcher's thread: 2.0 s for the 100,000 paths with `watcher_exclude` empty, 1.55 to 1.63 s with the default (half of them dropped before their stat). Off the UI thread.
      - Go to file's ranking (`bench_rank_50k_paths`) pays for the boxes, one more pointer per entry: over 13 runs, median 2.4 to 3.4 ms, p95 4.5 to 6.3 ms, max 4.9 to 7.6 ms, and one run at 5.1 / 7.5 / 8.0 ms that failed the 8 ms gate's assert; at HEAD, 3 runs the same day gave 2.07 to 2.38, 3.6 to 4.0 and 4.0 to 4.2 ms, and the unboxed variant 1.93 to 1.95, 3.7 to 4.0 and 3.7 to 4.3 ms. The boxes were kept: 8 to 10 ms a frame through a burst would not fit the budget, and the gate still holds in 12 runs of 13. The benchmark's entries are now boxed after they are all made, as the walk boxes them.
    - **Checked in the app** (debug build, scratch config and state): the Files tree of a folder with `.git`, `node_modules`, a gitignored `dist` and `src` lists no `.git` and draws `node_modules` muted [looked at a screenshot]. While a script wrote 30,000 files into the gitignored `dist` and 3,000 into `src` (about 20 s), the window answered all 102 polls (`Process.Responding`, every 250 ms) and peaked at 332 MB [measured]. The old build was not run against it; the tester's numbers stand for before.
    - **Tests:** 359 pass, 33 ignored (3 new, 3 changed: `watcher_rules_sort_each_path`, the classes of each kind of path, ignore files with a deeper rule winning, a changed `.gitignore` and `.git/info/exclude`, a bad glob; `the_tree_leaves_out_hidden_rows_and_dims_git_and_node_modules`; `file_excludes_load_and_a_bad_glob_is_reported`; `watcher_reports_changes` now runs the real watcher with rules and sees `node_modules` and `.git/objects` dropped and `.gitignore`d and `.git/HEAD` sorted; `walks_with_ignore_rules_and_follows_changes` adds and removes without a walk, a folder removal that leaves `src2` and `src 3.luau`, a folder moved in, a changed `.gitignore`, a change during a walk, and the exclude; the LSP lifecycle test sends a gone file as deleted from its `Kind`). The benchmark is ignored, as the others. Clippy and fmt are clean.
  - **Fix, 2026-11-16: a growing file is followed only while its end is on screen** (ADR 0006, third amendment, amended; review of user study item B4).
    - **The fault:** a reload scrolled to the end whenever the primary caret was there. The wheel and the scroll bar do not move the caret, so someone following a log who scrolled up to read an earlier line was pulled back to the bottom on every append (every 150 ms in the tester's case).
    - **Now:** `CodeView::reload` (which `editor::replace_text` calls) follows only when the caret is at the end and `shows_end` finds the document's last row in the viewport laid out last frame, or in the one a pending scroll or reveal will show, so several appends between two frames still follow. Otherwise the caret is still mapped to the new end and the scroll is left alone; scrolling back to the end, or Ctrl+End, resumes following. A restored tab not shown yet is judged by its restored scroll and a default 600-point view (KNOWN_ISSUES).
    - **Checked in the app** (debug build, a 3,000-line `serial.log` restored with the caret at the end, a line appended every 100 ms during a `--screenshot` run): with the scroll restored at the end, the view showed the 16 appended lines up to line 3017; with the scroll restored at the top, it stayed on lines 1 to 37 while the status bar said `Ln 3017` and `Reloaded serial.log from disk` [looked at]. The B4 screenshot run above restored the scroll at the top, so it would no longer follow, by design.
    - **Tests:** 356 pass, 32 ignored (1 new: `a_reload_follows_the_end_only_while_it_shows`, headless: two appends between frames follow, a view scrolled to the top stays at offset 0 through three appends with the caret at the new end, and following resumes once the view is back at the end; it fails with the old rule). Clippy and fmt are clean.
    - No benchmark: the per-frame path (`show`, `contents`, `paint`) is unchanged; `shows_end` runs once per reload.
  - **Fix, 2026-11-16: reloading a growing file keeps memory bounded** (ADR 0006, third amendment of 2026-11-16; user study item B4). A tester kept a 50 MB serial log open while a line was appended every 150 ms: private memory went from 511 MB to 1,191 MB in about 1.2 s. Each silent reload went through undo as one whole-text change, so it kept the old text and the new text in undo and the new text again in the edit journal; undo was capped only at 10,000 groups and the journal at 1,024 changes.
    - **Reload:** `Document::reload` replaces only the range between the old and new text's common start and common end (`ChangeSet::spanning`, a byte comparison chunk by chunk, one memcmp per matching chunk). An append is an insertion at the end. It stays one undo step. Selections outside the range keep their text and a caret at the end follows the append; one inside keeps its line, at the line's start (before, every caret collapsed to one at its line's start). When the primary caret was at the end, the view scrolls to it (tail -f); otherwise the scroll is left alone. Views, folds and the LSP client read the change from the journal as for any edit, so an append re-lexes only the last lines and is sent to the server as an incremental change. A dirty buffer still gets the CHANGED ON DISK banner and is not reloaded.
    - **Caps:** undo keeps at most about 64 MB of changed text as well as 10,000 groups (`UNDO_BYTES`; the newest group is always kept, so the last edit can be undone), and the journal at most 16 MB as well as 1,024 changes (`JOURNAL_BYTES`; a reader behind it resyncs from the whole text, as it already did past the count). Each group and the journal keep a running byte count.
    - **Measured, the app** (release build, a 50,960,000-byte, 560,000-line log restored as a tab with the caret at the end, a line appended every 150 ms, polled every 150 ms, killed at 1.5 GB): before, private memory went from 597 MB to over 1,602 MB after 8 appends and the watchdog killed it; after, 588 MB at the first append, 737 MB at 3 s, then flat at 738 to 739 MB to 30 s over 189 appends, peak working set 468 MB [measured]. A screenshot run while lines were appended showed the view scrolled to the new end, the caret on the last line and `Reloaded serial.log from disk` [looked at].
    - **Benchmark** (`bench_code_view`, release, CPU ms per frame, keystroke median / p95 / max): before 1k 0.22 / 0.70 / 1.18, 20k 0.17 / 4.32 / 5.30, 100k 0.19 / 4.42 / 5.18; after, three runs, 1k 0.17 to 0.22 / 0.62 to 0.82 / 1.13 to 1.39, 20k 0.17 to 0.18 / 4.42 to 5.76 / 5.38 to 13.26 (the 13.26 in one run of three), 100k 0.19 to 0.20 / 4.44 to 4.47 / 5.07 to 5.34. Idle and scroll unchanged. Unchanged within run-to-run noise [measured].
    - **Tests:** 355 pass, 32 ignored (5 new: `spanning_change_replaces_only_what_differs`, 3,000 random pairs plus an append to a 140 KB text; `reload_keeps_carets_and_follows_an_append`; `reloads_keep_the_history_bounded`, a 5 MB document reloaded 50 times by appends (history and journal under 1 MB) and 50 times rewritten whole (under both caps, running counts equal to the sums, the last reload undoable); `undo_history_is_capped_by_bytes_and_keeps_the_newest`; and `a_growing_file_keeps_carets_and_the_end_caret_follows` in `editor.rs`, which also checks that a dirty buffer is not reloaded). Clippy and fmt are clean.
  - **Fix, 2026-11-16: every char of a very long line takes one cell** (ADR 0006, second amendment of 2026-11-16; review of user study item B3). A review of the fix below found, by reading the code, that a tab or a wide char inside a long line's slice was drawn at its own width while columns off the slice were placed by the advance: one tab in the last slice of an unwrapped line put the End caret past the scroll width, where it could not be scrolled to; with much CJK text, following the caret could leave it off screen once the slice moved; wrapped, a row with tabs or wide chars ran under the minimap and was cut off. A new test confirmed the first [measured: with the old layout the End caret was drawn at x 2,328 in an 800-point view].
    - **Cells:** `in_cells` lays out each piece of a long line so column `c` is at `c` advances wherever the line is cut: a tab is laid out as a space; a char of another width (by `glyph_width`) gets a section of its own, its font shrunk to the advance if it is wider; a combining mark (a char that `extends` the grapheme before it) stays in its base's section. The galley is laid out once, each section's first glyph is compared with its cell, and if any is off it is laid out again with each section's `leading_space` moving it there. Only a slice with such chars pays for this. A mark with no char before it in its section (at the start of a slice, a row or a coloured span) is drawn as a space, since the shaper would add a dotted circle, a glyph with no char.
    - **Scroll width:** an unwrapped long line's width is now also at least where its slice's galley ends, should a glyph still overrun its cells.
    - **Measured** (`bench_code_view_long_line`, now also with a "mixed" line: a tab, three CJK chars, an `é` and an emoji in every 32 chars; release, headless, CPU ms per frame, median / p95 / max). Hex, keystroke median before / after: 1 MB unwrapped 0.87 / 1.01, wrapped 0.98 / 0.89; 10 MB unwrapped 3.79 / 4.06, wrapped 3.49 / 3.78; idle and the caret along the line within 0.3 ms either way: unchanged within run-to-run noise. Mixed, keystroke before, then after: 1 MB unwrapped 0.87 / 1.11 / 1.13, then 2.78 / 3.30 / 3.34; 1 MB wrapped 0.37 / 0.76 / 0.86, then 1.41 / 1.91 / 2.34; 10 MB unwrapped 3.84 / 4.87 / 4.88, then 5.41 / 6.05 / 6.17; 10 MB wrapped 3.19 / 3.83 / 3.85, then 4.61 / 5.74 / 5.76. Idle medians went from 0.03 to 0.18 ms to 0.13 to 0.94 ms, the caret along the line from a p95 of at most 0.55 ms to at most 2.14 ms, and the first frame wrapped from 8.3 and 7.0 ms to 13.6 and 12.6 ms. Peak working set of the benchmark process 29 MB before and after [measured, polled every 200 ms].
    - **The app:** the debug build with a restored tab on a 60 KB file with one line of about 46,500 chars of tabs, CJK, a private-use icon, a combining accent and a square, wrapped and not, drew each char in its cell (CJK and the icon shrunk) and exited normally; peak working set 393 MB unwrapped and 408 MB wrapped with the minimap, against 390 MB with a short file [measured under a 1.5 GB watchdog, screenshots looked at]. The other code view benchmarks were not rerun: short lines take the same path as before.
    - **Tests:** 350 pass, 32 ignored (1 new: `a_long_line_puts_every_char_in_a_cell`: on an 18,000-char line of tabs, CJK, an emoji, an icon wider than a char, a narrower square and a combining mark, End reaches the end past three tabs with the caret on screen; the caret sent to seven places along the line is on screen and stays within a pixel over idle frames; a click on a char lands on it; every char of every piece is within 1.5 points of its cell, unwrapped and wrapped; and no piece is wider than its cells). Clippy and fmt are clean.
  - **Fix, 2026-11-16: very long lines are laid out only where they show** (ADR 0006, amended 2026-11-16; user study item B3). Measured by two testers: a 4 MB one-line file made AtomaCode panic (exit 101) after taking about 2.5 GB, the egui vertex buffer for the line being over wgpu's 256 MiB limit, and again on every start while its tab was in the session; a 1 MB line took 750 to 880 MB and drew at about 6 fps.
    - **Slices:** a line over 10,000 chars (`LONG_LINE`, VS Code's `editor.stopRenderingLineAfter`) is laid out as galleys of its part on screen (`CodeView::long_line`): unwrapped, one slice cut at multiples of 1,024 chars with 512 to 1,536 beyond each side of the view; wrapped, each screen row on screen and one more each way. Off the slice, column `c` is at `c` advances of `0`. The new `Shaped` (a whole galley or a `Long`) answers the caret's place, clicks, the selection, find matches, the bracket outline, squiggles, the fold marker and painting, so Home, End, Up, Down, following the caret and the scroll width work on such lines. Its positions are kept from the slice's start and added to the screen's in `f64`: 10 MB of chars is 80 million points, where `f32` is exact to 8.
    - **Wrap:** such a line breaks every N chars (the text's width over the advance), so its rows are exact without layout.
    - **Colours:** over 20,000 bytes (`grammar::MAX_LINE`, now `pub(crate)`) a line is plain under every lexer, Luau's too, and is not hashed (that cost about 11 ms a keystroke at 10 MB [measured]). No semantic colours on a line over 10,000 chars.
    - **Also bounded:** the minimap reads only the chars it has room for; Left, Right, Backspace and Delete look 128 chars around the caret instead of copying the line; screen readers get a long line's slice on screen.
    - **Measured** (new `bench_code_view_long_line`: one line of hex digits, release, headless, CPU ms per frame, median / p95 / max). Before: 1 MB unwrapped first frame 297, keystroke 340 / 380 / 383, idle 80 / 91 / 91, caret sent along the line 76 / 91 / 94; 1 MB wrapped first frame 292, keystroke 297 / 323 / 324, idle 2.6 / 15 / 15, along 2.4 / 3.9 / 4.2; 10 MB killed by the watchdog at 1.5 GB working set. After: 1 MB unwrapped first 3.3, keystroke 1.00 / 1.15 / 1.27, idle 0.06 / 0.27 / 0.27, along 0.13 / 0.64 / 0.66; 1 MB wrapped first 4.1, 0.82 / 1.27 / 1.39, 0.64 / 0.66 / 0.66, 0.60 / 0.74 / 0.78; 10 MB unwrapped first 3.4, 3.47 / 4.24 / 4.32, 0.04 / 0.05 / 0.05, 0.04 / 0.40 / 0.68; 10 MB wrapped first 4.4, 3.45 / 4.25 / 4.59, 0.47 / 0.52 / 0.52, 0.49 / 0.60 / 0.62. Peak working set of the benchmark process, 10 MB line included, 35 MB [measured, polled every 20 ms]. A keystroke still grows with the line, 1.0 ms at 1 MB and 3.5 ms at 10 MB (KNOWN_ISSUES).
    - **The app:** the debug build with a restored tab on a 4 MB one-line file, caret in the middle, wrote its screenshot and exited normally, peak working set 330 MB (334 MB with wrap and the minimap on) against 327 MB with the file gone [measured under a 1.5 GB watchdog].
    - **No regression** (release, before / after, keystroke median at 100,000 lines): code view 0.31 / 0.21, wrap 3.88 / 2.08, minimap 1.91 / 0.99, wrap and minimap 4.98 / 2.89, all folded 4.50 / 4.35, 100 carets 4.87 / 4.73; first jump to line 60,000: 18 frames, max 5.94 / 6.08 ms. The p95 columns moved by under 1 ms either way, within run-to-run noise. A first version looked up each line's byte length while walking lines to lex, which slowed that walk (28 frames for the first jump); it now looks only at lines over 20,000 bytes.
    - **Tests:** 349 pass, 32 ignored (3 new: `a_long_line_is_laid_out_only_where_it_shows`: a 1 MB line's frames tessellate to under 60,000 vertices at its start, middle and end, it is one plain span, its scroll width is its chars times the advance, and the caret drawn on screen in the middle, a click two and a fifth chars right of it, Shift+End, Home, Right, Backspace and Down all land on the right char; `a_long_wrapped_line_is_laid_out_by_the_row`: rows are the length over N, Down steps N chars, a click a row below the caret lands N chars on, End and Down to the next line; `a_long_line_under_the_lexing_limit_keeps_its_colours`: a 13,500-char Luau line with two-byte chars is sliced and keeps several colours). Clippy and fmt are clean.
  - **Fix, 2026-11-15: a user's own server in a waiting server's place waits too, and the Settings window no longer says an ignored folder value wins** (ADR 0007 decision 2 and ADR 0023 decision 2, amended; review of user study item B2).
    - **Servers:** `[lsp.<name>]` in the user's file, the documented way to give a known server other arguments, was built with `waits: false`, so `[lsp.rust-analyzer]`, or a server under another name for `.rs`, started in every untrusted folder while the trust question promised otherwise. Now `reload_settings` gathers each server marked `runsProjectCode` (name and file types) and `LspSettings::wait_like` makes a settings server with that name, or serving one of those file types, wait like it. A server for other file types still starts (KNOWN_ISSUES).
    - **Settings window:** under the Code font, Window font and Shell rows (and any `[lsp]`, `[format]`, `[agents]` or `[terminal]` key) of an untrusted folder that sets them, the note now reads `This folder's own settings file sets this; it applies once you trust the folder.` instead of `…, and wins here.`; the keys come from the new `settings::needs_trust`.
    - **Tests:** 346 pass, 31 ignored (2 new: `a_settings_server_in_a_code_runners_place_waits_too`: a user-file `[lsp.rust-analyzer]` and a `[lsp.mine]` for `.go` wait untrusted, `[lsp.notes]` doesn't, none waits trusted, and the waiting one is not started and is named by `Lsp::waiting`; `a_folder_font_is_said_to_wait_for_trust`: headless, through AccessKit, the two font notes wait and the code size note wins untrusted, all three win trusted. `workspace_fonts_need_trust` also checks `needs_trust`). Clippy and fmt are clean.
    - No benchmark: no hot path changed; `wait_like` runs once per settings reload.
  - **Trust covers language servers that run the folder's code, and font paths, 2026-11-15** (ADR 0007 decision 2 and ADR 0023 decision 7, amended; user study item B2). Two findings, both measured by a tester: a known language server started in a never-trusted folder as soon as a file of its language opened (rust-analyzer runs `build.rs` and proc macros, gopls runs the go command), and a folder's `[editor] font = '\\host\share\x.ttf'` made Windows contact that host and froze the window about 21 s, since the file was read on the UI thread.
    - **`runsProjectCode` on each known server** (`builtin/servers/package.json`): yes for rust-analyzer, gopls, clangd, typescript, zls, pyright and bash; no for json, html, css, yaml, taplo and marksman. The reason for each is in ADR 0007; pyright and bash are yes only because they start `python` and `shellcheck` by bare name in the folder [hypothesis, not measured].
    - **Such a server waits:** `ServerSpec::waits` (set from the flag and the trust list in `reload_settings`, through the new `ServerSpec::of_extension`) keeps `Lsp` from starting it or looking for it on `PATH`. `Lsp::waiting` names it for the file on screen, and the status bar shows `{name} waits for trust`, in the `not installed` chip's style; a click asks the trust question. Trusting changes the spec, so it starts at the next sync; Stop trusting stops it. luau-lsp and the six others start as before; an installed extension's servers still need Allow.
    - **Fonts:** a folder's own `[editor] font` and `[window] font` are ignored until it is trusted, with a note in Output (`settings.rs`). In any file, a font path that is a network or device path (`\\…`, `//…`, `\\?\`, `\\.\`), not a full path, or on a mapped network drive (`GetDriveTypeW`, one small `unsafe` call with a SAFETY comment; the `Win32_Storage_FileSystem` feature of windows-sys, no new crate) is refused: `The code font: {path} can't be used: it is a network or device path, and a font file must be on this computer. AtomaCode's own is used.` Every font file, a path's or a family's, is now read and checked on a thread named `font file`; `SystemFonts::resolve` answers `Waiting` until then, and the bytes are dropped once the font is in use.
    - **Texts:** the trust question, the `Restricted` chip's tooltip and the `Trusted {folder}` status now name the language servers and fonts.
    - **Checked in the running app** [debug build, isolated config and state folders, a never-trusted folder with `main.rs` and `.atomacode/settings.toml` setting `[editor] font = '\\127.0.0.1\atomacode-probe\x.ttf'`]: the chip `rust-analyzer waits for trust` beside `Restricted`, and the Output row `[editor] font is ignored until you trust this folder`; with the same UNC path in the user's own file, the refusal above in the log and no `os error 67` (the SMB answer the tester saw), the app's whole run 2.3 s; with `C:\Windows\Fonts\courbd.ttf` in the user's file, the code drawn in Courier New Bold, read on the thread. Not tried by hand: the chip's click and Trust starting the real rust-analyzer.
    - **Tests:** 344 pass, 31 ignored (4 new: `a_server_that_runs_the_folders_code_waits_for_trust`: untrusted, luau and json start and rust-analyzer doesn't and is named as waiting; trusted, it starts; trust taken back, it stops. `each_known_server_says_whether_it_runs_the_folders_code`: every entry states the flag, and the set is as above. `workspace_fonts_need_trust`: the folder's fonts are ignored untrusted, with a note at their table's line, and applied trusted; the user's always. `a_path_off_this_computer_is_refused_untouched`: UNC, `//`, `\\?\`, `\\?\UNC\`, `\\.\` and relative paths fail and start no read. `a_setting_is_resolved_to_a_checked_face` now shows a local file answers `Waiting` first, so the read is not in the calling frame). Clippy and fmt are clean.
    - No benchmark: the code view is untouched; the per-frame cost is one spec lookup for the chip, as `not installed` already does, and `apply_fonts` does no file work in a frame now.
  - **Fix, 2026-11-15: deleting a thread in an untrusted folder no longer leaks its worktree and checkpoint ref** (ADR 0007 decision 2 and ADR 0022 decision 5, amended; review of user study item B1). With git off, `delete_thread` logged a warning for the refused worktree removal, dropped the refused `update-ref -d`, and still deleted the thread file, after which nothing knew of the worktree under the state folder, its `.git/worktrees` entry or `refs/atomacode/checkpoints/<id>`. Threads made before B1, when checkpoints ran in every folder, and Stop trusting both give that case.
    - **Now such a thread stays.** In a folder that isn't trusted, a thread with a worktree, a Changes item with checkpoints, or a checkpoint ref on disk is not deleted: `Delete thread…` says `Trust this folder to delete the thread: removing its worktree and checkpoints runs git.` and asks the trust question in the main window (the new `PanelEvent::AskTrust`); `delete_thread` refuses the same way if trust went between the confirmation and the delete. Once trusted, the thread goes with its worktree and ref as before. A thread with none of these is deleted in any folder.
    - **The ref is found without git:** `checkpoint::ref_on_disk` reads the repository's files (the `.git` folder or `.git` file of the folder or a parent, `commondir` for a linked worktree, the loose ref, `packed-refs`). It answers yes when it can't tell: a reftable repository, an unreadable `packed-refs`.
    - **Tests:** 340 pass, 31 ignored (2 new: `an_untrusted_folder_keeps_a_thread_whose_git_parts_need_git`: with git off, the menu asks for trust instead of the delete confirmation, and `delete_thread` keeps a worktree thread and a thread with a checkpoint ref, while a plain thread goes; trusted, the checkpointed thread goes with its ref. `a_checkpoint_ref_is_found_on_disk`: loose, packed, from a subfolder and a linked worktree, not another thread's, gone once dropped, none outside a repository). Clippy and fmt are clean. Not tried by hand in the running app.
    - No benchmark: the check runs only when a thread is deleted.
  - **Restricted mode: no git in an untrusted folder, 2026-11-15** (ADR 0007 decision 2, amended; ADRs 0014 and 0016 point to it; user study item B1). Two testers measured that opening a never-trusted folder whose `.git/config` set `core.fsmonitor` ran that program while the trust question was still on screen: AtomaCode ran `git status` as the folder opened.
    - **No git runs until the folder is trusted.** `git.rs` holds one switch for the process, set from the trust list in `reload_settings`; the function every git command passes (`run_env_with`: status, diff, blame, staging, remotes, checkpoints, worktrees) refuses while it is off, and the folder's git worker doesn't start (`GitState::Untrusted`). Trusting starts git at once without reopening; Stop trusting stops it.
    - **Source control** says `Git is off until you trust this folder` with **Trust this folder**, which opens the trust question. Git commands (stage or discard hunk, blame, diff against HEAD, switch branch, fetch, pull, push) open the trust question too, as tasks do.
    - **A `Restricted` chip** in the status bar, after the folder chip, while the folder isn't trusted; a click opens the trust question.
    - **Agent window:** no checkpoints for a session started in an untrusted folder, `New thread in a worktree` disabled with its reason, and a `Restricted` strip under the thread header.
    - **The trust question's body and USER_GUIDE** now list what is off until trust: tasks, Run, Build, tests, the debugger, git, agent checkpoints and worktrees, and the programs the folder's own settings name. Built-in language servers that can run project code are item B2, not done here (KNOWN_ISSUES).
    - Trusted folders run git exactly as before; no fsmonitor or hook override is added there.
    - **Checked on screen** [debug build, isolated config and state folders, a repository whose `core.fsmonitor` appends to a marker file]: never asked, the trust sheet and the `Restricted` chip, no marker and no git letters in Files; after `Not now`, Source control's Restricted state, no marker; trusted, the branch chip and `Source control · main`, and the marker written (git ran the repository's fsmonitor, as git does in a trusted folder).
    - **Tests:** 338 pass, 31 ignored (1 new: `an_untrusted_folder_runs_no_git_until_trusted`: with the switch off, `git status`, checkpoints and worktree creation refuse and the fsmonitor marker is never written; an untrusted `Git` sends nothing; trusted, git starts in place and the marker appears; trust taken back, it stops). Clippy and fmt are clean. Not tried by hand: the clicks on the chip and on Trust this folder, and the agent window's strip.
    - No benchmark: nothing on the per-frame path changed but one flag check for the chip.
  - **Settings is a panel, not a window, 2026-11-15** (ADR 0023 decision 1, amended; the owner: "make it not a window, but an UI panel with all the settings, background is a bit darkened when it opens up").
    - An egui `Modal` over the main window, 920 × 680 (smaller to fit), the window behind under black at 55%, a title row with `SETTINGS` and ×. Esc, ×, a click on the dark, or Ctrl+, close it; Esc while recording a shortcut only stops the recording.
    - **The main window's shortcuts wait while it is open,** but its own toggle: a shortcut being recorded (Ctrl+S, say) no longer also saves the file behind it, which the second window had kept apart by having its own input.
    - **Checked on screen** [debug build, dark print, a temporary hook (removed)]: the panel centred over the darkened editor, `SETTINGS` lit in the header.
    - Tests: 337 pass, 31 ignored; clippy and fmt are clean. Not tried by hand: Esc, ×, a click on the dark, recording a shortcut in the panel.
  - **A `SETTINGS` button, 2026-11-15** (the owner: "make it a button"): at the header's right end, after `AGENT`; lit while the Settings window is open; a click opens or closes it, as Ctrl+, does. Seen in a picture of the header. Tests, clippy and fmt pass as before.
  - **Soft wrap and the minimap, 2026-11-15** (ADR 0006, amended; the owner's word to build the "not built"). Both off by default: `[editor] wrap` and `[editor] minimap`, on the Settings window's Editor page.
    - **Wrap:** each line's screen rows are estimated, then measured by egui's own word wrap; each folded row's start is counted in screen rows. Painting, the mouse, Up and Down, following the caret and jumps use them. Without wrap nothing changes.
    - **A bug found by the test:** a caret exactly where a line wraps showed at the end of the row above, so Down from there stayed put. The caret now prefers the next row's start (`code_view::at_col`).
    - **Minimap:** 96 px at the right edge, a 2 px row per line in its tokens' colours, a band over what is on screen; click or drag to go there.
    - **Tests:** 337 pass (2 new: a long line wrapped and walked row by row, clicked on its third row, shortened; a range's place row by row in a wrapped galley), 31 ignored, plus 2 integration tests. Clippy and fmt are clean. In 1 of 6 full runs `tasks::tests::a_rust_file_is_built_and_run` (a real `rustc` and terminal, M18a) hung until its 120 s limit; it passes alone in 0.25 s, and this change doesn't touch it.
    - **Measured** (release build, this machine, CPU ms per frame, 100,000 lines; `bench_code_view` and the new `bench_code_view_wrap_and_minimap`; the file's lines are short, so this is the cost of keeping rows and drawing the minimap):

      | Case | keystroke median, p95, max | idle median | scroll median |
      |---|---|---|---|
      | both off (before: 0.19, 4.40, 5.18) | 0.18, 4.59, 5.29 | 0.12 | 0.36 |
      | wrap | 2.00, 6.22, 6.95 | 0.12 | 0.35 |
      | minimap | 0.81–1.21, 5.47–5.52, 5.54–6.06 (2 runs) | 0.74–0.82 | 1.30–1.66 |
      | both | 2.62–2.77, 6.75–6.87, 7.51 (2 runs) | 0.74–0.88 | 1.39–1.55 |

      The gate holds (keystroke medians under 8 ms). Two fixes came from the first run: the row starts were made every frame (now only when rows or folds change: wrap's idle median went from 0.23 to 0.12 ms), and the minimap looked up each char's token from the line's start (now walked forward).
    - **Checked on screen** [debug build, dark print, a scratch folder]: a Luau file whose first line wraps onto a second row with its number on the first; the minimap at the right with its tokens' colours and the band.
    - **Not checked:** by hand (typing, clicking and dragging in the minimap); a wrapped line with a selection, a find match or a squiggle on screen (their place is tested); Home and End on wrapped rows.
  - **A font of the user's own, 2026-11-15** (ADR 0023 decision 7; the owner's word to build the "not built").
    - **`[editor] font`** (code and terminal) and **`[window] font`** (the rest, with the family's bold): a family on this system or a font file's path. `fonts.rs` lists the system's families with `fontdb` on a thread and checks a file with `skrifa`, egui's own parser, before egui gets it. One that can't be used is said once; AtomaCode's own font stands in.
    - **The Settings window:** two text rows, and on the Appearance page the system's fonts with a filter, monospaced first, each with `CODE` and `WINDOW` pills.
    - **Dependencies:** `fontdb` (feature `fs`) and `skrifa` become direct; both were in the lock file, which gained two lines and no crate.
    - **Tests:** 335 pass (2 new: a file checked, a cut-off one and a wrong face refused; a setting resolved from a path, a missing file, and a family in a list), 30 ignored (1 new, `lists_this_systems_fonts`, run by hand here: 67 families, 8 monospaced, in 0.35 s, and Consolas with a bold face). Clippy and fmt are clean.
    - **Checked on screen** [debug build, dark print]: with `Consolas` and `Segoe UI` set, the window's text is Segoe UI and Output's rows Consolas.
    - **Not checked:** the font list and its pills by hand; a font file by path on screen.
  - **Light and dark switch while AtomaCode runs, 2026-11-15** (ADR 0015 decision 3, amended; roadmap M16j; the owner's word to build the "not built").
    - **`App::apply_print`,** each frame: a colour theme in use decides, then `[editor] theme`, where `system` follows the OS live. A change calls `theme::choose` again (style and fonts) and, with a colour theme in use, reads the extensions again, since its colours with alpha were laid on the old background.
    - **`theme::generation(ctx)`,** kept in the egui context: Markdown, Output and Search, which keep layouts with colours in them, lay out again when it changes. The code view and the terminal read their colours each frame already.
    - Choosing a colour theme of the other kind now turns the whole window at once; the "when it next starts" message is gone.
    - **Tests:** 333 pass (1 new: a print chosen again makes a rich Markdown view lay out again with the same blocks), 29 ignored, plus 2 integration tests. The counter is per context, so a test that chooses a print never makes another test's view lay out again (a first, global version did exactly that and made `lays_out_only_visible_blocks` fail).
    - **Checked on screen** [debug build, a temporary hook, removed]: started light, switched to dark at frame 40 with an Output error row added that frame; the picture shows the whole window dark and the row in the dark print's error colour.
    - **Not checked:** the OS's own switch while AtomaCode runs; the Settings window's pill by hand.
  - **A C, C++ or CUDA program in several files, 2026-11-15** (ADR 0021, the owner's word to build the "not built").
    - **`tasks::sources`:** the build takes the file with `main(` first, then every other file of the language in its folder with no `main(` of its own (at most 200). F5 in a helper file builds the folder's one program; with two programs, each is built with the helpers. The program is named after the file with `main`.
    - **`{file}` alone in a command line is every source; `{dir}` is the build folder,** so `cl` writes its object files there (`/Fo:{dir}`) in place of one `.obj` named after the file.
    - **Tests:** the 15 task tests pass (1 new: which files, from a helper file, two programs, C apart from C++, `cl`'s arguments).
    - **Not measured:** no C or C++ compiler is on this machine, so no real multi-file build was run.
  - **GIF, WebP and SVG pictures on an extension's page, 2026-11-15** (ADR 0020 decision 13, amended; the owner's word: "add them").
    - **`openvsx::decode`** now reads PNG, JPEG, GIF, WebP and SVG, told by the bytes. It returns frames: a moving GIF or WebP keeps up to 300 frames and 64 MB, and `Registry::picture` shows the frame its loop has reached, asking for a repaint only when the next is due and only while the picture is drawn.
    - **SVG** is drawn by `resvg` 0.45 at its own size (made smaller to fit). Its text is set in AtomaCode's bundled fonts; no system font is read. Its `<image href>` to a path is never followed.
    - **Badges** are now known by their service's address only, so a plain SVG (a logo, a diagram) is shown.
    - **Dependencies:** `image` gains `gif` and `webp`; `resvg` with `text` is new. 20 crates are new to the lock file, all MIT or Apache-2.0; `installer/third-party/rust-crates.txt` was regenerated (491 crates).
    - **Tests:** 331 pass (2 new, 1 rewritten), 29 ignored, plus 2 integration tests. Clippy and fmt are clean. They cover each format, a moving GIF's frames and delays (a 0 ms delay read as 100 ms), an SVG with text drawn, a large SVG made smaller, an SVG's `<image>` that names a real local file drawn blank, broken files refused; and a moving picture showing frames 1, 2, 3, then 1 again at 50, 150, 250 and 350 ms.
    - **Not checked on screen:** a real README with a GIF or an SVG.
  - **M18c, an extension's own page, 2026-11-15** (ADR 0020 decision 13; design spec §4.33; the owner's words: "I want to enhance the Extensions window, give a full preview of what each extension gives, images, documentations etc"). **M18 is complete.**
    - **The page** (`ext_page.rs`): a click on an extension's name, among the installed ones or in the search results, shows its page in the place of the code: icon, name, facts (downloads, rating, date, licence), Install, Update or Uninstall, links to its repository, home page and issues, and three tabs.
      - **Details:** its README with its pictures.
      - **What it gives** (`ext::gives`): what AtomaCode uses (languages and their file endings, the languages it colours, colour themes, snippets, language servers, formatters, tasks, problem matchers), then, under `FOR VS CODE ONLY`, what only VS Code would run, counted: program code, commands, settings, shortcuts, menus, views, debuggers and more.
      - **Changelog.**
    - **Icons** in every row of the Extensions view, 32px, asked for as a row comes into view.
    - **An installed extension's page** is read from its folder (`ext::about`); **a search result's** from Open VSX (`openvsx::Registry::page`): its metadata, then its README, changelog and manifest.
    - **Pictures** (`openvsx::Registry::picture`): loaded and decoded on a thread of their own. From the extension's own folder or an `https` address; 8 MB a file; PNG and JPEG, told by their first bytes; one that claims over 6,000 pixels a side is refused; a large one is made smaller; at most 128 pictures and 192 MB kept.
    - **Markdown has a rich view** (`Markdown::rich`): pictures, links that open in the browser, and HTML read for its text and `<img>`. Agent messages and hovers stay plain.
    - **Dependency:** `image` 0.25 is now a direct one, with `png` and `jpeg`. It was in the build through eframe; `jpeg` adds `zune-jpeg` and `zune-core`, which the lock file held through `tiff`. `Cargo.lock` gained three dependency lines and no crate; `installer/third-party/rust-crates.txt` is unchanged (it already listed them).
    - **Not shown: GIF, WebP and SVG.** Each needs crates new to the lock file, which is the owner's to approve.
    - **Tests:** 330 pass (8 new), 29 ignored, plus 2 integration tests. Clippy and fmt are clean. The new ones cover: what a manifest gives, used and not, and its web links; a page read from a folder (README in any case, the icon, a path that leaves the folder refused), and every built-in extension's; Open VSX's details read from a recorded answer; PNG and JPEG decoded, a large one made smaller, and a GIF, an SVG, a web page, a cut-off file and a 20,000-pixel claim refused; a picture loaded from a file off the UI thread, with a missing file, a plain-`http` address and an offline registry giving none; the rich view's pictures, badges, links and HTML; a rich view asking only for the pictures in view; the page drawn for each source, state and tab, and closed by Esc.
    - **Measured against the real registry** [2026-11-15, this machine; the ignored test `searches_and_installs_from_open_vsx`, 8 requests to open-vsx.org]: a search answers in 0.25 s; `rust-lang.rust-analyzer`'s page (metadata, a 2,503-byte README, the manifest) is ready 1.5 s after its search was sent, with `What it gives` holding commands among its VS Code-only lines; its icon (600 × 600) has loaded at 1.9 s. It ships no changelog.
    - **Measured** (`bench_markdown_5k_lines`, release build, this machine; the parser and the block loop gained the rich view's branches):

      | 5,004 lines, 2,235 blocks | before (2 runs) | after (3 runs) |
      |---|---|---|
      | parsing the whole text | 2.6–2.7 ms | 2.7–3.0 ms |
      | scrolling, per frame: median, max | 0.31, 5.1–8.0 ms | 0.30–0.31, 5.2–5.3 ms |
      | streaming, per frame: median, max | 0.16, 0.45–0.47 ms | 0.15–0.17, 0.41–0.45 ms |

      The gate (under 8 ms a frame) holds. The code view is not touched by this step.
    - **Checked on screen** [2026-11-15, debug build, the dark print, a scratch state folder, through a temporary hook (removed)]: the search `dracula` with an icon in each result row; the page of `nszihan.vscode-dracula-colorful` with its icon, facts, `INSTALL`, three links, and its README's screenshot loaded from the web; its `What it gives` (`Colour themes: Dracula Colorful (dark)`); a built-in extension's page (`Rust`: `Languages`, `Colours for the code of`). One change came from it: a page with no README opens on `What it gives`.
    - **Not checked:** anything by hand: a click on a name, a link, a tab or `INSTALL`; Esc; the light print; a README with HTML, on screen (its reading is tested); a page with the network off.
    - **Not built** (ADR 0020 decision 13): GIF, WebP and SVG; a picture cache on disk; reviews; a page for an older version.
  - **M18b, the Settings window, 2026-11-15** (ADR 0023; design spec §4.36; the owner's words: "Settings, a window opens with every setting you'd need for customization or the IDE itself").
    - **The window:** `Open settings` (Ctrl+,) opens a second OS window, `AtomaCode Settings`, drawn as the agent window is. **Open settings file** is the new command for what Ctrl+, did before.
    - **Nine pages** (`settings_ui.rs`): Appearance, Editor, Saving, Languages, Terminal, Agents, Keyboard, Trust and About, with a search over every setting. A setting is a switch, a row of pills, a stepper or a text field.
    - **A change is written at once,** one key of the user's `settings.toml` at a time (`settings::with_key`, on `toml_edit`): the other keys, the comments and the order stay. A value equal to its default takes the key out. A file that is not valid TOML is never written over: the window says which line.
    - **Eight new keys:** `[editor] font_size`, `line_numbers`, `highlight_line`, `auto_close`, `indent`, `trim_trailing_whitespace`, `final_newline`, and `[window] zoom`. Each applies as the file changes.
      - The code's size is now read at run time (`theme::code_size`, `code_line`) in place of two constants.
      - Save, Save all and Save as tidy the text first when asked to (`editing::tidied`), as one undo step. Auto-save doesn't.
    - **Shortcuts:** the Keyboard page lists every command with its keys. `Change` records a press and writes `keymap.toml` (`commands::rebind`); `Reset` gives the default back; a row says when another command has the same keys.
    - **Language servers:** each one has a switch (`[lsp.<name>] enabled`), its command line, and `not installed` when its program is not on `PATH`.
    - **Trust:** `Stop trusting` takes a folder out of the trust list (`settings::untrust`).
    - **Dependency:** `toml_edit` 0.25.19 is now a direct one. It was in the lock file already (through the proc macros of `zbus` and `num_enum`) and shares `toml`'s parser; `Cargo.lock` gained two lines and no crate.
    - **Tests:** 322 pass (11 new), 29 ignored, plus 2 integration tests. Clippy and fmt are clean. The new ones cover: the new keys loading and staying in range; one key written with the rest of the file kept (a comment, a new table, an inline table, a removal, a broken file); a write to a real file from the template; a folder taken out of the trust list; a shortcut's text read back, and a command rebound, clashing and reset in the keymap file; every row's key being one the settings file takes; a recorded press; each page drawn in each state, and a press recorded through the page; a view without line numbers and without pairs; Save tidying where auto-save doesn't.
    - **Measured** (release build, this machine, CPU ms per frame, `bench_code_view`; the code's size changed from a constant to a value read at run time):

      | Case at 100,000 lines | before: median, p95, max | after |
      |---|---|---|
      | keystroke, 1 caret | 0.19, 4.40, 5.18 | 0.18–0.21, 4.44–4.84, 5.17–5.42 (3 runs) |
      | keystroke, 100 carets | 4.64, 5.25, 5.69 | 4.56, 5.51, 5.62 |
      | keystroke, all folded | 4.28, 4.53, 5.01 | 4.22, 4.91, 4.95 |
      | keystroke, with a server (fake) | 0.20, 4.52, 5.14 | 0.20, 4.44, 5.28 |
      | scrolling, 1 caret | 0.35, 0.56, 0.57 | 0.34–0.37, 0.47–0.56, 0.55–0.59 |

      No change beyond the spread between runs; the gates hold (medians under 8 ms).
    - **Checked in pictures** [2026-11-15, debug build, the dark print, a scratch config folder]: the Appearance, Editor, Languages and Keyboard pages, drawn in the main window by a temporary hook (removed). They showed the file's values (code size 16, a server switched off and `not installed`, a rebound command with `RESET`). One change came from it: `CHANGE` is in one column, with `RESET` left of it.
    - **Not checked:** anything by hand: the real second window, a click on any control, a text field, a recorded shortcut, the code changing size on screen, the zoom. The Saving, Terminal, Agents, Trust and About pages have no picture (they are drawn in a test). The light print.
    - **Not built** (ADR 0023, "Not in this step"): a font; soft wrap, a minimap and the like; settings per language; writing the folder's file; a chord or a `when` from the window; light and dark without a restart.
  - **M18a, Run and Build for more languages, 2026-11-15** (ADR 0021 decisions 1 and 2, changed; the owner's words: "Running/compiling support for all languages").
    - **A lone file of 46 kinds runs with F5** (`tasks::file_runner`, a table): 38 by a tool that runs the file, 8 compiled first (C, C++, Rust, Kotlin, Fortran, Pascal, COBOL, CUDA). Before: 10 kinds, none compiled. The first of a language's tools that is on `PATH` is used.
    - **A compiled file is two steps,** `Build {name}` then `Run {name}`, each a terminal tab; the second starts only when the first ended well. The compiler's messages go to Problems. The program is written to the temp folder, not beside the source.
    - **Build (Ctrl+Shift+B)** compiles the open file when there is no build task.
    - **A missing tool is said in the status bar,** with the names to install; no terminal opens. Before, the task started and failed.
    - **16 more build systems give tasks** (`tasks::detect`): Maven, Gradle (the project's own `gradlew` when it has one), Zig, Swift, Mix, Dart, sbt, Stack, Dune, Shards, xmake, Bazel, Ant, Rake, SCons and Ninja.
    - **A task whose program is a batch file now starts on Windows** (`tasks::spec`): it is called from PowerShell, each word in single quotes. This is what `mvn`, `gradle`, `kotlinc` and npm's tools are there; such a `program` in `tasks.toml` failed to start before.
    - **Tests:** 311 pass (3 new: the build systems, a real Rust file built and run, a real batch file called with an argument that has a space; the file-runner test was rewritten for the table), 29 ignored, plus 2 integration tests. Clippy and fmt are clean.
    - **Measured** [this machine, 2026-11-15]: the test compiles and runs a Rust file with `rustc`, and with a type error in it the chain stops at the compiler and the problem is read at its line. Run by hand, each printing its line and ending with code 0: `node` 24.22.2 on a `.js` and a `.ts` file, `python` 3.15.2, `py`, `perl`, `powershell -NoProfile -File`, `cmd /d /c` on a `.bat` file.
    - **Not measured:** every other language's command line and all 16 build systems: none of those tools is on this machine. `dotnet run File.cs` failed here for want of the .NET SDK (the machine has the runtime only), so it is unmeasured too.
    - **Not checked in the running app:** F5 and Ctrl+Shift+B on any of them.
    - **Limits** (KNOWN_ISSUES): one file is built alone; the built program stays in the temp folder; four endings with two meanings are left out.
  - **Icons, 2026-11-15, at the owner's request** ("create icons because currently they're just geometrical shapes"; design spec §3.7).
    - **Before:** every file was a 7px square (violet for Luau, outlined for JSON, grey for the rest); an instance was a square, a circle, a diamond or a dot; a completion kind was a coloured square; a folder had nothing.
    - **`icons.rs`:** 35 line pictograms of AtomaCode's own, on a 14px grid with 1.3px strokes. Each is a path in a small SVG-like notation (`M L H V C Q Z`, `O` for a ring, `D` for a disc), read once and painted with the painter: no font, no image, no new dependency. No logo is copied: a moon for Luau, a gear for Rust, a snake for Python, a cup for Java, the language's own punctuation for HTML, CSS, JSON, TOML and shell, and drawn initials for JavaScript, TypeScript, Go, C, C++ and C#.
    - **Where they show:** the Files tree (files, and folders that open and close), Go to file, Search results, Problems, the Changes card and the agent window's lists (`paint::file_glyph`); the Instances tree and its legend (`paint::class_glyph`); the completion list and Go to symbol (`intel::kind_icon`, `symbol_icon`).
    - **Colours:** a tint per family from the print's own tokens; the table is in §3.7.
    - **Tests:** 308 pass (3 new), 29 ignored, plus 2 integration tests. Clippy and fmt are clean. The new ones cover the notation (lines, curves ending where they say, circles, a drawing cut short), every icon reading to its end and staying on the grid with room for its stroke, and a file's icon by its name.
    - **Checked in pictures** [debug build, 100% scaling, both prints]: a sheet of all 35 at 14, 28 and 56px and beside 13px text; the Files tree of a folder with 23 kinds of files and 3 folders. One change came from it: the initials were first set in the UI font, against the rule that glyphs are painted (§3.5); they are strokes now.
    - **Not measured:** no benchmark. A tree row now paints a few line shapes where it painted one rectangle; the tree draws only its visible rows.
    - **Not checked:** by hand; at 125% or 150% scaling; the Instances tree, the completion list and Go to symbol on screen (their icons are on the sheet).
    - **Not redrawn:** the view switch, the toolbar and status-bar icons, and the warning and error marks.
  - **M17, the agent window, 2026-11-15** (ADR 0022; design spec §4.35; the owner's direction: a window of its own, as T3 Code has, where tasks are given to agents and their code is edited; it replaces the agent panel).
    - **The window:** `App::agent_window` shows the agents in a second OS window (`AtomaCode Agents`), an egui immediate viewport drawn from the main window's frame. The right dock is gone. `AGENT`, the status bar's toggle and Ctrl+Alt+B open and close it; closing it stops no agent. Its size and whether it was open are in the session (`agent_width`, new `agent_height`).
    - **Three columns** (`AgentPanel::window`):
      - **Tasks:** `New task`, the live threads with their state (`Needs you`, `Working`, `Done`, `Stopped with an error`, `Idle`), then the folder's earlier threads. It replaces the strip of chips and the history menu.
      - **Conversation:** the panel as it was: agent chip, transcript, cards, worktree strip, composer.
      - **Code:** the files the thread changed, and the picked one in a code view that can be edited.
    - **One buffer, two views:** the Code column's view is a second `CodeView` of the editor's own buffer (`Editors::second_view`, `show_in`). Picking a file opens it as a tab of the main window; an edit in either window is in both; Save is the editor's Save. The gutter marks the thread's lines against the text before its first change.
      - `CodeView` now learns what changed from the document's edit journal (`Document::changed_from(revision)`), each view with the revision it last saw. The document's single "changed from" mark, made for one view, is removed.
    - **Deleting a thread** (`AgentPanel::delete_thread`, from a row's menu, after a confirmation): its file, its worktree and its checkpoint ref (`checkpoint::forget`). A live thread's agent is stopped first.
    - **The window answers in the window:** the Reject, Restore and Delete confirmations, and a footer with the last status message.
    - **Follow** and a tool card's location now show their file in the Code column.
    - **Tests:** 305 pass (3 new), 29 ignored, plus 2 integration tests. Clippy and fmt are clean. The new ones cover: a changed file picked in the window opening as the editor's tab and as the second view, with its gutter marks, one text for both, and the column emptying when the tab closes; a thread deleted with its file, after the question; two views of one document both following edits, and starting again past the journal. The Follow test now checks the Code column.
    - **Measured** (release build, this machine, CPU ms per frame; the code view's change detection moved to the journal):

      | Case at 100,000 lines | median | p95 | max |
      |---|---|---|---|
      | keystroke, 1 caret | 0.19 | 4.58 | 5.21 |
      | keystroke, 100 carets | 4.61 | 4.94 | 5.53 |
      | keystroke, all folded (7,693 folds) | 4.27 | 4.49 | 5.04 |
      | keystroke, with a server (fake) | 0.20 | 4.52 | 5.16 |
      | first jump to line 60,000 (19 frames) | 4.43 | | 6.23 |
      | the transcript, 2,000 items, scrolling | 0.16 | 0.35 | 0.77 |

      The gates hold (medians under 8 ms, the jump's max under 16 ms). Before the change: 0.24, 4.73, 4.37 and 0.23 ms medians, in the same order.
    - **Checked on screen** [2026-11-15, debug build, a prepared thread with two changed files]:
      - The real second window opens beside the main one, and AtomaCode quits cleanly with it open (2 runs, no process left).
      - The window's contents, drawn in the main window by a temporary hook (removed): the three columns; a selected task and two earlier ones; the conversation with its Changes card; the Code column with `Inventory.luau`, its list of two files, the bars on lines 7 to 19 and the jump band on line 7.
      - The main window without the dock, with `AGENT` lit.
      - One change came from it: the window opens wider (1280px) so the conversation keeps about 480px.
    - **Not checked:** anything by hand (clicks, typing, resizing the columns, the confirmations on screen); a real agent; a screen that is smaller than the window; the embedded fallback outside the tests. egui can't photograph a second window, so no picture is of the real one.
    - **Not built** (ADR 0022, "Not in this step"): code intelligence in the Code column; pasting an image; `@symbol`; a thread list across folders.
  - **The Windows installer bundles Microsoft's console host, 2026-11-15** (ADR 0013, amended; the owner's go after the trial).
    - **What ships:** `conpty.dll` and `OpenConsole.exe` 1.25.261109001 beside `atomacode.exe`, from the NuGet package `Microsoft.Windows.Console.ConPTY` (MIT), as Microsoft signed them. `installer/conpty.txt` pins the package and both files by SHA-256; `build-installer.ps1` downloads and checks them; `AtomaCode.iss` installs them; the notice is `installer/third-party/conpty-NOTICE.txt`.
    - **What it changes** [measured on this machine, Windows 10 19044; the table is in ADR 0013]: a program's request for the mouse reaches the terminal, where the test timed out before; a long line comes with its wraps marked; a 200,000-line burst takes 1.8 to 1.9 s in place of 7.4 s, with no frame over 3.7 ms (gate 33 ms).
    - **`terminal.rs`:** with the two files beside the program, a task's output is read by its marked wraps alone (`bundled_console`); the guess stays for a build that is not installed.
    - **Smoke test:** on Windows it now checks both files are beside the program at the pinned version. **CI:** a Windows step runs the two console tests on the build's copy.
    - **Tests:** 302 pass, 29 ignored (1 new, `a_long_output_line_comes_marked`), plus 2 integration tests. The two ignored console tests pass with the files first on `PATH` and fail without them. Clippy and fmt are clean.
    - **Not checked:** vim, htop or a pager by hand; a crash with a terminal open; Windows 11; the CI step, since CI is blocked.
  - **More owner decisions, 2026-11-15** (`docs/ROADMAP.md`): the release is for Windows only, for now; the licence is MIT (`LICENSE`), with the names and the logo kept out of it (`README.md`); Windows signing waits on SignPath; the agent window replaces the agent panel.
  - **M16a part 2, Tab through a snippet's stops, 2026-11-15** (ADR 0012 decision 7, amended; design spec §4.28). **M16a is complete.**
    - **`intel::snippet`** gives a snippet's text and its stops, as char ranges in Tab order: `$1`, `$2` and so on, then `$0` or the end. A number used more than once is one stop with several ranges, and a bare `$1` takes the text of its `${1:name}`. It replaces `plain_snippet`.
    - **`editing::Stops`** holds the stops of the snippet last inserted and maps them through the edit journal: typing grows the stop it is in and moves the others along.
    - **In the code view:** the first stop is selected when the snippet lands. Tab selects the next and Shift+Tab the one before; at the last one the snippet is done and Tab indents again. Esc ends the snippet and keeps the focus. A caret moved out of the snippet's text ends it too, and so does undoing the snippet.
    - **Both kinds of snippet** go this way: a language server's and an extension's.
    - **Tests:** 302 pass (2 new: the stops through typing, Shift+Tab, a repeated number and a caret that leaves; Tab and Esc through the code view), 28 ignored, plus 2 integration tests. The parser's test grew (Tab order, nesting, repeats, variables), and the two tests that accept a snippet now find its first placeholder selected. Clippy and fmt are clean.
    - **Not measured:** no benchmark was run for this step. A frame without an open snippet does one `Option` check more.
    - **Not checked in the running app:** any of it by hand, and no real language server's snippet.
    - **Not built:** a list to pick a choice from (`${1|a,b|}` takes its first option), and snippet variables.
  - **M16a part 1, five editor gaps, 2026-11-15** (design spec §4.29 and §4.32):
    - **Indentation by language.** Luau's keywords open and close blocks only in `.luau` and `.lua` files. A Python file indents after a line ending in `:`; every other file after an open bracket. Before, typing `end` in any file stepped the line out, and a line with `do` or `then` in a text file indented the next one.
      - Pairs: in another language the code view's colours say whether the caret is in a string or a comment. Before, the Luau lexer read every file, so an apostrophe (`fn f<'a>`, `don't`) stopped pairs for the rest of the line.
    - **Bracket matching** tells code from strings and comments by the same colours: a bracket in a string no longer pairs with one in code.
    - **A run of Delete presses is one undo step,** as a Backspace run is. The two runs stay separate steps (`EditKind::DeletingAhead`).
    - **The Edit menu has Undo, Redo, Cut, Copy, Paste and Select all.** They are registry commands, so the palette has them too, and `keymap.toml` can bind them. Each acts on the code view through `CodeView::queue`; Paste asks the OS for the clipboard (`ViewportCommand::RequestPaste`). Their usual keys are shown beside them and stay the code view's own.
    - **Folds are kept across restarts.** The session saves each tab's closed folds (`session::Tab::folds`); they come back unless the file changed on disk meanwhile. Old session files still load.
    - **Tests:** 300 pass (3 new: the other languages' indentation and pairs, queued events with the focus, folds through a session; the Backspace-run and bracket tests grew), 28 ignored (1 new, the benchmark), plus 2 integration tests. Clippy and fmt are clean.
    - **Measured** (release build, this machine, CPU ms per frame at 100,000 lines of Luau):

      | Case | median | p95 | max |
      |---|---|---|---|
      | keystroke, 1 caret | 0.24 | 4.81 | 5.28 |
      | keystroke, 100 carets | 4.73 | 5.18 | 5.66 |
      | keystroke, all folded (7,693 folds) | 4.37 | 5.01 | 5.23 |
      | keystroke, with a server (fake) | 0.23 | 4.55 | 5.27 |
      | first jump to line 60,000 (16 frames) | 4.32 | | 5.45 |
      | a frame with the caret at a bracket that has no partner (`bench_bracket_match`) | 0.97 | 1.06 | 1.06 |
      | the same frame with the caret one char on | 0.13 | 0.24 | 0.25 |

      The gates hold (keystroke medians under 8 ms, the jump's max under 16 ms). The 1-caret median was 0.19 to 0.24 ms in earlier runs. The bracket rows are the new check's worst case: the search walks back its whole reach, 50,000 chars, and asks the tokens at each bracket. That search was not measured before this change, so 0.84 ms is the most it can have added.
    - **Not measured:** a grammar's file (the benchmark needs extensions that are not in the repository).
    - **Not checked in the running app:** any of it by hand. The Edit menu's Paste goes through the OS clipboard, which no test reaches.
    - **Not built yet in M16a:** Tab between a snippet's placeholders (it amends ADR 0012 decision 7).
    - **Also fixed in the docs:** three stale entries left `docs/KNOWN_ISSUES.md` (undo without a size limit, Backspace not grouped, tool cards without terminal output).
  - **Fix, 2026-11-15: the bottom panel keeps the height it is dragged to.** The owner dragged the panel taller and it snapped back.
    - **The cause:** the panel's tabs (Output, Problems, Terminal, Debug) paint into the panel's rect and take no layout space. egui keeps a resizable panel at the size its content took, so the panel fell to its 96px minimum when a drag ended. The 180px default and the height saved with the session were never used either; the fault is as old as the panel.
    - **The fix:** `fill_panel` makes the panel claim the whole rect it is given, once, for every tab.
    - **Tests:** 297 pass (1 new), 27 ignored, plus 2 integration tests, in the runs where no agent test timed out (see below). Clippy and fmt are clean. The new test drags the panel's edge up and down and reads its height three frames later; its control, the same panel without the fix, stays at 96px and snaps back.
    - **Checked in the running app** (`--screenshot`): a session saved at 300px opens 300px tall, where it opened at 96px before. The side and agent panels keep their saved widths and did not have the fault.
    - **Seen while testing, not caused by this:** with the machine at about 80% CPU from other programs, the whole suite took 17 to 20 s in place of 10 s, and `acp::tests::disk_writes_show_through_checkpoints` (once also `agent_terminals_run_wait_and_release`) ran into its 10 s limit in 4 of 6 runs. One of those was with this fix stashed. The 24 agent tests pass alone, 4 runs of 4.
    - **Not checked by hand:** the drag itself in the running app.
  - **Tooltips: the install offer and keyword notes, 2026-11-15** (ADR 0020 decisions 4 and 12, by the owner's choice):
    - **The trigger:** the owner asked for tooltips that explain each function and keyword. Hover cards exist (M6) but come from a language server, and the owner had none for Python. A missing known server said nothing.
    - **Measured first:** AtomaCode's client against the real pyright 1.1.414, started through the built-in list's entry (npm's `.cmd` shim on Windows): the hover gives the signature and docstring of a method, a parameter, a call and `json.dumps`; completion after `json.` lists `dumps` and `loads`; an undefined name is reported. On `async`, `await` and a string literal the server answers nothing. The ignored test `real_pyright_hovers_completes_and_reports` holds this. It is the first known server run for real.
    - **The install offer:** a status-bar chip `{name} not installed` for the file on screen. A click shows the install command from the built-in list (new `install` and `installHelp` entries) and runs it in a terminal tab on **Run in terminal**. AtomaCode then looks for the program every 3 seconds and starts the server when it arrives. An installed extension's install entries are not used.
    - **Keyword notes:** `keywords.rs`, 459 notes of AtomaCode's own for Luau, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java and shell. A hover shows one when no server explains the word; not inside a string or a comment (`CodeView::tok_at`).
    - **Tests:** 296 pass (5 new), 27 ignored (1 new, the real pyright run), plus 2 integration tests. Clippy and fmt are clean. The new ones cover the tables (order, no doubles, closed inline code, a sentence each), the notes per language, the token class at a char, a keyword hover with no server, the missing-server queries, and the install entry of each of the 13 servers.
    - **Checked in the running app** (`--screenshot`): the chip `pyright not installed` on a Python file.
    - **Not checked by hand:** the sheet, the install run from it, and a keyword card on screen. Of the install commands only pyright's was run, into a scratch folder.
  - **Colours for the main languages are built in, 2026-11-15** (ADR 0020 decision 11, extended by the owner):
    - **The trigger:** the owner's Python file had no colours. Their extensions folder held only `ms-python.python`, which declares no `python` language and no Python grammar [measured: its manifest]. VS Code's Python colours come from its built-in `vscode.python`.
    - **Asked,** the owner chose to bundle the main languages over a one-click install.
    - **Eleven built-in extensions added:** Python, JavaScript, TypeScript, Rust, Go, C and C++ (with CUDA C++), C#, Java, HTML, CSS and shell scripts. The files are VS Code's of 1.95.3, unchanged, from the archives on open-vsx.org.
    - **Licence check** [verified 2026-11-15]: each extension's `cgmanifest.json` at tag 1.95.3 in microsoft/vscode; all MIT or the TextMate bundle licence. Missing copyright lines were fetched from each grammar's repository at the named commit. `third-party/grammars.txt` now has 17 notices.
    - **A fix in the registry:** inside one extension the last grammar that names a language now wins, as in VS Code. VS Code's C++ extension names `cpp` twice; before, C++ files would have got the grammar for macros.
    - **Tests:** 291 pass, 26 ignored (1 new, the benchmark), plus 2 integration tests. Clippy and fmt are clean. The built-in test now takes a line of each of the 15 new file types and checks its language, its string colour and its comment colour.
    - **Measured** (`bench_built_in_grammars`, release build): building the registry takes 5.5 ms median (7.1 max) with all 27 built-in grammars, against 0.25 ms with the 6 of 2026-11-14. That is paid at start and when the extensions change. The first file of a language costs once: tokenizer plus first line 4.6 ms for Python, 11 ms for TypeScript, 12 ms for HTML, 24 ms for C++; the same line again takes 0.03 to 0.10 ms.
    - **Size:** about 3.0 MB of grammar text in the program (C and C++ are 1.8 MB).
    - **Checked in the running app** (`--screenshot`): a Python file with keywords, strings, numbers, function names and a comment coloured, with no extension installed. The same run showed a folder answered `Not now` opening without the trust question.
    - **Not done:** the regular-expression grammar for JavaScript (plist format); files known only by their first line or by a name pattern.
  - **The trust question, 2026-11-15, at the owner's request** (ADR 0007 decision 2; design spec §4.22):
    - The owner showed the status message `Tasks run programs: trust this folder first…` and asked for it to pop up right after a folder opens.
    - A folder the user was never asked about now opens with a sheet, `Do you trust {folder}?`, with `Not now` and `Trust this folder`.
    - The same sheet replaces the three status messages that only said how to trust (tasks and Run, tests, the debugger).
    - `Not now` is remembered per folder (`asked` in `trusted-folders.toml`), so opening the folder again doesn't ask. Enter does not answer the question.
    - **Tests:** 291 pass (1 new; the trust-list test grew), 25 ignored, plus 2 integration tests. Clippy and fmt are clean.
    - **Checked in the running app** (`--screenshot`): the sheet over a folder that was never asked about.
    - **Not checked by hand:** the two buttons, and that a folder answered `Not now` opens without the sheet (the list's logic has a test).
  - **M15f, the debugger, 2026-11-14** (ADR 0021 decision 7; research 0011; gap 2). **M15 is complete: all seven gaps are built.**
    - **`dap.rs`:** a Debug Adapter Protocol client over the adapter's standard streams (`rpc::Connection`). Launch; line breakpoints; continue, step over, in and out, pause, stop; the call stack, scopes and variables of the stopped thread; output; expressions. A request the adapter sends to the client is refused, as `initialize` said it would be.
    - **Adapters,** found on `PATH`: `lldb-dap`, else `gdb --interpreter=dap`, for a native program; `python -m debugpy.adapter` for a Python file. Each has its own `launch` arguments.
    - **`debug.rs`:** the breakpoints, the one session, the plan of what to debug (`.atomacode/launch.toml`, the open Python file, or a Cargo package after `cargo build`), and the Debug tab: state and controls, call stack, variables tree, console with an expression line.
    - **In the app:** six commands (Ctrl+F5 start, Shift+F5 stop, F10, F11, Shift+F11, F9; F5 continues a stopped program); a fourth bottom tab; a breakpoint circle, a stopped-line arrow and band in the gutter; a click in the strip left of the numbers toggles a breakpoint. `tasks::Runner` now reports each chain's end, which starts the session after the build.
    - **Gutter marks:** a passed test is now a tick, so every mark has its own shape (design spec §4.34).
    - **Tests:** 290 pass (6 new), 25 ignored (1 new), plus 2 integration tests. Clippy and fmt are clean. The new ones drive a fake adapter through a whole session (start order, a refused breakpoint, stack, scopes, lazy variables, a step, a refused step, an expression, the end with its exit code), an adapter that dies at once, each adapter's launch arguments, the plan with its launch file and its mistakes, the breakpoints and console, and the Debug tab drawn in each state.
    - **Measured:** the ignored test `debugs_a_real_python_script` runs a real session with debugpy 1.8.22 on Python 3.15.2, installed in a scratch virtual environment: the breakpoint is hit at the right line, the stack is `inner` under `<module>`, `n` is `21`, a step reaches the next line with `total` `42`, `n + total` gives `63`, a list opens to its items, and the program ends with code 3. It passes.
    - **Not measured:** `lldb-dap` and `gdb` (neither is on this machine); so no native program was debugged.
    - **Not checked in the running app:** any of it by hand. A screenshot shows the fourth tab and nothing else of the debugger. The Debug tab uses stock rows and needs a design pass.
  - **M15e, the test runner, 2026-11-14** (ADR 0021 decision 6; gap 4):
    - **Commands:** the test at the caret (F6), the tests in this file (Shift+F6), all tests (Ctrl+Shift+F6); in the Run menu.
    - **`testrun.rs`:** finds a file's tests by reading its text; makes the task for a scope (Cargo, Go, pytest, Node with vitest, jest, mocha or `node --test`); reads each test's outcome, and a failure's place and message, from the run's output.
    - **In the app:** a run is a task in a terminal tab. Its results give gutter marks (dot passed, cross failed, ring skipped), failures in Problems under `tests`, and a summary in the status bar.
    - **Two older faults in reading a task's output, found by the real run and fixed:**
      - Windows' ConPTY wraps long lines without marking the wrap, so long lines reached matchers cut in two. The reader now joins a row filled to its end (or one short) with the next row on Windows. This is a guess with known limits (KNOWN_ISSUES).
      - A task that ended within a frame was read before its last output was in the grid. The runner now waits for the terminal's end signal.
    - **Tests:** 284 pass (6 new), 24 ignored (1 new, the real run), plus 2 integration tests. Clippy and fmt are clean.
    - **Measured:** cargo's and node's formats are real output. The ignored test `runs_real_cargo_and_node_tests` runs real `cargo test` and `node --test` through the runner in an 80-column terminal and reads the results back; it passes.
    - **Not measured:** Go and pytest (their formats are from documentation); vitest, jest and mocha (from memory, never run).
    - **Not checked in the running app:** the three commands, the gutter marks on screen, the Problems entries.
  - **Security fix, 2026-11-14: a `conpty.dll` in the start folder was loaded.** Found while testing M15d; the fault is as old as the terminal (M8).
    - **The fault** [measured with a marker library]: `alacritty_terminal` asks Windows for `conpty.dll` by name, and Windows also looks in the process's current folder. AtomaCode kept the folder it was started in, so `cd project; atomacode .` ran a `conpty.dll` from that project when the first terminal started. The trust gate did not apply.
    - **The fix:** on Windows `main` moves the process into the program's own folder (`leave_start_folder`), after which relative command-line paths are made whole from the start folder (`Args::rooted`). No `unsafe` code and no new dependency. A terminal with no folder open starts in the home folder (`App::terminal_dir`).
    - **Checked on the real program** [measured]: started in a folder with no arguments, that folder can be renamed while the program runs (a control process that stays in its folder blocks the rename); started with a relative folder argument, it opens that folder.
    - **Tests:** 278 pass (the arguments test grew), 23 ignored, plus 2 integration tests. Clippy and fmt are clean.
    - **Still true:** a `conpty.dll` in a `PATH` folder is loaded. macOS and Linux are not affected and keep their start folder.
  - **M15d, terminal links after `cd` and the mouse, 2026-11-14** (ADR 0021 decision 5; gap 7):
    - **Links:** a Ctrl+Click on a relative `path:line` that isn't a file from the terminal's start folder is looked for in the open folder by its end (`index::ending_with`). One match opens; several are named in the status bar.
    - **Mouse:** a program that asks for the mouse gets presses, releases, drags, moves and the wheel in xterm's protocol (`terminal::mouse_report`; SGR and the old encoding). Shift keeps the terminal's own selection and links.
    - **Wheel in a pager:** on the alternate screen the wheel sends arrow keys.
    - **Tests:** 278 pass (2 new: both mouse encodings, and the path search), 23 ignored (1 new, see below), plus 2 integration tests. Clippy and fmt are clean.
    - **Measured on this machine (Windows 10 19044):** a program's request for the mouse does **not** reach the terminal. Windows' own ConPTY keeps it, and the alternate-screen switch too. So here the mouse and the pager wheel behave as before. The test `a_program_can_ask_for_the_mouse` shows it and is ignored on Windows for that reason.
    - **Not measured:** macOS and Linux, where no ConPTY is in between; any real mouse program.
    - **Open for the owner:** bundling Microsoft's `conpty.dll` and `OpenConsole.exe`, which `alacritty_terminal` loads when they are beside the program.
  - **M15c, tasks that keep running, 2026-11-14** (ADR 0021 decision 4; gaps 5 and 7):
    - **`tasks::Runner`** now holds the running chains, moved out of `app.rs`. Several chains run side by side; the same chain can't start twice.
    - **Problems while a task runs:** a started step with a matcher is watched. Its output is matched again at most once a second while it changes, and once more when it ends. `background` steps are watched too.
    - **New `tasks.toml` keys:** `env` (a table), and `problems_after` (a regex: problems are read from the output after the last line that matches, for a watching task).
    - **Placeholders:** `${input:Label}` is asked in the palette before the chain starts (new palette mode `Input`; the last answer is selected in the field); `${file}` is the open file.
    - **An extension's offered task** shows its `env` in the line the user allows.
    - **Tests:** 276 pass (3 new), 22 ignored (1 new, the benchmark), plus 2 integration tests. Clippy and fmt are clean. The new ones cover `env` reaching a real program, the placeholders, `problems_after`, the palette's input mode, and three chains at once through the real default shell: a problem read while its task still runs, and a failed step that stops only its chain.
    - **Measured** (`bench_task_problems`, release build, while another build was running on this machine): one reading of a full scrollback (10,042 lines) takes 8.3 ms median (12.1 max) to read and 2.5 ms median (4.0 max) to match with one line in 100 a problem. With every line a problem the matching takes 17.6 ms median (34.5 max) without a limit, and 2.2 ms (3.4 max) with the 1,000-problem limit a running task has.
    - **Baseline:** reading the text took 15.8 ms median before `Terminal::all_text` stopped at each row's last used cell.
    - **Not checked:** a real watcher (`tsc --watch`, `cargo watch`); the question in the palette of the running app; `tsc`'s start lines for `problems_after` are from its documentation.
  - **M15b, Format document through the language server, 2026-11-14** (ADR 0021 decision 3; gap 6):
    - With no formatter named for the file, **Format document** asks the file's language server (`textDocument/formatting`), when the server offers it. A named formatter still comes first.
    - `Intel::format` sends the file's own indentation as the options. The answer's edits go in as one undo step through `IntelEvent::Edit`.
    - An answer for text that changed since the request is dropped, with a status message.
    - **Tests:** 273 pass (1 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. The new one drives the fake server: no server ready, a formatted file with the options checked, one undo step, and a stale answer.
    - **Not checked:** a real language server. None of the 13 known ones is on this machine.
    - **Not built:** format on save through the server, and format selection.
  - **M15a, detected tasks and Run, 2026-11-14** (ADR 0021 decisions 1 and 2; roadmap M15, gaps 1 and 3 of the owner's seven):
    - **`tasks::detect`:** a folder's `Cargo.toml`, `package.json` scripts, `go.mod`, `CMakeLists.txt`, .NET project or solution, or Makefile gives tasks with no `tasks.toml`. They follow the folder's own and the extensions' in **Run task**. Package scripts run through the shell (on Windows `npm` is a script).
    - **Matchers:** `rustc`, `tsc` and `go` are new names for `problem_matcher`; `generic` also takes a `[code]`.
    - **Run:** the new command `run` (F5) runs the task with the new `tasks.toml` key `run = true`, or the detected run task. Without one it saves the open file and runs it with its interpreter (`tasks::file_runner`), also with no folder open.
    - **Header:** `BUILD` and `RUN` pills left of `AGENT`.
    - **Tests:** 272 pass (4 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. The new ones cover detection per build system in temp folders, the order and roles against a folder's own tasks, the file runner, and the three matchers.
    - **Measured:** the `rustc` matcher's test lines are the real output of `cargo check --message-format=short` on a broken crate.
    - **Not measured:** the `tsc` lines for `dotnet build` and the `go` lines are from the tools' documentation; neither toolchain is on this machine.
    - **Checked in the running app:** the header with the two pills (`--screenshot`).
    - **Not checked by hand:** pressing F5 and the pills, and a real run of a detected task from the app.
  - **The view switch in the header, 2026-11-14, at the owner's request** (§4.5):
    - The owner wanted the `AtomaCode` wordmark in the header's left slot replaced by something useful, and chose this of three proposals.
    - The five view icons (Files, Instances, Search, Source control, Extensions) moved from the side panel's own 36px row into that slot, after the mark. The side panel starts with its label row and its view gains 36px.
    - A click on the icon of the view on screen hides the side panel; any other click shows it. While the panel is hidden no icon is drawn selected (`paint::segmented` gained `active`).
    - **Tests:** 268 pass, 21 ignored, plus 2 integration tests; none is new, the change is layout and one condition. Clippy and fmt are clean.
    - **Checked in the running app** (`--screenshot` captures): the panel shown with Files and with Extensions selected, and the panel hidden with no icon selected.
    - **Not checked by hand:** clicking the icons, and the slot at the side panel's narrowest width (180px).
  - **M14d, snippets, problem matchers and tasks from extensions, 2026-11-14** (ADR 0020 decisions 9 and 10). **M14 is complete.**
    - **Snippets:** `ext::snippets` reads each extension's snippet files (comments allowed; one or several prefixes; a body as text or lines) and maps them to file endings through the language they are for. Lua and Luau share theirs.
      - `Intel::set_snippets` turns them into completion items. They join a language server's answer; in a file with no server they are the whole list, opened by the first letter of a word or by Ctrl+Space.
      - An extension's snippet takes the indentation of the line it lands on. A server's snippet is inserted as before.
    - **Problem matchers:** a task names an extension's matcher as `problem_matcher = "$name"`. `tasks::resolve` puts the matcher in its place. A matcher may give its pattern by name (`problemPatterns`) and its place as one `location` group; `tasks.toml`'s own matcher table gained the optional `location` key.
    - **Tasks:** an extension's `atomacode.tasks` follow the folder's own in **Run task**, when their `when` file is in the folder. They run only once allowed in the Extensions view, in a trusted folder.
    - **Tests:** 268 pass (3 new), 21 ignored, plus 2 integration tests. Clippy and fmt are clean. They cover snippet files, matchers and tasks with seven shapes that are refused, a task taking `$tsc`, and the completion list with and without a server.
    - **Checked against real extensions** (the ignored `installs_real_vsix_files`, 15 VS Code archives): their snippet files give 33 snippets for TypeScript, 28 for JavaScript, 19 for Markdown and 2 each for the C family, C# and Java; the C++ extension's `nvcc` matcher loads. The first run refused that matcher: it names its pattern and uses `location`. Both were added.
    - **Not checked in the running app:** the snippet list on screen, and running an extension's task.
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
