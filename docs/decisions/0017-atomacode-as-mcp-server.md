# ADR 0017: AtomaCode as an MCP server

- Status: **accepted**. The owner chose a hand-written subset over `rpc.rs`-style JSON, with no `rmcp` and no tokio, on 2026-11-14.
- Date: 2026-11-14
- Decided by: project owner
- Evidence: roadmap M11 ("AtomaCode as an MCP server"); ADR 0010 (the harness); the ACP schema's `McpServerStdio`.

## Context

- **What's missing:** agents can read and write files through ACP, but they can't see what only the IDE knows: the language servers' diagnostics, the open editors and the selection. Nor can they point the user at a place in the code.
- **MCP is what every supported agent speaks for tools,** and ACP's `session/new` and `session/load` take a list of MCP servers to start.

## Decision

1. **Four tools, and only these in v1:**
   - `get_diagnostics`: optionally for one path; returns `path:line:col: severity message [source]` lines from every language server.
   - `get_open_editors`: the tabs, marking the active one and the unsaved ones.
   - `get_selection`: the active editor's file, its 1-based lines, and the selected text.
   - `reveal`: opens a file at a line.
   - **Paths:** relative ones are taken from the folder, and absolute ones are confined to it (the same check as agent writes).
2. **A hand-written subset of MCP** (`mcp.rs`), newline-delimited JSON-RPC 2.0:
   - **Methods:** `initialize` (versions 2025-06-18, 2025-03-26 and 2024-11-05; the client's when known, else the newest), `ping`, `tools/list` and `tools/call`. Notifications get no reply; unknown methods get -32601, and bad JSON -32700.
   - **Robustness:** a leading UTF-8 byte-order mark is tolerated.
3. **Transport:**
   - **In-app server:** the app listens on `127.0.0.1` on a random port.
   - **Tokens:** each agent session gets a fresh 256-bit token from the OS random source (`getrandom`, already in the dependency tree), and is offered `atomacode --mcp-stdio` as a stdio MCP server, with the port and token in its environment.
   - **The bridge** sends the token first, then copies bytes both ways. A connection with an unknown token is dropped.
4. **Answers come from the UI thread.**
   - A tool call becomes a `Query` on a channel and wakes the UI with a repaint request.
   - The app answers on its next frame, so nothing is computed per frame when no agent asks.
   - A call waits at most 10 s.
5. **Offline mode:** with no port or token, or nothing listening, the bridge answers by itself. The handshake and tool list work, and calls return "No AtomaCode window is connected". The installer smoke test checks this handshake on all three OSes.
6. **Not in v1:**
   - resources, prompts, sampling or notifications;
   - the user's own MCP servers in `mcpServers`: agents already load their own MCP configuration, and adding them again could start them twice.

## Consequences

- **Security:** any local process can connect to the port, but without the session's token it gets nothing. The token travels only in the agent process's environment.
- **Load:** each agent session runs one short-lived bridge process.
- **Not yet confirmed with real agents:** that Claude, Codex and Gemini each call `get_diagnostics`. That roadmap check needs the owner's logins and is on the M11 checklist.
