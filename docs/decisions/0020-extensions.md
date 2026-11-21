# ADR 0020: Extensions

- Status: **accepted** 2026-11-14. The owner chose, in three rounds:
  - the model (decision 1), the registry (decision 5), the first contribution points (decision 2) and the highlighting engine (decision 7);
  - AtomaCode's own manifest entries with programs on `PATH` only (decision 3), and the built-in server list that starts a server when its program is found (decision 4);
  - grammars for JSON, Markdown, YAML and TOML built in, after a licence check (decision 11).
- Date: 2026-11-14
- Decided by: project owner
- Context:
  - The owner asked on 2026-11-14 for extensions "the same way VS Code does", giving support for other languages and other utilities. This adds scope to v1; the roadmap had extensions out of v1.
  - Research 0010 found:
    - a VS Code extension is a zip with a `package.json`, and much of a language extension is plain data;
    - VS Code has no data entry for language servers: each extension starts its server from JavaScript;
    - running real extensions means Node.js and a re-implementation of the `vscode` API, about 127,000 lines in VS Code itself;
    - Open VSX is the registry other editors use; Microsoft's Marketplace forbids other products.
  - Spike S4 (research 0010, section 8) measured the engines that read VS Code grammars.
  - AtomaCode already has a generic LSP client configured in `[lsp.<name>]` (ADR 0012), tasks with problem matchers (ADR 0018), and one lexer, for Luau, which today colours every file.
- Markers: [V] verified (measured, or read from source); [U] unverified; [H] hypothesis.

## Decision

1. **An extension is a folder in VS Code's package format, and AtomaCode uses its data only.**
   - The manifest is `package.json`. Existing `.vsix` files install as they are.
   - **Nothing from an extension runs inside AtomaCode:** no JavaScript, no WebAssembly, no native library.
   - An extension that has `main` or `browser` is installed, and the Extensions view says: `Has code that AtomaCode doesn't run. Its languages, grammars, snippets and themes work.`
   - Extensions written for AtomaCode use the same manifest.

2. **What AtomaCode reads from the manifest.**
   - Identity: `publisher`, `name`, `version`, `displayName`, `description`, `license`.
   - `contributes.languages`: `id`, `extensions`, `filenames`, `aliases`, `configuration`.
     - From the language configuration file: `comments.lineComment`, `comments.blockComment`, `brackets`, `autoClosingPairs`. Its other entries are JavaScript regular expressions and are not used.
   - `contributes.grammars`: `language`, `scopeName`, `path`, `embeddedLanguages`, `injectTo`.
   - `contributes.snippets`: `language`, `path`.
   - `contributes.themes`: `label`, `uiTheme`, `path`.
   - `contributes.problemMatchers`.
   - AtomaCode's own entries (decision 3).
   - Everything else is ignored without an error: commands, views, keybindings, menus, icon themes, debuggers, settings.

