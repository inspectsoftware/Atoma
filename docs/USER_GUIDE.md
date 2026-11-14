# AtomaCode user guide

AtomaCode is an editor for the Luau files of a rustudio project, with AI agents built in. This guide covers what to install first, how to set it up, and where its settings live.

## Before you start

| You need | For | How to get it |
|---|---|---|
| Windows 10 (19044 or later), macOS 11 or later, or Ubuntu 22.04 or later | AtomaCode itself | The installer from the release page |
| Git 2.25 or later on `PATH` | Source control, checkpoints, worktrees | git-scm.com. The Windows installer tells you if it's missing. |
| An agent you are logged in to | The agent panel | Claude Code (`claude`), Codex, Gemini CLI, or any ACP command |
| Node.js | Agents that run on Node (Codex's and Claude's ACP adapters) | nodejs.org; the agent menu says "Needs Node.js" when it is missing |

luau-lsp comes bundled. The Roblox type definitions are downloaded the first time a folder opens.

### Logging in to an agent

Agents keep their own logins. If the agent chip shows the warning colour, use **Log in** in the panel: it opens a terminal running the agent's own login command. Then send your message again.

## Settings

Settings are TOML files. Edit them with **Open settings** (Ctrl+,) or **Open folder settings** in the command palette (Ctrl+Shift+P).

- **User:** `%APPDATA%\AtomaCode\settings.toml` on Windows, `~/Library/Application Support/AtomaCode/settings.toml` on macOS, `~/.config/atomacode/settings.toml` on Linux.
- **Folder:** `.atomacode/settings.toml` in the project. It overrides the user file.
  - Sections that run programs, `[lsp]`, `[format]`, `[agents]` and `[terminal]`, apply only once you trust the folder (command palette: **Trust this folder**).

```toml
[editor]
theme = "system"        # "light" or "dark"; applies on the next start
auto_save = "off"       # "after_delay" or "focus_change"
hot_exit = true

[lsp.json]              # another language server
command = "vscode-json-language-server"
args = ["--stdio"]
extensions = ["json"]
comment = "//"          # the line comment Ctrl+/ uses for these files
```

## Extensions

AtomaCode reads extensions in VS Code's format and uses their data: today, their languages and their grammars, which colour the code. **It never runs an extension's code**, so an extension's commands, views and its own language server do nothing.

Installing is by hand for now; an Extensions view is on the way.

1. Get the extension's `.vsix` file, for example from [open-vsx.org](https://open-vsx.org). VS Code's own language grammars are there under the `vscode` publisher, such as `vscode.rust`.
2. A `.vsix` is a zip. Unpack it, and copy its `extension` folder into AtomaCode's `extensions` folder, under any name:
   - Windows: `%LOCALAPPDATA%\AtomaCode\extensions\vscode.rust\`
   - macOS: `~/Library/Application Support/AtomaCode/extensions/vscode.rust/`
   - Linux: `~/.local/state/atomacode/extensions/vscode.rust/`

   `package.json` must sit directly in that folder.
3. Restart AtomaCode. Problems with an extension are listed in **Output › AtomaCode**.

To remove an extension, delete its folder. `.luau` and `.lua` files always use AtomaCode's own Luau colouring. For completion and diagnostics in another language, add its language server under `[lsp.<name>]` in the settings, as above.

## Tasks

Put build, lint and serve commands in `.atomacode/tasks.toml`:

```toml
[[task]]
name = "lint"
command = "selene src --display-style=quiet"   # a line for your shell
problem_matcher = "selene"                     # luau, selene, generic, or a regex table

[[task]]
name = "build"
program = "rojo"                               # or a program with arguments
args = ["build", "-o", "build.rbxlx"]
depends_on = ["lint"]
default = true                                 # Ctrl+Shift+B runs it

[[task]]
name = "serve"
command = "rojo serve"
background = true                              # started, not waited for
```

**Run task** (command palette) lists them; **Run build task** (Ctrl+Shift+B) runs the default one.
- Each step opens its own terminal tab.
- When a step ends, its problems join the Problems tab.
- A failing step stops the rest.
- Tasks run only in a trusted folder.

## Agents

- **Threads:** **New thread** (+) starts one; several can run at once, and the chips under the header switch between them. A chip's dot turns amber when a thread waits for you and red when it fails.
- **Mentions:** in a message, `@path/to/file.luau` (or `@file.luau:12`) sends a file, `@problems` sends the diagnostics, and `@selection` the editor's selection. Drop an image on the panel to send it to agents that take images.
- **Commands and options:** `/` lists the agent's own commands. The chips next to the mode chip are its options, such as the model.
- **Queue:** a message sent while the agent works waits for the turn to end.
- **Follow** makes the editor open what the agent's tools point at.
- **Changes:** after a turn, the Changes card lists every file the turn changed, including changes made from a shell. You can:
  - reject one hunk, a file, or **Restore all**: files go back, but the conversation stays;
  - start a thread with **New thread in a worktree** to keep the agent's work in a separate copy of the folder until you **Apply to folder**.
- **Checkpoints:** AtomaCode keeps them as hidden git refs (`refs/atomacode/checkpoints/…`). They never touch your branches, index or history. The first turn in a repository explains how to delete them.
- **MCP:** agents can call AtomaCode's own tools, `get_diagnostics`, `get_open_editors`, `get_selection` and `reveal`. AtomaCode passes them to each agent session itself; nothing to set up.

## Keyboard

The command palette (Ctrl+Shift+P) shows every command with its keys. **Open keyboard shortcuts** changes them.

## Where things are kept

- **Threads:** under the state folder (`%LOCALAPPDATA%\AtomaCode` on Windows, `~/Library/Application Support/AtomaCode` on macOS, `~/.local/state/atomacode` on Linux), `threads/`.
- **Worktrees:** `worktrees/`.
- **Sessions:** `sessions/`.
- **Third-party licences:** shipped with the installer, in the `third-party` folder.
