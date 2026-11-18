# ADR 0018: Tasks, and DAP scope for v1

- Status: **accepted**. The owner chose "research first; DAP only if a working Luau adapter exists" on 2026-11-14. Tasks ship either way.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: roadmap M12; research 0009 (spike S3, a Luau debug adapter for rustudio); ADR 0007 (the trust gate); ADR 0013 (the terminal).

## Context

- **Tasks:** a Roblox project's build, lint and serve steps (`rojo build`, `selene`, `rojo serve`) are commands people run again and again. Their output names files and lines that belong in Problems.
- **DAP:** research 0009 found no debug adapter for rustudio's Luau VM. Building one is new work inside rustudio:
  - a patched `mlua`, with `unsafe` FFI to `lua_break` and the debug API;
  - a park and resume model on rustudio's scheduler;
  - a loopback DAP server.

  Its recommendation was a conditional go, after a prototype in rustudio.

## Decision

1. **DAP is out of v1.** *Changed by ADR 0021 decision 7 (2026-11-14): the owner asked for a debugger, and AtomaCode now has a DAP client for the languages that have an adapter. What follows still holds for Luau in rustudio.* The owner's rule was "only if a working adapter exists", and none does. Building one is rustudio work, outside this repository and outside v1. DAP moves to the post-v1 list, and research 0009 keeps the design (park with `lua_break`; Lute as the reference) for when it starts.
2. **Tasks live in `.atomacode/tasks.toml`,** as `[[task]]` tables:
   - **What runs:** `name`, and exactly one of `command` (a line for the user's shell) or `program` with `args`;
   - **Options:** `cwd`, relative to the folder; `depends_on`; `background`; `default`, the task Ctrl+Shift+B runs;
   - **`problem_matcher`:** `"luau"` (luau-lsp analyze), `"selene"` (`--display-style=quiet`), `"generic"` (`path:line:col: severity: message`), or a regex table with capture-group numbers.
   - **Checks:** the file is checked as a whole: unknown fields, duplicate names, unknown dependencies, cycles, and unknown matchers or bad regexes are errors, with the file named.
3. **Each step runs in its own terminal tab,** as the terminal's process: the program, or the shell with `-Command`, `/c` or `-c` (cmd gets `/s /c "line"` since 2026-11-18: ADR 0021 decision 4, amended).
   - When it exits, its scrollback goes through the matcher, and the findings replace that task's earlier ones in Problems: `Lsp::set_external`, shown in the Problems tab, the gutter and MCP `get_diagnostics`.
   - **Sequence:** dependencies run first, in order. A non-zero exit stops the chain. A `background` step is started and not waited for.
4. **Tasks run programs,** so a folder's tasks run only when the folder is trusted (ADR 0007). Otherwise the status bar says how to trust it.
5. **Commands:** "Run task" lists the tasks in the palette. "Run build task" (Ctrl+Shift+B) runs the `default` task, or lists them when there is none.

## Consequences

- **Matching runs once, at exit:** a background task's output is never matched, and a long task shows its problems only when it ends. *Replaced by ADR 0021 decision 4 (2026-11-14): problems are read while a task runs.*
- **One task chain runs at a time.** *Replaced by ADR 0021 decision 4: several run side by side.*
- **Matchers read what the terminal kept,** 10,000 lines of scrollback. Longer output loses its first lines.
