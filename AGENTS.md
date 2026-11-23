# AGENTS.md

Instructions for every AI agent and contributor working on Atoma. The full plan is [docs/MASTERPLAN.md](docs/MASTERPLAN.md). Section 14 of the plan, "Engineering protocol for contributors and AI agents", is the source of these rules.

## Before you change anything

1. Read this file, `docs/STATUS.md`, and the docs and tests for the module you touch.
2. Understand the existing architecture before you propose a change.
3. The docs are the source of truth, not conversation history.

## Rules

- Never invent APIs, dependencies or benchmark results.
- Never claim tests passed without running them.
- Never change a public interface or remove functionality silently.
- Never sacrifice correctness for performance.
- Add no dependency without a measurable reason.
- Prefer small, reviewable changes. Avoid unrelated refactoring.
- Do not create crates, directories or abstractions before a real boundary needs them.
- Mark measured facts and hypotheses clearly as one or the other. Report uncertainty.

## Get the maintainer's approval first for

- Major architectural changes.
- Public interface changes.
- Memory-safety changes, including new `unsafe` code.
- Major new dependencies.

## Workflow

Context, then analysis, then a plan (files and interfaces that change), then the smallest complete implementation. Then verify it: run the tests, `cargo fmt`, `cargo clippy` and the build, plus benchmarks if the change touches performance. Then report what changed, why, what you tested, the results, and the known limitations.

## Build and test

These are the checks CI runs (`.github/workflows/installers.yml`). Run them from the repository root before you report a change as done.

```sh
cargo fmt --all --check
cargo clippy -p atomacode --all-targets -- -D warnings
cargo test -p atomacode
```

The tests against a real luau-lsp are ignored by default. CI runs them with the luau-lsp the installer build downloads; to run them yourself, point `ATOMACODE_LUAU_LSP` at a `luau-lsp` executable:

```sh
ATOMACODE_LUAU_LSP=/path/to/luau-lsp cargo test -p atomacode real_luau -- --ignored
```

On Windows, CI also runs two ignored terminal tests against the console host (ConPTY) the installer bundles. CI runs the format and lint checks on Linux only, and the tests on Windows, macOS and Linux.

After a change to the dependencies (`Cargo.lock`) or to the bundled grammars, regenerate the third-party notices on Windows and commit what changes in `installer/third-party`. CI regenerates them on Windows and fails on any difference:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\third-party-notices.ps1
```

## Performance changes

Each one needs a baseline measurement, a reproducible benchmark, correctness tests and a regression check.

## Keep these current

- `docs/STATUS.md`: what is built and what is not.
- `docs/decisions/`: one ADR per significant architectural decision.
- `docs/ARCHITECTURE.md`, `docs/ROADMAP.md` and `docs/KNOWN_ISSUES.md`: create each one when its first content exists.
