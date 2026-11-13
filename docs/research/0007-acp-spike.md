# Research 0007: ACP spike S1, driving agents on Windows without tokio

- Date: 2026-11-12
- Trigger: spike S1 of the AtomaCode v1 roadmap. It gates M4 "Concurrency and processes" and M5 "Harness architecture" / "Agent policy".
- Scope: drive Claude (through `claude-agent-acp`), Codex (through `codex-acp`), Gemini CLI (`gemini --acp`) and one custom ACP command from the `agent-client-protocol` 5.2 crate, run on a plain `std::thread` with a `futures` executor.
- Method: a throwaway Rust client outside the repo (section 2), a PowerShell monitor that samples the process tree, and reads of the installed crate and adapter sources. Raw wire logs were kept outside the repo and are not committed.
- Markers: **[V]** verified: measured in a run on this machine, or read from the installed source this session. **[U]** unverified: docs, memory or inference. **[H]** hypothesis or estimate.
- Status: **partial.** All four agents were driven through `initialize` and session setup, and the custom agent through every scenario. **No logged-in turn ran for Claude, Codex or Gemini:** none was logged in, and the owner chose to log in later (section 6). So edit routing, `terminal/*` use, cancel and kill during a live tool call come from source reads for those three, not from runs.

---

## 1. Bottom line

1. **No tokio is needed in the UI process** [V]. The crate ran from one `std::thread` inside `futures::executor::block_on`, with two transports: the crate's own `AcpAgent` and our own `std::process` with reader threads and `acp::Lines`. `cargo tree` for the spike contains no tokio. The crate's `process` feature brings `async-process`, `async-io` and `blocking` (the smol family), not tokio.
2. **`AcpAgent` kills only the direct child on Windows** [V, source and runs]. A grandchild (`PING.EXE`) of the custom agent outlived the client in every case: clean shutdown, dropped connection and a hard-killed client. The agents themselves exited on stdin EOF in every run. A Job Object is required (M4).
3. **"Not logged in" looks different per agent** [V]. Claude: `session/new` succeeds, and `session/prompt` fails with `-32000 Authentication required`. Codex and Gemini: `session/new` itself fails with `-32000`. Claude advertises its login methods only when the client sets `clientCapabilities.auth.terminal: true`.
4. **Client-owned writes are the exception, not the rule** [V source, H behaviour]. Gemini routes writes inside the session root through `fs/write_text_file`. In `claude-agent-acp` and `codex-acp` I found no call site for the client fs methods, so the Claude CLI and the Codex app-server most likely write to disk themselves. **None of the three calls `terminal/*`** [V source grep].
5. **Startup and memory differ widely** (table in section 3) [V]. Gemini takes about 2 s to `initialize`, and its process tree peaks at about 0.8 GB at startup: it relaunches `node` and spawns 7 `powershell.exe` probes. Claude takes about 0.5 s to `initialize`, and its tree is about 0.36–0.42 GB.

## 2. The crate: `agent-client-protocol` 5.2.0

Versions resolved: `agent-client-protocol` 5.2.0, `agent-client-protocol-schema` 1.17.0, `futures` 0.3.34, rustc 1.99.1 [V, `Cargo.lock`].

### 2.1 Features and the runtime

- **No features are on by default** [V, `Cargo.toml`, `lib.rs`]:
  - `process` gives `AcpAgent` / `AcpAgentConfig`. It pulls `async-process` 2.5.0, `async-io` 2.6.0, `blocking` 1.7.0, `shell-words`, and on Windows `windows-sys` 0.61 (`Win32_System_Threading`).
  - `stdio` gives `Stdio`, for writing an agent. It pulls `blocking`.
  - Without either, the crate still has the transports `Lines` (newline-delimited strings), `ByteStreams` (`futures::io` reader and writer) and `Channel`.
- **tokio is a dev-dependency only** [V, `Cargo.toml`]. The crate docs say "the embedding runtime must drive the resulting connection future" (`lib.rs`).
- **Executor:** `futures::executor::block_on(Client.v1()...connect_with(transport, ...))` on a named `std::thread` ran every scenario [V]. Requests sent from the `connect_with` future with `.block_task().await`, plus `select` against a timer, cover sequential requests, cancel-after-N-seconds and drop-after-N-seconds [V].
- **No timers in the crate.** The spike's timer is a thread that completes a `oneshot` [V]. M4 needs its own timer, and must not add a runtime just for that [H].

