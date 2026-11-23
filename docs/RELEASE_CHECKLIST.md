# v1 release checklist (maintainer)

These steps finish "v1 done" (`docs/ROADMAP.md`) and need the owner: accounts, certificates, real agents, a screen reader, or two weeks. Everything else in M13 is built (`docs/STATUS.md`, M13a–d). Tick each item and note what you saw.

**Windows only for now (owner, 2026-11-15).** The release is on GitHub, for Windows. The macOS and Linux steps below wait until the owner asks for those releases; they are marked.

## 1. Unblock CI

- [ ] Get GitHub Actions running again. Since 2026-11-13 every run has failed within seconds on an account billing limit, not on a build error.
- [ ] Re-run `Installers` on the latest `main`. All three jobs are green: tests, fmt, clippy, real luau-lsp tests, and installing, smoke-testing (including `--mcp-stdio`) and uninstalling each installer.
- [ ] (Waits: Windows only for now.) Download the macOS `.dmg` and the Linux `.deb`. None has been built since `e20bdc4`.

## 2. Signing (ADR 0019)

- [ ] Windows signing. The owner is waiting on SignPath (2026-11-15). When it comes, wire its signing into CI in place of the certificate-file step below, and amend ADR 0019.
  - With a certificate file instead: add `WINDOWS_CERT_PFX_BASE64` (the `.pfx`, base64) and `WINDOWS_CERT_PASSWORD` as repository secrets.
- [ ] (Waits: Windows only for now.) Join the Apple Developer Program. Add:
  - `MACOS_CERT_P12_BASE64` and `MACOS_CERT_PASSWORD`;
  - `MACOS_SIGN_IDENTITY` (`Developer ID Application: …`);
  - `APPLE_ID`, `APPLE_TEAM_ID` and `APPLE_APP_PASSWORD` (an app-specific password).
- [ ] Re-run CI, then check the signatures:
  - Windows: `signtool verify /pa` on the setup and on the installed `atomacode.exe`.
  - macOS: `spctl -a -vv` on the installed app, and `stapler validate` on the `.dmg`.

## 3. Harness checklist (Windows 10 19044)

Run it with Claude, Codex, Gemini and one custom ACP command, each logged in.

- [ ] Start a thread and see the reply stream.
- [ ] Allow one tool call and reject another.
- [ ] Change the mode, then cancel a turn.
- [ ] Review a turn's changes, then reject a hunk.
- [ ] Work in a worktree thread, then **Apply to folder**.
- [ ] Restore a checkpoint.
- [ ] Restart AtomaCode and resume the thread.
- [ ] Ask the agent to call `get_diagnostics`. It answers with the Problems tab's contents.
- [ ] Note whether each agent's diffs hold whole files or snippets (KNOWN_ISSUES, agent harness).
- [ ] The agent window itself (ADR 0022, §4.35). None of this was done by hand:
  - **AGENT** opens a second window in front; Ctrl+Alt+B closes it from either window; its size comes back after a restart;
  - **New task** twice: two threads run, each with its state in the Tasks column, and a click switches between them;
  - pick a changed file in the Code column: it opens there and as a tab of the main window; type in one window and see it in the other; Ctrl+S in the agent window saves it;
  - the gutter bars sit on the lines the agent changed, and move with your edits after a pause;
  - **Open in editor** brings the main window forward at that file;
  - **Reject file** and **Delete thread…** ask in the agent window, not the main one; the deleted thread's file is gone from the `threads` folder;
  - close the agent window while an agent works, then open it again: the thread is still running;
  - quit AtomaCode with the agent window open: both windows close, and no agent process is left.

## 4. IDE checklist (a rustudio sample project)

- [ ] LSP: diagnostics, go to definition, completion after `game:`, hover, rename, code actions, format.
- [ ] Bottom panel: drag its top edge up and down on each of its four tabs; it stays where you leave it, also after a restart.
- [ ] Terminal: a shell, a command and a link.
- [ ] Test runner (ADR 0021 decision 6). None of this was run from the app during development:
  - in a Cargo project with a passing and a failing test: F6 in the failing one runs it; a cross appears beside it, the failure is in Problems at the assertion's line, and the status bar says `Tests: 1 failed`;
  - Shift+F6 runs the file's tests and marks each; Ctrl+Shift+F6 runs all;
  - type in the file: the marks leave, and come back after a pause;
  - a Go, a pytest and a vitest or jest project, one run each: this is their first real run;
  - an untrusted folder: the trust question opens, and nothing runs.
