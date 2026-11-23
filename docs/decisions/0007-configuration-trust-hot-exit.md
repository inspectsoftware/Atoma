# ADR 0007: Configuration, workspace trust, hot exit and safe saves

- Status: **accepted**. The owner decided on 2026-11-12: TOML for settings, hot exit on by default (restore, don't ask), and approval of roadmap M3.
- Date: 2026-11-12
- Decided by: project owner
- Context: roadmap M3 (`docs/ROADMAP.md`). LSP (M6), agents (M5) and the terminal (M8) all need configuration. Agents writing files (M5) raise the cost of lost work.

## Decision

1. **Settings are TOML, in layers: defaults < user < workspace.**
   - The user file is `settings.toml` in the config folder:
     - Windows: `%APPDATA%\AtomaCode`;
     - macOS: `~/Library/Application Support/AtomaCode`;
     - Linux: `$XDG_CONFIG_HOME/atomacode`, falling back to `~/.config/atomacode`.
   - The workspace file is `.atomacode/settings.toml` in the open folder.
   - Both files reload when they change on disk.
   - Unknown keys and wrong types are reported as problems in Output, with the file and line, and each row jumps to the spot. A file that fails to parse is ignored as a whole until it is fixed.
   - The crate is `toml`.
   - **Amended 2026-11-16 (user study, item B5): `[files] exclude` and `[files] watcher_exclude`.** A tester's pnpm install on a 250,000-file monorepo froze the window for about 6 minutes, because every changed path, ignored ones too, went through the UI thread, and there was no setting to keep a folder out [measured by the tester]. Now:
     - Both are strings of comma-separated globs in `.gitignore` syntax, as Search's include and exclude fields (§4.23): one syntax for every glob the user types. A glob for a folder covers what is inside it. `exclude` (default `**/.git`) leaves paths out of the Files tree, Go to file and Search. `watcher_exclude` (default `**/node_modules/**, **/target/**`) is not followed: changes there reach nothing, so a tab open on a file there doesn't reload by itself. `dist` and `build` are not in the default: built output is often opened to read, and anything `.gitignore` leaves out already stays out of Go to file at little cost [measured: 1,000 changes a frame in 4 ms at most with 250,000 files listed, STATUS 2026-11-16].
     - They need no trust in a folder's own file: they run nothing. A bad glob is an error in Output, and the value from the layer before stays.
     - The watcher's thread sorts every path before the UI thread sees it: what `watcher_exclude` matches, and what is inside `.git` other than the files `git status` reads (`.git/HEAD`, `.git/index` and the rest at the top, `.git/refs/…`, `.git/info/exclude`), is dropped; the rest is listed, hidden by `exclude`, or ignored by the folder's ignore files. Only listed paths reach Go to file; ignored ones still reach open tabs, the Files tree and the language servers (a sourcemap is often in `.gitignore`). The UI thread takes at most 1,000 changes a frame.
     - The Settings window has a `Files` page for both (ADR 0023). The Files tree draws `.git` and `node_modules` muted when shown.
     - **Amended 2026-11-16 (review of item B5):** the watcher's ignore rules include the `.gitignore` and `.ignore` of every folder above the open one and those folders' `.git/info/exclude`, as Go to file's walk does (a package of a monorepo follows the repository's root `.gitignore`); they are read once, when the watcher starts. Go to file applies the changes of one UI batch in order, so a path's last change wins.
