# ADR 0021: Run, build, test and debug

- Status: **accepted** 2026-11-14 for the scope. The owner asked whether AtomaCode had "everything developers may need" for running and compiling code, was given seven gaps, and said to build all seven. The choices inside each decision are the implementer's, for the owner to overturn; each is marked [choice].
- Date: 2026-11-14
- Decided by: project owner (scope); implementer (the choices marked so)
- Context:
  - Tasks (ADR 0018) need a hand-written `.atomacode/tasks.toml`. A freshly opened Cargo or npm project has no Build and no Run.
  - Nothing runs the open file.
  - Problems are read once, when a task ends, so a watch build never reports. One task chain runs at a time. A task takes no environment and asks nothing.
  - **Format document** runs a named formatter only; a language server's own formatting is not used.
  - There is no test runner and no debugger. ADR 0018 decision 1 put DAP out of v1, because no adapter exists for rustudio's Luau.
- Markers: [V] verified (measured, or read from a tool's real output); [U] unverified; [H] hypothesis.
- This ADR grows one decision per part of roadmap M15. A part not built yet has no decision here.

## Decision

1. **A folder's own build files give tasks, with no `tasks.toml`** (M15a). `tasks::detect` reads the folder's root only.

   | File in the root | Tasks | Default (Ctrl+Shift+B) | Run (F5) | Matcher |
   | --- | --- | --- | --- | --- |
   | `Cargo.toml` | `cargo build`, `run`, `test`, `check`, `clippy`, each with `--message-format=short` | `cargo build` | `cargo run` | `rustc` |
   | `package.json` | one per script: `<manager> run <script>` | `build` | `start`, else `dev` | `tsc` when the script's text names `tsc`, else `generic` |
   | `go.mod` | `go build ./...`, `go run .`, `go test ./...`, `go vet ./...` | `go build` | `go run` | `go` |
   | `CMakeLists.txt` | `cmake configure` (`-S . -B build`), `cmake build` (after configure) | `cmake build` | none | `generic` |
   | `*.sln`, `*.csproj`, `*.fsproj`, `*.vbproj` | `dotnet build`, `run`, `test` | `dotnet build` | `dotnet run` | `tsc` |
   | `Makefile`, `makefile`, `GNUmakefile` | `make`, and `make <target>` per target | `make` | `make run`, when there is a `run` target | `generic` |

   - **The package manager** is the one whose lock file is in the folder (`pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`); npm otherwise. Package scripts run through the user's shell, because on Windows `npm`, `pnpm` and `yarn` are scripts that only a shell finds by their bare name [V: on the development machine `npm` resolves to `npm.ps1`].
   - **Limits:** at most 30 scripts and 30 Makefile targets. A script whose name would need quoting is left out.
   - **Order and roles:** the folder's own tasks come first, then tasks offered by extensions (ADR 0020 decision 10), then the detected ones. A detected task whose name is taken is left out. A detected task is the default or the run task only when no task before it is. With several build systems in one folder, the first row of the table above wins [choice].
   - **Trust:** detected tasks run programs the folder names (a `package.json` script is any command line), so they are behind the same trust gate as written tasks (ADR 0018 decision 4).
   - **New matcher names** for `problem_matcher`, also usable in `tasks.toml`:
     - `rustc`: `path:line:col: severity[code]: message`, the short format [V: read from `cargo check --message-format=short`, cargo on the project's toolchain];
     - `tsc`: `path(line,col): severity CODE: message`, which is also MSBuild's shape [U: the `dotnet build` line is from its documentation; no .NET SDK is on the development machine];
     - `go`: `path.go:line:col: message`, the column optional; every finding is an error, since the tools name no severity [U: no Go toolchain on the development machine].
     - `generic` now also takes a `[code]` after the severity.
   - **More build systems (owner, 2026-11-15: "running/compiling support for all languages").** Each is known by one file in the root and gives fixed command lines, with the `generic` matcher. They come after the rows above, in this order:

     | File in the root | Tasks | Default | Run |
     | --- | --- | --- | --- |
     | `pom.xml` | `mvn compile`, `mvn test`, `mvn package` | `mvn compile` | none |
     | `build.gradle`, `build.gradle.kts` | `gradle build`, `gradle run`, `gradle test` | `gradle build` | `gradle run` |
     | `build.zig` | `zig build`, `zig build run`, `zig build test` | `zig build` | `zig build run` |
     | `Package.swift` | `swift build`, `swift run`, `swift test` | `swift build` | `swift run` |
     | `mix.exs` | `mix compile`, `mix run`, `mix test` | `mix compile` | `mix run` |
     | `pubspec.yaml` | `dart run`, `dart test`, `dart analyze` | none | `dart run` |
     | `build.sbt` | `sbt compile`, `sbt run`, `sbt test` | `sbt compile` | `sbt run` |
     | `stack.yaml` | `stack build`, `stack run`, `stack test` | `stack build` | `stack run` |
     | `dune-project` | `dune build`, `dune test` | `dune build` | none |
     | `shard.yml` | `shards build`, `crystal spec` | `shards build` | none |
     | `xmake.lua` | `xmake`, `xmake run` | `xmake` | `xmake run` |
     | `MODULE.bazel` | `bazel build //...`, `bazel test //...` | `bazel build //...` | none |
     | `build.xml`, `Rakefile`, `SConstruct`, `build.ninja` | `ant`, `rake`, `scons`, `ninja` | that one | none |

     - **A project's own Gradle is used when it brings one:** `gradlew.bat` on Windows, `gradlew` elsewhere, in the root. The task keeps the name `gradle build`.
     - **None of these tools was run** [U]: the command lines are from each tool's documentation, and none is on the development machine. Maven has no run task because it has no standard one.
   - **A program that is a batch file is called from PowerShell (2026-11-15).** On Windows `mvn`, `gradle`, `sbt`, `mix`, `kotlinc` and npm's tools are `.cmd` or `.bat` files, which Windows can't start as a program with an argument list. `tasks::spec` gives such a task to PowerShell as `& 'file' 'arg' …`, each word in single quotes, so no argument is read as PowerShell. The user's own shell is used when it is PowerShell; with `cmd` as the shell, `pwsh` or `powershell` is found on `PATH`. This holds for every task with a `program`, also one in `tasks.toml`, where such a program failed to start before [V: a test runs a `.cmd` file with an argument that has a space].
2. **Run (F5) and the header buttons** (M15a).
   - **`run = true`** is a new optional key of a task in `tasks.toml`: the task F5 runs. It is the counterpart of `default`.
   - **The Run command** (`run`, F5, in the Run menu):
     1. runs the folder's run task, when there is one;
     2. otherwise saves the open file and runs it with its interpreter, in the file's own folder: `.py` (python, else python3), `.js` `.mjs` `.cjs` (node), `.go` (`go run`), `.sh` (bash, else sh), `.ps1` (pwsh, else powershell), `.rb`, `.php`, `.pl`, `.lua`, `.luau`;
     3. otherwise says in the status bar that there is nothing to run, and how to name a run task.
   - **A lone file runs with no folder open.** The user opened that file and pressed Run, which is the same act as running it in a terminal; the trust gate guards what a folder brings with it (ADR 0007), and no folder is open [choice].
   - **`BUILD` and `RUN` buttons** sit in the header, left of `AGENT`, with their keys in the tooltips.
   - **Changed 2026-11-15 (owner: "running/compiling support for all languages"): a lone file of 46 kinds runs, 38 by a tool and 8 compiled first.** This replaces step 2's list.
     - **A table in `tasks.rs`** (`LANGS`) gives each language its file endings and its command lines, in the order they are tried. The first whose program is on `PATH` is used.
     - **A tool that runs the file itself** (one step): Python (`python`, `python3`, `py`), JavaScript (`node`, `bun`, `deno run`), TypeScript (`tsx`, `bun`, `deno run`, `node`), Go (`go run`), shell (`bash`, `sh`; `zsh`; `fish`), PowerShell, batch files (`cmd /d /c`), Ruby, PHP, Perl, Lua (`lua`, `luajit`), Luau (`luau`, `lune run`), R (`Rscript`), Julia, Dart, Swift, Kotlin scripts, Scala (`scala-cli run`, `scala`), Groovy, Elixir, Erlang (`escript`), Haskell (`runghc`), OCaml, F# scripts (`dotnet fsi`), Clojure (`clojure -M`, `bb`), Common Lisp (`sbcl --script`), Racket, Tcl, AWK, Nim (`nim r`), Zig (`zig run`), Crystal, Odin, D (`rdmd`, `dmd -run`, `ldc2 -run`), Java (`java File.java`, JDK 11 on) and C# (`dotnet run File.cs`, .NET 10 on).
     - **A compiler, then the program it built** (two steps; the second starts only when the first ended well): C (`gcc`, `clang`, `cc`, `zig cc`, `cl`), C++ (`g++`, `clang++`, `c++`, `zig c++`, `cl /EHsc`), Rust (`rustc --error-format=short`, with the `rustc` matcher), Kotlin (`kotlinc` to a jar, then `java -jar`), Fortran (`gfortran`), Pascal (`fpc`), COBOL (`cobc -x`) and CUDA (`nvcc`).
     - **What a compiler writes goes to the temp folder,** `atomacode-run/<hash of the file's path>/`, not beside the source [choice]. Both steps run in the file's own folder.
     - **Build (Ctrl+Shift+B) on a lone file** runs its compiler alone. In a folder it is tried when the folder has no build task. A file that is not compiled says `{name} needs no build: Run runs it.`
     - **No tool installed:** nothing starts, and the status bar names what is missing: `To run {name}, AtomaCode needs gcc, clang, cc, zig or cl on PATH: none was found.` Before, the task started and failed in its terminal.
     - **Endings with two common meanings are left out** [choice]: `.v` (V and Verilog), `.cl` (Common Lisp and OpenCL), `.pp` (Pascal and Puppet), `.sc` (Scala and SuperCollider).
     - **A path that a batch file would misread is refused.** When the tool is a batch file (`kotlinc.bat`), its arguments pass through cmd.exe: a path with `& | < > ^ % !` in it is not run, and the status bar says to rename it.
     - **Verified** [V, 2026-11-15, the development machine]: `rustc` builds and runs a file, and a mistake in it stops the chain at the compiler with the problem read (a test). Run by hand: `node` 24.22 on a `.js` and a `.ts` file, `python` 3.15 and `py`, `perl`, `powershell -NoProfile -File`, `cmd /d /c`. **Every other command line is from the tool's documentation and was not run** [U]: none of those tools is on the machine. `dotnet run File.cs` was not run either (the machine has the .NET runtime without the SDK).
   - **Changed 2026-11-16 (user study, beginner-1): a Microsoft Store app alias is the last resort.** On Windows, a python.org Python installed without "Add to PATH" leaves the Store's `python` stand-in in `%LOCALAPPDATA%\Microsoft\WindowsApps` first on `PATH`, and F5 ran it before trying `py`.
     - **`tasks::pick`** chooses a tool for Run, and the Python for the debugger (decision 7) and pytest (decision 6) through `tasks::python`: the first of the command lines whose program is found and is not a possible stand-in, else the first stand-in found. A possible stand-in (`tasks::stand_in`) is a `python` or `python3` found in that folder; `py` never is. The folder is compared by its start, ignoring case, from the `LOCALAPPDATA` variable; off Windows nothing is passed over. For Python the order is `python` or `python3` from outside the folder, then `py` from anywhere, then a `python` or `python3` from the folder. Debug and pytest now also try `py` (`py -m debugpy.adapter`, `py -m pytest`); before they tried `python` and `python3` only.
     - **Every other program keeps the first-found order,** in the folder or not.
     - **Not refused:** a Python installed from the Store lives in the same folder. When it is all there is, F5 runs it and the status bar says once a session: `The python on your PATH may be the Microsoft Store's installer stand-in. If the terminal says Python was not found, install it from python.org and tick "Add python.exe to PATH".` The note is also added to the message the run fails with (`tasks::Runner::note`), because the stand-in exits at once.
     - **Corrected 2026-11-16 (review of the change above):** the first version passed over every program found in the folder, for every language, with the reason "no other tool of it is known to have a Store alias". That was wrong: PowerShell 7 from the Store is a `pwsh` alias there, so F5 on a `.ps1` file would have run Windows PowerShell 5.1 instead. python.org's Python install manager also puts `python`, `python3` and `py` in that folder; the first version then ran its `python` (which works) with a false stand-in note. And the note was shown only until the next frame: the stand-in exits with code 9009 at once [the review's report; not run here], and `Task Run a.py failed with code 9009` replaced it, while the once-a-session flag was already set. Now only `python` and `python3` are passed over, `py` in the folder counts as found, and the note ends the failure message.
     - **The alias is not read** [choice]: telling the stand-in from a real Store Python would mean reading its reparse data, which needs `unsafe` Windows calls. A task of the user's that names `python` is not changed.
     - [V, 2026-11-16, the development machine] Rust's `Path::is_file` is true for an app execution alias (`WindowsApps\store.exe`), so `PATH` lookup finds one. The machine has no `python` alias: the stand-in itself was not run [U].
3. **Format document falls back to the language server** (M15b).
   - **Order:** a formatter named for the file wins: StyLua for Luau (ADR 0012 decision 10), or an extension's formatter (ADR 0020 decision 3). With none, AtomaCode asks the file's language server (`textDocument/formatting`), when the server says it formats [choice: a named formatter is the user's explicit pick, so it comes first].
   - **Options sent:** the file's own indentation, as `editing::indent_unit` reads it: `insertSpaces` and `tabSize` (2 or 4 spaces; 4 for a tab). A server with its own style file (rustfmt, gofmt, prettier) ignores them.
   - **The edits** go in as one undo step, like a rename in one open file.
   - **A stale answer is dropped.** The server's edits are positions in the text it was sent. If the buffer changed before the answer came, nothing is applied and the status bar says to format again.
   - **Not built:** format on save, and formatting a selection (`textDocument/rangeFormatting`).
   - **Amended 2026-11-21 (user study item lang-05): format on save uses the language server too, and HTML, CSS and JSON format.**
     - **The faults:** the HTML, CSS and JSON servers of vscode-langservers-extracted offer `documentFormattingProvider` only when `initialize` carries `initializationOptions.provideFormatter = true`; Atoma Code sent no `initializationOptions`, so Format document said `There is no formatter for index.html.` [V: with the real servers, version 4.10.0, formatting is not offered without it and is offered with it; Helix's `languages.toml` sets the same option for all three, checked 2026-11-21]. And `[format] on_save` ran a named formatter only.
     - **`initializationOptions`:** a known server's or an extension's entry may carry `initializationOptions` (ADR 0020 decision 3, amended 2026-11-21), and `[lsp.<name>]` may have an `initialization_options` table; it is sent in `initialize` when set. The built-in list sets `{"provideFormatter": true}` for `html`, `css` and `json`.
     - **`insertFinalNewline`** is now sent too: true when the file ends with a line break. Without it those servers drop the file's final line break [V, the same real servers].
     - **Format on save:** with `on_save` on, Ctrl+S on a file with no named formatter asks its language server, when it formats, and saves when the answer's edits are in. The disk check comes first, as before. The save does not wait more than 1.5 s [choice]: then it saves what is on screen, cancels the request (`$/cancelRequest`) and says `Saved without formatting: {server} didn't answer in time.` Typing during the wait cancels the format the same way and saves the text as it is then. A server's error, a null or empty answer, or a server that isn't started (missing, waiting for trust) saves unformatted, at once or when the answer comes. A server that crashes during the wait saves after the 1.5 s. A second Ctrl+S on the same file while it waits does nothing; Ctrl+S on another file saves the waiting one at once. Auto-save and Save all never format.
     - **Fixed in review, 2026-11-21:** the `didn't answer in time` words are set only when the save worked; before, a write that failed after the deadline (a read-only or locked file, a full disk) had its error replaced by them. When the disk couldn't be read for its check, the save's own note stays and `Not formatted: {server} didn't answer in time.` follows it. The disk check before the format runs only when a format will run (the file's own formatter, or a ready server that offers formatting); a file nothing formats is read once, by the save.
4. **Tasks that keep running** (M15c). This replaces two consequences of ADR 0018: "matching runs once, at exit" and "one task chain runs at a time".
   - **Problems are read while a task runs.** A started step with a problem matcher is watched: while its terminal's output changes, the output is matched again, at most once a second, and once more when the step ends. This holds for a waited step (a long build shows its first errors early) and for a `background` step (a watcher or a server), which ADR 0018 never matched.
   - **`problems_after`** is a new optional key of a task: a regex. A line that matches starts a new build, and problems are read from the output after the last such line. Without it a watching task's old errors stay, because its scrollback keeps every build. `^` and `$` mean a line's ends. Example for `tsc --watch`: `problems_after = "Starting (incremental )?compilation"` [U: the two lines are from tsc's documentation; tsc is not on the development machine].
   - **Several chains run side by side.** Each chain's steps still run in order. The same chain can't be started twice; a second start says the task is already running. Two chains that share a dependency each run it.
   - **`env`** is a new optional key of a task: a table of environment variables, added to AtomaCode's own for that task's process. An extension's offered task shows its `env` in the line the user allows (ADR 0020 decision 3).
   - **`${input:Label}`** in a task's `command`, `program`, `args`, `cwd` or `env` values: before the chain starts, AtomaCode asks for each label once, in the palette, with the label as the hint and the last answer already typed. Esc cancels the chain. An answer is put in as typed; in a `command` it becomes part of a shell line, so it is the user's own shell text [choice: no quoting is added, as a shell line can't be quoted for every shell].
   - **`${file}`** in the same places is the open file's path. A task that names it does not start with no file open. This is how a folder gives F5 an interpreter that is not on decision 2's list.
   - **Amended 2026-11-18 (user study item lang-13): `${file}` in a `command` is one quoted word for the shell that runs it.** It was put in raw, so a path with a space broke the task and a file named `a';calc;'.py` ran code in PowerShell. Now `tasks::fill` marks the path and `tasks::spec`, which knows the shell, quotes it: PowerShell (`pwsh` and Windows PowerShell 5.1) in `'…'` with `'` and the typographic single quotes doubled, and `& ` in front when the line starts with it; cmd in `"…"`, refusing a path with `"`, `%`, `!` or a line break, as cmd can't keep those in a word; fish in `'…'` with `\` and `'` escaped; any other shell (sh, bash, zsh) in `'…'` with `'` as `'\''`. Quotes the user put right around it (`'${file}'`, `"${file}"`) are dropped, so they don't double. In `program`, `args`, `cwd` and `env` it stays the raw path: it is one argument there already. `${input:Label}` answers are unchanged: still the user's own shell text [choice, as above]. cmd is now started as `cmd /d /s /c "line"`, and the terminal passes that line as it is (`terminal::cmd_reads_line`): escaped as a C program's argument, as before, each `"` in the line got a `\` that cmd doesn't read [V: the real-shell test fails without it].
   - **Amended 2026-11-19 (lang-13, after its review): inside the user's own quotes, `${file}` is text of that string, not a second quoted word.** The first version quoted it the same way everywhere. So `cp "${file}" "${file}.bak"` gave a target name with the quote signs in it (`"'/p/a b'.bak"` in sh; under cmd the quotes cancelled and the path split at its space), and `echo "Running ${file}"` printed the quotes. Now `tasks::spec` reads the line up to each path, minding each shell's escape sign, and writes the path for where it stands. Outside quotes it is one quoted word, as before. In the `"…"` of sh, bash and zsh it gets `\` before `\ " $` and the backtick; in their `'…'`, `'` becomes `'\''`. In PowerShell's `"…"` it gets a backtick before the backtick, `$` and each double quote, the typographic ones too; in its `'…'` each single quote is doubled. In fish's `"…"` it gets `\` before `\ " $`; in its `'…'`, `\` before `\` and `'`. In cmd's `"…"` it goes in as it is: the `"`, `%` and `!` cmd can't keep are refused already. `$(` inside quotes is read as outside them until its `)`. Quotes right around the placeholder are still dropped, but only when they are a real pair for that shell: in PowerShell `'${file}''` is not, as `''` is a quote inside the string. cmd has no single quotes, but `'${file}'` is dropped there too, as a line may be written for sh. Not read: here-strings, comments, sh's backticks and `$'…'` [choice: rare in a task line]. The test runner's Node line (`npx <runner> <file>`) now marks its file the same way (`tasks::file_word`), so a test file under `src/my tests/` is one word and its name can't run code. A batch program's refusal shows the argument's line breaks as `⏎`, as the status bar is one line.
   - **Amended 2026-11-18 (lang-13): a program that is a batch file is refused an argument with `& | < > ^ % !` or a line break** in `tasks::spec`, for every task: written, detected, offered by an extension, Run's and the test runner's. cmd.exe runs a batch file and reads those signs in its arguments even inside PowerShell's quotes (the "BatBadBut" class). The message names the batch file and the argument. Run's own check for a file's path (decision 2) stays, with its message about renaming the file.
   - **`tasks::Runner`** holds the running chains and the watched steps, apart from the app, so a test drives it with real terminals.
   - **Cost** [V: `bench_task_problems`, release build, development machine, while another build was running on it]. One reading of a full scrollback (10,042 lines) on the UI thread:
     - reading the text: 8.3 ms median, 12.1 ms max (15.8 ms median before `Terminal::all_text` stopped at each row's last used cell);
     - matching, one line in 100 a problem: 2.5 ms median, 4.0 ms max;
     - matching, every line a problem: 17.6 ms median, 34.5 ms max without a limit.
   - **A running task's reading stops at 1,000 problems** (`tasks::LIVE_MAX`), which holds the worst case at 2.2 ms median, 3.4 ms max for the matching. The reading when the task ends has no limit, as before this ADR.
   - **So the cost is about 11 ms once a second** per running task with a matcher whose output changed and whose scrollback is full; a short output costs in proportion. It is on the UI thread [choice: a worker thread would have to hold the terminal's lock for the same time, which stalls the same frame].
5. **The terminal: links after `cd`, and the mouse** (M15d).
   - **A link the start folder doesn't have is looked for in the folder.** Ctrl+Click on a relative `path:line` first resolves from the folder the terminal started in, as before. When that is not a file, AtomaCode looks in the open folder's file index for the files whose path ends with the printed path (whole path parts; `./` and `../` in front are dropped; `\` and `/` are the same, and so is letter case on Windows).
     - One file: it opens at the line.
     - Several: the status bar says how many, and nothing opens.
     - None, or a word with no `.`, `/` or `\` in it: nothing happens, as before.
   - [choice] **The shell's current folder is not tracked.** The ways to learn it are a shell integration script (OSC 7, which Windows PowerShell and cmd don't send unasked) or reading another process's memory. The search needs neither and works for every shell, at the price of the "several" case.
   - **A program that asks for the mouse gets it** (vim, htop, a pager): presses, releases, drags, moves and the wheel are sent in xterm's protocol, in the SGR encoding when the program asked for it and the old one-byte encoding otherwise. **Shift held keeps the terminal's own behaviour:** Shift+drag selects, and Ctrl+Shift+Click opens a link. This is xterm's rule.
   - **The wheel on the alternate screen** (a pager or an editor that did not ask for the mouse) sends Up and Down arrow keys, when the program left that mode on (DECSET 1007, on by default). There is no scrollback there to scroll.
   - **At most 20 wheel steps per frame** are sent, so a flick can't flood the program.
   - **Windows 10 as installed does not pass the request on** [V: measured on Windows 10 19044 with a real shell]. Its own ConPTY handles `DECSET 1000` and the alternate screen itself and tells the terminal nothing. So on that system the mouse and the pager wheel behave as before this decision. `alacritty_terminal` loads a newer `conpty.dll` when one is beside the program [V: read in its source]; bundling Microsoft's `conpty.dll` and `OpenConsole.exe` is left to the owner, as a new dependency.
6. **The test runner** (M15e).
   - **Three commands:** the test at the caret (F6), the tests in this file (Shift+F6), and all the folder's tests (Ctrl+Shift+F6), in the Run menu and the palette [choice: the keys].
   - **A run is a task** (`tasks::Runner`): it has a terminal tab, its compiler errors go to Problems through the task's matcher, and it runs beside other tasks. The file is saved first. The trust gate applies as for tasks; a lone file with no folder open may run its own tests, as with Run (decision 2).
   - **The tool** comes from the folder's build files for "all" (Cargo, then Go, then Python, then Node), and from the file's ending for a file or one test:

     | Tool | All | A file | One test |
     |---|---|---|---|
     | Cargo | `cargo test --no-fail-fast --message-format=short` | adds `-p <package>` from the nearest `Cargo.toml`, then `--test <name>` for `tests/<name>.rs`, `--bin <name>` for `src/bin/`, or the module path (`geo::shapes` for `src/geo/shapes.rs`) as the filter | the test's name as the filter |
     | Go | `go test -v ./...` | `go test -v ./<dir>` | adds `-run ^Name$` |
     | pytest | `python -m pytest -v` | adds the file | adds `file::Class::test` |
     | Node | the package's `test` script, else `node --test` | `npx vitest run`, `npx jest` or `npx mocha` with the file when the package names one of them; else `node --test <file>` | adds `-t "name"` (`-g` for mocha; `--test-name-pattern=` for node) |

   - **The tests of a file** are found by reading its text: `fn` after a `#[test]`-like attribute; `func Test…(`; `def test…` at the top level or in a `class Test…`; `it('…')` and `test('…')`.
   - **Results** are read from the run's output while it runs, with the task's readings (decision 4): each test's outcome, and for a failure the place and the first line of the message when the tool prints them.
     - **Gutter:** a mark beside each test the last run named, on the line of its declaration: a tick (passed), a cross (failed), a ring (skipped). The shapes differ, so colour is not the only sign.
     - **Problems:** each failure with a place, under the source `tests`.
     - **Status bar:** `Tests: 5 passed, 2 failed, 1 skipped` when the run ends.
   - **A result is matched to a file's test by name:** the same name, or a longer one that ends with `::name`; for Rust, results under the file's own module path come first.
   - **Verified** [V]: cargo's and node's output formats are the real output of `cargo test` and `node --test` (v24) on small projects on the development machine. Go's and pytest's are from their documentation [U]; vitest's, jest's and mocha's marks are from memory [U].
   - **Verified end to end** [V]: an ignored test runs real `cargo test` (all, and one test in a `tests/` target) and real `node --test` (a file, and one test) through the tasks runner in a real terminal 80 columns wide, and reads the results back. Its first runs found two faults in reading a task's output, both older than this decision and both fixed with it:
     - **Windows' ConPTY wraps long lines and doesn't mark the wrap,** so every long line reached the matchers cut in two. On Windows the reader now takes a row filled to its last cell, or to one short of it, to go on in the next row (`terminal::grid_text`). It is a guess: KNOWN_ISSUES has its limits.
     - **A task that ended within a frame was read before its last output was in the grid:** the exit is reported before the pipe is read to its end. The runner now waits for the terminal's own end signal (`Terminal::ended`).

7. **The debugger** (M15f; research 0011). This changes ADR 0018 decision 1 for the languages that have a debug adapter. Luau in rustudio still has none, and stays without a debugger.
   - **A DAP client** (`dap.rs`) speaks to one adapter over the adapter's standard streams, with `rpc::Connection`'s framing. The first cut is the smallest useful one: launch (no attach); line breakpoints; continue, step over, step in, step out, pause, stop; the call stack, scopes and variables of the stopped thread; the program's output; expressions in the shown frame.
   - **Adapters are programs found on `PATH`, as language servers are** (ADR 0020 decision 4). Nothing is downloaded or bundled:
     - a native program: `lldb-dap`, else `gdb --interpreter=dap`;
     - a Python file: `python -m debugpy.adapter`, with the Python on `PATH` (chosen as Run chooses it since 2026-11-16, decision 2).
   - **What gets debugged** (`debug::plan`), the first that applies:
     1. `.atomacode/launch.toml`: `program` (required), `args`, `cwd`, `env`, `build` (a task to run first) and `adapter` (`lldb-dap`, `gdb` or `debugpy`);
     2. the open file, when it is a `.py` file;
     3. a Cargo package: `target/debug/<package name>`, after the detected `cargo build` task (decision 1) ended well.
   - **The trust gate applies,** as for tasks: the adapter runs the folder's program.
   - **Keys** [choice]: Start debugging Ctrl+F5 (F5 stays Run, decision 2, and continues a stopped program); Stop Shift+F5; Step over F10; Step in F11; Step out Shift+F11; Toggle breakpoint F9.
   - **Breakpoints** are set with F9, or with a click in the strip left of the line numbers. The gutter shows a filled circle; the line the program is stopped at has an arrow and a tinted band. They live for the run of AtomaCode and are kept by line number.
   - **The Debug tab** is the bottom panel's fourth tab (ADR 0008 decision 4 planned it): the state and the controls in its header, then the call stack, the variables as a tree that fetches a variable's parts when it is opened, and a console with a line for expressions.
   - **No `runInTerminal`:** the adapter starts the program, and its output comes to the console. A program that reads standard input can't be debugged yet.
   - **Delve (Go) is left out:** it speaks over TCP only (research 0011), and the connection here is the adapter's standard streams.
   - **Verified** [V]: a real session with debugpy 1.8.22 on Python 3.15 (an ignored test): a breakpoint is hit, the call stack and the locals are read, a step moves one line, an expression is evaluated, a list opens to its items, and the program ends with its exit code. `lldb-dap` and `gdb` were not run: neither is on the development machine [U].

## Consequences

- F5 is taken by Run. A terminal program that wants F5 does not get it while AtomaCode's shortcuts win (KNOWN_ISSUES, terminal).
- Detection reads the root only: a workspace member opened as its own folder is detected; a build file one level down is not.
- `cargo run` in a workspace with several binaries fails with cargo's own message; the fix is a written task with `run = true`.
- The table of languages is fixed in the code. A language not on it needs a task.
- A C, C++ or CUDA program in several files of one folder is built from all of them (2026-11-15, the owner's word): the file with `main(` comes first, then every other file of the language in that folder with no `main(` of its own. F5 in a helper file builds the folder's one program. With two programs in a folder, each is built with the helpers. Files in other folders, headers' own sources elsewhere, and a Java or Kotlin file that needs a class path still need a build file or a task. Microsoft's `cl` writes its object files into the build folder (`/Fo:{dir}`).
- What a lone file's compiler writes stays in the temp folder until the system clears it.
- Python's and Node's error traces don't have the `path:line:col: severity` shape, so a run file's errors reach Problems only for tools that print it. The terminal's links still open the place.
