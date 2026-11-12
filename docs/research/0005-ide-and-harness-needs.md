# Research 0005: What AtomaCode needs, as an IDE and as an agent harness

- Date: 2026-11-12
- Trigger: the owner made AtomaCode the main priority, ahead of the Atom language. AtomaCode is to be "a fully functional IDE" and also "a harness", meaning "basically what T3 Code is".
- Scope: the classic IDE (Part A) and the agent-harness half (Part B), measured against AtomaCode as it is today (`ide/atomacode`, egui 0.36).
- Method: two research passes against primary sources: specs, official docs, source code and the crates.io API, all fetched on 2026-11-12. Pages were read through a summarising fetch tool, so re-check exact identifiers before coding against them.
- Markers: **[V]** verified (read from the cited primary source this session). **[U]** unverified (memory, inference or a secondary source). **[H]** hypothesis or estimate (nothing measured).
- Status: research only. Every recommendation here is a proposal. The ones that touch architecture, public interfaces or major dependencies need the owner's approval and an ADR (AGENTS.md).

Sections 1–5 are the synthesis. Part A and Part B below them are the full findings with sources.

---

## 1. Bottom line

1. **"Harness" in T3 Code's sense is a control-plane GUI over existing agents.** T3 Code itself says it "is not a harness"; it "sits above" Claude Code and Codex [V, Part B §1]. AtomaCode should drive installed agents, not run its own model loop. T3 Code has no code editor [V, Part B §1.2]. An IDE plus a harness is therefore a real gap, and Zed is the closest precedent.
2. **The editor core comes first.** egui `TextEdit` cannot be the IDE editor [V, Part A §4]:
   - it needs one contiguous `&str`;
   - it supports a single cursor only;
   - it copies the whole buffer for undo on every focused frame;
   - it lays out the whole buffer every frame;
   - it reports no edit ranges.

   LSP incremental sync, tree-sitter, the git gutter and agent-edit review all need one edit model that yields exact ranges. The proposal is a custom egui editor widget on `ropey` with a Helix-style `ChangeSet` and undo tree [H on effort: about 2–4k LOC].
3. **Use ACP (Agent Client Protocol) as the first harness protocol** [V for the facts, H for the choice, Part B §2c]:
   - one stdio JSON-RPC protocol covers 51 listed agents;
   - Claude Code is reachable through `claude-agent-acp` and Codex through `codex-acp`;
   - the official Rust crate is `agent-client-protocol` 5.2.0.

   ACP lets the client own file writes (`fs/write_text_file`) and terminals (`terminal/*`). That is how Zed routes agent edits through its buffers and its per-hunk review [V, Part B §4].
4. **The two halves share most of their foundations:**
   - the buffer edit model: agent writes and their review are edits plus diffs;
   - process spawning on Windows;
   - the terminal;
   - git through the CLI: status, worktrees per thread, checkpoints in hidden refs;
   - the diff engine.

   Building these once, in the right order, is the main lever on schedule [H].
5. **Several decisions need the owner before code** (section 4). The largest are:
   - the custom editor widget;
   - an async runtime (tokio), which ACP and MCP likely need;
   - an internal Thread/Turn/Item model;
   - the Claude subscription-use policy question.

## 2. Gap analysis: AtomaCode today vs. what is needed

AtomaCode today (read from `ide/atomacode/src`, 2026-11-12) [V] is a **skeleton**:
- `app.rs`, `main.rs` and `theme.rs` are implemented; most of `app.rs` is uncommitted working-copy changes.
- The other modules have interfaces and doc comments only: 70 `todo!()` bodies across `editor`, `luau`, `files`, `output`, `link`, `rustudio` and `paint`.

The designed v1 (design spec, ADR 0005) is:
- folder open with a native dialog, a file tree and an Instances tree from rustudio's `sourcemap.json`;
- tabs with dirty and save state, and an unsaved-changes sheet;
- one egui `TextEdit` per buffer, with a hand-written Luau tokenizer and a pinned gutter;
- a changed-on-disk banner (`notify`);
- an Output panel fed by the rustudio socket, with jump to location;
- a status bar and fixed keyboard shortcuts.

The "Today" column below describes that design. Most of it is not built.

The tiers come from Part A §1 and Part B §3.

| Area | Today | Needed | Tier |
|---|---|---|---|
| Text buffer and edit model | `String` in `TextEdit` | Rope, `ChangeSet` edits, undo tree, multi-selection | Must (blocks most rows below) |
| Editor rendering | `TextEdit` lays out the whole buffer | Viewport-only custom widget, IME, squiggles, inlay hints | Must |
| Syntax | Hand tokenizer | tree-sitter + a Luau grammar, incremental, with fold and indent queries | Must |
| Find/replace in file | None | Case, word, regex, in selection | Must |
| Command palette, keymap | Fixed shortcuts in `app.rs` | A command registry with data-driven keybindings | Must |
| File finder | None | `nucleo-matcher` over the gitignore-aware walk | Must |
| Project search | None | `ignore` + `grep-searcher`, searching unsaved buffers too | Must |
| LSP | None | P0 + P1 client against `luau-lsp` (Part A §2) | Must |
| Terminal | None | `alacritty_terminal` (ConPTY) + a custom egui renderer | Must |
| Save model | Manual save, disk banner | Plus hot exit / restore of unsaved buffers, auto-save option | Must |
| Settings | None | User and workspace settings files | Must |
| Git | None | CLI status, gutter diff (`imara-diff`), stage, commit, blame | Expected |
| Tasks | None | Task runner into the terminal, problem matchers | Expected |
| Debugger | None | DAP client (the IDE side is small); needs a Luau adapter in rustudio | Advanced |
| Extensions | Compiled-in rustudio only (ADR 0005) | Data-only language packs, themes and keymaps first; WASM later | Advanced |
| Agent discovery and auth | None | Detect agents, show login state, set binary path | Harness must |
| Agent sessions | None | ACP client; a Thread/Turn/Item model with persistence and resume | Harness must |
| Transcript | None | Streaming Markdown, thought chunks, tool-call cards, plans | Harness must |
| Approvals | None | Inline allow/reject cards, question cards, a permission-mode picker, interrupt | Harness must |
| Agent edits | None | Client-owned writes into buffers, per-turn diff review | Harness must |
| Isolation and undo | None | Git worktree per thread, checkpoints in hidden git refs, hunk accept/reject | Harness expected |
| Parallel work | None | Several sessions, status grouping, notifications, token and cost display | Harness expected |
| IDE context to agents | None | An AtomaCode MCP server (diagnostics, selection, open files) via `rmcp` | Harness expected |

Already designed, and reused later [H]:
- The disk-change banner and watcher become the conflict path when an agent writes a file the user has open.
- The Output panel pattern (background thread → channel → `request_repaint`) is the template for the LSP and agent readers.

## 3. Proposed build order

Dependency order. Each milestone ends with tests and, where performance is involved, a benchmark against a recorded baseline (AGENTS.md). The order is a proposal [H].

1. **M1 Editor core** (proposed in ADR 0006):
   - rope buffer, `ChangeSet` edits with an undo tree, multi-selection;
   - viewport rendering, tree-sitter Luau, in-file find/replace.

   Gate: a typing-latency and scroll benchmark on a 100k-line file, `TextEdit` against the new widget. That turns Part A's main claim from source reading into a measurement.
2. **M2 Commands and navigation:**
   - a command registry with a keymap file and the command palette;
   - the fuzzy file finder and project search.

   The registry matters for the harness too: slash commands and agent-visible actions hang off it.
3. **M3 Process and async foundation:**
   - one concurrency model (section 4, decision 3);
   - a Windows spawn helper: resolve the real `.exe` behind npm `.cmd` shims, never pass prompt text through `cmd.exe`, kill the process tree with a Job Object [V for the shim facts, U for Job Objects, Part B §5];
   - one JSON-RPC line/`Content-Length` transport shared by LSP, DAP and ACP.
4. **M4 Harness MVP (ACP)**, the owner's motivating goal:
   - agent discovery;
   - sessions: new, prompt, cancel, load or resume;
   - the transcript, approvals and the permission-mode picker;
   - client-owned `fs/write_text_file` into buffers, with a per-turn diff view.

   It needs M1 for buffers and diffs, and M3. It does not need LSP, git or the terminal yet: agent `terminal/*` output can render as captured text first [H].
5. **M5 LSP:** the P0 and P1 lists in Part A §2, against `luau-lsp`.
6. **M6 Terminal:** `alacritty_terminal`. Agent `terminal/*` moves onto it.
7. **M7 Git and isolation:**
   - CLI status, the gutter diff, stage and commit;
   - then the harness's worktree-per-thread, checkpoints in hidden refs, and hunk accept/reject.
8. **M8 Harness expected tier:**
   - parallel sessions and notifications;
   - usage display;
   - the AtomaCode MCP server (diagnostics, selection);
   - optionally a native Codex `app-server` driver if adapter gaps such as revert and steer hurt (Part B summary).
9. **M9 Rest of the IDE:** settings files, hot exit and session restore, tasks, DAP (blocked on a rustudio Luau adapter), data-only extension packs.

Settings and hot exit are "must" in the gap table. They are cheap, so they can slot in wherever convenient.

Every milestone ships in all three installers, which CI builds and smoke-tests.

## 4. Decisions that need the owner

Each is an ADR candidate.

1. **Custom editor widget on a rope, replacing `TextEdit` for code.** This is a major architectural change. The alternative is to stay on `TextEdit` and send full-document LSP syncs: it works for small files, but rules out multi-cursor and efficient incremental features (Part A §4).
2. **egui 0.36 → 0.37.** 0.37 shipped 2026-10-15, and ecosystem crates already target it [V, Part A]. Upgrading early is cheaper than later. The rustudio side uses 0.36 (ADR 0005), so check whether both must move together.
3. **Async runtime.**
   - Part A proposes plain threads for LSP, with no tokio.
   - `rmcp` (MCP) is built on tokio [V].
   - The ACP crate's runtime needs are unknown [U].

   If the harness needs tokio anyway, one tokio runtime on a background thread for LSP, ACP and MCP beats two concurrency models [H]. Settle it with a spike: the ACP crate's `yolo_one_shot_client.rs` example on Windows against `claude-agent-acp` and `codex-acp`.
4. **Internal agent model.** A Thread/Turn/Item model shaped after ACP's `session/update` kinds, so native Codex or Claude drivers can slot in later. Its persistence format (for example SQLite, as T3 uses [V]) is a dependency choice.
5. **Claude subscription use.**
   - The Agent SDK docs say third parties may not offer claude.ai login or rate limits without approval [V, Part B risks].
   - T3 drives the user's own logged-in CLI and says it complies [V].
   - Whether AtomaCode may do the same through `claude-agent-acp` needs the owner's decision. AtomaCode must not be called "Claude Code".
6. **Default permission mode on Windows.** Claude Code has no sandbox on native Windows [V]. T3's initial default is Full access [V]. AtomaCode should default to something safer [H].
7. **Git CLI as a prerequisite.** Zed and VS Code both depend on an installed git [V]. The installers must detect it, or document the prerequisite, and the features that need it must degrade cleanly.
8. **New dependencies.** Each needs a measurable reason (AGENTS.md):
   - `ropey`, `tree-sitter` + a Luau grammar, `lsp-types`;
   - `alacritty_terminal`, `ignore`/`grep-*`, `nucleo-matcher`, `imara-diff`;
   - `agent-client-protocol`, `rmcp`, possibly `tokio`.

   Licence note: `nucleo` and `tree-house` are MPL-2.0. Do not copy code from Zed's GPL-family editor crates [U on Zed's licence files].

## 5. Not verified, and the experiments that would settle it

- **`TextEdit` performance.** Now measured on the owner's machine (research 0006): a 173 ms median keystroke frame at 100k lines, 34 ms at 20k and 1.8 ms at 1k.
- **ACP crate on Windows.** Runtime fit with egui, and how well the Claude and Codex adapters work on Windows (`codex-acp` does not mention Windows) [U] → the decision 3 spike.
- **luau-lsp:**
  - position encodings other than UTF-16, and pull vs. push diagnostics [U];
  - whether rustudio's `sourcemap.json` is close enough to the Rojo format luau-lsp expects [U]

  → run luau-lsp against a rustudio project.
- **Grammar compatibility.** `tree-sitter-luau` 1.2.0 with `tree-sitter` 0.27 [U] → a compile test.
- **Debugging.** Whether any Luau debug adapter exists to build on [U] → a search before DAP work.
- **Codex inconsistency.** The Codex docs say the `untrusted` approval policy can no longer be selected, yet T3 still sends it [V, both]. Pin a Codex version and generate its schema.
- **Vendor numbers.** All performance numbers in the parts below (ropey, crop, nucleo) are vendor claims.

---

## Part A: Classic IDE core for AtomaCode

Research date: 2026-11-12. Scope: the classic IDE only. The AI-agent harness is covered elsewhere.

Markers:
- **[V]** = verified. I read the primary source this session; the URL is given.
- **[U]** = unverified. It comes from memory, inference or a secondary source.
- **[H]** = hypothesis or estimate. Nothing was measured.

Crate facts (version, date, license) come from the `https://crates.io/api/v1/crates/<name>` JSON, fetched today [V], unless the text says otherwise.

Note first: **egui 0.37.0 was released on 2026-10-15** [V, crates.io API]. AtomaCode pins `egui = "0.36"` and `eframe = "0.36"` (`ide/atomacode/Cargo.toml`). The egui 0.36 releases are 0.36.0 (2026-08-05), 0.36.1 and 0.36.2 (2026-09-08). Several egui ecosystem crates below already target 0.37 or are still on 0.35.

---

### Summary table