3. **AtomaCode's own entries live in a top-level `atomacode` object.** They cover what VS Code does in JavaScript:

   ```json
   "atomacode": {
     "languageServers": [
       { "name": "rust-analyzer", "command": "rust-analyzer", "args": [],
         "languages": ["rust"], "extensions": { "rs": "rust" },
         "settings": {}, "settingsSection": "rust-analyzer" }
     ],
     "formatters": [
       { "command": "toyfmt", "args": ["-"], "languages": ["toy"] }
     ]
   }
   ```

   - **Which files an entry is for:**
     - `languages`: language ids. The entry serves the simple file endings (`.rs`, not `.d.ts`) that any installed extension gives those languages.
     - `extensions`: file endings, each with the language id the server is told in `didOpen`. This works without any language extension.
     - An entry needs at least one of the two.
   - **A language server** also has a `name` (its Output channel and its `[lsp.<name>]` key), and may have `settings` with a `settingsSection`, as `[lsp.<name>]` does (ADR 0012).
     - **Amended 2026-11-21 (user study item lang-05):** it may also have `initializationOptions`, any JSON value, sent as the `initialize` request's `initializationOptions` (`[lsp.<name>] initialization_options` for the user's own). The built-in list gives `html`, `css` and `json` `{"provideFormatter": true}`: those servers format only with it (ADR 0021 decision 3, amended 2026-11-21).
   - **A formatter** reads the text on stdin and writes the result to stdout, as StyLua does (ADR 0012 decision 10).
   - **A command is a program found on `PATH`, or an absolute path.** A command with `/` or `\` that is not absolute is refused, so a program inside the extension's folder is never run. An extension points at tools the user installed; it cannot bring its own executable. This is the rule agents and StyLua already follow.
   - **The user allows an installed extension's programs before any of them runs.**
     - The Extensions view lists each one's whole command line under the extension, as `Wants to start: …`, with **Allow**. After that it reads `May start: …`, with **Stop allowing**.
     - After an install the status bar says: `It names programs to start: allow them in the Extensions view.`
     - The choice is kept in `extension-programs.toml` in the config folder, by extension id and command line. An update that changes a command line asks again.
   - **Settings win.** A server from `[lsp.<name>]` keeps its name and every file type it serves. `[lsp.<name>] enabled = false` turns off an extension's server of that name; it needs no other key.
   - **Tasks** an extension offers are in decision 10.

4. **A built-in extension lists well-known language servers.**
   - It is one manifest compiled into AtomaCode, in the same format (`builtin/servers/package.json`): 13 servers. Each command line was checked against Helix's `languages.toml` [V, 2026-11-14]:

     | Name | Command | Files |
     |---|---|---|
     | `rust-analyzer` | `rust-analyzer` | `.rs` |
     | `gopls` | `gopls` | `.go` |
     | `clangd` | `clangd` | `.c .h .cpp .cc .cxx .hpp .hh .hxx` |
     | `pyright` | `pyright-langserver --stdio` | `.py .pyi` |
     | `typescript` | `typescript-language-server --stdio` | `.ts .mts .cts .tsx .js .mjs .cjs .jsx` |
     | `json` | `vscode-json-language-server --stdio` | `.json .jsonc` |
     | `html` | `vscode-html-language-server --stdio` | `.html .htm` |
     | `css` | `vscode-css-language-server --stdio` | `.css .scss .less` |
     | `yaml` | `yaml-language-server --stdio` | `.yaml .yml` |
     | `taplo` | `taplo lsp stdio` | `.toml` |
     | `zls` | `zls` | `.zig` |
     | `marksman` | `marksman server` | `.md` |
     | `bash` | `bash-language-server start` | `.sh .bash` |

   - A server starts only when a file of its language opens and its program is on `PATH`. Nothing is downloaded.
   - **A known server never complains.** When its program is not installed, nothing is started and nothing is said. When it exits before it answered `initialize` (a rustup stub without its component, for example), it gets one row in its Output channel and is left off: no restart, no error and no chip in the status bar. (Changed 2026-11-20, lang-10 below: it now gets a `not installed` or `couldn't start` chip.)
   - It needs no confirmation, because it ships with AtomaCode.
   - `.lua` and `.luau` stay with luau-lsp (ADR 0012).
   - **Changed 2026-11-15 (owner): a missing known server is said, and its install is offered.**
     - **Why:** the owner asked for tooltips that explain functions. They exist (ADR 0012), from the language server, and the owner had none for Python. Nothing in the window said so.
     - **The chip:** for the file on screen, a status-bar chip reads `{name} not installed`.
     - **The offer:** a click opens a sheet with the server's install command, from this list's new `install` entry. **Run in terminal** types it into a terminal tab. AtomaCode itself still downloads nothing: the user's own package manager does, on the user's click, with the command in view.
     - The command's first word (`npm`, `cargo`, `go`, `rustup`) must be on `PATH`; otherwise the sheet says which tool is missing. A server with no one-line install (clangd, zls, marksman) has an `installHelp` sentence with where to get it.
     - While the install runs, AtomaCode looks for the missing programs every 3 seconds, for up to 20 minutes, and starts a server when its program has arrived.
     - **Only this list's `install` entries are used.** An installed extension's are ignored: a command suggested by a download is not offered to run.
     - A server that exits before it answers `initialize` is still left off quietly. (Changed 2026-11-20, lang-10 below.)
     - **Verified** [V, 2026-11-15]: `pyright` 1.1.414 from npm, started through this list's entry on Windows (npm's `.cmd` shim), gives hover, completion and diagnostics to AtomaCode's client (the ignored test `real_pyright_hovers_completes_and_reports`). The npm packages' program names were read with `npm view <package> bin`. The `rustup`, `go` and `cargo` commands are from those tools' documentation and were not run [U].
   - **Amended 2026-11-16 (user study item lang-03): labels, a pinned TypeScript, and a server that can't start says why.**
     - **Why:** npm's `latest` typescript is 7.0.2, which has no `lib/tsserver.js` [V, measured 2026-11-16], so `npm install -g typescript-language-server typescript` installed a server that can't start: typescript-language-server 6.1.0 answers `initialize` with `Could not find a valid TypeScript installation. ... Exiting.` and keeps running [V, measured]. AtomaCode put that in the server's Output channel only, and the status bar said `typescript not installed` on a plain `.js` file.
     - **The install line** is `npm install -g typescript-language-server typescript@6`.
     - **Each entry has a `label`** for people (`JavaScript and TypeScript`, `Python (pyright)`...). `Program::label` carries it (its name when absent), and so `ServerSpec::label`: the chips, the install sheet and the Output channel use it. `name` stays the `[lsp.<name>]` key.
     - **"A known server never complains" is narrowed.** One that exits before `initialize` having written on stderr now shows its last stderr line in the status bar as well as its channel; still no chip and no restart. One that exits with nothing on stderr, or isn't installed, stays quiet. Any server that answers `initialize` with an error says so in the status bar and is stopped (before, the process was left running). A fix known for the server's reason is put first; the only one is typescript's, `TypeScript 7 has no tsserver yet: run npm install -g typescript@6`. A long status is cut with `…` where the status bar's right side starts (design §4.2), so a reason no longer runs under Ln/Col.
     - **Verified** [V, 2026-11-16]: typescript-language-server 6.1.0 with typescript 6.0.3, installed with `npm install --prefix <scratch>`, through this list's entry: hover, completion, a diagnostic, go to definition and a rename across two files (the ignored test `real_typescript_language_server_hovers_completes_reports_and_renames`); beside typescript 7.0.2 it is refused with the fix in the status (`real_typescript_7_is_refused_with_the_fix`).
     - **Amended again 2026-11-16 (review of lang-03): the fix first, and kept on the chip.** With a known fix the status is the fix alone, its command first: `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).` The label and `See Output` before and after it pushed the command toward the cut on a narrower window, and the chip already names the server. typescript-language-server words "no TypeScript at all" and "a TypeScript 7" the same, so the fix names both; when it says the workspace's TypeScript `provides no tsserver`, the fix says `TypeScript 7 has no tsserver yet`. A stopped server keeps why it stopped (the fix, else its words, or its last stderr line after three crashes) and its chip's tooltip shows it until it is restarted, since the error status lasts 4 seconds. Seen at the default window size: the whole status fits, beside the chip `JavaScript and TypeScript stopped` [V, screenshot, 2026-11-16].
     - **Amended 2026-11-20 (user study item lang-28): a missing tool in plain words, and Look again.**
       - **Why:** a beginner with no Node.js read `npm is not on your PATH. Install it first, then start Atoma Code again.`, which names neither Node.js nor where to get it; and the restart was needed because programs were looked up on the `PATH` AtomaCode started with.
       - **Now:** the sheet says what the tool comes with and where to get it, with a button that opens that page and **Look again**: npm `{server} runs on Node.js. Install Node.js (the LTS version) from https://nodejs.org, then click Look again.`; rustup and cargo point to https://rustup.rs, go to https://go.dev/dl, dotnet (for a C# server to come) to https://dotnet.microsoft.com/download; any other tool `{tool} is not on your PATH. Install it, then click Look again.` A server with no one-line install keeps its `installHelp` sentence, now ending `then click Look again`, with a button for the page it names. **Look again** reads `PATH` again (ADR 0009, amended 2026-11-20) and looks for the server: found, it starts and the sheet closes; the tool found, the sheet offers **Run in terminal**; else the status says what is still missing.
       - **pyright without Node.js:** the sheet also gives `python -m pip install "pyright[nodejs]"`. PyPI's `pyright` wrapper installs a `pyright-langserver` command and runs pyright on a Node.js it fetches; its README recommends the `nodejs` extra [from docs: RobertCraigie/pyright-python, README and setup.py]. It is a button (**Install with pip**, run in a terminal like the npm line) only when a Python is found that is not the Store's stand-in (`tasks::python_found`, the same choice as F5's); the sheet says pip puts the program in Python's Scripts folder, which must be on `PATH`. Not run here.
       - **Amended again 2026-11-20 (review of lang-28): Install with pip watches Python's Scripts folders.** The Python chosen is often one whose Scripts folder is not on `PATH`: `py` alone is found when python.org's installer ran without "Add python.exe to PATH", which leaves its Scripts folder off too, and pip falls back to a user install whose Scripts folder is never on `PATH`. So the button also asks that Python, on a thread, for `sysconfig`'s `scripts` path of its own scheme and of the user scheme (`<python> -I -X utf8 -c ...`, `tasks::python_scripts`; this machine's Python 3.15 through `py` and `python` gave `...\Python315\Scripts` and `%APPDATA%\Python\Python315\Scripts` [run by hand]). While the install is watched, the first of those folders that holds the server goes on AtomaCode's `PATH` (`proc::add_to_path`), and the status says to add it to the user's `PATH` for the next start. After 20 minutes without it, the status names the folders looked in. The words are worked out when the sheet opens and after each look, not each frame.
     - **Amended 2026-11-20 (user study item lang-10): a server that exits before `initialize` is no longer left off in silence.**
       - **Why:** rustup installs a `rust-analyzer` proxy on `PATH` without the component. It is found, starts, writes `error: Unknown binary 'rust-analyzer.exe' in official toolchain 'stable-x86_64-pc-windows-msvc'.` and exits with code 1 [V, rustup 1.29.3, run here 2026-11-20]. Rust then had no language server, no chip and no install offer: `rustup component add rust-analyzer` was never shown (senior-1).
       - **Now:** such a server is still left off with no restart, and why is kept. When its stderr has rustup's words (`Unknown binary`, `is not installed for the toolchain`, `rustup component add`), it counts as not installed: the status bar's `{label} server not installed` chip and the install sheet, with this list's `install` line, as for a program not on `PATH`. Otherwise its file gets a `{label} couldn't start` chip that opens its Output channel, where its last 10 stderr lines are kept at warn (design §4.28). The older rustup words, `'{program}' is not installed for the toolchain '{toolchain}'.` and `To install, run \`rustup component add [--toolchain {toolchain}] {component}\``, are from rustup's test suite (`tests/suite/cli_misc.rs`, quoted in rust-lang/rustup issue 4401) and were not run here [U].
       - **Tried again:** every look (Look again, the 3-second install watch, the window getting the focus back) starts such a server again; a try that fails the same way adds only an info row. When it answers `initialize` its chip goes; one that was not installed is said as installed (`{label} is installed: starting it.`), the install watch stops and its sheet closes. The watch does not wait for the terminal's exit code: the terminal tab is a shell that keeps running.
       - A server turned off with `enabled = false` is not in the list of servers, so it gets neither chip.
   - Without it, the language-server entry would have no provider until someone publishes an AtomaCode extension.

