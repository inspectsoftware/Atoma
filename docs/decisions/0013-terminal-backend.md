# ADR 0013: Terminal backend

- Status: **accepted**. The owner approved the crate, the shell order (pwsh first), the new `unsafe` for the Job Object, and pipes for agent commands on 2026-11-13.
- Date: 2026-11-13
- Decided by: project owner
- Evidence: roadmap M8; `alacritty_terminal` 0.26.0 read in source (its `Cargo.toml` and `src/tty`).
- Builds on: ADR 0008 (the bottom panel's Terminal tab), ADR 0009 (processes), ADR 0010 (the harness).

## Context

- **What M8 adds.** Terminal tabs in the bottom panel, and the ACP `terminal/*` methods that agents use to run commands.
- **What a terminal needs:**
  - a pseudo-terminal: ConPTY on Windows, a pty on macOS and Linux;
  - a VT parser and a grid with scrollback;
  - a renderer;
  - selection, copy and paste, and resize.
- **`alacritty_terminal` 0.26.0** [read in source]:
  - Apache-2.0, MSRV 1.85.
  - It has the grid and the VT handling (`Term`, over `vte` 0.15), selection, search, and a PTY layer (`tty`): ConPTY on Windows, openpty on Unix. An I/O thread (`event_loop`) reads the PTY and reports through an `EventListener`.
  - Its dependencies: `base64`, `bitflags`, `home`, `libc`, `log`, `parking_lot`, `polling`, `regex-automata`, `unicode-width`, `vte`, and `serde` behind its default feature. On Windows: `miow`, `piper`, `windows-sys` 0.59. On Unix: `rustix`, `rustix-openpty`, `signal-hook`.
  - Its `tty` starts the shell itself. On Windows the process handle is reachable (`ChildExitWatcher::raw_handle`).
- **ADR 0009 rule:** every program AtomaCode starts is in a kill-on-close Job Object on Windows, or its own process group on Unix.

## Decision

1. **Crate:** `alacritty_terminal` 0.26.0 with `default-features = false` (no `serde`). `egui_term` is a reference only, as the roadmap says.
2. **Shell:**
   - Windows: `pwsh`, else `powershell`, else `cmd`, found on `PATH` with `proc.rs`.
   - macOS and Linux: `$SHELL` from the login environment, else `/bin/sh`.
   - `[terminal] shell` and `args` override it. They run a program, so a folder's settings file gets them only once the folder is trusted (ADR 0007).
   - The shell starts in the open folder.
3. **Processes:**
   - Windows: the shell starts through `alacritty_terminal`'s ConPTY. Right after, AtomaCode assigns its process handle to a kill-on-close Job Object, through a new function in `proc.rs` (new `unsafe`, kept in `proc.rs` as ADR 0009 requires). Anything the shell starts in the moment before that escapes the job. Closing the ConPTY also ends what is attached to it.
   - Unix: `alacritty_terminal` puts the shell in its own session. Closing the pty hangs it up.
4. **Rendering:** a widget of our own, in `terminal.rs`.
   - One `LayoutJob` per visible row, built from the grid's cells. Colours: the 16 ANSI colours from the theme, the 256-colour cube, and true colour.
   - The cursor, selection (alacritty's), copy and paste (bracketed when the shell asks), and 10,000 lines of scrollback.
   - Resize follows the panel.
   - `path:line` links open in the editor.
   - It repaints only when the I/O thread reports output; idle, it never repaints.
5. **UI:** a `TERMINAL` tab in the bottom panel (ADR 0008 decision 4), with several terminals, `New terminal` and `Kill terminal`, and Ctrl+\` to show it.
6. **ACP terminals** (`terminal/create`, `output`, `wait_for_exit`, `kill`, `release`) run the agent's command with `proc.rs` and pipes, not a pseudo-terminal:
   - they stay in AtomaCode's Job Objects;
   - their output is plain text, cut to the agent's `outputByteLimit`;
   - it streams live into the tool card.

   The client advertises `terminal: true`. An agent's `auth.terminal` login becomes a `Log in` button that opens a terminal tab running that login.

## Amendment, 2026-11-15: the Windows installer bundles Microsoft's console host

- **Decided by:** the owner, on the recommendation to bundle after a trial ("start with 3").
- **The problem** [measured on Windows 10 19044, in STATUS M15d and M15e]: the ConPTY that ships with Windows 10 keeps a program's request for the mouse and for the alternate screen to itself, and it wraps a long line without marking the wrap. So vim, htop and a pager's wheel did nothing in the terminal, and a task's long output lines were put back together by a guess.
- **The decision:**
  7. The Windows installer puts Microsoft's `conpty.dll` and `OpenConsole.exe` beside `atomacode.exe`. `alacritty_terminal` loads a `conpty.dll` by name, and Windows looks in the program's folder first, so this copy is the one used.
  8. They come from the NuGet package `Microsoft.Windows.Console.ConPTY`, version 1.25.261109001, of the Windows Terminal project (MIT). `installer/conpty.txt` pins the package and both files by SHA-256, and the build script checks all three. The files ship as Microsoft signed them. Their notice is `installer/third-party/conpty-NOTICE.txt`.
  9. With the two files beside the program, a task's output is read by its marked wraps alone, with no guess (`terminal::bundled_console`).
  10. A build that is not installed (`cargo run`, the tests) has no such files and behaves as before.
- **The trial** [measured 2026-11-15, Windows 10 19044, both files with a valid Microsoft signature]:

  | Check | Windows' own ConPTY | The bundled console host |
  |---|---|---|
  | A program's request for the mouse reaches the terminal (`a_program_can_ask_for_the_mouse`) | no: the test fails after its 30 s | yes, in about 1 s |
  | A 200-char line in an 80-column terminal comes as one line (`a_long_output_line_comes_marked`) | no | yes |
  | The terminal, task and test-runner tests | pass | 21 pass |
  | 200,000 lines (`bench_terminal_burst`; gate: no frame over 33 ms) | 7.4 s; CPU ms per frame median 0.64, p95 0.72, max 3.54 | 1.8 to 1.9 s; median 1.17, p95 1.22 to 1.31, max 1.89 to 3.68 |
  | An `OpenConsole.exe` left after the tests | | none |

- **Consequences:**
  - The installer grows by the two files, 1.2 MB before compression.
  - The package says it works from Windows 10.0.17763 on. AtomaCode's installer asks for Windows 10; a build older than 17763 was not tried.
  - A new console host version is a reviewed change of `installer/conpty.txt`, as for luau-lsp.
  - CI runs the two tests above on the build's copy of the files, on Windows.
- **Not measured:** what is left running when AtomaCode crashes with a terminal open; a real mouse program (vim, htop) by hand; Windows 11.

## Verification (roadmap M8)

- VT-to-grid tests: bytes fed to `Term` give the expected grid text and colours.
- A shell round trip in CI on each OS: start the default shell, type `echo`, read it back from the grid.
- A 200,000-line burst with no frame over 33 ms.
- Zero repaints while idle.
- ACP terminal tests against the fake agent.

## Alternatives considered

- **Our own VT parser and grid on `vte`.** Smaller in dependencies, but the grid, scrollback, resize reflow, selection and the escape-sequence coverage are most of what `alacritty_terminal` is. Rejected.
- **`portable-pty` for the PTY, and `alacritty_terminal` for the grid only.** One more dependency, and `alacritty_terminal`'s own tty already covers ConPTY and openpty.
- **ACP terminals in a real pseudo-terminal.** Commands would behave as they do interactively (colours, pagers), but the process would sit outside the Job Object until assigned, and agents read plain text best.
