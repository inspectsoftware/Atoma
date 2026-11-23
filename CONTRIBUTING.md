# Contributing

Thanks for looking. This page is the short version; [AGENTS.md](AGENTS.md) has the full rules, for people and AI agents alike.

## Talk first about big changes

Open an issue and get the maintainer's approval before you start on any of these:

- a major architectural change;
- a change to a public interface;
- a memory-safety change, including new `unsafe` code;
- a major new dependency.

Small fixes can go straight to a pull request. Keep each change small and about one thing.

## Build

You need Rust 1.95 or later (stable). On Windows, Rust's MSVC toolchain needs the Visual Studio Build Tools with the C++ workload. On Linux, install the packages CI installs:

```sh
sudo apt-get install libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libegl1-mesa-dev
```

Then, from the repository root:

```sh
cargo run -p atomacode
```

## Test

CI runs these on pushes to `main` and on pull requests. Run them before you open one:

```sh
cargo fmt --all --check
cargo clippy -p atomacode --all-targets -- -D warnings
cargo test -p atomacode
```

The tests against a real luau-lsp are ignored by default. To run them, point `ATOMACODE_LUAU_LSP` at a `luau-lsp` executable:

```sh
ATOMACODE_LUAU_LSP=/path/to/luau-lsp cargo test -p atomacode real_luau -- --ignored
```

After a change to the dependencies (`Cargo.lock`) or to the bundled grammars, regenerate the third-party notices on Windows and commit what changes in `installer/third-party`. CI regenerates them on Windows and fails on any difference:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\third-party-notices.ps1
```

Never report a test as passing without running it.

## Keep the docs current

- `docs/STATUS.md`: what is built and what is not.
- `docs/decisions/`: one ADR for each significant architectural decision.
- `docs/ARCHITECTURE.md`, `docs/ROADMAP.md` and `docs/KNOWN_ISSUES.md`.

When a change is visible to users, update `docs/USER_GUIDE.md` or `docs/GETTING_STARTED.md` too. Both are compiled into the app (**Help › User guide**), so their links may go only to each other or to the web; the test `every_link_between_the_pages_resolves` checks this.

## Commit messages

One subject line: the area, a colon, then what changed in plain words. For example:

```
Atoma Code: word completion in a file no language server completes
Docs: STATUS wording for the Claude shim fix
```

## Security

Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) says.