| Area | What is needed | Recommended Rust building block | Confidence |
|---|---|---|---|
| Text buffer | Rope with byte, char, line and UTF-16 conversions, cheap clones | `ropey` 1.6.1 (stable; Helix uses it). Alternative: `crop` 0.4.3 | High |
| Edit and undo model | One edit primitive that drives the rope, undo, tree-sitter edits and LSP deltas; multi-selection | Own code, modelled on Helix `Transaction`/`ChangeSet`/`History` | High |
| Editor widget | Virtualized, multi-cursor, per-line layout, IME | Custom egui widget (`ScrollArea::show_viewport` + `Painter`). Keep `TextEdit` only for single-line inputs | High that `TextEdit` is not enough; medium on effort |
| Syntax | Incremental parse, highlight and fold queries | `tree-sitter` 0.27.2 + a Luau grammar (`tree-sitter-luau` 1.2.0 or the Helix-pinned fork) | High |
| LSP client | Lifecycle, incremental sync, diagnostics, completion, navigation, rename, code actions | `lsp-types` 0.97.0 (types only) + own stdio JSON-RPC transport. Alternative: `async-lsp` 0.2.4 | Medium (no healthy de-facto types crate) |
| DAP client | initialize, breakpoints, step, stack, scopes, variables, evaluate | Hand-written serde types for about 25 messages, or `emmy_dap_types` 0.2.0 | Medium-low (no maintained client crate) |
| Terminal | PTY (ConPTY), VT parser, grid, renderer | `alacritty_terminal` 0.26.0 (includes ConPTY). Widget reference: `egui_term` | High on the backend, low on the widget crate |
| Project search | gitignore-aware parallel walk, regex search | `ignore` 0.4.34 + `grep-searcher` 0.1.17 + `grep-regex` 0.1.14 (what Helix uses) | High |
| Fuzzy finder | File, symbol and command matching | `nucleo-matcher` 0.3.1 / `nucleo` 0.5.0 (MPL-2.0) | High |
| Git | Status, diff gutter, stage hunk, commit, blame, push/pull | Shell out to the `git` CLI (what Zed and VS Code do) + `imara-diff` 0.2.0 for gutter diffs. Optional `gix` 0.90.0 for read-only work | High |
| File watching | Disk changes, LSP `didChangeWatchedFiles` | `notify` 8.x (already in use; 8.2.2 stable, 9.0.0-rc.8 pre-release) | High |
| Extensions | Later phase | Data-only config first. WASM via `wasmtime` + WIT later, like Zed | Medium |

---

### 1. Feature inventory

Reference set: VS Code, Zed and Helix docs.