- [ ] Debugger (ADR 0021 decision 7). The protocol ran against a real debugpy in a test; nothing was clicked in the app:
  - with `debugpy` installed, open a `.py` file, press F9 on a line and Ctrl+F5: the program stops there, with the arrow, the band, the call stack and the locals;
  - F10, F11 and Shift+F11 move as named; F5 continues; Shift+F5 stops;
  - click a frame in the call stack, and a list or an object in the variables;
  - type an expression under the console;
  - click in the strip left of the line numbers: a breakpoint appears and goes;
  - a Cargo project with `lldb-dap` or `gdb` installed: Ctrl+F5 builds, then stops at a breakpoint. **This is the first real native session;**
  - with no debugger installed: the status bar says what to install.
- [ ] Terminal mouse and links (ADR 0021 decision 5; ADR 0013, amended). None of this was clicked during development. Do it in the installed AtomaCode: the mouse needs the console host the installer puts beside the program.
  - `cd` into a sub-folder, run a build that prints a relative `path:line`, and Ctrl+Click it: the file opens at the line;
  - in a program that uses the mouse (vim with `:set mouse=a`, htop, `less --mouse`): a click moves the cursor, a drag selects in the program, the wheel scrolls it;
  - Shift+drag there selects terminal text, and Ctrl+C copies it;
  - `git log` or `less` on a long file: the wheel scrolls the pager;
  - at a plain prompt the wheel still scrolls the scrollback and a drag still selects.
- [ ] Git: stage, commit, push, blame, branch switch.
- [ ] Tasks: **Run build task** with a problem matcher.
- [ ] Run and build with no task file (ADR 0021). None of this was clicked during development:
  - open a Cargo project that has an error: `BUILD` (or Ctrl+Shift+B) runs `cargo build` in a terminal tab, and the error is in Problems when it ends;
  - `RUN` (or F5) runs `cargo run`;
  - **Run task** lists the detected tasks after the folder's own;
  - a folder with a `package.json`: **Run task** lists one task per script, and one of them runs (this is the first real run through `npm`);
  - a lone `.py` or `.js` file with no folder open: F5 saves it and runs it;
  - a lone `.rs` file with no folder open: F5 opens two terminal tabs, `Build …` then `Run …`, and the program's output is in the second; with a mistake in the file, only the first opens and the error is in Problems;
  - Ctrl+Shift+B on that `.rs` file builds it and runs nothing; on a `.py` file the status bar says it needs no build;
  - a `.c` file with no C compiler installed: the status bar names the compilers, and no terminal opens;
  - one language whose tool you have and that was never run here (Go, Java, C, C++, Ruby, …): **this is its first real run;**
  - one build system added on 2026-11-15 (Maven, Gradle, Zig, …), if you have its tool: `BUILD` runs it. On Windows this is also the first real run of a batch tool (`mvn.cmd`, `gradle.bat`) through PowerShell;
  - a `.txt` file: F5 says there is no way to run it;
  - an untrusted folder: F5 and `BUILD` open the trust question, and nothing runs.
- [ ] The Settings window (ADR 0023, §4.36). Its pages were checked in pictures; nothing was clicked:
  - Ctrl+, or `SETTINGS` opens the panel over a darkened window; Esc, the ×, a click on the dark, and Ctrl+, again each close it; Esc while recording a shortcut only stops the recording;
  - Appearance: `+` on **Code size** makes the code larger at once, in the editor and in the agent window's Code column; **Zoom** scales the whole window; choose **Dark**, restart: the window is dark;
  - Editor: turn **Line numbers** off and on; turn **Close brackets and quotes** off and type `(`;
  - Saving: turn **Trim line ends on save** on, add spaces at a line's end, Ctrl+S: they go, and Ctrl+Z brings them back;
  - type in **Search settings**: the matching settings show, from every page;
  - Languages: switch a server off: its chip leaves the status bar; the settings file has `[lsp.<name>] enabled = false`; switch it on: that table is gone;
  - Keyboard: **Change** on a command, press Ctrl+Alt+K: the row shows it and the shortcut works in the main window; **Reset** gives the default back; a bare letter is refused;
  - Trust: **Stop trusting** on the open folder, then `BUILD` in the main window asks again;
  - open `settings.toml` afterwards: your comments are still there, and only the changed keys moved;
  - break the file (`[editor` with no bracket): the window says which line, and nothing can be changed until it is fixed;
  - with the panel open, Ctrl+S and the other shortcuts do nothing in the editor behind it.
- [ ] The trust question (§4.22). Its buttons were not clicked during development:
  - open a folder you never opened: the question is there at once; Enter does nothing; **Not now** closes it;
  - open that folder again: no question; press `BUILD`: the question is back; **Trust this folder** trusts it, and `BUILD` then runs;
  - a trusted folder opens with no question.