5. **Extensions come from Open VSX, or from a `.vsix` file.**
   - **The Extensions view** (side bar, Ctrl+Shift+X) lists what is installed, and searches Open VSX.
     - Search: `GET /api/-/search`; details: `GET /api/{namespace}/{name}`; the file: `files.download`, or `downloads[<platform>]` for a platform build.
     - Requests go through the system's `curl` with `-L` (ADR 0012 decision 9), off the UI thread, at most one every 400 ms. Open VSX allows under 3 a second [V, research 0010 §3.1].
     - `curl` sends its own default `User-Agent`: AtomaCode does not name itself or the user.
     - **The universal build is installed when there is one,** then this platform's. A platform build differs by the programs inside it, which AtomaCode does not run.
   - **`Install from VSIX…`** takes a local file.
   - **The Microsoft Marketplace is never contacted:** its terms forbid it [V].
   - **Open VSX's free tier** is for individuals and open-source projects, and "not intended for commercial offerings" [V]. The owner chose it knowing this. If AtomaCode is ever sold, its terms need a second look.
   - **Where they go:** `extensions/<publisher>.<name>-<version>/` in the state folder, holding the contents of the zip's `extension/` folder. One version per extension. Uninstall deletes the folder.
   - **Unpacking** is AtomaCode's own zip reader over `flate2`, which is already in the build. It is a trust boundary:
     - only entries under `extension/` are written;
     - an entry with `..`, an absolute path, a drive letter or a `:` in its name fails the install;
     - at most 20,000 entries and 512 MB unpacked;
     - the files go to a temporary folder first, which is renamed into place only when everything was written.
   - **Not checked:** Open VSX's `.sigzip` signature and `.sha256` file. TLS protects the download; a cut-off file fails as a broken zip.

