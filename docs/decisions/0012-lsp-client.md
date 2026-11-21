# ADR 0012: LSP client

- Status: **accepted** 2026-11-13. The owner chose every recommendation in "Decisions for the owner":
  - luau-lsp 1.70.1 bundled in the installers;
  - the Roblox definitions downloaded on request;
  - the generic client in M6;
  - the crates and the defaults as proposed.
- Date: 2026-11-13
- Decided by: project owner
- Context:
  - Roadmap M6 adds language intelligence through the Language Server Protocol (LSP), with luau-lsp first.
  - Spike S2 (research 0008) drove luau-lsp 1.70.1 against a rustudio project and settled most of the open questions:
    - rustudio's sourcemap works as it is;
    - definitions come only from the command line;
    - UTF-16 positions are exact;
    - push diagnostics;
    - the server rewrites URIs.
  - ADR 0009 fixes the process model: `proc.rs` starts every child, and `rpc.rs` carries `Content-Length` framing on reader and writer threads.
  - The owner asked on 2026-11-13 for support for more languages. The roadmap had a settings-level language registry in M12.
- Markers: [V] verified (run, or read from source); [U] unverified; [H] hypothesis.

## Decision (proposed)

1. **One generic LSP client; luau-lsp is its first preset.**
   - A language server is configured in `[lsp.<name>]`:
     - `command` and `args`;
     - `extensions`, the file extensions it serves;
     - `settings`, the object returned through `workspace/configuration`;
     - `settings_section`, the section name it is returned for;
     - `initialization_options`, a table sent as `initialize`'s `initializationOptions` (added 2026-11-21, user study item lang-05; ADR 0021 decision 3, amended 2026-11-21).
   - The built-in `luau` entry serves `.luau` and `.lua`. Any other language works the same way from settings, behind the trust gate of ADR 0007.
   - This moves the "language registry in settings" from M12 into M6. M12 keeps semantic-token highlighting for other languages.
   - **Syntax highlighting stays Luau-only in v1:** the lexer is AtomaCode's own (ADR 0006).

2. **The protocol layer:** `rpc.rs` framing plus a JSON-RPC envelope in `lsp.rs`, all on the UI thread, as ADR 0009 planned.
   - The UI drains incoming messages once per frame and never waits for the server.
   - **Requests:** each carries an id and a kind; responses are matched back by id.
   - **Requests from the server** are answered in the same frame, all small:
     - `workspace/configuration`;
     - `client/registerCapability` and `client/unregisterCapability` (an unknown id is accepted [V, S2]);
     - `window/workDoneProgress/create`;
     - `window/showMessageRequest`, answered `null`.
   - **Types:** `lsp-types` 0.97.0, pinned. It brings one crate the build doesn't have: `fluent-uri`. `bitflags` 1 and `serde_repr` are already built [V, `cargo tree`].
   - **URIs** are converted by AtomaCode's own code, both ways. Documents are keyed by path, never by URI string: luau-lsp answers `file:///c%3A/...` whatever it was sent [V, S2 §2.9].

3. **One server per language per folder,** started when the first file it serves is opened, and stopped when the folder closes or AtomaCode quits (ADR 0009 order).
   - **A crash** restarts the server, at most 3 times in 60 s. After that it stays off, with an Output row and the status `{name} language server stopped. See Output › {name}.`
   - **Its stderr and `window/logMessage`** go to an Output channel named after it. `window/showMessage` errors also show in the status bar.

4. **Document sync, incremental, in UTF-16.**
   - **Capabilities:** the client offers `general.positionEncodings: ["utf-16"]` only [V, S2 §2.3]. `textDocumentSync` must be incremental or full; for full, the whole text is sent.
   - **Every open buffer of a served language** gets `didOpen`, then `didChange`, then `didClose` when its tab closes.
   - **Changes come from the edit journal** (`Document::changes_since`):
     - Each document keeps a shadow `Rope` of the text the server knows. Cloning a rope is cheap, because it shares structure.
     - For each change, its edits are addressed against the shadow (line and UTF-16 column) and then applied to it. So every `contentChanges` entry is in the coordinates the server expects, in order.
     - When the journal can't answer (`None`: the reader fell behind), one full-text change resyncs.
   - **Batching:** changes go out at most every 100 ms while typing, and always right before any request about that document (completion, hover, definition, and so on).
   - **`didSave`** goes out after a save.
   - **The property test** (roadmap M6) applies random edits. It checks that replaying the sent `contentChanges` on a plain string, with LSP's rules, gives exactly the buffer's text: CRLF, astral characters and empty lines included.

