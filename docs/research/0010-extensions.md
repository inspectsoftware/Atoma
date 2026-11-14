# Research 0010: Extensions for AtomaCode

- Date: 2026-11-14
- Trigger: the owner asked on 2026-11-14 for "extensions the same way VS Code does", giving support for other languages and other utilities. The roadmap had extensions out of v1 ("settings-level registration only").
- Scope: (1) what a VS Code extension is, and which parts work without running its code; (2) where extensions come from (Open VSX, the Microsoft Marketplace); (3) what it takes to run real VS Code extensions; (4) highlighting engines that can load grammars at run time; (5) how Zed and Helix do it; (6) options for AtomaCode.
- Method:
  - Two research subagents gathered the facts in this session from primary sources. One downloaded and unpacked a real `.vsix`, and measured the 40 most-downloaded Open VSX "Programming Languages" extensions. The other read crates.io, docs.rs and project sources, and counted lock-file packages in a scratch project outside this repository.
  - The claims were **not** re-fetched a second time. Most web pages came through a summarising fetch tool, so re-check exact identifiers before coding against them. Spike S4 (section 8) checks the engine claims by running them.
- Markers: **[V]** verified (read from the cited source this session). **[U]** unverified (memory, inference or a vendor's own claim). **[H]** hypothesis or estimate (nothing measured).
- Status: research and one spike. No code in the repository was changed. The owner decided the model, the registry, the first contribution points and the engine on 2026-11-14; ADR 0020 records the decisions.

Short names for sources: `DOCS/` is `https://raw.githubusercontent.com/microsoft/vscode-docs/main/`, `SRC/` is `https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/`, `OVSX/` is `https://open-vsx.org/api/`.

---

## 1. Bottom line

1. **A VS Code extension is a zip (`.vsix`) with a `package.json` manifest.** A large part of what makes a "language extension" is plain data: the language's file extensions, its TextMate grammar, its comment and bracket rules, snippets, themes and problem matchers [V, section 2]. AtomaCode can use those files as they are.
2. **Language servers are never data in VS Code.** There is no manifest entry for one. Every extension starts its server from JavaScript [V, section 2.4]. All 40 of the 40 most-downloaded language extensions on Open VSX carry JavaScript [V]. So a `.vsix` alone can give AtomaCode highlighting, but not completion or diagnostics.
3. **Running real VS Code extensions means embedding Node.js and re-implementing the `vscode` API.** VS Code's own implementation of that API is about 127,000 lines of TypeScript, behind an internal, unversioned protocol of 1,056 methods. Eclipse Theia's re-implementation is about 71,000 lines and still trails VS Code [V, section 4]. This is not a feature; it is a second product.
4. **Open VSX is the registry other editors use** (VSCodium, Cursor, Windsurf, Kiro and others) [V]. Its free tier is for individuals and open-source projects, limited to under 3 requests a second, and "not intended for commercial offerings" [V, section 3]. Microsoft's Marketplace forbids use outside Microsoft's products [V].
5. **No mature Rust crate tokenizes VS Code grammars line by line.** syntect is mature but loads only Sublime syntaxes. Three crates that read `.tmLanguage.json` and keep a per-line state exist, all first published in 2026 with almost no users. `giallo` is older but highlights whole documents only, under the EUPL [V, section 5]. **Spike S4 measured them (section 8): two of the young crates reproduce VS Code's tokens on 100% of 165,095 lines. The owner chose `irosashi` 0.3.1.**
6. **Proposed direction** (section 7): extensions are folders in VS Code's own package format. AtomaCode uses their data parts, and adds its own data-only entries for what VS Code does in JavaScript: language servers, formatters and tasks. Nothing from an extension runs inside AtomaCode's process.

---

## 2. What a VS Code extension is

### 2.1 The package

- [V] A `.vsix` is a zip that follows the Open Packaging Conventions. `[Content_Types].xml` lists its file types. https://learn.microsoft.com/en-us/visualstudio/extensibility/anatomy-of-a-vsix-package
- [V] VS Code reads the zip entry `extension/package.json` as the manifest. `SRC/platform/extensionManagement/node/extensionManagementUtil.ts`
- [V] `extension.vsixmanifest` is XML that repeats the identity (id, version, publisher), the engine and the target platform.
- [V] **Spike:** `vscode.lua` 1.95.3 from Open VSX is 7,691 bytes, and its SHA-256 matches the registry's `.sha256` file. It holds `extension.vsixmanifest`, `[Content_Types].xml` and `extension/{package.json, package.nls.json, language-configuration.json, README.md, LICENSE-vscode.txt, syntaxes/lua.tmLanguage.json}`. It has no `main` and no JavaScript. Its `contributes`:

  ```json
  "languages":[{"id":"lua","extensions":[".lua"],"aliases":["Lua","lua"],"configuration":"./language-configuration.json"}],
  "grammars":[{"language":"lua","scopeName":"source.lua","path":"./syntaxes/lua.tmLanguage.json","tokenTypes":{"comment.line.double-dash.doc.lua":"other"}}]
  ```

- [V] VS Code's built-in extensions are published on Open VSX in the `vscode` namespace (`vscode.lua` above): 93 of them on 2026-11-14, most of them language grammars, and 11 of them themes.

### 2.2 Contribution points that are data

Fields from `DOCS/api/references/contribution-points.md` and the schema sources under `SRC/workbench/` [V]. "Needs code" is the subagent's reading unless quoted.

| Point | Fields | Works without extension code |
|---|---|---|
| `languages` | `id, aliases, extensions, filenames, filenamePatterns, mimetypes, firstLine, configuration, icon` | Yes |
| `grammars` | `scopeName, path` (required), `language, embeddedLanguages, tokenTypes, injectTo, balancedBracketScopes, unbalancedBracketScopes` | Yes |
| `themes` | `id, label, uiTheme` (`vs`, `vs-dark`, `hc-black`, `hc-light`), `path` | Yes |
| `iconThemes` | `id, label, path` | Yes |
| `snippets` | `language, path`; file entries have `prefix, body, description` | Yes |
| `problemMatchers` | `name, owner, source, severity, fileLocation, pattern{regexp, file, line, column, severity, code, message, loop}, background` | Yes |
| `configurationDefaults` | setting to value, with `"[langId]"` keys | Yes |
| `keybindings` | `command, key, mac, linux, win, when` | Only for commands the editor already has |
| `semanticTokenScopes` | `language, scopes` | Only when a semantic-token provider runs |
| `taskDefinitions` | `type, required, properties` | No: the extension's code creates the task |
| `debuggers` | `type, label, program, args, runtime, configurationAttributes, …` | Partly: it names an adapter program, but its variables bind to commands |

### 2.3 `language-configuration.json`

- [V] `comments{lineComment, blockComment}`, `brackets`, `colorizedBracketPairs`, `autoClosingPairs` (with `notIn`), `autoCloseBefore`, `surroundingPairs`, `folding{offSide, markers{start, end}}`, `wordPattern`, `indentationRules{increaseIndentPattern, decreaseIndentPattern, indentNextLinePattern, unIndentedLinePattern}`, `onEnterRules`. `DOCS/api/language-extensions/language-configuration-guide.md`
- [V] Its patterns are JavaScript `RegExp`, not Oniguruma. `SRC/workbench/contrib/codeEditor/common/languageConfigurationExtensionPoint.ts`

### 2.4 Grammars, themes and language servers

- **Grammars.**
  - [V] "The file containing the grammar can be in JSON (filenames ending in .json) or in XML plist format (all other files)." YAML must be converted first. `DOCS/api/language-extensions/syntax-highlight-guide.md`
  - [V] Measured in the 40 most-downloaded Open VSX "Programming Languages" extensions: 17 ship grammars, 66 files in all; 63 are JSON and 3 are plist. `injectTo` appears 28 times and `embeddedLanguages` 24 times.
  - [V] "TextMate grammars rely on Oniguruma regular expressions". VS Code runs `vscode-textmate` with `vscode-oniguruma` (WebAssembly).
  - [V] `injectTo` names the scopes a grammar is injected into. `embeddedLanguages` maps a scope to a language id, so comments and brackets work inside the embedded language.
- **Colour themes.** [V] `colors` (colour id to hex); `tokenColors` (an array of `{name, scope, settings{foreground, fontStyle}}`, or a path to a `.tmTheme`); `semanticHighlighting`; `semanticTokenColors`; `include` (a parent theme, loaded first). The files allow comments and trailing commas. `SRC/workbench/services/themes/common/colorThemeSchema.ts`
- **Language servers.**
  - [V] The contribution-points reference has no entry for language servers. The official guide starts the server in `activate()` with `LanguageClient` from `vscode-languageclient/node`. `DOCS/api/language-extensions/language-server-extension-guide.md`
  - [V] Measured: all 40 of the sample declare `main`. None gives a language server without a JavaScript host.
  - [V] How five of them get their server:
    - rust-analyzer: platform builds of 16–19 MB with the server inside; `rust-analyzer.server.path` overrides it. https://rust-analyzer.github.io/book/vs_code.html
    - clangd: "You will be prompted to download it if it's not found on your PATH." https://github.com/clangd/vscode-clangd
    - Go: needs Go installed; "If `gopls` is missing, the extension will try to install it." https://github.com/golang/vscode-go
    - Java (Red Hat): platform builds of 131–138 MB with a JRE inside. https://github.com/redhat-developer/vscode-java
    - Lua (sumneko): platform builds only. [U] That the server is inside them.

---

## 3. Where extensions come from

### 3.1 Open VSX

- [V] **Endpoints** (https://open-vsx.org/v3/api-docs/registry):
  - `GET /api/-/search` with `query, category, targetPlatform, size, offset, sortOrder, sortBy`;
  - `GET /api/{namespace}/{extension}[/{targetPlatform}][/{version}]`;
  - `GET /api/{namespace}/{extension}/{version}/file/**`.
- [V] **A search answer**, `OVSX/-/search?query=toml&size=3`, trimmed:

  ```json
  {"extensions":[{"name":"even-better-toml","namespace":"tamasfe","version":"0.21.2","verified":true,"downloadCount":731018,
  "files":{"download":"https://open-vsx.org/api/tamasfe/even-better-toml/0.21.2/file/tamasfe.even-better-toml-0.21.2.vsix","sha256":"….sha256","signature":"….sigzip"}}],"offset":0,"totalSize":482}
  ```

- [V] **Metadata** (`OVSX/vscode/lua`) has `version`, `targetPlatform`, `license`, `verified`, `engines` and `files{download, manifest, license}`. Platform builds are under `downloads{"win32-x64": …}`. File URLs can redirect to `openvsx.eclipsecontent.org`, so `curl` needs `-L`.
- [V] **Rate limit:** "Standard Limit: < 3 requests per second (RPS) / <10,800 Requests Per Hour", for "extension searches, metadata retrievals, and downloads via IDEs or CLI tools". Over it, HTTP 429. https://github.com/EclipseFdn/open-vsx.org/wiki/Rate-limiting
- [V] **Free tier:** "For individual developers, open source projects, educational institutions and non-profit organisations"; "Not intended for commercial offerings". The paid tier is €100,000 a year. https://managed.open-vsx.org/pricing/
- [U] No sentence was found that explicitly permits or forbids a third-party editor, or that defines "commercial offering".
- [V] **Who uses it:** "Amazon's Kiro, Google's Antigravity, Cursor, IBM's Bob, VSCodium, Windsurf, Ona (formerly Gitpod), and others."
- [V] **Licences:** every extension must have one, not necessarily open source. https://www.eclipse.org/legal/open-vsx-registry-faq/
- [V] **Safety:** a namespace is unverified until its owner claims it. Publishing runs checks (name squatting, a blocklist, secrets) and threat scanners (Yara, ClamAV). https://github.com/EclipseFdn/open-vsx.org/wiki/Extension-Scans

### 3.2 The Microsoft Marketplace

- [V] "Marketplace Offerings are intended for use only with In-Scope Products and Services and you may not install, reverse-engineer, import or use Marketplace Offerings in products and services except for the In-Scope Products and Services." The in-scope products are Microsoft's. The terms also forbid scraping. https://aka.ms/vsmarketplace-ToU
- **So AtomaCode must not download from it.**

---

## 4. Running real VS Code extensions

- [V] "Extensions are running in a Node.js runtime... Extensions need a `main` entry file". `DOCS/api/advanced-topics/extension-host.md`
- [V] **The API** (`vscode.d.ts`, counted by regex): 21,506 lines, 15 namespaces, 156 exported functions, 306 interfaces, 123 classes.
- [V] **VS Code's implementation** (`src/vs/workbench/api`): 126,764 TypeScript lines, 37,813 of them tests.
- [V] **The protocol** between the editor and the extension host is internal TypeScript (`extHost.protocol.ts`): 4,436 lines, 172 interfaces, 1,056 methods. The handshake carries VS Code's version and commit, and a version mismatch is an exit code. [U] No stability promise was found.
- [V] **Eclipse Theia** re-implements the API: 71,417 non-test TypeScript lines in `packages/plugin-ext`. Version 1.77.0 targets API 1.144.0 while VS Code is at 1.146.0; the chat and language-model APIs are mostly stubs.
- [V] **coc.nvim:** "coc.nvim does not currently support VS Code extensions".
- [V] **Onivim 2**, a native editor, "leverages the VSCode Extension Host process in its entirety". It stayed in alpha; its last push was 2022-08-17. Its stand-alone host package (`onivim/vscode-exthost`) was last pushed in 2021.
- [V] **Security:** "The extension host has the same permissions as VS Code itself." Workspace Trust "can't prevent a malicious extension from executing code". `DOCS/docs/configure/extensions/extension-runtime-security.md`

**Reading [H]:** hosting real extensions means shipping Node.js, a JavaScript layer of tens of thousands of lines that AtomaCode would own, and a Rust side for each UI part of the API (tree views, webviews, quick picks, status items, …). It would also chase VS Code's monthly releases. The one native editor that tried it is abandoned.

---

## 5. Highlighting engines that load grammars at run time

AtomaCode lexes Luau line by line with a small state carried between lines (`luau::lex_line`). A TextMate grammar works the same way: one line, plus the rule stack from the line before.

### 5.1 TextMate grammars

| Crate | Version, date, licence, downloads | Regex engine | State per line | Loads at run time |
|---|---|---|---|---|
| `syntect` | 5.3.0, 2025-09-27, MIT; last commit 2026-10-31 | `onig` (C) or `fancy-regex` | `ParseState`: `Clone, Eq` | `.sublime-syntax` only. No `.tmLanguage.json` |
| `giallo` | 0.6.0, 2026-11-04, EUPL-1.2, 30,603 | `fancy-regex` 0.20 | **None:** whole documents only | Yes |
| `ferriki-textmate` | 1.3.0, 2026-10-27, MIT OR Apache-2.0, 6,543 | `ferroni` | `tokenize_line(&self, line_text, previous_state: Option<Arc<StateStack>>, time_limit_millis)` | `parse_raw_grammar`, `add_grammar` |
| `syntaxmate` | 0.3.0, 2026-11-02, MIT, 3,494 | none in its dependencies; "permissive and can skip malformed or unsupported constructs" | `tokenize_line(&mut self, line, state: &mut TokenizerState)` | `add_json` |
| `irosashi` | 0.3.1, 2026-11-10, MIT, 658 | `ferroni` | `tokenize_line(&mut self, line, state: &StateStack, is_first_line, options)` | `load_language` |
| `shiki` (third party) | 0.0.7, 2026-07-26, MIT OR Apache-2.0, 695 | `onig_sys` (C) | `GrammarState` | Yes |

- [V] The signatures and numbers are from crates.io and docs.rs. `tm-grammars`, `textmate` and `vscode-textmate` do not exist on crates.io.
- [V] Every candidate except syntect and giallo was first published in 2026 and has 0 to 11 GitHub stars.
- [V] `ferroni` 2.8.0 (BSD-2-Clause, 34,830 downloads) is a pure-Rust port of Oniguruma. [U] Its README claims it "passes all 2,974 upstream UTF-8 tests".
- [V] `syntect-tmlanguage` 0.1.0 converts the JSON to Sublime YAML. Its README lists limits in syntect itself: no `begin`/`while`, `\G` never matches, no `injectionSelector`.
- [V] **Regex engines:**
  - `onig` 6.5.3 (MIT) builds Oniguruma from C source, so it needs a C compiler. Upstream Oniguruma is archived (last push 2025-04-24).
  - `fancy-regex` 0.20.2 (MIT, pure Rust) has an `oniguruma_mode`. It passes "about 86%" of Oniguruma's test suite. It supports `\G`, `\K`, `\h`, lookaround, atomic groups and variable-length lookbehind. It lacks `\X`, `\y`, absent expressions and some flags. Its backtrack limit defaults to 1,000,000 steps.

### 5.2 tree-sitter

- [V] `tree-sitter` 0.27.2 (MIT) needs `cc` to build. Its `wasm` feature loads grammars compiled to WebAssembly (`WasmStore::load_language`) and pulls wasmtime 48.
- [V] **Lock-file packages**, measured in a scratch project: tree-sitter 25; tree-sitter with `wasm` 119; syntect 49–52; giallo 26.
- [V] **Zed** compiles each grammar to WebAssembly so that it "didn't depend on the user's C compiler". **Helix** fetches and builds grammars with a C++ compiler on the user's machine.
- [V] Highlight queries (`highlights.scm`) live with each grammar or each extension. VS Code extensions do not ship tree-sitter grammars.
- tree-sitter stays out of v1 (owner, 2026-11-13).

### 5.3 Speed

- [V] VS Code 1.9, TextMate: `checker.ts` (22,253 lines) in 3,939 ms; `sqlite3.c` (200,904 lines) in 10,964 ms. That is about 5,600 to 18,300 lines a second. https://code.visualstudio.com/blogs/2017/02/08/syntax-highlighting-optimizations
- [V] VS Code's limits: lines longer than 20,000 characters are not tokenized (`editor.maxTokenizationLineLength`); a line gets 500 ms; tokenizing runs off the UI thread.
- [V] syntect's README: about 16,000 lines a second for JavaScript.
- [H] A first pass over 100,000 lines takes seconds, not milliseconds. So tokenizing must stop at the viewport and run ahead in slices or on a thread. After that, an edit re-tokenizes only until the line state repeats, as the Luau lexer does today.

---

## 6. How Zed and Helix do it

- **Zed** [V]:
  - `extension.toml` (`id`, `name`, `version`, `schema_version`, `authors`, `repository`, `[grammars.<n>]`, `[language_servers.<id>]`), plus `languages/<name>/config.toml` (`name`, `grammar`, `path_suffixes`, `line_comments`, `tab_size`) and query files.
  - A language server needs code: Rust compiled to WebAssembly returns the command to run.
  - The registry is a git repository of submodules with an index (`extensions.toml`, 1,590 entries); Zed's servers build and host the archives.
- **Helix** [V]: `languages.toml` is data only. A `[[language]]` has `name`, `file-types`, `comment-tokens`, `language-servers`, `formatter`, `roots`, `indent`. A `[language-server.<name>]` has `command`, `args`, `config`, `environment`. There is no extension system; a draft plugin system has been open since 2023.
- **AtomaCode today:** `[lsp.<name>]` in settings already registers any language server with its file extensions and comment token (ADR 0012), and colours its semantic tokens. Tasks have problem matchers. The keymap is data.

---

## 7. Options

| | A. VS Code packages, data only | B. Own format only | C. Host real VS Code extensions |
|---|---|---|---|
| What it is | Read `package.json`. Use `languages`, `grammars`, snippets, themes, problem matchers. Add AtomaCode's own data entries for language servers, formatters and tasks | `extension.toml` in AtomaCode's own shape | Bundle Node.js and re-implement the `vscode` API |
| Existing extensions | Thousands install; their data parts work; their code does not run | None | Many, never all |
| Language servers | From AtomaCode's own entry in the manifest, or from settings | The same | From the extension's own JavaScript |
| Runs third-party code in-process | No | No | Yes, unsandboxed |
| Size [H] | Weeks | Weeks, minus the grammar reuse | Many months, then permanent upkeep |

**Recommended: A.** It gives the VS Code experience (an Extensions view, search, Install) and real content on the first day, with no third-party code inside AtomaCode. Extensions written for AtomaCode use the same manifest, so authors already know the format.

**What A cannot do:** run a VS Code extension's commands, views, webviews or its own language client. The Extensions view must say so for each extension that carries code.

**"Utilities" under A** are what data can express: language servers, formatters and linters (through the language server or an external program), snippets, themes, problem matchers and tasks, MCP servers and agent commands. Utilities that need code would later run as separate processes that speak JSON-RPC over stdio, the way language servers, MCP servers and agents already do (ADR 0009). That is a later decision.

---

## 8. Spike S4: the TextMate engine (run on 2026-11-14)

**Question:** which engine tokenizes real VS Code grammars correctly and fast enough, line by line?

### 8.1 Method

- A scratch project outside the repository; nothing in the repository was built or changed.
- **Grammars:** 15 built-in VS Code language extensions, version 1.95.3, from the `vscode` namespace on Open VSX: cpp, csharp, css, go, html, java, javascript, json, lua, markdown, python, rust, shellscript, typescript, yaml.
- **Samples:** 20 real source files from this machine, 165,095 lines in 16 languages. Two are stress inputs: 100,000 lines of Rust (the repository's sources, concatenated), and a minified JavaScript file whose longest line is about 245 KB.
- **Reference:** `vscode-textmate` with `vscode-oniguruma` under Node.js, the engine VS Code itself runs. Each line's tokens were written as byte ranges with their full scope lists.
- **Engines:** `ferriki-textmate` 1.3.0, `irosashi` 0.3.1 and `syntaxmate` 0.3.0, each built in release mode, loading the same grammar files at run time and tokenizing line by line with a carried state.
- **Fidelity:** a line counts only when its token boundaries and its full scope lists equal the reference's.
- **Timing:** each pass 3 times, best time reported; one thread; Windows 10, 16 logical cores.
- All numbers below are measured [V].

### 8.2 Results

| | `ferriki-textmate` 1.3.0 | `irosashi` 0.3.1 | `syntaxmate` 0.3.0 | `vscode-textmate` (Node) |
|---|---|---|---|---|
| Lines identical to the reference | **100%** (20 of 20 files) | **100%** (20 of 20 files) | 86% on the 100k file; YAML 19%; 2 of 20 files exact | reference |
| All samples, lines per second | 87,000 (119,000 with its binary tokens) | 50,500 | 114,600 | about 28,000 |
| 100,000 lines of Rust, first pass | 752 ms (529 ms binary) | 1,390 ms | 315 ms | 3,508 ms |
| First 60 lines, cold | 4.3 ms | 1.7 ms | 0.6 ms | 4.0 ms |
| Edit one line in the middle | 0.02 ms, 1 line redone | 0.012 ms, 1 line redone | n/a | not measured |
| Open a block comment in the middle | 42 ms, 50,000 lines redone | 19 ms, 50,000 lines redone | n/a | not measured |
| The 245 KB line | 1,184 ms cold | 735 ms | 626 ms, degraded | 19,312 ms |
| Grammar in memory (Rust; C++) | 16 MB; 24 MB | 3.8 MB; 13 MB | not measured | not measured |
| One state per line, 100,000 lines | 1.4 MB | 4.5 MB | not measured | not measured |
| Loading the 29 grammar files | 32–75 ms | 5–16 ms | 25–34 ms | n/a |

| | `ferriki-textmate` | `irosashi` |
|---|---|---|
| Licence | MIT OR Apache-2.0 | MIT |
| Regex engine | `ferroni` 2.8.0 (BSD-2-Clause, pure Rust; its `cc` build dependency is optional and off) | the same |
| Crates new to AtomaCode's lock file | about 12, among them `sha2` and `zstd` (`zstd-sys` is C code and needs a C compiler) | **2:** `irosashi` and `ferroni` |
| State between lines | `Arc<StateStack>`, compared with `equals` | `StateStack` (`Arc<[StackFrame]>`): `Clone`, `Eq` |
| Threads | the grammar is an `Rc`, the registry is neither `Send` nor `Sync`: one thread only | the session, the highlighter and the registry are all `Send + Sync` |
| Token offsets | UTF-16, as `vscode-textmate` | bytes |
| Guards | a time limit per line | a maximum line length; panics caught per line |
| Themes | its own theme resolver | VS Code JSON themes: `Session::style(&theme, scopes)` |
| Size | 14,521 lines, no `unsafe` | 12,542 lines, no `unsafe` |
| Published | 2026; 6,543 downloads; by the authors of `ferroni` | 2026; 658 downloads; one author |

`ferroni` itself is 106,645 lines with 39 uses of `unsafe`, and 32 test files.

### 8.3 Regular expressions

The 29 grammar files hold 2,704 unique patterns. Each was compiled once, under a memory cap of 512 MB and a time cap of 5 s:

| Engine | Compiles | Failures |
|---|---|---|
| `ferroni` 2.8.0 | 2,700 (99.85%) | 4, "parse depth limit over": alternations of up to 282,000 characters in the C `platform` grammar. Largest compile: 2 MB and 9 ms |
| `fancy-regex` 0.20.2, Oniguruma mode | 2,603 (96.26%) | 98 in the YAML grammars (`\x{85 2028 2029}`); 1 too large; **2 that pass 512 MB while compiling** (one in the C# grammar, one in the snippets grammar) |

The first run of this test had no cap. `fancy-regex` took 10.5 GB on one pattern and the machine ran out of memory. **A hand-written interpreter on `fancy-regex` is ruled out:** a grammar from an extension could take the editor down.

### 8.4 Reading

- Both `ferriki-textmate` and `irosashi` reproduce VS Code's tokens exactly on this sample, and both are faster than VS Code's own engine.
- A first pass over 100,000 lines takes 0.5 to 1.4 s, so it must run in slices. The code view already lexes under a deadline per frame and draws unlexed lines plain (`LEX_BUDGET`). After the first pass, an ordinary edit redoes one line.
- A very long line needs a guard. VS Code skips lines over 20,000 characters.
- `syntaxmate` is fast because it is approximate. It is out.
- **Owner's decision (2026-11-14): `irosashi` 0.3.1.** It adds two crates and no C code, it is thread-safe, and it brings VS Code theme matching. It is slower than `ferriki-textmate`, but more than fast enough.

### 8.5 Not measured

- Correctness beyond these 20 files and 15 grammar extensions. Injection grammars were exercised only by the Markdown and HTML samples.
- Behaviour on grammars in plist format: `irosashi` reads JSON only (3 of the 66 grammar files in section 2.4's sample are plist).
- What `ferroni` does with a pattern it cannot compile, inside a running grammar.
- The engines on macOS and Linux.

## 9. Things not verified

- Any Open VSX sentence that explicitly permits a third-party editor, or defines "commercial offering". The pricing quotes came through a summarising fetcher.
- The binary size wasmtime adds.
- The vendor claims of `ferroni`, `irosashi`, `ferriki-textmate` and `syntaxmate` beyond what spike S4 measured (section 8.5).
- `vscode.d.ts` counts are regex counts, not a parser's. The extension-host process was not run.
