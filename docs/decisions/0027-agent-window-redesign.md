# ADR 0027: The agent window's new look

- Status: **accepted** by the owner on 2026-11-19; the result waits for the owner's review.
- Date: 2026-11-19
- Decided by: project owner, 2026-11-19: "time to re-design the Agents window", with a picture of Claude Code+'s window as "an inspiration of what the design should ultimately look like".
- Changes the layout of ADR 0022, ADR 0025 and ADR 0026. No feature is added or removed. ADR 0015 (the square, uppercase look) still holds for the main window.

## Decision

1. **The agent window has controls of its own** (`agent_ui/soft.rs`): rounded (7px; cards 12px), labels in sentence case at 12px, line icons drawn in code. The main window keeps `paint.rs`. Colours stay the theme's tokens, Paper and Negative.
2. **An icon rail** at the left edge, 48px: Atoma Code's mark, then a button per page (Threads, Inbox, Board, Automations; GitHub, Usage, All folders, Remote access). Each has a tooltip and a screen-reader name. The Inbox button carries a dot while a thread needs you. It replaces the page pills and the `More` menu.
3. **The Threads column** (was Tasks), 264px (232 to 400): the folder's name, a search button that shows the field, a `New thread` row, then one-line rows under `Pinned`, `Threads` and `Earlier`. A row has a state dot (a ring for an earlier thread) and, at the right, its state or its age. `Earlier` lists 8, then `Show n more`. The agent's name is in the row's tooltip.
4. **The conversation is a centred column** at most 760px wide, as are the composer and the strips over it. The scroll bar stays at the pane's edge.
5. **A bar over the conversation,** 44px: the thread's name, then icon buttons: find, terminal, side panel, and `···` for the Thread menu.
6a. **The agent's options are named** (amended 2026-11-19; the owner picked this from three prototypes, branch `prototype/composer-options`). Under the card, at the left and wrapping: `Mode` and each option the agent reports, with its name before its control: a menu for a list (each row with the agent's description, 5 rows and then `More`), segments for levels, a switch for on and off. The agent chip stays at the right. A `mode` option is left out when the agent reports its modes too.
6. **The composer is a card:** what goes with the next message as chips over the field; under the field `+` (Attach files…, Snap a picture of, Follow) and a round send button, which is the stop button while a turn runs. Under the card: the agent's mode at the left, its options and the agent chip at the right. The agent chip's menu is what the header chip's was.
7. **The Environment card** at the right, 300px, when the Code column is closed and the window is wide enough: Changes (opens the diff), where the thread works, the branch (read from `.git/HEAD`, no git is run), Commit & push; Tools (Terminal, Browser); Other threads, Subagents and Usage when there is something to say; Editor (Editor view, Main window).
8. **The Code column opens when it has something to show:** a file picked, the diff, the browser, a thread side by side, or `Editor view`. The bar's side panel button closes it, and otherwise shows or hides the card.
9. **The status message** is a small card over the top of the window for 10 seconds, not a strip along the bottom.

## Not taken

- The reference's project list with every folder's threads in one column: All folders is still a page, as a folder opens in the main window first (ADR 0026).
- Its `Recap`, rate limits and pull request link: they need a model of Atoma Code's own, an account, or a link Atoma Code doesn't keep.
- A new palette: the theme's tokens are the brand's.

## Consequences

- New: `agent_ui/soft.rs`, `agent_ui/shell.rs`. `AgentPanel::tasks`, `header` and `task_row` are replaced; `thread_menu` hangs from the bar's button.
- A strip over the conversation sits in the column through two margins of 127 points each: in a pane wider than about 1270 points it starts left of the column.
- The Environment card isn't shown under 780 points of conversation and card together; everything on it is also in the bar, the Thread menu or the rail, except the branch's name.

## Verification

Done on 2026-11-19; the numbers are in `docs/STATUS.md`.