5. **Files a server doesn't get.**
   - **Over the size limit:** files over `lsp.max_lines` (default 100,000, the size S2 measured) open with no server. The status says `{file} is over {n} lines: language features are off for it.`
     - The default is a proposal, to be checked against M6's own benchmark at 100k lines.
   - **A lone CR:** files with a lone CR line break get no server either. luau-lsp counts lines differently there [V, S2 §2.10].

6. **Diagnostics: push mode.**
   - The client does not declare `textDocument.diagnostic`: pull mode would need a re-pull after every edit [V, S2 §2.4].
   - **Kept** per path, replaced on each publish, and dropped for paths outside the folder (such as the definitions file [V]).
   - **Shown:**
     - a squiggle under each range in the code view, through a new decorations seam in `code_view.rs` that M9 (git gutter) and M12 (breakpoints) reuse;
     - the **Problems** tab in the bottom panel (ADR 0008 decision 3, Ctrl+Shift+M), grouped by file with counts;
     - error and warning counts in its tab label.
   - **F8 and Shift+F8** step through the shown bottom tab: Problems when it is selected, Output otherwise.

7. **Language features (P1)**, each from its server capability. Each is off when the server lacks it.
   - **Completion:**
     - Triggered by the server's trigger characters, by typing a word character, and by Ctrl+Space.
     - Shown in AtomaCode's own popup, filtered as you type.
     - Enter or Tab accepts.
     - **Snippets:** `${1:name}` becomes its placeholder text, and the caret goes to `$0`, or to the end. Tab does not move between tab stops in v1.
       - **Amended 2026-11-15** (roadmap M16a; the owner chose to fix the gaps before v1): Tab does move between the stops. The first stop is selected when the snippet lands. Tab selects the next and Shift+Tab the one before; the last is `$0`, or the end. A number used more than once is one stop with a caret at each place. Esc, or a caret moved out of the snippet, ends it. A choice still takes its first option, and variables are still not filled in. Design spec §4.28.
     - The item command `editor.action.triggerParameterHints` opens signature help; other item commands are ignored [V, S2 §2.8].
     - **Amended 2026-11-19** (user study item edit-05; a tester got no completion at all in Python without pyright): completion is no longer only from a server. A file with no running server that completes gets AtomaCode's own word completion in the same popup: the words of the file near the caret, then of the other open files of its language, then the language's keywords from `keywords.rs`, then the extension snippets, from the third letter of a word or on Ctrl+Space. It is never mixed with a server's answer; a server that starts replaces it. `[editor] word_completion = false` turns it off. Bounded so that no keystroke reads the whole file: the words are read only when the list opens, at most 20,000 lines around the caret and 5,000 words. Design spec §4.28.
       - **Amended 2026-11-19** (review of edit-05): the list also offers a short list of each language's common built-in names (`keywords::builtins_of_file`, apart from the keyword notes), so `pri` in a new Python file offers `print`. A word equal to the typed text is no longer dropped: it is the first row, Enter on it starts a new line, and a list that opens by itself needs a row that offers more than the typed text, so a whole word typed and then Enter never becomes another word. The caret's file is also bounded to 1 MB of text read.
   - **Hover:** after the mouse rests 500 ms, or Ctrl+K Ctrl+I. Markdown through `markdown.rs`.
   - **Signature help:** on the server's trigger characters, `(` and `,` for luau-lsp.
   - **Go to definition:** F12 and Ctrl+Click; with several results, a list in the palette.
   - **References:** Shift+F12, shown in the Search view's result tree.
   - **Symbols:** Ctrl+Shift+O for the document and Ctrl+T for the workspace, both as palette modes.
   - **Rename:** F2, with an inline field.
   - **Code actions:** Ctrl+. as a menu at the caret.
   - **Rename and code-action edits** apply as Replace all does (§4.23): open buffers get one undo step each, and other files are written with the crash-safe save, after a confirmation that lists the files.
   - **`workspace/executeCommand`** is sent only for commands the server itself offered in a code action.

