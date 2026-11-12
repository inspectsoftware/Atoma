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
- AtomaCode installers (2026-11-12):
  - **Windows:** `installer/AtomaCode.iss` (Inno Setup, per user by default) and `scripts/build-installer.ps1`. The build uses the static C runtime, so no VC++ DLLs ship, and it is a GUI-subsystem release build.
  - **macOS and Linux:** `scripts/build-installer.sh` builds an unsigned `AtomaCode.app` inside a `.dmg` on macOS, and a `.deb` with a desktop entry on Linux.
  - **Smoke test:** `scripts/smoke-installed.ps1`. The installed binary loads and runs `--help`; the window is not opened, because CI has no reliable GPU.
  - **CI:** `.github/workflows/installers.yml` runs the tests, builds, installs, smoke-tests and uninstalls on Windows, macOS and Ubuntu 22.04 for every push to main, every pull request and every `v*` tag, and attaches the installers to the release on tags.
  - **Checked locally:** the Windows path end to end (build, silent install, smoke test, shortcut, uninstall).
  - **CI:** the repo is on GitHub (`inspectsoftware/Atoma`, private) since 2026-11-12. The first workflow run passed on all three OSes, including the macOS and Linux packaging.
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
2. Owner decisions still open from research 0005, section 4: the egui 0.37 upgrade (before or right after M1), the async runtime, the agent model, and Claude subscription use.

Paused: `ARCHITECTURE.md` for the Week 4 prototype (subset S0).
