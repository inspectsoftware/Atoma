# Research 0011: Debug adapters for AtomaCode (roadmap M15f)

- Date: 2026-11-14
- Trigger: the owner asked for a debugger as gap 2 of seven in running and building code (ADR 0021). ADR 0018 decision 1 put DAP out of v1, because no adapter exists for rustudio's Luau (research 0009). That finding stands. The question here is the other languages: which debug adapters already exist as programs, and what the IDE side has to do to use them.
- Scope: (1) the protocol, as far as a minimal client needs it; (2) the adapters that run as a program on `PATH`, and how each starts; (3) what AtomaCode already has that the client can use; (4) a recommended first cut.
- Method: the sources in section 6 were fetched on 2026-11-14 through a summarising fetch tool. Re-check exact identifiers against the source before coding against them. **No adapter was run:** none is installed on the development machine (`lldb-dap`, `gdb`, `dlv` and `debugpy` were looked for on `PATH`; Python is present without `debugpy`).
- Markers: **[V]** read from the cited source this session. **[U]** unverified (memory, inference or a secondary source). **[H]** hypothesis.
- Status: research only.

## 1. Bottom line

1. **A debug adapter is a separate program, like a language server.** The IDE starts it and exchanges JSON messages. AtomaCode's `rpc::Connection` already does the framing: the header is the same `Content-Length` one [V].
2. **Four adapters cover C, C++, Rust, Zig, Go, Python and .NET, and each is a program a developer installs with the toolchain.** Three of them speak over stdio, which is what AtomaCode's connection does. Delve speaks TCP only.
3. **The messages are not JSON-RPC.** They have their own `seq` / `type` shape (section 2). The LSP client's request bookkeeping can't be reused as it is; the framing and the process handling can.
4. **Luau stays without a debugger.** Nothing here changes research 0009.
5. **The client is small if it stays minimal:** launch, line breakpoints, continue and step, the call stack, scopes and variables, the program's output, stop. Everything else in the protocol is optional and is announced by capabilities.

## 2. The protocol, as a minimal client needs it

**Framing** [V]: a header part and a content part separated by `\r\n`. The only header is `Content-Length`, in bytes. The content is UTF-8 JSON.

**Message shapes** [V]:

| Kind | Fields |
|---|---|
| every message | `seq: number`, `type: "request" \| "response" \| "event"` |
| request | `command: string`, `arguments?` |
| response | `request_seq: number`, `success: boolean`, `command: string`, `message?: string`, `body?` |
| event | `event: string`, `body?` |

**Start** [V], in order:

1. The client sends `initialize` with its capabilities: `adapterID` (required), `clientID`, `linesStartAt1`, `columnsStartAt1`, `pathFormat: "path"`, and `supportsRunInTerminalRequest`.
2. The adapter answers with its `Capabilities`. A capability that is missing is unsupported.
3. The client sends `launch` (or `attach`). The arguments of both are the adapter's own (section 3).
4. The adapter sends the `initialized` event when it can take breakpoints.
5. The client sends `setBreakpoints`, once per source file: `source: { path }` and `breakpoints: [{ line }]`. The answer lists a `Breakpoint` per request entry, in the same order: `verified`, `line?`, `message?`, `id?`.
6. The client sends `configurationDone`, when the adapter has `supportsConfigurationDoneRequest`. The adapter may answer `launch` only after this, so the client must not wait for the `launch` answer before step 5.

**A stop** [V]: the adapter sends `stopped` with `reason` (`step`, `breakpoint`, `exception`, `pause`, `entry`, …), `threadId?`, `description?`, `text?`, `allThreadsStopped?`. The client then asks:

- `threads` → `[{ id, name }]`;
- `stackTrace { threadId }` → `stackFrames: [{ id, name, source?: { path }, line, column }]`;
- `scopes { frameId }` → `[{ name, variablesReference, expensive }]`;
- `variables { variablesReference }` → `[{ name, value, type?, variablesReference }]`. A `variablesReference` above 0 has children, fetched the same way.

These references are valid only while the program is stopped.

**Running** [V]: `continue`, `next`, `stepIn`, `stepOut` and `pause` each take `threadId`. `evaluate { expression, frameId?, context }` with `context: "repl"` runs an expression (for gdb it runs a gdb command [V]).

**Output** [V]: the `output` event has `category` (`console`, `stdout`, `stderr`, `important`, `telemetry`) and `output`.

**End** [V]: for a launched program the client sends `terminate` when the adapter has `supportsTerminateRequest`, then `disconnect` (`terminateDebuggee: true` when the adapter has `supportTerminateDebuggee`). The adapter sends `terminated` when the session is over, and `exited { exitCode }` when it knows the code.

**`runInTerminal`** [V] is a request from the adapter to the client, used only when the client announced `supportsRunInTerminalRequest`. Without it the adapter starts the program itself and the program's output arrives as `output` events. A program started this way can't read standard input.

## 3. The adapters

