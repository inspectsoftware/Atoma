# ADR 0010: Harness architecture

- Status: **accepted** 2026-11-13. The owner approved every point in "Decisions for the owner" as written, including both crates.
- Date: 2026-11-13
- Decided by: project owner
- Context:
  - Roadmap M5 is the harness MVP: AtomaCode drives coding agents over the Agent Client Protocol (ACP) in a panel on the right dock (ADR 0008).
  - ADR 0009 already fixes the process model: no async runtime in the UI process, every child started by `proc.rs` in a kill-on-close Job Object, one `futures` executor thread per ACP connection.
  - Spike S1 (research 0007) drove Claude (`claude-agent-acp`), Codex (`codex-acp`), Gemini (`gemini --acp`) and a custom agent from a plain thread on Windows. Its logged-in runs are still open (research 0007, section 6).
  - Agent choice, login and permission defaults are in ADR 0011. This ADR covers how the harness is built.
- Markers: [V] verified (run, or read from source); [U] unverified; [H] hypothesis.

## Decision (proposed)

1. **ACP is the only agent protocol in v1.**
   - Crate: `agent-client-protocol`, pinned to 5.2.x, with no features. Plus `futures` 0.3 for the executor and channels.
   - Neither the `process` nor the `stdio` feature is used. With neither, the crate brings no async runtime [V, research 0007 §2.1].
   - Native Claude or Codex drivers stay out of v1 (roadmap, "Out of v1"). The internal model (decision 5) is shaped so one could be added later.

2. **One agent process per thread, started lazily.**
   - The process starts when the thread sends its first message, not when AtomaCode starts or the panel opens. Gemini takes about 2 s and peaks near 0.8 GB at startup [V, S1].
   - A thread's process stops when the thread is closed, when another folder opens, or when AtomaCode quits. Order: close stdin, wait 1 s, terminate the job (ADR 0009).
   - One process per thread costs memory (Claude about 0.4 GB [V, S1]). In exchange, one agent crashing never takes down another thread, which M11's parallel sessions need.
   - **M5 has one live thread at a time.** Switching to another thread stops the live one, and a turn that is running must be stopped first. Parallel threads come in M11.

3. **Transport: our own, over `proc.rs`.**
   - The agent is started with `proc::command` and `Proc::spawn` (Job Object, no console window, the folder as its working folder).
   - A stdout reader thread feeds a `futures::channel::mpsc` stream. A writer thread drains a sink to stdin. Both are wrapped in the crate's `acp::Lines` transport, which is about 50 lines in S1 [V].
   - stderr lines go to an Output channel named after the agent (ADR 0009 decision 6).
   - The reader sees every raw line before the typed parse. That matters because the typed v1 structs drop the fields that schema 1.17 marks unstable [V, S1 §2.3]. AtomaCode reads the few extension fields it needs (for example `_meta`) from the raw JSON.

4. **Threads and messages.**
   - Each live thread has one connection thread running `futures::executor::block_on` (ADR 0009).
   - **UI to agent:** the UI sends commands such as prompt, cancel or set mode on a `futures` unbounded channel. Sending never blocks the UI.
   - **Agent to UI:** events go on a `std::sync::mpsc` channel, followed by `request_repaint`. The UI drains the channel at the start of each frame.
   - **Handlers never wait** [V, S1 §2.3]. Every request from the agent (permission, file read, file write) is answered without blocking the dispatch loop:
     - the handler moves the request's `Responder` into an event and returns;
     - the UI answers from its own thread on a later frame. `Responder` is `Send` [V].
   - A file read needs the editor's unsaved text, which only the UI thread has. So it takes the same path, and costs at most one frame (about 16 ms).