8. **luau-lsp specifics** (research 0008 §3):
   - **Started as** `luau-lsp lsp --definitions:@roblox=<None.d.luau> --docs=<en-us.json>` when those files exist (decision 9). `types.definitionFiles` loads nothing [V].
   - **`workspace/configuration`** for `luau-lsp`:
     - returns `[lsp.luau.settings]`;
     - plus `sourcemap.sourcemapFile` from `rustudio.toml` when that isn't the default.
   - **Watched files:** registered globs are matched against the existing `notify` events with `globset`, and sent as `workspace/didChangeWatchedFiles`. Above all, this covers `sourcemap.json`, which the server never re-reads otherwise [V].
   - **Progress:** `$/progress` (for example `Luau: Indexing`) shows as a status-bar chip.
   - **No sourcemap:** the missing-sourcemap error gets AtomaCode's own line in Output: `No sourcemap.json: requires between scripts can't be resolved. Turn on [sourcemap] in rustudio.toml.`
     - **Amended 2026-11-16** (user study item lang-09): only in a rustudio or Rojo folder (`rustudio.toml` or a `*.project.json` at its root), and the line names both fixes: `... rustudio writes sourcemap.json when [sourcemap] is on in rustudio.toml; with Rojo, run rojo sourcemap -o sourcemap.json.` In any other folder luau-lsp's message is an Info row only, with no status: a folder of plain Luau files has no sourcemap to make, and the red status there told users something was broken.
       - **Corrected 2026-11-16** (review of the amendment): the sourcemap file itself at the root (`sourcemap.json`, or rustudio's configured path) also makes a Roblox project, so a folder whose sourcemap Rojo made from a project file in a subfolder, or another tool made, keeps luau-lsp's error when it can't read the file. The `No sourcemap.json` row is not added when the file exists.

9. **Where luau-lsp and the Roblox definitions come from** (owner, 2026-11-13).
   - **luau-lsp 1.70.1 is bundled** in each installer, next to the `atomacode` executable. The build scripts download it from the GitHub release and check its SHA-256 before packaging.
     - AtomaCode looks for it next to its own executable first, then on `PATH`.
     - `[lsp.luau] command` overrides both.
     - Its MIT notice joins the M13 third-party list.
   - **The definitions and docs are downloaded on request.** The palette command `Download Roblox type definitions` fetches `globalTypes.None.d.luau` and `en-us.json` from luau-lsp's CDN into `definitions/` in the state folder.
     - It uses the system's `curl` through `proc.rs`. `curl` ships with Windows 10 1803+, macOS and most Linux, so no HTTP crate is added.
     - Nothing is fetched without that command.
     - `[lsp.luau] definitions` and `docs` can point at other files.
     - The server restarts to pick them up.
     - **Amended 2026-11-16** (user study item lang-09; testers did not find the command, and the user guide said the download was automatic): the download is still never started without a click, but it is offered where it is needed. For a file the built-in Luau serves while the definitions file is missing and none is set by hand, the status bar shows `Roblox types missing · Download`; a click runs the same download. A failed download keeps the chip in error colours with curl's message until it is retried; nothing retries by itself. Its right-click menu's `Not a Roblox project` hides it for the folder, kept in the folder's session. Output › Luau gets an Info row about it once per folder. Downloading without asking stays the owner's call.
       - **Corrected 2026-11-16** (review of the amendment): "missing" means either downloaded file, the definitions or the docs (`en-us.json`, unless `[lsp.luau] docs` or `--docs` is set). A download that saved the definitions and then failed on the 7.4 MB docs file used to drop the offer for good at the next start, leaving hover without documentation. The palette command also clears `Not a Roblox project` for the folder, so the chip can come back.

10. **Formatting: StyLua, as an external program.**
    - luau-lsp has no formatter [V].
    - `stylua` is found on `PATH` (proc.rs), not bundled. `[format] stylua` can point at another path.
    - **Format document** (Shift+Alt+F) sends the buffer to `stylua -` on stdin, from the file's folder so its `stylua.toml` applies. The output goes in through `diff::change_set` as one undo step.
    - **`[format] on_save`** (off by default) formats before saving. (Since 2026-11-21 it also formats through the file's language server when no formatter is named for it: ADR 0021 decision 3, amended 2026-11-21.)
    - Without `stylua`, the command says `StyLua isn't installed. Install it, then try again.`

