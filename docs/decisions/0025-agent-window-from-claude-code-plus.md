# ADR 0025: The agent window takes Claude Code+'s features

- Status: **accepted** by the owner on 2026-11-19 (the direction and the scope); the layout is the builder's and waits for the owner's review of the built window.
- Date: 2026-11-19
- Decided by: project owner, 2026-11-19:
  - "combine Claude Code+ we have with the current Agents window in Atoma Code. Don't copy it 1:1, just enough to be usable and have all the same features";
  - asked which groups, picked all four: the core gaps, review and git, multi-agent, automations and more;
  - asked how to handle what ACP can't do, picked "ACP, degrade": keep ACP for every agent, emulate where possible, hide a control the agent can't back.
- Evidence: Claude Code+ is the owner's Claude-only fork of Synara (a TypeScript desktop app on the Claude Agent SDK). Its features were listed from its docs and sources (`docs/core-concepts.md`, `apps/web/src/components`, `packages/contracts/src/orchestration.ts`). The agent window as built in M17 (ADR 0022).
- Changes: ADR 0022 decision 3 (the columns) and its "Not in this step" list (pasting an image is now in). ADR 0010, 0011 and 0016 stand: the threads, the agents, the policy and the checkpoints are the same.

## Context

The agent window had threads with their states, delete, worktrees, checkpoints with Reject and Restore all, permission questions, the agent's modes and options, a queue, a pinned plan, `@` mentions, slash commands and the usage. Claude Code+ has more around the same core. Two things set the limits:

- **ACP.** Atoma Code talks to every agent over ACP. ACP 5.2 has no fork, no rewind and no subagent field. Claude Code+ gets those from the Claude Agent SDK.
- **No new dependency.** egui 0.37 already hands over a pasted image (`Event::PasteImage`), `image` encodes it as PNG, `rfd` picks and saves files, and the main window's git does commit, pull and push.

## Decision

Each Claude Code+ feature in Atoma Code's terms. "Degraded" marks one that ACP can't back as Claude Code+ does.

1. **Tasks column.**
   - Search (title, agent, state), **Pin** (first in the list), **Archive** (hidden until `Show archived`), **Rename…**, all on the row's menu and kept in the thread's file (`Meta`).
   - Live threads list by how much they need you: Needs you, Stopped with an error, Done, Working, Idle; then the earlier ones.
   - Pages: **Threads**, **Board**, **Automations**.
2. **Transcript.**
   - A finished turn folds its steps (thoughts, tool calls, plans, answered questions, all but its last answer) under one `▸ Worked for 1m 12s · 7 steps` row; a click unfolds it. A turn keeps how long it took (`TurnEnd.secs`). While a turn runs, `Working for …` shows beside Stop.
   - **Ctrl+F** finds in the thread (messages, thoughts, errors, tool titles), with Next, Previous, a count, and the match's turn unfolded.
   - A message's `···` menu: **Copy**, **Fork from here**, **Edit and resend**, **Revert files to here…**.
3. **Fork, edit and resend, side chats (degraded).** ACP can't fork a session. A fork is a new thread holding the items before the point, with a new agent session. The conversation so far goes with its first message, once, as text (`Meta.seed`). Edit and resend is a fork before the message, with its text in the composer. A **Side chat** (Thread menu) is such a fork of the whole thread, listed under it (`↳`). It doesn't expire, as Claude Code+'s do; delete it as any thread.
4. **Revert files to here** puts back every file the turns from that message on changed, newest turn first, as Restore all does on each Changes card (ADR 0016), after a sheet. Files changed since, or not this thread's alone, are left, and the status says so. The conversation stays (degraded: ACP can't rewind a session).
5. **Composer.**
   - A thread's unsent text stays with it (`Meta.draft`) when another thread is shown.
   - **Attach** picks files and images; Ctrl+V pastes an image; dropping a file still works.
   - Queued messages are listed, each with **Edit** (back into the field) and **Remove**.
   - A strip names the subagents the running turn started. shortcut: Claude's `Task` and `Agent` tools, by title, since ACP has no subagent field (degraded).
   - Effort, fast mode and the model are the agent's own session options, which the composer already shows as chips when the agent offers them. Nothing is added: a control ACP can't back stays hidden.
6. **Review and git.**
   - The Code column has **Code** and **Diff**. Diff shows the picked file against its text before the thread's last turn on it (**Last turn**), or before its first (**All turns**, to the text now).
   - A click on a diff line writes a review comment. The comments go with the next message as `file:line: comment`, and a chip counts them.
   - The header's **Thread** menu: **Commit all…** (stage every change, then commit, with the thread's title as the first message), **Pull**, **Push**, **Create pull request** (`gh pr create --fill` in a terminal). They run on the folder's git through the main window, and need a trusted folder (ADR 0007).
7. **Side by side.** A background thread's menu has **Show side by side**: its transcript takes the Code column's place, live, and its permission questions can be answered there. **Show** makes it the thread you write to; **Close** brings the Code column back.
8. **Goals.** **Set goal…** gives a thread an objective, shown in a strip. With **Keep going** on, when a turn ends well the next starts by itself ("Keep working toward the goal…"), until the agent ends a reply with `GOAL MET`, a turn fails or asks a question, Stop, or 20 turns in a row.
9. **Board.** To-dos for the folder (`board.json` beside its threads) in five columns: To do, Running, Needs you, Review, Done. **Start** gives one to the agent for new threads in a new thread; from then its column follows the thread.
10. **Automations.** A name, a prompt, every N minutes or daily at HH:MM (local time), and a new thread per run or one thread for every run. They run in the background, with the agent for new threads at the time they were made, **only while Atoma Code is open on the folder**. A run that asks permission waits in Tasks as Needs you. Run now, Pause, Open last run, Delete.
11. **Notifications.** When a background thread needs you, finishes or fails while neither window has the focus, the taskbar flashes (`RequestUserAttention`). No OS notification: that would need a new dependency.
12. **Export…** saves the thread as Markdown.

## Not taken

- Claude Code+'s browser pane, computer use, device preview, App Snap, remote and multi-computer access, accounts, billing and usage analytics: separate products, or the cloud.
- Hubs (a coordinator with worker threads), Spaces, projects across folders, the inbox's daily recap, snooze, the open-thread tab strip: the Tasks column, Board and side by side cover the same need here.
- Inline visuals (`synara_show_visual`), composer prediction, `@agent` mentions, skills chips: they need the Claude SDK or a model of Atoma Code's own.
- Auto-fix CI and a PR inbox: they need GitHub's API.
- Search inside the bodies of threads that aren't open: `Thread::list` keeps only their fields.

## Consequences

- `Meta` gains `pinned`, `archived`, `goal`, `keep_going`, `parent`, `side`, `seed`, `draft` and `automation`; `Item::TurnEnd` gains `secs`. All are optional, so older thread files load, and files written now load in the older build, which ignores them.
- New: `board.rs` (the board and automations), `agent_ui/work.rs` (what the window does), `agent_ui/pages.rs` (the Board, Automations and the Diff).
- `AgentPanel::tick` runs once a frame from the app and looks at the automations every 20 s.
- The transcript is drawn by one function for the shown thread and the one side by side.

## Verification

Done on 2026-11-19; the numbers are in `docs/STATUS.md`.

- Headless tests: turns fold and unfold; find matches messages and tool titles; a fork and a side chat carry the conversation once; rename, pin, archive and a draft reach the thread's file and the list; the board keeps its to-dos; an automation's schedule; a diff row's line.
- The transcript benchmark, before and after.
- **Not possible here:** real agents (the owner's logins), a hand check, a picture of the second window.
