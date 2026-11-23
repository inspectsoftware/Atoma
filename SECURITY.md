# Security

## Reporting a vulnerability

Report it privately through GitHub's private vulnerability reporting: open the repository's **Security** tab and choose **Report a vulnerability**. Please don't open a public issue for it.

Say what is affected, how to reproduce it, and what an attacker could do with it. GitHub keeps the report between you and the maintainer.

## Versions

No release has been published yet. Fixes go to `main`.

## Where to look

Atoma Code runs programs and talks to other processes for the user, so these parts carry the most risk:

- **Agents running tools.** Agents (Claude, Codex, Gemini CLI or a custom command) run as local processes over the Agent Client Protocol with the user's rights. They ask before a tool call unless the user picked a mode that doesn't, and their file changes can be reviewed and undone through checkpoints kept as hidden git refs. Computer use, which lets an agent see the screen and use the mouse and keyboard on Windows, is off for every thread until the user turns it on.
- **The MCP server.** Atoma Code serves its own tools to agents on a loopback TCP port the system picks, through an `atomacode --mcp-stdio` bridge. Each agent session gets a fresh random 256-bit token.
- **The terminal.** Terminal tabs run the user's shell, built on `alacritty_terminal`, and read whatever programs print, escape sequences included. Ctrl+Click on a path opens the file.
- **The browser.** On Windows, the agent window has a WebView2 browser with a profile of its own, apart from the user's browser. Agents can open, read and click pages in it.
- **Extensions.** Extensions in VS Code's format come from Open VSX over https, or from a `.vsix` file. They are read as data only: no extension code runs. Unpacking a `.vsix` refuses names that would leave the extension's folder and bounds how much it unpacks.
- **The link socket.** Atoma Code listens on `127.0.0.1:47801` (or `--port N`) for rustudio's Output. It is loopback only and receive only, drops lines over 64 KiB and skips invalid JSON.
- **Remote access.** Off by default. When on, it serves plain HTTP on the local network, protected by a 256-bit token in the address. It is not encrypted.
- **Workspace trust.** Until the user trusts a folder, Atoma Code runs none of its programs: no tasks, run, tests, debugger, git, or language servers that can run the folder's code, and none of the programs named in its settings file. A way around this is a vulnerability.
