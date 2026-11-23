<p align="center"><img src="ide/atomacode/assets/mark-128.png" width="96" alt="Atoma Code logo"></p>

# Atoma

Atoma is a Rust project with two parts:

- **Atom**, a systems programming language. It is at the design stage: the [language specification](docs/LANGUAGE_SPEC.md) is a 0.1 draft, and there is no compiler, VM or runtime yet.
- **Atoma Code**, a native code editor with AI agents built in. It is usable today and in pre-1.0 development. It lives in [`ide/atomacode`](ide/atomacode).

Atoma Code came first so that the language has an editor when it arrives. It does not support Atom yet.

## What Atoma Code does

- **Editing.** A code view on a rope: multiple carets, column selection, folding, a minimap, soft wrap, bracket matching and auto-close, comment toggling, find and replace with regex, project-wide search and replace, Go to file, Go to line, and Go back and forward.
- **Safe saves.** A save never overwrites a change made on disk by another program; Atoma Code asks first. Unsaved text and open tabs survive a restart (hot exit).
- **Languages.** Built-in colours for Luau, JSON, Markdown, YAML, TOML, Python, JavaScript, TypeScript, Rust, Go, C, C++, C#, Java, HTML, CSS and shell. A language server client (completion, hover, signature help, go to definition, references, rename, code actions, symbols, diagnostics) starts 13 known servers when they are installed, and offers the install command, or where to get it, when one is missing. luau-lsp ships with the installers.
- **Run, build, test, debug.** F5 runs the current file in many languages. Tasks are detected from Cargo, npm, Go, CMake, .NET, Make, Maven, Gradle and more, or written in `.atomacode/tasks.toml`. A test runner for Cargo, Go, pytest and Node marks results in the gutter. A debugger uses debugpy, lldb-dap or gdb from your `PATH`.
- **Terminal and git.** Terminal tabs run your own shell. Git goes through your own `git`: stage and commit, stage or discard a hunk, blame, diff, branches, pull, push and merge conflicts.
- **Extensions.** Grammars, colour themes, snippets and problem matchers from VS Code-format extensions, found on Open VSX or installed from a `.vsix`. Extension code never runs.
- **Agents.** A separate agent window runs AI coding agents over the Agent Client Protocol: Claude Code, Codex, Gemini CLI, or any ACP command. Several threads run at once. Each turn's changes can be reviewed and undone (checkpoints are kept as hidden git refs), and a thread can work in its own git worktree. Atoma Code also serves its own tools to agents as an MCP server. You need the agent's own program and account; Atoma Code has no AI of its own.
- **Workspace trust.** In a folder you haven't trusted, Atoma Code runs none of the folder's programs: no tasks, tests, debugger, git, or language servers that can run its code.
- **Settings.** Plain TOML files, per user and per folder, with a Settings window over them. Light and dark themes, rebindable keys, and a command palette (Ctrl+Shift+P) with every command.
- **rustudio projects.** rustudio is a Rust rewrite of Roblox Studio by the same author; it is not public yet. For its projects, Atoma Code shows the instance tree from `sourcemap.json` and listens on a loopback socket for rustudio's Output ([protocol](docs/RUSTUDIO_LINK.md)). Everything else works without it.

## Platforms

| OS | Status |
|---|---|
| Windows 10 (19044 or later), x64 | Developed and tested here. |
| macOS 11 or later | The build script makes a `.dmg`. Not tested by hand. |
| Ubuntu 22.04 or later | The build script makes a `.deb`. Not tested by hand. |

The agent window's browser (WebView2), computer use, App Snap, notifications and keep-awake work on Windows only.

## Install

No release has been published yet, so for now build Atoma Code from source (below).

The CI workflow (`.github/workflows/installers.yml`) builds an installer for Windows, macOS and Linux on each push to `main`, installs it, smoke-tests it and uninstalls it, and keeps the installers as the run's artifacts. A version tag attaches them to a GitHub release.

## Build from source

You need Rust 1.95 or later (stable). On Windows, Rust's MSVC toolchain needs the Visual Studio Build Tools with the C++ workload. On Linux, install the packages CI uses:

