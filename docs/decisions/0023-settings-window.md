# ADR 0023: The Settings window

- Status: **accepted in direction** by the owner on 2026-11-15; the pages, the new keys and the layout below are the builder's and wait for the owner's review of the built window.
- Date: 2026-11-15
- Decided by: project owner (the direction): "Settings, a window opens with every setting you'd need for customization or the IDE itself".
- Evidence: `settings.rs`, `commands.rs` and `app.rs` as built in M3 to M17; `toml_edit` 0.25.19, read in source; egui 0.37's viewports, as the agent window uses them (ADR 0022).
- Changes:
  - ADR 0007: its settings stay TOML files, layered as before. This ADR adds a window that writes the user's file, and new keys.
  - ADR 0020 decision 8: "AtomaCode does not rewrite the user's settings file" no longer holds. The colour theme's choice stays in `colour-theme.toml`.
  - Design spec §4.22 ("There is no settings UI").
- Markers: [V] verified (measured, or read from source); [U] unverified; [choice] the builder's choice, for the owner to overturn.

## Context

- **What was there.** Settings were two TOML files opened in the editor (ADR 0007): `Open settings` (Ctrl+,) opened `settings.toml`. The keys were few: auto-save, hot exit, the light or dark look, and the program sections `[lsp]`, `[format]`, `[agents]` and `[terminal]`. Shortcuts were changed by writing `[[bind]]` entries in `keymap.toml`.
- **What the owner asked for.** A window with the settings in it, for customization and for the IDE itself.
- **What customization had no key at all:** the size of the code, the size of the window's contents, line numbers, the current-line band, bracket pairs, the indentation of a new file, and tidying on save.

## Decision

1. **Settings get a panel of their own** (amended 2026-11-15, the owner: "make it not a window, but an UI panel with all the settings, background is a bit darkened when it opens up"). `Open settings` (Ctrl+,, the `SETTINGS` button) opens and closes a panel over the main window, an egui `Modal`, with the window behind it darkened (black at 55%). Until the amendment it was a second OS window, as the agent window is.
   - It is 920 × 680, smaller in a smaller window (24px from each edge). It is not kept in the session: a start opens no Settings panel [choice]. Esc, its ×, a click on the darkened window, or its shortcut close it; while a shortcut is being recorded, Esc is the recording's and closes nothing. While it is open the main window takes no shortcut but the panel's own.
   - Its shortcut closes it from inside, and so does Esc while no field has the focus.
   - **`Open settings file`** is a new command for what Ctrl+, did before: `settings.toml` in the editor. `Open folder settings` and `Open keyboard shortcuts` are unchanged.

2. **The window writes the user's files, one key at a time.**
   - A control's change is written to `settings.toml` in the config folder at once, with `toml_edit`: every other key, every comment and the file's order stay as they are. A changed key keeps the comment on its line. A missing file starts from the commented template.
   - **A value equal to the default is not written:** the key is taken out [choice]. The file then holds only what the user changed, and a later change of a default reaches them.
   - A table the key needs is made. A server's table that a removal leaves empty (`[lsp.<name>]`) goes too, because an empty one would read as a server with no command. A section (`[editor]`) stays.
   - The write is the crash-safe one (ADR 0007 decision 5). The settings are read again right after it, so the change shows without waiting for the file watcher.
   - **A file that is not valid TOML is never written over.** The window says which line is wrong and offers `Open settings.toml`; until the file is fixed, no setting can be changed.
   - **The folder's file is not written** [choice]. The window edits the user's settings. Where the open folder's own file sets a key, the row says so, since that value wins in this folder. `Open` on the About page opens the folder's file.
     - **Amended 2026-11-15 (review of user study item B2):** in a folder that isn't trusted, the folder's fonts and program sections are ignored (ADR 0007 decision 2), so for those keys the row says `it applies once you trust the folder` instead of `wins here`. Before, the Code font, Window font and Shell rows told the user their own value would not take effect when it did.
   - **Why `toml_edit`:** a hand-written key setter would have to know inline tables, dotted keys, multi-line strings and arrays of tables to be safe. `toml_edit` is by the authors of `toml` and shares its parser (`toml_parser`, `toml_datetime`, `toml_writer`, `winnow`). It was already in the lock file, through the proc macros of `zbus` and `num_enum`; making it a direct dependency adds no crate to it [V: `Cargo.lock` gained two lines, the dependency itself].