### 2.2 `Send` bounds

- The crate docs say "handlers, transports, and connection futures must be `Send` on every target" (`lib.rs`) [V].
- `tests/auto_traits.rs` asserts these, and the spike compiled against them [V]:
  - `v1::ConnectionTo<Agent>`: `Send + Sync + 'static`. A clone can live on the UI thread and send requests or notifications.
  - `Responder<T>` and `SentRequest<T>`: `Send + 'static`. A pending reply can be moved to another thread.
  - `v1::Builder`, `v1::ActiveSession` and the returned futures: `Send`.
  - `AcpAgent`: `Send + Sync + 'static`.

### 2.3 The dispatch loop (design-relevant)

- Each `on_receive_*` callback holds the connection's dispatch loop until it returns. Awaiting `block_task()` inside a handler deadlocks (`src/concepts/ordering.rs`) [V source].
- The working pattern is to move the `Responder` out and return at once. The spike's `terminal/wait_for_exit` handler moved its `Responder` into a `std::thread` and answered from there [V run]. A UI approval card can hold a `session/request_permission` `Responder` in the same way.
- Unknown notifications are dropped silently. Claude's `_auth/status_update` and `auth/status_update` arrived with no handler registered, and the connection carried on [V wire log].
- **The typed v1 structs drop fields that schema 1.17 marks unstable** [V, wire compared with the typed re-serialisation]. Dropped from Claude's `initialize` result: `agentCapabilities.providers`, `auth.status`, and `sessionCapabilities.fork`, `options`, `status` and `title`. Dropped from Codex's: `providers`, `fork`, `title`, `subagents` and `mcpCapabilities.acp`. `_meta` survives.
- Request ids on the wire are UUID strings [V].

### 2.4 `AcpAgent` on Windows

All of these were read from `src/acp_agent.rs` [V source]:
- It spawns with `CREATE_NO_WINDOW`, and pipes stdin, stdout and stderr.
- `AcpAgentConfig` has only `command`, `args` and `env`. There is no working directory, so the child inherits the client's cwd. `env` is added to the inherited environment.
- **Clean finish:** it drains output, closes stdin, waits 1 s, then kills.
- **Dropping the connection:** it kills immediately.
- **Process trees:** on Unix it signals the process group. On Windows it calls `Child::kill`, which reaches the direct child only. The doc comment says so: "On Windows, the process is killed."
- Its stderr is captured as a bounded tail and sent to the `with_debug` callback.

### 2.5 Our own transport

About 50 lines [V run]:
- `std::process::Command` with `CREATE_NO_WINDOW`;
- a stdout reader thread feeding a `futures::channel::mpsc` stream;
- a writer thread draining an `mpsc` sink with `block_on_stream`, and a stderr logger thread;
- `acp::Lines::new(sink, stream)` as the transport.

It needs neither the `process` nor the `stdio` feature, and it leaves spawn flags, cwd, environment and a Job Object in our hands. The spike process peaked at 10 OS threads with it, against 11–12 with `AcpAgent`. Both counts include the spike's own timer threads, so treat them as coarse [V measured].

## 3. Per-agent results

Machine: Windows 10 IoT Enterprise LTSC 2021 (10.0.19044), Node 24.22.2, npm 11.19.1. Every agent ran as `node.exe <script>`, with no `.cmd` shim [V].

### 3.1 Versions [V]