5. **The thread model: Thread, Turn, Item.**
   - **A thread** is one ACP session with one agent in one folder. It stores:
     - its own id, the agent id and the folder;
     - a title (the first prompt's first line, cut to 60 characters);
     - the creation time;
     - the ACP session id, for `session/load`;
     - the last mode.
   - **A turn** is one prompt and everything the agent sends until `session/prompt` returns. It ends with a stop reason: `end_turn`, `max_tokens`, `max_turn_requests`, `refusal` or `cancelled`.
   - **Items** are what a turn holds, mapped from ACP `session/update`:
     - the user message, with any attached selection;
     - agent message text (Markdown);
     - a thought;
     - a tool call: id, title, kind, status, content (text and diffs) and locations;
     - a plan;
     - a permission request, with its options and the answer given;
     - a notice or an error.
   - Updates the panel does not draw in M5 are kept and ignored: `available_commands_update`, `usage_update`, `config_option_update` and `session_info_update`. Their UI comes in M11.

6. **Threads persist as append-only JSONL.**
   - The path is `threads/<folder hash>/<thread id>.jsonl` in the state folder. The folder hash is the one `session.rs` already uses.
   - The first line is a header with a format version (`{"v":1,...}`) and the thread fields. Each later line is one event: an item added, an item updated, a turn ended, or the mode changed.
   - Message and thought chunks are not written one by one. An item is written when it is complete: when the next item starts or the turn ends.
   - **Recovery:** a torn last line (from a crash during a write) is skipped, and everything before it loads. A crash mid-turn loses only the item that was streaming.
   - **No new dependency:** `serde_json` is already in the build. SQLite (T3's choice) is not needed for one file per thread.
   - A past thread opens read-only from its file. `Continue` re-attaches with `session/load` when the agent offers `loadSession` (Claude, Codex and Gemini all do [V, S1]). Without it, the thread stays read-only and the user starts a new one.

7. **AtomaCode owns file access where the agent lets it.**
   - `initialize` advertises `fs.readTextFile` and `fs.writeTextFile`, `auth.terminal: true` (so Claude lists its login methods [V, S1]), and `terminal: false` until M8.
   - **`fs/read_text_file`:** returns the open buffer's text when the file is open (unsaved edits included), and the disk text otherwise. `line` and `limit` apply.
   - **`fs/write_text_file`:**
     - If the file is open, the new text goes into the buffer through `diff::change_set` as one undo step. The buffer is then saved with the crash-safe save. Ctrl+Z in the editor undoes the agent's edit.
     - If the file isn't open, it is written directly with the crash-safe save.
     - The bytes are written exactly as the agent sent them.
     - The text before and after the write is recorded for the turn's review (decision 8).
     - The watcher's hash check already ignores our own writes [V, `editor.rs`].
   - **Confinement:** both methods accept only absolute paths inside the thread's folder. The check runs after resolving `..` and symlinks: the parent folder is canonicalised and compared by path components. Anything else is refused with an error that names the path.
   - **Agents that write to disk themselves** are expected to be the common case: per their source, Claude and Codex never call the client's fs methods [V source, H behaviour, S1]. Then:
     - clean buffers reload silently, and dirty buffers show the CHANGED ON DISK banner (existing behaviour);
     - the review uses the diff the agent reports in its tool call (`{type: "diff", path, oldText, newText}`).

8. **Per-turn review.**
   - When a turn ends, its last row is a `Changes` card listing every file changed in the turn, from both sources in decision 7.
   - Each file expands to a read-only unified diff inside the panel, built from `diff::hunks`. It has two buttons:
     - `Open` jumps to the first changed line.
     - `Reject file` puts the file back as it was before the turn:
       - **AtomaCode wrote it:** the old text goes back into the buffer as one undo step, or onto disk if the file isn't open.
       - **The agent wrote it, and the file on disk still matches the agent's `newText`:** the old text is written back.
       - **The file changed again since:** the button is disabled, with the tooltip `Changed since the agent wrote it`.
       - **The agent created the file** (`oldText` is null): rejecting deletes it, after the confirm sheet.
   - **Limit:** changes made by an agent's shell commands have no diff event, so they are missed. M10's git checkpoints close that gap. The card says `Only changes the agent reported are listed.` when the agent wrote to disk itself.

9. **Cancel.**
   - `Stop`, or Esc in the composer, sends `session/cancel`. Pending permission requests are answered `cancelled`, as ACP requires.
   - The turn ends when `session/prompt` returns `cancelled`.
   - Claude can take up to 30 s to settle a wedged cancel [V source, S1]. Pressing `Stop` a second time stops the agent process. The thread can then continue with `session/load`.

10. **Wire log, off by default.** `agents.wire_log = true` writes `logs/acp-<thread id>.jsonl` in the state folder: every line in both directions, with a millisecond timestamp. It holds prompts and file contents, so it is opt-in.

11. **New modules:**
    - `agent.rs`: the registry, presets, settings and detection (ADR 0011).
    - `acp.rs`: the connection thread, the transport and the client handlers.
    - `thread.rs`: the model and the JSONL store.
    - `agent_ui.rs`: the panel, transcript, composer and cards.
    - `review.rs`: the Changes card and Reject.

    The design is in `docs/ATOMACODE_DESIGN.md` §4.26.

## Build order inside M5

- **M5a, core with no UI:** `agent.rs`, `acp.rs` and `thread.rs`, tested against an in-process fake agent (below).
- **M5b, the panel:** `agent_ui.rs` and the `toggle_agent_panel` command (Ctrl+Alt+B). The session remembers the panel's visibility and width.
- **M5c, review and the gates:** `review.rs`, the benchmarks, and the manual run with real agents.

## Verification (roadmap M5 exit gate)

- **A fake ACP agent**, built on the same crate's agent side, runs in the test process over `acp::Lines` and OS pipes. This is the same transport code as a real agent, without a separate binary.
  - Scenarios: streaming; allow, reject and cancel; reading an unsaved buffer; exact-byte writes; a `..\` path refused; a symlink out of the folder refused; a cancel answering pending permissions; JSONL recovery from a torn last line.
  - Deviation from the roadmap: the roadmap asks for a fake agent *binary*. A bin target in this crate cannot be found reliably from unit tests (`CARGO_BIN_EXE_*` exists only for integration tests, and AtomaCode has no library target). The process side is already covered by M4's gate (a grandchild dies with its parent, on 3 OSes), and every agent starts through `Proc`.
- **Benchmarks:** a transcript of 2,000 items draws in under 8 ms per frame. Zero repaints when idle.
- **Manual run on Windows 10 19044** with real Claude, Codex and Gemini, with their versions recorded. This also finishes S1's open rows: edit routing, `session/cancel` latency, Codex and Gemini modes.

## Consequences

- 2 new direct crates (table below).
- Memory grows with live threads, but M5 has only one.
- Review is weaker for Claude and Codex than for Gemini until M10, because they write to disk themselves.
- The agent panel's slot from ADR 0008 is now used.

## Crates

| Crate | Licence | Status | Why |
|---|---|---|---|
| `agent-client-protocol` 5.2.0, pinned to 5.2.x | Apache-2.0 | New. No features. Its dependency `agent-client-protocol-schema` 1.17.0 comes with it [V, S1 `Cargo.lock`] | The ACP types and connection, the official Rust SDK |
| `futures` 0.3.34 | MIT/Apache-2.0 | New, not in the build today [V, `cargo tree`] | `executor::block_on` and the channels the crate's transport takes |

## Alternatives considered

- **The crate's `AcpAgent` (the `process` feature).** It has no working folder and no Job Object, and on Windows it kills only the direct child [V, S1]. It also brings the smol family of crates.
- **One process per agent, shared by several threads.** It uses less memory, but one crash ends every thread of that agent. M11 needs crash isolation.
- **tokio for the connection.** ADR 0009 rejected it. S1 showed it is not needed.
- **SQLite for threads.** It is a new native dependency, for data that is one append-only file per thread.
- **Writing every chunk to the JSONL file.** It loses less on a crash, but writes thousands of lines per turn. A completed item per line is enough.
- **A diff view in an editor tab.** It gives more room, but it is a new kind of tab. The in-panel diff covers M5, and M10's per-hunk review can revisit it.

## Decisions for the owner

1. Approve the two crates.
2. One agent process per thread, started lazily, with one live thread in M5.
3. JSONL thread files, written per completed item.
4. When an agent writes a file that is open, the agent's edit goes into the buffer as one undo step and is saved (decision 7).
5. Reject on a file the agent created deletes it, after the confirm sheet (decision 8).
6. The wire log is off by default (decision 10).
7. The in-process fake agent instead of a test binary (Verification).
