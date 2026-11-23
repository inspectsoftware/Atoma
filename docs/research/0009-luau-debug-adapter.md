# Research 0009: A Luau debug adapter for rustudio (spike S3)

- Date: 2026-11-12
- Trigger: spike S3 of the approved AtomaCode v1 roadmap. M12 gets DAP debugging only if this spike finds a workable adapter path. The IDE side of DAP is small (research 0005, Part A §3). The open question is who acts as the debug adapter for Luau code that runs inside rustudio.
- Scope: (1) prior art: existing Luau or Roblox debug adapters, Roblox Studio's own debugger API, Luau upstream; (2) what rustudio's Luau VM exposes for debugging and how rustudio runs scripts; (3) the work to add a minimal adapter inside rustudio, and the shape of the connection; (4) a go / no-go for DAP in v1.
- Method:
  - rustudio's source (a local checkout of the rustudio repository) was read directly and read-only. That includes its vendored `luau0-src` (Luau 745, patched by rustudio) and `mlua-sys` 0.13.0, plus the `mlua` 0.12.2 source from the local cargo registry.
  - Prior art (section 4) was gathered by a research subagent in this session. The claims this doc leans on were re-fetched and confirmed.
  - All web sources were fetched on 2026-11-12 through a summarising fetch tool, so re-check exact identifiers in them before coding against them.
- Markers: **[V]** verified (read from the cited source this session). **[U]** unverified (memory, inference or a secondary source). **[H]** hypothesis or estimate (nothing measured).
- Status: research only. No code was changed in either repository. Every recommendation is a proposal; the ones that touch rustudio's architecture, `unsafe` code or vendored dependencies need the owner's approval (AGENTS.md).

Paths below without a prefix are relative to the root of the rustudio checkout.

---

## 1. Bottom line

1. **Prior art exists, but none of it can be reused as-is in rustudio** (section 4):
   - Two open-source Luau DAP servers exist [V]. `luau-debugger` is a C++ library linked into the host. Lute's `lute debug serve` is part of the official Luau runtime.
   - Both are written against Luau's C debug API and their own host, and use private VM headers. Neither drops into a Rust host that embeds a *patched* Luau through `mlua`.
   - Lute's design is the model recommended here: park the coroutine with `lua_break`, and block only where the thread cannot yield.
   - Roblox documents that Studio's debugger cannot be controlled from an external editor [V]. Its newer plugin-facing API is shaped like DAP, which confirms the model.

   rustudio has to be its own adapter.
2. **rustudio's VM has everything a minimal debugger needs** [V, section 2]:
   - line breakpoints that patch bytecode (`lua_breakpoint`);
   - a break hook and a single-step hook (`lua_Callbacks.debugbreak`, `debugstep`);
   - a "break" thread state that `lua_resume` returns to the host and can later continue (`lua_break`, `LUA_BREAK`);
   - stack, locals, upvalues and arguments (`lua_getinfo`, `lua_getlocal`, `lua_getupvalue`, `lua_getargument`, `lua_stackdepth`);
   - a pause path through the interrupt callback, and a hook for errors inside `pcall`.

   All of these are declared in the vendored `mlua-sys` and reachable from rustudio as `mlua::ffi::*`. rustudio already uses that raw FFI layer today (`lua_callbacks`, `lua_getinfo`).
3. **Luau's model is "break, return to the host, resume later"**, and rustudio's scheduler fits it [V for the mechanics, H for the fit]. Scripts are Luau coroutines that a Rust scheduler resumes each frame (section 3). A breakpoint can park its coroutine and return to the scheduler; rustudio then stops stepping the game but keeps drawing its UI, and serves DAP requests between frames.
4. **Three gaps must be closed in rustudio** [V]:
   - `mlua` 0.12.2 does not know `LUA_BREAK`. `Thread::resume` treats it as an error and `Thread::status` reports `Error` (section 2.4). rustudio needs either a small patch to a vendored `mlua`, or a raw-FFI resume path for debugged threads.
   - Scripts compile at debug level 1: line numbers and function names only, no local or upvalue names. A debugger needs level 2, set before the scripts compile (section 2.5).
   - A breakpoint inside a non-yieldable call (a metamethod, a `table.sort` comparator, a Lua callback that rustudio calls directly from Rust) cannot park. Luau raises "attempt to break across metamethod/C-call boundary" instead (section 2.3).
5. **Proposed shape:** the adapter lives inside rustudio. rustudio listens for DAP on a loopback TCP port, and AtomaCode connects with an `attach` request. No separate adapter process (section 5.3).
6. **Estimate:** about 2,000–3,500 LOC in rustudio, including tests, roughly 2–4 weeks for one developer [H, section 6]. The AtomaCode side is the DAP client M12 already plans.
7. **Recommendation: conditional go** (section 8). Put DAP in v1 only if the owner accepts the rustudio-side work and its `unsafe` FFI. First run a short prototype inside rustudio that proves break, park, resume and step on the real scheduler. If the prototype fails, or the rustudio work cannot be scheduled, DAP moves to post-v1. Nothing else in v1 depends on it.

---

## 2. What rustudio's Luau VM exposes

### 2.1 Versions and local patches [V]

| Piece | Version | Where | Notes |
|---|---|---|---|
| `mlua` | 0.12.2 | crates.io (`Cargo.lock`) | `Cargo.toml:40`: `mlua = { version = "0.12", features = ["luau"] }`. No `luau-codegen` feature, so no native code generation. |
| `mlua-sys` | 0.13.0 | `vendor/mlua-sys` | Vendored only to accept the newer Luau (`Cargo.toml:73-79` comment: dependency 0.22 → 0.23, bytecode version max 11 → 14). |
| `luau0-src` | 0.23.0+luau745 | `vendor/luau0-src` | Luau 745. **Patched by rustudio**: the VM marks closures from engine chunks named `=rustudio.*` (`luau/VM/src/ldebug.cpp:121-124`, `ldebug.h:36`), adds `lua_getinfoscript`, where engine closures read as C functions (`ldebug.cpp:242`, `lua.h:560`), a C-closure debug name setter (`lua.h:370`), and a globals-table rule (`lbaselib.cpp:134`). |

No native code is the good case for debugging: Luau's breakpoint patching skips native protos unless a disable callback is installed (`ldebug.cpp:422-423`), and Luau's own debugger test runs with code generation off, with the comment "Native code doesn't support debugging yet" [V, section 4.3].

