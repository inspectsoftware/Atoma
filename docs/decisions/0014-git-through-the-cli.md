# ADR 0014: Git through the CLI

- Status: **accepted**. The owner approved it on 2026-11-14: git 2.25 as the minimum, an installer notice that doesn't block, and background remotes with a terminal fallback.
- Amended 2026-11-15: git runs only in a trusted folder (ADR 0007 decision 2, amendment B1). Source control shows `Restricted` until then.
- Amended 2026-11-16 (user study item tools-01): a merge, rebase, cherry-pick or revert that stopped on conflicts can be finished or aborted from the UI (decisions 3 and 5).
- Amended 2026-11-16 (user study item tools-02): paths go to git on stdin, git's stderr is kept on success and in full on failure, and a diverged pull asks Merge or Rebase (decisions 2, 3, 5 and 8).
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

   **Amended 2026-11-16 (user study item tools-02): stderr is kept.** Testers found that git's stderr was read only when a command failed, and then only its first three lines: a successful `status` that warned `could not open directory '...': Filename too long` hid those files with nothing said, and a failed `pull --ff-only` kept two fetch lines and a hint while its `fatal:` line (the 11th) was dropped. Now every Source control action keeps stdout and stderr either way. On success both go to Output › Git (a hook's or a fetch's words go there only, never to the status bar). On failure all of it goes to Output › Git, and the status bar shows `git: {line} See Output › Git.`, where the line is the first `fatal:` or `error:` line of stderr, else its last line that isn't a `hint:`, else stdout's last line (`git::why`). Checkpoints and worktrees (ADR 0016) still get the first three stderr lines from `git::run_env`, unchanged.