- [ ] Tasks that keep running (ADR 0021 decision 4):
  - a long build with an early error: the error is in Problems before the task ends;
  - a real watcher (for example `tsc --watch` with `problems_after`): fix the error and save, and it leaves Problems;
  - start a second task while the first runs: both run, each in its own tab;
  - start the running task again: the status bar says it is already running;
  - a task with `${input:Port}`: the palette asks, Enter starts the task, Esc starts nothing; the second run shows the last answer;
  - a task with `${file}` and no file open: the status bar says to open a file.
- [ ] Files (§4.32):
  - the menu bar and each right-click menu;
  - new file and new folder from the toolbar and Ctrl+N;
  - rename with F2 while the file is open with unsaved edits;
  - drag a file into a folder;
  - cut, copy and paste;
  - delete, then restore it from the Recycle Bin;
  - Open file and Save as.
- [ ] Editor gaps (M16a, §4.29 and §4.32). None of this was done by hand:
  - the Edit menu's Undo, Redo, Cut, Copy, Paste and Select all act on the open file, and each shows its key;
  - copy text in another program, then **Edit > Paste**: it lands at the caret;
  - press Delete five times, then Ctrl+Z once: all five chars come back;
  - in a `.py` file, Enter after `def f():` indents the next line; in a `.md` file, Enter after a line ending in `do` does not; typing `end` on an indented line of a `.js` file leaves it where it is;
  - in a `.rs` file, type `(` after `fn f<'a>`: the closer is added;
  - put the caret after a `(` whose argument is a string holding a `)`: the outline is on the real partner;
  - fold a block, quit and start again: it is still folded.
- [ ] Icons (§3.7). Looked at in pictures only:
  - the Files tree of a folder with many kinds of files: each has its icon, a folder opens and closes its own;
  - the same in the other print (`[editor] theme`), and at 125% and 150% Windows scaling: the strokes stay sharp and nothing is cut off;
  - Go to file, Problems, Search results and the agent window's lists show the same icons, clear of their text;
  - the Instances tree and its legend; the completion list after `game:`; Go to symbol.
- [ ] Extensions (ADR 0020), as far as they are built:
  - in the Extensions view (Ctrl+Shift+X), search `rust language basics` and **Install** `vscode.rust`: an open `.rs` file is coloured as Rust at once, and the result's button reads `INSTALLED`;
  - search with the network off: the view says Open VSX couldn't be reached;
  - **Install from VSIX…** with a `.vsix` file you downloaded from open-vsx.org;
  - a `.luau` file still has its Luau colours;
  - install an extension that has code (for example a language-server extension): the view says its code doesn't run;
  - choose a file that is not a `.vsix`: the status bar says why, and nothing is installed;
  - **Uninstall** removes it, and the `.rs` file loses its Rust colours.
- [ ] An extension's page (ADR 0020 decision 13). It was seen in pictures; nothing was clicked:
  - search `dracula`: each result has its icon after a moment; click a result's name: its page takes the place of the code, with its icon, its facts and its README, and the README's screenshot loads;
  - **What it gives** lists its colour theme; for an extension you know from VS Code (for example `rust-analyzer`) it counts its commands and settings under `FOR VS CODE ONLY`;
  - **Changelog** shows the changes, or says there are none;
  - click a link in the README, and `REPOSITORY`: the browser opens the address the tooltip showed;
  - **Install** on the page: the button turns to `INSTALLING…`, then `INSTALLED`, and `UNINSTALL` appears; **Uninstall** removes it;
  - Esc, the ×, and opening a file each close the page, and the file that was open is back;
  - click an installed extension's name, and a built-in one's: the built-in page opens on **What it gives**;
  - open a page with the network off: the page says Open VSX couldn't be reached, and the rest of the window keeps working;
  - a README with an animated GIF (for example `vscodevim.vim`): it moves; a README with an SVG logo or diagram: it is drawn with its text.
- [ ] Tooltips and the install offer (ADR 0020 decisions 4 and 12). None of this was done by hand:
  - with no Python server installed, open a `.py` file in a folder: the status bar shows `Python (pyright) server not installed`; on a `.js` file without the JavaScript and TypeScript server, `JavaScript and TypeScript server not installed`;
  - rest the mouse on `def` or `await`: a card with AtomaCode's note; on the same word inside a string or a comment: no card;
  - click the chip, then **Run in terminal**: `npm install -g pyright` runs in a terminal tab; when it is done the status bar says `Python (pyright) is installed: starting it.` and the chip becomes `Python (pyright)`;
  - with typescript-language-server beside TypeScript 7 (`npm install -g typescript-language-server typescript`), open a `.js` file in a trusted folder: the status bar says `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).`, the chip `JavaScript and TypeScript stopped`, and the chip's tooltip keeps the fix after the status has gone;
  - now rest the mouse on a function's name: its signature and documentation; on `await`: still AtomaCode's note;
  - a `.c` file with no clangd: the sheet says where to get LLVM and has no Run button.
