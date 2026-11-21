# Known issues

Each entry gives the issue, where it is in the code, and when it would be worth fixing.

## AtomaCode code view (ADR 0006)

- **Screen readers see only the code view's rows on screen** (M13). Its AccessKit node holds them as text runs with the primary selection. Reading past them needs scrolling, and extra carets aren't reported.
  - Not yet checked with Narrator or NVDA: that is the owner's accessibility checklist.
- **Some painted widgets have no accessible name yet.** Pills, chips, tabs, tree rows, the segmented switch and every text field have one (M13). Output rows, terminal tabs and the agent window's cards don't; its Tasks rows and changed-file rows do (ADR 0022).
- **Editing limits (M7a, M7b, §4.29):**
  - Bracket matching tells code from strings and comments by the code view's colours (M16a). With a colour theme from an extension the tokens carry no class, so there every bracket counts as code, as before. A line not coloured yet counts as code too.
  - A dedented `end` stays out if you keep typing it into another word, such as `ending`.
  - The editing keys are widget keys: `keymap.toml` can't rebind them.
  - **Indentation by language (M16a) knows three cases:** Luau's keywords, Python's `:`, and brackets for every other file. A language's own rules (`onEnterRules` and `indentationRules` in its language configuration) are not read. A bracket or a colon that ends a comment opens a block too (`editing.rs`, `shortcut:`).
  - A new file with no indentation yet gets a tab in every language, YAML included, where a tab is not allowed. Indent one line with spaces and the file follows.
  - Ctrl+Alt+Up / Down place carets by char column, so tabs and wide chars put them off visually (`editing.rs`, `shortcut:`). Shift+Alt drag uses x and is exact.
  - Ctrl+D matches the primary's text anywhere, not whole words only.
  - **Comments (2026-11-16, §4.29):**
    - CSS in HTML's `<style>` and JavaScript in `<script>` get `<!-- -->` from Ctrl+/ and Shift+Alt+A, not `/* */` or `//`. The code view keeps each token's class, not its grammar scopes, so it can't tell (`editor.rs`, `apply_language`). Worth fixing if users edit inline styles and scripts often.
    - Without an extension, the comment syntax comes from a fixed table of names and endings (`editor.rs`, `builtin_comments`). Names it doesn't list, such as `Dockerfile.dev` or `.env.local`, have none.
    - A refused Ctrl+/ or Shift+Alt+A in the agent window's Code column changes nothing, but its reason is not shown: only the editor's status bar shows it.
    - A block comment inside the selection is not recognised as one when it isn't the whole selection: Shift+Alt+A over `a /* b */ c`, or over two comments such as `/* a */ b /* c */`, is refused, as the text holds `*/`.
    - Any opener or closer in the text is refused, even one in a string, such as CSS's `url("/*")`. And Ctrl+/ can't comment out a line that holds part of a comment over several lines (`/* start`, `   a */`): it is refused, so the comment itself has to be edited by hand (`editing.rs`, `nested`).
  - The IME's composing text is drawn over the code after the caret instead of pushing it aside.
- **There is no bidi support.**
- **Lexing large files** [measured, M7c]:
  - A first jump deep into a large file shows plain text for a few frames while lexing catches up (4 ms per frame). 27 frames reach line 60,000 of the 100k-line benchmark file.
  - An edit that adds or removes lines (Enter, line commands) shifts the lines below it, which then lex again down to the viewport, at 4 ms per frame.
