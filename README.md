<p align="center"><img src="ide/atomacode/assets/mark-128.png" width="96" alt="Atoma Code logo"></p>

# Atoma Code

A native code editor with AI agents built in, written in Rust. Pre-1.0.

## Features

- **Editing** on a rope: multiple carets, column selection, folding, minimap, find and replace with regex, project-wide search. Unsaved text and open tabs survive a restart.
- **Languages**: built-in grammars for 17 languages and a language server client that starts 13 known servers when they are installed. luau-lsp ships with the installers.
- **Run, build, test, debug**: tasks detected from Cargo, npm, Go, CMake, .NET, Make, Maven, Gradle and more; a test runner for Cargo, Go, pytest and Node; a debugger over debugpy, lldb-dap or gdb.
- **Terminal and git**: terminal tabs run your own shell; git goes through your own `git` (hunks, blame, diff, branches, merge conflicts).
- **Agents**: a separate agent window runs Claude Code, Codex, Gemini CLI or any Agent Client Protocol command. Each turn's changes can be reviewed and undone, and a thread can work in its own git worktree. Atoma Code also serves its tools to agents as an MCP server. It has no AI of its own.
- **Extensions**: grammars, themes, snippets and problem matchers from VS Code-format extensions (Open VSX or `.vsix`). Extension code never runs.
- **Workspace trust**: in an untrusted folder, none of the folder's programs run.
- **Settings** in plain TOML, per user and per folder, with a Settings window and a command palette.

No telemetry and no update check. See the [user guide](docs/USER_GUIDE.md) for details.

## The Atom language

The repository also holds the design of Atom, a systems programming language: a [0.1 draft specification](docs/LANGUAGE_SPEC.md), the [plan](docs/MASTERPLAN.md) and the [decision records](docs/decisions/). There is no compiler yet, and Atoma Code does not support Atom yet.

## Download

No release has been published yet. Build from source (below).

## System requirements

- Windows 10 (19044 or later), x64. This is where Atoma Code is developed and tested.
- macOS 11 or later and Ubuntu 22.04 or later build and package, but are not tested by hand. The agent window's browser, computer use, notifications and keep-awake are Windows only.
- Git 2.25 or later on `PATH`; for agents, the agent's own program and login (and Node.js for the Claude and Codex ACP adapters).

## Build from source

You need Rust 1.95 or later. On Windows, the Visual Studio Build Tools with the C++ workload. On Linux:

```sh
sudo apt-get install libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libegl1-mesa-dev
```

Build and run:

```sh
cargo run -p atomacode
cargo run -p atomacode -- path/to/folder
```

A source build uses `luau-lsp` from your `PATH`. To build an installer into `dist/`:

- Windows (needs Inno Setup 6): `powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1`
- macOS or Linux (needs `curl` and `unzip`): `bash scripts/build-installer.sh`

Checks CI runs:

```sh
cargo fmt --all --check
cargo clippy -p atomacode --all-targets -- -D warnings
cargo test -p atomacode
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md). Report security problems as [SECURITY.md](SECURITY.md) says. All docs are indexed in [docs/README.md](docs/README.md).

## License

MIT, see [LICENSE](LICENSE). The names Atoma and Atoma Code and the logo are not covered by it; a fork should use its own. Bundled fonts, grammars, luau-lsp and ConPTY keep their own licences, listed in `installer/third-party/` and [ide/atomacode/builtin/README.md](ide/atomacode/builtin/README.md).
