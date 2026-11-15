# ADR 0022: The agent window

- Status: **accepted in direction** by the owner on 2026-11-15; the layout below is the builder's and waits for the owner's review of the built window.
- Date: 2026-11-15
- Decided by: project owner (the direction), in three messages of 2026-11-15:
  - "make the Agents tab similar to how T3Code works where it opens a new window where you can assign tasks to agents, edit the code that they output";
  - the window replaces the agent panel ("replace it");
  - build it, and report when it is done.
- Evidence: roadmap M17; research 0005 Part B (T3 Code); `agent_ui.rs` as built in M5 to M11; egui 0.37's viewports, read in source (`Context::show_viewport_immediate`).
- Changes: ADR 0008 decision 4 (the right dock) and design spec §4.26 (the panel's frame). ADR 0010 and ADR 0011 stand: the threads, the agents and the policy are the same.

## Context

- **What was there.** The agent panel sat in the right dock of the main window, 320 to 720px wide (ADR 0008). It showed one thread; other live threads were chips in a strip, and older ones a menu. A changed file opened in the main editor.
- **What the owner asked for.** A window of its own, where tasks are given to agents and the code they write is edited.
- **What T3 Code does** [V, research 0005]: a list of threads at the side with their states, the conversation in the middle, and the changes beside it. T3 Code has no code editor; AtomaCode has one, which is the part the owner adds.
- **egui** [read in source]: a second native window is a viewport. An immediate viewport's contents are drawn by a closure that may borrow the app's state; both windows then repaint together. Where the backend can't open a second window, egui shows the viewport as a floating window inside the first.

## Decision

1. **A window of its own.** The agents live in a second OS window, titled `AtomaCode Agents`. The right dock is gone.
   - The `AGENT` button, the status bar's third toggle and Ctrl+Alt+B (`toggle_agent_panel`, whose id stays) open and close it.
   - Closing the window stops no agent: threads keep running, as they did with the panel hidden.
   - Its size and whether it was open are kept with the session.
2. **An immediate viewport.** The window is drawn from the main window's frame, with plain `&mut` access to the panel and the editors.
   - A deferred viewport would repaint on its own, but its state would have to move behind `Arc<Mutex>`. Not needed yet: the transcript draws in 0.2 ms [measured, M5c].
   - Without a second window (the headless tests) egui embeds it; nothing else changes.
3. **Three columns.**
   - **Tasks** (left): `New task`, then this folder's threads. The live ones come first with their state (`Needs you`, `Working`, `Done`, `Stopped with an error`, `Idle`), then the earlier ones. A click shows a thread. It replaces the strip of chips and the history menu.
   - **Conversation** (middle): what the panel was: the agent chip, the transcript with its cards, the worktree strip and the composer. Giving a task is `New task`, an agent picked on the chip, and a message.
   - **Code** (right): the files the thread changed, and the one picked in a code view that can be edited.
4. **The code view is a second view of the editor's own buffer.**
   - Picking a file opens it as a tab in the main window and shows the same text here. An edit in either window is in both; undo, the unsaved mark, saving and the language server see one text.
   - The lines the thread changed are marked in the gutter, against the text from before its first change.
   - `Save` (Ctrl+S in the window), and `Open in editor`, which brings the main window forward at that file.
   - A tool card's location and a Changes card's `Open` show the file here.
   - For two views of one document, `CodeView` now reads the document's edit journal to know what changed. The document's single "changed from" mark, made for one view, is removed.
5. **Deleting a thread.** A thread that isn't running a turn can be deleted from the Tasks column, after a confirmation: its file, its worktree if it has one, and its checkpoint ref.
   - **Amended 2026-11-15:** in a folder that isn't trusted, git is off (ADR 0007 decision 2), so a thread with a worktree or checkpoints is not deleted: the trust question is asked and the thread stays until it is deleted again once the folder is trusted.
6. **The window answers in the window.** The confirmations for Reject, Restore and Delete, and the panel's status messages, show there, not in the main window.

## Not in this step

- Code intelligence in the window's code view: completion, hover, squiggles and the find bar stay in the main editor. `Open in editor` is one click.
- Pasting an image, and `@symbol`.
- A thread list across folders, and tasks that outlive the window: an agent still stops when AtomaCode closes or another folder opens.
- Git operations in the window (commit, push, pull request).

## Consequences

- With the window open, every repaint of one window repaints the other.
- ADR 0008's capacity table no longer has an agent column: the editor keeps the main window's width.
- The main window's Follow, Reject and review flows now happen in the agent window. The Changes card is unchanged.
- `session.agent_width` is the window's width; `agent_height` is new. Older session files load.

## Verification

Done on 2026-11-15; the numbers are in `docs/STATUS.md` (M17).

- Headless tests: the window draws; a file picked in it opens as a tab and edits one buffer; a thread is deleted with its file; two views of one document both follow edits.
- The 100k-line keystroke benchmark holds (the code view's change detection moved to the journal): median 0.19 ms.
- On screen: the real second window opens and AtomaCode quits cleanly with it open. Its contents were looked at in a picture drawn in the main window, because egui 0.37 answers a screenshot request for the main window only.
- **Not possible here:** real agents (the owner's logins), and a hand check.