| Adapter | Languages | Start | Transport | `launch` arguments | Licence |
|---|---|---|---|---|---|
| `lldb-dap` (was `lldb-vscode`) | C, C++, Rust, Zig, Swift | `lldb-dap` | stdio with no arguments [U: source and patch notes, not a documentation page]; `--connection listen://host:port` to listen | `program` (required), `args`, `cwd`, `env`, `stopOnEntry` [V] | Apache 2.0 with LLVM exception [U] |
| GDB | C, C++, Rust, Fortran, Ada… | `gdb --interpreter=dap` (`-i dap`) [V: `dap` is a named interpreter; the exact spelling of the option is implied by the manual] | stdio [U] | `program`, `args`, `cwd`, `env`, `stopAtBeginningOfMainSubprogram`, `stopOnEntry` [V] | GPL (a separate program; nothing is linked) |
| Delve | Go | `dlv dap --listen=127.0.0.1:PORT` | **TCP only** [V]; one session per server; `--client-addr` makes dlv dial the client | `mode` (`debug`, `test`, `exec`), `program`; `stopOnEntry` [V for the modes; the argument names are from the VS Code Go documentation, U] | MIT [U] |
| debugpy | Python | `python -m debugpy.adapter` [U: from other editors' configurations] | stdio [U] | `program` or `module`, `args`, `cwd`, `env`, `python`, `console` (default `integratedTerminal`), `justMyCode` (default `true`), `stopOnEntry`, `redirectOutput` [V] | MIT [U] |
| netcoredbg | C#, F# | `netcoredbg --interpreter=vscode` | stdio; `--server[=port]` for TCP [V] | not documented on its page [U: `program`, `args`, `cwd`, `env`, `stopAtEntry`] | MIT [V] |

Notes:

- **GDB's DAP needs GDB built with Python** [V], and GDB 14 or newer [U]. On Windows it comes with MSYS2 or MinGW; there is no MSVC build.
- **`lldb-dap` is not shipped by Rust.** It comes with LLVM (release packages, or `xcrun -f lldb-dap` on macOS) [V].
- **debugpy with `console: "integratedTerminal"` sends `runInTerminal`.** A client without it must send `console: "internalConsole"`, and then the program's output comes as `output` events [V for the three values; U for the exact behaviour].
- **Microsoft's `vsdbg` and its C/C++ adapter are licensed for Microsoft's own products only** [U]. They are not candidates. This is the same rule as the Marketplace (ADR 0020 decision 5).
- **JavaScript:** `vscode-js-debug` has a stand-alone DAP server, but it is a Node program fetched from its repository, not a program on `PATH` [U]. Not in the first cut.

## 4. What AtomaCode already has

- **`rpc::Connection`:** a child process with framed JSON on stdio, a reader and a writer thread, and a wake of the UI per message [V: `ide/atomacode/src/rpc.rs`]. Three of the five adapters need nothing else.
- **The trust gate and the extension allow list** (ADR 0007, ADR 0020 decision 3): an adapter is a program that runs the user's code, so it belongs behind the same gate as a task.
- **The gutter** already draws marks per line (git changes, diagnostics, folds). Breakpoints are one more mark and a click target.
- **The bottom panel** has a `DEBUG` tab planned since ADR 0008 decision 4.
- **Tasks** (ADR 0021 decision 1) know how to build a detected project, which is what a debug session needs first.

## 5. A recommended first cut

1. **A DAP client in its own module,** with the state machine of section 2 and nothing optional: launch only (no attach), line breakpoints only, one thread shown at a time.
2. **Known adapters on `PATH`, as with the known language servers** (ADR 0020 decision 4): `lldb-dap`, then `gdb` (asked as `--interpreter=dap`), for native programs; `python -m debugpy.adapter` for Python. Nothing is downloaded.
3. **Delve needs a TCP connection.** The smallest honest answer is to leave Go out of the first cut and say so, or to add a TCP variant of the connection. [H: the TCP variant is about 60 lines, since `read_message` and `write_message` take any stream.]
4. **What to debug:** the same question as Run (ADR 0021 decision 2).
   - A Python file: the open file.
   - A native program: the client needs the path of the built executable. For Cargo that path is not in a fixed place when a workspace has several binaries; `cargo build --message-format=json` prints it [U]. A setting that names the program is the fallback.
5. **No `runInTerminal` in the first cut.** The program's output goes to the Debug tab. A program that reads standard input can't be debugged yet.
6. **A fake adapter for the tests,** as the LSP client has a fake server: the real adapters are not on the development machine, and CI is blocked.

**Risk** [H]: every adapter differs in details the specification leaves open (when `launch` is answered, whether `threads` works before the first stop, how paths are spelled on Windows). A client tested only against a fake adapter will have faults that show with the first real one. The first cut should be marked experimental until one real adapter per family has run.

## 6. Sources

- Debug Adapter Protocol overview: https://microsoft.github.io/debug-adapter-protocol/overview
- Debug Adapter Protocol specification: https://microsoft.github.io/debug-adapter-protocol/specification
- GDB manual, Debug Adapter Protocol: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Debug-Adapter-Protocol.html
- GDB manual, Interpreters: https://sourceware.org/gdb/current/onlinedocs/gdb.html/Interpreters.html
- lldb-dap README: https://github.com/llvm/llvm-project/blob/main/lldb/tools/lldb-dap/README.md
- lldb-dap options (source): https://llvm.googlesource.com/llvm-project/+/4f991cc99523e4bb7a0d96cee9f5c3a64bf2bc8e/lldb/tools/lldb-dap/Options.td
- Delve, `dlv dap`: https://github.com/go-delve/delve/blob/master/Documentation/usage/dlv_dap.md
- debugpy, debug configuration settings: https://github.com/microsoft/debugpy/wiki/Debug-configuration-settings
- netcoredbg: https://github.com/Samsung/netcoredbg