```sh
sudo apt-get install libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libegl1-mesa-dev
```

Then build and run:

```sh
cargo run -p atomacode
cargo run -p atomacode -- path/to/folder
```

A build from source uses `luau-lsp` from your `PATH` for Luau, and on Windows the terminal uses the console host built into Windows. The installers bundle both luau-lsp and a newer console host.

To build an installer yourself:

- **Windows:** `powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1`. It needs Inno Setup 6 (`winget install JRSoftware.InnoSetup`) and `curl`, and writes `dist\AtomaCode-Setup-<version>.exe`.
- **macOS and Linux:** `bash scripts/build-installer.sh`. It needs `curl` and `unzip`, and writes a `.dmg` or a `.deb` to `dist/`.

Both scripts download the pinned luau-lsp release (and, on Windows, Microsoft's ConPTY package) and check them against the SHA-256 in `installer/`.

## Tests

These are the checks CI runs:

```sh
cargo fmt --all --check
cargo clippy -p atomacode --all-targets -- -D warnings
cargo test -p atomacode
```

The tests against a real luau-lsp are ignored by default. CI runs them with the luau-lsp its installer build downloaded. To run them yourself:

```sh
ATOMACODE_LUAU_LSP=/path/to/luau-lsp cargo test -p atomacode real_luau -- --ignored
```

## Privacy

Atoma Code has no telemetry and no update check. It reaches the network only when you ask: Open VSX for extensions (and the pictures in an extension's README), luau-lsp.pages.dev for the Roblox type definitions, and the pages you open in the agent window's browser. Git, the GitHub CLI and the agents talk to their own services as you run them. Remote access, Discord Rich Presence and computer use are off until you turn them on.

## Repository

| Path | What |
|---|---|
| `ide/atomacode/` | The Atoma Code crate (binary `atomacode`) |
| `ide/atomacode/src/` | Its modules: one file per part of the editor, the agent window in `agent_ui/` |
| `ide/atomacode/builtin/` | Grammars and language configurations compiled into the app, and the list of known language servers |
| `ide/atomacode/assets/` | The logo and the bundled fonts |
| `ide/atomacode/tests/` | The MCP bridge integration test, and the Luau project the luau-lsp tests use |
| `installer/` | The Windows installer script, the pinned luau-lsp and ConPTY versions, and the third-party notices the installers ship |
| `scripts/` | Installer builds, the installed-app smoke test, and the third-party notices generator |
| `.github/workflows/` | CI |
| `docs/` | User docs, design, plans, decisions and research ([index](docs/README.md)) |

## Documentation

- [Getting started](docs/GETTING_STARTED.md) and the [user guide](docs/USER_GUIDE.md). Both are built into the app too: **Help › Getting started** and **Help › User guide**.
- [docs/README.md](docs/README.md): what every document is for.
- [Masterplan](docs/MASTERPLAN.md): the plan for Atom and Atoma Code.
- [Atom language specification](docs/LANGUAGE_SPEC.md), 0.1 draft.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md), and [AGENTS.md](AGENTS.md) for the full rules. Report security problems privately, as [SECURITY.md](SECURITY.md) says.

## Licence

The code and the docs are under the [MIT licence](LICENSE).

The names Atoma and Atoma Code, and the logo (the `mark-*.png`, `mark.ico` and `mark-flat.svg` files in `ide/atomacode/assets/`), are not part of that licence. A fork is welcome; give it a name and a logo of its own, and say what you changed.

Third-party parts keep their own licences:

- The fonts in `ide/atomacode/assets/fonts/` (Geist, Geist Mono, Martian Mono, Grenze Gotisch) are under the SIL Open Font License 1.1. Their notices are in `installer/third-party/`.
- The grammars in `ide/atomacode/builtin/` come from VS Code and other projects; [their README](ide/atomacode/builtin/README.md) lists each source and licence.
- The installers ship luau-lsp and, on Windows, Microsoft's ConPTY; their notices and the licences of every Rust crate are in `installer/third-party/`.