| Agent | Adapter / CLI | Underlying | Installed from |
|---|---|---|---|
| Claude | `@agentclientprotocol/claude-agent-acp` 0.106.0 | `@anthropic-ai/claude-agent-sdk` 0.3.322. `claude.exe` 2.1.321 is the copy bundled with the Claude desktop app, set through `CLAUDE_CODE_EXECUTABLE`. | npm, `--omit=optional` (skips the SDK's own 346 MB `claude.exe`) |
| Codex | `@agentclientprotocol/codex-acp` 2.6.0 | `@openai/codex` 0.166.0 (npm's latest is 0.167.2) with `@openai/codex-win32-x64` | npm |
| Gemini | `@google/gemini-cli` 0.68.0, `--acp` | none | npm |
| Custom | `acp-spike agent`, built on the same crate with `Stdio` | none | local build |

The npm package `@zed-industries/claude-agent-acp` (0.23.1) is an older name. The current package is the `@agentclientprotocol` one [V, npm metadata].

### 3.2 Capabilities from `initialize`, raw wire values [V]

| | Claude | Codex | Gemini | Custom |
|---|---|---|---|---|
| `loadSession` | true | true | true | false |
| `sessionCapabilities` | list, delete, fork, resume, close, additionalDirectories, options, status, systemPrompt, title | list, delete, fork, resume, close, additionalDirectories, systemPrompt, title, subagents | none | none |
| prompt `image` / `audio` / `embeddedContext` | true / – / true | true / – / true | true / true / true | false / false / false |
| MCP `http` / `sse` | true / true | true / false | true / true | false / false |
| `auth` | logout, status | logout | none | none |
| `authMethods` | **none unless `auth.terminal`**. With it: `claude-ai-login` and `console-login`, both `type: "terminal"`, with args `--cli auth login --claudeai` / `--console` | `api-key`, `chat-gpt` (the same with or without `auth.terminal`) | `oauth-personal`, `gemini-api-key`, `vertex-ai`, `gateway` (the same with or without) | none |
| Extensions seen | `_meta.claudeCode.promptQueueing`, `_meta.steering`, `providers`, pushes `_auth/status_update` | `_meta.steering`, `providers` | none | none |

### 3.3 Behaviour [V unless marked]

| | Claude | Codex | Gemini | Custom |
|---|---|---|---|---|
| Spawn to `initialize` result | 488, 501 ms | 394, 221 ms | 2132, 1778 ms | 16–20 ms |
| Spawn to `session/new` result | 1270, 1038 ms (success) | 402, 227 ms (error) | 2331, 1907 ms (error) | 18–21 ms |
| Peak tree working set (see section 4) | 355–424 MB (5 runs) | 78 MB (2 runs; app-server never started) | 791–811 MB (3 runs) | 31 MB |
| Processes seen | `node`, `claude.exe` (about 216 MB, plus 2–3 short-lived helpers), `reg.exe`, the user's own configured MCP server | `node` only | `node` relaunching a second `node`, 7 `powershell.exe`, `git.exe`, `nvidia-smi.exe`, `cmd.exe` | agent, `PING.EXE` |
| Not logged in | `session/new` OK; `session/prompt` fails `-32000 Authentication required` after about 400 ms; pushes `{"kind":"none","label":"Not logged in"}` | `session/new` fails `-32000 Authentication required` | `session/new` fails `-32000` "Gemini API key is missing or not configured." | n/a |
| Session modes | current `auto`; available `default` (Manual), `acceptEdits`, `plan`, `auto`, `bypassPermissions`. `configOptions`: mode, model, effort, fast, ultracode | unknown: needs login | unknown: needs login | `ask`, `code` |
| File edits | **not run.** Source: no caller of the client `readTextFile`/`writeTextFile` anywhere in `dist/` [V grep]; the CLI most likely writes to disk itself [H] | **not run.** Source: no client fs calls [V grep]; it wraps `codex app-server` and maps `item/fileChange/requestApproval` [V source]; the app-server most likely writes itself [H] | **not run.** Source: `fs/write_text_file` and `fs/read_text_file` when the client advertises them and the path is inside the session root and not under `~/.gemini`; otherwise its own disk access [V source] | `fs/write_text_file` [V run] |
| `terminal/*` | **not used** [V grep]. It streams shell output in `_meta.terminal_output` / `terminal_output_delta` if the client sets `clientCapabilities._meta.terminal_output` [V source] | not used [V grep] | not used [V grep] | `create`, `wait_for_exit`, `output`, `release` [V run] |
| `session/cancel` | **not run.** Source: calls `query.interrupt()`, then force-settles `cancelled` after a 30 s grace if the SDK is wedged [V source] | not run | not run | `stopReason: cancelled` 5–66 ms after the notification [V run] |
| Kill, idle session | drop (`TerminateProcess` on `node`): no orphans, with both transports. Client hard-killed: no orphans | only clean shutdown ran: no orphans | only clean shutdown ran: no orphans | agent exits; **grandchild `PING.EXE` orphaned** on clean shutdown, drop and client crash, with both transports |
| Kill during a running tool | not run | not run | not run | same as the row above |

Other observations [V]:
- Through the adapter, the Claude CLI loads the user's own Claude config. The user's skills appeared in `available_commands_update`, and the user's configured MCP server was started.
- Gemini's stderr says that in an untrusted folder it skips project agents and hooks, and that `ripgrep` is not available, so it falls back to its own grep.

## 4. Method and limits

- **Client:** `acp-spike client` (Rust, edition 2024).
  - It initialises with `fs.readTextFile`/`writeTextFile` on, `terminal` off unless asked, and `auth.terminal` off unless asked.
  - It then calls `session/new`, an optional `session/set_mode` and `session/prompt`.
  - It answers permissions by option `kind` (allow, reject or cancel), confines writes to the session cwd, and logs every wire line with a millisecond timestamp.
  - It removes every `CLAUDE*`/`ANTHROPIC*` variable from its own environment before spawning, so the Claude desktop app's session never reached an agent. `CLAUDE_CODE_EXECUTABLE` is passed explicitly.
- **Custom agent:** `acp-spike agent`. Per prompt it:
  1. spawns a grandchild `ping -n 300`;
  2. asks permission, then writes a file through `fs/write_text_file`;
  3. runs `cmd /C echo hi` through `terminal/*` when that is offered;
  4. streams a chunk every 250 ms until cancelled.
- **Monitor:** a PowerShell script. Every ~250 ms it reads `Win32_Process` and follows the spike's descendants. Orphans are descendants still alive 0.5–4 s after the spike exits; the script then kills them.
  - **Memory is the sum of the descendants' working sets** at the sampled peak. Shared pages are counted twice and short-lived helpers are included, so it is an upper bound on a startup spike, not steady state.
- **Startup** is measured inside the spike, from process start to the response. It includes `node` start-up.
- **Repeats:** two or three runs per agent. The numbers are indicative, not benchmarks.
- **Not covered:** macOS and Linux; standalone adapter executables (not npm); the `unstable_*` crate features; protocol v2.

## 5. Recommendations

These are proposals. The ADRs and the owner decide.

### For the M4 ADR "Concurrency and processes"

1. **Confirm no tokio in the UI process: one `std::thread` per ACP connection, running `futures::executor::block_on`** [V that it works].
2. **Spawn agents in our own `proc.rs` and pass the pipes to `acp::Lines`. Do not use `AcpAgent`** [V for the facts, H for the choice]. `AcpAgent` has no cwd, no Job Object and no hook for spawn flags. Our transport is about 50 lines and needs neither the `process` nor the `stdio` feature, so the dependency stays at `agent-client-protocol` plus `futures`.
3. **Put each agent in a kill-on-close Job Object at spawn** [V that it is needed; U that it works, since it was not tested here]. It must cover two cases:
   - grandchildren that ignore stdin EOF, such as shell tools;
   - the IDE crashing.

   M4's "grandchild killed with its parent" test is the gate. The custom agent's `ping` grandchild is a ready-made fixture.
4. **Shutdown order:** close stdin, wait about 1 s, then terminate the job. Every agent here exited on EOF [V].
5. **Launch npm agents as `node.exe <script>`** [V]. All three entry points are scripts:
   - `claude-agent-acp/dist/index.js`;
   - `codex-acp/dist/index.js`;
   - `gemini-cli/bundle/gemini.js`.

   This avoids `.cmd` shims and `cmd.exe` completely.
6. **Keep a raw per-connection wire log** (JSONL with timestamps), because the typed parse drops extension fields [V].
7. **Timers:** use one timer thread per connection, or channel timeouts, not a runtime [H].

### For the M5 ADRs "Harness architecture" and "Agent policy"

1. **Handlers never wait.** Every agent-to-client request handler hands its `Responder` to the UI or a worker and returns [V]. Pending permission `Responder`s answer `Cancelled` when the turn is cancelled, as ACP requires [U, not run against real agents].
2. **Plan for agents that write to disk themselves as the main path.** Per the source, two of the three agents (Claude and Codex) do not use `fs/write_text_file` [V source, H behaviour]:
   - M5's fallback (the tool-call diff plus the CHANGED ON DISK banner) is the common case.
   - M10's checkpoint diffs are the real review backbone.
   - Client-owned writes apply to Gemini only.

   The logged-in run (section 6) must confirm this before the ADR is final.
3. **Keep `terminal: false` in M5, and question M8's ACP terminal wiring** [V source]. No agent here calls `terminal/*`. For live shell output from Claude, consider its `_meta.terminal_output` opt-in.
4. **Detect "not logged in" from `-32000` at either `session/new` or `session/prompt`, not from `authMethods`** [V]:
   - Claude only fails at the prompt, and lists methods only if `auth.terminal` is set.
   - Set `auth.terminal: true` so Claude lists its methods.
   - Before M8 has a terminal, show the method's command line as guidance: `<agent command> --cli auth login --claudeai`.
5. **Windows ask-mode default:** Claude's session starts in `auto`, its permission classifier [V]. So "start in ask mode" means sending `session/set_mode default` right after `session/new`. The Codex and Gemini mode ids are still unknown.
6. **Read capabilities from the raw `initialize` JSON** as well as from the typed structs, or opt into exact `unstable_*` features (pinned) [V that typed parsing drops fields].
7. **Agent policy:**
   - The user's own agent config applies inside the harness (Claude skills and MCP servers) [V]. Say so in the UI.
   - Remove the host-session variables (`CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_ENTRYPOINT` and similar) from agents' environments, so that a host session cannot leak into an agent when AtomaCode is started from inside another Claude session [H: which variables matter was not tested; the spike removed all `CLAUDE*`/`ANTHROPIC*`].
   - Node.js is a prerequisite for all three adapters as installed here [V].
   - Gemini's startup cost (about 2 s, about 0.8 GB peak tree) argues for starting agents lazily and showing per-agent memory [H].

## 6. Not run, and how to finish

- **Not run:** logged-in turns for Claude, Codex and Gemini, which cover:
  - edit routing (`fs/write_text_file` or disk);
  - `terminal/*` when it is offered;
  - permission requests in Claude's `default` mode;
  - `session/cancel` latency;
  - kill and crash during a running shell tool;
  - Codex and Gemini session modes;
  - logged-in memory, including the Codex app-server.
- **Why:** none of the three was logged in on this machine. The owner chose to log in later. The spike never handles a login.
- **How:** the spike, the monitor and `run-s1.ps1` (scenarios init, edit, terminal, cancel, drop, crash) are kept outside the repo in the S1 session's shared notes folder (`acp-spike/README.md` there).
  1. The owner logs in to each agent in a plain terminal.
  2. The owner runs `run-s1.ps1`.
  3. The rows marked "not run" above get filled from `%TEMP%\acp-spike-runs\s1-results.md`.

  The runner was checked end to end against the custom agent [V].

## Sources

All read on 2026-11-12, from the installed copies.
- **Crate:** `~/.cargo/registry/src/*/agent-client-protocol-5.2.0/`:
  - `Cargo.toml.orig` (features, dev-only tokio);
  - `src/lib.rs` (features, `Send` rule);
  - `src/acp_agent.rs` (spawn, shutdown, Windows kill, config fields);
  - `src/concepts/ordering.rs` (the dispatch loop);
  - `tests/auto_traits.rs` (auto traits);
  - `examples/yolo_one_shot_client.rs`.
- **Schema:** `agent-client-protocol-schema-1.17.0/src/v1/{agent,client,tool_call}.rs`.
- **claude-agent-acp 0.106.0 `dist/`:**
  - `v1/acp-agent.js` (`initialize`, around lines 668–782; cancel grace, lines 91–99; fs wrappers, lines 6395–6402);
  - `auth-methods.js`, `claude-cli.js` (`CLAUDE_CODE_EXECUTABLE` resolution), `tool-calls/client-capabilities.js`.
- **codex-acp 2.6.0 `dist/index.js`:** `startCodexConnection`; the `item/fileChange/requestApproval` and `item/commandExecution/requestApproval` request types; the mode constructor with `approvalPolicy` and `sandboxPolicy`.
- **gemini-cli 0.68.0 `bundle/gemini-TPI2JZF4.js`:** the ACP file-system service, around lines 17560–17607.
- **npm registry metadata** (`npm view`) for package names, versions, dependencies and sizes.
- **Earlier research:** research 0005 Part B §2c (ACP) and §5 (Windows).