- **Folding limits (M7c):**
  - Folds come back after a restart (M16a), except in a tab that was edited from outside the code view (an agent's write, Replace all) and not shown again before AtomaCode closed.
  - With the server's folding ranges in use, indentation is not used, even where the server offers no range.
  - Every edit maps every closed fold and rebuilds the row map: with 7,693 folds in 100k lines that costs about 2.5 ms per keystroke [measured].
- **The status bar works out the indentation each frame** from the first 2,000 lines (`app.rs`).
- **The horizontal scroll width** is the widest visible line after each edit. A longer line off screen widens it again when it shows.
- **Very long lines (ADR 0006, amended 2026-11-16; user study item B3):** a line over 10,000 chars is laid out only where it shows (`code_view.rs`, `LONG_LINE`, `Long`). Fixed 2026-11-16: before, a 4 MB one-line file crashed AtomaCode (exit 101, the vertex buffer over wgpu's 256 MiB limit) after taking about 2.5 GB, also on every start while its tab was in the session [measured by two testers].
  - **Every char takes one cell, the advance of `0`** (`in_cells`, fixed 2026-11-16: before, a tab or a wide char drew at its own width, which could put the line's end out of scroll reach, hide the caret, or cut wrapped rows off under the minimap). So on such a line a tab is one space wide, CJK text and emoji are drawn shrunk to one cell (about half their width), a char narrower than the advance leaves a gap after it, and a combining mark is drawn on its base and leaves an empty cell after it. A mark at the very start of the slice, a wrapped row or a coloured span is drawn as a space. A char made of several code points (a flag, a family emoji) takes a cell per code point. Where a glyph is shaped wider than `glyph_width` says, it overlaps the next cell, and the line's scroll width grows to take its end in. Worth changing if users read long CJK lines: give wide chars two cells.
  - **Wrapped, it breaks every N chars** (as many advances as fit), not between words: prose over 10,000 chars on one line wraps mid-word.
  - **Colours:** over 20,000 bytes a line is plain under every lexer (Luau's too), and no line over 10,000 chars gets semantic colours. The lexer state carries over such a line, so a Luau long string or comment that opens on it is not seen.
  - **Typing on it costs time in proportion to its length:** a keystroke frame is 1.0 ms at 1 MB and 3.5 ms at 10 MB, against 0.2 ms on short lines, and with tabs, CJK and emoji in it 2.8 ms and 5.4 ms [measured, headless, STATUS 2026-11-16]; the extra is likely the slice's second layout into cells [hypothesis]. Not profiled; likely typing's copy of the line's text before the caret (`editing::type_char`) [hypothesis].
  - **Left, Right, Backspace and Delete look only 128 chars either side of the caret for graphemes** (`in_line`, `shortcut:`), so a grapheme of more chars than that is stepped in parts.
  - **The minimap shows only its first chars,** as many as fit, and screen readers get only its slice on screen.
  - **Opening a session restores the caret but not the sideways scroll,** so a tab on such a line comes back showing the line's start; any caret move scrolls to it. As for any line.
- **Sourcemaps nest at most 256 instances deep** (`rustudio.rs`, `MAX_DEPTH`). A deeper one shows the Sourcemap error state.
- **Clicking a file in the Files tree keeps keyboard focus in the tree.** Press Esc or click the code to type (§7 does not say which should happen).
- **Go back and Go forward (2026-11-19, §4.28, user study item edit-02) are limited:**
  - **Not recorded:** F3 and the find bar's matches, scrolling (the wheel, the scroll bar, the minimap), anything in the agent window's Code column (its jumps open the file in the editor too, and leave no place there), the agent's Follow, and the debugger's stops. A place is left only by the moves §4.28 lists. The record hook other features call is `Editors::nav_mark`.
  - **A place follows edits through the document's journal,** which holds the last 1,024 changes (16 MB): past that, and after a restart or once its tab closed, a place is the line and column it had then, clamped, so text added above it since moves it off its line.
  - **Alt+Left and Alt+Right are taken everywhere in the window,** like the other app shortcuts: in a text field and in the terminal too, where a shell's own Alt+Left (word back) doesn't reach it. Rebinding `navigate_back` in `keymap.toml` frees the key.
  - **The macOS keys (Ctrl+- and Ctrl+Shift+-) were not tried:** there is no Mac here.
  - The places are per window and per folder: another window on the same folder keeps its own, and the folder's session keeps the window's that owns it.
- **Find (§4.21) is limited:**
  - Each query or text change rescans the whole file, line by line, so there is no incremental search yet.
  - Replace all replaces at most the first 10,000 matches (`find.rs`, `MAX_MATCHES`).
  - A match never spans a line break, in regex mode too. That is by design (§4.21), but a pattern like `a\nb` finds nothing.

## AtomaCode extensions (ADR 0020, M14)

- **Searching Open VSX (`openvsx.rs`):**
  - It needs `curl` on `PATH`, as the Roblox definitions download does. Without it the view says so.
  - Only the first 30 results of a search are shown; there is no next page. Narrow the query instead.
  - Typing in the search field sends the query to open-vsx.org after half a second. Nothing is sent before the field is used.
  - Results are not filtered to extensions AtomaCode can use. Most extensions on Open VSX are code, which AtomaCode doesn't run; such an extension installs and gives only its data.
- **An extension's code never runs** (by design, ADR 0020). Its commands, views and its own language client do nothing. Its languages, grammars, snippets, colour themes and problem matchers are used, and AtomaCode's own entries for language servers, formatters and tasks.
- **Language servers and formatters from extensions (ADR 0020 decisions 3 and 4):**
  - Two known servers were run for real: pyright 1.1.414, for hover, completion and diagnostics (2026-11-15), and typescript-language-server 6.1.0 with TypeScript 6.0.3, for hover, completion, a diagnostic, go to definition and a rename across two files (2026-11-16). The other 11 were not: none is installed on the development machine.
  - **TypeScript 7 has no `tsserver.js`,** which typescript-language-server needs [measured 2026-11-16: typescript 7.0.2 is npm's `latest`]. The install line pins `typescript@6`. Beside a TypeScript 7, the server refuses to start and the status bar says `Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet).` [seen, 2026-11-16]; the same fix shows when no TypeScript is installed at all, since typescript-language-server words both cases the same. With a project's own TypeScript 7 in `node_modules` and a TypeScript 6 beside the server, it uses the 6 and warns [measured].
    - The fix names npm. With a pnpm or yarn global install, put `typescript@6` beside the server with that tool instead [not tested].
    - The fix is keyed on typescript-language-server's English words (`valid TypeScript installation`); a future version that words it differently gets the plain message without the fix.
  - **A server's reason not to start shows in the status bar for 4 seconds,** like any error; then its Output channel keeps it, and so does the stopped chip's tooltip for a server that refused `initialize` or crashed three times. A known server that exited before `initialize` has a `{label} couldn't start` chip (since 2026-11-20) whose tooltip keeps its last stderr line, for the file on screen only. A long reason is cut with `…` where the status bar's right side starts (hover shows the whole). With a known fix the status gives only the fix, its command first: at the default window size (1440 points wide, 1800 pixels at 125% scaling) the whole TypeScript one fits [seen in a screenshot, 2026-11-16]. Before 2026-11-16 a long status ran under Ln/Col and the encoding.
  - **When a server's output ends, AtomaCode waits up to 200 ms for its last stderr lines,** on the window's thread, so the reason is not lost. The wait ends at once when the server's stderr closes. It lasts the whole 200 ms when a program the server started keeps that stderr open, and when the output "ends" because the server sent a malformed or over-limit message while it keeps running with stderr open [hypothesis: not measured].
  - **The install offer** (ADR 0020 decision 4) types a command into a terminal; AtomaCode doesn't know whether it worked. It reads `PATH` again and looks for the program every 3 seconds for 20 minutes. If the package manager installs to a folder that is not on `PATH`, the server is not found until that folder is on the user's `PATH`; then **Look again** on the sheet, or coming back to the window, finds it without a restart (2026-11-20).
    - **Reading `PATH` again (ADR 0009, amended 2026-11-20)** adds folders and never removes or reorders them: a folder taken off `PATH` stays on Atoma Code's until a restart. On Windows it reads the registry with `reg export`, a file in UTF-16, so a folder with a non-ASCII name (`C:\Users\José\...` written out) comes through [tested with made-up export text, not with such a user here]. A `%NAME%` in an entry is expanded from the user's registry variables, then Atoma Code's environment, then the machine's; an entry naming a variable none of them has is skipped, and a variable's own value is expanded from Atoma Code's environment only. Elsewhere it runs the login shell again, only after a launch from the desktop (after a launch from a terminal Atoma Code already has that terminal's `PATH`, and reads nothing), and during an install at most every 30 seconds; none of this was compiled or run off Windows (no macOS or Linux here). A terminal tab already open keeps the `PATH` it started with; a new one gets the new folders.
    - The pip line for pyright (`python -m pip install "pyright[nodejs]"`) is from the wrapper's documentation and was not run. After **Install with pip**, Atoma Code asks that Python for the folders pip puts programs in (its own Scripts folder and a user install's) and finds `pyright-langserver` there even when the folder is not on `PATH`, for this session only: the status then says to add the folder to `PATH`, or the server is not found after a restart. The line typed by hand in a terminal is not watched that way. If the program is still missing after 20 minutes, the status names the folders looked in. On Linux a system Python may refuse a pip install outside a virtual environment (PEP 668).
    - Only the `npm` lines for pyright and typescript were run, into scratch folders (typescript's as `npm install --prefix <folder> typescript-language-server typescript@6`). The `rustup`, `go` and `cargo` lines are from documentation.
    - clangd, zls and marksman have no one-line install: the sheet says where to get them.
    - The chip shows for the file on screen only, and only with a folder open (servers start per folder).
  - **A server there in name only is told apart by rustup's English words** (user study item lang-10, 2026-11-20): `Unknown binary`, `is not installed for the toolchain` or `rustup component add` on its stderr before it exits. rustup 1.29.3's words were captured here; the older ones are from rustup's test suite [not run]. Another program's proxy, or a rustup that words it differently, gets the `{label} couldn't start` chip instead, with its words in Output, and no install offer.
    - The sheet offers this list's line, `rustup component add rust-analyzer`, even when rustup's own words name a toolchain (`--toolchain nightly-...`). The terminal starts in the open folder, so rustup adds it to that folder's toolchain (`rust-toolchain.toml`) [from rustup's documented override rules, not tried]. A toolchain chosen with `RUSTUP_TOOLCHAIN` or `+toolchain` outside the folder is not followed.
    - Such a server, and one that couldn't start for another reason, is started again at every look: every 3 seconds while an install is watched, and when the window gets the focus back (at most every 30 seconds). Each try starts the program once, as any server start does; rustup's proxy exits at once [seen: `rust-analyzer --version` through it]. Its Output channel gets one info row per try.
    - `rustup component add` itself was not run here: it would change this machine's toolchain. The start after an install is tested with a stand-in server.
  - **Keyword notes** (ADR 0020 decision 12) are AtomaCode's own text: 459 notes, not checked by anyone else. A word that is a keyword only in some places (`type`, `match`, `get`, `record`) gets its note wherever it stands, also as a plain name, when no server explains it.
    - With a colour theme from an extension, a keyword inside a string or a comment still gets its note: the theme's tokens carry no class to tell them apart.
    - HTML and CSS have none.
  - **Word completion without a server (§4.28, 2026-11-19) offers words only:** what is already written in the open files, the keyword table, and a short hand-picked list of built-in names for Python, Luau, JavaScript and TypeScript (`print`, `len`, `pairs`, `console`...). No members after `.`, no types, no imports, nothing from files that aren't open. The other languages have no built-in list.
    - It opens on the third letter, not the first as a server's list does.
    - Only 20,000 lines and 1 MB of text around the caret are read: in a longer file a word written only farther away isn't offered. Another open file over 1 MB gives no words, and only its first 20,000 lines are read. In a 20 MB file of long lines of numbers, the keystrokes that open the list took median 4.7 ms, at most 9.3 ms [measured, release build, this machine, one run].
    - A list that opens by itself needs a word longer than the one typed that starts with it (or a snippet of that name): a word typed only fuzzy matches resemble opens nothing; Ctrl+Space shows those. When the selected row is the word already typed, Enter starts a new line and Tab keeps the word.
    - Reading the words when the list opens takes about 5 ms on a 100k-line file [measured, release build, this machine: the keystrokes that opened the list, median 5.5 ms, at most 10.2 ms, against 1.3 ms and 4.5 ms with it off].
    - With a colour theme from an extension, it opens inside strings and comments too: the theme's tokens carry no class to tell them apart, as for keyword notes. A file whose lines aren't coloured yet (just opened, off screen) counts as code.
    - The word list doesn't change while it is open: a word typed elsewhere meanwhile waits for the next time it opens.
  - A known server gets no settings of its own. A server that needs configuration is set up under `[lsp.<name>]`, which replaces the built-in entry of that name.
  - **Format document** uses a named formatter first (StyLua for Luau, or an extension's), then the file's language server (ADR 0021 decision 3). There is no built-in formatter list.
    - Format on save through the language server waits at most 1.5 s for its answer, then saves unformatted. A slower server (a large file, a server still indexing) never formats on save; Format document still waits for it.
    - When the server answers format on save with an error, the file is saved unformatted and the status bar shows only the save, not the server's error.
    - The agent window's Save formats through the server like Ctrl+S; a disk conflict found when that waiting save writes (rare: it is checked before the format too) opens its sheet in the main window.
    - There is no "format selection".
    - If you type while the server works, its answer is dropped and the status bar says to format again.
    - Real servers checked: the JSON, HTML and CSS servers of vscode-langservers-extracted 4.10.0, in an ignored test (`intel::real_html_css_json_servers_format_with_provide_formatter`) [measured, 2026-11-21]. The rest have answered only as the fake test server; rust-analyzer and gopls are not on the development machine.
  - An entry's `languages` reach only simple file endings: a language known only by a whole file name or a compound ending (`.d.ts`) gets no server from them.
  - The programs of an extension are allowed all together, in the Extensions view. Nothing asks at the moment a file opens.
  - A missing known server is looked for again only after the settings or the extensions change, a folder opens, **Restart language server**, an install started from its chip, **Look again** on its sheet, or the window getting the focus back (at most every 30 seconds).
- **Snippets, problem matchers and tasks (ADR 0020 decisions 9 and 10):**
  - Tab moves between a snippet's stops (M16a). A choice (`${1|a,b|}`) takes its first option and is then a plain stop: there is no list to pick from.
  - A stop inside another (`${1:outer ${2:inner}}`) that sits at the very start or end of the outer one, and takes its text from a repeat, can fall just outside the outer selection.
  - One snippet at a time: accepting a snippet while another's stops are open ends the first.
  - Snippet variables such as `$TM_FILENAME` and `$CLIPBOARD` are not filled in. A tab in a snippet stays a tab, whatever the file's indentation.
  - A snippet reaches only simple file endings of its language, not `.d.ts` or a file known by its whole name.
  - A problem matcher with several patterns (a message over several lines) is left out, and so is one whose JavaScript regular expression the `regex` crate refuses (lookbehind, backreferences). Its default `severity` and its `fileLocation` are not used: a problem without a severity group is an error, and a relative path is taken from the folder's root.
  - An extension's task is offered by one test only: a file in the folder's root. Extensions can't detect tasks from a project's content, as VS Code's code can.
- **Colour themes (ADR 0020 decision 8):**
  - A theme recolours the code view only. Its other UI colours are not used, so the panels around the code keep AtomaCode's look.
  - A theme of the other kind (a dark theme in the light look) turns the rest of the window to match at once, and decides light or dark while it is in use.
  - Bold and underline are not drawn. Themes whose colours are in a `.tmTheme` file don't load. A theme's `semanticTokenColors` are ignored.
  - Luau and semantic colours take one theme colour for each of AtomaCode's eight classes; a class the theme has no rule for keeps AtomaCode's colour, which may not suit the theme's background.
  - The find-match outline, the jump band, squiggles and the caret keep AtomaCode's colours. Their contrast on a theme's background was not checked.
  - Code blocks in the agent panel and in hovers are not themed.
  - A theme file edited on disk is read again only after the next install, uninstall or **Use**.
- **Installing (`vsix.rs`):**
  - A download is not checked against Open VSX's signature or hash (ADR 0020 decision 5).
  - Archives over 4 GB (zip64) and archives with more than 20,000 entries or 512 MB unpacked are refused.
  - An extension can't be turned off, only uninstalled. Extensions don't update themselves.
  - An extension copied into the folder by hand is seen after a restart, or after the next install or uninstall.
- **An extension's page (ADR 0020 decision 13):**
  - **Nobody has used it by hand.** It was checked in pictures of the running app (a real search result with its README's picture, and a built-in extension) and against the real registry in a test; its clicks, its links opening the browser, its Esc and its Install button were not tried.
  - **An SVG's text uses AtomaCode's own fonts** (Geist and Geist Mono), whatever font it names, and an SVG's `<image>` that points at a file or an address is left blank. A moving picture keeps its first 300 frames, and fewer when they pass 64 MB.
  - **Badges are left out by their address:** shields.io, badgen.net, badge.fury.io, vsmarketplacebadges, or `/badge` or `badges/` in it. A badge from another service shows as a picture on a line of its own; a real picture with `/badge` in its address is left out.
  - **A picture is not kept on disk:** it is fetched again in each run, and again after 128 pictures or 192 MB of them, when all are let go at once.
  - **Showing a README asks the hosts of its pictures,** which its author chose. They see the request as they would from a browser. Only `https` addresses are asked; a picture behind plain `http` is not shown.
  - **HTML in a README is read for its text and pictures only.** Its layout (centring, tables, columns, sizes other than a picture's width) is lost, a `<h1>` is plain text, and a link written as `<a href>` shows its text but does not open.
  - **A link inside the document or its repository** (`#usage`, `./docs/x.md`) does not open: only web addresses do.
  - **A picture in an installed extension's README, given by a path with `%20` or another escape,** is looked for under that literal name and not found.
  - **A search result's page is the newest version's,** also when an older one is installed. An installed extension's page shows no downloads or rating: it asks the registry nothing.
  - **`What it gives` counts what the manifest declares.** For a search result the `%key%` names of its languages are shown as written, since its translation file is not fetched; the installed page reads them.
  - **A README or changelog over 1 MB is not shown.**
  - **The page takes the place of the code, tabs too:** the open file comes back when the page closes.
- **The Extensions view's rows show the manifest's texts as they are.**
- **Highlighting from grammars:**
  - The engine, `irosashi` 0.3.1, was first published in 2026 by one author. It matched VS Code on every line of spike S4's 20 files, and nothing else is known about it. It sits behind `grammar.rs`.
  - Grammars in plist format (`.tmLanguage`) are skipped with a message in Output. About 3 in 66 grammar files of popular extensions are plist [measured, research 0010].
  - The first pass over a large file is spread over frames, 4 ms each: jumping to the middle of 100,000 lines of Rust takes about 200 frames (820 ms of CPU) before that part is coloured [measured].
  - Lines over 20,000 bytes are drawn plain (`grammar.rs`, `MAX_LINE`), as in VS Code; the code view holds the Luau lexer to the same limit (B3).
  - Without a colour theme, tokens get one of nine colour classes (`grammar.rs`, `CLASS_THEME`).
  - `filenamePatterns`, `firstLine` and `embeddedLanguages` in a manifest are not used. So a file is recognised by its name or ending only, and Ctrl+/ inside an embedded language uses the outer language's comment syntax (see Editing limits).
  - With two extensions claiming one file type, the one whose folder name sorts first wins. There is no way to choose yet.
- **A file with no grammar is drawn plain** (`editor.rs`, `apply_language`), where it used to get Luau's colours. AtomaCode ships colours for Luau, JSON, Markdown, YAML, TOML and, since 2026-11-15, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java, HTML, CSS and shell scripts; any other language needs its extension.
  - A regular expression inside JavaScript or TypeScript has no colours of its own: VS Code's grammar for it is in the plist format, which is not read.
  - A file is known by its name or ending only. A script with no ending (known to VS Code by its first line, `#!/bin/bash`) and `.env.local` (known by a pattern) stay plain.
  - The colours are those of AtomaCode's nine classes. They are fewer than a VS Code theme shows; a colour theme from an extension gives the theme's own.
- **The built-in grammars are fixed copies** (`ide/atomacode/builtin`): VS Code's of version 1.95.3, and Even Better TOML's of 0.21.2. They change only with an AtomaCode release. They add about 3.1 MB to the program.
  - Fenced code inside Markdown is coloured only for languages whose grammar is installed or built in.

## AtomaCode icons (§3.7)

- **A file's icon comes from its name alone:** a few whole names and its ending. A language installed from an extension gets the plain page, and so do `Makefile`, `Dockerfile` and `LICENSE`. An extension's own file icons are not used.
- **Red and amber icons are not warnings.** Rust, HTML and git files take the error colour's hue, and JavaScript, Java and archives the warning's, because the print has no other red and amber. A file's git state colours its name and letter, not its icon.
- **C++ reads `C+`:** three characters don't fit 14px.
- **Not redrawn:** the side switch's view icons, the toolbar and status-bar icons, and the warning triangle and error circle. They are AtomaCode's older line drawings.
- **Nobody but the builder has looked at them.** They were checked in pictures at 14px, 28px and 56px in both prints, at 100% scaling; not at 125% or 150%.

## AtomaCode file operations and menus (§4.32)

- **The Files tree selects one row at a time.** Cut, copy, delete and drag act on one file or folder; there is no Ctrl+click or Shift+click selection.
- **Moving needs a plain rename** (`fileops.rs`, `shortcut:`). A move to another drive fails with the OS error. The tree only moves things inside the open folder, so this shows only for a folder that spans drives through a junction or mount.
- **Files dragged in from Explorer or Finder aren't taken.** Only rows dragged inside the tree move.
- **Paste uses AtomaCode's own clipboard.** Files copied in Explorer don't paste into the tree. A paste also runs when the OS clipboard holds any text, because egui reports Ctrl+V only then; Cut and Copy put the path there, so that is the usual case.
- **The name field opens with the caret after the name,** not with the name selected (the egui 0.37 limit the rename-symbol field also has).
- **A name field whose folder was deleted meanwhile stays invisible** until New file, New folder or Rename is used again.
- **Open file has no default shortcut.** Ctrl+O stays Open folder, as before. `keymap.toml` can bind `open_file`.
- **The Recycle Bin delete is tested by hand only** (`fileops.rs`, ignored test `trash_removes_the_file`). It passed on Windows 10 19044 on 2026-11-14. macOS and Linux run it only if someone runs the ignored test.
- **The Edit menu's Undo, Redo, Cut, Copy, Paste and Select all act on the code view** (M16a), whatever had the focus: a text field, the terminal or the agent panel keeps its own keys for them.
- **The help pages (Getting started, User guide; user study item help-01):**
  - **A link to any file other than the two pages does nothing** (`help.rs`, `shortcut:`). Neither page has one today; a test follows every link in both.
  - **The pages have no find.** The heading list and PageUp, PageDown, Home and End are the way around a page.
  - **A change of light or dark while a page shows lays it out again,** and the scroll offset then lands near, not exactly at, the same place (as on an extension's page).
  - **Getting started opens by itself only when AtomaCode starts with no folder.** Started on a folder the first time (a folder argument), it doesn't open by itself then or later; the Help menu and the empty states still have it.
  - **The menu items read `Help: Getting started` and `Help: User guide`,** the registry titles, as the Git menu's `Git: Fetch` does.
  - **Only a sheet keeps Esc from the page.** The `Diff against HEAD` window is not a sheet: with it over a help page or an extension's page and nothing focused, Esc closes the page behind it and the window stays (guessed from the code, not seen).

## AtomaCode search, Go to file and layout v2 (ADR 0008)

- **The first time search results are drawn, one frame takes about 20 ms.** egui rasterizes the glyphs of the new text in that frame. Measured: 19.1 and 20.7 ms on the first draw. Once the glyphs are rasterized, the worst frame while 10,000 results stream in is 10.9 ms (`search.rs`, `bench_search_10k_files`).
- **No loading orb:** `Searching… {n} results` and `Indexing… {n} files` are text only; §5 and §6 call for the 14px orb.
- **Search results are not live.** A change on disk to a file in the results only offers `Search again`.
- **Replace all refuses when the results hit the 10,000 cap,** and asks you to narrow the search.
- **Files that aren't open have no undo after Replace all** (ADR 0008, by design); the confirmation says so.
- **Changes on disk (user study item B5, fixed 2026-11-16):** before, every changed path, ignored ones too, cost a scan of Go to file's whole list on the UI thread, and every new file started a fresh walk; a pnpm install on a 250,000-file monorepo froze the window for about 6 minutes [measured by the tester]. Now the watcher's thread sorts each path by the ignore rules and the UI thread takes 1,000 changes a frame, at most 4 ms each with 250,000 files listed [measured, `bench_watcher_burst_250k_index`]. What is left:
  - **A burst is applied over frames:** 100,000 changes take 100 frames, so Go to file, the tree and open tabs catch up about 2 s after a burst at 60 frames a second.
  - **The watcher's thread stats every path it keeps,** about 2 s of one core for 100,000 paths [measured]; paths dropped by `watcher_exclude` are dropped before it.
  - **The ignore rules there are close to the walk's, not the same** (`files::Rules`, `shortcut:`): in a folder `.ignore` wins over `.gitignore`, but a deeper folder's `.gitignore` wins over a shallower `.ignore`, where the walk lets any `.ignore` win. A path the watcher lists and the walk would not is added to Go to file until the next walk. A `.git` that is a file (a worktree or submodule) has its `info/exclude` read by the walk, not by the watcher.
  - **The ignore files of the folders above the open folder are read once,** when the watcher starts, as they are outside what it watches: an edit to a monorepo's root `.gitignore` while one of its packages is open applies after the folder is opened again or `[files]` changes.
  - **A folder whose ignore files were read stays in memory** for the folder's session, one entry per folder a change was seen under.
  - **A new folder with nothing listed in it yet walks Go to file's whole list again** (a folder moved in has no events for its files), and so does any change to a `.gitignore` or `.ignore`. The walk runs on its own thread; a 250,000-file folder walks for seconds [not measured].
  - **Go to file's entries are boxed,** which costs its ranking about 0.5 ms median and 1 to 2 ms p95 per keystroke on 50,000 paths [measured, `bench_rank_50k_paths`, 13 runs]. One run in 13 reached 8.0 ms, the gate. Worth splitting the entry (what ranking reads inline, the paths boxed) if the gate fails again.
  - **`watcher_exclude` is not followed at all:** a tab open on a file there does not reload when the file changes, and the Files tree does not re-read a folder there by itself (its Refresh button does). By default that is `node_modules` and `target`.
  - **Windows reports at most what its watch buffer holds:** a burst larger than that is dropped by the system without a word, and nothing rescans then (`notify` reports no overflow; a code fact the user study confirmed, with no loss observed). Excluding folders makes the bursts that reach AtomaCode smaller, not the system's. Since 2026-11-16 a save reads the file first, so a dropped event no longer lets a save write over the change; the tab still shows nothing until you save (user study item edit-27).
- **The bottom panel has its four tabs:** Output, Problems (M6), Terminal (M8) and Debug (ADR 0021 decision 7). The agents left the right dock for a window of their own (ADR 0022).

## AtomaCode debugger (ADR 0021 decision 7)

- **Only debugpy was run for real.** `lldb-dap` and `gdb` follow the protocol and their documentation; neither is on the development machine. Expect faults with the first real native session.
- **Rust on Windows (MSVC) writes PDB debug information,** which `gdb` can't read and `lldb-dap` reads only in part [not measured]. The GNU toolchain's programs are the safer target there.
- **The program can't read standard input,** and its output comes to the Debug tab's console, not to a terminal.
- **Launch only:** no attaching to a running program, and no remote targets.
- **Line breakpoints only:** no conditions, hit counts, log points, function or exception breakpoints. A debugger's own default for uncaught exceptions applies.
- **Breakpoints are kept by line number and for one run of AtomaCode.** Editing above a breakpoint leaves it on the old line number; restarting AtomaCode clears them all.
- **One session at a time, and one thread shown:** the thread that stopped. There is no thread list.
- **No watch list, no hover values, no editing a variable.** The console evaluates expressions.
- **Go is not supported:** Delve speaks over TCP only.
- **A Cargo workspace with no package of its own, and every other build system,** needs `.atomacode/launch.toml`.
- **The Python used is the one on `PATH`.** A project's virtual environment is not looked for; start AtomaCode from the activated environment, or name its Python first on `PATH`.
- **The Debug tab's console can't be selected or copied from.**

## AtomaCode tasks and the language registry (ADR 0018, M12)

- **A running task's problems are read at most once a second** (ADR 0021 decision 4), from what the terminal kept (10,000 lines). Longer output loses its first lines.
- **A long line in a task's output is put back together by a guess in a Windows build that is not installed.** Windows' own ConPTY wraps a line at the terminal's width and doesn't mark the wrap [measured, Windows 10 19044], so matchers and the test runner saw every long line cut in two. There a row filled to its last cell, or to one short of it, is read as going on in the next row.
  - A line that is exactly that long, followed by another line, is read as one line with the next. The second line's problem or test result is then missed.
  - A line cut where it had two or more spaces is still read as two lines.
  - The installed AtomaCode makes no guess: the console host beside it marks its wraps [measured] (ADR 0013, amended). macOS and Linux mark wraps.
- **A watching task needs `problems_after`** to drop the problems of its earlier builds; without it they stay until the terminal is closed. No watcher's start line is built in.
- **A watcher that redraws the screen** (a full-screen program) is read as the screen shows it, which may cut a long message.
- **Closing a task's terminal keeps its last problems** in Problems until the task runs again.
- **An `${input:Label}` answer goes into a `command` as typed,** with no quoting: it is part of the shell line. In `program` and `args` it is one argument.
- **`${file}` in a `command` is quoted from a simple reading of the line.** Atoma Code follows the line's quotes, escape signs and `$(…)` up to the path, but not here-strings, comments, sh's backticks or `$'…'`: a `${file}` inside one of those is written as if it stood where the plain quotes around it leave it. Glued to text outside quotes (`--input=${file}`, `${file}.out`), the quoted path is joined into one word by sh, bash, fish and cmd. PowerShell joins text before it, but reads `${file}.out` as `.out` of the quoted path, which is nothing; inside quotes (`"${file}.out"`) it works. The `&` PowerShell needs is added only when the line starts with `${file}`, not after `;` or `|`. Under cmd a path with `"`, `%`, `!` or a line break is refused.
- **A batch file named inside a `command` is not checked** for `& | < > ^ % !` in its arguments, as a `program` that is a batch file is: Atoma Code doesn't read which program the shell line runs.
- **A program that is a batch file is refused any argument with `& | < > ^ % !` or a line break,** also one cmd would have read safely (inside its own quotes).
- **Two chains that share a dependency each run it,** and the later reading of that step's problems replaces the earlier.
- **Detected tasks (ADR 0021) come from the folder's root only.** A build file one level down gives none. With several build systems in the root, the first found takes Build and Run: Cargo, then `package.json`, Go, CMake, .NET, Make.
- **`cargo run` in a workspace with several binaries** fails with cargo's own message. Write a task with `run = true` that names the binary.
- **Run (F5) on a file knows a fixed table of languages** (ADR 0021 decision 2, as changed on 2026-11-15). Python's and Node's error traces aren't in the shape the `generic` matcher reads, so they don't reach Problems; Ctrl+Click on the path in the terminal opens the place.
  - **Most of the table was not run.** Rust, Node (JavaScript and TypeScript), Python, Perl, PowerShell and batch files were run on the development machine. The other languages' command lines, and those of the build systems added the same day (Maven, Gradle, Zig, Swift, Mix, Dart, sbt, Stack, Dune, Shards, xmake, Bazel, Ant, Rake, SCons, Ninja), are from each tool's documentation.
  - **A C, C++ or CUDA program is built from its own folder only.** Sources in sub-folders, and a `main(` inside a comment or a string (read as a start), confuse it; a build file or a task does not. With more than 200 files of the language in the folder, the open file is built alone. A Java or Kotlin file that needs a class path, and a Rust file inside a Cargo package whose `Cargo.toml` is not in the open folder's root, need a build file or a task. The multi-file build was not run with a real compiler: none is on the development machine.
  - **A compiled file's program stays in the temp folder** (`atomacode-run/`) until the system clears it. A second Run builds it again even when the source did not change.
  - **`.v`, `.cl`, `.pp` and `.sc` files have no Run:** each ending belongs to two languages.
  - **`cl` (Microsoft's C++ compiler) is found only in a shell set up for it,** such as the Developer Command Prompt that AtomaCode was started from.
  - **A file whose path has `& | < > ^ % !` in it is not run by a tool that is a batch file** (Kotlin's, Scala's and Groovy's on Windows).
  - **A Microsoft Store alias is told by its folder only** (`%LOCALAPPDATA%\Microsoft\WindowsApps`), not by reading the alias: AtomaCode can't tell the Store's install stand-in from a Python installed from the Store, so with nothing else on `PATH` it runs it and warns once a session, in the status bar and again in the message the run fails with. Only F5 warns: Debug and the test runner use the same Python and don't. That Rust's `is_file()` sees an alias as a file was measured on one alias (`store.exe`) on the development machine, which has no `python` alias: the stand-in itself was not run.
  - **Only the first of each name on `PATH` is looked at.** A stand-in `python` ahead of a real one in a later `PATH` folder is passed over for `python3` or `py`, not for that real `python`.
- **The `tsc` matcher on `dotnet build` output and the `go` matcher were checked against lines from the tools' documentation,** not against a run: neither toolchain is on the development machine.
- **The test runner (ADR 0021 decision 6):**
  - **Only cargo's and node's output were read from a real run.** Go and pytest follow their documentation; vitest, jest and mocha were not run at all. A tool that prints differently gives no marks, and the run still shows in its terminal.
  - **One Rust test by name** is a filter: `cargo test adds` also runs `adds_wrong` and same-named tests in other modules of the package. A crate's root file (`lib.rs`, `main.rs`) has no module filter, so "the tests in this file" runs the package's tests.
  - **Tests are found by reading the text,** not by the compiler: a test made by a macro, a parametrised test's cases, and `describe` blocks in JavaScript are not seen. A JavaScript test in a `describe` is found by its own name only.
  - **A JavaScript test whose name needs escaping in a shell** runs its whole file.
  - **A file over 20,000 lines gets no test marks.**
  - **The marks are the last run's.** A run of one test clears the others' marks. Nothing re-runs tests when a file changes.
  - **There is no test list or tree,** and no way to debug a test.
- **Semantic tokens are asked for whole,** once the text has rested 300 ms, with no `range` or `delta` requests. A line edited since keeps only the lexer's colours until the next answer. Only the active buffer is asked.
- **Semantic colours apply to identifiers the lexer left plain;** keywords, strings, numbers and comments keep the lexer's colours.

## AtomaCode checkpoints and worktrees (ADR 0016)

- **Worktrees of old threads aren't removed automatically.** Remove one from its thread's worktree strip, or delete the thread in the agent window's Tasks column (ADR 0022 decision 5), which removes its worktree and its checkpoint ref with it.
- **Apply to folder is all or nothing.** If the folder changed in the same lines since the worktree was made (or since the last Apply), nothing applies and the message says so; there is no 3-way merge. Each Apply sends only what changed since the last one (fixed 2026-11-16, user study item agent-02: before, a second Apply always failed).
- **Remove asks first, then deletes the worktree for good** (ADR 0016, amendment agent-02). Its question counts the files not applied yet, not hunks; `Apply, then remove` keeps them. A worktree folder deleted by hand is only forgotten; when only the thread's subfolder of it was deleted, the rest of the worktree is removed with it (fixed 2026-11-16, agent-02 review: before, it stayed on disk with git's record of it). The question belongs to the thread it was asked about: if another thread is shown by the time it is answered, nothing is removed (agent-02 review).
- **Apply and Remove run git on the UI thread,** and each takes a fresh snapshot that hashes every file in the worktree; `Apply, then remove` takes two. In a large repository the window may pause for seconds [guess from the code; not measured].
- **With `core.autocrlf=true`, a new LF file from the worktree arrives in the folder with CRLF line endings:** `git apply` converts it [seen while writing the agent-02 tests, which now write CRLF or turn autocrlf off].
- **Reject hunk** is offered for text files that existed before and after the turn, and only for the thread's own files. Created, deleted, binary and not-attributed files are rejected whole.
- **The Changes card lists only the thread's own changes, plus rows marked not attributed** (ADR 0016, amended 2026-11-16, user study item B6). Fixed 2026-11-16: before, the card and Restore all took the turn's whole checkpoint diff as the thread's, so with two threads in one folder, Restore all on one put back the other's edits and deleted a file the user had made [found by a tester's git replay; the test `restore_all_takes_back_only_this_threads_changes` covers it]. Limits:
  - **What an agent changes with a shell command is not attributed:** ACP doesn't say which files a command wrote. Such files are listed apart. Restore all puts them back only when the user ticks them on its sheet, where they are named, and Reject file asks first. A new one goes to the Recycle Bin, not away for good (amendment B6 follow-up).
  - **A file the user changes in another program** during a turn is not attributed, and is offered on Restore all's sheet with the command files: AtomaCode can't tell the two apart. Saves, Replace all, the Files tree and Save as in AtomaCode count as the user's.
  - **An outside write, during the turn, to a file the thread also edited is caught only when AtomaCode wrote that file, or the thread's last reported diff of it was of the whole file** (the checkpoint's after then differs from the thread's text). After a snippet diff it isn't seen, the row stays the thread's own, and Restore all would put the file back, dropping that write [from the code; not seen with a real agent].
  - **A report heard more than 10 s after a turn ended** doesn't change that turn's rows. Within 10 s it marks them shared, so the order the panel polls threads in doesn't matter (test `a_report_heard_as_the_turn_ends_still_counts`).
  - **An 8.3 short path or a symlinked folder** compares as a different file, so its row shows as not attributed.
  - **Rows saved before 2026-11-16:** a checkpoint row AtomaCode didn't write for the agent loads as not attributed.
- **Checkpoints skip symlinks and submodules,** and record every file as `100644` on Windows. Restore writes content only.
- **None in a folder that isn't trusted** (ADR 0007, amended 2026-11-15): both run git. A thread whose agent started before the folder was trusted keeps going without checkpoints; a new thread, or the same one after its agent restarts, has them.
- **A thread with a worktree or checkpoints can't be deleted in a folder that isn't trusted** (ADR 0007, amended 2026-11-15): removing them runs git, so `Delete thread…` asks the trust question and the thread stays. Trust the folder, then delete it again; the delete is not redone by itself. In a reftable repository every thread counts as having checkpoints, since the ref can't be read without git (`checkpoint::ref_on_disk`).

## AtomaCode git (ADR 0014)

- **Git runs only in a trusted folder** (ADR 0007, amended 2026-11-15). Until then Source control, gutter marks, blame and the branch chip are off. Fixed 2026-11-15: before, opening a folder ran `git status` at once, so a repository whose `.git/config` set `core.fsmonitor` ran that program behind the trust question [measured by two testers of the user study; the test `an_untrusted_folder_runs_no_git_until_trusted` covers it].
- **A trusted folder's git runs the repository's own programs,** as git always does: `core.fsmonitor`, hooks, filters and the rest. AtomaCode adds no `-c core.fsmonitor=false` or hook override there, because users rely on them.
- **Hunks can be staged and discarded, but not unstaged.** Unstage the whole file from Source control instead.
- **Blame reads the file as it is on disk,** so a line in an unsaved buffer can point at the wrong commit until you save.
- **The Windows installer's git notice** only looks for `git.exe` on PATH; it doesn't check the version. AtomaCode checks for 2.25 when a folder opens.
- **Folders in the Files tree aren't marked** when files under them changed. The `.git` folder is left out by `[files] exclude` since 2026-11-16 (user study item B5); with it shown, it is dimmed, as `node_modules` is. Other gitignored files are not dimmed.
- **Every status refresh drops the index text cache,** so the active file's gutter asks git for it again (`git show :path`) after each change on disk.
- **A folder inside a repository** shows the whole repository's changes in Source control, but marks in the tree only the files inside the folder.
- **Conflicts (user study item tools-01, fixed 2026-11-16):** before, a conflicted file couldn't be marked resolved, nothing said the repository was merging, and a merge could only be finished or aborted in a terminal [found by a tester, confirmed in the code]. Now the banner, Mark resolved, the merge message and the accept commands do it (ADR 0014, amended 2026-11-16). What is left:
  - **No three-way merge editor,** and the bands and accept commands work in the main window's editor only, not in the agent window's Code column.
  - **Conflict markers are git's default 7 characters.** A `conflict-marker-size` attribute isn't read, and a file with lone-CR line breaks shows no blocks (`git::conflict_blocks`, `shortcut:`).
  - **The prefilled merge message drops lines starting `#`,** whatever `core.commentChar` says.
  - **A `git pull`'s merge names the remote only when the url in `MERGE_MSG` equals a `remote.*.url`** (trailing `/` and `.git` ignored). A url changed by `url.*.insteadOf`, or one git wrote without its credentials, shows its last part instead, such as `Merging main of shop into main` [reasoned from git's behaviour, not tried].
  - **The bands are found again on every edit of a conflicted file,** by reading its whole text on the UI thread: fine for source files, slow for a conflicted file of many megabytes [not measured].
  - **A binary file in conflict** can only be marked resolved as it is on disk, or kept or deleted; there is no way to pick a side from the UI. Mark resolved doesn't read a file over 64 MB to count its markers.
  - **When git refuses Continue or Skip** (its own checks, a hook), the status bar and the Git Output channel show git's message; AtomaCode adds no advice of its own [the refusal path was not tried].
  - **`git am` in progress isn't shown.**
- **Large change sets, git's warnings and pull (user study item tools-02, fixed 2026-11-16):** before, staging all of 5,000 changed files failed (the command line was 155,060 chars, over Windows' 32,767) [measured by a tester]; a status that warned it couldn't open a folder (`Filename too long`) hid the files under it with nothing said [seen by a tester]; a failed command kept only its first three stderr lines, so a diverged pull's `fatal:` line was lost [measured by a tester]; and Pull could only fast-forward. Now paths go on stdin, warnings are logged and shown, the whole stderr is logged, and a diverged pull asks Merge or Rebase (ADR 0014, amended 2026-11-16). What is left:
  - **Only `could not open directory` warnings get a row** in Source control. Other status warnings go to Output › Git only, each when it first appears: a line that stays isn't logged again, but one that goes and comes back is. Line-ending warnings past the first 5 of one status are counted, not listed, so their file names are not all in the log; `git status` in a terminal shows them all. The row reads git's English words; a git that speaks another language still logs its warnings, but shows no row [reasoned, not tried].
  - **The error line is picked by git's English prefixes** (`fatal:`, `error:`, `hint:`). With another language, the status bar shows stderr's last line instead; the whole text is in Output › Git either way.
  - **Long paths:** the button sets `core.longpaths` for git only. Other tools (a build, a terminal's working folder, AtomaCode's own Run in a folder that deep) may still fail on those files [reported by a tester for Run; not tried after this change]. It is offered on Windows only.
  - **Pull runs two commands** (`git fetch`, then `git merge --ff-only @{upstream}`) on a branch with an upstream, so a `pre-merge-commit` or `post-merge` hook runs as for a merge; a branch with no upstream runs `git pull --ff-only` as before. `git fetch` with no arguments fetches all of the branch's remote, not just its one branch.
  - **A rebase pull doesn't stash** changes that aren't committed: git refuses, and says so. There is no stash in AtomaCode yet.
  - **Merge or Rebase after the question pulls again,** so commits pushed in between are taken too; the counts in the question can be out of date by then.

## AtomaCode terminal (ADR 0013)

- **AtomaCode's shortcuts win over the shell's,** for example Ctrl+P and Ctrl+B. There is no list of keys to pass through yet.
- **Mouse reporting (ADR 0021 decision 5) needs the console host the installer bundles** (ADR 0013, amended 2026-11-15). The ConPTY that ships with Windows 10 keeps a program's request for the mouse to itself, and the one for the alternate screen [measured, Windows 10 19044]. The installed AtomaCode has Microsoft's newer `conpty.dll` and `OpenConsole.exe` beside it, and with them the request comes through [measured in a test].
  - A build that is not installed (`cargo run`) has no such files: there the mouse and a pager's wheel behave as on plain Windows 10.
  - On macOS and Linux there is no ConPTY in between [not measured: CI is blocked].
  - Nobody clicked in vim or htop during development. The encodings have tests.
  - What an AtomaCode crash leaves of the console host was not measured.
  - While a program has the mouse, selecting text needs Shift+drag, and a link needs Ctrl+Shift+Click.
  - The old encoding can't report past column or row 223; such a click is not sent. Programs that ask for the SGR encoding (most do) have no limit.
  - The `urxvt` and UTF-8 encodings (1015, 1005) are not sent.
- **`conpty.dll` is looked for by name on Windows** (`alacritty_terminal` does this, to use a newer ConPTY when one is installed). Windows searches the program's folder, the system folders, the current folder and then `PATH`.
  - Fixed 2026-11-14: AtomaCode now leaves the folder it was started in, so a `conpty.dll` inside a project is not loaded. Before, `cd project; atomacode .` loaded and ran a `conpty.dll` from that project with the first terminal, whatever the trust gate said [measured with a marker library].
  - The installed AtomaCode has its own `conpty.dll` in the program's folder (ADR 0013, amended), which Windows finds first.
  - Still true for a build that is not installed: a `conpty.dll` in a folder on `PATH` is loaded. `PATH` is the user's own, like every program AtomaCode starts by name.
  - A terminal opened with no folder open now starts in the home folder.
- **Not built:** OSC 52 clipboard; search in the scrollback.
- **Links** open on Ctrl+Click only; nothing underlines on hover.
  - The shell's current folder is not tracked. A relative path that isn't a file from the terminal's start folder is looked for in the open folder by its end; when several files end that way, none opens and the status bar says so.
  - A path that exists from the start folder wins, even when the shell has moved to a folder with a file of the same relative path.
  - A path outside the open folder, printed after a `cd`, is not found.
- **Agents' commands:**
  - A command with no arguments and a space in it is a command line, run with `sh -c` on macOS and Linux, and with PowerShell (or `cmd /C`) on Windows. An agent writing bash syntax on Windows gets a PowerShell error.
  - Output is decoded per read, so a character split between two reads shows as `�`.
  - The panel repaints every 100 ms while one runs.
- **On Windows the shell joins its Job Object right after it starts.** Anything it starts in that instant escapes (ADR 0013 decision 3).
- **The bottom panel was stuck at its smallest height (96px) until 2026-11-15:** a drag of its top edge snapped back, and the height saved with the session was never used. Its tabs paint into the panel without taking layout space, and egui sizes a panel by what its content takes. Fixed: the panel now claims its whole rect. It opens 180px tall, or as tall as it was left.
- **A changed `[terminal] shell`** applies to terminals started after the change.
- **Windows PowerShell can lose a resize sent before it attaches,** and then wraps at 80 columns [measured]. The size is sent again on the shell's first output.

## AtomaCode processes and foundations (ADR 0009)

- **On macOS and Linux, a crash of AtomaCode can leave grandchildren running.** Children lead their own process group, which a normal stop or kill ends. But nothing kills the group when AtomaCode dies. Agents exit when their stdin closes (S1, on Windows); a shell tool they started may not. Windows is covered by the kill-on-close Job Object, tested.
- **Killing a Unix process group after all of it has exited** could in theory signal a new group that reused the id (`proc.rs`, `shortcut:` on `kill`).
- **The login-shell environment** (macOS and Linux GUI launches) needs `env -0`. A shell slower than 10 s is skipped, and programs then get AtomaCode's own environment. The first program started can wait up to that long.
- **Markdown (`markdown.rs`):**
  - In an agent's message and a hover, links are coloured and underlined but not clickable, and images show their alt text: nothing in them is fetched or opened. An extension's page shows both (above).
  - Tables are monospace rows with `│` between cells, not aligned columns.
  - Streaming re-parses only the last two top-level blocks. A link whose reference definition arrives later stays unresolved in earlier blocks.
- **Line diffs (`diff.rs`)** split lines at `\n`. A file with only CR line breaks diffs as one line, which is correct but coarse.
- **The edit journal keeps the last 1,024 changes and at most 16 MB; undo keeps 10,000 groups and about 64 MB** (`buffer.rs`, `JOURNAL_BYTES`, `UNDO_BYTES`; ADR 0006, amended 2026-11-16, user study item B4). Fixed 2026-11-16: before, every reload of a clean file kept the whole old and new text in undo and the new text again in the journal, so a 50 MB log that kept growing took memory without bound (a tester measured 511 MB to 1,191 MB in about 1.2 s; the old build passed 1.5 GB after 8 appends here). A reload now holds only the part that differs, so an append costs what it appends [measured: flat at 739 MB private over 189 appends in 30 s].
  - **The newest undo group is kept whatever its size,** so a file over 32 MB rewritten whole on disk (a rotated log) still holds its old and new text in undo until the next edit, and each open buffer can hold up to about 80 MB of history besides that. Worth lowering if many large files stay open.
  - **Every watcher event reads, hashes and decodes the whole file,** 50 MB for a 50 MB log, on the UI thread. Memory stays flat, but the time each append costs is not measured. Worth reading only the new tail if a growing large file shows a stall.
  - **A reload replaces one range,** from the first byte that differs to the last. Two changes far apart (the first and last line) replace everything between them: carets in between go to the start of their line, and folds in between open.
  - **Only the primary caret at the very end follows an append, and only while the file's last row is on screen** (review of B4, 2026-11-16). A caret elsewhere stays on its text and the view does not scroll, as in VS Code. A last row that is only partly on screen counts as on screen. A restored tab that has not been shown yet is judged by its restored scroll offset and a default view 600 points tall, which is shorter than most real views, so a log restored in a background tab with its end at the bottom of a taller view does not follow until it is first shown; it then opens where the session left it, not at the new end. Worth remembering "was following" in the session if that comes up.
- **The redesign's header command field opens the command palette only.** Ctrl+P (files) and the other modes are reached by their keys.
- **Light or dark switches while AtomaCode runs** (ADR 0015 decision 3, amended 2026-11-15). The style, the fonts, Markdown, Output and Search lay out again; a switch reads the system's fallback fonts from disk once more (a few MB).
- **`atomacode.exe` has no icon resource,** so Explorer shows a generic icon for the file itself. The window, taskbar, shortcuts, uninstall entry and setup show the mark. Embedding it needs a resource step in the build (a build dependency or `rc.exe`), which is not added yet.
- **The shown Output channel is not remembered across restarts.** The panel shows local times; the log file keeps UTC times.
- **The edit journal and `rpc.rs` are used by the LSP client since M6.** `proc.rs`, `diff.rs` and `markdown.rs` are used by the agent harness since M5.

## AtomaCode agent harness (ADR 0010, ADR 0011)

- **Not run with real Claude, Codex or Gemini yet.**
  - What has run: the in-process fake agent in tests, and the S1 spike's custom agent in the release build.
  - The real run is M5c's manual check, which also finishes S1.
- **Without checkpoints, the Changes card misses what an agent changes from a shell command.** It lists AtomaCode's own writes for the agent and the diffs the agent reports in its tool calls. With M10's git checkpoints those files show, as not attributed, and Restore all can put them back when the user ticks them (ADR 0016, amended 2026-11-16).
- **An agent-reported diff may hold only the edited snippet, not the whole file** [H: not seen yet with a real agent].
  - Then the card's diff shows the snippet only.
  - `Reject file` refuses it, because the file never equals the snippet. That is safe, but it isn't useful.
  - The manual run with Claude and Codex will show which form they send.
- **`Reject file` is checked when it is clicked, not before.** A file changed since the agent wrote it turns its button off at the first click, with the status `{name} changed since the agent wrote it. Nothing was rejected.` (§4.26 says the button is off from the start).
- **A file the agent wrote that exists but isn't UTF-8 text is not listed** in the Changes card, because it couldn't be put back.
- **Transcript heights are estimates until an item is first drawn.** The scroll bar's size and position shift a little the first time you scroll through a long thread, as in Markdown.
- **Thread files are appended on the UI thread** (`thread.rs`, `shortcut:` on `flush`). Writes happen only for settled items, but a large diff in a tool call is written in one go.
- **The Tasks column reads every thread file of the folder** on the UI thread: when the agent window opens, and when a thread is written out or deleted. Many long threads could stall that frame.
- **The agent window (ADR 0022, §4.35):**
  - **Its layout is a first cut,** built from the owner's one-line description and not reviewed yet.
  - **Both windows repaint together.** A frame of one is a frame of the other while the agent window is open.
  - **The Code column is an editor without the language server's help:** no completion, hover, signature help, squiggles, rename or find bar there. `Open in editor` shows the file in the main window, which has them.
  - **Picking a file there makes it the main window's tab too.** One buffer has two views; the caret and the selection are the buffer's, so they move in both.
  - **Its gutter marks lag a pause of 300 ms** behind typing, and a file over 20,000 lines gets none.
  - **The window has two of AtomaCode's shortcuts:** Save and Ctrl+Alt+B. The palette, Go to file and the rest are the main window's.
  - **A file's language set-up is taken when it is picked.** Extensions installed or removed after that reach the column's view when the file is picked again.
  - **A thread list across folders is not there:** the Tasks column is the open folder's. An agent still stops when AtomaCode closes or another folder opens.
  - **Deleting a thread** does not put back what it changed in the folder, and it can't be undone. A worktree that can't be removed is reported in Output and left.
  - **A screenshot of it can't be taken with `--screenshot`:** egui 0.37 answers a screenshot request for the main window only [read in eframe's source]. The visual check in STATUS drew the window's contents in the main window, with a temporary hook.
  - **Not done by hand, and not with a real agent.**
- **The agent menu can't show `Not logged in`** before an agent is used. Login is known only from the agent's own error.
- **Background threads end with the window.** Live threads run in parallel (M11b), but closing AtomaCode or opening another folder stops every agent; a thread is resumed later through `session/load`.
- **Queued messages are dropped** when the turn is stopped or fails, and when AtomaCode closes. Only text and the selection are queued.
- **Usage, slash commands and config options appear only when the agent sends them.** ACP leaves all three optional.
- **Mentions end at whitespace,** so a file whose path has a space can't be mentioned with `@`. Attach it as the selection, or by drag and drop as an image if it is one.
- **Symbols are mentioned by place,** as `@path:line` (Go to symbol, Ctrl+Shift+O, shows the line); there is no `@symbol` lookup.
- **Images are taken by drag and drop only;** pasting an image from the clipboard isn't supported.
- **Attention badges are per window.** A background thread that waits or finishes shows on its chip and in the status bar, with no OS notification.
- **Agent Output channels** appear on an agent's first line and are not remembered across restarts.

## AtomaCode language servers (ADR 0012)

- **Code intelligence differs from §4.28 in these places:**
  - Several definitions jump to the first, with a status, instead of a palette list (`intel.rs`, `shortcut:`).
  - `Show hover` has no default key: default bindings are single keys, and Ctrl+K Ctrl+I is a chord. `keymap.toml` can bind `"ctrl+k ctrl+i"` to `show_hover`.
  - Ctrl+hover doesn't underline the word.
  - Signature help closes on any caret move without an edit, not only when the caret leaves the call.
  - The rename field opens with the caret after the word, not the word selected (`intel.rs`, `shortcut:`). egui 0.37 collapsed the preset selection in a headless test; the cause isn't pinned down.
  - The light bulb shows only for quick fixes and preferred actions. luau-lsp 1.70.1 offers `Sort requires`, `Sort services` and the Extract actions on every line, so "any action" would light every line. Ctrl+. still lists them all.
- **luau-lsp 1.70.1 renames locals, not table fields** [measured]: renaming `add` in `Util.add` answers `Unable to find symbol to rename`, shown as `Couldn't rename add: …`.
- **Code-action edits:** file create, rename and delete operations are skipped (`intel.rs`, `shortcut:`), and `workspace/applyEdit` is not supported. The client advertises neither, so servers shouldn't send them.
- **Go to symbol in folder asks the active file's server.** With no file of that language open, it lists nothing. One answer keeps at most 1,000 symbols.
- **StyLua runs on the UI thread,** stopped after 5 s. Format on save applies to Ctrl+S, not to auto-saves or Save all. `[format]` runs a program, so a folder's settings file gets it only once the folder is trusted.
- **The 100k-line benchmark with a server attached doesn't cover diagnostics arriving while typing:** the run lasts under a second, and luau-lsp takes about 1.2 s per recheck at that size.
- **A file that gains a lone CR while open** keeps its server. luau-lsp counts lines differently there (research 0008 §2.10), so its diagnostics can be a line off until the file is reopened. Files that have one when opened get no server.
- **Problem columns count UTF-16 units as chars** when jumping (`problems.rs`, `shortcut:` on `jump_of`): off by one per astral char before the problem on its line. Squiggles are exact.
- **Squiggles show only in the active tab;** other tabs get theirs when they become active.
- **Diagnostics can lag edits.** They belong to the version the server last checked, and luau-lsp takes about 1.2 s per recheck of a 100k-line module (research 0008 §2.11).
- **Watched-file events can't say "created":** the client sends "changed" for a file that exists and "deleted" for one that doesn't.
- **The Roblox definitions download needs `curl`** on `PATH` (Windows 10 1803+, macOS and most Linux have it). It saves whatever luau-lsp's CDN holds that day; the files are not pinned.
  - It shows no progress beyond `Downloading Roblox types…` on the chip. The docs file is 7.4 MB, so a slow connection takes minutes. A connection that stalls (under 1 KB/s for 30 s) fails with curl's message.
  - It runs only when asked: the status bar's `Roblox types missing · Download` chip, or the palette command. Downloading on its own is the owner's decision.
  - The chip shows for any `.luau` or `.lua` file served by the built-in Luau, also outside Roblox (a Lune or plain Lua folder), until `Not a Roblox project` hides it for that folder. The Output › Luau Info row about it is still written once per folder there, and still says to click the chip. The choice is kept in the folder's session; the chip has no menu item to undo it, only the palette command `Download Roblox type definitions` brings it back.
  - After a download that saved the definitions but failed on the docs file, the chip and the Info row (`No Roblox type definitions: ...`) come back, although `game` and `workspace` then complete; only hover's documentation is missing.
  - A folder counts as a Roblox project, for luau-lsp's sourcemap messages, only with `rustudio.toml`, a `*.project.json` or the sourcemap file (`sourcemap.json`, or rustudio's configured path) at its root. A Rojo project file in a subfolder with no sourcemap made yet doesn't count, and the message is then an Info row only.
- **The bundled luau-lsp is unsigned** [V, research 0008]. Signing and notarization are M13.

## AtomaCode settings, keymap, sessions and saving (ADR 0007)

- **A save replaces the file, so hard links to it keep the old content.**
  - On Unix the new file also gets the saving user as owner, and loses extended attributes. Only the permissions are copied.
  - Read-only files and files that can't be renamed over are written in place instead (`files.rs`, `write_atomic`).
  - Fix: write in place when a file has more than one link, if this comes up.
- **Keymap limits:**
  - On macOS, `ctrl` in `keymap.toml` means ⌘, as in the defaults. The Control key itself can't be bound.
  - Key names are egui's names in any case (`Escape`, `PageDown`, `F3`) or egui's own aliases in their exact case (`Esc`, `Down`). `esc` in lower case is not recognised.
  - Widget keys (tree, Output, banner, sheet, editor editing keys) can't be rebound.
- **Known language servers that can run a folder's code wait until it is trusted** (ADR 0007, amended 2026-11-15; user study item B2): rust-analyzer, gopls, clangd, typescript, pyright, zls and bash. The status bar says `<label> server waits for trust`. Fixed 2026-11-15: before, all 13 started in any folder [measured by a tester with a stand-in server].
  - **Which servers run a folder's code is AtomaCode's reading of their documentation,** not measured: no known server but pyright is on the development machine, and pyright was not run against a planted program. pyright and bash are on the list only because they start a program by bare name with the folder as working directory (`python`; `shellcheck`), and Windows looks for such a program in the working directory first [hypothesis from how Node starts programs; not measured].
  - **The six left on (json, html, css, yaml, taplo, marksman) still read the folder's files,** and json and yaml fetch the schemas a file names, over the network, also in a folder that isn't trusted [their documented behaviour; not measured here]. A `file://` schema on another computer would make Windows connect to it, as the font paths did [hypothesis].
  - **A server of the user's own settings waits only when it takes a waiting server's place,** by its name or for one of its file types (fixed in review, 2026-11-15: before, `[lsp.rust-analyzer]` in the user's file started in every folder). One for other file types (`[lsp.mine]` for `.foo`) starts in an untrusted folder, since AtomaCode can't tell what it runs; the trust question's "no language server that can run the folder's code" covers the known servers and those that replace them.
  - **A trusted folder's servers run its code as before,** and an installed extension's servers start once allowed, in any folder (ADR 0020 decision 3): Allow is per extension, not per folder.
- **Font paths (ADR 0023, amended 2026-11-15; user study item B2):** a folder's own `[editor] font` and `[window] font` are ignored until it is trusted, and a font path that is a network path (`\\server\share\x.ttf`), a device path (`\\?\`, `\\.\`), on a mapped network drive, or not a full path is refused in any settings file. Fixed 2026-11-15: before, an untrusted folder's settings file could name `\\host\share\x.ttf`, and Windows contacted that host (an NTLM leak class) while the window froze about 21 s, since the file was read on the UI thread [measured by a tester].
  - **A local path that leads elsewhere through a symbolic link or junction is not caught:** the path is checked as written, and following the link would itself contact the other computer.
  - **A file is read again after the setting changes**, also when it changes back: the bytes read are dropped once the font is in use.
- **Saves and changes on disk (user study item agent-01, fixed 2026-11-16):** before, every save wrote whatever the buffer held, and a reported change moved the buffer's base to the new bytes, so Ctrl+S, Save all, the quit sheet, auto-save, the agent window's Save and the save before Run, Debug and the tests wrote over an agent's or another program's edit without a word [confirmed from the code by three testers]. Now each reads the file first and asks (ADR 0007 decision 5, amended 2026-11-16). What is left:
  - **The check and the write are two steps:** a program that writes the file in the moment between them is still written over. The window is one read and one write long [not measured].
  - **Format on save reads the file a second time when a format runs** (the check before the formatter or the language server, then the save's own), so a save can cost two reads of a large file. Without format on save, or on a file nothing formats (no formatter of its own and no ready server that formats it), Ctrl+S reads it once (fixed in review, 2026-11-16: before, every Ctrl+S read it twice; and 2026-11-21: before, with format on save on, every Ctrl+S on a changed file read it twice).
  - **While the conflict sheet is up, the window doesn't close** with hot exit off (the close is cancelled and the sheet stays); answer it, then close again. With hot exit on, quitting goes on, and the sheet's pending save or run is dropped; the unsaved text is kept for next time.
  - **A file that came back after Keep mine on a deleted one** is asked about on the next save, even when it holds the bytes it had.
  - **Agent writes to an open file (`fs/write_text_file`), Retry on the NOT SAVED banner and Save as are not asked about.** The agent writes what it read from the buffer; Retry on a file that changed shows CHANGED ON DISK instead of writing; Save as writes the path the user picked.
  - **Save the others on the quit sheet's conflicts doesn't quit,** as the files that conflict are still unsaved.
  - **The banner has no Compare, it doesn't go when the disk returns to the base text, and the agent window's Code column shows no conflict** until you save (user study item edit-27).
- **Two windows on one folder (user study item agent-03, fixed 2026-11-16):** before, both wrote the folder's one session every 2 s and on quit, and with hot exit neither asked, so the last to quit wrote over the other's unsaved edits [found from the code by a tester; not reproduced]. Now the first window holds the folder's lock and the second keeps nothing (ADR 0007 decision 4, amended 2026-11-16). What is left:
  - **The second window has no hot exit:** quitting it asks about changed files, and a crash or forced shutdown of it loses its unsaved edits. It doesn't take the lock when the first window closes; opening the folder again does.
  - **Where the lock can't be made** (a state folder that can't hold the file, or a file system without locks, as some network folders), Output says so once and the two windows write over each other as before.
  - **Both windows show the agent thread the session names,** and each can send in it, so two processes can write the one thread file [not tried].
- **Opening another folder still needs dirty files saved or closed first,** even with hot exit on (`app.rs`, `open_folder`).
- **`after_delay` auto-save leaves a restored unsaved buffer alone until it is edited again** (`editor.rs`, `auto_save`).
- **Settings problem rows stay in Output after the file is fixed,** since Output is a log.
- **The Settings window (ADR 0023):**
  - **It has not been used by hand.** The panel was seen open in a picture of the running app; its clicks, its text fields and a recorded shortcut were not tried.
  - **It writes the user's settings only.** A value the open folder's own file sets is marked, and is changed in that file.
  - **A custom language server or agent, the shell's arguments, and every `[lsp.<name>]` key but `enabled` are edited in the file.**
  - **`Change` records one press.** A two-step chord, and a shortcut for one part of the window (`when`), are written in `keymap.toml`; `Change` and `Reset` take a command's `when` entries out with the rest.
  - **A line the window rewrites takes `toml_edit`'s formatting;** the comment on it stays.
  - **A text field is written when it loses the focus,** not while it is typed in. Closing the window with the field still focused drops what was typed.
  - **The code's size changes the terminal's too** (one smaller); the terminal has no size of its own. Output, the trees and the panels follow the zoom only.
  - **There is no setting for whitespace marks or rulers,** and none per language.
  - **A chosen font** is one face: italics are slanted by egui, and a family's bold is used only for the window's semibold text. A family is found by its first name only, upright faces only. A font with no Latin letters can't be chosen. On Linux the system's fonts are found in the usual folders, not through fontconfig.
  - **`Trim line ends on save` trims every line,** also inside a multi-line string, and Markdown's two-space line break.
  - **The window is not kept across restarts,** nor its size or page.
- **Soft wrap and the minimap (ADR 0006, amended 2026-11-15):**
  - **A wrapped line's rows are estimated until it is drawn** (its chars at one width, a tab as one char). Lines far off screen may take a different number of rows once they show, and the scroll bar shifts a little as they do.
  - **Home and End go to the line's start and end,** not the screen row's.
  - **An edit makes every line below it be counted again,** about 2 ms a keystroke at 100,000 lines (STATUS).
  - **Screen readers get each line as one row,** wrapped or not.
  - **The minimap has one row per line,** wrapped or not, and draws lines not lexed yet in the text's colour, so far below what was on screen it is mostly grey. It shows no selection, find match or problem marks.
  - **The minimap costs about 1 ms a frame** while it is on (STATUS).
- **Each session write copies the full text of every unsaved buffer on the UI thread.**
  - The file write itself runs on a background thread. A write happens at most every 2 s while something changes.
  - Not measured. A very large unsaved file could cost a few milliseconds per write.
  - Fix: copy only buffers whose revision changed since the last write.

## Atoma Code Discord Rich Presence (ADR 0024)

- **A Discord that never answers holds the presence worker for good** (`presence.rs`, `set_activity`): std gives a pipe's read no time limit. The window is not held; the card stays as it was until the app closes. Fix: overlapped I/O on Windows, a read timeout on the Unix socket, if a hung Discord is ever seen.
- **A Discord restarted while nothing changes in the app shows no card** until the next change of the folder, the file or the caret (`presence.rs`, `work`). Fix: a ping every few minutes.
- **The `origin` remote is read once,** when the folder's git starts (`git.rs`, `Done::Remote`). A remote added or changed later shows at the folder's next open.
- **View Repository guesses the web address from the remote:** `https://host/path` without `.git`. It is right for GitHub, GitLab, Bitbucket and Codeberg remotes [their address scheme; not tried on each], and wrong for a host whose ssh name differs from its web name, or a self-hosted server on another web port.
- **At most one update every 15 s:** a file switched to and away within that time may never show. The limit is from Discord's older RPC pages; today's documentation names none [U].
- **The pictures are the owner's to upload** to the Discord application (ADR 0024 decision 7). Until they are, the card has no pictures, and a language added to `icons.rs` later needs its picture uploaded too.
- **Only Windows was run against Discord.** macOS and Linux compile in CI and look for the socket in `XDG_RUNTIME_DIR`, `TMPDIR`, `TMP`, `TEMP` and `/tmp`; a Discord installed as a Flatpak or Snap puts it elsewhere.

## AtomaCode agent window, from Claude Code+ (ADR 0025)

- **A fork starts a new agent session.** ACP has no fork or rewind, so a fork, Edit and resend and a side chat send the conversation so far as text with their first message. The agent sees a summary of the tool calls, not their output. Revert files to here puts files back but can't make the agent forget the turns.
- **Automations run only while Atoma Code is open on the folder,** and only with the agent picked for new threads when they were made. Runs missed while it was closed become one run when the folder opens again, if a run is due by then.
- **Subagents are found by the tool's title** (`Task`, `Agent`, as claude-agent-acp names them). Another agent's subagents don't show in the strip.
- **Search in the Tasks column looks at titles, agents and states,** not inside threads that aren't open.
- **Commit all stages every change in the folder,** not only the thread's. A worktree thread's changes reach the folder's git after Apply to folder.
- **No OS notification:** a thread that needs you flashes the taskbar button only.

## AtomaCode agent window, the rest of Claude Code+ (ADR 0026)

- **Remote access is plain HTTP.** Anyone who can watch the network can read the address's token. No HTTPS, no QR code.
- **Computer use sees the primary monitor only,** and App Snap pictures a window as it shows on the screen: whatever covers it shows too.
- **The browser is a native view over the agent window,** found by the window's title. egui menus and sheets can't draw over it, and it hides on the other pages. It needs WebView2, which Windows 10 and 11 have through Edge.
- **Toasts need the installed shortcut** (its AppUserModelID). A build run from `target` flashes the taskbar only.
- **Auto-fix CI reads GitHub every 2 minutes** while one is on, and only while Atoma Code is open on the folder.
- **Usage shows what each agent reported** for its session; an agent that reports no cost shows a dash, and a reloaded session may start its count again.
- **Today's recap shows the last answer only for live threads;** earlier ones show their title.

## The agent window needs a hidden helper window (eframe 0.37)

eframe draws an immediate viewport only from its parent's frame, and skips that frame when the parent and every viewport drawn from it count as hidden. It learns that a drawn viewport is no longer minimized only by drawing it, so two minimized windows never start again when only the child is restored. `App::agent_window` keeps a 1 by 1 window that is never shown to hold the frame open. Take it out when eframe refreshes its viewports' state before that check; not reported upstream yet.

## Agent window: what the persona review left (ADR 0029)

No F6 between the window's regions, no Up and Down in the thread search, and no key for the model menu. Find outlines the matching item but doesn't highlight the words. An Undo this part on a file that isn't open in a tab can't be undone. The Code column's find also moves the main editor. Text size follows the zoom only. One side-by-side pane. A hub's coordinator hears from its workers by message but shows Done while they run.