### 2.2 The C debug API, as declared in the vendored `mlua-sys` [V]

All of these are in `vendor/mlua-sys/src/luau/lua.rs`, so rustudio can call them as `mlua::ffi::*`:

| Need | Function or field | Declared at |
|---|---|---|
| Line breakpoints | `lua_breakpoint(L, funcindex, line, enabled) -> c_int` | `lua.rs:551` |
| "Is this thread stopped on a breakpoint?" | `lua_atbreakpoint(L)` | `lua.rs:552` |
| Single-step mode | `lua_singlestep(L, enabled)` | `lua.rs:550` |
| Stop and return to the host | `lua_break(L)`; status `LUA_BREAK = 6` ("yielded for a debug breakpoint") | `lua.rs:269`, `lua.rs:40` |
| Resume | `lua_resume_`, `lua_resumeerror`, `lua_status`, `lua_isyieldable`, `lua_costatus` | `lua.rs:270-277` |
| Stack | `lua_stackdepth`, `lua_getinfo(L, level, what, ar)` | `lua.rs:539-540` |
| Variables | `lua_getargument`, `lua_getlocal`, `lua_setlocal`, `lua_getupvalue`, `lua_setupvalue` | `lua.rs:541-545` |
| Traceback text | `lua_debugtrace(L)` | `lua.rs:564` |
| Coverage | `lua_getcoverage` | `lua.rs:554` |
| Debug record | `lua_Debug { name, what, source, short_src, linedefined, currentline, protoid, bytecodeid, nupvals, nparams, isvararg, userdata, ssbuf }` | `lua.rs:568-582` |
| VM callbacks, "shared between all coroutines" | `lua_Callbacks { interrupt, debugbreak, debugstep, debuginterrupt, debugprotectederror, preresume, postresume, userthread, ... }`, reached with `lua_callbacks(L)` | `lua.rs:591-640` |

The callback comments in the binding say: `debugbreak` "gets called when BREAK instruction is encountered"; `debugstep` "gets called after each instruction in single step mode"; `debuginterrupt` "gets called when thread execution is interrupted by break in another thread"; `debugprotectederror` "gets called when protected call results in an error" (`lua.rs:608-615`).

Two notes on these comments:
- **"After each instruction" is misleading.** The VM calls `debugstep` at dispatch, *before* the next instruction runs (`lvmexecute.cpp:316-326`). luau.org's API page also says "before each instruction" [V, through the research subagent's fetch of https://luau.org/api/].
- **Only `interrupt` is safe to set from another thread** [V, `VM/include/lua.h` on Luau master, through the same subagent]. A DAP network thread may arm the interrupt. It must not install or change the other callbacks; the UI thread that runs Lua does that.

There is no `lua_sethook`-style line hook in Luau, and Luau's `debug` library has only `debug.info` and `debug.traceback` [V, https://luau.org/library, through the subagent]. Breakpoints, single-step and interrupts are the whole mechanism.

### 2.3 How breaking works inside Luau 745 [V, vendored VM source]

**Setting a breakpoint.** `lua_breakpoint` takes a Luau function on the stack and a line (`ldebug.cpp:575-589`):
- It moves the line to the next line that has code ("set the breakpoint to the next closest line with valid instructions"), and returns that line, or -1 if there is none (`getnextline`, `ldebug.cpp:539-573`).
- It recurses into every nested function prototype (`ldebug.cpp:464-467`). Setting breakpoints on a script's main chunk once, before the chunk runs, therefore covers every function the script defines later.
- It patches only the opcode byte of the *first* instruction on that line in each prototype to `LOP_BREAK`, and keeps the original opcodes in `p->debuginsn` (`luaG_breakpoint`, `ldebug.cpp:418-468`).
- Disabling restores the original opcode from `debuginsn`.

**Hitting it.** `LOP_BREAK` calls `debugbreak` and then runs the original opcode. If the hook put the thread into an error or yield state, the VM exits instead (`lvmexecute.cpp:3375-3392`: "allow debugbreak hook to put thread into error/yield state").

**Parking the thread.** Inside the hook, `lua_break(L)` sets `L->status = LUA_BREAK` (`ldo.cpp:872-878`). The VM loop exits and `lua_resume` returns `LUA_BREAK` to the host. The thread's frames stay intact and readable. `lua_resume` accepts a thread in `LUA_BREAK` state and continues it (`resume_start`, `ldo.cpp:748`; `resume`, `ldo.cpp:580-608`: "resume from previous yield or break").

**Limits on parking:**
- `lua_break` raises "attempt to break across metamethod/C-call boundary" when `L->nCcalls > L->baseCcalls` (`ldo.cpp:874-875`). That is the same rule as yielding. A breakpoint inside a metamethod, inside a comparator that `table.sort` calls, or inside a Lua function that Rust called with `Function::call` cannot park its thread. The hook must check `lua_isyieldable(L)` before it calls `lua_break`.
- On resume, execution restarts *at* the `LOP_BREAK` instruction: `luau_callhook` restores `savedpc` to the current instruction (`lvmexecute.cpp:179-194`). The hook fires again, and the host must let it pass once. Luau's own test does exactly this: "we break on the first invocation and continue on second" (section 4.3).

**Single-step.** `lua_singlestep(L, on)` only sets the flag `L->singlestep` (`ldebug.cpp:514-517`). The interpreter picks its single-step variant once, when `luau_execute` is entered (`lvmexecute.cpp:3991-3997`). Lua-to-Lua calls and returns stay inside the running loop (`goto reentry`, `lvmexecute.cpp:296`, `1321`). So turning single-step on from inside `debugbreak` changes nothing until the thread leaves the VM and is resumed. With the park-and-resume model that happens anyway. In single-step mode `debugstep` runs before each instruction except `PREPVARARGS` and `BREAK`, and it may also break or yield (`lvmexecute.cpp:316-326`, `214-217`).

The flag is inherited: a thread created with `lua_newthread` copies it from its parent (`lstate.cpp:133`), and `coroutine.resume` copies it to the resumed coroutine (`lcorolib.cpp:146`).