Key sources:
- VS Code [Basic editing](https://code.visualstudio.com/docs/editing/codebasics) [V]
- Zed [Finding & Navigating](https://zed.dev/docs/finding-navigating.md) [V]
- Zed [Git](https://zed.dev/docs/git.md) [V]
- Helix [Usage](https://docs.helix-editor.com/usage.html) [V]

#### Tier 1: must-have for daily use

- **Editing basics.** Undo and redo with sane grouping, clipboard, word and line selection, Tab / Shift+Tab indent and outdent, auto-indent on Enter, bracket matching and auto-close, comment toggle, move or duplicate line. These are standard in every reference editor [U: from general knowledge, not one cited page].
- **Find/replace in file.** Match case, whole word, regex, preserve-case replace, find in selection, multiline find (Ctrl+Enter) [V, VS Code codebasics "Find and replace"].
- **Command palette.** Ctrl+Shift+P [V, Zed finding-navigating].
- **Fuzzy file finder.** Ctrl+P [V, Zed].
- **Go to line, and go to symbol in file.** Ctrl+Shift+O [V, Zed].
- **Project-wide search.** Include and exclude globs, gitignore-aware, results grouped by file, replace across files with a diff preview. VS Code says it "uses the ripgrep (`rg`) tool" [V, codebasics "Search across files"]. Zed opens results in a multibuffer: "one excerpt for each matching line across the whole project" [V, [multibuffers](https://zed.dev/docs/multibuffers.md)].
- **Core LSP features.** Diagnostics, completion, hover, go to definition (F12 / Ctrl+Click), references, rename, signature help, document symbols [V, Zed finding-navigating for the navigation keys]. Section 2 has the LSP detail.
- **Save model.**
  - Dirty tracking.
  - Auto-save options: off, afterDelay (1000 ms default), onFocusChange, onWindowChange [V, VS Code "Auto Save"].
  - External-change detection (AtomaCode already has the banner).
  - **Hot exit.** VS Code keeps unsaved changes across exits by default [V, VS Code "Hot Exit"]. Zed has a setting "Whether or not to restore unsaved buffers on restart" [V, [Zed all-settings](https://zed.dev/docs/reference/all-settings.md)].
- **Settings and keybindings files.** VS Code uses user, workspace, folder and language-specific scopes, where later scopes override earlier ones [V, [settings](https://code.visualstudio.com/docs/configure/settings)]. Keybindings use `key` / `command` / `when` rules. Rules are evaluated bottom-up and the first match wins. `-command` removes a binding. Chords look like `Ctrl+K Ctrl+C`. Scan-code bindings look like `[Slash]` [V, [keybindings](https://code.visualstudio.com/docs/configure/keybindings)].
- **Integrated terminal.** Multiple instances, split groups, shell profiles, link detection, find [V, [VS Code terminal basics](https://code.visualstudio.com/docs/terminal/basics)]. On Windows this means PowerShell or cmd via ConPTY.
- **Status bar.** Line and column, indentation (auto-detected at 2, 4, 6 or 8 spaces), encoding with reopen or save-as-encoding [V, VS Code "Indentation" and "File encoding"], and line endings [U].

#### Tier 2: expected

- **Multi-cursor.** Alt+Click, Ctrl+Alt+Up/Down, Ctrl+D for the next occurrence, Shift+Alt drag for column selection, Shift+Alt+Left/Right to expand or shrink the selection [V, VS Code codebasics]. Helix is built around multiple selections ("inspired by Kakoune") [V, Helix usage].
- **Folding.** VS Code folds by indentation by default ("Folding regions are by default evaluated based on the indentation of lines"), with syntax-aware folding for some languages and `#region` markers [V, codebasics "Folding"]. With LSP and tree-sitter available, use `textDocument/foldingRange` or a `folds.scm` query.
- **Soft wrap** [U: the Zed `soft_wrap` setting exists, but its section was truncated in my fetch].
- **Navigation views.**
  - Outline panel: a "persistent tree view of symbols" (Ctrl+Shift+B) [V, Zed].
  - Workspace symbol search: Ctrl+T [V, Zed].
  - MRU tab switcher: Ctrl+Tab, "sorted by recent use" [V, Zed].
  - Breadcrumbs [U].
- **Git integration.** Stage individual lines or hunks, commit, diff editor, blame, branches, stash, worktrees, 3-way merge editor, push/pull/sync, Timeline [V, [VS Code SCM](https://code.visualstudio.com/docs/sourcecontrol/overview)]. Zed adds an inline blame line, a project diff as an editable multibuffer, stage-and-next hunk, a stash picker, and conflict keep-ours/theirs/both buttons [V, Zed git].
- **Tasks.** `tasks.json` with `shell` or `process` types, problem matchers (regex over output that feeds the Problems panel), `dependsOn`, background tasks with `beginsPattern`/`endsPattern`, and Ctrl+Shift+B for the default build task [V, [VS Code tasks](https://code.visualstudio.com/docs/debugtest/tasks)]. Zed runs tasks in its terminal [V, [Zed terminal](https://zed.dev/docs/terminal.md)].
- **More LSP features.** Semantic tokens, inlay hints, code actions, format-on-save. Zed's `format_on_save` has a `modifications` mode that "formats only lines with unstaged changes" [V, Zed all-settings].
- **Theming.** UI and syntax token colors; tree-sitter capture names map to theme scopes [U].
- **Session restore.** Reopen tabs, cursors, scroll position and unsaved buffers [V for unsaved buffers, Zed; U for the rest].

#### Tier 3: advanced

- **Debugger (DAP).** Conditional, hit-count and logpoint breakpoints. Function, data and inline breakpoints. Variables, Watch, Call Stack and Breakpoints views. Debug Console REPL [V, [VS Code debugging](https://code.visualstudio.com/docs/debugtest/debugging)]. Zed reads `.zed/debug.json` and falls back to `.vscode/launch.json` [V, [Zed debugger](https://zed.dev/docs/debugger)].
- **Remote development.** Zed runs the UI and tree-sitter locally, and runs LSP, tasks and terminals on a headless `remote_server`. The connection is multiplexed over the system `ssh`, and Windows is supported [V, [Zed remote](https://zed.dev/docs/remote-development.md)].
- **Extensions.** See section 8.
- **Undo tree with time travel.** Helix `:earlier` / `:later` [V, helix-core `history.rs`, below].
- **Others.** Vim or Helix keymaps [V: Zed docs link pages for both], settings sync and profiles [V, VS Code settings], git graph.
- **Large-file mode.** Disable tree-sitter and LSP above a size threshold. VS Code has `editor.largeFileOptimizations` [U]. Section 4 covers the buffer side.

#### AtomaCode gap analysis

AtomaCode today has the file tree, tabs, a basic editor, the disk-change banner and the Output panel. The largest missing pieces, in dependency order:

1. A real editor core (section 4). Everything else depends on it.
2. Command palette and file finder.
3. In-file find/replace.
4. Project search.
5. LSP.
6. Terminal.
7. Git.
8. Tasks.
9. Debugger.

---

### 2. LSP

Spec: [LSP 3.17](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/) [V, read in four parts].

#### Spec points that bite clients [V]

- **Framing.** A `Content-Length` header gives the length "of the content part in bytes". It is followed by `\r\n\r\n` and then the JSON body. The header is ASCII.
- **Lifecycle.**
  - `initialize` "may only be sent once". Before its response, the client "must not send any additional requests or notifications".
  - Then send `initialized`, which is also sent only once.
  - `shutdown` asks the server to shut down "but to not exit". Then `exit`: the server exits with 0 if `shutdown` came first, otherwise with 1.
- **Position encoding.**
  - "the only mandatory encoding is UTF-16". UTF-16 "must always be supported by servers".
  - The client offers `general.positionEncodings`; the server picks one in `positionEncoding`. If omitted, the encoding defaults to `utf-16`.
  - The kinds are `utf-8` (bytes), `utf-16` and `utf-32`.
  - Zed offers only UTF-16: `position_encodings: Some(vec![PositionEncodingKind::UTF16])` [V, [zed crates/lsp/src/lsp.rs](https://github.com/zed-industries/zed/blob/main/crates/lsp/src/lsp.rs)].
  - Helix offers UTF-8, then UTF-32, then UTF-16 [V, [helix-lsp/src/client.rs](https://github.com/helix-editor/helix/blob/master/helix-lsp/src/client.rs), about lines 747–751].
  - **Implication:** AtomaCode must convert between its internal offsets and UTF-16 at the LSP boundary in every case. luau-lsp's support for other encodings is unknown (see Open questions).
- **Text sync.**
  - `TextDocumentSyncKind` values: None=0, Full=1, Incremental=2. When omitted, it defaults to None.
  - "An open notification must not be sent more than once without a corresponding close."
  - Incremental `contentChanges` are applied in array order, each against the state the previous change produced.
- **Cancellation.** "A request that got canceled still needs to return from the server." Error `ContentModified` is -32801. The client must tolerate both.
- **Progress.** Progress is reported against a token. Servers may start it with `window/workDoneProgress/create`.
- **Server-to-client requests the client must answer.**
  - `workspace/configuration`: an ordered result array, `null` for unknown scopes.
  - `client/registerCapability`: dynamic registration.
  - `workspace/applyEdit`: the result says whether the edit was applied, with an optional `failureReason`.
  - `window/showMessageRequest`: returns the chosen action or `null`.
- **File watching.** Servers should register `FileSystemWatcher { globPattern, kind }` dynamically. The client advertises `relativePatternSupport`. `kind` defaults to Create|Change|Delete.
- **Lazy resolve endpoints.**
  - `completionItem/resolve`: properties that resolve lazily must still be in the original response, unchanged.
  - `codeAction/resolve`: usually computes `edit`.
  - `inlayHint/resolve`.
  - `workspaceSymbol/resolve` (new in 3.17).
- **Completion edits.** Prefer `textEdit` over `insertText`. `InsertReplaceEdit` carries both ranges and needs `insertReplaceSupport`.
- **Semantic tokens.** 5 integers per token, delta-encoded (`deltaLine`, `deltaStartChar`, ...). Requests come in `full`, `full/delta` and `range` forms.
- **Pull diagnostics (3.17).** `textDocument/diagnostic` and the long-running `workspace/diagnostic`. "Diagnostics from a document pull should win over diagnostics from a workspace pull."

#### Minimal-but-real client, prioritized

The split into priorities is my judgment [H].

- **P0, needed before anything works:**
  - Framing and JSON-RPC id table, `$/cancelRequest`.
  - Lifecycle.
  - `didOpen`, `didChange` (incremental), `didSave`, `didClose`.
  - `publishDiagnostics`.
  - `window/logMessage` and `window/showMessage` into the Output panel.
  - `workspace/configuration`.
  - `client/registerCapability`.
  - `$/progress`.
  - UTF-16 conversion.
  - Server restart on crash.
- **P1, makes it an IDE:**
  - Completion + resolve.
  - Hover (needs a Markdown renderer).
  - `signatureHelp`.
  - `definition`, `typeDefinition`, `references`.
  - `documentSymbol`, which also feeds the outline, breadcrumbs and go-to-symbol.
  - `workspace/symbol`.
  - `rename` + `prepareRename`.
  - `codeAction` + resolve + `workspace/applyEdit`.
  - `formatting`. luau-lsp does not format and points to StyLua [V, [luau-lsp README](https://github.com/JohnnyMorganz/luau-lsp)].
- **P2:**
  - `semanticTokens/full/delta`.
  - `inlayHint`.
  - Pull diagnostics.
  - `didChangeWatchedFiles`.
  - `foldingRange`.
  - `documentColor`.
  - `callHierarchy`.

luau-lsp lists all of these except formatting as supported [V, README]. The latest luau-lsp release is 1.70.1 (2026-09-27), with a `luau-lsp-win64.zip` asset [V, GitHub releases API]. Helix starts it as `luau-lsp lsp` [V, [helix languages.toml](https://github.com/helix-editor/helix/blob/master/languages.toml)].

Helix's advertised capabilities are a good checklist [V, helix `client.rs`]:
- `workspace.configuration`, `workspace_folders`, `apply_edit`.
- `did_change_watched_files.dynamic_registration` and `relative_pattern_support`.
- `window.work_done_progress`.
- Completion `resolve_support` for `documentation`, `detail` and `additionalTextEdits`.
- Pull `diagnostic` with `related_document_support`.
- `inlay_hint`.
- Semantic tokens were not present in Helix's `initialize`. Zed advertises semantic tokens, inlay hints and pull diagnostics, the last behind a flag [V, zed `lsp.rs`].

#### Rust crates (client side)

| Crate | Version / date | License | Notes |
|---|---|---|---|
| [lsp-types](https://crates.io/crates/lsp-types) | 0.97.0 / 2024-06-04 | MIT | Repo last pushed 2024-07-09 with 48 open issues [V, GitHub API]. Effectively stalled. **Zed forks it** (`git = "https://github.com/zed-industries/lsp-types"`, a pinned rev) [V, zed root `Cargo.toml`]. **Helix vendors it** as the in-tree crate `helix-lsp-types` [V, `helix-lsp/Cargo.toml`]. Lapce uses 0.95.1 with `proposed` [V, lapce `Cargo.toml`]. |
| [ls-types](https://crates.io/crates/ls-types) | 0.0.6 / 2026-03-08 | MIT | Community fork from tower-lsp-community. Young. |
| [async-lsp](https://crates.io/crates/async-lsp) | 0.2.4 / 2026-04-24 | MIT OR Apache-2.0 | README: "it can be used to build both Language Server and Language Client". Tower `Layer`s for lifecycle, concurrency and tracing. Depends on `lsp-types = "0.95.0"`. tokio and async-io are optional [V, README and `Cargo.toml`]. |
| [lsp-server](https://crates.io/crates/lsp-server) | 0.10.0 / 2026-07-16 | MIT OR Apache-2.0 | rust-analyzer's "Generic LSP server scaffold" [V]. Its `Message` framing may be reusable client-side [U]. |
| [tower-lsp](https://crates.io/crates/tower-lsp) | 0.20.0 / 2023-08-11 | MIT OR Apache-2.0 | Server side only. Stale. Its successor `tower-lsp-server` is at 0.24.0-rc.1 (2026-09-11) [V]. Not relevant for a client. |

**How Zed and Helix structure it** [V for the paths]:
- **Zed.** [`crates/lsp`](https://github.com/zed-industries/zed/tree/main/crates/lsp) holds the transport and process: `lsp.rs` plus `input_handler.rs`, with deps on async-channel, futures and postage. Project-level orchestration lives in `crates/project/src/lsp_store.rs`, `lsp_command.rs` and the `lsp_store/` and `lsp_command/` directories, with one file per request type.
- **Helix.** [`helix-lsp/src`](https://github.com/helix-editor/helix/tree/master/helix-lsp/src) has `client.rs`, `transport.rs`, `jsonrpc.rs`, `file_event.rs`, `file_operations.rs` and `lib.rs`, running on tokio.
- **Shared pattern.** Transport task → id-keyed pending map → per-request typed commands → a project-level store that owns servers per root.

**Recommendation.**
- Use `lsp-types` 0.97.0 for the type definitions only. Pin it. If a 3.17 type is missing, vendor it the way Helix did.
- Write the transport yourself: a std thread per server reading stdout, framing, a `HashMap<id, oneshot>`, and a channel into the egui frame loop with `ctx.request_repaint()`. The estimate is roughly 300–600 LOC [H]. This avoids pulling tokio into an immediate-mode app.
- If tower middleware turns out to be useful, `async-lsp` is the maintained alternative. Note that it pins `lsp-types` 0.95.

---

### 3. DAP

Spec: [DAP overview](https://microsoft.github.io/debug-adapter-protocol/overview) and [specification](https://microsoft.github.io/debug-adapter-protocol/specification) [V].

#### Session flow a client must implement [V, overview]

1. **Framing.** The same `Content-Length` framing as LSP. The header is ASCII and the content is UTF-8.
2. **`initialize`.** The client sends its capabilities, `linesStartAt1`, `columnsStartAt1` (both default to 1-based) and `pathFormat`. The adapter replies with `Capabilities`. A missing flag means the feature is unsupported.
3. **`launch` or `attach`.** "The protocol doesn't define the arguments": they are adapter-specific JSON from `launch.json`.
4. **`initialized` event.** The adapter is now ready for configuration. Then send:
   - `setBreakpoints`, once per source. It *replaces* that source's breakpoints rather than adding to them.
   - `setFunctionBreakpoints` and `setExceptionBreakpoints`, if supported.
   - `configurationDone`, only if `supportsConfigurationDoneRequest` [V, spec].
   - Unverified breakpoints come back with `verified: false` and are updated later through a `breakpoint` event.
5. **`stopped` event** (reason, `threadId`). Then request:
   - `threads`. This is mandatory, and single-threaded adapters return one dummy thread.
   - `stackTrace`.
   - `scopes(frameId)`.
   - `variables(variablesReference)`, recursively.
   - References are valid only while suspended.
6. **Execution control.** `continue`, `next`, `stepIn`, `stepOut`, `pause`. Also `setVariable`.
7. **`evaluate`.** Contexts are `watch`, `repl` and `hover`. Hover needs `supportsEvaluateForHovers` [V, spec].
8. **Events.** `output` feeds the debug console. `thread`, `breakpoint`, `terminated` (mandatory) and `exited` (optional).
9. **Reverse request.** `runInTerminal` comes from the adapter to the client, which ties into the terminal (section 5).
10. **Ending the session.** For a launched debuggee, `terminate` first, then `disconnect`. For an attached one, `disconnect` detaches.

**Minimal set for breakpoints, step, stack and variables:**
- Requests: initialize, launch/attach, setBreakpoints, configurationDone, threads, stackTrace, scopes, variables, continue, next, stepIn, stepOut, pause, evaluate(repl), disconnect.
- Events: initialized, stopped, continued, output, terminated, breakpoint.

That is about 15 requests and 6 events [H on the count].

#### Rust crates

There is no maintained, general DAP *client* crate.

| Crate | Version / date | License | Notes |
|---|---|---|---|
| [dap](https://crates.io/crates/dap) (dap-rs) | 0.4.1-alpha1 / 2023-09-19 | MIT | Server-oriented example (`Server::new`). "fairly early stage and breakages will be frequent". Repo pushed 2024-04-16 [V]. |
| [emmy_dap_types](https://crates.io/crates/emmy_dap_types) | 0.2.0 / 2025-11-18 | MIT | "forked from dap-rs with cross-editor compatibility enhancements" [V]. Types only. |
| [dap-types](https://crates.io/crates/dap-types) | 0.0.1 / 2024-05-22 | MIT OR Apache-2.0 | jDomantas. Zed uses its own git fork (`zed-industries/dap-types`, generated from `schema.json` with a `generator/`) [V, zed `Cargo.toml` and repo listing]. |

Helix keeps DAP in-tree: the `helix-dap` and `helix-dap-types` crates, on tokio and serde [V, helix repo and `helix-dap/Cargo.toml`].

**Recommendation.** Hand-write serde structs for the minimal set (a few hundred LOC [H]) and reuse the LSP transport, since the framing is identical. Use `emmy_dap_types` as a cross-check.

The harder question is the *adapter*. Who speaks DAP for Luau running inside rustudio? See Open questions.

---

### 4. Text engine: the biggest technical risk

#### What egui `TextEdit` is today [V]

Source read: [egui `crates/egui/src/widgets/text_edit/`](https://github.com/emilk/egui/tree/main/crates/egui/src/widgets/text_edit) on `main`, which is about 0.37. The files are `builder.rs`, `state.rs`, `text_buffer.rs`, `completion.rs`, `output.rs` and `mod.rs`.

1. **Contiguous string required.** The `TextBuffer` trait requires `fn as_str(&self) -> &str` (`text_buffer.rs`, about line 31). Indices are char indices, not byte indices. The implementors are `String`, `Cow<str>` and `&str`. A rope cannot implement this without materializing the whole text.
2. **Undo stores full snapshots.**
   - The type is `pub type TextEditUndoer = Undoer<(CCursorRange, String)>` (`state.rs`, about line 12).
   - `Undoer` stores full `clone()`s, capped by `max_undos`. Its own doc warns: "If your state is resource intensive, you should keep this low."
   - Grouping is time-based. `stable_time` defaults to 1.0 s and `auto_save_interval` to 30 s ([`util/undoer.rs`](https://github.com/emilk/egui/blob/main/crates/egui/src/util/undoer.rs)).
   - `builder.rs` calls `feed_state(time, &(cursor_range, text.as_str().to_owned()))` before and after event handling on frames where the widget has focus. That is an O(file size) copy on every focused frame.
3. **Single cursor only.** There is one `CCursorRange { primary, secondary, h_pos }` per widget ([`text_selection/cursor_range.rs`](https://github.com/emilk/egui/blob/main/crates/egui/src/text_selection/cursor_range.rs)). No multi-cursor exists anywhere. A GitHub issue search found no multi-cursor issue or PR [V, GitHub search API].
4. **Whole-buffer layout every frame, no virtualization.** The layouter type is `&mut dyn FnMut(&Ui, &dyn TextBuffer, f32) -> Arc<Galley>`, and it is called every frame for the whole buffer. Only horizontal clipping exists, for single-line fields.
   - Since [PR #5411](https://github.com/emilk/egui/pull/5411) (merged 2025-04-01), egui caches layout per paragraph. That PR states its own limit: it is "still O(N)", with "overhead from splitting the text, hashing each paragraph, and then joining".
   - [Issue #3086](https://github.com/emilk/egui/issues/3086) reported more than 1 s per keystroke at 15 M chars in release mode. It was closed the same day #5411 merged; that link is my inference [U].
   - [PR #7917](https://github.com/emilk/egui/pull/7917) (2026) removed quadratic scans in selection.
5. **Code-editor mode is minimal.** `code_editor()` only sets a monospace font and `lock_focus(true)`, so Tab inserts `\t`.
6. **egui 0.37 additions.** 0.37 adds `CompletionPopup` around `TextEdit`. It completes the word before the cursor through a callback; it is not LSP-shaped (no `textEdit` ranges and no resolve) [V, `completion.rs` and the [CHANGELOG](https://github.com/emilk/egui/blob/main/CHANGELOG.md) #8529]. 0.37 also adds AccessKit `SetValue` for TextEdit (#8701) and double/triple-click-drag selection (#8370).
7. **Text stack.** epaint 0.36.0 depends on `skrifa`, `harfrust` (shaping), `vello_cpu` and `font-types`, not `ab_glyph` [V, [docs.rs epaint 0.36.0 Cargo.toml](https://docs.rs/crate/epaint/0.36.0/source/Cargo.toml.orig)]. 0.37 adds `add_glyph_rasterizer` and `add_font_provider` for system and colour-emoji glyphs [V, CHANGELOG].
8. **Primitives a custom widget can use.**
   - `ScrollArea::show_viewport(ui, |ui, Rect| ..)`: "only paint the visible part".
   - `show_rows(ui, row_height, total_rows, |ui, Range<usize>| ..)` [V, [docs.rs](https://docs.rs/egui/latest/egui/containers/scroll_area/struct.ScrollArea.html)].
   - `PlatformOutput.ime: Option<IMEOutput>`, which "should only be set by the widget that currently owns IME events" [V, [docs.rs](https://docs.rs/egui/latest/egui/struct.PlatformOutput.html)].

**Verdict.** `TextEdit` is fine for search boxes, the palette input and commit messages. It is **not adequate as the IDE editor**, for four reasons:
- No multi-cursor.
- O(N) work per frame: a string copy for undo plus a split and hash for layout.
- Time-based, whole-snapshot undo.
- It gives no edit deltas. LSP incremental sync and tree-sitter `InputEdit` both need the exact edited range. With `TextEdit` you only get the mutated `String`, so you would have to diff it every frame.

#### What real Rust editors use [V unless marked]

- **Helix.**
  - `ropey = { version = "1.6.1", ..., features = ["simd"] }` [V, [helix `Cargo.toml`](https://github.com/helix-editor/helix/blob/master/Cargo.toml)].
  - Edits: `Operation::{Retain(usize), Delete(usize), Insert(Tendril)}` and `ChangeSet { changes, len, len_after }` with `compose`, `invert` (for undo) and `map_pos`. `Transaction { changes, selection }` is "a single undoable unit of changes" [V, [`helix-core/src/transaction.rs`](https://github.com/helix-editor/helix/blob/master/helix-core/src/transaction.rs)].
  - Undo tree: `History` is a vector of revisions, each with a parent, last_child, transaction, inversion and timestamp, with `earlier`/`later` by steps or duration [V, [`history.rs`](https://github.com/helix-editor/helix/blob/master/helix-core/src/history.rs)].
  - Syntax: `tree-house` 0.4, "A robust and cozy highlighter library for tree-sitter", MPL-2.0, 0.4.0 released 2026-05-31 [V].
- **Zed.**
  - `pub struct Rope { chunks: SumTree<Chunk> }` ([`crates/rope/src/rope.rs`](https://github.com/zed-industries/zed/blob/main/crates/rope/src/rope.rs)).
  - `SumTree` is "A B+ tree in which each leaf node contains `Item`s ... and a `Summary`s for each `Item`", with `TREE_BASE = 6` and seekable `Dimension`s ([`crates/sum_tree/src/sum_tree.rs`](https://github.com/zed-industries/zed/blob/main/crates/sum_tree/src/sum_tree.rs)).
  - `TextSummary` tracks `len_utf16` and `lines: Point`. There are built-in `offset_to_point_utf16`, `point_utf16_to_point` and similar conversions.
  - Buffers use `text::Anchor` for positions that survive edits [V that the type exists in `project/src/search.rs`; U on the CRDT details].
  - Rendering: GPUI is "hybrid immediate and retained mode, GPU accelerated", and text on Windows uses DirectWrite [V, [gpui README](https://github.com/zed-industries/zed/tree/main/crates/gpui)].
- **Lapce.** Uses floem (`features = ["editor", ...]`) and `floem-editor-core` from a git rev, plus `lapce-xi-rope = "0.3.2"`. The latest lapce-xi-rope is 0.4.0 (2025-12-19, Apache-2.0) [V, [lapce `Cargo.toml`](https://github.com/lapce/lapce/blob/master/Cargo.toml)]. The original `xi-rope` is 0.3.0 from 2019 and dead [V].
- **VS Code (for comparison).** Uses a piece tree: a piece table plus a red-black tree with cached line breaks. The old line-array model needed about 600 MB for a 35 MB file [V, [VS Code blog 2018](https://code.visualstudio.com/blogs/2018/03/23/text-buffer-reimplementation)].

#### Rope candidates

| Crate | Version / date | License | Index model | Notes |
|---|---|---|---|---|
| [ropey](https://crates.io/crates/ropey) 1.x | 1.6.1 / 2023-10-18 | MIT OR Apache-2.0 | char indices, plus byte slices and UTF-16 conversion (added in 1.2.0) | Proven in Helix. O(1) clones that can be "sent to other threads for both reading and writing". The vendor claims 1.8 M+ small inserts per second and about 10% memory overhead [V, README; vendor numbers, not ours]. |
| ropey 2.0 | 2.0.0-beta.1 / 2025-08-02 | same | **byte indices**. UTF-16 is the optional `metric_utf16` feature. `LineType` is chosen per call | Pre-release [V, [docs.rs](https://docs.rs/ropey/2.0.0-beta.1/ropey/)]. |
| [crop](https://crates.io/crates/crop) | 0.4.3 / 2025-04-25 | MIT | **byte offsets**. The `utf16-metric` and `graphemes` features exist [V, docs.rs features] | B-tree. A clone costs 16 bytes. Only LF and CRLF line breaks. Vendor benchmarks claim it is faster than ropey [V, README]. |

#### Incremental syntax: tree-sitter

- **Crate.** [tree-sitter](https://crates.io/crates/tree-sitter) 0.27.2, released 2026-11-07, MIT [V].
- **Parser API** [V, [docs.rs Parser](https://docs.rs/tree-sitter/latest/tree_sitter/struct.Parser.html)]:
  - `parse(text, old_tree: Option<&Tree>)`.
  - `parse_with_options(callback(byte, Point) -> chunk, old_tree, options)`: "Parse text provided in chunks by a callback". This feeds a rope directly.
  - `set_included_ranges` for injections.
- **Edit protocol.** Edit the old tree first, with `InputEdit { start_byte, old_end_byte, new_end_byte, start/old_end/new_end points }`, then reparse with it. The new tree "shares structure with the old one" [V, [advanced parsing](https://tree-sitter.github.io/tree-sitter/using-parsers/3-advanced-parsing.html)].
- **Queries.** `highlights.scm`, `injections.scm` and `locals.scm` [V, [syntax highlighting](https://tree-sitter.github.io/tree-sitter/3-syntax-highlighting.html)].
- **Caveat.** The stock `tree-sitter-highlight` `Highlighter::highlight(config, source: &[u8], ...)` takes the full source and has no old-tree parameter [V, docs.rs 0.27.2]. Editors instead run highlight queries with a `QueryCursor` restricted to the visible byte range of the incrementally parsed tree. That is what tree-house exists for [U on its internals].
- **Luau grammars** [V, GitHub search and crates.io]:
  - [`tree-sitter-grammars/tree-sitter-luau`](https://github.com/tree-sitter-grammars/tree-sitter-luau). MIT, pushed 2026-09-13. Crate [`tree-sitter-luau`](https://crates.io/crates/tree-sitter-luau) 1.2.0 (2024-12-22) depends on `tree-sitter-language = "0.1"`. Ships `folds.scm`, `highlights.scm`, `indents.scm`, `injections.scm` and `locals.scm`.
  - Helix pins [`polychromatist/tree-sitter-luau`](https://github.com/polychromatist/tree-sitter-luau) at rev `ec187cafba510cddac265329ca7831ec6f3b9955` (MIT, 21 stars) [V, helix `languages.toml`]. Helix's language table shows luau with highlighting, textobjects, auto-indent and `luau-lsp` [V, [lang-support](https://docs.helix-editor.com/lang-support.html)].
  - Compatibility of crate 1.2.0 with tree-sitter 0.27 through `tree-sitter-language` 0.1: [U]. Test before relying on it.
- **Shaping alternative.** [cosmic-text](https://crates.io/crates/cosmic-text) 0.19.0 (2026-04-22, MIT OR Apache-2.0) is an alternative shaping and layout engine [V for the version]. It is not needed: epaint already shapes with harfrust.

#### Existing egui code editors [V, crates.io search "egui code editor"]

- [`egui_code_editor`](https://github.com/p4ymak/egui_code_editor) 0.5.0 (2026-11-03, MIT, `egui = "0.37"`, about 101k downloads). It wraps `egui::TextEdit::multiline(text).layouter(...)` [V, `src/lib.rs`], so it inherits every `TextEdit` limit above. Its highlighting is keyword-set based.
- `egui-pop-editors` 0.9.0. First released 2026-10-18, 1,061 downloads. Describes itself as "virtualised" editors plus a PTY terminal. Too new to judge [V facts, U quality].
- `pite-editor` 0.3.0: "LSP code pane", 19 downloads.
- None is comparable to Helix, Zed or Lapce. Lapce uses floem, not egui [V].

#### Recommendation: build a custom editor widget on a rope

The confidence is high on the direction and medium on the effort.

1. **Buffer.** `ropey` 1.6.1. It is stable, Helix-proven, and has char, byte and UTF-16 conversion built in. `crop` is the byte-native alternative. Revisit ropey 2.0 when it is stable.
2. **One edit primitive.** Use a Helix-style `ChangeSet`. Each applied edit yields all four of these at once:
   - (a) the rope mutation;
   - (b) a tree-sitter `InputEdit`;
   - (c) an LSP `TextDocumentContentChangeEvent` with a UTF-16 range;
   - (d) the inverted change for undo.
   This is the core architectural seam. Undo becomes a revision tree with an explicit grouping policy (word or command boundaries, not a 1 s timer).
3. **Selections.** `Vec<Range>` plus a primary index, from day one, so multi-cursor is not a retrofit.
4. **Rendering.**
   - Use `ScrollArea::show_viewport`.
   - For each visible line, build a `LayoutJob` from rope slices plus highlight spans, then get a `Galley` through `ui.fonts_mut(...)`. egui caches galleys by job [U on the cache key].
   - Paint selections, cursors, the gutter, diagnostics squiggles and inlay hints with `Painter`.
   - Use a fixed line height to start, as monospace with no wrap. Soft wrap needs a line → visual-row map later.
5. **Input.** Consume egui `Event`s directly: text, keys, copy/cut/paste and IME. Set `PlatformOutput.ime` yourself.
6. **Keep `TextEdit`** for single-line UI fields.
7. **Effort.** Roughly 2–4 k LOC for a baseline that is better than today's [H].

The order matters: do this **before** LSP. LSP sync, diagnostics placement, the git gutter and folding all hang off this model.

**Stopgap if LSP must come first:** keep `TextEdit` and send full-document `didChange` events (no range). This works for small Luau files [U: that the spec's content-change union allows the range-less full-text variant even under Incremental sync. I believe it does but did not quote it].

---

### 5. Terminal

**Backend.** [alacritty_terminal](https://crates.io/crates/alacritty_terminal) 0.26.0 (2026-04-06, Apache-2.0) [V].
- It contains its own PTY layer. `alacritty_terminal/src/tty/windows/` has `conpty.rs`, `child.rs`, `blocking.rs` and `mod.rs` [V, GitHub API].
- Windows deps are `miow`, `piper` and `windows-sys` (Win32 Console). Unix uses `rustix-openpty` [V, [`alacritty_terminal/Cargo.toml`](https://github.com/alacritty/alacritty/blob/master/alacritty_terminal/Cargo.toml)].
- Zed's `crates/terminal` depends on `alacritty_terminal` (a git fork, `zed-industries/alacritty`, pinned rev) plus `vte` [V, zed `Cargo.toml` and `crates/terminal/Cargo.toml`]. Lapce also uses alacritty_terminal at a git rev [V].

**ConPTY.** `CreatePseudoConsole` requires "Windows 10 October 2018 Update (version 1809)" [V, [Microsoft Learn](https://learn.microsoft.com/en-us/windows/console/createpseudoconsole)]. The owner's Windows 10 19044 is newer, so it qualifies.

**Alternatives.**
- [portable-pty](https://crates.io/crates/portable-pty) 0.9.0 (2025-02-11, MIT, from the wezterm repo) [V]. It is a PTY only, so the grid and parser would still be needed.
- [vte](https://crates.io/crates/vte) 0.15.0 (2025-02-02, Apache-2.0 OR MIT) [V]. It is the parser only.

**egui widget.** [egui_term](https://github.com/Harzu/egui_term): "Terminal emulator widget powered by EGUI framework and alacritty terminal backend". MIT, 76 stars, pushed 2026-10-26 [V].
- crates.io still has only 0.1.0 (2025-04-24).
- Its `main` uses `egui = "0.35"` and `alacritty_terminal = "0.26"` [V, its `Cargo.toml`].
- It does not match AtomaCode's egui 0.36. Use it as a reference or vendor and port it.

**Recommendation.**
- Use `alacritty_terminal` for the PTY, parser and grid.
- Write a custom egui renderer: cells to per-row `LayoutJob`s, plus key → VT encoding. egui_term is the template.
- The same component serves tasks and DAP `runInTerminal`.

---

### 6. Search and fuzzy finding

**Project search.**
- VS Code shells out to ripgrep [V]. Helix-term links ripgrep's libraries: `ignore = "0.4"`, `grep-regex = "0.1"`, `grep-searcher = "0.1"` [V, [helix-term `Cargo.toml`](https://github.com/helix-editor/helix/blob/master/helix-term/Cargo.toml)].
- Zed does its own in-process search over buffers: `aho_corasick` for literals and `fancy_regex` for regex [V, [`crates/project/src/search.rs`](https://github.com/zed-industries/zed/blob/main/crates/project/src/search.rs)].
- Crates:
  - [ignore](https://crates.io/crates/ignore) 0.4.34 (2026-10-27). `WalkBuilder` and `build_parallel`. Respects `.ignore`, `.gitignore`, `.git/info/exclude` and the global git excludes. Skips hidden files by default [V, docs.rs].
  - [grep-searcher](https://crates.io/crates/grep-searcher) 0.1.17 (2026-07-15) [V].
  - [grep-regex](https://crates.io/crates/grep-regex) 0.1.14 (2025-10-16) [V].
  - All three are Unlicense OR MIT.
- **Recommendation:** use these three. Search unsaved buffers from the in-memory ropes, which matters because disk is stale for dirty files [U on how the others handle this].

**Fuzzy matching.**
- [nucleo](https://crates.io/crates/nucleo) 0.5.0 (2024-04-02) and [nucleo-matcher](https://crates.io/crates/nucleo-matcher) 0.3.1 (2024-02-20). MPL-2.0. Repo pushed 2026-06-24 [V].
  - The README claims it is about 6× faster than skim and `fuzzy-matcher` and handles graphemes correctly. It calls `nucleo-matcher` "finished and ready for widespread use" [V; vendor claims].
  - Used by Helix (`nucleo = "0.5.0"`) and Zed (`nucleo = { package = "nucleo-matcher", version = "0.3" }`) [V].
- [fuzzy-matcher](https://crates.io/crates/fuzzy-matcher) 0.3.7 (2020-10-04). The repo is **archived** [V]. Avoid it.
- **Recommendation:** `nucleo-matcher` for the file finder, palette and symbol pickers. Use `nucleo` (threaded) only if the file lists get large.
- MPL-2.0 is file-level copyleft. Using the crate unmodified is fine [U: legal reading, not advice].

---

### 7. Git

- **Zed shells out to the git CLI** [V].
  - `crates/git/Cargo.toml` has no git2 or gix. The workspace `Cargo.toml` has neither.
  - `repository.rs` runs commands through a `GitBinary` wrapper (`git.build_command(&args)`).
  - Status uses `status --porcelain=v1 --untracked-files=all --no-renames -z --`, and `status.rs` parses the NUL-split output [V, [`crates/git/src`](https://github.com/zed-industries/zed/tree/main/crates/git/src): `blame.rs`, `commit.rs`, `repository.rs`, `stash.rs`, `status.rs`, ...].
- **VS Code** needs an installed Git: "VS Code uses this installation for Git operations" [V, SCM overview].
- **Helix** uses `gix = "0.85.0"` (optional, features `status`, `attributes`, ...) plus `imara-diff = "0.2.0"` for its diff gutter [V, [helix-vcs `Cargo.toml`](https://github.com/helix-editor/helix/blob/master/helix-vcs/Cargo.toml)].
- **Lapce** uses `git2 = "0.21.0"` with `vendored-openssl` and `vendored-libgit2` [V].

| Crate | Version / date | License | Fit |
|---|---|---|---|
| [gix](https://crates.io/crates/gix) | 0.90.0 / 2026-10-22 | MIT OR Apache-2.0 | Pure Rust. **Not done:** `push`, index add/remove (staging), stash, merge and rebase orchestration, and full checkout. **Done:** clone, fetch, commit-from-tree, tree and worktree diffs, credentials. `gix-blame` handles single-file blame only [V, [crate-status.md](https://github.com/GitoxideLabs/gitoxide/blob/main/crate-status.md)]. |
| [git2](https://crates.io/crates/git2) | 0.21.0 / 2026-05-18 | MIT OR Apache-2.0 | Bindings to libgit2 1.9.7, which is bundled. https and ssh are off by default and need OpenSSL/libssh2 [V, README]. Needs a C toolchain [U]. |
| [imara-diff](https://crates.io/crates/imara-diff) | 0.2.0 / 2025-06-14 | Apache-2.0 | "A high performance library for computing diffs" [V]. |

**Recommendation.**
- Use the git CLI for everything that mutates: stage or unstage (including hunks via `git apply --cached`), commit, push/pull/fetch, stash, branch and blame.
- Use the CLI for status too: porcelain v1 `-z`, as Zed does.
- For the gutter diff, get the HEAD or index blob with `git show :path` once per file. Then run `imara-diff` against the live rope on each edit.
- This adds no C build and works with the user's credentials and hooks.
- Add `gix` later only if CLI latency shows up in profiles [H].

---

### 8. Extensibility (later phase)

- **VS Code.** Extensions run in an "Extension Host": local Node.js, web (WebWorker) or remote Node.js. Placement depends on `extensionKind`, and activation is lazy. The host keeps extensions from slowing or modifying the UI [V, [extension host](https://code.visualstudio.com/api/advanced-topics/extension-host)]. That the host is a separate OS process [U: that page doesn't say].
- **Zed.**
  - An extension is an `extension.toml` manifest plus optional Rust compiled to WebAssembly (`wasm32-wasip2`, the `zed_extension_api` crate, `cdylib`, `register_extension!`).
  - Only language-server, context-server and debugger extensions need code. Themes, grammars and snippets are data [V, [developing extensions](https://zed.dev/docs/extensions/developing-extensions.md)].
  - WIT worlds are versioned under `crates/extension_api/wit/since_v0.0.1 … since_v0.8.0` [V, GitHub API]. The host is `wasmtime = "48.0.7"` [V, zed `Cargo.toml`].
  - Latest wasmtime is 51.0.0-rc.1 (2026-11-05, Apache-2.0 WITH LLVM-exception) [V].
- **Helix.** [PR #8675](https://github.com/helix-editor/helix/pull/8675), "Add Steel as an optional plugin system" (Scheme). Draft, open since 2023-10-31, updated 2026-10-22 [V].
- **AtomaCode.**
  - Ship data-only extension points first: language registry (grammar + queries + LSP command), themes, tasks and keymaps. These cover most of what Zed's extensions do without running code.
  - Add a WASM component host with versioned WIT later, if needed.
  - The owner's own language could ship as such a "language pack" [H].

---

### Crate register

All facts from the crates.io API today [V].

| Crate | Latest seen | Released | License |
|---|---|---|---|
| egui / eframe | 0.37.0 (AtomaCode on 0.36) | 2026-10-15 | MIT OR Apache-2.0 |
| ropey | 1.6.1 stable; 2.0.0-beta.1 | 2023-10-18; 2025-08-02 | MIT OR Apache-2.0 |
| crop | 0.4.3 | 2025-04-25 | MIT |
| tree-sitter | 0.27.2 | 2026-11-07 | MIT |
| tree-sitter-luau | 1.2.0 | 2024-12-22 | MIT (repo) |
| tree-house | 0.4.0 | 2026-05-31 | MPL-2.0 |
| lsp-types | 0.97.0 | 2024-06-04 | MIT |
| ls-types | 0.0.6 | 2026-03-08 | MIT |
| async-lsp | 0.2.4 | 2026-04-24 | MIT OR Apache-2.0 |
| lsp-server | 0.10.0 | 2026-07-16 | MIT OR Apache-2.0 |
| emmy_dap_types | 0.2.0 | 2025-11-18 | MIT |
| dap | 0.4.1-alpha1 | 2023-09-19 | MIT |
| alacritty_terminal | 0.26.0 | 2026-04-06 | Apache-2.0 |
| portable-pty | 0.9.0 | 2025-02-11 | MIT |
| vte | 0.15.0 | 2025-02-02 | Apache-2.0 OR MIT |
| egui_term | 0.1.0 (main on egui 0.35) | 2025-04-24 | MIT |
| ignore | 0.4.34 | 2026-10-27 | Unlicense OR MIT |
| grep-searcher | 0.1.17 | 2026-07-15 | Unlicense OR MIT |
| grep-regex | 0.1.14 | 2025-10-16 | Unlicense OR MIT |
| nucleo / nucleo-matcher | 0.5.0 / 0.3.1 | 2024-04-02 / 2024-02-20 | MPL-2.0 |
| gix | 0.90.0 | 2026-10-22 | MIT OR Apache-2.0 |
| git2 | 0.21.0 | 2026-05-18 | MIT OR Apache-2.0 |
| imara-diff | 0.2.0 | 2025-06-14 | Apache-2.0 |
| notify | 8.2.2 stable; 9.0.0-rc.8 | rc: 2026-11-09 | CC0-1.0 (rc) |
| cosmic-text | 0.19.0 | 2026-04-22 | MIT OR Apache-2.0 |
| wasmtime | 51.0.0-rc.1 | 2026-11-05 | Apache-2.0 WITH LLVM-exception |

---

### Open questions and risks

1. **Custom editor widget is the critical path.**
   - IME (CJK) handling, AccessKit (TextEdit just got `SetValue` in 0.37; a custom widget loses that), CRLF preservation, tabs vs. spaces column math, grapheme-aware cursor movement and bidi are all things you own.
   - This is the main schedule risk [H].
   - It needs an ADR (AGENTS.md: major architectural change → owner approval).
2. **egui upgrade cadence.** 0.37 is out. `egui_code_editor` 0.5 needs 0.37, and egui_term `main` is on 0.35. Decide whether AtomaCode tracks the latest egui. Upgrading also brings `CompletionPopup` and the glyph-provider hooks.
3. **The LSP types crate is a fork-everyone situation.** `lsp-types` has had no release since 2024-06. Pick 0.97 and plan to vendor it, as Helix did.
4. **luau-lsp specifics are unknown.**
   - Does it support `positionEncoding` other than UTF-16? Does it use pull or push diagnostics? The README doesn't say. Assume UTF-16 and support both [U].
   - It expects Rojo-style `sourcemap.json` and type-definition files for Roblox APIs. rustudio would need to emit its own definitions and sourcemap to get typed completions [V that the README describes Rojo sourcemaps; U on the rustudio fit].
5. **Who is the debug adapter?** No Luau DAP adapter for rustudio exists in this research. The IDE side of DAP is cheap. The adapter inside rustudio is the real work [U: I did not search for Luau DAP adapters].
6. **Git CLI dependency.** Shelling out requires Git on PATH. The installers (three per project memory) must detect it and degrade gracefully, or document the prerequisite.
7. **Licenses.**
   - nucleo and tree-house are MPL-2.0 (file-level copyleft).
   - Zed's editor crates are GPL-family, so do not copy code from them. GPUI is Apache-2.0 [U: I did not open Zed's license files].
   - Helix is MPL-2.0 [U].
8. **Large files.** A rope makes editing scale. tree-sitter reparsing, LSP sync and per-frame galley building do not scale without limits. Define a threshold (for example, 10 MB [H]) above which syntax and LSP are disabled, as VS Code's `editor.largeFileOptimizations` does [U].
9. **Performance numbers here are vendor claims.** That covers ropey, crop and nucleo. None was measured on the owner's machine. AGENTS.md requires a baseline benchmark before choosing on speed. A typing-latency and scroll benchmark on a 100k-line file, TextEdit vs. the prototype, would settle question 1 with data.
10. **Windows terminal quirks.** ConPTY resize, Ctrl+C semantics and shell-integration escape codes need testing on Windows 10 19044. Zed's use of a *forked* alacritty suggests upstream gaps [U on the reason for the fork].

---

## Part B: what an agent-harness GUI needs (AtomaCode research)

Date: 2026-11-12. Scope: research only, no repo files changed.

**Legend.** **[V]** = verified: read this session from the cited primary source. **[U]** = unverified: inference, memory, or a secondary source. Every source was fetched through a summarising fetch tool. Exact identifiers below are the strings that tool returned from the page or file. A small risk of summariser error remains, so re-check any identifier before you code against it.

**Terminology note.** T3 Code's own FAQ says T3 Code "is not a harness". It says it "sits above" harnesses: Claude Code (the Agent SDK) and Codex (the App Server) are the harnesses ([faq.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/faq.md)) **[V]**. So the owner's word "harness" means what T3 calls a "control plane" GUI over existing agents. This document uses "harness GUI" in that sense.

---

### Summary

**What T3 Code is, in 5 lines**

1. T3 Code is an MIT-licensed, open-source "control plane for coding agents" from pingdotgg, at github.com/pingdotgg/t3code **[V]**.
2. A local Node/TypeScript server (Effect, node-pty, SQLite) owns the agent processes, terminals, git and files. Web (React), Electron 44 desktop and mobile clients drive it over authenticated RPC **[V]**.
3. Codex runs natively through `codex app-server` JSON-RPC over stdio. Claude runs through `@anthropic-ai/claude-agent-sdk`. Most other agents run through ACP or vendor SDKs **[V]**.
4. Features: threads and projects, per-thread git worktrees, diff review, commit/push/PR, 4 permission modes, checkpoints in hidden git refs with revert, terminals, a model picker, queued and steered messages, attachments, slash commands, and an MCP server for outside agents **[V]**.
5. Its key design is a provider-agnostic, event-sourced orchestration core. Per-agent adapters map each agent into normalized commands and events **[V]**.

**Recommended protocol strategy for a Rust/egui IDE**

- **Phase 1: speak ACP only, as a client.** Use the `agent-client-protocol` crate (Apache-2.0, v5.2.0, updated 2026-11-10).
  - ACP gives one stdio JSON-RPC protocol for 51 listed agents. Gemini CLI, Cursor, OpenCode, Copilot, Kiro, Goose and Cline speak it directly. Claude reaches it through `claude-agent-acp` and Codex through `codex-acp` **[V]**.
  - ACP lets the client own file writes (`fs/write_text_file`) and terminals (`terminal/*`). That is exactly the hook an IDE needs to route agent edits through its buffers and review UI **[V]**.
- **Phase 2, only if adapter gaps hurt: add a native Codex `app-server` driver.** It is JSONL JSON-RPC over stdio and schema-generated (`codex app-server generate-json-schema`). It exposes things ACP v1 lacks portably: `thread/revert`, `turn/steer`, `turn/diff/updated` and sandbox policies **[V]**.
- **Phase 3, last: a native Claude driver.** Without an official Rust SDK, the only path is spawning `claude` with stream-json and re-implementing the SDK's control protocol (`control_request`/`control_response`). That protocol lives in SDK source. I did not find it documented as a public contract **[V for source; U for "undocumented"]**.
- **Why this order:** T3 Code itself ended up with native drivers for its two flagship agents and ACP for the long tail **[V]**. A one-person Rust IDE should invert that, starting with the long tail's single protocol. Keep an internal Thread/Turn/Item model modelled on ACP's `session/update` kinds, so native drivers can slot in later **[U: recommendation]**.
- **Confidence:**
  - Medium-high that ACP is the right first protocol.
  - Medium that adapters will be "good enough" for Claude/Codex. T3 notes ACP agents cannot rewind their conversation on revert ([providers-acp.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-acp.md)) **[V]**.
  - Policy risk on Claude subscription use is open (see Risks).

---

### 1. T3 Code

#### 1.1 Identity

- **Repo, licence, pitch:** github.com/pingdotgg/t3code, MIT, "the open-source control plane for coding agents". Hosted web app at app.t3.codes ([README](https://github.com/pingdotgg/t3code)) **[V]**.
- **Install:** desktop app for macOS, Windows and Linux (Homebrew, winget/Scoop, AUR, Nix, .deb). Also a `t3` CLI that starts the server and opens the web app (`npx t3@latest`), plus iOS/Android remotes ([README](https://raw.githubusercontent.com/pingdotgg/t3code/main/README.md)) **[V]**.
- **Versions:** `apps/server/package.json` is `t3` v0.1.9. The desktop is `@t3tools/desktop` v0.1.9, main `dist-electron/boot.cjs`, `electron` 44.10.1 ([apps/desktop/package.json](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/desktop/package.json)) **[V]**.
- **Supported agents:** Claude Code, Codex, Cursor, OpenCode, Grok Build, Antigravity, Kiro, Pi, Muse Code, fx, plus "any ACP-compatible agent" (README) **[V]**.

#### 1.2 Architecture

- **Server owns execution.** It owns provider processes, terminals, Git and project files. Web, desktop and mobile control it over authenticated RPC, and the desktop app bundles a server ([docs/internals/overview.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/internals/overview.md)) **[V]**.
- **RPC:** Effect RPC (`effect/rpc`, `RpcGroup`) in a group named `WsRpcGroup` with a `WS_METHODS` map ([packages/contracts/src/rpc.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/packages/contracts/src/rpc.ts)) **[V]**. The transport is WebSocket **[U: inferred from names]**.
  - Method groups include `projects.*`, `terminal.*` (open, attach, observe, write, resize, clear, close), `git.*`, `vcs.*`, `provider.auth.*`, `attachments.*`, `mcpApps.*` and `agentSessions.scan/import` **[V]**.
- **Orchestration, event-sourced:**
  - `apps/server/src/orchestration-v2/Orchestrator.ts` serialises commands and decides events.
  - `EventSink.ts` commits events, projections, the command receipt and outbox effects in one DB transaction.
  - `EffectWorker.ts` runs side effects after the intent is recorded. `ProjectionMaintenance.ts` prunes old events.
  - Clients resume from a snapshot when their cursor falls behind. All of this is in overview.md **[V]**.
- **Persistence:** `apps/server/src/persistence/` holds `Sqlite.ts`, `Migrations/`, `OrchestrationEventStore.ts` and `ProviderSessionRuntime.ts` ([tree](https://github.com/pingdotgg/t3code/tree/main/apps/server/src/persistence)) **[V]**. The SQLite driver is not identified **[U]**.
- **Checkpoints:** `apps/server/src/checkpointing/CheckpointStore.ts` stores workspace state in hidden Git refs, so the user's branch gets no extra commits. "If a provider cannot roll back its conversation, the operation must be rejected before the filesystem changes" (overview.md) **[V]**.
  - The store delegates to VCS drivers: `captureCheckpoint`, `restoreCheckpoint`, `diffCheckpoints` (`"patch"`/`"numstat"`) and `listAuthoredPaths` ([CheckpointStore.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/src/checkpointing/CheckpointStore.ts)) **[V]**.
- **Server dependencies:** `@anthropic-ai/claude-agent-sdk` ^0.3.321, `@cursor/sdk` 1.2.0, `node-pty` ^1.2.0-beta.15, `diff` 8.0.3, `stream-json` 3.7.0 and `effect` ([apps/server/package.json](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/package.json)) **[V]**.
- **Web client:** React with TanStack Router, `@pierre/diffs` (diff renderer), `react-markdown` + `remark-gfm`, and Tiptap (composer). It has a `build:ghostty-wasm` script, no xterm, and no code editor (CodeMirror/Monaco absent) ([apps/web/package.json](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/web/package.json)) **[V]**.
  - T3 is a harness GUI, not an IDE. AtomaCode's IDE half has no equivalent in T3 **[U: inference]**.

#### 1.3 How T3 drives each agent

- **Codex:** spawns `<binary> app-server` and sets `CODEX_HOME` and `CODEX_INTERNAL_ORIGINATOR_OVERRIDE="T3 Code"`. It uses the in-repo package `effect-codex-app-server` (`/client`, `/schema`, `/errors`) ([CodexProvider.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/src/provider/CodexProvider.ts)) **[V]**.
  - **Probes:** `initialize` (with `experimentalApi: true`), the `initialized` notification, `account/read`, `model/list`, `skills/list`, `config/read` and `account/rateLimits/read` **[V]**.
  - **Turns:** handled in `orchestration-v2/Adapters/CodexAdapterV2.ts`, which also uses `thread/inject_items`, `thread/read` and `thread/sample`. It opts out of `turn/diff/updated` via `optOutNotificationMethods` ([CodexAdapterV2.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts)) **[V]**.
  - **Mode mapping** (same file) **[V]**:

    | T3 mode | `approvalPolicy` | `approvalsReviewer` | `sandboxPolicy` |
    |---|---|---|---|
    | `approval-required` | `untrusted` | `user` | `readOnly` |
    | `auto-accept-edits` | `on-request` | `user` | `workspaceWrite` |
    | `auto` | `on-request` | `auto_review` | `workspaceWrite` |
    | `full-access` | `never` | `user` | `dangerFullAccess` |

  - **Approval replies** use legacy decision mapping: `accept` to `"approved"`, `acceptForSession` to `"approved_for_session"`, `decline` to a `denied` object, and `cancel` to `"abort"` (same file) **[V]**.
- **Claude:** `query()` from the Agent SDK, built in `orchestration-v2/Adapters/ClaudeAdapterV2.ts` ([ClaudeAdapterV2.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts)) **[V]**. The options it sets:
  - `systemPrompt: {type:"preset", preset:"claude_code", append}`, `includePartialMessages: true`, `permissionMode` (default `"default"`, or `"bypassPermissions"` for skip-permissions), `canUseTool`, and `resume`/`sessionId`/`resumeSessionAt`.
  - Forking via the SDK's `forkClaudeSession`. MCP servers are set after start with `setMcpServers`, "keeping credentials off argv". A `SubagentStart` hook.
  - Interrupts via `queryRuntime.interrupt()`. All of this is in the same file **[V]**.
  - A capability probe runs `query()` with a never-yielding prompt to read init data without a model request ([ClaudeProvider.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/apps/server/src/provider/ClaudeProvider.ts)) **[V]**.
- **ACP and others:** packages `effect-acp`, `provider-acp`, `provider-acp-registry`, `provider-opencode`, `provider-cursor`, `provider-grok`, `provider-kiro`, `provider-pi`, `provider-muse` and `provider-fx` ([packages/](https://github.com/pingdotgg/t3code/tree/main/packages)) **[V]**.
  - ACP agents come from the ACP Registry or a "Local ACP command", which T3 launches "directly, without shell expansion" ([providers-acp.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/providers-acp.md)) **[V]**.

#### 1.4 Feature list (user docs)

- **Permission modes:** Supervised, Auto-accept edits, Auto (provider auto-review) and Full access. The initial default is Full access, projects can override it, and admins can cap modes ([permission-modes.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/permission-modes.md)) **[V]**.
  - Approvals appear inline in the conversation, and subagent requests carry the subagent's name.
  - On Claude, typing a reply declines the pending request and sends the text as feedback (same doc) **[V]**.
- **Threads:**
  - Projects are optional; a project-less thread uses a `~/.t3/scratch` folder.
  - "New worktree" gives a thread its own branch and working directory.
  - A multi-model send creates one thread and worktree per model.
  - Side chats, subagents listed under "Agents", and pinned/snoozed/settled sections with Undo ([thread-sidebar.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/thread-sidebar.md)) **[V]**.
- **Source control:**
  - Per-turn diffs that exclude files brought in by pull/merge/rebase, a branch comparison, and per-commit review.
  - Commit/push/PR with generated messages, and forges GitHub, GitLab, Forgejo, Gitea, Bitbucket, Azure DevOps and others.
  - "Restore returns the complete saved workspace" ([source-control.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/source-control.md)) **[V]**.
- **Composer:**
  - Up to 100 attachments; images up to 10 MiB, 80 MiB of images per message; drag and paste; pasting 32 KiB or more of text becomes a file.
  - `@` mentions threads or models, `#` finds PRs, `/` opens commands (`/compact`, `/clear`, `/goal`) and `$` opens skills.
  - Queue or steer while a turn runs; prompt stash; dictation ([composer.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/composer.md)) **[V]**.
- **Terminal:** server-side scrollback of 5,000 lines / 8 MiB per terminal, restored on reconnect ([terminal.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/terminal.md)) **[V]**.
- **Outside agents:** each environment exposes an MCP server at `<address>/mcp` (remote HTTP + OAuth). Tools include `t3_thread_launch`, `t3_thread_wait`, `t3_thread_read`, `t3_thread_list` and `t3_thread_search` ([outside-agents.md](https://raw.githubusercontent.com/pingdotgg/t3code/main/docs/user/outside-agents.md)) **[V]**.
- **Other docs present:** keybindings, keyboard-focus, mobile-notifications, usage (limits), secrets (1Password), voice-input and remote-access ([docs/user](https://github.com/pingdotgg/t3code/tree/main/docs/user)) **[V, file names only]**.
- **Platforms:** Windows, macOS and Linux supported; "Windows users can run agents inside WSL" (faq.md) **[V]**.

---

### 2. Agent drive protocols

#### 2a. OpenAI Codex `codex app-server`

Source: official doc (developers.openai.com/codex/app-server redirects with HTTP 308 to [learn.chatgpt.com/docs/app-server.md](https://learn.chatgpt.com/docs/app-server.md)), plus [codex-rs/app-server/README.md](https://github.com/openai/codex/tree/main/codex-rs/app-server).

- **Purpose:** "the interface Codex uses to power rich clients (for example, the Codex VS Code extension)" **[V]**.
- **Transport:**
  - JSON-RPC 2.0 with the `"jsonrpc":"2.0"` field omitted, over newline-delimited JSON on stdio by default **[V]**.
  - `ws://IP:PORT` is "experimental and unsupported"; Unix socket and `off` also exist **[V]**.
  - Overload is rejected with error `-32001`, and clients should back off and retry **[V, search snippet of the same doc]**.
- **Lifecycle:**
  - `initialize` with `clientInfo{name,title,version}` and optional `capabilities{experimentalApi, optOutNotificationMethods, requestAttestation, ...}`. The response includes the user agent, `platformFamily` and `platformOs` **[V]**.
  - Then the `initialized` notification. Earlier requests get `Not initialized` **[V]**.
- **Threads:**
  - `thread/start {model, cwd, approvalPolicy, sandbox, serviceName}` emits `thread/started` **[V]**.
  - `thread/resume {threadId, excludeTurns}` and `thread/fork {threadId, lastTurnId, excludeTurns, ephemeral}` **[V]**.
  - The README release notes say `thread/rollback` "has been removed from the API" in favour of `thread/revert` **[V]**.
  - Other thread methods named: `thread/list`, `thread/read`, `thread/search`, `thread/archive` and `thread/delete` **[V]**.
- **Turns:**
  - `turn/start {threadId, input, cwd, approvalPolicy, sandboxPolicy, model, effort, summary, outputSchema, collaborationMode, toolOutput, ...}` **[V]**.
  - Input item types are `text{text}`, `image{url}` and `localImage{path}`, plus `skill` and `mention` **[V]**.
  - `turn/steer {threadId, input, expectedTurnId}` fails if no turn is active. `turn/interrupt {threadId, turnId}` ends the turn with `status:"interrupted"` **[V]**.
- **Notifications:**
  - `turn/started`; `turn/completed` (`completed|interrupted|failed`); `item/started`; `item/completed` ("authoritative final state") **[V]**.
  - `item/agentMessage/delta` and `item/commandExecution/outputDelta` **[V]**.
  - `turn/diff/updated {threadId, turnId, diff}` and `turn/plan/updated` (steps `pending|inProgress|completed`) **[V]**.
  - `thread/tokenUsage/updated` (payload not documented) and `serverRequest/resolved` **[V]**.
- **Item types:**
  - `commandExecution{command, cwd, status, commandActions, aggregatedOutput?, exitCode?, durationMs?}` **[V]**.
  - `fileChange{changes:[{path, kind, diff}], status}` **[V]**.
  - `mcpToolCall{server, tool, arguments, result?, error?}`, `reasoning{summary, content}`, `agentMessage{text, phase?}` and `plan{text}` **[V]**.
- **Approvals (server to client requests):**
  - `item/commandExecution/requestApproval {itemId, threadId, turnId, reason?, command?, cwd?, commandActions?, proposedExecpolicyAmendment?, availableDecisions?, ...}`. Decisions: `accept`, `acceptForSession`, `decline`, `cancel`, `{acceptWithExecpolicyAmendment:{...}}` **[V]**.
  - `item/fileChange/requestApproval {itemId, threadId, turnId, reason?, grantRoot?}`. Decisions: `accept|acceptForSession|decline|cancel` **[V]**. The JSON key that carries the decision was not shown to me **[U]**.
  - Also `item/permissions/requestApproval`, `item/tool/requestUserInput`, `item/tool/call` (client-executed dynamic tools), `mcpServer/elicitation/request` and `account/chatgptAuthTokens/refresh` **[V]**.
- **Diffs and file changes:**
  - Per-item: `fileChange.changes[].diff`. Per-turn aggregate: `turn/diff/updated.diff` **[V]**.
  - Codex applies changes itself after approval. The doc does not describe client-owned writes for edits, only client-executed dynamic tools **[V: doc silent; U: "Codex writes"]**.
- **Sandbox policy types:** `readOnly`, `workspaceWrite`, `dangerFullAccess` and `externalSandbox{networkAccess}` **[V]**.
  - The [sandboxing doc](https://learn.chatgpt.com/docs/sandboxing.md) says `untrusted` approval policy is "Not selectable" any more, yet T3's adapter still sends it **[V, both; the conflict is unresolved]**.
- **Schemas:** `codex app-server generate-ts --out DIR` and `generate-json-schema --out DIR`, specific to the installed version **[V]**.
- **Rust types:** the crate `codex-app-server-protocol` exists in the codex-rs workspace ([codex-rs tree](https://github.com/openai/codex/tree/main/codex-rs)) **[V]**.
  - The crates.io crate of that name (v0.63.0, updated 2025-12-11) points to a **fork** (`namastexlabs/codex`), not openai ([crates.io API](https://crates.io/api/v1/crates/codex-app-server-protocol)) **[V]**.
  - Options: generate Rust types from the JSON schema, or take a git dependency on openai/codex **[U: recommendation]**.

Illustrative JSONL (field names from the doc; `<...>` marks values I did not verify):

```
{"id":0,"method":"initialize","params":{"clientInfo":{"name":"atomacode","title":"AtomaCode","version":"0.1.0"}}}
{"method":"initialized"}
{"id":1,"method":"thread/start","params":{"cwd":"C:\\proj","model":"<model>","approvalPolicy":"on-request","sandbox":"<mode>"}}
{"id":2,"method":"turn/start","params":{"threadId":"<id>","input":[{"type":"text","text":"fix the test"}]}}
<- {"method":"item/fileChange/requestApproval","id":7,"params":{"itemId":"..","threadId":"..","turnId":".."}}
-> {"id":7,"result":{"<decision key>":"accept"}}
```

#### 2b. Claude Code: headless CLI and Agent SDK

- **Headless CLI** ([code.claude.com/docs/en/headless](https://code.claude.com/docs/en/headless)) **[V]**:
  - Basics: `claude -p`, `--output-format text|json|stream-json`, and `--verbose` + `--include-partial-messages` for token streaming.
  - Stream events: `type:"stream_event"` (text deltas at `.event.delta.text`); `system/init` (model, tools, `mcp_servers`, `plugins`, `capabilities` array for feature detection such as `interrupt_receipt_v1`); `system/api_retry`; `assistant`/`user` messages, where subagent messages carry `parent_tool_use_id`; and a final `result` with cost and session metadata.
  - Session flags: `--continue`, `--resume <id|path-to-jsonl>`, `--allowedTools` (rule syntax such as `Bash(git diff *)`), `--permission-mode`, `--permission-prompt-tool`, `--permission-prompts none`, `--mcp-config`, `--append-system-prompt` and `--json-schema`.
  - `--bare` skips hooks, skills, plugins, MCP, CLAUDE.md and auto memory. It "will become the default for `-p` in a future release".
  - "To drive the same agent loop from a language other than Python or TypeScript, run the CLI as a subprocess" ([agent-sdk/overview](https://code.claude.com/docs/en/agent-sdk/overview)).
- **Permission modes:** `default` (alias `manual`), `acceptEdits`, `plan`, `auto` (classifier), `dontAsk` and `bypassPermissions` ([permission-modes](https://code.claude.com/docs/en/permission-modes)) **[V]**.
  - The Python SDK literal matches exactly: `"default","acceptEdits","plan","bypassPermissions","dontAsk","auto"` ([types.py](https://raw.githubusercontent.com/anthropics/claude-agent-sdk-python/main/src/claude_agent_sdk/types.py)) **[V]**.
  - From v2.1.302, `-p`/SDK runs with no mode set start in `default`, and approval-needing calls are denied unless something approves them **[V]**.
- **Permission evaluation order:** hooks, then deny rules, ask rules, permission mode, allow rules, and finally `canUseTool`. Mode can change mid-session with `setPermissionMode()` / `set_permission_mode()` ([agent-sdk/permissions](https://code.claude.com/docs/en/agent-sdk/permissions)) **[V]**.
- **`canUseTool`** ([agent-sdk/user-input](https://code.claude.com/docs/en/agent-sdk/user-input)) **[V]**:
  - Signature `(toolName, input, {signal, suggestions})`. Returns `{behavior:"allow", updatedInput, updatedPermissions?}` or `{behavior:"deny", message}`.
  - `AskUserQuestion` also arrives through `canUseTool`, with `questions[]{question, header, options[{label, description, preview?}], multiSelect}`. You answer with `updatedInput:{questions, answers}`.
  - Plan mode routes edits to the callback.
- **Hooks:** `PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `UserPromptSubmit`, `Stop`, `SubagentStop`, `PreCompact`, `Notification`, `SubagentStart` and `PermissionRequest` (types.py) **[V]**.
- **Sessions** ([agent-sdk/sessions](https://code.claude.com/docs/en/agent-sdk/sessions)) **[V]**:
  - Options `resume`, `continue`, `forkSession`; transcripts at `~/.claude/projects/<encoded-cwd>/*.jsonl`.
  - Functions `listSessions()`, `getSessionMessages()`, `renameSession()` and `tagSession()`.
  - "Sessions persist the conversation, not the filesystem."
- **Checkpoints** ([checkpointing](https://code.claude.com/docs/en/checkpointing)) **[V]**:
  - Snapshots before each prompt, the 100 most recent kept.
  - Not tracked: files changed only by Bash, most subagent edits, external edits, symlinks.
  - The SDK control subtype `rewind_files` exists (see below).
- **Wire control protocol: how the SDKs drive the binary** **[V, from SDK source]**:
  - The Python SDK always spawns `--output-format stream-json --verbose ... --input-format stream-json` ([subprocess_cli.py](https://raw.githubusercontent.com/anthropics/claude-agent-sdk-python/main/src/claude_agent_sdk/_internal/transport/subprocess_cli.py)).
  - With `can_use_tool` set, it adds `--permission-prompt-tool stdio`. `_configure_can_use_tool` does `replace(options, permission_prompt_tool_name="stdio")` and raises if both are set (types.py).
  - Envelope: `{"type":"control_request","request_id","request":{subtype,...}}` and `{"type":"control_response","response":{"subtype":"success"|"error","request_id",...}}`, plus `control_cancel_request` ([_internal/query.py](https://raw.githubusercontent.com/anthropics/claude-agent-sdk-python/main/src/claude_agent_sdk/_internal/query.py)).
  - SDK to CLI subtypes: `initialize`, `interrupt`, `set_permission_mode`, `set_model`, `rewind_files`, `mcp_status`, `get_context_usage`, `mcp_reconnect`, `mcp_toggle`, `stop_task`.
  - CLI to SDK subtypes: `can_use_tool` (`tool_name`, `input`, `permission_suggestions`, `tool_use_id`, `decision_reason`, ...), `hook_callback` and `mcp_message`. The last one lets SDK-hosted MCP servers run in-process.
  - User input lines look like `{"type":"user","message":{"role":"user","content":"..."}}` **[V as the SDK prompt-stream shape; U that it is byte-for-byte what reaches stdin]**.
- **MCP config:** `--mcp-config <file-or-json>` and `--strict-mcp-config`, or the SDK `mcpServers` / `setMcpServers` (headless page, T3 adapter) **[V]**.
- **Official Rust SDK: none found** **[V for each fact]**:
  - The docs list only Python and TypeScript.
  - crates.io `claude-agent-sdk` v0.1.1 (created and last updated 2025-09-30, 4,320 downloads) names its repository `github.com/anthropics/claude-agent-sdk-rust`, but that URL returns **404**. Its publisher is an individual account ([crates.io API](https://crates.io/api/v1/crates/claude-agent-sdk)).
  - Treat it as not official **[U on its provenance]**.
- **Licence of the SDK:** governed by Anthropic Commercial Terms. Branding: you may not call the product "Claude Code" (overview) **[V]**.

#### 2c. Agent Client Protocol (ACP)

- **Transport** ([protocol/transports](https://agentclientprotocol.com/protocol/transports)) **[V]**:
  - JSON-RPC 2.0, UTF-8. The client spawns the agent as a subprocess.
  - Messages are delimited by `\n` and MUST NOT contain embedded newlines. stdout carries only ACP messages; stderr is for logs.
  - Streamable HTTP is not yet in the spec. The Rust SDK ships an `-http` crate anyway (below).
- **Version:** integer `protocolVersion: 1`; schemas live in `schema/v1` and `schema/v2` ([initialization](https://agentclientprotocol.com/protocol/initialization), [repo](https://github.com/agentclientprotocol/agent-client-protocol)) **[V]**.
- **Methods** ([overview](https://agentclientprotocol.com/protocol/overview)) **[V]**:
  - Agent methods: `initialize`, `authenticate`, `session/new`, `session/prompt`; optional `session/load`, `logout`, `session/set_mode`.
  - Client methods: `session/request_permission`; optional `fs/read_text_file`, `fs/write_text_file`, `terminal/create|output|wait_for_exit|kill|release`.
  - Notifications: `session/update` (agent to client) and `session/cancel` (client to agent).
  - `session/resume` exists under `sessionCapabilities.resume` ([session-setup](https://agentclientprotocol.com/protocol/session-setup)) **[V]**.
- **initialize** **[V]**:
  - The client sends `clientCapabilities{fs{readTextFile, writeTextFile}, terminal, auth.terminal}` and `clientInfo`.
  - The agent returns `agentCapabilities{loadSession, promptCapabilities{image, audio, embeddedContext}, mcpCapabilities{http, sse}}`, `agentInfo` and `authMethods`.
- **session/new** takes `{cwd, mcpServers[]}`. Every agent must support stdio MCP entries (`name, command, args, env[]`); `http`/`sse` entries are gated by capability. `session/load` replays history as `session/update` (session-setup) **[V]**.
- **session/update kinds** ([prompt-turn](https://agentclientprotocol.com/protocol/prompt-turn)) **[V]**:
  - `user_message_chunk`, `agent_message_chunk`, `agent_thought_chunk`, `tool_call`, `tool_call_update`, `plan`.
  - `available_commands_update` (slash commands), `current_mode_update`, `config_option_update`, `session_info_update`.
  - `usage_update` (context usage and cost), `notice`, `compaction_update`, `compaction_summary_chunk`.
  - Stop reasons: `end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`.
  - On `session/cancel`, the client must answer pending permission requests with `cancelled`.
- **Tool calls** ([tool-calls](https://agentclientprotocol.com/protocol/tool-calls)) **[V]**:
  - Fields: `toolCallId`, `title`, `kind` (`read|edit|delete|move|search|execute|think|fetch|switch_mode|other`), `status` (`pending|in_progress|completed|failed`).
  - `content[]` holds `content` blocks, `{type:"diff", path, oldText|null, newText}`, or `{type:"terminal", terminalId}`. `locations[]{path, line?}` is display metadata.
  - **Permission:** `session/request_permission {sessionId, toolCall, options[{optionId, name, kind: allow_once|allow_always|reject_once|reject_always}]}`. The reply is `{outcome:"selected", optionId}` or `{outcome:"cancelled"}`.
- **Client-owned files and terminals** ([file-system](https://agentclientprotocol.com/protocol/file-system), [terminals](https://agentclientprotocol.com/protocol/terminals)) **[V]**:
  - `fs/read_text_file {sessionId, path, line?, limit?}` can return unsaved editor state. `fs/write_text_file {sessionId, path, content}` lets the client track changes.
  - `terminal/create {command, args, env, cwd, outputByteLimit}` returns `terminalId`. `terminal/output` returns `{output, truncated, exitStatus?}`. Release keeps the output displayed if the terminal is embedded in a tool call.
- **Agents** ([get-started/agents](https://agentclientprotocol.com/get-started/agents)) **[V]**:
  - 51 listed. Direct: Gemini CLI, Cursor, OpenCode, GitHub Copilot (preview), Kiro CLI, Goose, Cline, Junie, Qwen Code, Mistral Vibe, OpenHands, Factory Droid, Augment and others.
  - Adapters: "Claude Agent" via `zed-industries/claude-agent-acp`; Codex CLI via `agentclientprotocol/codex-acp`; Pi via `pi-acp`.
  - Gemini starts ACP with `gemini --acp` ([gemini-cli docs/cli/acp-mode.md](https://raw.githubusercontent.com/google-gemini/gemini-cli/main/docs/cli/acp-mode.md)) **[V]**.
- **Adapters** **[V]**:
  - `claude-agent-acp` ([repo](https://github.com/zed-industries/claude-agent-acp)) is built on the Claude Agent SDK, Apache-2.0, npm `@agentclientprotocol/claude-agent-acp`. Its standalone executables for Windows/macOS/Linux "don't require Node.js", and `CLAUDE_CODE_EXECUTABLE` can point to an existing CLI. Features: @-mentions, images, permission requests, following and edit review, TODOs, terminals, slash commands, client MCP servers.
  - `codex-acp` ([repo](https://github.com/agentclientprotocol/codex-acp)) is TypeScript and **wraps the Codex App Server**. Run it with `npx -y @agentclientprotocol/codex-acp`; it bundles `@openai/codex`, and `CODEX_PATH` overrides the binary. Windows is not mentioned **[V]**.
- **Clients:** Zed, JetBrains, Neovim (CodeCompanion, avante...), Emacs, several VS Code extensions, Qt Creator, Sublime and others ([get-started/clients](https://agentclientprotocol.com/get-started/clients)) **[V]**.
- **Rust crate** **[V]**:
  - `agent-client-protocol` v5.2.0, 6.19M downloads, created 2025-07-24, updated 2026-11-10, repo `agentclientprotocol/rust-sdk` ([crates.io API](https://crates.io/api/v1/crates/agent-client-protocol)).
  - The SDK README ([rust-sdk](https://github.com/agentclientprotocol/rust-sdk)) lists `agent-client-protocol` (roles Client/Agent/Proxy/Conductor), `-http` (HTTP/SSE, WebSocket), `-rmcp`, `-conductor`, `-polyfill` and examples (`yolo_one_shot_client.rs`).
  - Feature flags `unstable_protocol_v2` and `unstable_mcp_over_acp`; licence Apache-2.0.
  - Low-level types live in `agent-client-protocol-schema` (ACP README) **[V]**.
  - Runtime constraints (tokio vs futures, `Send` vs `!Send`) are not stated in the README **[U, must check docs.rs before design]**.

#### 2d. Model Context Protocol (MCP)

- **Current revision 2026-07-28** ([versioning](https://modelcontextprotocol.io/specification/versioning)) **[V]**.
  - It is **stateless**: every request carries its version in `_meta` (`io.modelcontextprotocol/protocolVersion`). Optional `server/discover` replaces the old handshake.
  - Revisions up to 2025-11-25 used initialize-based handshakes, and there is a backward-compat path ([architecture](https://modelcontextprotocol.io/specification/2026-07-28/architecture)) **[V]**.
- **Roles:** a host holds many clients, and each client talks to exactly one server. Servers expose tools, resources and prompts, and ask for client input via `InputRequiredResult` (architecture) **[V]**.
- **Roles for AtomaCode** **[U: analysis]**:
  1. **MCP server** exposing editor state and tools to external agents. Precedents: Claude Code's VS Code extension runs an `ide` MCP server (tool `mcp__ide__getDiagnostics`) **[V, §4]**. T3 exposes `/mcp` with thread tools **[V]**.
  2. **Config broker:** passes the user's MCP server list to agents through ACP `session/new.mcpServers`, Claude `--mcp-config` or Codex config **[V for the mechanisms]**.
  3. **MCP client/host:** only if AtomaCode later runs its own model loop. A pure harness GUI does not need it, because agents host their own MCP clients **[U]**.
- **Rust SDK:** `rmcp` v3.9.0, 48.3M downloads, updated 2026-11-05, repo `modelcontextprotocol/rust-sdk` ([crates.io API](https://crates.io/api/v1/crates/rmcp)). Its README says it is "official", built on tokio, implements 2026-07-28 and stays compatible with 2025-11-25 ([rust-sdk](https://github.com/modelcontextprotocol/rust-sdk)) **[V]**.
  - Transports: stdio, child process, Streamable HTTP (server as a Tower service, client on reqwest).
  - Sampling, roots and logging are deprecated (SEP-2577) but still work **[V]**.

#### 2e. OpenCode and other harness GUIs

- **OpenCode server** ([opencode.ai/docs/server](https://opencode.ai/docs/server/)) **[V]**:
  - `opencode serve` runs HTTP REST + SSE on `127.0.0.1:4096`, with OpenAPI at `/doc` and optional basic auth via `OPENCODE_SERVER_PASSWORD`.
  - Sessions: `POST /session`, `/session/:id/{message,prompt_async,abort,fork,revert,unrevert,command,shell}`, permission replies at `POST /session/:id/permissions/:permissionID {response, remember?}`, event streams `GET /event` and `/global/event`, diffs at `GET /session/:id/diff`.
  - OpenCode also speaks ACP (ACP agents list; Zed external agents) **[V]**, so it does not need a dedicated driver.
- **Zed** (open source, the best reference for "IDE + agents" in Rust) **[V]**:
  - Crates `acp_thread`, `acp_tools`, `action_log`, `agent`, `agent_servers`, `agent_settings`, `agent_ui`, `buffer_diff`, `context_server`, `git_ui` ([crates/](https://github.com/zed-industries/zed/tree/main/crates)).
  - Features: follow-the-agent; "Review Changes" multibuffer with per-hunk accept/reject; @-mentions of files, dirs, symbols, threads, diagnostics, branch diffs and URLs; selections and images as context; token usage; thread history; OS notifications; editing past messages ([agent-panel docs](https://zed.dev/docs/ai/agent-panel)).
  - External agents come from the ACP Registry or a custom `agent_servers` command/args entry ([external-agents](https://zed.dev/docs/ai/external-agents)).
- **Crystal** (MIT; Codex/Claude in parallel git worktrees) is deprecated since February 2026 in favour of Nimbalyst ([stravu/crystal](https://github.com/stravu/crystal)) **[V]**.
- **Conductor:** Mac-only, parallel Claude Code/Codex/Cursor agents in isolated workspaces, review and merge; open-source status not stated ([conductor.build](https://www.conductor.build/)) **[V]**.
- **Cline** is listed as an ACP agent **[V]**. Nothing further checked.

---

### 3. Harness feature inventory (tiered)

Sources: T3 docs (T3), Zed docs (Z), Claude Code docs (CC), Codex app-server doc (CX), ACP spec (ACP). Tiering is my judgement **[U]**. Each feature's existence is **[V]** at the cited source.

#### Must-have (the MVP harness)

1. **Session/thread model with persistence.**
   - Projects contain threads, threads contain turns, turns contain items (CX Thread/Turn/Item; T3 projects/threads).
   - Persist the GUI's own projection, and store the agent's native session id for resume: Claude `resume` (CC sessions), Codex `thread/resume` (CX), ACP `session/load`/`session/resume` (ACP).
2. **Streaming transcript.** Markdown text deltas, reasoning or thought chunks (collapsible), and tool-call cards with title, kind, status and collapsed output. Sources: ACP `agent_message_chunk`/`agent_thought_chunk`/`tool_call`; CX `item/*`; CC `stream_event`.
3. **Approvals UX.**
   - Inline cards with allow once / allow always / reject.
   - Clarifying-question cards (CC `AskUserQuestion`; CX `item/tool/requestUserInput`).
   - Reply-as-deny with feedback (T3 on Claude; CC deny `message`).
4. **Permission-mode picker** mapped per agent (T3's 4 modes, §1.3 table; CC 6 modes; ACP `session/set_mode`).
5. **Interrupt/cancel** (CX `turn/interrupt`; ACP `session/cancel`; CC `interrupt` control request).
6. **Per-turn diff view**, per file. Sources: CX `fileChange.changes[].diff` and `turn/diff/updated`; ACP `diff` content; T3 per-turn diffs.
7. **Agent discovery and auth status.** Detect the binary on PATH, show login state, and offer "set binary path" (T3 FAQ troubleshooting; CX `account/read`; ACP `authenticate`).
8. **Model and effort selection** (CX `model/list`, `turn/start.model/effort`; ACP `config_option_update`; T3 model picker).
9. **Context attachments:** files, editor selection, images. Sources: CX `localImage`; ACP `promptCapabilities.image/embeddedContext`; Z @-mentions; T3 composer limits.

#### Expected (parity with T3/Zed)

1. **Git worktree per thread**, with cleanup (T3 "New worktree", worktree cleanup setting; Crystal and Conductor isolation).
2. **Checkpoints and rollback.**
   - Snapshot the workspace per turn in hidden git refs, as T3's `CheckpointStore` does.
   - Reject a revert when the agent cannot rewind its conversation (T3 overview). Codex `thread/revert`; Claude `rewind_files` + `resumeSessionAt`; ACP has none (T3 providers-acp).
3. **Hunk-level accept/reject** (Z Review Changes multibuffer; CC VS Code per-change Accept/Reject).
4. **Parallel sessions** with status grouping (working / needs approval / limited), and **notifications** when an agent waits or finishes (T3 sidebar; Z `notify_when_agent_waiting`).
5. **Token, context and cost display** (ACP `usage_update`; CX `thread/tokenUsage/updated`; CC `result` cost and `get_context_usage`; Z token display; T3 usage and limits).
6. **Slash commands from the agent** (ACP `available_commands_update`; CC slash commands in `-p`; T3 `/` and `$` menus).
7. **Queue vs steer** while a turn runs (CX `turn/steer`; T3 composer).
8. **Plan display** (ACP `plan`; CX `turn/plan/updated`; CC `plan` mode).
9. **Terminal/process management:** user terminals plus agent terminals shown live (ACP `terminal/*`; T3 server-side scrollback).
10. **MCP server management:** show per-agent server status and pass configs (CC `system/init.mcp_servers`, `mcp_status`/`mcp_toggle`; ACP `session/new.mcpServers`).
11. **Crash/resume:** resume interrupted turns. Sources: CC `--resume` and `CLAUDE_CODE_RESUME_INTERRUPTED_TURN=1` (headless page); T3 "Resume"; event-sourced reconnect (T3 overview).

#### Advanced

- Commit/push/PR with generated messages, and PR watching (T3 source-control).
- Subagent tree view (CC `parent_tool_use_id`; T3 "Agents" section).
- Multi-model fan-out, one worktree each (T3).
- Side chats (T3).
- Remote/mobile access (T3 Connect/Tailscale).
- AtomaCode itself as an MCP server for outside agents (T3 `/mcp`).
- Edit-past-message and fork (Z; CC `forkSession`; CX `thread/fork`).
- Session import from the native agent (T3 `agentSessions.import`; Z thread import).
- Managed policy that caps modes (T3 managed-policy).

#### Sandboxing (inform only, do not build)

- **Codex:** Seatbelt on macOS; bubblewrap on Linux/WSL2; native Windows sandbox in `mxc`/`elevated`/`unelevated` variants ([sandboxing](https://learn.chatgpt.com/docs/sandboxing.md), [windows-sandbox](https://learn.chatgpt.com/docs/windows/windows-sandbox)) **[V]**.
- **Claude:** its Bash sandbox runs on macOS, Linux and WSL2, and **not** on native Windows ([setup](https://code.claude.com/docs/en/setup)) **[V]**.
- **Recommendation:** surface the agent's own sandbox and mode; do not build an AtomaCode sandbox **[U: recommendation]**.

---

### 4. Tying agent edits to the IDE half

There are two models.

**(a) The agent writes to disk itself.** This is how Codex app-server and Claude `-p`/SDK work.

- The IDE learns about edits from events: Codex `fileChange` items and diffs; Claude `tool_use` inputs for `Edit`/`Write` (`file_path`, `old_string`, `new_string`, `content`) ([user-input](https://code.claude.com/docs/en/agent-sdk/user-input)) **[V]**.
- Approval can happen before the write: Codex `item/fileChange/requestApproval`; Claude `canUseTool` on Edit/Write in `default`/`plan` **[V]**.
- After a write, the IDE must reload buffers from disk. It needs a file watcher and an "unsaved buffer vs agent write" conflict policy **[U]**.
- Shell commands can change files with no file event. Claude's checkpointing also misses Bash-only changes **[V]**. So a git-level diff per turn (T3's approach) is the safety net **[V for T3; U for necessity]**.

**(b) The client owns writes.** This is ACP with `fs.writeTextFile: true`.

- The agent calls `fs/write_text_file` and the IDE applies the content to its buffer **[V spec]**.
- Zed's implementation: `AcpThread::write_text_file` opens a `Buffer`, calls `action_log.buffer_read(...)`, and after editing calls `action_log.buffer_edited(...)`. The ActionLog then drives "Review Changes" and per-hunk reject. `rewind` calls `action_log.reject_all_edits(...)` ([crates/acp_thread/src/acp_thread.rs](https://raw.githubusercontent.com/zed-industries/zed/main/crates/acp_thread/src/acp_thread.rs), around chars 200k–400k of the file) **[V]**.
- `fs/read_text_file` gives the agent unsaved buffer text **[V]**.
- Caveat: whether a given adapter uses `fs/*` for its edits, rather than writing directly, varies per agent. Gemini CLI says reads and writes "go through the ACP client" **[V]**. claude-agent-acp advertises "edit review" without saying how **[U]**.
- **This is the strongest reason to pick ACP for an IDE** **[U: judgement]**.

**Follow-agent mode.**

- ACP `tool_call.locations[{path, line}]` feeds this. Zed resolves them to buffer anchors and calls `project.set_agent_location(...)` (not for subagent sessions: `parent_session_id.is_none()`) (acp_thread.rs) **[V]**.
- Codex supplies `fileChange` paths and `commandExecution.cwd`; Claude supplies tool `file_path` **[V]**.

**Diagnostics fed back to the agent.**

- Claude Code's VS Code extension runs a local MCP server named `ide` that the CLI auto-connects to. The model sees `mcp__ide__getDiagnostics` (Problems panel) and `mcp__ide__executeCode` ([vs-code docs](https://code.claude.com/docs/en/vs-code)) **[V]**.
- Its transport: `ws://127.0.0.1:<random 10000–65535>`, token in `~/.claude/ide/<port>.lock`, header `X-Claude-Code-Ide-Authorization` **[V]**.
- Its other RPCs, such as opening diffs, are "filtered out" of the tool list and not documented as a contract. Re-implementing this lockfile protocol in AtomaCode is possible but fragile **[V facts; U judgement]**.
- Portable alternative: an AtomaCode MCP server with `get_diagnostics`, passed to any agent via ACP `mcpServers` or `--mcp-config` **[U]**.
- Zed also lets users @-mention diagnostics as context **[V]**.

**Editor selection as context.**

- Claude's extension attaches the selection and the open-file path on each prompt (`claudeCode.attachSelection`, `attachOpenFile`) and inserts `@app.ts#5-10` references (vs-code docs) **[V]**.
- In ACP, send it as prompt content blocks (embedded resource, requires `promptCapabilities.embeddedContext`) **[V capability; U exact block shape]**.

---

### 5. Windows specifics

- **Codex runs natively on Windows**, in PowerShell with no WSL ([learn.chatgpt.com/codex/windows](https://learn.chatgpt.com/codex/windows)) **[V]**.
  - **Sandbox `mxc`:** recommended. Needs Windows 11 24H2 build 26100.9278+ or 25H2 26200.9278+; no admin setup.
  - **Sandbox `elevated`:** needs admin-approved setup. Uses dedicated sandbox users, ACLs, firewall rules and a private desktop.
  - **Sandbox `unelevated`:** a restricted token with weaker network isolation and no deny-read.
  - Config: `[features] prefer_mxc`, `[windows] sandbox = "elevated"|"unelevated"`. Windows 10 1809+ required; Windows 10 is best effort **[V]**.
- **Claude Code runs natively on Windows** (Windows 10 1809+/Server 2019+). **Native Windows has no sandboxing; WSL 2 does** **[V]**.
  - Git for Windows is optional: with it, the Bash tool uses Git Bash (`CLAUDE_CODE_GIT_BASH_PATH`); without it, the PowerShell tool is used.
  - The native installer puts `claude.exe` at `%USERPROFILE%\.local\bin\claude.exe`; `winget install Anthropic.ClaudeCode` also works.
  - The npm package installs the same native binary through per-platform optional deps (`win32-x64`, `win32-arm64`) ([setup](https://code.claude.com/docs/en/setup)) **[V]**.
- **`.cmd` shims (npm-installed CLIs):**
  - Rust `std::process::Command` running `.bat`/`.cmd` had CVE-2024-24576. Since **Rust 1.77.2**, spawn returns `InvalidInput` when an argument cannot be escaped safely; `CommandExt::raw_arg` bypasses the check ([Rust blog](https://blog.rust-lang.org/2024/04/09/cve-2024-24576/)) **[V]**.
  - The Python Agent SDK **refuses** `.bat`/`.cmd`, including npm's `claude.cmd`, and searches only absolute PATH entries for `claude.exe` (subprocess_cli.py) **[V]**.
  - T3's `resolveSpawnCommand` resolves via `PATHEXT`, tries `npmShimExecutable` to find the native `.exe` behind a shim, and otherwise falls back to `shell: true` with `^`-escaping ([packages/shared/src/shell.ts](https://raw.githubusercontent.com/pingdotgg/t3code/main/packages/shared/src/shell.ts)) **[V]**.
  - On Windows it probes `pwsh.exe` and then `powershell.exe` for PATH (same file) **[V]**.
  - Advice for AtomaCode: resolve to a real `.exe`, or to `node.exe <script.js>`, and never pass prompt text through `cmd.exe` **[U]**.
- **ConPTY:** only for user terminals. Agent protocols use plain pipes **[U: design]**.
  - Mechanics: `CreatePseudoConsole`, `STARTUPINFOEX` with `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`, `ResizePseudoConsole`, `ClosePseudoConsole`. Service each pipe on its own thread or risk deadlock; closing may emit a final frame that must be drained ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/console/creating-a-pseudoconsole-session)) **[V]**.
  - A Rust crate choice (e.g. `portable-pty`) was not checked **[U]**.
- **JSONL framing:** ACP forbids embedded newlines **[V]**. Write `\n`, not CRLF, and read as UTF-8 **[U: practice]**.
- **Process-tree kill** (agent spawns shells): Windows Job Objects **[U: not researched this session]**.

---

### Protocol comparison

| | Codex app-server | Claude CLI stream-json / Agent SDK | ACP | MCP | OpenCode server |
|---|---|---|---|---|---|
| Transport | JSONL JSON-RPC (no `jsonrpc` field) on stdio; WS experimental [V] | NDJSON on stdio + `control_request` envelope [V, SDK source] | NDJSON JSON-RPC 2.0 on stdio [V] | JSON-RPC; stdio or Streamable HTTP; stateless 2026-07-28 [V] | HTTP REST + SSE, port 4096 [V] |
| Agents | Codex only | Claude only | 51 listed; Claude and Codex via adapters [V] | n/a (tools layer) | OpenCode only (also speaks ACP) [V] |
| Approvals | `item/commandExecution|fileChange|permissions/requestApproval` [V] | `can_use_tool` control request; `canUseTool` in SDK [V] | `session/request_permission` with 4 option kinds [V] | elicitation via `InputRequiredResult` [V] | `POST /session/:id/permissions/:id` [V] |
| Diffs | `fileChange.changes[].diff`, `turn/diff/updated` [V] | tool inputs (old/new strings); no aggregate diff event [V inputs; U absence] | `diff{path,oldText,newText}` content; client-owned writes [V] | n/a | `GET /session/:id/diff` [V] |
| Revert | `thread/revert`; `thread/fork` [V] | `rewind_files`, `resumeSessionAt`, `forkSession` [V] | none portable (T3) [V] | n/a | `/revert`, `/unrevert` [V] |
| Rust crate | in-repo `codex-app-server-protocol`; crates.io copy is a fork [V] | none official; 404 repo [V] | `agent-client-protocol` 5.2.0, official [V] | `rmcp` 3.9.0, official [V] | none checked |
| Maturity | Production (VS Code ext); schema per version; parts experimental [V] | Production; control protocol not a documented contract [U] | v1 stable; v2 draft; fast major versions (5.x) [V numbers; U churn] | Mature; just changed to stateless [V] | Production [U] |

---

### Open questions and risks

1. **Claude subscription policy.**
   - The Agent SDK overview says: "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK" **[V]**.
   - T3 claims compliance by driving the user's own logged-in CLI (faq.md) **[V]**. Whether AtomaCode driving a user-installed `claude` (directly or via claude-agent-acp) is allowed needs an owner/legal decision **[U]**.
   - Branding: the product must not be called "Claude Code" **[V]**.
2. **Codex schema churn.** `thread/rollback` was removed and `untrusted` is deprecated, yet T3 still sends it **[V]**. Pin a Codex version and generate the schema per version.
3. **Adapter dependency.** `codex-acp` is Node/npx **[V]**. `claude-agent-acp` has standalone binaries **[V]**. Adapters lag native features (revert, steer), and ACP has no portable conversation rewind **[V T3]**.
4. **ACP crate API churn and runtime fit with egui.** Five major versions in about 16 months **[V numbers]**. Async runtime requirements are unknown **[U]**. Spike `yolo_one_shot_client.rs` on Windows first.
5. **No Claude sandbox on native Windows** **[V]**. "Full access" defaults (T3's initial default) are risky on Windows; pick a safer default **[U]**.
6. **Owner approval needed** (AGENTS.md rules): the ACP crate and an async runtime are major dependencies; the internal Thread/Turn/Item model is an architecture decision and wants an ADR **[V for the rule; U for the classification]**.
7. **Claude IDE lockfile/ws protocol** is only partly documented (opening diffs is internal) **[V]**. Prefer an MCP diagnostics server.
8. **Method caveat.** All pages were read through a summarising fetch. The large files (ClaudeAdapterV2.ts, CodexAdapterV2.ts, acp_thread.rs, app-server doc) were read only partly, the first 100k characters or selected windows. Re-check identifiers against generated schemas before coding.
