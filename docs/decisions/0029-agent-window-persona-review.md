# ADR 0029: Fixes from the agent window's persona review

- Status: **accepted** by the owner on 2026-11-19 ("begin work on all of them").
- Date: 2026-11-19
- Decided by: project owner, 2026-11-19, after a review in which four personas walked through the agent window (Maya, a careful solo developer; Dev, a studio lead running many agents; Sam, a designer new to agents; Lee, a keyboard user on a small screen). Their 45 findings, checked against the code, are the list this ADR works through.
- Changes ADR 0022, 0025, 0026 and 0027 where they differ.

## Decision

**Layout.** The Code column's limits come from the room the rail and the Threads column leave, so the conversation keeps 420 points; the Environment card needs 720. The Threads column folds to the rail (Ctrl+B, or the rail's Threads button while on Threads). The Code column's header leaves out the file name when there's no room.

**Feedback where the user acted.** What the app does for the agent window (a reject, Commit, Pull, Push, New branch, and git's answer within 2 minutes) shows in the window's notice as well as the main window's status bar. A failed start says what to try and has Restart; its error shows once. A refused undo says why and what still works.

**Git.** The Commit strip lists the files git reports, this thread's first, each with a box; its button says how many and to which branch. `New branch…` makes a branch and switches to it. Pull and Push name the branch and the upstream, and ask first in a strip. The panel gets git's state from the main window (`GitView`) when its generation changes.

**Words.** Undo has one verb: `Undo this part`, `Undo file`, `Undo this turn`, `Undo everything from here…`. Hunk headers read as `Lines 5–8`. Effort's levels say what they mean; `Xhigh` is `Extra high`. The model button says `Default (Opus 5.5)`; a long model list's rest is `Older models`. The empty thread gives an example request. Permission choices say what each does; Reject isn't red.

**Safety.** A mode whose id or name says it skips the agent's questions (bypass, yolo, full access) asks first. The orange Mode says why on hover. Esc stops a turn only when pressed twice within 2 seconds; in an idle box it does nothing.

**Keyboard.** Ctrl+1 to Ctrl+8 open the rail's pages; Ctrl+K searches the threads (Enter opens the first, Esc clears); Ctrl+L focuses the message box; Alt+P pins Find's current match; Ctrl+Shift+Enter sends the terminal's output, from the shell too; Ctrl+Shift+E steps the effort, and Left and Right change it. The message `···` menu shows on focus and on Find's current match; the transcript's toggles have names and focus rings. Ctrl+F after a click in the Code column's file finds in that file.

**Reviews.** A comment keeps the text of its line and sends it (`file:10 \`the line\`: comment`); a commented line shows and edits its comment; the comments chip lists them, each with its own ×. The Code column's diff in Last turn mode has `Undo this part`. An undo of `Undo this part` (Ctrl+Z) is recognised (`FileChange.earlier`), so the file's other undos still work. A permission card's long diff can be shown whole.

**Several agents.** A hub's worker tells its coordinator, as a message, when it finishes, waits for the user or fails. The coordinator's row sums up its workers and takes their most urgent state; its Environment card lists them. One rule for "needs you" (a question open, or the agent failed), cleared once answered, counted the same in the rail, the Inbox, the card and the list. The Inbox lists finished threads to review; Today and Board cards show each thread's state. Usage shows today or every thread, puts workers under their hub with its total, and opens a thread on click. A Board to-do can start with another agent. The agent menu works while a turn runs. Side by side is on a background thread's row.

**Other.** A login keeps the unsent message and puts it back in the box. The options row says when the mode and model will appear. The Automations form shows its default time, takes an agent, and adds only with a name and a prompt. Follow is a switch in the options row; the live tint stays while the writing turn runs. GitHub's `Send to agent` fills the box instead of sending.

## Not taken, or only in part

- `Undo everything from here` on the Changes card (it stays in the message menu).
- Keeping a hub's coordinator "Working" until its workers end; hubs still have no goal for Keep going.
- A confirmation for Auto and Accept edits (only modes that skip every question ask).
- A caution colour for "always" permission choices.
- Up and Down in the thread search; F6 between regions; moving focus into a page when it opens; a key for the model menu; typing to filter the model list.
- Highlighting the matched words in Find (the item is outlined).
- An Undo action on the notice; a reject of a file not open in a tab still can't be undone.
- The Code column's find moves the main editor to the match too.
- A worker that needs the user listed at the top as well; a tag for automation runs in Usage.
- A text size setting apart from zoom.
- Starting a Board to-do in a worktree or as a hub; a hub card following its workers.
- More than one side-by-side pane.

## Consequences

- `GitAsk::CommitAll` is now `Commit(message, paths)`; `GitAsk::NewBranch` is new. `PanelEvent::Status` from the panel also reaches its notice; `AgentPanel::notify` and `set_git` are new.
- `FileChange.earlier` is a new optional field (older threads read it as empty).
- Review comments carry the line's text; `Session.unsent` keeps a message a login stopped.