6. **The language registry.** Installed extensions and the built-in Luau support together answer, for a file: its language id, its grammar, its comment tokens and its brackets.
   - A file's language comes from its whole name, then from its longest known ending (`.d.ts` before `.ts`). With two claims, the extension whose folder name sorts first wins.
   - **`.luau` and `.lua` stay with AtomaCode's own Luau lexer** (ADR 0006), whatever is installed.
   - A file with no language is drawn plain, from M14b on. Until extensions can be installed from the app, it keeps today's Luau colouring.
   - Comment tokens: `[lsp.<name>] comment` first, then the extension's language configuration, then the built-in table. Block comments too, and no `--` for unknown files: see the amendment of 2026-11-16.

7. **Highlighting engine: `irosashi` 0.3.1** (owner, after spike S4).
   - Pinned to the exact version, with default features off: no bundled grammars or themes.
   - It brings `ferroni` 2.8, a pure-Rust Oniguruma. No C code is built. These are the only two crates new to the lock file [V].
   - **Measured** [V, research 0010 §8]: its tokens equal VS Code's on 100% of 165,095 lines in 16 languages; about 50,000 lines a second; 100,000 lines of Rust in 1.4 s; 4.5 MB of line states for those lines.
   - **All engine calls sit in one module, `grammar.rs`.** The crate is young (first published in 2026, one author). If it is abandoned, `ferriki-textmate` fits the same seam: the spike drove both through one trait.
   - **In the code view:**
     - a line's tokens come from the grammar and the state of the line before, as with the Luau lexer;
     - the state of each line is cached, and an edit re-tokenizes until the state repeats;
     - tokenizing stays inside the per-frame budget (`LEX_BUDGET`), and lines not reached yet are drawn plain;
     - lines over 20,000 bytes are drawn plain, as VS Code does.
   - **Colours come from theme matching.** AtomaCode's Paper and Ink syntax colours (§3.6) are written as a built-in theme in VS Code's format, and the engine matches a token's scopes against it as VS Code would. An extension's colour theme replaces that theme (decision 8).
   - **Not supported:** grammars in plist format (3 of 66 grammar files in research 0010's sample).

8. **Colour themes.** A theme from an installed extension (`contributes.themes`) recolours the code view. The rest of AtomaCode keeps its own design (ADR 0015).
   - **Choosing one:** the Extensions view lists each theme under its extension with **Use**; the one in use reads `IN USE`. **Use AtomaCode's colours** at the top goes back. The choice is kept in `colour-theme.toml` in the config folder, by extension id and label. It is not a settings key. (When this was decided AtomaCode never wrote the user's settings file. Since ADR 0023 the Settings window does, and its Appearance page lists the themes too; the choice still lives in `colour-theme.toml`.)
   - **What it sets** (`theme::Code`, read only by the code view):
     - the sheet's background, foreground, current line, selection and line numbers, from `editor.background`, `editor.foreground`, `editor.lineHighlightBackground`, `editor.selectionBackground` and `editorLineNumber.foreground`. A colour with alpha is laid on the background;
     - a grammar's tokens: each takes the theme's own colour and italics, matched by the engine as VS Code matches them;
     - AtomaCode's own classes (Luau, and the language server's semantic colours): each takes the theme's colour for a scope that stands for it, `keyword.control` for keywords and so on.
   - **The file:** a theme may hold comments and trailing commas, and may `include` another file of its extension, up to 8 deep. An older theme's rule without a scope gives the default colours.
   - **It applies at once to the code.** AtomaCode's own light or dark look is chosen at start (ADR 0015), so with a theme of the other kind the rest of the window follows at the next start, and the status bar says so. At start, a theme in use decides that look, before the `theme` setting.
   - **Not supported:** colours in a `.tmTheme` file; bold and underline; `semanticTokenColors`; every other UI colour of a theme.

