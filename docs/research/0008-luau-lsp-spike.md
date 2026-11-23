# Research 0008: Spike S2, luau-lsp against a rustudio project

- Date: 2026-11-12
- Trigger: spike S2 of the AtomaCode v1 roadmap. It gates M6, the LSP client. It also settles open question 4 of research 0005 ("luau-lsp specifics are unknown").
- Scope: what AtomaCode's LSP client needs so that luau-lsp works on rustudio projects:
  - startup cost and memory;
  - position encoding and the diagnostics model;
  - sourcemap and `require` resolution;
  - Roblox type definitions;
  - settings, URIs, line endings, and a 100k-line file.
- Method:
  - luau-lsp 1.70.1 was downloaded (with the owner's approval) and driven over stdio by a throwaway Python client, outside the repo.
  - The client ran a small Rojo-format project whose `sourcemap.json` came from rustudio's own `--sourcemap` CLI.
  - Behaviour that needed explaining was checked against the luau-lsp source at tag `1.70.1`.
- Markers:
  - **[V]** verified: measured or observed in this spike, or read from the cited primary source;
  - **[U]** unverified: memory, inference or a secondary source;
  - **[H]** hypothesis or estimate.
- Status: research only. The recommendations in section 3 are proposals. Bundling and the definitions source are the owner's M6 decision (roadmap decision table).

---

## 1. Bottom line

1. **rustudio's sourcemap works with luau-lsp as it is** [V]. With the sourcemap from `rustudio --sourcemap`, all of these work across files:
   - `require(game.ReplicatedStorage.Shared.Util)` and the `GetService` form;
   - type errors from the required module;
   - completion of instance children (`Shared`, `Util`);
   - go-to-definition, rename, and workspace symbols.

   No sourcemap format change is needed.
2. **The sourcemap must exist and the client must report its changes** [V]:
   - Without one, every cross-script require is an error ("Unknown require").
   - rustudio writes `sourcemap.json` only when `rustudio.toml` turns it on, and it is off by default. Projects made by `--export-project` turn it on.
   - The server does not watch the disk. It reloads the sourcemap only when the client sends `workspace/didChangeWatchedFiles` for it.
3. **Definitions come only from the command line** [V]:
   - The server ships no Roblox definitions and downloads nothing.
   - `--definitions:@roblox=PATH` and `--docs=PATH` work.
   - The `types.definitionFiles` setting sent through `workspace/configuration` does not load anything in 1.70.1.
   - Without definitions, `game:` completes nothing.
4. **Position encoding: UTF-16 by default; UTF-8 if offered first; never UTF-32** [V]. The server honours only the first entry of `general.positionEncodings`. Both UTF-16 and UTF-8 positions were exact after astral-plane emoji, in diagnostics and in incremental edits.
5. **Diagnostics: push unless the client declares pull support** [V]:
   - If the client declares `textDocument.diagnostic`, the server stops pushing. It then sends neither a push nor a refresh after edits.
   - Push mode also re-pushes dependents and re-pushes after a sourcemap reload.
6. **Startup is dominated by the definitions file** [V, medians of 5 runs]:
   - `initialize` answers in 20 ms, or 179 ms with `--docs`.
   - First diagnostics arrive about 2.2 s after `didOpen`, while definitions load.
   - Working set is about 119 MB with definitions and docs, 99 MB with definitions only, and 14 MB with neither.
7. **There is no formatter** [V]. `textDocument/formatting` returns `-32601` "method not found / supported". StyLua stays the plan.
8. **Two client traps found** [V]:
   - The server rewrites every URI to the `file:///c%3A/...` form, so the client must compare URIs after normalising them.
   - The server does not count a lone CR as a line break. AtomaCode's rope (ropey with `cr_lines`) does.

## 2. Findings

### 2.1 Setup

- **luau-lsp** [V, GitHub releases API]:
  - 1.70.1, published 2026-09-27; MIT licence (GitHub repo API).
  - Asset `luau-lsp-win64.zip`: 5,358,589 bytes, SHA-256 `64225b9738102a30de6ee09fb28e5a3827edc402ecf2a6364af570312468159f`.
  - It contains one file, `luau-lsp.exe`: 17,826,816 bytes, SHA-256 `3c834f9402c82681ef2b8cc171c769f239eb094028bb31469296e1f0f4c489a6`.
  - The exe is not Authenticode-signed (`Get-AuthenticodeSignature`: NotSigned).
  - The other assets are `luau-lsp-linux-x86_64.zip` (4.5 MB), `luau-lsp-linux-arm64.zip`, `luau-lsp-macos.zip` (7.7 MB) and `Luau.rbxm`.
- **Definitions and docs** [V], fetched 2026-11-12 from the project's CDN, which its `editors/README.md` names:
  - `luau-lsp.pages.dev/type-definitions/globalTypes.None.d.luau`: 709,863 bytes, SHA-256 `2e0278c020fd77a75a489cbd88188cc0e762ce64849e2c7699fb8ecf89be2ef9`;
  - `.../globalTypes.PluginSecurity.d.luau`: 735,536 bytes;
  - `.../api-docs/en-us.json`: 7,419,985 bytes, SHA-256 `5c0735595dd4c8b2cb81c29c83f4fb6ec4e39974cf462dc63f312b144698858a`.

  These URLs are not versioned. The VS Code extension re-fetches them once a day [V, `editors/code/src/definitions.ts`], so the content drifts.
- **Project** (scratch folder, outside both repos):
  - `default.project.json` maps three folders:
    - `ReplicatedStorage.Shared` → `src/shared`;
    - `ServerScriptService.Server` → `src/server`;
    - `StarterPlayer.StarterPlayerScripts.Client` → `src/client`.
  - The scripts are `Util.luau`, `Main.server.luau` and `Hello.client.luau`, plus a `rustudio.toml` with `[sourcemap] enabled = true`.
  - The sourcemap came from `rustudio.exe --sourcemap FOLDER OUT`, using a `target/release/rustudio.exe` built from rustudio's source on 2026-11-09 [V, `src/main.rs` lines 389–423]. Its output is one line of Rojo-format JSON. Every script node has `filePaths`, and the DataModel root has `filePaths: ["default.project.json"]`.
  - `--include-non-scripts` gave identical output, because the project has no non-script instances.
- **Client:**
  - a throwaway Python 3.15.2 stdio JSON-RPC client, started with `CREATE_NO_WINDOW`;
  - memory from `K32GetProcessMemoryInfo`, sockets from `netstat -ano` filtered by PID;
  - each scenario starts a fresh server.
- **Machine:** AMD Ryzen 7 7735HS, Windows 10 IoT Enterprise LTSC 19044.
- **Command line** (stdio is the default): `luau-lsp lsp [--definitions:@roblox=PATH] [--docs=PATH]` [V, `luau-lsp lsp --help`]. The help also lists:
  - `--flag:KEY=VALUE`, `--no-flags-enabled`;
  - `--base-luaurc PATH`, `--settings PATH`;
  - `--stdio`, `--pipe PATH`;
  - `--enable-crash-reporting` (Sentry, off unless passed).

### 2.2 Startup and memory [V]

Five runs per row, medians. The client opens `Main.server.luau` right after `initialized`. Memory is read about 0.3 s after the first diagnostics.

| Server arguments | `initialize` answered (from spawn) | First diagnostics after `didOpen` | Working set | Peak working set | Private bytes |
|---|---|---|---|---|---|
| `--definitions` + `--docs` | 178.6 ms | 2,175 ms | 118.8 MB | 160.7 MB | 111.9 MB |
| `--definitions` only | 19.9 ms | 2,198 ms | 98.8 MB | 141.1 MB | 92.4 MB |
| neither | 19.9 ms | 14 ms | 13.6 MB | 13.6 MB | 5.2 MB |

- **Per-run spread:**
  - "first diagnostics" ranged 2,043–2,376 ms with docs, and 2,130–3,936 ms without (two runs were above 2.9 s);
  - `initialize` ranged 161–193 ms with docs, 18–37 ms without.
- **Docs cost about 160 ms, before the `initialize` response.** In runs without docs, the log line "No documentation file given" is printed before `initialize` returns, so the docs step comes first.
- **Definitions cost about 2.1 s, after `initialized`.** The log shows "Loading definitions file" at about 30 ms and the next step at about 2,100–2,300 ms.
- **A `didOpen` sent before the workspace is ready is not lost.** Its diagnostics arrive once the definitions have loaded.
- **Indexing** reports progress. The server sends a `window/workDoneProgress/create` request, then `$/progress` with token `luau/indexFiles`: "Luau: Indexing", then "Indexed 3 files". The client must answer the `create` request.
- **Shutdown:** `shutdown` answers in 0.2 ms; `exit` then ends the process with exit code 0.

### 2.3 Position encoding [V]

The test document is open in strict mode (`--!strict`). Its line 1 is `local s = "😀😀"; local oops: number = s`. The trailing `s` sits at UTF-8 column 43, UTF-16 column 39 and UTF-32 column 37.

| Client offers `general.positionEncodings` | Server's `positionEncoding` | TypeError range on line 1 |
|---|---|---|
| (absent) | `utf-16` | 18–40 |
| `["utf-16"]` | `utf-16` | 18–40 |
| `["utf-8"]` | `utf-8` | 22–44 |
| `["utf-32"]` | `utf-16` | 18–40 |
| `["utf-32", "utf-8", "utf-16"]` | `utf-16` | 18–40 |
| `["utf-8", "utf-16"]` | `utf-8` | 22–44 |
| `["utf-16", "utf-8"]` | `utf-16` | 18–40 |

- **Ranges are exact in both encodings.** The range covers `local oops: number = s`, and UTF-8 adds 2 bytes for each of the two emoji.
- **Edits are exact in both encodings.** The probe sent an incremental `didChange` that replaces the `s` with `1`, addressed in the negotiated encoding. `luau-lsp/debug/viewInternalSource` then returned exactly `local s = "😀😀"; local oops: number = 1`, and the TypeError was gone, in every row.
- **Rule from the source:** the server takes `encodings[0]` only if it is `utf-8` or `utf-16`, and otherwise keeps UTF-16. It logs "negotiated position encoding" [V, `src/LanguageServer.cpp` lines 737–745]. A list that offers UTF-8 after another entry still gets UTF-16.

### 2.4 Diagnostics model [V]

- **Capabilities:**
  - `diagnosticProvider = {identifier: "luau", interFileDependencies: true, workspaceDiagnostics: true}`;
  - `textDocumentSync = {openClose: true, change: 2 (Incremental), save: {includeText: false}}`.
- **Push vs. pull.** The server pushes `textDocument/publishDiagnostics` only when the client's capabilities lack `textDocument.diagnostic` [V, `src/operations/Diagnostics.cpp` lines 12–15; `src/LanguageServer.cpp` lines 837–841; `src/Workspace.cpp` lines 69–94].
- **Push mode, as observed:**
  - a publish after `didOpen`, and one after each `didChange` (0.7–1.2 ms after the change on the small file);
  - publishes for dependents (`Util.luau` got one when `Main` was opened);
  - a publish after a sourcemap reload;
  - an empty publish for the definitions file's own URI (`.../globalTypes.None.d.luau`, version null).
- **Pull mode, as observed:**
  - No push for the document. The only publish was the empty one for the definitions file.
  - After a `didChange`, no push and no `workspace/diagnostic/refresh` came within 5 s. The client must pull again itself.
  - `textDocument/diagnostic` returns `kind: "full"` with `resultId: null`. Sending `previousResultId` still returns `full`, so there are no "unchanged" reports.
  - `workspace/diagnostic` returns an empty `full` report per indexed file while the setting `diagnostics.workspace` is false (the default).
  - A pull before the workspace is ready fails with `ServerCancelled` and `retriggerRequest: true` [V, source, `Diagnostics.cpp` lines 30–34; not observed].
- **Default mode is nonstrict.** In nonstrict mode `local oops: number = s` (with `s` a string) is not reported; only call-argument mismatches were. Strict needs `--!strict` or a `.luaurc`.
- **Lint warnings come in the same list**, for example `LocalUnused` with code 7 and severity 2.

### 2.5 Sourcemap and `require` across files [V]

- **What resolved,** with rustudio's sourcemap in the workspace root:
  - `require(ReplicatedStorage.Shared.Util)`, where `ReplicatedStorage` came from `game:GetService(...)`;
  - `require(game.ReplicatedStorage.Shared.Util)`;
  - `Util2.add(1, "two")` gives "TypeError: Expected this to be 'number', but got 'string'" at 5:25–5:30.
- **Navigation across files:**
  - definition on `add` in `Main` → `Util.luau` 3:14–3:17, for both require forms;
  - definition on the `Util` segment of the require path → `Util.luau` 0:0.
- **Rename** of `add` to `sum` in `Util.luau` returned a `changes` map with 2 edits in `Main.server.luau` and 1 in `Util.luau`. It used `changes`, not `documentChanges`, because the probe did not advertise `workspaceEdit.documentChanges`.
- **Symbols:** `workspace/symbol` "add" gives `Util.add` in `Util.luau`; `documentSymbol` gives `Util` and `Util.add`.
- **No sourcemap** (`sourcemap.sourcemapFile = "missing.json"`):
  - `window/showMessage` Error: "Failed to load missing.json for workspace 'proj'. You can use the Studio Plugin for DataModel info instead".
  - `Main` gets "Unknown require: game/ReplicatedStorage/Shared/Util" for both forms, and "Key 'ReplicatedStorage' not found in external type 'DataModel'". Definition returns `[]`.
- **A sourcemap in a subfolder works.** With `sourcemapFile = "out/map.json"`, requires resolved and the server registered the watcher `**/out/map.json`. This matches rustudio's `[sourcemap] path` option.
- **Reload needs the client:**
  - The probe added `Extra.luau` and a script that requires it, then re-ran `rustudio --sourcemap`.
  - After 3 s the server still reported "Unknown require: game/ReplicatedStorage/Shared/Extra".
  - After the client sent `workspace/didChangeWatchedFiles` with the sourcemap URI (type 2, Changed), the server logged "Registering sourcemap changed", the error went away and it pushed fresh diagnostics.
- **Watcher registration** [V, observed; source `src/platform/roblox/RobloxLanguageServer.cpp` lines 9–62]:
  1. Right after `initialized`: `**/.luaurc`, `**/.robloxrc`, `**/.config.luau` and `**/*.{lua,luau}`, all with kind 7 (Create, Change and Delete).
  2. After the definitions load: `client/unregisterCapability` for the id `sourcemapWatching`, which was never registered, then `client/registerCapability` for it with `**/sourcemap.json` (or the configured file name). The client must accept unregistering an unknown id.
  3. Without `didChangeWatchedFiles.dynamicRegistration`, the server logs a warning and never updates on sourcemap changes [V, source].
- **`sourcemap.autogenerate` is not a server feature.** It appears in the server's settings struct but nowhere else in the source read for this spike. The binary contains no `rojo sourcemap` command string; "rojo" occurs only inside the key name `rojoProjectFile` [V, binary string search]. In VS Code the extension runs the generator. No other code path that spawns a generator is known [U].

### 2.6 Roblox type definitions and docs [V]

- **The server ships and fetches nothing:**
  - The exe contains no `pages.dev` or `githubusercontent` URL and no `declare class` text [V, binary string search].
  - The README line "latest Roblox type definitions … are preloaded out of the box" describes the VS Code extension, which downloads them and passes them to the server [V, `editors/code/src/definitions.ts`].
- **Only the CLI loads definitions.** The server loads the files from its `client->definitionsFiles` map, which the `--definitions` arguments fill [V, `src/Workspace.cpp` lines 574–591].
  - With `types.definitionFiles: {"@roblox": PATH}` sent through `workspace/configuration` and no CLI flag, the server logged "No definitions file provided by client", and `game:` completion returned 0 items.
  - The `types.definitionFiles` setting is used only to recognise definition files (`isDefinitionFile`).
- **Without definitions** (`platform.type` = roblox, the default):
  - `game:` gives 0 completions, and there is no hover documentation;
  - requires through `game.ReplicatedStorage...` still resolve, and the type error from `Util` still appears.
- **With `globalTypes.None.d.luau` and `en-us.json`:**
  - `game:` gives 51 items, including `GetService` and `FindFirstChild`;
  - `workspace.` gives 144 items, including `CurrentCamera`;
  - hover on `GetService` shows the signature, the doc text, a "Learn More" link and the example code.
- **Security levels.** The None file is the game-script API. PluginSecurity, LocalUserSecurity and RobloxScriptSecurity files exist for higher levels [V, editors README].
- **Format.** The definitions syntax "is unstable and undocumented", in the project's own words [V, editors README].

### 2.7 Settings read through `workspace/configuration` [V]

- **When the server asks:**
  - once, right after `initialized`, with the items `[{section: "luau-lsp"}, {scopeUri: <workspace root>, section: "luau-lsp"}]`;
  - again after `workspace/didChangeConfiguration`, for which the server registers dynamically [V, observed; `src/Client.cpp` lines 172–180; `src/LanguageServer.cpp` lines 779–800].
- **What the client returns:** the object that VS Code users write under `luau-lsp.*`. The full key set and its defaults are in `src/include/LSP/ClientConfiguration.hpp`. The top-level keys are:
  - `platform`, `sourcemap`, `diagnostics`, `types`;
  - `inlayHints`, `hover`, `completion`, `signatureHelp`;
  - `require`, `index`, `fflags`, `bytecode`, `format`, `plugins`;
  - `ignoreGlobs`, `autocompleteEnd`.
- **The keys that matter for rustudio** (the defaults are already right):
  - `platform.type`: `"roblox"`;
  - `sourcemap.enabled`: `true`;
  - `sourcemap.sourcemapFile`: `"sourcemap.json"`, relative to the workspace root;
  - `diagnostics.strictDatamodelTypes`: `false`, so instance types are `any` in diagnostics while completion and hover still use them;
  - `index.maxFiles`: 10000;
  - `fflags.sync`: `false`, so there is no network fetch of Roblox flags.
- **Initialization options:** in `onInitialize` the server reads only `fflags` from them [V, `src/LanguageServer.cpp` lines 690–714].

### 2.8 Completion, hover and other features [V]

- **Completion latency** on the small project: 0.9–5 ms.
- **Instance children complete from the sourcemap:**
  - `game.ReplicatedStorage.` includes `Shared` (57 items);
  - `game.ReplicatedStorage.Shared.` puts `Util` first (59 items);
  - `Util.` gives exactly `add` and `greeting`.
- **Completion items need client support:**
  - They are snippets (`insertTextFormat: 2`, for example `GetService(${1:className})$0`).
  - They carry `labelDetails`, Markdown `documentation` and `command: editor.action.triggerParameterHints`, which is a VS Code command id.
  - `resolveProvider` is false, so documentation comes inline.
- **Trigger characters:**
  - completion: `.` `:` `'` `"` `/` and newline (used for `end` completion);
  - signature help: `(` and `,`.
- **Hover** is Markdown with a ` ```luau ` code fence, for example `function Util.add(a: number, b: number): number`.
- **Other capabilities:**
  - definition, typeDefinition, references, documentSymbol, workspaceSymbol, rename, foldingRange, inlayHint, colorProvider, callHierarchy;
  - codeAction with resolve (quickfix, refactor.extract, refactor.inline, source, source.organizeImports);
  - documentLink;
  - semanticTokens `full` only, with no `delta` and no `range`;
  - onTypeFormatting on `{`.
- **No formatting.** `textDocument/formatting` returns error `-32601`.
- **Custom messages a client may meet** [V, editors README; not observed in this spike]:
  - the notification `$/command` with `cursorMove`, used by `end` autocompletion (`completion.autocompleteEnd`, off by default);
  - the command `luau-lsp.rename` after extract refactors.

### 2.9 URIs on Windows [V]

- **The server rewrites URIs.** It answers in VS Code's form whatever the client sent:
  - the client sent `file:///C:/Users/...`, which is Python's `Path.as_uri()`;
  - definitions, diagnostics and workspace reports came back as `file:///c%3A/Users/...`, with a lower-case drive and an encoded colon.
- **Both input forms work.** A `didOpen` with either form gave the same diagnostics and the same cross-file definition.
- **Spaces and non-ASCII work.** A project at `...\proj é x` worked end to end, and the server returned `proj%20%C3%A9%20x`.
- **Consequence:** URIs must be compared after percent-decoding and folding the drive letter's case, never as raw strings. This spike's first run missed every push because it compared raw strings.

### 2.10 Line endings [V]

The probe asked which line the server reports for an error on the third line:

| Document | Reported line |
|---|---|
| LF | 2 |
| CRLF | 2; columns exclude the CR |
| U+2028 inside a comment on line 1 | 2: U+2028 is not a break |
| U+0085 inside a comment on line 1 | 2: U+0085 is not a break |
| Lone CR (`\r` only) | 0, with columns counted across the CRs |

- **What AtomaCode counts:** its rope is `ropey` 1.6.1 with `default-features = false, features = ["cr_lines", "simd"]` [V, `ide/atomacode/Cargo.toml`]. It counts LF, CRLF and lone CR as breaks, and not U+2028 or U+0085.
- **It agrees with luau-lsp in every case except a lone CR.**
- **The spec disagrees with the server.** LSP 3.17 counts a lone CR as a line break [V, research 0005 Part A §2], so luau-lsp departs from the spec here.

### 2.11 A 100k-line module [V]

The probe generated one module of 100,002 lines (2,202,802 bytes): 25,000 four-line functions assigned into a table. It was the only extra file in the project. Results:

- **Open:** first diagnostics 3,337 ms after `didOpen`, including about 2.1 s of definitions loading.
- **Typing:** one-space `didChange` in the middle → pushed diagnostics: 1,156 / 1,157 / 1,188 / 1,114 / 1,215 ms. Each edit rechecks the whole module.
- **Requests:** completion at the end of the file took 1,037 ms; hover in the middle took 10.6 ms.
- **Memory:**
  - 194 MB working set after opening, with a 457 MB peak during the first check;
  - 460 MB working set after the edits, with a 496 MB peak.

### 2.12 Network and processes [V, snapshots]

- **No sockets** were open in `netstat -ano` at the end of the full scenario or of the no-definitions scenario. This is a snapshot, not a capture.
- **No network by default** [V, source]:
  - crash reporting is off unless `--enable-crash-reporting` is passed;
  - `fflags.sync` defaults to false.
- **Child processes** were not checked [U].

## 3. Recommendations for M6

These are proposals [H unless marked]. Bundling versus detection is the owner's decision.

1. **Bundle a pinned luau-lsp and pinned definitions; let a setting override the path.**
   - Ship luau-lsp 1.70.1 per platform in the installers, with the SHA-256 checked at build time.
   - Ship `globalTypes.None.d.luau` and `en-us.json` next to it, copied once and versioned with AtomaCode rather than fetched at runtime.
   - Keep an `[lsp.luau] path` setting for a user's own build (M3 reserved the `lsp` section).
   - Reasons:
     - This spike verified behaviour that is specific to the version: the first-entry encoding rule and definitions from the CLI only.
     - The upstream definition URLs drift daily [V].
     - M6 CI already needs a pinned server.
     - It avoids network access at runtime.
     - The cost is about 5.4 MB of zip per platform, plus about 8 MB of definitions and docs before compression [V for the sizes].
   - Licences: luau-lsp is MIT [V], so its notice goes into the M13 third-party list. The redistribution terms of the definitions and docs files (generated from Roblox API data) are [U] and must be checked before shipping.
   - The bundled exe is unsigned [V]. Whether that matters inside a signed installer, and for macOS notarization, belongs to M13 [U].
2. **Start the server as `luau-lsp lsp --definitions:@roblox=<bundled None.d.luau> --docs=<bundled en-us.json>`,** through `proc.rs` with `CREATE_NO_WINDOW`. Do not rely on `types.definitionFiles`: it loads nothing in 1.70.1 [V]. Keep `--docs`: it costs about 160 ms and 20 MB [V] and gives hover and completion documentation.
3. **Client capabilities to advertise:**
   - `general.positionEncodings: ["utf-16"]`. That gives one code path through `Document::position_utf16`, which every server must support. UTF-8 also works with luau-lsp [V] but would be a second path for no measured gain. Never list `utf-32` first: it silently falls back [V].
   - `workspace.configuration: true`.
   - `workspace.didChangeWatchedFiles.dynamicRegistration: true`. Without it, sourcemap updates stop [V].
   - `workspace.didChangeConfiguration.dynamicRegistration: true`.
   - `window.workDoneProgress: true`, which feeds the status-bar progress.
   - `textDocument.publishDiagnostics` with `versionSupport`.
   - Do **not** declare `textDocument.diagnostic`. Push mode covers dependents and sourcemap reloads. Pull mode would make AtomaCode re-pull after every edit, because the server sends no refresh [V]. This matches the P0 plan (`publishDiagnostics`).
   - Snippets: advertise `snippetSupport` only once AtomaCode can expand `${1:name}$0`. What the server sends without it is [U]; test it in M6.
4. **Answer `workspace/configuration`** for the section `luau-lsp`:
   - return the user's `[lsp.luau]` settings object (empty by default);
   - set `sourcemap.sourcemapFile` from `rustudio.toml`'s `[sourcemap] path` when it is not the default: the path from `rustudio::sourcemap_path`, made relative to the workspace root;
   - answer `null` for other sections;
   - the defaults already give `platform.type = "roblox"` and `sourcemap.enabled = true` [V].
5. **Watched files.** Match the registered globs against AtomaCode's existing `notify` events and send `workspace/didChangeWatchedFiles`. Above all, send it for the sourcemap: the server never re-reads it otherwise [V]. `InstanceTree::on_changed` already sees that event, so one listener can feed both. Also send it for `.luau`/`.lua` files changed on disk outside open buffers, such as writes from rustudio's sync.
6. **URIs.** Parse incoming URIs to paths: percent-decode and fold the drive letter's case. Then key documents by path, never by URI string [V, section 2.9].
7. **Diagnostics hygiene:**
   - Drop publishes for URIs outside the workspace, such as the definitions file [V].
   - Never wait for the server on the UI thread, and debounce `didChange` batching. A 100k-line module takes about 1.2 s per recheck and about 460 MB [V].
   - Choose the planned "LSP off above N lines" limit from M6's own benchmark. This spike measured only 100k lines [V] and nothing in between.
8. **Lone CR.** Add a case to the M6 property test. Either turn LSP off for files that contain a lone CR, or translate lines for them, because AtomaCode and luau-lsp count lines differently there [V]. Such files are rare [H].
9. **Things AtomaCode must accept from the server:**
   - `window/workDoneProgress/create` (answer `null`), then `$/progress`;
   - `client/unregisterCapability` for an id that was never registered;
   - completion items whose `command` is `editor.action.triggerParameterHints`: map it to AtomaCode's signature help, or ignore it;
   - `window/showMessage` errors, routed to Output. The missing-sourcemap message mentions the Studio Plugin, so AtomaCode should show its own "No sourcemap" guidance next to it.
10. **Formatting.** No formatting request goes to luau-lsp [V]. StyLua stays the formatter (roadmap M6).
11. **M6 CI fixture.** The three CI checks in the roadmap (a diagnostic, completion after `game:`, a cross-file definition) all passed here with this layout and these arguments [V]. The scratch project's layout (three mapped folders and a rustudio-generated sourcemap) can serve as the fixture.

### What rustudio would need to change

1. **The sourcemap format: nothing** [V, section 2.5].
2. **Write the sourcemap by default.** Today `ProjectConfig::default()` has `sourcemap: false` [V, rustudio's `src/project_config.rs` line 119]. A project folder without `rustudio.toml` therefore gets no `sourcemap.json`, and luau-lsp reports every cross-script require as unknown [V]. `--export-project` already writes `enabled = true` [V, `src/project_export.rs` lines 428–434].
   - Proposal: rustudio turns the sourcemap on by default.
   - Interim fallback: AtomaCode runs `rustudio --sourcemap FOLDER OUT` when the file is missing and rustudio is installed [H]; that CLI exists [V].
3. **Optional, later: instances that are not in files.** rustudio's sourcemap never lists place-file instances, even with `include_non_scripts` [V, comment in `src/project_sourcemap.rs`]. luau-lsp therefore cannot complete, say, `workspace.Baseplate`. Diagnostics stay quiet, because instance types are `any` by default [V].
   - luau-lsp accepts a full DataModel tree through the `$/plugin/full` notification, the companion-plugin protocol in its `editors/README.md` [V for the docs; not tested].
   - rustudio could send its live tree over the AtomaCode link, and AtomaCode would forward it [H]. This is post-v1.
4. **Optional, later: rustudio's own definitions.** rustudio implements a subset of the Roblox API (`--api-coverage` against `api-dump.json`). Roblox's definitions will offer APIs that rustudio lacks [H]. A generated `globalTypes` for rustudio is possible, but the format is unstable upstream [V], so this is not for v1.

## 4. Not verified

- **Other platforms:** the macOS and Linux builds were not run [U].
- **Server options not tried:**
  - `snippetSupport: false`;
  - the new type solver (`fflags.enableNewSolver`);
  - `diagnostics.workspace = true`;
  - `--settings PATH`;
  - `$/plugin/full`.
- **Not exercised:** non-script instances in rustudio's sourcemap (`include_non_scripts = true` with real `.model.json` or `.rbxm` files).
- **Sizes not covered:** projects with many files, where indexing time and memory grow with file count (`index.maxFiles` 10000). Only one 100k-line module was measured.
- **Not tested:** crash and restart behaviour, and long-session memory growth.
- **Network:** only end-of-run `netstat` snapshots were taken, not a capture. Child processes were not listed.
- **The settings struct was read only at tag 1.70.1.** Keys may move in later releases, which is one more reason to pin.

## Sources

- **luau-lsp at tag `1.70.1`,** read from `raw.githubusercontent.com/JohnnyMorganz/luau-lsp/1.70.1/...` on 2026-11-12:
  - `README.md`;
  - `editors/README.md`: the CLI, definitions URLs, `$/command`, `luau-lsp.rename`, the companion-plugin protocol;
  - `editors/code/src/definitions.ts`: the daily re-fetch;
  - `src/LanguageServer.cpp`: capabilities at lines 90–161, encoding at 737–745, configuration and watchers at 779–820, push on open at 837–841;
  - `src/Workspace.cpp`: push on change at 69–94, definitions loading at 574–591;
  - `src/operations/Diagnostics.cpp`: lines 12–34;
  - `src/Client.cpp`: lines 172–223;
  - `src/include/LSP/ClientConfiguration.hpp`;
  - `src/platform/roblox/RobloxLanguageServer.cpp`: lines 9–62;
  - `src/platform/roblox/RobloxSourcemap.cpp`: lines 442–477.
- **GitHub REST API:** `repos/JohnnyMorganz/luau-lsp/releases/latest` and `repos/JohnnyMorganz/luau-lsp` (licence).
- **rustudio's source (read-only):**
  - `src/project_sourcemap.rs`;
  - `src/project_config.rs`;
  - `src/project_export.rs` lines 428–434;
  - `src/main.rs` lines 389–423;
  - the built `target/release/rustudio.exe`.
- **AtomaCode:**
  - `ide/atomacode/Cargo.toml` (ropey features);
  - `ide/atomacode/src/buffer.rs` (`Document::position_utf16`, line 553);
  - `ide/atomacode/src/rustudio.rs` (`sourcemap_path`, `InstanceTree::on_changed`).
- **Measurements:** this spike's throwaway stdio client, run on 2026-11-12. All numbers above come from its runs.
