# ADR 0011: Agent policy

- Status: **accepted** 2026-11-13. The owner approved decisions 1–6, 8 and 9 as written, including the Claude model in decision 3. Decision 7 was changed by the owner: ask mode on Windows only.
- Date: 2026-11-13
- Decided by: project owner
- Context:
  - The v1 roadmap (approved 2026-11-12) lists the harness agents:
    - Claude Code through `claude-agent-acp`, driving the user's own installed, logged-in CLI;
    - Codex through `codex-acp`;
    - Gemini CLI with `--acp`;
    - any custom ACP command.
  - It also says the product is never called "Claude Code".
  - This ADR fixes:
    - which programs AtomaCode runs and how it finds them;
    - what it does about logins;
    - which environment the agents get;
    - which permission mode a new thread starts in.
  - The architecture is in ADR 0010.
- Markers: [V] verified (run, or read from source); [U] unverified; [H] hypothesis.

## Decision (proposed)

1. **Four kinds of agent, each shown under its own name.**

   | Preset | Program | Arguments | Installed by the user with |
   |---|---|---|---|
   | Claude | `claude-agent-acp` | none | `npm install -g @agentclientprotocol/claude-agent-acp`, plus the Claude CLI itself |
   | Codex | `codex-acp` | none | `npm install -g @agentclientprotocol/codex-acp` |
   | Gemini | `gemini` | `--acp` | `npm install -g @google/gemini-cli` |
   | Custom | from settings | from settings | — |

   - The package names are the current ones [V, S1 §3.1]. `@zed-industries/claude-agent-acp` is an older name.
   - **Naming:**
     - The UI uses only the names `Claude`, `Codex` and `Gemini`.
     - AtomaCode never calls itself, or any part of itself, "Claude Code".
     - It shows no Anthropic, OpenAI or Google logos.
     - An agent's own name for itself (ACP `agentInfo`) is shown only in the agent's details tooltip.

2. **AtomaCode bundles no agent, adapter or CLI.** It finds them on `PATH` with `proc::find_program` (ADR 0009). An npm `.cmd` shim runs as `node <script>`, never through `cmd.exe` [V, M4].
   - **Ready:** the program was found.
   - **Not installed:** it was not found. The panel shows the install command from the table above and a `Copy` button.
   - **Node.js is a prerequisite** for all three presets as installed from npm [V, S1]. If the shim is found but `node` is not, the panel says `{agent} needs Node.js. Install it from nodejs.org, then reopen AtomaCode.`
   - The user docs (M13) list these prerequisites.

3. **Claude runs on the user's own installed, logged-in `claude` CLI.**
   - AtomaCode sets `CLAUDE_CODE_EXECUTABLE` to the `claude` it finds on `PATH`, so the adapter's own bundled copy is never used [V that the adapter honours the variable, S1].
     - Without a `claude` on `PATH`, the Claude preset shows Not installed and names both installs.
   - **AtomaCode never handles credentials.** It offers no login screen, stores no token or key, and never runs a login flow of its own.
     - The user logs in once, in a terminal, with the CLI's own command.
     - When the agent reports "not logged in" (decision 5), AtomaCode shows the login command for the user to run.
   - **The terms this is measured against.** The Claude Agent SDK overview says: "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK" [V, research 0005 Part B].
     - AtomaCode does not offer a claude.ai login. It drives a CLI the user installed and logged in to themselves.
     - T3 Code uses the same model and states that it complies [V, T3 FAQ, research 0005].
     - **Whether this satisfies the terms is the owner's decision, not a verified fact [U].** If the owner wants certainty, the answer is to ask Anthropic for approval.
   - Codex and Gemini follow the same rule: their own CLI, their own login, and no credentials in AtomaCode.

4. **The agent's own configuration applies, and the panel says so.**
   - Through the adapter, the Claude CLI loads the user's own skills, hooks and MCP servers [V, S1 §3.3]. Codex and Gemini read their own config files [U].
   - The empty thread shows `{agent} uses your own {agent} settings, including its MCP servers and hooks.`
   - In M5, AtomaCode passes `mcpServers: []` in `session/new`. M11 adds AtomaCode's own MCP server.

5. **"Not logged in" is detected from the error, not guessed.**
   - The signal is a `-32000` error at `session/new` (Codex, Gemini) or at `session/prompt` (Claude) [V, S1 §3.3].
   - The thread then shows the Not logged in card (design §4.26) with the agent's login command:
     - Claude: the `claude` path with `auth login`;
     - Codex: `codex login`;
     - Gemini: `gemini`, which starts its own login.
   - When the agent lists `authMethods` of type `terminal`, their command line is shown instead. That is the adapter's program with the method's args, for example `--cli auth login --claudeai` [V, S1].
   - **Codex and Gemini's commands are [U]**, to be checked in the manual run.
   - AtomaCode never sends `authenticate` in M5. Running a login inside AtomaCode's own terminal is an M8 question for the owner, under decision 3.