9. **Snippets** from extensions (`contributes.snippets`) appear in the completion list for their language.
   - A snippet file is for a language id. Its snippets reach the simple file endings that the installed extensions give that language. `lua` and `luau` share theirs.
   - With a language server they join its answer, after its items of the same score. Without one they are the whole list: typing the first letter of a word, or Ctrl+Space, opens it.
   - They insert as LSP snippets do (ADR 0012 decision 7): each placeholder becomes its text, and the caret goes to `$0`. The lines after the first take the indentation of the line the snippet lands on.

10. **Problem matchers and tasks.**
    - **Matchers** (`contributes.problemMatchers`): a task names one as `problem_matcher = "$name"` in `tasks.toml`.
      - Supported: one pattern, given in place or by the name of one of the extension's `problemPatterns`, with `file`, `message` and either `line` (and `column`) or one `location` group holding `line` or `line,column`.
      - Its regular expression is JavaScript's and must also be one the `regex` crate takes. A matcher that can't be used is reported and left out.
      - `tasks.toml`'s own matcher table gained the optional `location` key for this.
    - **Tasks** (`atomacode.tasks`): an entry is a task as in `tasks.toml` (ADR 0018), with an optional `when`: a file or folder that must be in the open folder's root, such as `Cargo.toml`.
      - They follow the folder's own tasks in **Run task**. A task whose name the folder already uses is left out.
      - A task runs a command, so it counts as a program (decision 3): it is listed in the Extensions view and runs only once allowed. The folder must also be trusted, as for its own tasks (ADR 0007).

