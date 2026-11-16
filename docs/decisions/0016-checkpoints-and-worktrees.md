# ADR 0016: Checkpoints and worktrees

- Status: **accepted**. The owner chose hidden refs in the user's repository, with a one-time notice and a files-only restore, on 2026-11-14.
- Amended 2026-11-15: checkpoints and worktree threads run git, so they are off in a folder that isn't trusted (ADR 0007 decision 2, amendment B1). A turn there lists only the changes the agent reported.
- Amended 2026-11-16: the Changes card, Reject and Restore all act only on the thread's own changes (amendment B6, below), and again the same day after its review (amendment B6 follow-up, below).
- Amended 2026-11-16: Apply to folder moves the worktree's base, and Remove asks first (amendment agent-02, below).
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
   - **Apply to folder** applies `git diff --binary <base> <now>` with one `git apply`, all or nothing. Nothing is committed: the work lands as uncommitted changes in the folder. Since amendment agent-02, `<base>` is the snapshot the last Apply applied.
   - **Remove** deletes the worktree and prunes git's record. The thread's history stays readable, and a new thread starts in the folder. Since amendment agent-02 it asks first.
8. **Reject hunk (M10b):** each hunk header of a text file in the Changes card can put that hunk back alone, through the buffer as one undo step, under the same "still holds the agent's text" check. A file whose last hunk goes back counts as rejected. Created, deleted and binary files are whole-file only.

## Amendment B6 (2026-11-16): only the thread's own changes

**Why.** A checkpoint holds the whole folder, so the diff of a turn's two checkpoints holds every writer's changes: another thread's, the user's saves, other programs'. A user study found that with two threads in one folder, Restore all on one thread put back the other thread's edits and deleted a file the user had made, under rows that called them the agent's. The data stayed under the checkpoint ref, but no UI reached it.

**Decision.** Decision 4 now sorts each file of the diff:

1. **The thread's own** (`attributed`): AtomaCode wrote it for this thread (`fs/write_text_file`), or this thread's tool calls name it during the turn (a diff, or the location of an `edit`, `delete` or `move` call; a read's location changes nothing). And no one else touched it during the turn.
2. **Left out:** only someone else touched it: another thread wrote it or reported it the same way, or the user saved it in AtomaCode (Save, Save all, Save as, auto-save, Replace all, rename edits), or rejected it from a Changes card.
3. **Not attributed:** anything else. That is a command the agent ran, another program, or this thread and someone else both. The card lists it apart, under `Changed during this turn, not attributed`.

Restore acts on these as follows:
- **Restore all** puts back only the thread's own files, and its status names each file it left and why: changed since the turn (as before), or not attributed.
- **Reject file** on a not-attributed file asks with its own words, saying AtomaCode can't tell who changed or created it. **Reject hunk** is off for it.
- A file the turn created is deleted by Restore all only when it is the thread's own. A not-attributed new file is deleted only by its own Reject file, after the sheet that says it may be someone else's.
- The "changed since the turn" check (decision 5) is unchanged.

**How others are known.** The agent panel tells every live thread, once per frame, which files the other threads wrote or reported and which the user wrote through AtomaCode. A thread keeps those it hears while its turn runs and sorts its rows when the turn ends.

**Old threads.** A row saved before this amendment counts as the thread's own if AtomaCode wrote it, or if its turn had no checkpoints (its rows were all reported). Other checkpoint rows of old turns load as not attributed.

**Limits.** (The first two, as first written, were wrong for a file the thread also edited; the follow-up below corrects them.)
- Files changed by the user outside AtomaCode count as not attributed, not left out, when the thread didn't touch them too.
- Paths are compared with `/` separators, and on Windows in lower case without `\\?\`. An 8.3 short name or a symlinked folder still compares as a different file, so the row shows as not attributed.

## Amendment B6 follow-up (2026-11-16): reports heard late, outside writes, the bin, unclaimed files

**Why.** A review of amendment B6 found four gaps:
- **Heard too late.** The panel passed on each session's reports only after polling it, and a turn's rows were sorted when its end was handled. When thread A's turn end and thread B's report of a file both edited were handled in one poll, A's row was A's own, and Restore all on A put back B's edit. The B6 limits said such a file showed as not attributed; that was false.
- **Outside writes to a file the thread wrote.** A file AtomaCode wrote for the thread stayed the thread's own even when something else (the user in another program, the Files tree, another thread's command) wrote over it during the turn, so Restore all reverted that write too.
- **A permanent delete.** Reject file on a not-attributed new file deleted it for good after one sheet, though nothing showed the thread made it; and a file the user made with the Files tree's New file wasn't counted as the user's.
- **Command files unreachable.** Every file the agent's own commands changed was not attributed, so Restore all did less than before B6 in the common case of one thread, and no Restore all showed for a turn that changed files only through commands.

**Decision.**
1. **Late reports count.** A thread keeps its last turn's Changes item and the time the turn ended. A report of another writer heard within 10 s after that marks the item's rows of that file (or of files under that folder) `shared`: not the thread's own, and never in Restore all. The order sessions are polled in no longer matters.
2. **This thread's last text must still be there.** At the turn's end, a row AtomaCode wrote for the thread is not attributed when the checkpoint's after bytes differ from the text AtomaCode wrote. A row the thread's tool calls name is not attributed when its last reported diff is of the whole file (no old text, or the old text is the whole file before the turn) and the checkpoint's after differs from its new text, line ends aside.
3. **Never deleted for good unless it is the thread's.** Reject file on a not-attributed new file moves it to the Recycle Bin (the Trash elsewhere), as the Files tree's Delete does, and its sheet says so. The Files tree's create, rename, move, copy and delete, and Save as, now count as the user's writes; a folder renamed, moved or deleted covers the files under it.
4. **Unclaimed files, by name.** A not-attributed row that no other thread and no write of the user's in AtomaCode is known to have touched is *unclaimed* (most often a command the thread ran). Restore all shows while any own or unclaimed file is left. Its sheet lists the unclaimed files by name with an unticked checkbox, `Also put back {n} files not attributed to this thread:`; with none of the thread's own left, the sheet asks about the unclaimed files alone (`Put back {n} files not attributed to this thread?`). Enter doesn't confirm a sheet that would put them back. Shared rows (another actor known) are never in Restore all.

**Limits.**
- An outside write to a file the thread also edited is caught only by decision 2: when AtomaCode wrote the file, or the thread's last diff of it was of the whole file. After a snippet diff, the outside write isn't seen, and the row stays the thread's own.
- A report heard more than 10 s after the turn ended changes nothing. The "changed since the turn" check still refuses a file written after the turn's last checkpoint.
- An own row's file that the user saves in AtomaCode within 10 s of the turn's end becomes shared too: conservative, as that check would refuse it anyway.
- An unclaimed file may still be another program's. It is put back only when the user ticks it with its name shown, and a new one goes to the bin.

## Amendment agent-02 (2026-11-16): Apply works every time, Remove asks first

**Why.** A user study found two faults in decision 7, both confirmed from the code:
- **Apply worked once.** It diffed the worktree's first base against now every time, so a second Apply sent the first one's hunks again, `git apply` refused them, and the thread could never bring more work back.
- **Remove deleted at once.** One click ran `git worktree remove --force`, deleting work never applied, with no question.

**Decision.**
1. **The applied snapshot is the new base.** A successful Apply returns the snapshot it applied. The thread keeps it as `worktree_applied` in its file, and the next Apply and Remove measure from it. A thread file without the field (written before) measures from `worktree_base`. With nothing new since, Apply says `Nothing new to apply since the last Apply`.
2. **Git keeps it.** Apply's snapshot moves the thread's checkpoint ref to it. A snapshot now reads the ref each time instead of keeping the last commit it made itself, so the agent session's next checkpoint chains on the applied one, which stays reachable for `git gc`. Before this, a second `Checkpoints` of the same thread would have moved the ref off it.
3. **A conflict is unchanged:** a main-folder change in the same lines still fails the whole Apply with the same message, and nothing changes.
4. **Remove asks first,** in the agent window: `Remove the worktree?`, with how many files differ from the last Apply (or from the base, if it never ran), from a fresh snapshot. Its buttons are `Remove worktree` (danger), `Apply, then remove` (only when something isn't applied) and `Cancel`. Enter answers nothing. `Apply, then remove` removes nothing when the Apply fails.
5. **Edge cases.** Apply and Remove do nothing while a turn runs. In a folder that isn't trusted both ask the trust question instead (they run git). A worktree whose folder was deleted by hand: Apply says `The worktree is gone`, and Remove forgets it without asking (git's record is pruned). A snapshot that fails opens no question, says why, and removes nothing.

**Limits.** Remove still deletes the worktree with `--force` once confirmed; the count is of files, not hunks. The snapshot for the count runs git on the UI thread for one click, as Apply does.

**Follow-up after review (2026-11-16).**
- **The question names its thread.** `PanelEvent::ConfirmRemoveWorktree` and the App's sheet carry the thread's id, and `AgentPanel::remove_worktree_confirmed(id, apply)` removes nothing unless the shown thread has that id. Before, the main window still took clicks while the sheet was up, so opening another folder could bring back a different worktree thread, and `Remove worktree` would have deleted that one with the old thread's count. Opening a folder now also drops an open Remove or Reject question.
- **A deleted subfolder.** A thread opened in a subfolder works in `<worktrees>/<id>/<sub>`. When only that subfolder is deleted by hand, Remove now finds the worktree holding it in `git worktree list` (never the main one) and removes it with `--force`; before, only `prune` ran, which keeps the record while the worktree's root exists, and the rest stayed on disk.
- **Kept as it is:** Remove's count still takes a full snapshot, hashing the worktree's files on the UI thread (twice for `Apply, then remove`). A count from `git diff --name-only <from>` against the working tree was considered and not done: it leaves out untracked files, which are the new files an agent makes, so the question would undercount the very work it warns about. The pause is a documented limit (`docs/KNOWN_ISSUES.md`), not data loss.

## Consequences

- Each changed file version adds a loose object to the user's repository. `git gc` keeps them while the refs exist; deleting the refs (the notice gives the command) lets them go.
- File modes on Windows are recorded as `100644`, and symlinks and submodules are skipped. Restore writes content only.
- Restore and Reject on binary files run `git` on the UI thread for one confirmed action: a short pause, not a frame-budget issue.
