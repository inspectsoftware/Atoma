# ADR 0016: Checkpoints and worktrees

- Status: **accepted**. The owner chose hidden refs in the user's repository, with a one-time notice and a files-only restore, on 2026-11-14.
- Amended 2026-11-15: checkpoints and worktree threads run git, so they are off in a folder that isn't trusted (ADR 0007 decision 2, amendment B1). A turn there lists only the changes the agent reported.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: roadmap M10; ADR 0010 (the harness, the Changes card); ADR 0014 (git through the CLI).

## Context

- **The Changes card came from two sources** (ADR 0010 decision 8): the writes AtomaCode made for the agent (`fs/write_text_file`), and the diffs the agent reported in its tool calls. An agent that edits through its own shell can change files that appear in neither, so the card missed them.
- **Reject file** could only put back text it had seen.
- **There was no way back** from a whole turn, and no isolation between a thread's work and the user's folder.

## Decision

1. **A checkpoint is a commit on a hidden ref** in the user's own repository: `refs/atomacode/checkpoints/<thread id>`. Each one has the previous checkpoint as its parent, so every turn stays reachable.
2. **The user's repository state is never touched:**
   - Snapshots list the folder's tracked and untracked, not ignored, files with `git ls-files`.
   - The files are hashed with `hash-object -w --no-filters`, so CRLF, binary and filtered files are kept byte for byte.
   - The tree is built in a temporary index (`GIT_INDEX_FILE`) and committed with `commit-tree` under AtomaCode's own identity.
   - The user's index, branch and HEAD are never read or written. A test checks this.
   - Unchanged files reuse their hash, keyed by size and modified time. An unchanged folder reuses the last checkpoint.
3. **When:** before each prompt is sent and after its answer, on the agent's connection thread. The agent is idle then, and the UI never waits.
   - A folder outside any repository, or a failed snapshot, simply has no checkpoint. The Changes card then falls back to the ADR 0010 sources.
4. **The Changes card comes from the two checkpoints' diff** (`diff-tree`), so writes from shells and other tools appear too.
   - Rows the agent wrote through AtomaCode keep `ours`.
   - Non-UTF-8 files are marked binary and show no text diff.
5. **Restore is files only:** ACP can't rewind a conversation.
   - **Reject file** puts one file back: text through the open buffer, as one undo step, then saved; binary files byte for byte from the `before` checkpoint; files the turn created are deleted.
   - **Restore all** does that for every file of the turn, after one confirmation.
   - A file that changed since the turn is left alone, as before.
6. **Notice:** the first checkpoint in a repository adds one transcript notice. It says what the refs are, that branches, index and history are untouched, and how to delete them.
7. **Worktrees (M10b):**
   - **Where and how:** "New thread in a worktree", in the agent menu, makes a detached `git worktree` under AtomaCode's state folder (`worktrees/<thread id>`). The thread's agent works there: its `cwd`, its write boundary and its terminals.
   - **Its base is a checkpoint of the folder as it is now,** not HEAD. The worktree is first made to match it byte for byte, uncommitted files included. So a patch back always matches the folder's real bytes, whatever checkout did to line endings.
   - **Apply to folder** applies `git diff --binary <base> <now>` with one `git apply`, all or nothing. Nothing is committed: the work lands as uncommitted changes in the folder.
   - **Remove** deletes the worktree and prunes git's record. The thread's history stays readable, and a new thread starts in the folder.
8. **Reject hunk (M10b):** each hunk header of a text file in the Changes card can put that hunk back alone, through the buffer as one undo step, under the same "still holds the agent's text" check. A file whose last hunk goes back counts as rejected. Created, deleted and binary files are whole-file only.

## Consequences

- Each changed file version adds a loose object to the user's repository. `git gc` keeps them while the refs exist; deleting the refs (the notice gives the command) lets them go.
- File modes on Windows are recorded as `100644`, and symlinks and submodules are skipped. Restore writes content only.
- Restore and Reject on binary files run `git` on the UI thread for one confirmed action: a short pause, not a frame-budget issue.