11. **Four extensions are built in: JSON, Markdown, YAML and TOML** (owner, 2026-11-14).
    - Every project has these files, and AtomaCode's own settings are TOML. Since decision 6 they would be plain without an install.
    - They are compiled into the program (`ext.rs`, `BUILTIN`), so the installers need no new files. They add about 100 KB.
    - Each manifest is AtomaCode's own (`atomacode.json` and so on). The grammars and language configurations are third-party files, unchanged:
      - JSON, Markdown and YAML from VS Code's extensions 1.95.3: MIT, Microsoft. The Markdown grammar builds on markdown.tmbundle (the TextMate bundle licence); the YAML grammar is converted from yaml.tmbundle (MIT, FichteFoll) [V, `cgmanifest.json` of each extension in microsoft/vscode at tag 1.95.3].
      - TOML from Even Better TOML 0.21.2: MIT, Ferenc Tamás [V, the `LICENSE.md` in its `.vsix`].
    - Their notices ship in `third-party/grammars.txt`. `ide/atomacode/builtin/README.md` records where each file comes from and how to update it.
    - They are listed in the Extensions view as `Built into AtomaCode.` and can't be uninstalled. An installed extension for the same language wins over them.
    - **Eleven languages added (owner, 2026-11-15):** Python, JavaScript, TypeScript, Rust, Go, C and C++, C#, Java, HTML, CSS and shell scripts.
      - **Why:** the owner opened a Python file and saw no colours. The Python extension they had installed (`ms-python.python`) is code and holds no Python grammar; VS Code's colours come from its built-in `vscode.python`. Asked how common languages should get their colours, the owner chose to bundle the main ones over a one-click install.
      - **What:** the grammars and language configurations of VS Code's own language extensions 1.95.3, unchanged, taken from their archives on open-vsx.org. The JavaScript extension's grammar for regular expressions is in the plist format (decision 7) and is left out.
      - **Licences** [V, 2026-11-15]: each extension's `cgmanifest.json` in microsoft/vscode at tag 1.95.3 names where its grammar comes from and under which licence. All are MIT or the TextMate bundle licence. Where the manifest gave no copyright line, the licence file was fetched from the grammar's repository at the named commit. `builtin/README.md` lists each one; the notices ship in `third-party/grammars.txt`.
      - **Size:** about 3.0 MB of text in the program, of which C and C++ are 1.8 MB.
      - **Inside one extension, the last grammar that names a language is that language's grammar,** as in VS Code. Its C++ extension names `cpp` twice: a grammar for macros, then the language's own. Before, the first one won, so C++ files would have had the wrong grammar. Across extensions the first one still wins (decision 6).

12. **AtomaCode's own notes on keywords** (owner, 2026-11-15).
    - **Why:** a language server explains names, and says nothing on `async`, `def` or `await` [V: measured with pyright]. The owner wanted those explained too.
    - **What:** `keywords.rs` holds one or two sentences per keyword for Luau, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java and shell: 459 notes. They are AtomaCode's own text.
    - **When:** a hover shows the note when the file has no language server, or when the server has nothing on that word. A server's answer always comes first.
    - **The language** is the file's ending. TypeScript adds to JavaScript's notes, and C++ to C's.
    - **Not in a string or a comment:** the code view's token class at the word decides (`CodeView::tok_at`).
    - HTML and CSS have no keywords in this sense and have no notes.

