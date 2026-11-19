# ADR 0026: The rest of Claude Code+ in the agent window

- Status: **accepted** by the owner on 2026-11-19; the layout is the builder's and waits for the owner's review.
- Date: 2026-11-19
- Decided by: project owner, 2026-11-19:
  - "begin work on the things you left out + terminal and everything else that needs to be added" (after ADR 0025);
  - asked about the four items AGENTS.md needs approval for, approved all four: the browser pane (`wry`, WebView2), computer use and App Snap (new `unsafe` Win32 code), keep-awake and Windows notifications (`unsafe`, the `windows` crate), remote access (a network server).
- Builds on ADR 0025. ADR 0017 (the MCP server) gains tools; ADR 0007 (trust) gates the GitHub page as it gates git.

## Decision

1. **Terminal.** A shell per thread at the bottom of the agent window, in the folder its agent works in (its worktree, if any): the `Terminal` chip or Ctrl+`. `Send output` attaches its last 200 lines to the next message. It is `terminal.rs`'s terminal, with the `[terminal] shell` setting.
2. **Small things.**
   - **Snooze** a thread (30 min, 1 h, 2 h, tomorrow 09:00): it leaves the list and comes back with a reminder.
   - **Open-thread tabs** above the conversation, the 6 last shown.
   - **Search inside threads:** two letters or more also look at every message (each file read once, again when it changes).
   - **Pinned messages**, a strip that scrolls to them; **Quote in reply**.
   - **Continue** after a stop or an error, or **Continue with** another agent; **Continue this thread with …** on the agent chip; `@agent message` sends a message to another agent. A handoff is a fork with that agent (ADR 0025 decision 3).
   - **Resume after a quit:** a thread working when Atoma Code closed is offered (`Resume`, `Dismiss`) when its folder opens again; it is never resumed unasked.
3. **Inbox** (a page): what needs you, with each question answered in place; started to-dos to review; the threads worked on today with their last answer. **Usage** (a page): each thread's context and cost as its agent reported them, and the folder's total.
4. **Agent tools** over Atoma Code's MCP server (ADR 0017). Each agent session's token names its thread, so a tool knows who asks.
   - `threads_list`, `thread_create`, `thread_read`, `thread_send`, `todo_add`.
   - `show_visual`: a card in the conversation with Markdown (tables, checklists) and choices; a click sends the choice as the next message.
   - **Hubs** are built on them: `New hub…` starts a coordinator with a goal and a number of workers (1 to 8), told to split the goal with `thread_create`, follow it with `thread_read` and combine the work. Workers list under it; `thread_create` stops at the hub's number (8 for any other thread).
5. **GitHub** (a page), through the user's own `gh`: the folder's open pull requests with their checks, and its issues. `Send to agent`, `Ask`, `Open on GitHub`. **Auto-fix CI** per pull request: when its checks fail on a commit not tried yet, a thread gets the failure to fix and push (read every 2 minutes while one is on). It needs a trusted folder.
6. **All folders** (a page): every folder's threads; one of another folder opens that folder first (not with unsaved files).
7. **Keep awake** (`agents.keep_awake`, on): while a turn runs, Windows doesn't sleep (`SetThreadExecutionState`).
8. **Notifications** (`agents.notifications`, on): what flashed the taskbar is also a Windows toast. Atoma Code names itself `Atoma.AtomaCode` (`SetCurrentProcessExplicitAppUserModelID`); the installer's shortcuts carry the same id, as Windows shows a desktop program's toasts only so. The `windows` crate was in the lock file already.
9. **Computer use** (`screen.rs`): `computer_screenshot`, `computer_click`, `computer_type`, `computer_key`, `computer_scroll`, through GDI and `SendInput`. **Off for every thread** until the user turns it on in its Thread menu; each action is a line in the thread. Pictures are at most 1280 wide and coordinates are in their pixels. Primary monitor only. **App Snap:** the composer's `Snap` takes a picture of a window or the screen for the next message.
10. **Browser** (`browser.rs`, `wry` 0.57 on WebView2): `Browser` in the Code column, a view laid over the column with Back, Reload, an address and `Send page`. Its own profile in the state folder: none of the user's logins. Agents use `browser_open`, `browser_read`, `browser_click`, `browser_type`, `browser_run`. The view is a child of the agent window, found by its title; it goes when the window closes.
11. **Remote access** (`remote.rs`, a page): off until turned on. It listens on every interface at a port the system picks; the address carries a fresh 256-bit token after `#` (never sent by browsers), which the page sends as a header; the API refuses without it (compared in constant time). The page lists the threads, answers questions and sends messages, and builds its elements with `textContent`. **Plain HTTP:** for a network the user trusts; the page says so.

## Not taken

- Accounts, billing, sync and the Synara cloud: Atoma Code has no service of its own.
- Device preview (iOS and Android simulators): no simulator on this Windows machine, and no owner request beyond parity.
- Inline visuals' sandboxed HTML: cards are Markdown and choices.
- Composer prediction and skills chips: they need a model of Atoma Code's own, or the Claude SDK.
- A QR code for remote access (a new crate): the address is shown to copy.
- Browser annotations (click an element to send it): `Send page` sends the page.

## Consequences

- New: `screen.rs`, `browser.rs`, `remote.rs`, `github.rs`, `awake.rs`, `toast.rs`, and `agent_ui/` `term.rs`, `more.rs`, `inbox.rs`, `tools.rs`, `github_ui.rs`, `folders.rs`, `remote_ui.rs`, `browser_ui.rs`.
- `wry` brings `webview2-com` and its own crates (about 60 for Windows; the lock file lists Linux's too, unused). `windows-sys` gains GDI, input, window and power features; `windows` gains notification features.
- `Meta` gains `snooze_until`, `pins`, `resume`, `cost`, `context`, `worker`, `hub` and `computer`; `Item` gains `Visual`, which an older build skips as an unreadable line.
- The MCP server lists 21 tools.

## Verification

Done on 2026-11-19; the numbers are in `docs/STATUS.md`.

- Headless tests for each part; a real screen capture (ignored test, run here); a real WebView2 view loading a page and reading its text back; the remote API refusing without the token and answering with it.
- **Not possible here:** real agents, real toasts (they need the installed shortcut), Auto-fix against a failing pull request, another device on the network, a hand check.
