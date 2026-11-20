# Getting started with Atoma Code

Atoma Code is a code editor. This page shows the first things to do, one short part at a time. The [user guide](USER_GUIDE.md) has the details. You can open both pages again from the **Help** menu at the top of the window.

## Open a folder

Atoma Code works on a folder: the folder that holds your project's files.

1. Click **OPEN FOLDER** on the left, under **NO FOLDER** (it is also in the middle of the window when no page like this one is open), or press Ctrl+O, or choose **File › Open folder**.
2. Pick the folder and confirm.
3. Its files are listed on the left, under **Files**. Click a file to open it.

Next time you start Atoma Code, the same folder opens again by itself.

## The trust question

The first time you open a folder, Atoma Code asks whether you trust it, with the folder's name: for example **Do you trust MyGame?**

A project can contain programs that start by themselves when an editor runs or builds it. Until you trust the folder, Atoma Code starts none of them. You can still read and edit every file.

- Choose **Trust this folder** for your own work, or for a project you know.
- Choose **Not now** for a folder you downloaded and haven't looked at. A **Restricted** label then shows at the bottom of the window; click it when you are ready to trust the folder.

## Run your code

Open the file you want to run and press **F5**, or click **RUN** at the top right. Atoma Code saves the file and runs it. What your program prints shows in a tab at the bottom of the window.

To run a file, the program for its language must be installed on your computer: Python for a `.py` file, Node.js for a `.js` file, and so on. If it is missing, the bar at the very bottom of the window (the status bar) says which program to install. More in [Run and build](USER_GUIDE.md#run-and-build).

## When something is wrong

- **In the code:** a mistake is underlined with a wavy line. Rest the mouse on it to read what is wrong. This needs the language's helper program (see [Autocomplete and hints](#autocomplete-and-hints)).
- **The list of problems:** choose **View › Show Problems**. Every problem is listed with its file and line. Click one to jump there. F8 goes to the next one.
- **When a run fails:** read the tab at the bottom where the program ran. The error message is there, often with the line it happened on.

## Autocomplete and hints

When you type, Atoma Code can suggest names, and when you rest the mouse on a name, it can show what it is. For most languages this comes from a *language server*: a helper program, one per language, that you install once. Luau's comes with Atoma Code.

When a language's helper is missing, the status bar at the bottom says so, for example `Python (pyright) server not installed`. Click it: Atoma Code shows the command that installs it, and **Run in terminal** runs that command for you. Some of these commands need Node.js, from nodejs.org: when it is missing, the sheet says so and has a button for the page. Install it, then click **Look again**; there is no need to restart Atoma Code.

Press Ctrl+Space to ask for suggestions at any time. More in [Completion and diagnostics](USER_GUIDE.md#completion-and-diagnostics-in-other-languages).

## Text size and colours

- **Everything bigger or smaller:** Ctrl+Plus and Ctrl+Minus, and Ctrl+0 for the normal size. This lasts until you close Atoma Code.
- **Settings:** click **SETTINGS** at the top right (or press Ctrl+,). On the **Appearance** page you choose light or dark, the zoom of the whole window, and the code's font and size. A change applies at once and is kept for next time.

More in [Settings](USER_GUIDE.md#settings).

## The agent window

**AGENT** at the top right (or Ctrl+Alt+B) opens a window where an AI agent can read and change your code for you. Atoma Code has no AI of its own. The agent window needs three things:

1. **An agent program** on your computer: Claude Code, Codex or Gemini CLI.
2. **Node.js** (from nodejs.org), which some of these agents run on. The list of agents in the agent window says `Needs Node.js` when it is missing.
3. **An account** with the company that makes the agent. Using an agent can cost money: that is between you and that company, not Atoma Code.

If the agent isn't logged in, **Log in** in the agent window starts its own login. More in [Agents](USER_GUIDE.md#agents).

## Where to find help

- **Help › Getting started** opens this page, and **Help › User guide** the full guide. Click a heading on the left of the page to jump to it.
- **Search commands** at the top of the window (or Ctrl+Shift+P) finds every command by its name, with its keyboard shortcut.
- Rest the mouse on a button to see what it does.