13. **An extension has a page of its own** (owner, 2026-11-15: "give a full preview of what each extension gives, images, documentations etc"). The layout is the builder's and waits for the owner's review [choice].
    - **Where:** a click on an extension's name in the Extensions view shows its page in the place of the code, as VS Code does. The page closes with its ×, with Esc, and when a file is opened. It is shown with or without an open folder.
    - **What is on it:** the icon, the name, the id and version, the description, a line of facts (downloads, rating, the day it was published, the licence), Install, Update or Uninstall, links to its repository, home page and issues, and three tabs:
      - **Details:** its README, as Markdown, with its pictures;
      - **What it gives:** what AtomaCode uses from it (languages with their file endings, the languages its grammars colour, colour themes, snippets, language servers, formatters, tasks, problem matchers), then, under `FOR VS CODE ONLY`, what it holds that only VS Code would run, counted: its program code, commands, settings, keyboard shortcuts, menu entries, views, debuggers, icon themes, task types, custom editors, notebook types and walkthroughs. This is the consequence below ("the Extensions view must say so clearly") done in full. An installed extension's themes and programs have their `Use` and `Allow` here too;
      - **Changelog:** its `CHANGELOG.md`.
    - **An installed extension's page is read from its folder:** `package.json` (and `package.nls.json` for its `%key%` texts), `README.md` and `CHANGELOG.md` in any case, each up to 1 MB, and the picture its `icon` names. A built-in extension's manifest is read from the program; it has no README and opens on What it gives.
    - **A search result's page comes from Open VSX** [V: the field names were read from two real answers on 2026-11-15, `vscode.theme-monokai` and `rust-lang.rust-analyzer`]: `GET /api/{namespace}/{name}` gives `license`, `timestamp`, `averageRating`, `reviewCount`, `downloadCount`, `repository`, `homepage`, `bugs`, and under `files` the addresses of `readme`, `changelog`, `manifest` and `icon`. The README, the changelog and the manifest are then fetched, each up to 1 MB. That is up to four requests for a page, 400 ms apart as before.
      - What the manifest gives is read with the same function as an installed one's (`ext::gives`), from its JSON as written.
    - **Icons in the lists:** each row of the Extensions view has its extension's icon, 32px: from its folder when installed, from the search result's `files.icon` otherwise. An icon is asked for when its row comes into view.
    - **Pictures are loaded off the UI thread, and are a trust boundary** (`openvsx.rs`):
      - **From where:** a file inside the extension's own folder (a path that leaves it is refused, as for every manifest path), or an `https` address. Plain `http` and every other kind of address is not fetched.
      - **How:** through the system's `curl`, as every request here (decision 5), https only, redirects too, on a thread of its own, so a slow picture never holds up a search. Requests to open-vsx.org from either thread share one 400 ms gap.
      - **Limits:** 8 MB a file. A picture that claims more than 6,000 pixels a side is refused before its pixels are made. One larger than 1,200 × 2,400 is made smaller. At most 128 pictures and 192 MB of them are kept; past that all are let go and those on screen load again.
      - **Formats: PNG, JPEG, GIF, WebP and SVG,** told by the file's bytes, never by its name. The `image` crate decodes the first four (in the build through eframe; `jpeg`, `gif` and `webp` add their decoders). A GIF or a WebP that moves is shown moving: at most 300 frames and 64 MB of them, a delay under 20 ms read as 100 ms, and a new frame asked for only while the picture is drawn. An SVG is drawn by `resvg` at its own size, made smaller to fit, with its text set in AtomaCode's bundled fonts (no system font is read). An SVG's `<image href>` to a path is never followed, so a picture from the web can't read a file of this machine; an image inside it as a `data:` address is drawn.
      - **GIF, WebP and SVG were added on the owner's word (2026-11-15).** They brought 20 crates new to the lock file, all MIT or Apache-2.0 [V: `installer/third-party/rust-crates.txt`]: `gif`, `color_quant`, `image-webp`; `resvg`, `usvg`, `svgtypes`, `simplecss`, `data-url`, `float-cmp`, `imagesize`, `pico-args`, `rgb`, `xmlwriter`; for an SVG's text `fontdb`, `rustybuzz`, `core_maths`, `unicode-bidi`, `unicode-bidi-mirroring`, `unicode-ccc`, `unicode-vo`. `tiny-skia`, `roxmltree`, `kurbo` and `ttf-parser` were in the build already. Badges are still left out, by their service's address, so a README's row of them doesn't become a column.
    - **This is a new kind of network request.** Until now AtomaCode asked only open-vsx.org, and GitHub for luau-lsp's definitions. A README's pictures are on hosts the extension's author chose (most often GitHub's), and showing a page asks those hosts, as a browser showing the same page on open-vsx.org would. Nothing is asked until a page's README is on screen, and only for the pictures in view. `curl` sends its own `User-Agent` and no cookie.
    - **Markdown gained a rich view** (`markdown.rs`, `Markdown::rich`) for a document the user chose to read: pictures, links that open in the browser (web addresses only; the address shows on hover), and HTML read for its text, its `<img>` and its line ends, with every other tag dropped. Nothing in a README is run. Agent messages and hovers stay plain: nothing in them is fetched or opened.
      - **Not in this step:** a picture cache on disk; the README of a version other than the newest; the reviews; a page's settings and commands listed by name; an installed extension's rating and downloads (its page asks the registry nothing).

## Amendment 2026-11-16: comment syntax, block comments included

**Why.** A user study found Ctrl+/ writing Luau's `-- ` into HTML, CSS, Makefiles, `.S`, `.asm`, `.ld` and every unknown file type, which broke them. The built-in table ended in `--`, and only `comments.lineComment` was read, while HTML, CSS and Markdown have block comments only.

