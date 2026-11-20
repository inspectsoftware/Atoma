# ADR 0009: Concurrency and processes

- Status: **accepted**. The owner decided on 2026-11-12:
  - our own reviewed `unsafe` in `proc.rs` for Job Objects and process groups;
  - `imara-diff` and `pulldown-cmark` approved;
  - Output channels with a chip, plus a log file.
- Date: 2026-11-12
- Decided by: project owner
- Context:
  - From M5 on, AtomaCode runs other programs and talks to them: ACP agents (M5), language servers (M6), a terminal shell (M8), git (M9), formatters, tasks and debug adapters (M12).
  - Spike S1 (research 0007) drove four ACP agents on Windows from a plain thread. Spike S2 (research 0008) drove luau-lsp over stdio.
  - This ADR fixes how those processes are started, stopped and read, before the first of them ships.
- Markers: [V] verified this session (run, or read from source); [U] unverified; [H] hypothesis.

## Decision (proposed)

1. **No async runtime in the UI process.**
   - Work off the UI thread runs on `std::thread`s.
   - Each child pipe gets one reader thread, which feeds a `std::sync::mpsc` channel and wakes the UI with `request_repaint`.
   - An ACP connection (M5) runs on one thread inside `futures::executor::block_on`. S1 showed this works with the `agent-client-protocol` crate, and its dependency tree has no tokio [V].
   - Timers are channel timeouts or one timer thread per connection, never a runtime [V that the crate has no timers].
2. **One module starts every child process: `proc.rs`.** Nothing else calls `std::process::Command`.
   - **Windows:**
     - The child starts with `CREATE_NO_WINDOW | CREATE_SUSPENDED`. It is assigned to its own Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and only then resumed.
     - Killing the child terminates the whole job. When AtomaCode exits or crashes, Windows closes the job handle and kills the tree.
     - Starting suspended means no grandchild can be created before the assignment.
   - **macOS and Linux:**
     - The child leads its own process group (`std`'s `process_group(0)`, safe). Killing it sends `SIGKILL` to the group.
     - A crash of AtomaCode closes the pipes. Every agent in S1 exited on stdin EOF [V on Windows], but a grandchild that ignores EOF survives on Unix [H]. This is accepted and listed in KNOWN_ISSUES.
   - **Stopping:** close stdin, wait up to 1 s, then kill the job or group (S1's order).
   - **The `unsafe`:** it is confined to `proc.rs`, behind a safe API, about 80 lines.
     - Windows: `CreateJobObjectW`, `SetInformationJobObject`, `AssignProcessToJobObject`, `TerminateJobObject`, and resuming the suspended thread through a ToolHelp thread snapshot. This is the same technique process-wrap uses [V, its `windows.rs`].
     - Unix: one `libc::kill`.
   - **Gate test:** a child that starts a grandchild (`ping`) is killed, and the grandchild dies too, on all 3 OSes in CI.
3. **Programs are found without a shell.**
   - On Windows, `PATH` × `PATHEXT` is searched.
   - **An npm `.cmd` shim is read, not run.** AtomaCode runs `node.exe <script>` (the `node.exe` next to the shim, else `node` on `PATH`) with the shim's arguments. The format is checked against the template in npm's own `cmd-shim` 8.0.0 and against an older generated shim [V].
   - Any other `.cmd` or `.bat` is refused with a clear error. Nothing runs through `cmd.exe`, which avoids its argument re-parsing.
4. **On macOS and Linux, a GUI launch reads the login shell's environment once**: `$SHELL -l -i -c` printing the environment between markers, with a 10 s timeout. Programs started from Finder or a desktop entry then see the user's `PATH` (nvm, Homebrew). A launch from a terminal keeps its own environment.
   - **Amended 2026-11-20 (user study item lang-28): `PATH` is read again when asked.**
     - **Why:** programs were looked up on the `PATH` AtomaCode started with, so one installed while it ran (Node.js, a language server) was not found until a restart, and the install sheet said to restart.
     - **Now:** `proc::refresh_path` reads the user's `PATH` as a program started now would get it, and appends the folders AtomaCode's `PATH` lacks; the folders already there keep their order, so a `PATH` from a terminal (a virtual environment first) still wins. On Windows it runs `reg query` for `Path` under `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment` and `HKCU\Environment` (machine first, as Windows does), expanding a `REG_EXPAND_SZ`'s `%NAME%` from AtomaCode's own environment; elsewhere it runs the login shell again, also after a launch from a terminal. The result is kept behind a lock (`proc::add_to_path`); `proc::command` and new terminal tabs pass it to what they start. It blocks, so callers run it on a thread (`refresh_path_in_background`): the install sheet's Look again, the install watch every 3 seconds, and the window getting the focus back, at most every 30 seconds.
     - **No `unsafe`:** reading the registry through the Win32 API would need it; `reg.exe` does not. One `reg query` took about 5 ms [measured, one run].
     - **Limits:** `reg` writes non-ASCII text in the console's code page, not UTF-8, so a folder with such a name is skipped; an entry naming a variable AtomaCode's environment doesn't have is skipped too; a key that can't be read adds nothing.
     - **Amended again 2026-11-20 (review of lang-28):**
       - **Windows reads `reg export`, not `reg query`:** `reg export <key> <file> /y` writes a UTF-16 file in the temp folder (deleted at once), so a folder written out with a non-ASCII user name (`C:\Users\José\AppData\Roaming\npm`, as the Node.js, python.org and rustup installers write them) comes through exactly. It lists all the key's values, so a `%NAME%` is expanded from the user's registry variables first (nvm-windows' `NVM_HOME` and `NVM_SYMLINK`, pnpm's `PNPM_HOME`, set by the same install), then AtomaCode's environment (the session's `USERNAME`, `APPDATA`), then the machine's (its `USERNAME` is `SYSTEM` [seen in this machine's export]). Two `reg export` runs took 30.7 ms and 6.8 ms [measured, PowerShell `Measure-Command`, one run each]; still off the UI thread.
       - **Off Windows the login shell is read again only after a launch from the desktop** (when the first read was made). After a launch from a terminal AtomaCode already has the terminal's `PATH`, and an interactive shell started then could take over that terminal. The install watch reads it at most every 30 seconds (a login shell each time) and only looks for the program in between; on Windows it still reads every 3 seconds. Not compiled or run off Windows.
       - **A task's own `PATH`** (as `Path` too, on Windows) keeps the refreshed `PATH` out of its terminal, so the shell gets one spelling.