## Build order inside M6

- **M6a, the core:**
  - `lsp.rs` (process, envelope, sync, configuration, watched files, progress, restart) and settings;
  - `problems.rs` (the Problems tab and F8);
  - squiggles through the decorations seam;
  - the size limit.
- **M6b, features:** `completion.rs` (popup, snippets), hover, signature help, definition, references.
- **M6c, the rest and the gates:**
  - symbols, rename, code actions, StyLua;
  - the CI fixture with a pinned luau-lsp;
  - the 100k-line benchmark with LSP attached.

## Verification (roadmap M6 exit gate)

- **A fake language server** in the test process over OS pipes, built on the same `rpc.rs` framing as the real one. Scenarios:
  - initialize;
  - open, change and close;
  - full and incremental sync;
  - diagnostics for an open file and for a dependent;
  - configuration, register and unregister, progress;
  - a crash with its restart limit;
  - URIs with `%3A`, spaces and non-ASCII.
- **The property test** in decision 4.
- **CI with a pinned luau-lsp 1.70.1** (downloaded by its SHA-256) on the S2 fixture project: a diagnostic, completion after `game:` (needs the definitions), and a cross-file definition.
- **A benchmark:** 100,000 lines with the server attached, keystroke median under 8 ms on the UI side. luau-lsp's own 1.2 s recheck runs off the UI thread [V, S2 §2.11].

## Consequences

- One crate is new to the build (`fluent-uri`, through `lsp-types`). `globset` becomes direct; it is already built through `ignore` [V].
- Any language with an LSP server gets diagnostics, completion, hover and navigation from settings. Highlighting does not.
- The installers change only if the owner picks bundling (decision 9).

## Crates

| Crate | Licence | Status | Why |
|---|---|---|---|
| `lsp-types` 0.97.0, pinned | MIT | New; brings `fluent-uri` 0.1 (new). `bitflags` 1.3 and `serde_repr` are already built [V] | Typed LSP messages and capabilities, roadmap M6 |
| `globset` 0.4.21 | MIT/Unlicense | Already built through `ignore` [V]; becomes direct | Matching the server's file-watcher globs |

## Alternatives considered

- **A hand-written subset of the LSP types** over `serde_json::Value`. It brings no new crates, but means about a thousand lines of message shapes to keep correct, for a protocol whose types already exist.
- **Pull diagnostics.** The server sends no refresh, so AtomaCode would re-pull after every edit [V, S2].
- **UTF-8 positions.** luau-lsp supports them [V], but every server must support UTF-16. One code path is enough.
- **A tokio-based client** (`tower-lsp`, `async-lsp`). ADR 0009 keeps runtimes out of the UI process.
- **Luau only in M6, with the registry in M12.** That is the roadmap order. It is simpler now, but other languages would wait until M12, and the client would gain its generic shape later anyway.
- **Bundling StyLua.** It is another per-platform binary in the installers, for a tool many Luau users already have.

## Decisions for the owner

1. **luau-lsp:** bundle the pinned 1.70.1 in the installers per platform, with its SHA-256 checked at build time and `[lsp.luau] command` to override it (recommended, as S2 recommended). Or detect it on `PATH`, as the agents are.
2. **The Roblox type definitions and docs** (`globalTypes.None.d.luau`, about 0.7 MB, and `en-us.json`, about 7.4 MB). Without them, `game:` completes nothing and hover has no documentation [V].
   - Their redistribution terms are unknown [U, S2], so bundling them needs that checked first.
   - **Recommendation:** a `Download Roblox type definitions` command that fetches them once from luau-lsp's CDN into the state folder, only when the user asks. Bundle them later if the terms allow it.
3. **The generic client in M6** (decision 1), which moves the language registry from M12.
4. **The crates:** `lsp-types` 0.97.0 and a direct `globset`.
5. **The defaults:** a 100,000-line limit (decision 5), format on save off, and StyLua detected rather than bundled (decision 10).