**Coroutines.** If a coroutine that a script resumed with `coroutine.resume` or `coroutine.wrap` hits a breakpoint, Luau calls `debuginterrupt` with the interrupted coroutine in `ar->userdata`. It then breaks the parent too (`lcorolib.cpp:27-34`, `95-96`). The host gets `LUA_BREAK` from the outermost thread, and must remember which inner coroutine actually stopped, both to show its stack and to resume it.

**Pause.** The interrupt callback runs "at safepoints (loop back edges, call/ret, gc)" (`lua.rs:595`). If it leaves the thread in a non-zero status, the VM exits (`VM_INTERRUPT`, `lvmexecute.cpp:91-103`). So a DAP `pause` can arm the interrupt and call `lua_break` from it when `lua_isyieldable(L)`. Luau's "InterruptInspection" test does this (section 4.3).

**Errors.** `debugprotectederror` fires for an error inside `pcall` while the thread is yieldable, and the hook "is only allowed to break" (`ldo.cpp:931-937`, and the same at `resume_finish`, `ldo.cpp:766-778`). That gives "break on caught errors". For uncaught errors the thread dies with its frames still in place, and rustudio already reads them with `debug.traceback(thread)` (`src/runtime.rs:4345-4352`). A post-mortem stack view is therefore cheap [H].

### 2.4 What `mlua` 0.12.2 does with this [V]

`mlua` wraps almost none of the debugger API:
- **High-level API.** It offers `Lua::set_interrupt` (`state.rs:843`), `Lua::inspect_stack` (`state.rs:1053`) and `Function::coverage` (`function.rs:555`), and nothing for breakpoints or stepping. `set_interrupt` can only return `Continue` or `Yield`, not break (`state.rs:862-867`).
- **`LUA_BREAK` falls into the error branch.** `Thread::resume` calls `lua_resumex` and matches only `LUA_OK`, `LUA_YIELD` and `LUA_ERRMEM`. Every other status, including `LUA_BREAK`, goes to the error branch: it builds a traceback, then pops a value as the error (`thread.rs:425-436`).
- **A parked thread reads as `Error`.** `Thread::status()` maps any status other than `LUA_OK` and `LUA_YIELD` to `ThreadStatus::Error` (`thread.rs:458-479`).
- **`mlua` itself uses some callbacks.** It stores its own state in `lua_Callbacks.userdata` (`state/extra.rs:241-260`) and installs `interrupt` and `userthread`. It does not touch `debugbreak`, `debugstep`, `debuginterrupt` or `debugprotectederror` [V, grep of `mlua-0.12.2/src`]. rustudio can install those four directly.

So rustudio's own `resume()` (section 3) would report a breakpoint as a script error. Two fixes:
- **(a) Vendor `mlua` with a small patch.** Teach `resume_inner` and `status_inner` about `LUA_BREAK`, as rustudio already does for `luau0-src`, `mlua-sys`, `egui` and `rustls` (`Cargo.toml:72-82`).
- **(b) A raw-FFI resume path** for threads the debugger owns.

(a) keeps every `ThreadStatus` check in rustudio honest. Its size is an estimate (tens of lines) [H].

**An upstream API is in review but not merged.** mlua PR #705, "feat(luau): expose native breakpoint and step debug API", was opened 2026-06-04 and was still open on 2026-11-12 [V, https://github.com/mlua-rs/mlua/pull/705]:
- It adds `Lua::set_debug_break`, `set_debug_step`, `set_single_step`, `Function::set_breakpoint(line, enabled) -> Option<u32>`, and `Debug::get_local`, `set_local` and `locals`.
- The maintainer's review is sceptical ("The code looks LLM generated"; on `set_local`: "I don't think this is safe operation"), and has not said whether it will merge.
- Its description does not say whether `Thread::resume` learns about `LUA_BREAK` [U].

Do not wait on it. If it merges, it could replace part of rustudio's raw FFI later.

### 2.5 Compile options: debug level 1 today [V]

`Runtime::new` sets `Compiler::new().set_optimization_level(1).set_debug_level(1)` (`src/runtime.rs:3303`). Luau's compiler documents the levels as "1 - line info & function names only; sufficient for backtraces" and "2 - full debug info with local & upvalue names; necessary for debugger" (`luau/Compiler/include/luacode.h:30-33`). Upvalue names are emitted only at level 2 or above (`Compiler.cpp:586`). Luau's debugger test compiles with `debugLevel = 2` (section 4.3).

Consequences:
- **Level 2 must be set before compile.** Debugging needs level 2 when the scripts compile, so it has to be chosen before Play starts. A debugger attached mid-session sees line numbers and function names, but no local names, for scripts that already compiled [V for the mechanism].
- **Optimization level 1 stays.** rustudio also turns on `LuauCompileReuseLocalRegs` (`src/runtime.rs:3285-3294`), so locals share registers after their last use. `lua_getlocal` resolves a local by its live pc range (`luaF_getlocal(fp, n, currentpc)`, `ldebug.cpp:79-98`), so a local reads correctly while it is live and disappears after [V for the lookup, H for the user-visible effect].
- **Cost of level 2:** more memory for names, and possibly slower compiles. Not measured [H].

---

## 3. How rustudio runs scripts (where a debugger hooks in)

[V] unless marked.

- **One VM per side.** A Play session (F5) has two `Runtime`s, one per side, `Server` and `Client` (`src/runtime.rs:47-60`, `src/play.rs:293-306`). Run (F8) has the server only. Each `Runtime` owns its own `mlua::Lua`, so each has its own `lua_Callbacks`.
- **Lua runs on the UI thread.** `app.rs:1617` calls `Editor::play_tick(&ctx, step)` from the egui frame (`src/play.rs:1901`). That steps the server side and then the client side inside `with_side`:
  - it fires `RunService` events, then calls `rt.step(dt)` (`src/play.rs:2837-2861`);
  - the play `Document` lives inside the VM's `World` while Lua runs, and goes back to the editor between frames (`src/runtime.rs:6-9`).
