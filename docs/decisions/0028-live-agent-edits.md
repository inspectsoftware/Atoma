# ADR 0028: Agents' edits show in the editor as they land

- Status: **accepted** by the owner on 2026-11-19.
- Date: 2026-11-19
- Decided by: project owner, 2026-11-19: "how about viewing changes done in real-time by the agents in the IDE itself?"
- Builds on ADR 0010 (an agent's write to an open file goes through its buffer) and M11's Follow.

## Decision

1. **The lines an agent just changed are tinted** in the editor, in the accent, fading out over 4 seconds. The main window's active file shows it, and so does the agent window's file view. The lines come from a diff of the text before the write against the text written (files over 20,000 lines are not tinted).
2. **Follow goes to the write.** With Follow on, the shown thread's write opens the file at its first changed line, in the main window and in the agent window's Code column. Before, Follow went only where a tool said it would work.
3. Only writes the agent makes through Atoma Code count (ACP's `fs/write_text_file`), from any thread, shown or in the background. A file an agent's command changes on disk is reloaded as any outside change is, without a tint.

## Not taken

- Opening files without Follow: an agent working in the background would take the editor from the user.
- Showing the text as it is typed, character by character: ACP sends a file's whole new text at once.

## Consequences

- `Decorations.live` in `code_view.rs`; `AgentPanel::live_bands`; `poll_session` records each write's lines.
- The tint's lines are those at the time of the write: typing above them within the 4 seconds leaves the tint a line off.
