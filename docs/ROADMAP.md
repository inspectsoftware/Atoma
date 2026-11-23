# Roadmap: AtomaCode v1 (IDE and agent harness)

- Status: **approved** by the owner on 2026-11-12. The scope is frozen: changes need the owner's approval. Progress is tracked in `docs/STATUS.md`.

## Context

AtomaCode (Rust, egui, `ide/atomacode`) is now a working editor:
- M1 editor core: a rope buffer, a custom code view, a per-line Luau lexer;
- all the skeleton modules;
- find/replace, and a command registry with a palette;
- installers for 3 OSes, built, installed and smoke-tested by a CI workflow.

The owner asked for a plan that runs until nothing is left (2026-11-12) and chose:
- **Scope:** IDE plus harness up to v1.0. The Atom language gets its own plan afterwards.
- **Harness v1 agents:** Claude Code (through `claude-agent-acp`, driving the user's own installed, logged-in CLI; the product is never called "Claude Code"), Codex (`codex-acp`), Gemini CLI (`--acp`), and any custom ACP command.
- **egui 0.36 → 0.37 is the first step.**

**Sources:**
- `docs/research/0005-ide-and-harness-needs.md`, the build order and gap table;
- a planning pass over the code and docs on 2026-11-12, which checked the ACP and rmcp dependency lists on crates.io and the egui 0.37 changelog.

**Facts that shape the plan:**
- The `agent-client-protocol` 5.2.0 crate needs only `futures`. tokio appears only as a dev-dependency, so the UI process can stay on threads.
- `rmcp` needs tokio.
- egui 0.37 breaks four things here:
  - `default_fonts` is no longer a default feature, which affects the fallback chain in `theme.rs`;
  - `ViewportCommand::Screenshot` now takes a callback, which breaks `--screenshot` in `app.rs`;
  - `Id::new` and `Ui::id` change, to `scope_id`;
  - the `fonts_mut` borrow changes.
- CI runs only `cargo test`, not `fmt --check` or `clippy -D warnings`.
- STATUS.md still says the installer workflow has never run.

## How every milestone runs (the AGENTS.md loop)

1. **Before code:** an ADR or design-spec section, plus the owner's approval for any new crate.
2. **The smallest complete code, with tests:**
   - unit and property tests;
   - headless egui tests;
   - a fake agent, server or adapter where needed.
3. **Benchmarks against a recorded baseline** for anything touching performance. `bench.rs` and research docs hold the numbers.
4. **Checks:**
   - `cargo fmt`, `cargo clippy`, tests, a release build;
   - screenshots via `--screenshot` with a temporary hook, reverted afterwards;
   - a new installer or smoke step if anything new ships;
   - CI green on all 3 OSes.
5. **Docs:** update STATUS, KNOWN_ISSUES and the design spec.
6. **Ship:** commit and push.

## Milestones, in dependency order

Sizes are estimates: S is small, M medium, L large.

### M2a: egui 0.37 and CI gates (S). First.
- **egui:**
  - bump `egui`/`eframe` in `ide/atomacode/Cargo.toml` and enable `default_fonts`;
  - port `--screenshot` (`app.rs`, `screenshot()`) to the callback form;
  - migrate the `Id`, `scope_id`, `Panel` and `fonts_mut` call sites;
  - try `Modal::area` for the §4.19 sheet.
- **CI:** add `cargo fmt --check` and `cargo clippy --all-targets -D warnings` to `.github/workflows/installers.yml`. Try a smoke test that opens the window (Linux with xvfb, Windows with WARP), and keep it where it is stable.
- **Optional:** `egui_kittest` as a dev-dependency, for headless UI tests.
- **Docs:** amend ADR 0005 decision 3 (0.37, plus a policy for tracking egui releases), and fix STATUS.
- **Verified by:**
  - the research 0006 benchmark on 0.36 and then 0.37: median and p95 no more than 10% worse;
  - before and after screenshots of the §5 states;
  - CI green.

### M2b: Ctrl+P, Ctrl+G, project search, layout v2 (M)
- **Layout v2 spec first, for the owner's review:**
  - side views: Files | Instances | Search | Source control;
  - bottom tabs: Output | Problems | Terminal | Debug;
  - a right-hand Agent panel.
  - `paint::segmented` grows to N segments.
- **File finder:** Ctrl+P reuses `commands::Palette` and `commands::fuzzy`, over a gitignore-aware walk that watcher events keep current.
- **Ctrl+G** goes to a line.
- **Project search (Ctrl+Shift+F), in a new `search.rs`:**
  - literal or regex, with case, whole-word and glob options;
  - dirty buffers are searched from their ropes;
  - results stream in, grouped by file, and can be cancelled; a click opens via `Editors::jump_to`;
  - Replace in files goes through `Document::edit`.
- **Regex in the in-file find bar** (`find.rs`).
- **Crates:** `ignore`, `grep-searcher`, `grep-regex`, `regex`.
- **Verified by:**
  - a benchmark of fuzzy matching over 50k paths: under 8 ms per keystroke;
  - project search on 10k files: first hit under 200 ms, no frame over 16 ms.

### M3: Settings, keymap, session restore, save safety (M)
- **New modules:** `settings.rs`, `session.rs`.
- **Settings:** layered default < user < workspace (`.atomacode/settings.toml`), reloaded live, with reserved sections for `lsp`, `agents` and `terminal`.
- **Keymap file** (key, command, when; chords; `-command` to remove). `commands::COMMANDS` stays the defaults.
- **Workspace trust:** a workspace may not set executables until the user trusts the folder.
- **Hot exit and session restore:** folder, tabs, carets, scroll and unsaved text.
- **Atomic save** (temp file then rename), after checking how rustudio's file sync reacts to a rename.
- **Smaller items:** an auto-save option; relative tab tooltips.
- **Crate:** `toml`.
- **ADR:** "Configuration and workspace trust".
- **Verified by:** layering and trust tests; crash then restore gives exact bytes; a failure injected mid-save leaves the original intact.

### M4: Process and protocol foundation (S–M)
- **`proc.rs`:**
  - PATH/PATHEXT resolution, with npm `.cmd` shims resolved to `node.exe <script>` and nothing through `cmd.exe`;
  - `CREATE_NO_WINDOW`; a kill-on-close Job Object on Windows and a process group on Unix;
  - reader threads feeding channels;
  - on macOS and Linux, capture the login-shell environment.
- **`rpc.rs`:** `Content-Length` JSON-RPC, for LSP and DAP.
- **Output channels and a log file.**
- **`markdown.rs`:** streaming, lays out only what is visible.
- **`diff.rs`:** text diffs to hunks and to a `buffer::ChangeSet`.
- **A single edit-listener seam** on `Document`, used by LSP sync, the agent action log and the git gutter.
- **Crates:** `windows-sys` direct with reviewed `unsafe` (or `process-wrap`), `pulldown-cmark`, `imara-diff`.
- **ADR:** "Concurrency and processes": no tokio in the UI process; std threads; one `futures` executor thread per ACP connection.
- **Verified by:**
  - framing tests; shim-resolution tests;
  - a grandchild killed with its parent, on 3 OSes;
  - a property test that `ChangeSet(diff(a, b))` applied to `a` gives `b`;
  - Markdown with 5k lines under 8 ms per frame.

### M5: Harness MVP over ACP (L)
- **New modules:** `agent.rs`, `acp.rs`, `thread.rs`, `agent_ui.rs`, `review.rs`.
- **Agent registry:**
  - presets for Claude, Codex and Gemini, plus custom commands from settings;
  - detection: ready, not installed or not logged in, with guidance text;
  - each agent shown under its own name.
- **ACP calls:** `initialize` (fs read and write on, terminal off until M8), `authenticate`, `session/new`, `session/prompt`, `session/cancel`, `session/set_mode`, and `session/load` where offered.
- **Thread/Turn/Item model**, stored as an append-only JSONL log.
- **UI:**
  - a streaming transcript: Markdown, thoughts, tool cards, plans;
  - a composer with the editor selection attached;
  - inline approval cards (pending ones answer `cancelled` on cancel);
  - a mode picker, starting in ask mode on Windows.
- **Client-owned files:**
  - `fs/read_text_file` returns unsaved buffer text;
  - `fs/write_text_file` is confined to the session cwd;
  - writes become a diffed `ChangeSet` as their own undo group, then an atomic disk write. The watcher's hash check in `editor.rs` already ignores our own writes.
- **Per-turn review:** a read-only diff with Reject file. Agents that write to disk themselves fall back to the tool-call diff plus the existing CHANGED ON DISK banner.
- **Crates:** `agent-client-protocol` pinned to `=5.2.x`, and `futures`.
- **ADRs:**
  - "Harness architecture";
  - "Agent policy": the user's own CLI for Claude with the Agent SDK terms quoted, naming, no bundled adapters, Node.js as a prerequisite for codex-acp and Gemini, and the permission default.
- **Verified by:**
  - A fake ACP agent test binary in CI on 3 OSes. Scenarios: streaming, allow/reject/cancel, unsaved reads, exact-byte writes, `..\` rejected, crash leaves no orphans, JSONL recovery.
  - Transcript with 2k items under 8 ms per frame; zero repaints when idle.
  - A manual run on 19044 with real Claude, Codex and Gemini, with their versions recorded.

### M6: LSP core with luau-lsp (L)
- **Scope change (owner, 2026-11-13, ADR 0012):**
  - The client is generic: any language server can be configured in `[lsp.<name>]`, which moves the settings-level language registry here from M12.
  - luau-lsp 1.70.1 is bundled in the installers.
  - The Roblox definitions are downloaded on request.
- **New modules:** `lsp.rs`, `problems.rs`, `completion.rs`.
- **P0:**
  - lifecycle; incremental `didChange` in UTF-16, from `buffer::Edit` and `Document::position_utf16`;
  - diagnostics, `workspace/configuration`, `registerCapability`;
  - progress shown in the status bar; restart on crash; watched files.
- **P1:**
  - completion and resolve, with a popup of our own; hover via `markdown.rs`; signature help;
  - F12 and Ctrl+Click definition; references in the Search view;
  - Ctrl+Shift+O and Ctrl+T symbols; rename and code actions, applied through buffers.
- **Formatting:** StyLua as an external formatter, with format on save.
- **Problems tab, squiggles, F8 through diagnostics.**
- **A size limit** above which LSP is off.
- **A decorations seam** in `code_view.rs`, reused by git and DAP.
- **Crate:** `lsp-types` 0.97, pinned.
- **ADR:** "LSP client".
- **Verified by:**
  - fake-server tests;
  - a property test that random edits produce `contentChanges` equal to the buffer;
  - CI with a pinned luau-lsp: a diagnostic, a completion after `game:`, a cross-file definition;
  - 100k lines with LSP attached: median under 8 ms per keystroke.

### M7: Editing completeness (M–L)
- **Owner decisions (2026-11-13):** folding by indent and by the language server's folding ranges, amending ADR 0006 and §4.12; `unicode-segmentation` approved; tree-sitter stays out of v1.
- **Build order:**
  - **M7a:** typing aids, line commands, Backspace grouping and the undo cap, graphemes.
  - **M7b:** multi-cursor and the mouse, IME and tab-strip issues.
  - **M7c:** folding, the lexing stall, `\` continuation, MRU Ctrl+Tab, and the status-bar items.
- **Typing aids:** auto-indent and Luau dedent, bracket matching and auto-close, Ctrl+/ comment toggle.
- **Line commands:** move, duplicate, delete, select line, triple-click.
- **Multi-cursor UI:** Alt+Click, Ctrl+Alt+Up/Down, Ctrl+D, Ctrl+Shift+L, column select. `buffer::Selections` already supports it.
- **Folding:** by indent and by LSP. This ends "one row per line", so it amends ADR 0006 and §4.12.
- **MRU order for Ctrl+Tab.**
- **Status bar:** indentation, line ending, encoding.
- **Known issues fixed:**
  - an undo cap and grouping for Backspace runs;
  - drag auto-scroll; horizontal width shrinks again;
  - the 36 ms lexing stall (stop once the lexer state converges);
  - `\` string continuation;
  - caret moves by grapheme; IME preedit drawn inline;
  - the tab strip scrolls with the vertical wheel.
- **Crate:** `unicode-segmentation`.
- **Verified by:**
  - operation tests; a property test that N carets typing equals N independent inserts;
  - benchmarks for 100 carets and 5k folds, and the first deep jump at 100k lines with max under 16 ms;
  - a manual check with the Japanese IME.

### M8: Terminal (M–L)
- **Owner decisions (2026-11-13, ADR 0013):** `alacritty_terminal` 0.26.0 approved; pwsh first; new `unsafe` to put the shell in a Job Object; agents' commands through pipes.
- **Build order:**
  - **M8a:** the terminal core and the Terminal tab.
  - **M8b:** `path:line` links, ACP `terminal/*`, and the `Log in` button.
- **Feature:** terminal tabs in the bottom panel, running `pwsh` → `powershell` → `cmd` on Windows, or `$SHELL`.
- **Renderer of our own:** grid to `LayoutJob`, selection, copy and paste, scrollback, resize, `path:line` links. It repaints only on output.
- **ACP wiring:** advertise `terminal`; `terminal/*` shows live output inside tool cards; `auth.terminal` becomes a "Log in" button.
- **Crate:** `alacritty_terminal` 0.26. egui_term is a reference only.
- **ADR:** "Terminal backend".
- **Verified by:** VT-to-grid tests; a shell round-trip in CI on each OS; a 200k-line burst with no frame over 33 ms; zero repaints when idle.

### M9: Git through the CLI (M–L)
- **Owner decisions (2026-11-14, ADR 0014):** the user's git, 2.25 or later, never bundled; an installer notice that doesn't block; remotes in the background with a terminal fallback.
- **Build order:**
  - **M9a:** detection, status in the tree and the Source control view, file staging, commit and amend, the branch chip, the gutter.
  - **M9b:** hunks, branches, remotes, blame and diff, conflicts, the installers, and the gates.
- **Detection:** git and a minimum version. Without git, features turn off cleanly with guidance.
- **Status and gutter:** `status --porcelain=v1 -z` in the Files tree and a Source control view; an `imara-diff` gutter computed off the UI thread.
- **Staging and commits:**
  - stage or unstage a file or a hunk (`git apply --cached`); discard a hunk via a `ChangeSet`;
  - commit and amend; branch switch and create;
  - fetch, pull and push in the background (`GIT_TERMINAL_PROMPT=0`).
- **History and conflicts:** blame for the current line; a diff against HEAD; conflicted files flagged.
- **Installers:** the Inno Setup git check, and `Recommends: git` in the `.deb`.
- **ADR:** "Git through the CLI".
- **Verified by:** porcelain fixture tests; temp-repo tests in CI, including `autocrlf` and git missing; status on 50k files never blocks the UI.

### M10: Harness isolation and review (M–L)
- **Owner decisions (2026-11-14):** checkpoints as hidden refs in the user's repository (
efs/atomacode/...), with a one-time warning; restore is files only.
- **Worktrees:** one per thread, with cleanup.
- **Checkpoints:** one per turn in `refs/atomacode/checkpoints/...`, built with a temporary `GIT_INDEX_FILE`, so the user's index and branch are untouched.
- **Diffs:** the per-turn diff compares checkpoint trees, so changes made from a shell are caught too.
- **Review:** per-hunk accept or reject; "restore to before this turn", files only (ACP can't rewind the conversation); apply a worktree back to the main folder.
- **ADR:** "Checkpoints and worktrees".
- **Verified by:**
  - the user's index, tree and HEAD are unchanged after checkpointing;
  - restore is byte-exact for CRLF, binary, deleted and new files;
  - a fake agent writing straight to disk still produces a diff.

### M11: Harness parity with T3 and Zed (L)
- **Owner decisions (2026-11-14):** the MCP server is a hand-written subset over `rpc.rs`; no `rmcp` and no tokio.
- **Parallel sessions:** status groups and badges, plus attention requests when an agent waits or finishes.
- **Turn controls:** usage and cost; slash commands from the agent, in the composer and the palette; a plan view; queuing while a turn runs; model and config pickers.
- **Context:** mentions for files, the selection, diagnostics and symbols, plus images.
- **Follow mode:** the editor follows the agent.
- **Resume** after a restart.
- **AtomaCode as an MCP server:**
  - `atomacode --mcp-stdio` bridges over loopback with a per-session token;
  - tools: `get_diagnostics`, `get_open_editors`, `get_selection`, `reveal`;
  - passed in `session/new.mcpServers`, together with the user's own MCP servers.
- **Crates:** `rmcp` + tokio in the bridge process only, or a hand-written subset. Decided after M6.
- **ADR:** "AtomaCode as MCP server".
- **Verified by:**
  - 4 concurrent fake sessions with no cross-talk; one crash leaves the others running;
  - the `--mcp-stdio` handshake added to the installer smoke test;
  - Claude, Codex and Gemini each call `get_diagnostics`.

### M12: Tasks, language registry, debugging (M; DAP is L and conditional)
- **Owner decisions (2026-11-14):** run spike S3 first; build DAP only if a working Luau adapter exists. Tasks ship either way.
- **Outcome (ADR 0018):** no adapter exists for rustudio (research 0009), so DAP is post-v1.
- **Tasks** (`.atomacode/tasks.toml`):
  - shell or process tasks, `dependsOn`, background tasks;
  - run in a terminal; Ctrl+Shift+B;
  - problem matchers feed Problems; behind the trust gate.
- **Language registry in settings:** moved to M6 (ADR 0012). M12 keeps comment tokens per language and highlighting through semantic tokens.
- **DAP, only if spike S3 says go:**
  - launch configurations, gutter breakpoints;
  - stack, variables, watch, a debug console;
  - `runInTerminal`.
  - Hand-written types over `rpc.rs`.
- **ADR:** "DAP scope for v1".

### M13: Hardening and the v1.0 release (M–L)
- **Owner decisions (2026-11-14):** wire signing into CI through secrets. The owner buys the Windows certificate and the Apple Developer account; until then the installers stay unsigned.
- **Accessibility:**
  - an AccessKit text node for the code view;
  - names on every input; a keyboard-reachability audit;
  - Narrator and NVDA checklists;
  - DPI checked at 100, 125 and 150%.
- **Remaining known issues:** async folder and sourcemap loading with the orb, deep sourcemaps, local times in Output. Everything else is fixed or signed off by the owner.
- **Signing and notarization:**
  - Windows Authenticode;
  - macOS Developer ID, notarization and stapling.
- **Release:**
  - third-party licence notices; user docs on prerequisites (git, Node, logging in to each agent);
  - a release-candidate soak; tag `v1.0.0`.
- **ADR:** "Signing and distribution".

### Added by the owner on 2026-11-14: basic IDE controls (design spec §4.32)
- Visible buttons for every action: the menu bar, the Agent button, panel toggles, the Files toolbar.
- File operations: new, rename, move by drag, cut / copy / paste, duplicate, delete to the Recycle Bin, reveal; tab menus; Open file, Save as.
- **Crate:** `trash`.
- **Status:** built (STATUS). It joins the IDE checklist in `docs/RELEASE_CHECKLIST.md`.

### M14: Extensions (added by the owner on 2026-11-14; ADR 0020)
- **Owner decisions (2026-11-14):**
  - extensions are VS Code packages, used as data only: no extension code runs;
  - Open VSX search and install, plus install from a `.vsix` file;
  - the first version covers languages, language servers and formatters, snippets, colour themes, and problem matchers and tasks;
  - the highlighting engine is `irosashi` 0.3.1, after spike S4 (research 0010).
- **M14a, grammar highlighting:** the extension model, the language registry, `grammar.rs`, the code view on either lexer, comment tokens from extensions.
- **M14b, install and manage:** the zip reader, `Install from VSIX…`, the Extensions view, Open VSX search and install, uninstall.
- **Built-in grammars** for JSON, Markdown, YAML and TOML, compiled in after a licence check (owner, 2026-11-14; ADR 0020 decision 11).
- **M14c, language servers and formatters:** the `atomacode` manifest entries, the built-in server list, the confirmation before a program's first run. The owner confirmed the format on 2026-11-14: programs on `PATH` only, and known servers start when found (ADR 0020 decisions 3 and 4).
- **M14d, snippets, problem matchers and tasks.**
- **M14e, colour themes.**
- **Status:** all built on 2026-11-14 (STATUS). The checks that need a person are in `docs/RELEASE_CHECKLIST.md`.
- **Verified by:** a test grammar (multi-line rules, state caching, edits); zip tests for every rejected shape; recorded Open VSX answers; the 100k-line keystroke benchmark with a real grammar under the 8 ms gate; the Luau tests and benchmarks unchanged.
- **Spike S4, the TextMate engine:** done (research 0010 §8).

### M15: Run, build, test and debug (added by the owner on 2026-11-14)
- **Trigger:** the owner asked whether AtomaCode has everything a developer needs to run and compile code. Seven gaps were listed, and the owner said to build them all. This puts debugging back in v1 for languages that have an adapter; it stays out for rustudio's Luau (ADR 0018, research 0009).
- **M15a, detected tasks and Run** (gaps 1 and 3):
  - tasks found in the folder with no `tasks.toml`: Cargo, `package.json` scripts, Makefile targets, Go, CMake, .NET;
  - built-in matchers for their compilers;
  - `Run` and `Build` buttons in the header; F5 runs the folder's run task, else the open file with its interpreter.
- **M15b, format through the language server** (gap 6): `textDocument/formatting` when no formatter is named.
- **M15c, tasks that keep running** (gaps 5 and 7):
  - problems read while a task runs, so watch builds report;
  - several task chains at once;
  - `env` for a task, and input asked before it runs.
- **M15d, terminal** (gap 7): links that resolve after a `cd`; mouse reporting for programs such as vim.
- **M15e, test runner** (gap 4): run all tests, the tests of a file, or the test at the caret; pass and fail marks in the gutter; failures in Problems.
- **M15f, debugger** (gap 2): a DAP client; known adapters found on `PATH`; breakpoints, stepping, the call stack, variables and a console. A research doc and an ADR come first.
- **Each step** ends with tests, the docs, a commit and installers.

### Owner decisions on 2026-11-15: the order to v1
- **The gaps get fixed before v1.** They are the "not built" entries of `docs/KNOWN_ISSUES.md`: M16 below.
- **The release is on GitHub only,** and AtomaCode will be open source. ADR 0019 decision 5 already makes a release the GitHub release of a `v*` tag.
  - **The licence is MIT** (`LICENSE`). The names Atoma and AtomaCode and the logo are kept out of it (`README.md`): MIT lets anyone copy the code whole, so the name and the mark are what a fork must change.
  - **Signing waits on SignPath** (the owner's word, for the Windows signing). Until it comes, the installers stay unsigned. ADR 0019's Windows step signs with a certificate file; signing through SignPath's service will need that step changed, and the ADR amended, when the owner has the details.
- **The release is for Windows only, for now.** A change ships with its Windows installer. The macOS and Linux installers stay wired into CI and the build scripts, and are not a gate until the owner says so. This narrows points 5 and 10 of "v1 done" below to Windows, and leaves the Apple account of ADR 0019 for later.
- **The run with real agents comes last,** after everything else is built. It is not a priority.
- **The agent panel becomes a window of its own,** in the way T3 Code works: M17 below.

### M16: gap fixes (added by the owner on 2026-11-15)
- **Each fix** is its own small change with tests, the docs and a commit. A fix that changes an ADR's decision amends that ADR first.
- **M16a, the editor:**
  - Undo, Redo, Cut, Copy, Paste and Select all in the Edit menu; Delete presses grouped for undo; bracket matching that tells strings and comments from code; auto-indent by the file's own language; folds kept across restarts;
  - Tab moves between a snippet's placeholders (ADR 0012 decision 7, amended).
  - **Status:** all built on 2026-11-15 (STATUS).
- **M16b, the Files tree:** several rows selected at once; files dropped in from the OS; marks on folders whose files changed.
- **M16c, git:** unstage a hunk.
- **M16d, the terminal:** search in the scrollback; OSC 52; keys passed through to the shell; links underlined on hover.
  - Built on 2026-11-15: the Windows installer bundles Microsoft's `conpty.dll` and `OpenConsole.exe`, after a trial (ADR 0013, amended). Mouse reporting and marked wraps on Windows 10 come with them.
- **M16e, extensions:** turn one off; updates; a download checked against the registry's hash; more than 30 results and a result's own page; plist grammars and `.tmTheme` colours; files known by their first line or a name pattern.
- **M16f, language servers:** format selection; format on save through the server; `workspace/applyEdit` and file operations in edits; a list when there are several definitions.
- **M16g, the debugger:** conditions, log points and exception breakpoints; breakpoints that follow edits and survive a restart; a watch list and hover values; the thread list; attach; standard input; Go through Delve.
- **M16h, the test runner:** a test list; debug a test; run again when a file changes.
- **M16i, Markdown:** links that open; images; aligned tables.
- **M16j, the app:** light and dark switched without a restart (built 2026-11-15); an icon in `atomacode.exe`; accessible names for Output rows, terminal tabs and agent cards; the shown Output channel remembered.
  - Built on 2026-11-15, at the owner's request: AtomaCode's own icons for files, folders, instances and completion kinds, in place of the squares and dots (design spec §3.7).
- **Not in M16:** the "Out of v1" list below (bidi, tree-sitter and the rest) stays out unless the owner adds an item. Soft wrap was added by the owner on 2026-11-15 and built (STATUS).

### M17: the agent window (added by the owner on 2026-11-15)
- **Status:** built on 2026-11-15 (STATUS; ADR 0022; design spec §4.35), at the owner's word to build it and report. The layout is a first cut and waits for the owner's review. Deleting a thread, with its worktree, is in. Pasting an image and `@symbol` are not.
- **The owner's words:** the Agents tab should work as T3 Code does: it opens a new window where you assign tasks to agents and edit the code they write.
- **The window replaces the agent panel** in the right dock (owner, 2026-11-15); it is not a second place for the same thing.
- **Before code:** a design-spec section and an ADR (it changes ADR 0008's right dock and ADR 0010's panel), for the owner's review.
- **It also takes the agent panel's open gaps:** deleting threads, removing old worktrees, pasting an image, `@symbol`.
- **Claude Code+'s features,** added by the owner on 2026-11-19 (ADR 0025): search, pin, archive, rename; folded turns, find, fork, edit and resend, side chats, revert to a message; drafts, attachments, a pasted image, the queue; the Diff with review comments and git from the window; side by side; goals; the Board; automations. **Status:** built on 2026-11-19 (STATUS); the layout waits for the owner's review.
- **The rest of Claude Code+,** added by the owner on 2026-11-19 (ADR 0026): the terminal, snooze, tabs, search inside threads, pins, handoff, resume; Inbox, Usage, GitHub with CI auto-fix, All folders; agent tools and hubs; keep-awake and notifications; computer use and App Snap; the browser; remote access. **Status:** built on 2026-11-19 (STATUS).
- **The agent window's new look,** asked by the owner on 2026-11-19 (ADR 0027): an icon rail, one-line thread rows, a centred conversation, the composer as a card, an Environment card. **Status:** built on 2026-11-19 (STATUS); waits for the owner's review.
- **Then** the run with real agents (`docs/RELEASE_CHECKLIST.md` §3).

### M18: the Extensions page, the Settings window and Run for more languages (added by the owner on 2026-11-15)
- **The owner's words:**
  - "I want to enhance the Extensions window, give a full preview of what each extension gives, images, documentations etc";
  - "Settings, a window opens with every setting you'd need for customization or the IDE itself";
  - "Running/compiling support for all languages".
- **M18a, Run and Build for more languages** (ADR 0021 decisions 1 and 2, changed): a lone file of 46 kinds runs, compiled first where its language is; 16 more build systems give tasks; a batch tool on Windows is called from PowerShell.
  - **Status:** built on 2026-11-15 (STATUS).
- **M18b, the Settings window** (ADR 0023; design spec §4.36): a second window with every setting as a control, shortcuts changed by pressing them, and eight new keys for the editor's look and for saving.
  - **Status:** built on 2026-11-15 (STATUS). The layout waits for the owner's review.
- **M18c, an extension's own page** (ADR 0020 decision 13; design spec §4.33): its icon, its documentation with pictures, what it gives AtomaCode and what it doesn't, and its changelog, for an installed extension and for a search result. It takes M16e's "a result's own page" and, for a page's own documents, M16i's Markdown links and images.
  - **Status:** built on 2026-11-15 (STATUS). The layout waits for the owner's review.
  - **Open for the owner:** GIF, WebP and SVG pictures, each of which needs crates new to the lock file (`gif`; `image-webp`; an SVG renderer).
  - GIF, WebP and SVG pictures were added on the owner's word the same day (STATUS).
### Spikes (throwaway; each ends in a research doc)
- **S1, ACP on Windows (gates M4/M5).** Drive the 5.2 crate from a std thread running a `futures` executor, against claude-agent-acp (the user's `claude.exe`), codex-acp, `gemini --acp` and a custom command. Record for each:
  - capabilities; what happens when not logged in; its modes;
  - **whether it edits through `fs/write_text_file` or writes to disk itself**;
  - `terminal/*` use; cancel, and killing its process tree;
  - startup time and memory.
- **S2, luau-lsp against a rustudio project (gates M6).** Does the sourcemap resolve requires? Where do the Roblox definitions come from? Which position encoding and diagnostics model does it use?
- **S3, a Luau debug adapter (gates DAP in M12).** Does one exist, and what does rustudio's VM expose?

## Order and parallel work

- **Wave 0:** M2a alone.
- **Wave 1:** M2b, M3, S1, S2 and S3 at once. M7 can start here, since it stays inside `buffer.rs` and `code_view.rs`. Start the signing paperwork now, because certificates take time.
- **Wave 2:** M4, which is short.
- **Wave 3:** M5, M6, M7, M8 and M9.
- **Wave 4:** M10, M11, M12.
- **Wave 5:** M13.
- **Critical path:** M2a → M3 → M4 → M5 → M10 → M11 → M13.
- **To avoid collisions** in `app.rs`, `commands.rs`, `editor.rs` and `code_view.rs`:
  - reserve the layout v2 slots in M2b;
  - make the keymap data-driven in M3;
  - add the edit-listener seam in M4 and the decorations seam in M6.

## Decisions to make at each milestone, with recommendations

| Before | Decision | Recommendation |
|---|---|---|
| M2a | egui tracking policy; `egui_kittest` | Track within one milestone; yes |
| M2b | `ignore`, `grep-*`, `regex`; layout v2 spec | Approve; `nucleo-matcher` only if the benchmark fails |
| M3 | Settings format; trust rule; hot exit on by default; how rustudio reacts to rename | TOML; trust before any workspace-set executable runs |
| M4 | Concurrency ADR; Job Objects as own `unsafe` or `process-wrap`; `pulldown-cmark`, `imara-diff` | No tokio in the UI process |
| M5 | Thread persistence; Windows permission default; bundling adapters | JSONL; start in ask mode; detect, don't bundle |
| M6 | luau-lsp bundled or detected; Roblox definitions source | Owner's call after S2 |
| M7 | tree-sitter in v1; folding amendment; `unicode-segmentation` | tree-sitter out of v1; approve the rest |
| M8 | `alacritty_terminal`; default shell | Approve; `pwsh` first |
| M9 | Git as a prerequisite and its minimum version | Detect and document; never bundle |
| M10 | Checkpoint refs in the user's repo; files-only restore | Allow, with a warning |
| M11 | `rmcp` + tokio bridge, or a hand-written subset | Decide after M6 |
| M12 | DAP in v1; extensions | DAP only with a rustudio adapter; settings-level registration only |
| M13 | Code-signing certificate and Apple account; Linux formats beyond `.deb`; auto-update | Start early; no auto-update in v1 |

## Definition of "v1 done": the point where nothing is left

1. **Scope frozen** in `docs/ROADMAP.md`, created in M2a. New ideas go to a post-v1 list.
2. **Every scope item exists** with its spec section, tests and a STATUS entry. No `todo!()` remains.
3. **Harness checklist** on Windows 10 19044 with Claude, Codex, Gemini and one custom ACP command:
   - thread, stream, allow and reject, change mode, cancel;
   - review and reject a hunk;
   - work in a worktree, restore a checkpoint;
   - restart and resume;
   - the agent calls `get_diagnostics` over MCP.
4. **IDE checklist** on a rustudio sample project: LSP P0 and P1, terminal, the git flow, tasks, and DAP if in scope.
5. **CI green on 3 OSes:** tests, fmt, `clippy -D warnings`, signed installers, the installed-binary smoke test (including `--mcp-stdio`), uninstall.
6. **Benchmarks met at 100k lines with LSP and the git gutter on:**
   - keystroke: median under 8 ms, p95 under 16 ms, max under 33 ms;
   - transcript scroll: under 8 ms per frame;
   - zero repaints when idle.
7. **No data-loss or crash issue open.** Every remaining KNOWN_ISSUES entry is marked "accepted for v1" by the owner.
8. **Accessibility checklist passes.**
9. **Docs current:** STATUS, KNOWN_ISSUES, the design spec, ADRs, user docs, licence notices.
10. **14-day release-candidate soak** with no P0 bugs; then the `v1.0.0` tag with signed installers.

**Out of v1:**
- the Atom language, which gets the next plan;
- tree-sitter, WASM extensions, remote development;
- native Codex or Claude drivers; the ACP registry browser;
- multi-model fan-out, side chats, subagent trees, PR and forge integration, mobile;
- a 3-way merge editor; bidi (if the owner accepts); OS toasts; auto-update;
- DAP debugging (ADR 0018: no Luau adapter for rustudio exists; research 0009 has the design).

## Verification of the roadmap

- Each milestone's "Verified by" list is its exit gate. A milestone isn't done until its tests and benchmarks pass, CI is green on 3 OSes, and STATUS records the measured numbers.
- M2a was the first milestone; its results are in `docs/STATUS.md` and research 0006.