**Decision.** Decision 6's comment tokens become a comment syntax: an optional line token and an optional block pair.
- **Where it comes from:** an extension's language configuration, `comments.lineComment` and `comments.blockComment` both; else AtomaCode's built-in table, which matches whole file names (`Makefile`, `Dockerfile`, `CMakeLists.txt`, `.gitignore`, `.env`) as well as endings, and tells `.S` (`//`, it goes through the C preprocessor) from `.s` (`#`, GNU as). `[lsp.<name>] comment` still sets the line token over both.
- **A file type in neither has no syntax.** Ctrl+/ then changes nothing and the status bar says AtomaCode doesn't know how the file comments. `--` is used only where it is the language's (Luau, Lua, SQL, Haskell, Elm, Ada).
- **Ctrl+/** takes the line token when there is one, else wraps each line in the block pair (§4.29). **Shift+Alt+A** (`toggle_block_comment`) wraps or unwraps the exact selection. Text that already holds the closer is refused: block comments don't nest.
- **Not done:** an embedded language (CSS in HTML's `<style>`) gets the outer language's syntax, as the code view keeps token classes, not grammar scopes.
- **Follow-up, 2026-11-16 (review):** text that holds the opener is refused as well as text that holds the closer, since a line such as `/* start` usually begins a comment that ends further on. Text with another marker between its own (`/* a */ b /* c */`) is not one comment to unwrap, so it is refused too. Before, both were changed and the file broke.

## Build order

- **M14a, grammar highlighting:** the extension model (reading installed folders), the language registry, `grammar.rs`, the code view on either lexer, comment tokens from extensions. Extensions are installed by hand in this step.
- **M14b, install and manage:** the zip reader, `Install from VSIX…`, the Extensions view, Open VSX search and install, uninstall.
- **M14c, language servers and formatters:** the `atomacode` entries, the built-in server list, the confirmation, LSP language ids.
- **M14d, snippets and problem matchers.**
- **M14e, colour themes.**

Each step ends with tests, the benchmark where the code view changes, a STATUS entry and installers.

## Verification

- **Engine:** a test grammar exercises a multi-line rule, state caching and re-tokenizing after an edit. The code-view benchmark runs at 100,000 lines with a real grammar; the keystroke gate stays under 8 ms median.
- **Luau:** the existing Luau tests and benchmarks must not change.
- **Install:** tests with zips built in the test: a good one, `..` paths, an absolute path, too many entries, too large, a cut-off file. Each bad one leaves no folder behind.
- **Registry:** tests against recorded Open VSX answers. No test contacts the network.
- **By hand:** install `vscode.rust` and a third-party extension that has code, open files of their languages, uninstall.

## Consequences

- Other languages get real highlighting. Today only Luau does.
- Two crates join the build: `irosashi` and `ferroni`. `flate2` becomes a direct dependency.
- AtomaCode depends on a young crate for a visible feature. The seam in decision 7 limits the cost of replacing it.
- Thousands of existing extensions install, but only their data works. The Extensions view must say so clearly, or users will expect VS Code's behaviour.
- The `atomacode` manifest entries become a format others write against. Changing them later breaks their extensions.
- AtomaCode starts to make network requests the user did not type as a command: Open VSX search, as the user types in the Extensions view. Nothing is fetched until that view is used.
- Since decision 13, showing an extension's page also asks the hosts of the pictures in its README.

## Out of scope

- Running extension code in any form: JavaScript, WebAssembly, native.
- Extension commands, views, webviews, menus, keybindings, settings and icon themes.
- Debug adapters (ADR 0018).
- Updating extensions automatically; extension packs and dependencies; turning an extension off without uninstalling it; a different set per folder.
- Signature checks.
- tree-sitter grammars.

## Alternatives considered

- **An own format only** (`extension.toml`, as Zed and Helix). No existing extension would install, and every language pack would have to be written for AtomaCode.
- **Hosting real VS Code extensions.** Many months and permanent upkeep, with unsandboxed third-party code in the editor. Onivim 2 tried it and stopped [V, research 0010 §4].
- **WebAssembly extensions** (Zed's model). `wasmtime` adds about 94 crates [V]; no existing extension targets it.
- **`ferriki-textmate`.** As exact and about twice as fast, but it adds about 12 crates, among them C code (`zstd`), and it is limited to one thread.
- **An own interpreter on `fancy-regex`.** Ruled out by measurement: two real grammar patterns take more than 512 MB to compile, and one took 10.5 GB [V].
- **syntect.** Mature, but it reads Sublime syntaxes, not VS Code's grammars.
- **Language servers' semantic tokens only.** No new crate, but a language without a running server would stay plain.
- **The `zip` crate.** The reader AtomaCode needs is small, and `flate2` is already built.
