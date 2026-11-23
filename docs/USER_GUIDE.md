# Atoma Code user guide

Atoma Code is a code editor with AI agents built in. It colours, completes, runs and tests code in many languages, debugs Python and native programs, and has extra support for Luau and for projects of rustudio (a Rust rewrite of Roblox Studio by the same author, not public yet). This guide covers what to install first, how to set it up, and where its settings live.

New to Atoma Code? Start with [Getting started](GETTING_STARTED.md). Both pages are built into Atoma Code: **Help › Getting started** and **Help › User guide** open them in place of the code, with their headings listed on the left; a link to the other page opens it there, and a link to the web opens in your browser. Esc or the × closes the page; so does opening a file or a folder, or switching to another tab.

## Before you start

| You need | For | How to get it |
|---|---|---|
| Windows 10 (19044 or later), x64 | Atoma Code itself | No release has been published yet: build it from source, as the [README](https://github.com/inspectsoftware/Atoma#build-from-source) shows |
| Git 2.25 or later on `PATH` | Source control, checkpoints, worktrees | git-scm.com. The Windows installer tells you if it's missing. |
| An agent you are logged in to | The agent window | Claude Code (`claude`), Codex, Gemini CLI, or any ACP command |
| Node.js | Agents that run on Node (Codex's and Claude's ACP adapters) | nodejs.org; the agent menu says "Needs Node.js" when it is missing |

Windows is where Atoma Code is developed and tested. The build scripts also make a `.dmg` for macOS 11 or later and a `.deb` for Ubuntu 22.04 or later, but neither has been tested by hand, and the agent window's browser, computer use, App Snap, notifications and **Keep the computer awake** work on Windows only.

luau-lsp comes bundled with the installers; a build from source uses `luau-lsp` from `PATH`. The Roblox type definitions (what makes `game:` and `workspace.` complete) are not: when you open your first `.luau` or `.lua` file, the status bar shows **Roblox types missing · Download**. One click downloads them (about 8 MB, with `curl`, which Windows 10 1803+, macOS and most Linux have) and restarts luau-lsp. If the download fails, the chip turns red and reads **Roblox types download failed · Retry**; hover it for curl's message, and click it to try again. If only part of it arrived, the chip comes back the next time you open the folder. For a folder that isn't a Roblox project (a Lune script, say), right-click the chip and choose **Not a Roblox project**; that choice is kept for the folder. The palette command **Download Roblox type definitions** does the same download, and brings the chip back in a folder where you chose **Not a Roblox project**.

### Logging in to an agent

Agents keep their own logins. If the agent chip shows the warning colour, use **Log in** in the agent window: it opens a terminal in the main window running the agent's own login command. Then send your message again.

## Settings

**Settings** at the top right of the window (or Ctrl+,, or **File › Open settings**) opens the Settings window. Pick a page on the left, or type in **Search settings**. A change is saved at once and applies at once; nothing needs a restart.

| Page | What you set there |
|---|---|
| Appearance | light or dark, the zoom of the whole window, the code's font and size, the window's font, the colour theme of the code |
| Editor | wrapping long lines, the minimap, line numbers, the band on the caret's line, closing brackets and quotes, the indentation of a new file |
| Saving | auto-save, keeping unsaved edits on quit, trimming line ends, a final line break, format on save |
| Files | what the Files tree, Go to file and Search leave out, and the folders whose changes on disk aren't followed |
| Languages | each language server on or off (and whether its program is installed), StyLua's program |
| Terminal | the shell |
| Agents | the agents Atoma Code knows, and the wire log |
| Discord | the Discord Rich Presence card, and what is on it (see below) |
| Keyboard | every command with its shortcut: **Change** then press the new keys; **Reset** gives the default back |
| Trust | the folders you trusted, with **Stop trusting** |
| About | the version, and where the files are |

The window writes plain files, and you can edit them yourself too: **Open settings file**, **Open folder settings** and **Open keyboard shortcuts** in the command palette (Ctrl+Shift+P) open them. Your comments in them are kept.

- **User:** `%APPDATA%\AtomaCode\settings.toml` on Windows, `~/Library/Application Support/AtomaCode/settings.toml` on macOS, `~/.config/atomacode/settings.toml` on Linux.
- **Folder:** `.atomacode/settings.toml` in the project. It overrides the user file.
  - Sections that run programs, `[lsp]`, `[format]`, `[agents]` and `[terminal]`, apply only once you trust the folder. So do its `[editor] font` and `[window] font`, since a font can be a path to another computer, and its `[discord]`, so a project you download can't put itself on your Discord profile.
- **Trust:** Atoma Code asks **Do you trust this folder?** the first time you open a folder, and again when you try to run something in a folder you haven't trusted (a task, Run, a test, the debugger, a git command). **Not now** keeps the folder open for reading and editing, in Restricted mode:
  - Until you trust the folder, Atoma Code runs none of its programs: no tasks, Run, Build, tests or debugger; no git at all (no Source control, gutter marks, blame or branch), because a repository's own settings can name programs git runs; no agent checkpoints or worktree threads; no language server that can run the folder's code (rust-analyzer, gopls, clangd, typescript, pyright, zls and the bash server: the status bar says `Rust (rust-analyzer) server waits for trust`, and a click asks the trust question); and none of the language servers, formatter, agents, shell or fonts named in the folder's own settings file. The JSON, HTML, CSS, YAML, TOML and Markdown servers, and Luau's, start in any folder.
  - A **Restricted** chip in the status bar shows the mode for as long as it lasts. Click it, or **Trust this folder** in Source control or the command palette, to trust the folder. Git starts at once; you don't need to reopen the folder.
  - The terminal still opens, with your own shell. What you type there runs as you typed it.

- The window changes the user file. Where the open folder's own file sets a value, the row says so.

```toml
[editor]
theme = "system"        # "light" or "dark"; "system" follows the OS while Atoma Code runs
auto_save = "off"       # "after_delay" or "focus_change"
hot_exit = true
font_size = 14          # the code's size, 8 to 40
indent = "tab"          # for a file with no indentation yet: "spaces_2" or "spaces_4"
line_numbers = true
highlight_line = true   # the band on the caret's line
auto_close = true       # an opening bracket or quote adds its closer
wrap = false            # long lines go on in the rows below
minimap = false         # the whole file, small, at the right of the code
word_completion = true  # with no language server completing a file, its words are offered
trim_trailing_whitespace = false   # Save removes spaces at the ends of lines
final_newline = false   # Save ends the file with a line break
font = "Consolas"       # the code's font: a font on this system, or the full path of a font file on this computer

[window]
zoom = 1.0              # the size of everything, 0.5 to 3.0
font = "Segoe UI"       # the window's font

[files]                 # comma-separated globs, written as in .gitignore
exclude = "**/.git"     # left out of the Files tree, Go to file and Search
watcher_exclude = "**/node_modules/**, **/target/**"   # changes there aren't followed

[discord]               # the Discord Rich Presence card
presence = false        # the card itself; each key below is on by default
folder = true           # "In MyGame"
file = true             # "Working on main.rs"
position = true         # ":8:12" after the file's name
language = true         # the language's logo as a badge on Atoma Code's
repository = true       # the View Repository button
elapsed = true          # the time since Atoma Code started

[lsp.json]              # another language server
command = "vscode-json-language-server"
args = ["--stdio"]
extensions = ["json"]
comment = "//"          # the line comment Ctrl+/ uses for these files
initialization_options = { provideFormatter = true }   # sent when it starts; this one formats only with it
```

**Very long lines** (a minified file, a one-line log, a hex dump) open, scroll and edit like any other. On a line over 10,000 characters every character takes the width of one: a tab is one space wide, Chinese, Japanese or Korean text and emoji are drawn shrunk to that width, and an accent written as a separate character leaves a gap after its letter. With wrap on, such a line breaks after a fixed number of characters, not between words. A line over 20,000 bytes is shown without colours.

**Files that change on disk.** A file with no unsaved edits reloads by itself when another program changes it, and the status bar says `Reloaded {name} from disk`; Ctrl+Z puts the old text back. To follow a growing log (a build or serial log, like `tail -f`), put the caret at its very end (Ctrl+End): each reload keeps it at the end and scrolls there. Scrolling away from the end (with the wheel or the scroll bar) pauses following, so you can read earlier lines while the file grows; scroll back to the end, or press Ctrl+End, and it follows again. With the caret elsewhere, the caret and the scroll stay where they are. A file with unsaved edits is never reloaded by itself: a CHANGED ON DISK banner asks first.

**A save never writes over a change on disk.** Before it writes, every save reads the file again: Ctrl+S, Save all, the quit sheet's Save, Save in the agent window, auto-save, and the save before Run, Build, Debug and the test commands. If another program (an agent, git, a formatter) changed or deleted the file since you started editing it, nothing is written, even when no banner was showing yet, and a sheet asks: **Overwrite** writes your version over the disk's (or recreates a deleted file), **Compare** shows the disk's text against yours with the same choices, **Reload and discard** takes the disk's text and drops your edits, and **Cancel** leaves both alone. Enter doesn't answer it, and no shortcut runs until you answer it. When Save all or quitting meets such files, one sheet lists them: **Overwrite all**, **Save the others** (the rest are saved; these stay unsaved) or **Cancel**. Run, Build, Debug and the tests wait for the answer: Overwrite saves and runs, Cancel runs nothing (`Not run: {name} changed on disk`). Auto-save never asks: it skips the file and shows the CHANGED ON DISK banner. **Keep mine** on the banner counts as the answer, so the next Ctrl+S writes without asking. Save as to a new path is not checked. A file another program holds open so it can't be read (OneDrive, an antivirus) is saved as before, and the status bar says Atoma Code couldn't check it against the disk.

**Unsaved edits on quit (hot exit).** With `hot_exit = true` (the default) quitting never asks: your unsaved edits, tabs and panels come back the next time you open the folder. One window keeps them per folder. If you open a folder that is already open in another Atoma Code window, the new window says `{folder} is open in another Atoma Code window, so this one won't keep unsaved edits for next time.`: it opens the folder's tabs from disk, without the first window's unsaved text, keeps nothing for next time, and asks about changed files when you quit, as with `hot_exit = false`. Closing the first window doesn't change that; open the folder again in the second window (Ctrl+O) and it keeps your edits from then on.

**Big folders and many changes at once.** A package install or a branch switch that changes thousands of files doesn't stop the window: Atoma Code takes the changes in over the next frames, so Go to file and the Files tree catch up a moment later. Files your `.gitignore` or `.ignore` leaves out stay out of Go to file and Search (the Files tree shows them; `.git` and `node_modules` are drawn dimmed). In **Settings › Files**:
- **Leave out** (`[files] exclude`, default `**/.git`) hides folders and files from the Files tree, Go to file and Search.
- **Don't follow changes in** (`[files] watcher_exclude`, default `**/node_modules/**, **/target/**`) is for folders that tools rewrite by the thousand. A tab open on a file there doesn't reload by itself, and the Files tree shows changes there after **Refresh**. Add your own build folders (`dist`, `build`, `out`) if they are large.

Both take globs separated by commas, written as in `.gitignore`; a glob for a folder covers everything in it. A folder's own `.atomacode/settings.toml` can set them too.

**Discord.** **Settings › Discord › Discord Rich Presence** shows on your Discord profile that you are in Atoma Code: `In MyGame`, `Working on main.rs:8:12`, how long Atoma Code has been open, Atoma Code's logo with the language's as a small badge on it, and a **View Repository** button. It is off until you turn it on, and it needs the Discord app running on the same computer (Discord in a browser can't see it). Everyone who can see your profile sees the card.
- A switch for each part chooses what is on it. With **File name** off, the card says `Working in Rust` instead. With no file open, or after 10 minutes without typing, moving the caret or switching files, it says `Idling...` and shows no language; the next keystroke or click in the code brings the file back within 15 seconds.
- **View Repository** opens the folder's `origin` remote in a browser. It shows only in a trusted folder (git runs only there), and its address is sent without the user name, password or token a remote can hold. A remote that isn't on the web (a folder on disk) gives no button.
- Turning it off takes the card away at once; so does quitting. Discord's answer when it refuses the card is in **Output › Atoma Code**.
- To keep one project off your profile, put `[discord]` with `presence = false` in that folder's `.atomacode/settings.toml` and trust the folder.

## Extensions

Atoma Code reads extensions in VS Code's format and uses their data: languages and the grammars that colour them, snippets, colour themes and problem matchers. **It never runs an extension's code**, so an extension's commands, views and its own language server do nothing.

1. Open the **Extensions** view: Ctrl+Shift+X, or the last icon of the side panel.
2. Type in **Search Open VSX**. The results come from [open-vsx.org](https://open-vsx.org), the open registry of VS Code extensions. VS Code's own language grammars are there under the `vscode` publisher: search `rust language basics` for `vscode.rust`.
3. **Install** downloads the extension. Open files of the new language are coloured at once.
4. With the search field empty, the view lists what is installed. **Uninstall** removes an extension.

**Install from VSIX…** installs a `.vsix` file you already have. Searching needs `curl`, which Windows 10, macOS and most Linux systems include.

### An extension's page

Click an extension's name, in the search results or among the installed ones, to see its page where the code is. Esc or the × closes it, as do opening a file or a folder and switching to another tab.

- **Details** is its README, with its pictures. Links open in your browser.
- **What it gives** lists what Atoma Code uses from it: its languages and their file endings, the languages it colours, its colour themes, snippets, language servers, formatters and tasks. Under **For VS Code only** it counts what it holds that Atoma Code doesn't run: its program code, commands, settings, debuggers and the like. Read this tab before installing an extension you know from VS Code: it says how much of it works here.
- **Changelog** is its list of changes, when it ships one.
- The page also has **Install**, **Update** or **Uninstall**, and links to its repository, home page and issues.

Pictures may be PNG, JPEG, GIF, WebP or SVG; a moving GIF or WebP moves. A README's pictures are fetched from where its author put them (most often GitHub), over `https`, when the page shows them.

**Colours are built in** for Luau, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java, HTML, CSS, shell scripts, JSON, Markdown, YAML and TOML. A file of any other language is shown without colours until its extension is installed: search for its name with `language basics`, for example `ruby language basics` for `vscode.ruby`.

**A tool extension is not the colours.** Extensions such as `ms-python.python` are programs for VS Code; Atoma Code doesn't run them, and they bring no colours. The colours of a language are in its `Language Basics` extension.

### Snippets

An extension's snippets appear in the completion list of their language, also in a file with no language server (after the file's words there, see "Completing words, with no server" below): type the first letters of a snippet's name, or press Ctrl+Space, then Enter or Tab.

A snippet lands with its first placeholder selected: type over it, then press Tab for the next one and Shift+Tab for the one before. Esc leaves the snippet. A language server's snippets work the same way.

### Colour themes

A theme extension recolours the code. Search for one in the Extensions view (for example `monokai`, or `theme-defaults` for VS Code's own themes), install it, and choose **Use** under it in the list of installed extensions. **Use Atoma Code's colours** at the top of that list goes back.

The theme applies to the code at once. The panels around the code keep Atoma Code's own look; with a dark theme in the light look (or the other way round), they change the next time Atoma Code starts.

### Completion and diagnostics in other languages

**Tooltips.** Rest the mouse on a name and Atoma Code shows what it is: a function's signature and its documentation, a variable's type. This comes from the language's *language server*, a program you install once per language. On a keyword (`async`, `def`, `await`, `local`...) Atoma Code shows its own short note, with or without a server.

**Completing words, with no server.** In a file no language server completes (none installed, one waiting for trust or still starting, or a `.txt` file), typing the third letter of a word opens a list of words: those of the file, nearest the caret first, then those of the other open files of the same language, then the language's keywords and, for Python, Luau, JavaScript and TypeScript, common built-in names such as `print`, `len` or `pairs`, and any snippets. Enter or Tab puts the chosen word in, Esc closes the list. When you have typed a whole word, the list shows it first and Enter just starts a new line; the list opens by itself only when a longer word starts with what you typed. It doesn't open by itself inside a string or a comment; Ctrl+Space opens it anywhere. These are only words that are already there, with no idea of what they mean. Once the language's server runs, its own completion takes over. **Complete words** in the Settings window (`[editor] word_completion = false`) turns it off.

Atoma Code knows 13 common language servers and starts one when you open a file of its language, if the program is installed and on your `PATH`.

**In a folder you haven't trusted,** the servers that can run the folder's own code (Rust, Go, C and C++, Python, TypeScript and JavaScript, Zig and shell scripts: build scripts, the project's toolchain, programs found in the folder) don't start. The status bar shows `{server} server waits for trust`, for example `Rust (rust-analyzer) server waits for trust`; click it to answer the trust question. Once you trust the folder the server starts. A server of your own in `[lsp.<name>]` that takes the place of one of these, by its name or for its files (`[lsp.rust-analyzer]` with other arguments, or another server for `.rs`), waits the same way. A server of your own for other files starts in any folder.

**When the server is missing,** the status bar shows `{server} server not installed`, for example `Python (pyright) server not installed` on a Python file, or `JavaScript and TypeScript server not installed` on a `.js` or `.ts` file. Click it: Atoma Code shows the install command and, when you choose **Run in terminal**, types it into a terminal tab. When the install is done the server starts by itself. Atoma Code itself downloads nothing. This also happens when the program is there in name only: rustup puts a `rust-analyzer` on your `PATH` that only says `Unknown binary` until you run `rustup component add rust-analyzer`, so a `.rs` file shows `Rust (rust-analyzer) server not installed` and the sheet offers that command.

**When the install tool is missing too,** the sheet says what to install first and where to get it, with a button that opens the page: most servers (Python's pyright, JavaScript and TypeScript, JSON, HTML, CSS, YAML, Bash) are installed with npm, which comes with Node.js, so the sheet says to install Node.js (the LTS version) from nodejs.org; Rust's and TOML's come with Rust (rustup.rs), Go's with Go (go.dev/dl). Install it, then click **Look again**: Atoma Code reads your `PATH` again, so a program installed while it runs is found without a restart, and the sheet then offers **Run in terminal**. For Python there is also a way without Node.js: `python -m pip install "pyright[nodejs]"` (a button, **Install with pip**, when Atoma Code finds your Python). pip puts `pyright-langserver` in Python's `Scripts` folder. After **Install with pip**, Atoma Code looks in that folder too, so the server starts even when the folder is not on your `PATH`; the status bar then names the folder, and you add it to your `PATH` so the server is found the next time you start Atoma Code. If you type the pip line yourself, that folder must be on your `PATH`. Atoma Code also reads `PATH` again when you come back to its window, so other tools you install (Node.js for an agent, Python for Run) are found the same way; a terminal tab opened before keeps its old `PATH`, so open a new one.

**When a server can't start,** the status bar says why in the server's own words for a few seconds (a long reason is cut with `…`: rest the mouse on it to read it all), and so does its channel in Output, where it stays. A server that started and then refused, as the JavaScript and TypeScript server does, keeps a chip that shows it stopped: rest the mouse on it to read why again, and click it to try again after the fix. For JavaScript and TypeScript the usual reason is TypeScript 7, which has no `tsserver` yet, or no TypeScript at all: the status bar then says `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).`, and the server's own words are in Output › JavaScript and TypeScript. Atoma Code's install command already installs TypeScript 6. A project's own TypeScript in its `node_modules` is used first when it works. A server that stops before it has even started (a mistake in its settings, say) shows `{server} couldn't start` in the status bar while its file is on screen: rest the mouse on it for the last thing it said, and click it to open its channel in Output, which keeps its last lines. Atoma Code tries it again when you come back to its window; once it starts, the chip goes.

| Language | Install this program |
|---|---|
| Rust | `rust-analyzer` (`rustup component add rust-analyzer`) |
| Go | `gopls` |
| C and C++ | `clangd` |
| Python | `pyright-langserver` |
| TypeScript and JavaScript | `typescript-language-server`, with TypeScript 6 (`npm install -g typescript-language-server typescript@6`) |
| JSON, HTML, CSS | `vscode-json-language-server`, `vscode-html-language-server`, `vscode-css-language-server` |
| YAML, TOML | `yaml-language-server`, `taplo` |
| Zig, Markdown, shell scripts | `zls`, `marksman`, `bash-language-server` |

- To use another server, or other arguments, add `[lsp.<name>]` to the settings, as shown above. It replaces the known server of that name.
- To turn a known server off: `[lsp.rust-analyzer]` with `enabled = false`.
- An extension can also name a language server or a formatter. Atoma Code runs such a program only after you choose **Allow** under that extension in the Extensions view, where its whole command line is shown.
- **Format document** (Edit menu) uses the language server's own formatting when no formatter is named for the file: for example rustfmt through `rust-analyzer`, gofmt through `gopls`, or the JSON, HTML and CSS servers' own.
- **Format on save** (Settings, Saving; `[format] on_save = true`) formats the file before each Ctrl+S: with StyLua for Luau, the formatter an extension names, or else the file's language server. Ctrl+S then saves once the server's changes are in. A server that takes longer than 1.5 seconds doesn't hold the save up: the file is saved as it is, and the status bar says `Saved without formatting: {server} didn't answer in time.` (If the file couldn't be written, the status bar says why instead, and the tab stays unsaved.) If you type while it waits, the file is saved as it is on screen, unformatted. Auto-save and Save all never format.

Problems with an extension are listed in **Output › Atoma Code**. An extension marked `Has code that Atoma Code doesn't run` still gives its languages and grammars.

Extensions live in the `extensions` folder of Atoma Code's state folder (see "Where things are kept"). `.luau` and `.lua` files always use Atoma Code's own Luau colouring. For completion and diagnostics in another language, add its language server under `[lsp.<name>]` in the settings, as above.

## Source control

Ctrl+Shift+G shows the Source control view: stage files with `+`, unstage with `−`, type a message and **Commit** (Ctrl+Enter). Git runs only in a folder you trust. The `+` and `−` on a section's header stage or unstage all its files at once, however many there are.

**What git says.** Everything git writes, including a hook's output and its warnings, goes to **Output › Git**. A warning from the status is written once, when it first appears, not on every refresh; when many files get git's line-ending warning (`LF will be replaced by CRLF`), the first 5 are listed and the rest counted. When a command fails, the status bar shows the line that says why, such as `git: fatal: Not possible to fast-forward, aborting. See Output › Git.`, and the rest is in Output › Git.

**Folders git couldn't read.** If git can't open a folder, the view says so above the list, for example `Git couldn't read 1 folder (Filename too long). Files under it are not listed.` Those files are not committed until git can read them. On Windows, a path over 260 characters is the usual cause: **Turn on long paths for this repository** sets git's `core.longpaths` for this repository (it asks first), and the list is read again.

**Pull.** **Git: Pull** (Git menu or palette) fetches, then brings your branch up to date when it only lacks the remote's commits. When both sides have new commits, it asks, for example `main and origin/main have diverged (2 and 3 commits).`: **Merge** joins them in a merge commit (`git pull --no-rebase`), **Rebase** puts your commits on top of the remote's (`git pull --rebase`), and **Cancel** leaves the branch as it is. Either can stop on conflicts, which you finish as below. A rebase refuses to start while files have changes that aren't committed: commit them first.

**Conflicts.** When a merge, rebase, cherry-pick or revert stops on conflicts, a banner at the top of the view says so, for example `Merging feature/discount into main`, `Merging main of origin into main` (after a `git pull`) or `Rebasing main onto origin/main (step 2 of 5)`. To finish it:
- Open each file under **Conflicts**. Each conflict block is tinted: green for the current side (the name after `<<<<<<<`, such as `HEAD`), indigo for the incoming side (the name after `>>>>>>>`). Put the caret in a block and run **Accept current change**, **Accept incoming change** or **Accept both changes** from the Git menu or the command palette, or edit the block by hand. Ctrl+Z undoes an accept. **Next conflict** and **Previous conflict** move between blocks.
- Save the file, then click `+` on its row to mark it resolved. If it still has conflict markers, Atoma Code asks first. A file one side deleted and the other changed asks whether to keep it or delete it.
- **A merge:** once no conflict is left, **Commit**. The message box already holds git's merge message.
- **A rebase, cherry-pick or revert:** **Continue** in the banner. A rebase can also **Skip** the commit it stopped on.
- **Abort** in the banner puts everything back as it was before the command started. It asks first. After an aborted merge, the merge message leaves the message box, unless you edited it.

There is no three-way merge editor.

## Run and build

- **Run** (F5, or `RUN` in the header) runs the project. With no run task in the folder, it saves the open file and runs that file, in the file's own folder.
- **Build** (Ctrl+Shift+B, or `BUILD` in the header) runs the default task. With none, it compiles the open file.
- **No setup is needed** in a folder with a `Cargo.toml`, a `package.json` with scripts, a `go.mod`, a `CMakeLists.txt`, a .NET project or solution, or a Makefile: Atoma Code makes tasks from it, and **Run task** lists them. For example a Cargo project gets `cargo build` (Build), `cargo run` (Run), `cargo test`, `cargo check` and `cargo clippy`.
  - The same goes for Maven (`pom.xml`), Gradle, Zig (`build.zig`), Swift packages, Mix, Dart (`pubspec.yaml`), sbt, Stack, Dune, Shards, xmake, Bazel, Ant, Rake, SCons and Ninja.

**A single file** runs with the language's own tool, which must be installed and on your `PATH`. Atoma Code installs none; when the tool is missing, the status bar names it.

| The file is | It runs with the first of these that is installed |
|---|---|
| Python | `python`, `python3`, `py`; on Windows a `python` from the Microsoft Store's app aliases comes last (see below) |
| JavaScript, TypeScript | `node`, `bun`, `deno`; for TypeScript `tsx` first (Node runs TypeScript itself from 22.18 on) |
| C, C++ | `gcc`/`g++`, `clang`/`clang++`, `cc`/`c++`, `zig`, `cl`: compiled, then run |
| Rust | `rustc`: compiled, then run |
| Java, Kotlin | `java File.java` (JDK 11 on); `kotlinc` to a jar, then `java -jar` |
| C#, F# scripts | `dotnet run File.cs` (.NET 10 on), `dotnet fsi` |
| Go, Zig, Nim, Crystal, Odin, D, Swift, Dart | `go run`, `zig run`, `nim r`, `crystal run`, `odin run`, `rdmd` or `dmd -run`, `swift`, `dart run` |
| Fortran, Pascal, COBOL, CUDA | `gfortran`, `fpc`, `cobc`, `nvcc`: compiled, then run |
| Shell, PowerShell, batch | `bash` or `sh`, `zsh`, `fish`; `pwsh` or `powershell`; `cmd` |
| Ruby, PHP, Perl, Lua, Luau, R, Julia | `ruby`, `php`, `perl`, `lua`, `luau` or `lune`, `Rscript`, `julia` |
| Scala, Groovy, Elixir, Erlang, Haskell, OCaml, Clojure, Common Lisp, Racket, Tcl, AWK | `scala-cli` or `scala`, `groovy`, `elixir`, `escript`, `runghc`, `ocaml`, `clojure` or `bb`, `sbcl`, `racket`, `tclsh`, `awk` |

- A compiled file's program is built into your temp folder, not beside the source.
- **Python on Windows:** Windows can put a `python` on your `PATH` that only offers to install Python from the Microsoft Store. It lives in `AppData\Local\Microsoft\WindowsApps`, so Run, Debug and the test runner pass over a `python` or `python3` there and take one from anywhere else first, then `py` (the launcher python.org installs, wherever it is). When the one in that folder is all there is, F5 runs it and the status bar says once, also after the run fails: if the terminal says Python was not found, install it from python.org and tick "Add python.exe to PATH". A Python installed from the Store lives in the same folder and works. A virtual environment's `python` first on your `PATH` still wins, and a task of your own that names `python` runs that.
- A C, C++ or CUDA program in several files of one folder is built from all of them: the file with `main` and every other file of that language beside it. F5 in any of them builds the program. A program spread over several folders needs a build file (a Makefile, `CMakeLists.txt` and so on) or a task of your own.
- A task of your own with the same name replaces a detected one. Your own `default = true` or `run = true` task takes Build or Run.
- The compiler's errors and warnings join the Problems tab when the task ends.

## Tests

- **Test: Run the test at the caret** (F6) runs the test the caret is in. **Test: Run the tests in this file** (Shift+F6) and **Test: Run all tests** (Ctrl+Shift+F6) do what they say. All three are in the Run menu.
- Atoma Code knows Cargo, Go, pytest and Node (its own `node --test`, and vitest, jest or mocha when the package names one).
- The run shows in a terminal tab. Afterwards each test in the open file has a mark in the gutter: a tick when it passed, a cross when it failed, a ring when it was skipped. Failures are also in the Problems tab, and the status bar sums the run up.
- The marks are those of the last run. They leave while you type and come back when you pause.

## Debugging

Atoma Code debugs through a debugger you already have on your `PATH`. It downloads none.

| To debug | Install |
|---|---|
| Python | `debugpy` in the Python on your `PATH` (`python -m pip install debugpy`) |
| C, C++, Rust, Zig | `lldb-dap` (it comes with LLVM), or `gdb` 14 or newer |

- **Set a breakpoint:** F9 on the caret's line, or click in the strip left of the line numbers. A filled circle marks it.
- **Start:** **Debug: Start debugging** (Ctrl+F5, Run menu).
  - With a Python file open, that file is debugged.
  - In a Cargo project, Atoma Code runs `cargo build` first, then debugs the package's program.
  - For anything else, say what to debug in `.atomacode/launch.toml`:

    ```toml
    program = "build/tool"        # from the folder; an executable or a .py file
    args = ["--fast"]
    cwd = "."
    build = "make"                # a task to run first (optional)
    adapter = "gdb"               # lldb-dap, gdb or debugpy (optional)
    [env]
    MODE = "debug"
    ```
- **When the program stops,** its line has an arrow and a tinted band, and the **Debug** tab of the bottom panel shows the call stack, the variables and what the program printed. Click a frame to see its place and its variables; click a variable with parts to open it.
- **Keys:** F5 continues, F10 steps over, F11 steps in, Shift+F11 steps out, Shift+F5 stops.
- **Expressions:** type one in the line under the console and press Enter.
- Luau has no debugger (rustudio has no debug adapter). Go is not supported yet.

## Tasks

Put build, lint and serve commands in `.atomacode/tasks.toml`:

```toml
[[task]]
name = "lint"
command = "selene src --display-style=quiet"   # a line for your shell
problem_matcher = "selene"                     # luau, selene, generic, rustc, tsc, go, or a regex table

[[task]]
name = "build"
program = "rojo"                               # or a program with arguments
args = ["build", "-o", "build.rbxlx"]
depends_on = ["lint"]
default = true                                 # Ctrl+Shift+B runs it

[[task]]
name = "serve"
command = "rojo serve"
background = true                              # started, not waited for
run = true                                     # F5 runs it
env = { PORT = "${input:Port}" }               # asks for "Port" before it starts

[[task]]
name = "watch"
command = "npx tsc --watch"
background = true
problem_matcher = "tsc"
problems_after = "Starting (incremental )?compilation"   # only the latest build's errors

[[task]]
name = "run this file"
program = "deno"
args = ["run", "${file}"]                      # the open file
```

**Run task** (command palette) lists them; **Run build task** (Ctrl+Shift+B) runs the default one.
- Each step opens its own terminal tab.
- A step's problems join the Problems tab while it runs, and are read once more when it ends. A `background` step, such as a watcher, keeps reporting.
- A failing step stops the rest of its chain.
- Several tasks can run at the same time. The same task can't be started twice.
- `${input:Label}` asks you for a value before the task starts, and remembers your last answer until Atoma Code closes. `${file}` is the open file's path. Both work in `command`, `program`, `args`, `cwd` and `env` values.
- In a `command`, `${file}` is quoted for your shell, so a path with spaces or quotes stays one word: write `python ${file}` (quotes right around it are dropped, so `python "${file}"` is the same). Inside a string you quoted yourself, the path becomes part of that string: `cp "${file}" "${file}.bak"` and `echo "Running ${file}"` work. In PowerShell, put text that follows the path inside quotes with it (`"${file}.bak"`): PowerShell reads `${file}.bak` as `.bak` of the quoted path, which is nothing. Under cmd a path with `"`, `%` or `!` in it is refused. An `${input:Label}` answer goes into a `command` as you typed it, so quote it yourself if it needs quotes.
- On Windows a program that is a batch file (`.bat` or `.cmd`, such as `mvn` or `gradle`) can't be given an argument with `& | < > ^ % !` in it: the task stops and says which argument.
- Tasks run only in a trusted folder. In another one, Atoma Code asks whether you trust it.
- An extension can give a problem matcher: name it as `problem_matcher = "$name"`. An extension can also offer tasks, which follow the folder's own in the list once you allowed them in the Extensions view.

## Agents

The agents have a window of their own. **AGENT** in the header, or Ctrl+Alt+B, opens and closes it. Closing it stops nothing: your agents keep working.

- **Keys in the agent window:** Ctrl+1 to Ctrl+8 open the rail's pages, Ctrl+K searches the threads (Enter opens the first, Esc clears), Ctrl+L puts the cursor in the message box, Ctrl+B folds the Threads column, Ctrl+F finds in the thread (or, after a click in the Code column's file, in that file), Alt+P pins Find's current match, Esc twice stops a running turn, Ctrl+Shift+Enter sends the terminal's output, and Ctrl+Shift+E steps the effort (Left and Right change it too).
- **Undo:** **Undo this part** puts some lines back, **Undo file** one file, **Undo this turn** every file of a turn, and **Undo everything from here…** (in a message's **···** menu) every file from that message on. Each asks first where it can't be taken back with Ctrl+Z.
- **Git:** **Commit & push** in the side panel commits the files you tick (this thread's first) to the branch it names, makes a **New branch**, and asks before it pulls or pushes.
- **The rail** (far left) switches the page: Threads, Inbox, Board, Automations, GitHub, Usage, All folders and Remote access. Hover a button for its name.
- **The side panel** (right) is the **Environment** card: what the thread changed, where it works and on which branch, **Commit & push**, the terminal and the browser, and **Editor view**. When you pick a file, the diff, the browser or a second thread, the Code column takes its place; the side panel button in the bar over the conversation closes it again, or hides the card.
- **Threads** (left): **New thread** starts a thread. Pick an agent on the chip under the message box, then say what it should do. Several can run at once. The list shows each one's state (`Working`, `Needs you`, `Done`, `Stopped with an error`, `Idle`), then the folder's earlier threads. Click one to show it. Right-click one for **Delete thread…**, which also removes its worktree and its checkpoints.
- **The conversation** (middle) is the thread you picked.
- **Code** (right) lists the files the thread changed. Pick one to read it and edit it there: it is the same file as in the main window, so an edit in one is in the other. The bars in its gutter mark the lines the thread changed. **Save**, or Ctrl+S, saves it. **Open in editor** shows it in the main window, where completion and the other language help are.
- **Mentions:** in a message, `@path/to/file.luau` (or `@file.luau:12`) sends a file, `@problems` sends the diagnostics, and `@selection` the editor's selection. Drop or paste an image to send it to agents that take images.
- **Commands and options:** `/` lists the agent's own commands. Under the message box, each of the agent's options has its name before it: **Mode** (how much the agent may do without asking), **Model**, and whatever else it offers, such as **Effort**, **Fast mode** and **Ultracode** for Claude. A list opens a menu that says what each choice is for, levels are a row to click, and on or off is a switch. Hover an option for what it does. The agent's name is at the right. They show once the agent has started: at once for a new thread in a folder you trust, and with your first message otherwise.
- **Queue:** a message sent while the agent works waits for the turn to end.
- **Live edits:** when an agent writes to a file, the lines it changed light up in the editor for a few seconds, in the main window and in the agent window. Turn **Follow** on to have the editor open each file as the agent writes to it.
- **Follow** (under **+** in the message box) shows what the agent's tools point at in the Code column.
- **Changes:** after a turn, the Changes card lists the files this thread changed. Files changed during the turn that Atoma Code can't tie to this thread alone (a command the agent ran, another program, or another thread or you as well) are listed apart, under **Changed during this turn, not attributed**. Files only another thread or your own saves in Atoma Code changed are not listed. You can:
  - reject one hunk, a file, or **Undo this turn**: files go back, but the conversation stays;
  - **Undo this turn** puts back this thread's own files. Its sheet also names the not-attributed files no other thread and no edit of yours in Atoma Code touched (most often what the agent's commands changed): tick **Also put back** to restore those too. It always leaves files another thread or you also changed, and any file changed since the turn, and its message names each one it left. Reject a not-attributed file on its own row: it asks first, and says it may not be the agent's. A new file that may not be the agent's goes to the Recycle Bin, never away for good;
  - start a thread with **New thread in a worktree** to keep the agent's work in a separate copy of the folder until you **Apply to folder**. Apply as often as you like: each one brings what changed since the last. **Remove** asks first and says how many files there aren't applied yet; **Apply, then remove** brings them over before the worktree goes. Both are off while a turn runs.
- **Checkpoints:** Atoma Code keeps them as hidden git refs (`refs/atomacode/checkpoints/…`). They never touch your branches, index or history. The first turn in a repository explains how to delete them. In a folder you haven't trusted there are no checkpoints and no worktree threads, since both run git: the Changes card then lists only what the agent reported, and a **Restricted** strip in the agent window says so. A thread that already has a worktree or checkpoints (from before, or from when the folder was trusted) can't be deleted there: **Delete thread…** asks you to trust the folder first, since removing them runs git, and the thread stays until you delete it again.
- **Finding threads:** search above the list. Right-click a thread to **Rename…**, **Pin** it (pinned ones list first), **Archive** it (hidden until **Show archived** at the bottom), or **Show side by side**: a running thread's conversation takes the Code column's place, and you can answer its questions there. Threads that need you list first.
- **Long turns fold:** a finished turn shows your message, the agent's last answer and its Changes card; the steps between fold under **Worked for …**. Click it to see them. **Ctrl+F** finds text in the thread.
- **A message's `···` menu:** **Copy**; **Fork from here** (a new thread with the conversation up to there); **Edit and resend** (a fork before your message, with its text ready to change); **Undo everything from here…** (puts back every file the thread changed from that message on; the conversation stays). A fork starts a new agent session: the conversation so far goes with your first message there.
- **The Thread menu** (top right): **Side chat** asks a quick question beside the thread, with its conversation, and leaves the thread as it is. **Set goal…** gives the thread an objective; with **Keep going** on, each turn that ends well starts the next by itself, until the agent says `GOAL MET`, a question or an error stops it, you press Stop, or 20 turns ran. **Export…** saves the thread as Markdown. **Commit all…**, **Pull**, **Push** and **Create pull request** work on the folder's git (a pull request needs the GitHub CLI, `gh`).
- **Attach files…** (under **+** in the message box) sends files or images with the next message; you can also paste an image with Ctrl+V. What you were writing stays with its thread when you show another. Queued messages are listed above the field: **Edit** takes one back, **Remove** drops it.
- **Diff and review:** in the Code column, **Diff** shows what the thread changed in the file, in its last turn or in all of them. Click a line to write a comment for the agent; the comments go with your next message.
- **Board:** to-dos for this folder. **Start** gives one to the agent for new threads; it then moves by itself through Running, Needs you and Review. Mark it **Done** when you're happy.
- **Automations:** a prompt sent to an agent every so many minutes, or daily at a time. Each run gets a new thread, or continues the same one. They run only while Atoma Code is open on the folder. When a background thread needs you while Atoma Code isn't in front, its taskbar button flashes.
- **Terminal:** the terminal button in the bar over the conversation (or Ctrl+`) opens a shell at the bottom of the window, where the shown thread's agent works. **Send output** sends its last 200 lines with your next message.
- **More in the list:** right-click a thread to **Snooze** it (it comes back with a reminder). Tabs above the conversation keep the threads you showed last. Search also looks inside threads once you type two letters. A thread that was working when you closed Atoma Code is offered for **Resume** next time.
- **Messages:** the `···` menu also has **Quote in reply** and **Pin message** (pins show in a strip). After a stop or an error, **Continue** asks the agent to go on, and **Continue with…** hands the thread to another agent. Starting a message with `@gemini` (any agent's id) sends it to that agent.
- **Inbox:** what needs you, with each question answered right there; to-dos to review; what the agents did today. **More ▾** has **Automations**, **GitHub**, **Usage**, **All folders** and **Remote access**.
- **Hubs:** **New hub…** on the agent chip gives a goal to a coordinator that splits it among up to 8 workers and combines their work. Agents can also start and message threads, add to-dos and show you cards with choices, through Atoma Code's own tools.
- **GitHub:** this folder's pull requests and issues, through your GitHub CLI (`gh`). **Send to agent**, **Ask**, and **Auto-fix CI**, which gives a pull request's failing checks to an agent to fix and push.
- **Browser:** **Browser** in the Code column opens a browser for previews (`localhost:3000`, say). It has its own profile, not your browser's logins. **Send page** sends the page with your next message, and agents can open, read and click pages.
- **Computer use:** off for every thread. **Computer use: on** in a thread's menu (**···** in the bar over the conversation) lets its agent look at your screen and use the mouse and keyboard; each action is logged in the thread. **Snap a picture of** under **+** in the message box sends a picture of a window or the screen.
- **Remote access:** turn it on in **More ▾ › Remote access** and open the address it shows on your phone or another computer on the same network to see your threads, answer agents and send messages. Anyone with the address can do the same, and it isn't encrypted: use it on a network you trust and turn it off after.
- **Settings › Agents:** **Keep the computer awake** while agents work, and **Notifications** when a thread in the background needs you.
- **MCP:** agents can call Atoma Code's own tools, `get_diagnostics`, `get_open_editors`, `get_selection` and `reveal`. Atoma Code passes them to each agent session itself; nothing to set up.

## Keyboard

The command palette (Ctrl+Shift+P) shows every command with its keys. The **Keyboard** page of the Settings window (Ctrl+,) changes them: **Change**, then press the new keys. A two-step chord such as Ctrl+K Ctrl+C, or a shortcut that works only in one part of the window, is written in the file: **Open keyboard shortcuts**.

**Go back and Go forward.** Alt+Left takes you back to where you were before a jump, and Alt+Right forward again (Ctrl+- and Ctrl+Shift+- on macOS). The mouse's back and forward buttons do the same, and so does the top of the **Go** menu. A jump is Go to definition (F12 or Ctrl+Click), a row in Problems, Output, Search or the references list, F8, Go to line, Go to symbol, Go to file, opening a file, picking a tab, Ctrl+Tab, and a click or Ctrl+Home / Ctrl+End more than 10 lines away; the arrow keys and PageUp / PageDown are not. The last 50 places are kept with the folder. A place in a file you closed opens the file again; one in a deleted file is skipped. With the completion list or the rename field open, the first Alt+Left only closes it. To move the caret by word, use Ctrl+Left and Ctrl+Right; Alt+Left no longer does it.

**Comments.** Ctrl+/ comments out the selected lines with the file's own comment, `//`, `#`, `;` or `--`, or takes it off again. In a language with block comments only, such as CSS, HTML or Markdown, it wraps each line instead: `/* a */`, `<!-- a -->`. Shift+Alt+A (**Toggle block comment** in the Edit menu) wraps exactly what is selected, or unwraps it. Atoma Code refuses to wrap text that already holds the comment's start or end (`/*`, `*/`, `<!--`, `-->`), since block comments don't nest, and it doesn't unwrap two comments as if they were one (`/* a */ b /* c */`). For a file type it doesn't know, nothing changes and the status bar says so: install its language extension. CSS or JavaScript inside an HTML file gets `<!-- -->` too.

## Where things are kept

- **Threads:** under the state folder (`%LOCALAPPDATA%\AtomaCode` on Windows, `~/Library/Application Support/AtomaCode` on macOS, `~/.local/state/atomacode` on Linux), `threads/`.
- **Worktrees:** `worktrees/`.
- **Sessions:** `sessions/`.
- **Extensions:** `extensions/`, one folder for each.
- **Third-party licences:** shipped with the installer, in the `third-party` folder.