5. **Framing is shared: `rpc.rs`.**
   - It holds `Content-Length` framed messages over a child's stdio, for LSP (JSON-RPC 2.0, M6) and DAP (M12). Each message is a `serde_json::Value`.
   - The JSON-RPC envelope comes with the LSP client in M6: DAP's envelope is different.
6. **Output gets channels and a log file.**
   - Output keeps one row list per channel: `rustudio` (as today), `AtomaCode` (settings problems, process errors, child stderr), and later one per language server or agent.
   - A channel chip in the Output header switches between them.
   - The `AtomaCode` channel is also appended to `logs/atomacode.log` in the state folder. The file moves to `atomacode.1.log` at 5 MB.
7. **Seams for M5, M6 and M9**, so those milestones don't collide in shared files:
   - **`diff.rs`:** a line diff (`imara-diff`, histogram) into hunks, and into a `buffer::ChangeSet` that turns the old text into the new.
   - **`markdown.rs`:** `pulldown-cmark` parsed into blocks. Each block is laid out once per width, and only visible blocks are drawn. Appending text re-parses only the last block, for streaming.
   - **The edit journal on `Document`:** every edit, undo and redo is appended as `(revision, ChangeSet)` to a bounded journal. `edits_since(revision)` returns the changes in order, or `None` when the reader fell behind and must resync the whole text. LSP sync, the agent action log and the git gutter read it; nothing calls back into them.

## Crates

| Crate | Licence | Status | Why |
|---|---|---|---|
| `windows-sys` 0.61 | MIT/Apache-2.0 | **Already in the build** (through egui/wgpu) [V]; becomes direct, with the Job Object, Threading and ToolHelp features | Job Objects |
| `libc` 0.2 | MIT/Apache-2.0 | **Already in the build** [V]; becomes direct, on Unix only | `kill` on a process group |
| `imara-diff` 0.2.0 | Apache-2.0 | New. With default features off it brings `hashbrown` and `foldhash`, both already in the build [V] | Histogram diff, used by Helix and gitoxide [U] |
| `pulldown-cmark` 0.13.6 | MIT | New. With default features off it brings `bitflags` and `memchr` (in the build) and `unicase` (new, small) [V] | CommonMark parsing |

## Consequences

- `proc.rs` is the only place with `unsafe` for processes, and it needs the owner's review (AGENTS.md).
- A crashed AtomaCode leaves no process tree behind on Windows. On Unix only the direct children are guaranteed to go, since they exit on EOF.
- Agent presets (M5) launch npm agents through their shims without `cmd.exe`, as S1 recommended.

## Alternatives considered

- **`process-wrap` 10.0.1.**
  - Its std `JobObject` wrapper creates the job with `kill_on_drop = false` (`src/std/job_object.rs`, line 106) [V], so an AtomaCode crash would leave the tree running. That is the case S1 says must be covered.
  - It adds `nix` on Unix [V].
  - Using it would mean patching or forking it. Its suspend-assign-resume technique is reused here.
- **The ACP crate's `AcpAgent`.** It kills only the direct child on Windows [V, S1], has no working directory, and has no spawn-flag hook.
- **tokio** for processes and timers: a runtime in the UI process for what threads already do. S1 needed none.
- **Running `.cmd` shims through `cmd.exe /C`.** It is simple, but `cmd.exe` re-parses arguments, a known injection class. It also leaves a console host in the tree.
- **Writing the diff and Markdown parsers ourselves:** both are well-specified problems with mature crates. A homemade CommonMark parser is a large, slow-to-verify job.