3. **Status** comes from `git status --porcelain=v1 -z --untracked-files=all`, refreshed after the watcher sees a change (debounced 300 ms), after each git action, and when the window gets focus.
   - The Files tree tints names and shows a letter: M, A, D, U, R, C. Conflicted files are flagged.
   - The Source control view lists `Staged` and `Changes`, then `Conflicts` when there are any.
   - **Amended 2026-11-16 (user study item tools-02): warnings.** Status's stderr lines are kept with it and go to Output › Git each time the set changes (not on every refresh). Each `could not open directory '...': {reason}` warning is counted, and the view shows a row per reason: `Git couldn't read 1 folder (Filename too long). Files under it are not listed.` On Windows, a reason with `too long` adds **Turn on long paths for this repository**, which asks first, then runs `git config core.longpaths true` (this repository's config only) and refreshes.
   - **Amended again 2026-11-16 (review of tools-02): only new warning lines are logged.** A review found that under `core.autocrlf=true` (Git for Windows' default) `status` prints `warning: in the working copy of 'a.txt', LF will be replaced by CRLF the next time Git touches it` for every modified file with LF endings, so the set changed on each save or stage, and logging the whole set each time filled Output › Git with repeated lines. Now a change of the set logs only the lines the last status didn't have; of line-ending warnings (`will be replaced by`) the first 5 are listed and the rest counted (`… and 295 more line-ending warnings like these`). The folder counts are worked out once on the worker thread when the status arrives (`Status::unreadable`), not on every frame the view draws.
   - **Amended 2026-11-16 (user study item tools-01): a stopped command is shown.** A tester found that after a conflicting merge nothing said the repository was merging, and nothing in the UI could finish or abort it. The porcelain doesn't say, so each status refresh also looks at the files git keeps, found once per folder with `git rev-parse --git-path` (so a linked worktree's own are used): `rebase-merge/` or `rebase-apply/` (not `git am`'s), then `MERGE_HEAD`, `CHERRY_PICK_HEAD` and `REVERT_HEAD`. A rebase's target is named by one `git for-each-ref --points-at` call, only while rebasing, leaving out symbolic refs such as `origin/HEAD` (a review found the banner said `onto origin` after a `git pull --rebase` in a clone). A banner above the message box says `Merging {other} into {branch}` (the name `MERGE_MSG` gives, else the short hash; a `git pull`'s `Merge branch 'x' of <url>` gives `x of {remote}`, the remote whose `remote.*.url` matches, found with one `git config --get-regexp` call, else the url's last part), `Rebasing {branch} onto {onto} (step n of m)`, `Cherry-picking {hash}` or `Reverting {hash}`, with **Abort** (`git <op> --abort`, after a confirmation), **Continue** for a rebase, cherry-pick or revert once no conflict is left, and **Skip** for a rebase (after a confirmation). Each runs with `GIT_EDITOR=true`, so git keeps its own message and never waits for an editor. A merge finishes with Commit.
4. **Gutter:** the buffer's text against the index's text (`git show :path`, cached per file and index change), diffed with `imara-diff` off the UI thread. It is redone 300 ms after the last edit. Added, changed and deleted lines get a 3px bar in the gutter's lane, through the decorations seam (ADR 0012 decision 6).
5. **Staging:**
   - A file: `git add` / `git restore --staged`.
   - A hunk: a patch built from the gutter's hunk, given to `git apply --cached` (unstage: `--reverse`).
   - Discarding a hunk edits the buffer as one undo step (a `ChangeSet`). Discarding a whole file confirms first, then `git restore` on it.
   - **Amended 2026-11-16 (user study item tools-01): resolving conflicts.** Before, a conflicted file couldn't be staged from the UI (its row had no button, and Stage hunk said it wasn't in the index), so a merge could only be finished in a terminal.
     - **Mark resolved:** each Conflicts row has `+`, which runs `git add`. When the file still has lines starting `<<<<<<<` or `>>>>>>>` (its open tab's text, else the disk's; a tab with unsaved edits must be saved first, as `git add` takes the disk's), it asks first. A file one side deleted and the other changed (`DU`, `UD`) asks **Keep file** (`git add`) or **Delete file** (`git rm`); one both deleted is removed at once.
     - **The merge commit:** while merging, an empty message box takes `MERGE_MSG` without its comment lines, once per merge (when the merge ends another way, such as Abort, the message goes again unless it was edited), and Commit is enabled once no conflict is left even with nothing new staged (`git commit -F -` then makes the merge commit).
     - **In the editor:** a file git lists as conflicted gets tinted bands over its blocks (current side green, incoming indigo, a diff3 or zdiff3 base grey), and the commands Accept current change, Accept incoming change, Accept both changes, Next conflict and Previous conflict (palette and Git menu). An accept replaces the block at the caret as one undo step, keeping the file's own line endings; messages name the sides by the names on the markers, not ours and theirs. The blocks are found by a pure parser (`git::conflict_blocks`) that skips incomplete blocks.
     - **Not a 3-way merge editor:** that stays out of v1 (`docs/ROADMAP.md`).
   - **Amended 2026-11-16 (user study item tools-02): any number of files.** A tester measured `git add -- <5,000 paths>` at 155,060 chars, and Windows refused it (a command line holds 32,767). Stage and Unstage now pass the paths on stdin, NUL-separated, with `--pathspec-from-file=- --pathspec-file-nul`, and `GIT_LITERAL_PATHSPECS=1`, so a name with `*`, `[` or `:` is only that name. Stage is `git add`; Unstage is `git reset -q`, which works with no commit yet. Both take the option from git 2.25 (checked in git's own docs at the v2.25.0 tag: `git-add.txt`, `git-reset.txt` and `git-restore.txt` list it; `git rm` and `git stash` gained it in 2.26, per the 2.26.0 release notes), so no batching is needed above the minimum. `git restore --staged`, and its `git rm --cached` fallback before the first commit, are no longer used.
6. **Commits:** a message box in the view. `Commit` runs `git commit -F -` with the message on stdin, and `Amend` adds `--amend`. Hooks run as git runs them, and their output goes to an Output channel named `Git`.
7. **Branches:** a branch chip in the status bar. A click opens a palette of local branches and `Create branch…`, which run `git switch` and `git switch -c`.
8. **Remotes:** `Fetch`, `Pull` and `Push` run in the background with no prompt (decision 2), and with `git push -u` when the branch has no upstream. An authentication failure says so, and offers `Run in terminal`, which opens a terminal tab (ADR 0013) with the same command, so prompts can be answered there.
   - **Amended 2026-11-16 (user study item tools-02): a diverged pull asks.** Pull was `git pull --ff-only` and nothing else, so a branch that had diverged from its upstream could only be pulled in a terminal. Now, on a branch with an upstream, Pull runs `git fetch`, then counts with `git rev-list --left-right --count HEAD...@{upstream}` (not git's words, which change between versions and languages). When both counts are above 0 it does nothing more and asks: `main and origin/main have diverged (2 and 3 commits).` with **Merge** (`git pull --no-rebase --ff`, so a `pull.ff=only` setting doesn't refuse it), **Rebase** (`git pull --rebase`) and **Cancel**. Otherwise it runs `git merge --ff-only @{upstream}`. A branch with no upstream still runs `git pull --ff-only`, for git's own error. Merge and Rebase run with `GIT_EDITOR=true` and `GIT_MERGE_AUTOEDIT=no`; one that stops on conflicts says `The pull stopped on conflicts: resolve them in Source control`, and the banner of decision 3 takes over. The authentication fallback is unchanged: the fetch's failure offers `git pull --ff-only` in a terminal.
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
  - git missing;
  - (2026-11-16) a conflicting merge resolved and committed with two parents, a merge aborted, a rebase and a cherry-pick continued after a conflict;
  - (2026-11-16) about 700 paths staged and unstaged in one action each, a command line over 32,767 chars, with and without a commit; a diverged pull asked, then rebased or merged; a folder past `MAX_PATH` reported, then listed once long paths are on (Windows).
- Status for a 50,000-file repo never blocks the UI: no frame over 16 ms while it runs (benchmark).

## Alternatives considered

- **`git2` (libgit2).** One library for all OSes and no process start per command. But a C dependency and a second git implementation, which differs from the user's git in hooks, credentials and config.
- **`gix` (gitoxide).** Pure Rust and fast. Its write paths (commit, apply) are still partial [U, to check if reconsidered], and it is a large dependency tree.
- **Bundling MinGit on Windows.** It works without a git install, but every release ships about 40 MB more, and git security updates would wait for ours.