6. **Agents get the user's environment, minus a host session's variables.**
   - When AtomaCode is started from inside another agent session, that session's variables would reach the agents and could tie them to it.
   - **The set removed** is the one measured in a Claude Code session on this machine on 2026-11-13 [V]:
     - `CLAUDECODE`, `CLAUDE_PID`, `CLAUDE_AGENT_SDK_VERSION`;
     - `CLAUDE_CODE_CHILD_SESSION`, `CLAUDE_CODE_ENTRYPOINT`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_SESSION_ATTENDED`;
     - `CLAUDE_CODE_MESSAGING_SOCKET` and `CLAUDE_CODE_MESSAGING_TOKEN`. The last one is a secret.
   - **Everything else is kept,** including the user's own settings such as `ANTHROPIC_API_KEY` or `CLAUDE_CODE_GIT_BASH_PATH`. S1 removed every `CLAUDE*` and `ANTHROPIC*` variable, which would break users who configure Claude that way.
   - Which of these variables actually change an agent's behaviour was not tested [H]. Removing them is cheap either way.
   - A custom agent's `env` from settings is added on top.

7. **On Windows, every new thread starts in the agent's ask mode.** On macOS and Linux, a thread starts in the agent's own default (owner, 2026-11-13).
   - Claude has no sandbox on native Windows; on macOS, Linux and WSL 2 it does [V, research 0005]. Its ACP session starts in `auto`, its permission classifier [V, S1].
   - So on Windows, right after `session/new`, AtomaCode sends `session/set_mode` with the preset's ask mode: `default` for Claude [V, S1].
   - **Codex and Gemini's ask modes are [U]:** S1 could not list their modes without a login. Until the manual run fills them in, those presets keep the agent's own default, and the mode chip shows it.
   - A custom agent's ask mode is the optional `ask_mode` setting.
   - **The user can change the mode at any time** with the mode chip. Any mode other than the ask mode shows the chip in warn colour.
   - The mode is remembered per thread, not per agent: on Windows, a new thread always starts in ask mode.

8. **Custom agents come from settings.** Workspace settings apply only to trusted folders (ADR 0007). Example:

   ```toml
   [agents.my-agent]
   name = "My agent"
   command = "my-agent"        # looked up on PATH, or a path
   args = ["--acp"]
   env = { MY_AGENT_LOG = "1" }
   ask_mode = "ask"            # optional
   ```

   - `[agents.claude]`, `[agents.codex]` and `[agents.gemini]` override a preset's `command`, `args` and `env`. This is the "set binary path" fix for an unusual install.
   - `agents.wire_log` (ADR 0010 decision 10) sits in the same section.

9. **Data stays local.**
   - Transcripts are stored only in the local state folder (ADR 0010 decision 6). AtomaCode sends nothing anywhere itself and has no telemetry.
   - What an agent sends to its provider is between the user and that provider, under the user's own account.
   - The empty thread's line from decision 4 says it is the user's own agent.

## Consequences

- **The user installs Node.js, the adapters and the CLIs.** That is extra setup, but AtomaCode never ships or updates someone else's agent, and never holds a credential.
- **Claude's adapter ships its own `claude.exe`** (346 MB) as an optional npm dependency. S1 skipped it with `--omit=optional` [V]. Because AtomaCode always sets `CLAUDE_CODE_EXECUTABLE`, the user can install the adapter that way too. The install hint uses the plain command, because `--omit=optional` might break future adapter versions [H].
- **Until the manual run, the Codex and Gemini presets can't start in ask mode,** because their mode ids are unknown.

## Alternatives considered

- **Bundling the adapters**, as standalone executables (claude-agent-acp offers them [V]) or as npm packages. Startup is easier, but AtomaCode would then ship and update third-party code, and the installers grow by hundreds of MB.
- **Letting the adapter use its bundled `claude.exe`.** That is not "the user's own installed CLI", and it may differ in version and config from the user's `claude`.
- **An AtomaCode login screen that calls ACP `authenticate`.** This is the "offer claude.ai login" case the SDK terms restrict without approval.
- **Removing every `CLAUDE*` and `ANTHROPIC*` variable**, as S1 did. It breaks users who configure Claude with environment variables.
- **The agent's own default mode on Windows.** For Claude that is `auto`, a classifier that runs tools without asking, on an OS with no sandbox.
- **Ask mode on every OS.** One rule everywhere, but the owner chose to keep the agents' own defaults where they have a sandbox.

## Decisions for the owner

1. The Claude model in decision 3: AtomaCode drives the user's own `claude` CLI, always sets `CLAUDE_CODE_EXECUTABLE`, and handles no credentials. This includes the open question of whether it satisfies the Agent SDK terms.
2. No bundled adapters; Node.js is a documented prerequisite (decision 2).
3. The exact set of environment variables removed (decision 6).
4. Ask mode on every OS, or only on Windows (decision 7). **Decided: Windows only.**