3. **New keys.** Each applies as soon as the file changes.

   | Key | Default | What it does |
   |---|---|---|
   | `[editor] font_size` | 14 | The code's size, 8 to 40. A line's height keeps the proportion of 20 to 14. The terminal's text is one smaller, as before. |
   | `[window] zoom` | 1.0 | The size of everything, 0.5 to 3.0 (egui's zoom factor). |
   | `[editor] line_numbers` | true | The numbers in the gutter. Without them the gutter keeps its marks and the fold chevrons. |
   | `[editor] highlight_line` | true | The band on the caret's line. |
   | `[editor] auto_close` | true | An opening bracket or quote adds its closer (design spec §4.29). |
   | `[editor] indent` | `"tab"` | The indentation of a file that has none yet: `"tab"`, `"spaces_2"` or `"spaces_4"`. A file that is indented keeps its own, as before. |
   | `[editor] trim_trailing_whitespace` | false | Save removes spaces and tabs at the ends of lines. |
   | `[editor] final_newline` | false | Save ends the file with a line break, of the kind the file uses. |

   - **Tidying on save is for a save the user asked for** (Save, Save all, Save as). Auto-save writes the text as it is: a space just typed is not taken from under the caret [choice]. The tidying is one undo step.
   - **The zoom is given to egui only when the setting changes,** so egui's own Ctrl+Plus and Ctrl+Minus are not undone each frame [U: those keys were not tried in the running app].
   - **The code's size is one value for every code view,** held as the print's colours are (`theme.rs`): `theme::code_size()` and `theme::code_line()` replace the constants `CODE_SIZE` and `CODE_LINE`.
   - The line-number, band and pair settings are fields of each view (`code_view::ViewOptions`), set by the editors before a view is shown, so a test can set one view's without touching the others.

4. **The pages.** A column of pages on the left, the chosen page on the right, a footer with what the last change said.

   | Page | What is on it |
   |---|---|
   | Appearance | light or dark (applied at once since 2026-11-15, ADR 0015); zoom; code size; the colour theme of the code, from the installed extensions (ADR 0020 decision 8) |
   | Editor | line numbers; the caret's line; bracket pairs; indentation of a new file |
   | Saving | auto-save and its pause; hot exit; trim line ends; final line break; format on save |
   | Files | (added 2026-11-16, user study item B5; ADR 0007 decision 1, amended) what the Files tree, Go to file and Search leave out (`files.exclude`); what changes on disk aren't followed (`files.watcher_exclude`) |
   | Languages | StyLua's program; the largest file for a language server; every language server with a switch (`[lsp.<name>] enabled`), its command line, its file endings, and `not installed` when its program is not on `PATH` |
   | Terminal | the shell's program |
   | Agents | the wire log; the agents with their command lines (changed in the file) |
   | Discord | (added 2026-11-18, ADR 0024) the Rich Presence card, and a switch for each thing on it |
   | Keyboard | every command with its keys; `Change` records a press; `Reset` gives the default back |
   | Trust | whether the open folder is trusted; the trusted folders, each with `Stop trusting` |
   | About | the version; the three settings files with `Open`; the config and state folders |

   - **Search** at the top of the page column looks through every setting's name, text, key and page.
   - **What stays in the file** [choice]: a custom language server or agent (a table with a command line, arguments and an environment), the shell's arguments, and `[lsp.<name>]` keys other than `enabled`. The pages that list them offer the file.
   - **Programs are looked for on `PATH` only while the window is open.**

5. **Shortcuts from the window.**
   - `Change` on a command's row records the next press as its shortcut. A press needs Ctrl or Alt, or to be a function key: a letter alone would be taken from typing. Esc leaves the keys as they were.
   - It writes `keymap.toml` as a person would: the command's other entries go; `command = "-id"` takes its default keys away when it has any; then the new `[[bind]]`. Keys equal to the default write nothing. `Reset` takes the command's entries out.
   - A row whose keys another command also has says which.
   - **One press only** [choice]: a two-step chord, and a shortcut for one part of the window (`when`), are still written in the file. An entry with `when` for the same command is taken out by `Change` and `Reset`.

6. **Trust can be taken back.** `Stop trusting` removes a folder from the trust list (`trusted-folders.toml`). The folder stays among those already asked about, so opening it again doesn't ask.

7. **A font of the user's own** (2026-11-15, the owner's word to build the "not built"). `[editor] font` is the code's and the terminal's; `[window] font` is everything else's, with the family's bold face for semibold text when it has one. The uppercase micro labels keep Martian Mono and the wordmark Grenze Gotisch.
   - **A setting is a family installed on this system, or the path of a font file** (`.ttf`, `.otf`, `.ttc`; a path is anything with a slash or one of those endings). Empty is AtomaCode's own (Geist Mono, Geist). AtomaCode's own fonts stay behind the chosen one for the letters it lacks.
   - **The system's families are listed by `fontdb`** (in the build through `resvg`; its `fs` feature is no new crate), on a thread, when the Settings window opens or a family is named. Measured on the development machine: 67 families, 8 monospaced, in 0.35 s [V]. For each family the upright face nearest weight 400 is its regular face, and the upright face nearest 600, at 600 or over, its bold.
   - **A file is checked before egui gets it,** with `skrifa`, the parser egui itself uses: egui stops the program on a font it can't read. It must parse and map `a`, `Z` and `0`. At most 64 MB. One that fails is said once, in the status bar and Output, and AtomaCode's own font is used.
   - **The Appearance page** lists the system's fonts with a filter, monospaced ones first, each with `CODE` and `WINDOW` pills that put it to use or, when in use, take it out.
   - Fonts change at once (`theme::set_user_fonts`), and what keeps laid-out text lays out again (`theme::generation`).
   - **Amended 2026-11-15 (user study, item B2): a font file must be on this computer, and is read on a thread.** A font path from a folder's own settings file made Windows contact another computer, and the window froze about 21 s while the file was read in a frame [measured by a tester]. Now a path is a full path on a local drive: a network path (`\\server\share\…`), a device path (`\\?\`, `\\.\`), a path on a mapped network drive or a relative path is refused with `{path} can't be used: …` before any file is touched. Every file, a path's or a family's, is read and checked on a thread (`fonts.rs`, `SystemFonts::resolve` answers `Waiting` until then), as the system's list already was. A folder's own font settings wait for trust (ADR 0007 decision 2, amended).

## Consequences

- AtomaCode now writes `settings.toml` and `keymap.toml` itself. A file the user keeps by hand is changed in place; its comments and order survive [V: tests], but the formatting of a line the window rewrites is `toml_edit`'s.
- The code's size became a value read at run time in the code view's inner loops. Measured, it costs nothing visible (STATUS, 2026-11-15).
- `Open settings` changed meaning: it was the file, it is the window. A `keymap.toml` that binds `open_settings` keeps working and now opens the window.
- Eight keys join the settings format. A file written for an older AtomaCode still loads; an older AtomaCode reports the new keys as unknown and skips that file.

## Not in this step

- (Built on 2026-11-15, decision 7.)
- Ligatures, whitespace marks, rulers: the code view has none of them. (Soft wrap and a minimap were built on 2026-11-15: ADR 0006, amended.)
- Settings per language or per file type.
- Writing the folder's settings file from the window, and a list of every key a folder overrides.
- A chord recorded from the window; a `when` chosen from the window.
- The window's size and page kept across restarts.

## Alternatives considered

- **A Settings tab in the editor,** as VS Code has. The editor's tabs are files (`Editors`); a tab that is no file would touch the session, hot exit, the tab strip and Save. The agent window already showed how a second window is drawn.
- **A file of the window's own,** layered between the defaults and the user's file. Two user-level files would leave "which one wins" for the user to learn.
- **Writing the file with `toml`,** from the parsed table. It drops every comment and reorders the file.
- **A hand-written key setter over lines.** See decision 2.
