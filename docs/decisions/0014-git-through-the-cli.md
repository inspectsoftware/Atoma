# ADR 0014: Git through the CLI

- Status: **accepted**. The owner approved it on 2026-11-14: git 2.25 as the minimum, an installer notice that doesn't block, and background remotes with a terminal fallback.
- Amended 2026-11-15: git runs only in a trusted folder (ADR 0007 decision 2, amendment B1). Source control shows `Restricted` until then.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: roadmap M9; ADR 0008 (the Source control view's slot, glyph and Ctrl+Shift+G); ADR 0009 (processes, the edit journal, `diff.rs` on `imara-diff`).

## Context

- **What M9 adds:**
  - git status in the Files tree and a Source control view;
  - a gutter of changed lines;
  - staging, commits, branches, and fetch/pull/push;
  - blame for the current line, a diff against HEAD, and conflict flags.
- **Why the CLI and not a library:**
  - `libgit2`/`git2` and `gitoxide` don't match the user's git in every behaviour: hooks, `autocrlf`, credential helpers, `includeIf` config, sparse checkouts.
  - Running the user's own `git` gets all of that exactly, and ships nothing.
- **What is already here:**
  - `proc.rs` runs programs in Job Objects, with the login environment;
  - `diff.rs` diffs texts with `imara-diff`, already a dependency;
  - the edit journal says what changed in a buffer.

## Decision

1. **The user's `git`, found on `PATH`; never bundled.**
   - The minimum is git 2.25 (`git switch` and `git restore` came in 2.23), checked once per folder with `git --version`.
   - Without git, or with an older one, the git features stay off. The Source control view says why and how to install it. Nothing else changes.
2. **Every git command runs off the UI thread,** through `proc.rs`, with:
   - `GIT_TERMINAL_PROMPT=0` and `GIT_OPTIONAL_LOCKS=0`;
   - `-c core.quotepath=off` and `-c color.ui=false`;
   - machine-readable output: `status --porcelain=v1 -z`, `diff --no-color`, `blame --porcelain`.

   One worker thread per folder runs them in order. The UI only reads results.
3. **Status** comes from `git status --porcelain=v1 -z --untracked-files=all`, refreshed after the watcher sees a change (debounced 300 ms), after each git action, and when the window gets focus.
   - The Files tree tints names and shows a letter: M, A, D, U, R, C. Conflicted files are flagged.
   - The Source control view lists `Staged` and `Changes`, then `Conflicts` when there are any.
4. **Gutter:** the buffer's text against the index's text (`git show :path`, cached per file and index change), diffed with `imara-diff` off the UI thread. It is redone 300 ms after the last edit. Added, changed and deleted lines get a 3px bar in the gutter's lane, through the decorations seam (ADR 0012 decision 6).
5. **Staging:**
   - A file: `git add` / `git restore --staged`.
   - A hunk: a patch built from the gutter's hunk, given to `git apply --cached` (unstage: `--reverse`).
   - Discarding a hunk edits the buffer as one undo step (a `ChangeSet`). Discarding a whole file confirms first, then `git restore` on it.
6. **Commits:** a message box in the view. `Commit` runs `git commit -F -` with the message on stdin, and `Amend` adds `--amend`. Hooks run as git runs them, and their output goes to an Output channel named `Git`.
7. **Branches:** a branch chip in the status bar. A click opens a palette of local branches and `Create branch…`, which run `git switch` and `git switch -c`.
8. **Remotes:** `Fetch`, `Pull` and `Push` run in the background with no prompt (decision 2), and with `git push -u` when the branch has no upstream. An authentication failure says so, and offers `Run in terminal`, which opens a terminal tab (ADR 0013) with the same command, so prompts can be answered there.
9. **History:** `Blame line` shows the current line's commit (author, date, summary) in the status bar. `Diff against HEAD` opens the file's diff in a read-only view (`diff.rs`'s unified rows).
10. **Installers:**
    - Windows: Inno Setup checks for `git.exe` on `PATH`. If it is missing, a page says AtomaCode's git features need Git for Windows, with its link. It doesn't block the install.
    - The `.deb`: `Recommends: git`.
    - The `.dmg`: nothing. macOS offers git with the Command Line Tools.

## Verification (roadmap M9)

- Porcelain fixture tests: renames, copies, spaces, non-ASCII and conflicts, all parsed exactly.
- Temp-repo tests in CI on each OS:
  - status, stage and unstage a file and a hunk, commit, amend, branch switch and create;
  - `core.autocrlf=true`;
  - git missing.
- Status for a 50,000-file repo never blocks the UI: no frame over 16 ms while it runs (benchmark).

## Alternatives considered

- **`git2` (libgit2).** One library for all OSes and no process start per command. But a C dependency and a second git implementation, which differs from the user's git in hooks, credentials and config.
- **`gix` (gitoxide).** Pure Rust and fast. Its write paths (commit, apply) are still partial [U, to check if reconsidered], and it is a large dependency tree.
- **Bundling MinGit on Windows.** It works without a git install, but every release ships about 40 MB more, and git security updates would wait for ours.