- **Scripts are coroutines.** "Scripts run as Luau coroutines; `task.wait`, `Signal:Wait` and `WaitForChild` yield the running coroutine and the scheduler here resumes it later" (`src/runtime.rs:7-9`). The scheduler state is `Sched { timers, deferred }` (`src/runtime.rs:308-311`). `Runtime::step` resumes due timers within a frame budget (`src/runtime.rs:4079-4128`), and `dispatch` runs deferred threads and events (`src/runtime.rs:4298-4337`).
- **Four choke points:**
  - **Compile:** `compile_script` (`src/runtime.rs:4546-4572`). Every Script, LocalScript and ModuleScript compiles here, `run_script` at `src/runtime.rs:4048` and `require` through `rs_load_module` at `src/runtime.rs:3551-3554`. This is where breakpoints get applied to the fresh chunk with `lua_breakpoint`, before it first runs.
  - **Start:** `run_script` starts each script as a new coroutine with `create_thread`, then calls `resume` (`src/runtime.rs:4027-4060`, `src/domains/assets_cloud_scene.rs:35-40`).
  - **Resume:** every coroutine resume goes through `resume()` (`src/runtime.rs:4499-4543`), which calls `mlua`'s `Thread::resume` under the script-timeout budget. This is where `LUA_BREAK` must be recognized and the thread parked.
  - **Signal handlers** also each run in a new coroutine through `create_thread` and `resume` (`src/runtime_signals.rs:250-270`). Breakpoints in event handlers can therefore park.
- **Not every Lua call is a coroutine.** There are 108 `Function::call` sites across 47 source files (grep count). Some of them call user Lua functions synchronously from Rust, for example stored callbacks (`Cache.callbacks`, `src/runtime.rs:349`). A breakpoint reached through such a call is not yieldable. Which of the 108 sites reach user code was not audited [U].
- **Chunk names are instance paths.** A script is named `={full name}`, for example `=ServerScriptService.Main` (`src/runtime.rs:4565-4566`). This is the same `Full.Name:line` form AtomaCode already resolves through `sourcemap.json` for Output jumps (`docs/RUSTUDIO_LINK.md`, "Jumping to errors"). Engine chunks are named `=rustudio.*` and are hidden from script-visible stacks; the debugger should hide them too.
- **Script timeout.** The `Budget` start time is checked from the interrupt callback, and the interrupt is armed every 100 ms by a watchdog thread (`src/runtime.rs:3325-3359`, `382-399`). A paused session must stop that clock, the way `outside_budget` already does for blocking downloads (`src/runtime.rs:358-367`). Otherwise the first resume after a pause would kill the script with "Script timeout".
- **Precedent for evaluate.** `Editor::run_luau` already runs a chunk inside a side's VM, at the command bar's identity, with the scripts' `_G` and `shared` (`src/play.rs:3223-3239`).
- **The legacy debugger API is stubbed.** `src/domains/testing_debug.rs:1-13` stubs Studio's legacy debugger classes (DebuggerManager, ScriptDebugger, DebuggerBreakpoint, DebuggerWatch). Its notes say Studio's newer Luau debugger replaced them, and that their breakpoints "never stop a script any more".
- **Frame-stall diagnostics.** If no frame completes for 5 s, `frame_watchdog.rs` logs a stall (`src/frame_watchdog.rs:15-17`). A design that blocks the UI thread while paused would trip it. The park model below does not block.

---

## 4. Prior art

### 4.1 Roblox Studio's debugger API

From rustudio's copy of the Roblox API dump (`api-dump.json`, file dated 2026-11-09) [V]:

- **`ScriptDebuggerService`** (Service, NotCreatable, NotReplicated). Every member is `PluginSecurity`:
  - `AddBreakpoint(scriptInstance, breakpoint: Dictionary)`, `RemoveBreakpoint(scriptInstance, line)`, `ClearBreakpoints()`;
  - `GetThreads()`, `GetStackTrace(threadId, startFrame?)`, `GetRootVariables(frameId)`, `GetVariables(variablesReference)`;
  - `Evaluate(expression, frameId?)`, `Pause()`, `SetExceptionBreakMode(breakMode)`;
  - event `Resumed(threadIds)`, callback `OnStopped(stopped: Dictionary)`.

  These names and arguments mirror DAP's `threads`, `stackTrace`, `scopes`, `variables(variablesReference)`, `evaluate(frameId)`, `pause` and the `stopped` event closely [V for the names; U for whether Roblox maps them to DAP internally].
- **`DebuggerConnection`**, with subclass `LocalDebuggerConnection`, all `RobloxScriptSecurity`: `AddBreakpoint`, `Pause`, `Resume`, `Step`, `StepIn`, `StepOut`, `GetThreads`, `GetFrameById`, `GetVariableById`, `EvaluateWatch`, `SetVariable`, `SetExceptionBreakMode`, `Populate`, and events `Paused(pausedState, reason)` and `Resumed`. Alongside it are `DebuggerConnectionManager` (`ConnectLocal`, `GetConnectionById`), `DebuggerUIService`, `DebuggerVariable`, `DebuggerLuaResponse` and `RemoteDebuggerServer` (a service with no public members).
- **The legacy classes are still in the dump:** `DebuggerManager`, `ScriptDebugger` (with `SetBreakpoint`, `GetLocals`, `GetUpvalues`, `GetStack`, event `EncounteredBreak`) and `DebuggerBreakpoint` (`Condition`, `LogExpression`, `ContinueExecution`, `IsEnabled`, `Line`).