- [ ] Built-in colours (ADR 0020 decision 11), with no extension installed: open a `.py`, `.js`, `.ts`, `.rs`, `.go`, `.c`, `.cpp`, `.cs`, `.java`, `.html`, `.css` and `.sh` file; each has coloured keywords, strings and comments. An HTML file with a `<style>` and a `<script>` block colours those too.
- [ ] Snippets (ADR 0020 decision 9): with `vscode.markdown` installed, type `link` in a `.md` file and accept the snippet; in a `.ts` file with `vscode.typescript` installed, type `for` inside an indented block: the snippet's lines follow the indentation.
  - Snippet stops (M16a), not done by hand: the first placeholder is selected; type over it and every repeat of it changes; Tab goes to the next, Shift+Tab back; after the last, Tab indents again; Esc in the middle leaves the snippet and the typing stays in the code.
- [ ] Colour themes (ADR 0020 decision 8):
  - install `vscode.theme-monokai` and choose **Use**: the open code takes Monokai's colours at once, and the status bar says what follows at the next start;
  - restart: the whole window is dark;
  - a light theme (for example `Quiet Light` from `vscode.theme-quietlight`): the code is readable, and the selection and the current line are visible;
  - a `.luau` file is recoloured too;
  - **Use AtomaCode's colours** goes back; uninstalling the theme's extension while it is in use goes back too.
- [ ] Known language servers (ADR 0020 decision 4). None was run during development, so this is their first real test:
  - with `rust-analyzer` installed (`rustup component add rust-analyzer`), open a `.rs` file in a Cargo project: a `rust-analyzer` chip appears, then diagnostics and completion;
  - without it, or with only rustup's proxy (`rust-analyzer` on `PATH` but the component missing), the same file shows `Rust (rust-analyzer) server not installed`; its sheet offers `rustup component add rust-analyzer`, and after **Run in terminal** the server starts by itself when the install is done (the chip becomes the server's own);
  - `[lsp.rust-analyzer]` with `enabled = false` in the settings: the server does not start;
  - one more server of your choice, for example `typescript-language-server` on a `.ts` file.
- [ ] Format through a language server (ADR 0021 decision 3), with `rust-analyzer` running: **Format document** on a badly spaced `.rs` file formats it, and one Ctrl+Z brings the old text back. No real server answered this request during development.

## 5. Accessibility

Keyboard paths, read from the code but not yet run:
- every panel opens and takes focus from a key:
  - palette Ctrl+Shift+P, files Ctrl+P, side tree Ctrl+Shift+E, Output Ctrl+Shift+U, Problems Ctrl+Shift+M;
  - terminal Ctrl+`, source control Ctrl+Shift+G, search Ctrl+Shift+F;
  - the agent window Ctrl+Alt+B, which opens in front with the composer focused;
- Tab moves between buttons, and pills and chips draw a focus ring.

- [ ] **Keyboard:** do a whole session without the mouse: open a folder, open a file, edit, save, search, run a task, and send an agent a message. Note every place the keyboard can't reach.
- [ ] **Narrator** (Win+Ctrl+Enter), then **NVDA**:
  - [ ] The code view reads as an edit field named after the file, and arrow keys read the line and the character.
  - [ ] Tabs, tree rows, pills and the six text fields read their names. The text fields are the agent composer, palette, find, search, commit message and rename.
  - [ ] Note what reads nothing. Output rows, terminal tabs and agent cards are known to be unnamed (KNOWN_ISSUES).
- [ ] **DPI:** at 100, 125 and 150% Windows scaling, nothing is cut off or blurred, and clicks land where they should.

## 6. Release

- [ ] Right after the repository goes public, turn on private vulnerability reporting, the channel `SECURITY.md` names: `gh api -X PUT repos/inspectsoftware/Atoma/private-vulnerability-reporting`. It can't be turned on while the repository is private. `gh api repos/inspectsoftware/Atoma/private-vulnerability-reporting` then answers `{"enabled":true}`.
- [ ] Go through `docs/KNOWN_ISSUES.md`. Mark each entry "accepted for v1", or have it fixed.
- [ ] Soak the release candidate for 14 days with no P0 bug.
- [ ] Tag `v1.0.0`. CI attaches the signed installers to the release.