2. **Sections that run programs need workspace trust.**
   - These are `[lsp]`, `[agents]` and `[terminal]`: reserved now, used from M5, M6 and M8.
   - In workspace settings they apply only after the user runs **Trust this folder** for that folder. Until then they are ignored, and Output says so.
   - Trusted folders are listed in `trusted-folders.toml` in the config folder, by canonical path.
   - User settings are always trusted.
   - **Added 2026-11-15, at the owner's request:** AtomaCode asks. A folder the user was never asked about opens with the question `Do you trust {folder}?`, and the same question comes up when something that needs trust is tried in an untrusted folder (a task, Run, a test, the debugger). `Not now` is remembered in the same file, under `asked`, so opening that folder doesn't ask again. Enter does not answer the question: trust is given with a click, or with the button in focus.
   - **Amended 2026-11-15 (user study, item B1): no git in an untrusted folder.** A repository's own `.git/config` names programs git runs by itself: `core.fsmonitor`, hooks, filters, `diff.external`, `core.sshCommand` and others. Before this amendment AtomaCode ran `git status` as the folder opened, so a downloaded repository whose config set `core.fsmonitor` ran its program behind the trust question [measured by two testers]. Now, modelled on VS Code's Restricted Mode:
     - In a folder that isn't trusted AtomaCode runs no git command at all: no status, gutter marks, blame, branch, diff, staging, remote commands, agent checkpoints or worktrees. `git.rs` has one switch for the process, set from the trust list, and the function every git command passes through refuses while it is off. The folder's git worker doesn't start either.
     - Source control says `Git is off until you trust this folder`, with **Trust this folder**, which opens the trust question. A git command (stage hunk, blame, switch branch, fetch, pull, push, diff against HEAD) asks the trust question, as tasks do.
     - Trusting the folder starts git at once, without reopening it; taking trust back (Settings › Trust › Stop trusting) stops it.
     - In the agent window, `New thread in a worktree` is off and a `Restricted` strip says checkpoints and worktree threads are off. A session started before the folder was trusted has no checkpoints; the next one has.
     - A `Restricted` chip in the status bar shows while the open folder isn't trusted. A click opens the trust question.
     - Trusted folders run git as before. Hardening flags such as `-c core.fsmonitor=false` are not added there, because users rely on fsmonitor and hooks in their own repositories.
     - The terminal is not gated: `git` typed by the user runs as the user's own command, as in VS Code.
     - **Amended 2026-11-15 (review of B1):** a thread with a worktree or checkpoints is not deleted in an untrusted folder. Removing them runs git, and deleting only the file would leave the worktree and the ref with nothing that knows of them. `Delete thread…` asks the trust question instead and the thread stays. Whether a checkpoint ref exists is read from the repository's files, without git (`checkpoint::ref_on_disk`); when that can't tell, the thread is kept.
   - **Amended 2026-11-15 (user study, item B2): known language servers that run the folder's code, and the folder's fonts, wait for trust.** Before, AtomaCode's 13 known servers (ADR 0020 decision 4) started in any folder as soon as a file of their language opened [measured by a tester with a stand-in `yaml-language-server`, started with the untrusted folder as its working directory], and a folder's `[editor] font` could name `\\host\share\x.ttf`, which made Windows contact that host while the window froze about 21 s [measured by a tester: the log showed the SMB server's answer].
     - **Each known server says `runsProjectCode`** in `builtin/servers/package.json`. One that does is not started, nor looked for on `PATH`, while the folder isn't trusted; the status bar says `{name} waits for trust` (since 2026-11-16 by the server's label: `{label} server waits for trust`, ADR 0020 decision 4 amended), and a click asks the trust question. Trusting starts it at once; Stop trusting stops it. The reasons, from each server's documentation [not measured; only pyright was ever run here]:
       - **rust-analyzer: yes.** It runs `cargo metadata`, build scripts (`build.rs`) and proc macros by default.
       - **gopls: yes.** It runs `go list` and the go command, which can fetch and run the toolchain a `go.mod` names (`toolchain`, `GOTOOLCHAIN=auto`).
       - **clangd: yes.** The folder's `compile_commands.json` and `.clangd` set its compiler flags and can name the compiler it asks for its include paths; taken as yes to be safe.
       - **typescript: yes.** typescript-language-server prefers the folder's own `node_modules/typescript` (tsserver) and the plugins its `tsconfig.json` names, which are the folder's JavaScript.
       - **zls: yes.** It runs the folder's `build.zig` through its build runner to learn the packages.
       - **pyright: yes, though it only analyses.** It runs no project code itself, but when no environment is set it starts `python` to ask for the search paths, by bare name with the folder as working directory; Windows looks in the working directory before `PATH` for a program started that way, so a `python.exe` in the folder would run [hypothesis from how Node starts programs on Windows; not measured].
       - **bash: yes,** for the same reason: bash-language-server starts `shellcheck` by bare name with the folder as working directory.
       - **json, html, css (vscode-langservers-extracted), yaml, taplo, marksman: no.** They parse files and start no program. json and yaml fetch the schemas a file names (KNOWN_ISSUES).
     - **luau-lsp is not in that list and always starts:** it reads the folder's files and sourcemap and runs nothing.
     - **An installed extension's servers keep needing Allow** (ADR 0020 decision 3), in any folder.
     - **Amended 2026-11-15 (review of B2): a server of the user's own settings in the place of one of these waits too.** `[lsp.<name>]` in the user's file is the documented way to give a known server other arguments, and the user's file always applies, so before this amendment `[lsp.rust-analyzer]` (or a server under another name for `.rs`) started in every untrusted folder. Now a settings server whose name is that of a server marked `runsProjectCode`, or that serves one of its file types, waits like it (`LspSettings::wait_like`). A server of the user's own for other file types is not gated: AtomaCode can't tell what it runs (KNOWN_ISSUES).
     - **A folder's own `[editor] font` and `[window] font` apply only once it is trusted,** like the program sections, with the same note in Output. The user's file always applies. In any file, a font path that is a network path (`\\server\share\…`, `//server/…`), a device path (`\\?\`, `\\.\`), on a mapped network drive (`GetDriveTypeW`), or not a full path is refused before anything touches it, and every font file is read on a thread (ADR 0023 decision 7, amended).
3. **Keymap.**
   - `keymap.toml` in the config folder holds `[[bind]]` entries: `key`, `command` and an optional `when`.
     - `key` is a shortcut such as `ctrl+shift+p`, or a two-step chord such as `ctrl+k ctrl+c`.
     - `command` is a registry id such as `close_tab`; `-close_tab` removes a default binding.
     - `when` is one of `editor`, `tree`, `output` or `find`.
   - User bindings take precedence over the defaults in `commands.rs`, which stay the source of default keys and titles. The command palette shows the effective keys.
   - **Amended 2026-11-19 (user study, item edit-02): a binding on an arrow key matches its modifiers exactly.** egui's `consume_shortcut` ignores an extra Shift or Alt, so the new Go back on Alt+Left would also have taken Shift+Alt+Left, which selects by word in the editor and is kept free for expand and shrink selection (edit-11). `Keymap::dispatch` now matches Left, Right, Up and Down bindings with `Modifiers::matches_exact`; every other key keeps egui's matching, so no existing default changes. A user binding such as `alt+up` no longer fires on Shift+Alt+Up either.
4. **Hot exit and session restore**, per folder.
   - **Where:** the session goes to `sessions/<hash of the folder path>.json` in the state folder (`%LOCALAPPDATA%\AtomaCode`; on macOS the same Application Support folder; on Linux `$XDG_STATE_HOME/atomacode`, falling back to `~/.local/state/atomacode`). A pointer remembers the last folder.
   - **What it holds:** the folder, the tabs, carets, scroll, panel visibility, and the full text of every unsaved buffer. Since 2026-11-19 also Go back's and Go forward's places, as file, line and column (`back`, `forward`, both `#[serde(default)]`, so older sessions load; design §4.28).
   - **When it is written:** atomically, at most every 2 seconds while anything changed, and on quit.
   - **Quit:** with `hot_exit = true` (the default), quitting never asks. Unsaved edits come back on the next start. The unsaved-changes sheet stays for closing a single tab.
   - **Restore:** a restored unsaved buffer whose file changed on disk meanwhile shows the CHANGED ON DISK banner; one whose file is gone shows DELETED ON DISK.
   - `ATOMACODE_CONFIG_DIR` and `ATOMACODE_STATE_DIR` override the two folders, for tests and screenshot runs.
   - **Amended 2026-11-16 (user study, item agent-03): one window owns a folder's session.** A tester found from the code that two windows on the same folder both wrote its one session every 2 seconds and on quit, and with hot exit neither asked, so the last to quit wrote over the unsaved edits the other had kept (code-derived, not reproduced by the tester). Now:
     - **The lock:** opening a folder (at start, Open folder, a recent folder) takes an exclusive lock on `sessions/<hash>.lock` with `File::try_lock` (no `unsafe`, no new crate). The hash is the session's, so one folder spelled differently has one lock. The window holds it while the folder is open; opening another folder releases it after the old session is written; the OS releases it when the process ends, crash included. The process id is written into the file for diagnostics (on Windows the lock keeps other processes from reading it while it is held).
     - **The second window:** when another process holds the lock, the window still opens the folder, but it restores no unsaved text (the session's tabs reopen from disk), writes neither the folder's session nor `last-folder.json`, and treats hot exit as off: quitting with changed files asks. It says so once, in Output and the status bar: `{folder} is open in another AtomaCode window, so this one won't keep unsaved edits for next time.`
     - **No takeover:** the second window doesn't take the lock when the first one closes; opening the folder again does.
     - **When locking fails** (the state folder can't hold the file, or the file system doesn't support locks, as some network folders): Output says so once, and the window behaves as before this amendment.
     - `session::lock_holder` tells whether another window holds a folder's lock, for the command line's hand-off to it (user study item edit-31).
5. **Saves are crash-safe.**
   - A save writes `.<name>.atomacode-tmp` next to the file, flushes it to disk, copies the original's permissions, then renames it over the file.
   - If the rename fails (on Windows, for example, another program has the file open), the save falls back to writing in place.
   - rustudio is unaffected: its project sync compares file bytes after a debounce (rustudio's `src/project_sync.rs`, `poll_disk`), so it sees a normal change [V, code read 2026-11-12]. The temp file is not a `.luau` script, so it cannot become one.
   - **Amended 2026-11-16 (user study, item agent-01): a save reads the file first and never writes over a change on disk.** Three testers found that a save wrote whatever the buffer held: a dirty buffer whose file an agent, git or another program had changed was written over without a word, also when the change had been reported, as the report moved the buffer's hash to the new bytes; and with Windows' watch buffer overflowing, nothing was reported at all.
     - **The base:** each buffer keeps `base`, the FNV-1a of the disk bytes its text is based on. It is set when the file opens, reloads (by itself or Reload and discard), is saved, and when the user resolves a change (Keep mine, or Overwrite in the sheet below); Keep mine on a deleted file makes it "no file". The hash last seen on disk is kept apart, for the watcher's own-save check. The session keeps the base, so a restored unsaved buffer still conflicts.
     - **The check:** every save the user didn't resolve reads the file and hashes its exact bytes (CRLF and BOM included) first: Ctrl+S, Save all, the quit sheet's Save, the agent window's Save, auto-save, and the save before Run, Build, Debug and the test commands. A file that differs from the base, or is gone, is not written, and its tab shows CHANGED or DELETED ON DISK. A file that now holds exactly the buffer's text is no conflict. Tidying and format on save run only after the check passes, so a stopped save leaves no undo step.
     - **The sheet:** `{name} changed on disk since you started editing it.` (or `was deleted on disk.`) with **Overwrite** (danger; for a deleted file it recreates it), **Compare** (the disk's text against the buffer in the `Diff against HEAD` window, with the same answers), **Reload and discard** and **Cancel**. Enter doesn't answer it. Save all, and the quit sheet's Save, check every file before writing any and list the conflicts in one sheet: **Overwrite all**, **Save the others**, **Cancel**. A sheet raised from the agent window is drawn there. Run, Build, Debug and the tests wait for it: Overwrite (or Reload and discard) goes on with the run, Cancel says `Not run: {name} changed on disk`.
     - **Auto-save never asks:** it skips the file and shows the banner.
     - **Not checked:** Save as to a path the user picked; an agent's `fs/write_text_file` on an open file (decision 7 of ADR 0010: it writes what it read from the buffer); and a file that can't be read (held open by OneDrive or an antivirus), which is saved as before with the status `… but couldn't check {name} against the disk first: {error}`.
     - **Follow-up, 2026-11-16 (review):** the sheet is modal for keys as well: no shortcut runs while it is up, a later conflict doesn't replace its pending answer (the status asks to answer it first), and with hot exit off the close button waits for it instead of opening the quit sheet over it. One deleted file is titled `was deleted on disk.` in Save all's form too.
     - **Left for user study item edit-27:** Compare on the banner, clearing the banner when the disk returns to the base, a conflict strip in the agent Code column, and noticing a watcher overflow.
6. **Auto-save:** `editor.auto_save` is `off` (default), `after_delay` (`editor.auto_save_delay_ms`, default 1000) or `focus_change`.

## Consequences

- The command registry gains stable ids (`commands.rs`). They are now a user-facing contract: renaming one breaks keymaps.
- Shortcut dispatch becomes data: one keymap with `when` contexts and chords replaces the fixed list.
- Session files hold unsaved text in plain JSON in the user's own state folder, like VS Code's backups.
- Buffer hashes switch to FNV-1a, so a hash saved by one AtomaCode build matches the next.

## Alternatives considered

- **JSON settings:** no new crate, but no comments; the owner chose TOML.
- **Asking on quit:** safer-looking, but it loses work on crashes and forced shutdowns; the owner chose hot exit.
- **Write-ahead copy, then overwrite in place:** this keeps file identity without a rename, but a crash still leaves a truncated file that has to be recovered from the copy. Rename gives the file its old content or its new content, never half of each.