From Roblox's documentation [V, through the subagent's fetches]:
- **`ScriptDebuggerService` is a beta.** It is "subject to breaking changes" and needs PluginSecurity (https://create.roblox.com/docs/en-us/reference/engine/classes/ScriptDebuggerService.md). `Pause` pauses "at the next safe point".
- **Stepping has no methods.** The plugin returns a `DebuggerResumeType` from `OnStopped`: `StepInto = 0`, `StepOut = 1`, `StepOver = 2`, `Resume = 3` (https://create.roblox.com/docs/en-us/reference/engine/enums/DebuggerResumeType.md).
- **The beta was announced on 2026-06-18** in the DevForum Announcements category, signed "The Roblox Studio Team" (https://devforum.roblox.com/t/beta-studio-debugger-luau-api/4691312). The staff badge was not visible in the fetch [U on staff status]. The post does not mention DAP, and breaks happen only in Studio, not on live clients.
- **The other debugger classes are undocumented.** `ScriptDebugger`, `DebuggerManager`, `DebuggerBreakpoint`, `DebuggerConnection`, `DebuggerConnectionManager`, `DebuggerUIService` and `DebuggerWatch` return 404 on create.roblox.com. They are internal or legacy [U on which].
- **No external control.** The Script Sync page says: "It is currently not possible to control Roblox Studio's debugger from an external development environment." (https://create.roblox.com/docs/en-us/scripting/sync.md)

What this tells us:
- **Studio exposes no external debug port.** Its debugger is an in-process engine service reached from Studio's own UI (`RobloxScriptSecurity`) or from plugins (`PluginSecurity`), and Roblox's own docs rule out external control today [V].
- **The model matches DAP.** Studio's newer debugger is organised the way DAP is: threads → frames → variables by reference, plus evaluate in a frame. Building rustudio's adapter on DAP therefore follows the same model, not a foreign one [H].
- **Breakpoint features beyond line breakpoints.** Studio has conditions, logpoints (`LogExpression`) and "continue execution", and exception break modes. These are candidates for after the minimal set.

### 4.2 Open-source Luau debug adapters

Facts from a research subagent's fetches this session [V unless marked]. The two claims this doc leans on, Lute's pause model and the mlua PR, were re-fetched and confirmed.

**`sssooonnnggg/luau-debugger`** (https://github.com/sssooonnnggg/luau-debugger):
- **Repo facts.**
  - C++, built with CMake against Luau and `cppdap` source trees.
  - The repo has no top-level licence (`extensions/vscode/LICENSE` is MIT).
  - Last commit 2026-04-07 ("Add LUA_TINTEGER support for Luau 0.715 compatibility"); last release v1.2.1 (2025-02-28).
- **Embedding.** A library linked into the host, which calls `Debugger::initialize(L)`, `onLuaFileLoaded`, `listen(port)` and `onError`. Scripts must be compiled at `debugLevel = 2`.
- **Transport.** DAP over TCP. It listens on `0.0.0.0`, all interfaces, not loopback (`debugger/src/debugger.cpp`). The VS Code example uses port 58000.
- **Pause model.** It **blocks the VM thread** on a condition variable inside the callback, and services pause requests from `interrupt`. It never calls `lua_break` or `lua_resume`.
- **Stepping.** `debugstep` with depth/line predicates: step-out on decreased depth, step-over on the same depth and a different line.
- **Internals.** It uses private VM internals: `lstate.h`, `luaA_toobject`, `clvalue`.
- **DAP handlers:**
  - Initialize, Attach, Launch, SetBreakpoints, SetExceptionBreakpoints, Continue, Threads, StackTrace, Scopes, Variables, SetVariable, Next, StepIn, StepOut, Evaluate, Pause, Disconnect.
  - Conditional breakpoints are supported.
  - Coroutines show as one "Main Thread".
- **VS Code extension.** `sssooonnnggg.luau-debugger` (debug type `luau`); the Marketplace shows 10,246 installs.

**Lute, `lute debug serve`** (https://github.com/luau-lang/lute, MIT, the official standalone Luau runtime in the `luau-lang` organisation):
- **Transport.** DAP "currently over an stdio pipe" (`docs/cli/debug/index.md`).
- **Features.** Live breakpoint edits; conditional, hit-count and log breakpoints; caught and uncaught exceptions; step in/over/out; pause; coroutines; evaluate; set variable.
- **Design** (`docs/cli/debug/ARCHITECTURE.md`, re-fetched by me):
  - A parent runtime runs the DAP server, written in Luau (`lute/cli/commands/debug/dap.luau`), over a C++ engine (`lute/debug/src/debuginternals.cpp`), and spawns the debuggee as a child runtime.
  - Pausing yields by default: "We perform this by calling `lua_break()` in one of the debug VM callbacks", because "it lets the coroutine suspend cleanly".
  - Where the thread cannot yield, it blocks on a condition variable instead: "The non-yieldable pathway exists so we can stop in all possible cases". Caught errors always take the blocking path.
- **Known limits.**
  - Breakpoint edits reach the debuggee only at its next pause.
  - Breakpoint expressions see only the current frame.
  - Table values are summarised two levels deep.
- **Coupling.** The engine includes `lstate.h` and is tied to Lute's `Runtime` class.
- **VS Code client.** `luau-lang/mandolin` (publisher RobloxCorporation, debug type `lute`).

**Other prior art:**
- **Luau upstream.** No debugger, debug REPL or DAP in `CLI/` (16 files; `Repl.cpp` has `-g<n>` for the debug level and sets only `interrupt`, for Ctrl+C). No debugger RFC.
- **EmmyLuaDebugger** (Lua 5.1–5.5, LuaJIT) and **local-lua-debugger-vscode** (5.1–5.3, LuaJIT) do not list Luau. local-lua-debugger relies on `debug.sethook`, which Luau does not have.
- **Lune.** Issue searches for "debugger", "breakpoint" and "dap" found nothing relevant.
- **Rust.** No Rust crate implements DAP for Luau. `mlua-probe-core` targets Lua 5.4 and has no DAP. The mlua PR is in section 2.4.

**What this means for rustudio:**
- **Neither project can be dropped in.** Linking `luau-debugger` into rustudio would mean a C++ build inside a Rust project. It would also need private VM headers and a Luau compiler built from the *same* patched `luau0-src` that rustudio vendors. Its blocking model would freeze rustudio's UI thread, and it listens on all interfaces. Rejected [H].
- **Lute is the reference design to copy.** It is maintained in the Luau organisation, runs real DAP traffic, and uses exactly the hybrid this doc recommends: park with `lua_break`, block only where the thread cannot yield. Port its ideas, not its code [H].

### 4.3 Luau upstream: the conformance test is the reference client

Luau's `tests/Conformance.test.cpp` (master, fetched 2026-11-12; Luau 745 may differ in detail) has a "Debugger" test. It is the smallest upstream example of the raw API above; Lute is the full one [V, through the summarising fetch]:
- It compiles with `copts.debugLevel = 2` and skips code generation ("Native code doesn't support debugging yet").
- `debugbreak` calls `lua_debugtrace(L)`, then breaks on odd hits only: "for every breakpoint, we break on the first invocation and continue on second / this allows us to easily step off breakpoints / (real implementation may require singlestepping)".
- `debuginterrupt` stores `ar->userdata` as the interrupted thread: "for resuming off a breakpoint inside a coroutine we need to resume the interrupted coroutine". The test's resume callback then calls `lua_resume(interruptedthread, nullptr, 0)` before the outer thread resumes.
- The driver loop resumes while `status == LUA_YIELD || status == LUA_BREAK`.
- Breakpoints are set from a C function that fetches the calling function (`lua_getinfo(L, lua_stackdepth(L) - 1, "f", &ar)`) and calls `lua_breakpoint(L, -1, line, enabled)`.
- The "InterruptInspection" test breaks from the `interrupt` callback, but only when `lua_isyieldable(L)`, and skips every other time. That is the pause pattern.

---

## 5. A minimal adapter inside rustudio

### 5.1 Pause model: park the coroutine (recommended) vs block in the hook

| | Park (break and return) | Block in the hook |
|---|---|---|
| How | `debugbreak` calls `lua_break`; `resume()` sees `LUA_BREAK` and parks the thread; play ticks stop stepping both sides and physics; the UI keeps rendering and DAP requests are served between frames | `debugbreak` blocks the OS thread and runs a nested DAP loop until "continue" |
| UI while paused | rustudio stays responsive: viewport frozen, Explorer and Properties live [H] | rustudio's window freezes; the 5 s stall log fires; the Play `Document` stays inside the VM's `World` the whole time |
| Stepping | Works: single-step takes effect on the next resume (section 2.3) | Does not work with `lua_singlestep`; it would need temporary breakpoints on every line |
| Non-yieldable contexts | Cannot park (`lua_break` errors) | Works anywhere |
| Fit with Luau's design | This is what Luau's API and its test are built around | Not what the API is shaped for |

**Recommendation: park** [H]. This is also Lute's default. `luau-debugger` blocks instead, but its host is a plain C++ program, not an editor UI (section 4.2).

For breakpoints in non-yieldable contexts, v1 skips the stop and sends a DAP `output` event ("breakpoint at X:12 not hit: inside a metamethod or engine callback"). Lute blocks in exactly those cases "so we can stop in all possible cases". rustudio can add that fallback later, at the price of a frozen window during those stops.

**Pause scope.** When any coroutine on either side stops, the whole Play session pauses: no physics step, no timers, no events on either side. Studio's behaviour here is [U], but pausing everything avoids replication and timing drift between the sides [H].

### 5.2 DAP request → Luau mechanism

| DAP | Mechanism in rustudio | Confidence |
|---|---|---|
| `initialize` | Capabilities: `supportsConfigurationDoneRequest`, `supportsEvaluateForHovers`; leave out conditional breakpoints, `setVariable` and `exceptionBreakpointFilters` in v1 | V for the DAP fields (0005 Part A §3) |
| `attach` | Attach to the running rustudio; if no Play session is running, breakpoints wait as unverified. A rustudio-specific `attach` argument may start Play/Run | H |
| `setBreakpoints(source, lines)` | Map the file path to an instance full name through `sourcemap.json`. Keep a table full name → lines. In `compile_script`, call `lua_breakpoint` on the new chunk for each line and report the adjusted `line` it returns as `verified: true` | V for `lua_breakpoint`; H for the rest |
| `configurationDone` | Release Play start if `attach` asked for it | H |
| `threads` | One DAP thread per side: Server = 1, Client = 2. Coroutines are not listed individually in v1 | H |
| `stopped` event | Reasons `breakpoint`, `step`, `pause` (and `exception` for `debugprotectederror` later) | V for the reason values (DAP spec) |
| `stackTrace(threadId)` | `lua_getinfo(L, level, "sln")` for each level of the parked coroutine (the inner one from `debuginterrupt` if there is one, then its parents). Skip `=rustudio.*` frames and C frames, and map chunk names to files | V for the API |
| `scopes(frameId)` | "Locals" (`lua_getlocal` n = 1.. until NULL), "Upvalues" (`lua_getinfo "f"`, then `lua_getupvalue`), "Script" (the script's environment table: `script` and globals) | V for the API; H for the grouping |
| `variables(ref)` | Values pushed into a per-pause registry table, keyed by handle. Tables expand with raw `lua_next`; Instances show `ClassName "Name"` and expand into properties and children through rustudio's own reflection. All handles are dropped on continue | H |
| `continue` | Arm skip-once for this thread's current `LOP_BREAK`, unpark, and resume via the patched `mlua` (or raw FFI) | V for the need (section 2.3) |
| `next` / `stepIn` / `stepOut` | Store `(thread, depth = lua_stackdepth, line)`, call `lua_singlestep(L, 1)`, resume. In `debugstep`: step-in breaks on any line change; step-over breaks on a line change at depth ≤ start; step-out breaks at depth < start. If the stepped thread yields (`task.wait`), the step finishes when it resumes | V for the hooks; H for the policy |
| `pause` | Arm the interrupt (rustudio's watchdog already arms it from another thread); the interrupt callback calls `lua_break` if `lua_isyieldable(L)`; otherwise pause at the next frame boundary between resumes | V for the mechanism |
| `evaluate(expr, frameId)` | Compile `return <expr>` and run it in a new thread at the paused thread's identity, inside `with_side`. Its environment's `__index` reads frame locals, then upvalues, then the script environment. Read-only in v1. Script timeout applies | H; `run_luau` is the precedent |
| `output` event | rustudio's Output lines while a session runs (the link already streams them; DAP `output` is optional) | H |
| `disconnect` | Clear all breakpoints (`lua_breakpoint(.., false)`), turn off single-step, resume parked threads | V for the API |

### 5.3 Connection shape

Options:
- **A. rustudio is the DAP server, in-process, on loopback TCP** (recommended). rustudio listens on `127.0.0.1:<port>` and AtomaCode connects and sends `attach`.
  - A rustudio background thread parses DAP and hands requests to the UI thread over a channel, with `ctx.request_repaint()`. The UI thread answers them between Lua steps in `play_tick`, so each answer waits at most about one frame [H].
  - DAP uses the same `Content-Length` framing as LSP. But it is not JSON-RPC: its messages carry `seq`, `type`, and `request_seq`, `success` and `command` on responses [V, DAP spec]. AtomaCode's planned `rpc.rs` can share the framing layer but not the JSON-RPC id table.
  - Other editors attach to adapters that listen on a port (VS Code's `DebugAdapterServer`, Zed and nvim-dap TCP adapters) [U], so a listening rustudio also serves them.
  - `luau-debugger` uses the same shape: an in-process TCP listener, though on all interfaces [V, section 4.2]. Lute uses stdio because it launches the debuggee itself as a child runtime. rustudio is already running when the user wants to debug, so attach over a socket fits better [H].
- **B. A separate adapter process** (`rustudio-dap.exe` speaking stdio DAP to the IDE and a private protocol to rustudio). Linking `luau-debugger`'s C++ library instead is rejected in section 4.2. The engine-side work (hooks, park, stack and variable reads) has to live in rustudio either way. The extra process only adds a second protocol and a lifecycle to manage. Rejected [H]. If a stdio-only client ever matters, a 50-line stdio↔TCP bridge covers it.
- **C. Reuse the rustudio link socket.** The link is one-way, rustudio → AtomaCode, and AtomaCode is its listener (`docs/RUSTUDIO_LINK.md`). Turning it into a two-way DAP channel would break the link's simple contract. Rejected.

**Discovery and safety for A:**
- **`evaluate` is code execution in the game VM**, with whatever engine APIs that identity can reach. Real HTTP through `HttpService` is one of them (`Cargo.toml`, "services domain: HttpService (real HTTP)").
- **Off by default.** Debugging is enabled by `[debugger] enabled = true` in `rustudio.toml`, which also selects debug level 2 (section 2.5). Port 0 is the default, meaning "pick a free port".
- **Port and token reach AtomaCode over the link.** rustudio sends them in a new link message, for example `{"t":"debug","port":N,"token":"..."}`. The link protocol already says receivers ignore unknown types, so v1 links stay compatible (`docs/RUSTUDIO_LINK.md`, "Messages"). AtomaCode passes the token in `attach`.
- **The token stops other local processes from driving the debugger** [H]. The rustudio link connector itself is not built yet (`docs/RUSTUDIO_LINK.md`, "rustudio side"), so DAP discovery depends on it, or on a fixed port as a fallback.

### 5.4 Source mapping

- **Breakpoints are keyed by instance full name**, the chunk name, mapped to and from files through `sourcemap.json`. AtomaCode already does this for Output jumps.
- **Runtime clones do not match** [H]. A script cloned at runtime under a new parent has a full name the sourcemap does not know. Examples: a character script copied into each player, or a tool moved into a backpack. The fix after v1 is to also match by a hash of the `Source` text.
- **Disk edits during Play.** If the sync replaces a script's `Source` while Play runs, its breakpoints apply to the next compile only [H].

---

## 6. Work estimate (rustudio side)

All rows are estimates [H]. One developer who knows rustudio.

| Piece | Content | LOC | Notes |
|---|---|---|---|
| DAP transport and types | Loopback listener thread, `Content-Length` framing, hand-written serde types for about 15 requests and 6 events, channel to the UI thread | 400–700 | Same shape as the AtomaCode client types; separate repos, so not shared code |
| Debugger core | Breakpoint table; `lua_breakpoint` in `compile_script`; `debugbreak`, `debugstep`, `debuginterrupt` and interrupt callbacks as `extern "C-unwind"` functions; skip-once; step state machine; non-yieldable fallback | 600–1,000 | New `unsafe` FFI: needs the owner's approval |
| Scheduler integration | `LUA_BREAK` in `resume()` via patched `mlua` or raw FFI; parked-thread state; pause gate in `play_tick` (both sides and physics); script-timeout clock stopped while paused; Stop Play while paused | 200–400 | The `mlua` patch itself is tens of lines |
| Inspection | `stackTrace`, `scopes` and `variables` over `lua_getinfo`, `lua_getlocal` and `lua_getupvalue`; handle table; Instance summaries through existing reflection | 400–700 | |
| Evaluate | `return <expr>` with a frame-environment proxy, identity, timeout | 150–300 | |
| Tests | Runtime-level tests in rustudio's existing pattern (`Runtime::new()`, then `step(1/60)` loops): break, park, continue, step over/in/out across `task.wait`, coroutine breaks, pause, non-yieldable skip, timeout while paused | 300–500 | |
| **Total** | | **≈2,000–3,500** | about 2–4 weeks [H] |

The AtomaCode side (M12's DAP client: gutter breakpoints, stack, variables, watch and debug console over `rpc.rs` framing) is unchanged by this spike. 0005 put the client types at a few hundred LOC [H].

---

## 7. Risks and unknowns, and how to settle them

1. **Park and resume on the real scheduler** [H]: skip-once, `debuginterrupt` with nested coroutines, the step state machine across `task.wait`. → The prototype in section 8.
2. **How many breakpoints land in non-yieldable code in real places** [U]: callbacks called from Rust among the 108 `Function::call` sites, metamethods, sort comparators. → Count during the prototype on a real place. If the number is high, add the block-in-hook fallback.
3. **Cost of debug level 2** in memory and compile time [H]. → Measure on the owner's large place ("Place A' Weapons client", 3k lines, cited in `Cargo.toml:73-77`) with and without it.
4. **`mlua` vendoring** [H]: one more patched crate to rebase on upgrades. → An ADR in rustudio. The alternative is raw FFI for debugged threads.
5. **The paused UI** [H]: what the rustudio window should allow while paused (camera moves, Explorer, Properties edits?). Property edits while paused could break a script's assumptions. → Owner's call; v1 can allow viewing only.
6. **Two sides, one session** [H]. Breakpoints on scripts that run on both sides (ModuleScripts required by both) hit in both VMs. Showing them as two DAP threads keeps that clear.
7. **Luau upgrades** [U]. `LuauSkipDebugLocked` and `LuauPromoteProto` in `ldebug.cpp:16-30` show that the breakpoint code still changes upstream. → Re-run the debugger tests on every Luau bump, as rustudio already does for flags (`runtime::luau_flags`).

---

## 8. Recommendation: conditional go

**Go for a minimal DAP in v1**: line breakpoints, continue, pause, step in/over/out, stack, locals, upvalues and script globals, read-only evaluate, and Server and Client as two threads. Two conditions apply:

1. **The owner accepts the rustudio-side work** (section 6): new `unsafe` FFI in rustudio, a vendored and patched `mlua` (or a raw-FFI resume path), and debug level 2 behind a setting. This work is in another repository and does not block any AtomaCode milestone, so it can run in parallel with M3–M11.
2. **A short prototype in rustudio passes first** [H: about 2–3 days]. It is one test in rustudio's runtime test style that:
   - sets a breakpoint through `compile_script`;
   - sees `LUA_BREAK` come back to `resume()` and parks the thread;
   - reads one local at debug level 2;
   - resumes past the breakpoint with skip-once;
   - steps over a line that contains `task.wait()`;
   - pauses through the interrupt.

If the prototype fails, or the rustudio work cannot be scheduled before M12, **DAP moves to post-v1**. Nothing else in the v1 plan depends on it. The M12 ADR "DAP scope for v1" would then record the no-go and point here.

Why not an unconditional go: every piece of the hard part is in rustudio, not AtomaCode, and it touches rustudio's scheduler and `unsafe` boundary.

Why not a no-go [V for the facts, H for the judgment]:
- The VM support is complete and verified.
- Luau's API is built for exactly this host-scheduler model.
- Lute, from the Luau organisation, shows the same design working end to end with DAP.
- rustudio's script runtime has single choke points for compile and resume. That is the best case for an embedded debugger.

## 9. Decisions for the owner

1. **DAP in v1 at all**, given that the work is in rustudio (section 8).
2. **`mlua` handling of `LUA_BREAK`**: vendor and patch `mlua` 0.12.2 (recommended, consistent with the four crates rustudio already patches), or a raw-FFI resume path for debugged threads.
3. **New `unsafe` code in rustudio** for the four debug callbacks and the FFI calls (AGENTS.md: memory-safety changes need approval).
4. **Debug level 2**: only when `[debugger] enabled` (recommended; it must be set before Play starts), or always, after a memory and compile-time measurement.
5. **Pause scope**: the whole Play session, both sides and physics (recommended), or only the VM that stopped.
6. **Non-yieldable breakpoints in v1**: skip with an Output warning (recommended), or Lute's block-in-hook fallback, which freezes rustudio's window while stopped there.
7. **Transport and security**: rustudio listens on loopback, off by default; port and token announced over the link (recommended). The link connector in rustudio must be built first.
8. **What the rustudio window allows while paused**: view only (recommended for v1), or property edits too.
9. **Breakpoint identity**: by instance full name through the sourcemap (v1), with a `Source` hash for runtime clones later.

---

## Sources

Local, read this session [V]:
- rustudio's `Cargo.toml` (lines 40, 72-82), `Cargo.lock` (mlua 0.12.2, mlua-sys 0.13.0, luau0-src 0.23.0+luau745).
- `vendor/mlua-sys/src/luau/lua.rs` (lines 40, 269-277, 515-641); `vendor/mlua-sys/src/luau/compat.rs` (lines 306-325).
- `vendor/luau0-src/luau/VM/src/ldebug.cpp` (16-30, 79-124, 242, 418-479, 514-594); `lvmexecute.cpp` (91-103, 160-217, 296, 316-331, 1306-1324, 3375-3392, 3991-3997); `ldo.cpp` (551-610, 743-832, 872-878, 925-947); `lcorolib.cpp` (20-178); `lstate.cpp` (133); `luau/Compiler/include/luacode.h` (30-33); `luau/Compiler/include/Luau/Compiler.h` (36-39); `luau/Compiler/src/Compiler.cpp` (572-591).
- `~/.cargo/registry/src/.../mlua-0.12.2/src/thread.rs` (417-480), `state.rs` (803-877, 1053), `state/extra.rs` (241-260), `function.rs` (555).
- rustudio: `src/runtime.rs` (1-60, 300-399, 1572, 3285-3365, 3551-3554, 4027-4128, 4298-4352, 4499-4572), `src/runtime_signals.rs` (250-270), `src/play.rs` (293-306, 1901-1925, 2837-2861, 3223-3239), `src/app.rs` (1617), `src/frame_watchdog.rs`, `src/domains/assets_cloud_scene.rs` (35-40), `src/domains/testing_debug.rs` (1-13), `api-dump.json` (debugger classes).
- Atoma: `docs/RUSTUDIO_LINK.md`, `docs/research/0005-ide-and-harness-needs.md` (Part A §3).

Web, fetched 2026-11-12 through a summarising fetch tool, by me:
- Luau conformance tests: https://raw.githubusercontent.com/luau-lang/luau/master/tests/Conformance.test.cpp (first 100k of 163k characters read) [V].
- DAP specification: https://microsoft.github.io/debug-adapter-protocol/specification (base protocol, `attach`, `pause`, `stopped` reasons; first 100k of 170k characters read) [V].
- Lute debugger architecture: https://raw.githubusercontent.com/luau-lang/lute/primary/docs/cli/debug/ARCHITECTURE.md [V].
- mlua PR #705: https://github.com/mlua-rs/mlua/pull/705 [V].

Web, fetched 2026-11-12 by the research subagent (section 4):
- luau-debugger: https://github.com/sssooonnnggg/luau-debugger (README, `debugger/include/debugger.h`, `debugger/src/debugger.cpp`, `debugger/src/internal/*`; GitHub API for repo, commits and releases); https://marketplace.visualstudio.com/items?itemName=sssooonnnggg.luau-debugger
- Lute: https://github.com/luau-lang/lute (`docs/cli/debug/index.md`, `lute/debug/src/debuginternals.cpp`); https://github.com/luau-lang/mandolin
- Roblox: https://create.roblox.com/docs/en-us/reference/engine/classes/ScriptDebuggerService.md, https://create.roblox.com/docs/en-us/reference/engine/enums/DebuggerResumeType.md, https://create.roblox.com/docs/en-us/scripting/sync.md, https://create.roblox.com/docs/llms.txt, https://devforum.roblox.com/t/beta-studio-debugger-luau-api/4691312
- Luau: https://raw.githubusercontent.com/luau-lang/luau/master/CLI/src/Repl.cpp, https://raw.githubusercontent.com/luau-lang/luau/master/VM/include/lua.h, https://luau.org/api/, https://luau.org/library, https://api.github.com/repos/luau-lang/rfcs/contents/docs
- Other: https://raw.githubusercontent.com/EmmyLua/EmmyLuaDebugger/master/README.md, https://raw.githubusercontent.com/tomblind/local-lua-debugger-vscode/master/README.md, https://docs.rs/crate/mlua-probe-core/latest/source/README.md, https://api.github.com/search/issues?q=repo:lune-org/lune+debugger
