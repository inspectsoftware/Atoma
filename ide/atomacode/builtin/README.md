# Built-in extensions

These extensions are compiled into AtomaCode (`src/ext.rs`, `BUILTIN`).

## Known language servers

`servers/package.json` is AtomaCode's own data (ADR 0020 decision 4): 13 language servers that start when their program is already installed. Each command line was checked against Helix's `languages.toml` on 2026-11-14. It holds no third-party file.

## Grammars

Fifteen extensions are compiled in (`src/ext.rs`, `BUILTIN`), so that the file types every project has, and the main programming languages, have colours without an install (ADR 0020 decision 11). The first four are of 2026-11-14; the owner added the eleven languages on 2026-11-15. Each `package.json` here is AtomaCode's own. The grammars and language configurations are third-party files, copied byte for byte: do not edit them. Their notices ship in `installer/third-party/grammars.txt`.

| Folder | Files | From | Licence |
|---|---|---|---|
| `json` | `JSON.tmLanguage.json`, `JSONC.tmLanguage.json`, `JSONL.tmLanguage.json`, `language-configuration.json` | The `vscode.json` extension 1.95.3 (open-vsx.org). The grammars are converted from https://github.com/microsoft/vscode-JSON.tmLanguage at commit `9bd83f1c` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`) |
| `markdown` | `markdown.tmLanguage.json`, `language-configuration.json` | The `vscode.markdown` extension 1.95.3. The grammar is converted from https://github.com/microsoft/vscode-markdown-tm-grammar at commit `7418dd20`, which builds on https://github.com/textmate/markdown.tmbundle | MIT, Microsoft Corporation (`LICENSE-vscode.txt`); the TextMate bundle licence (`markdown/LICENSE-markdown.tmbundle.txt`) |
| `yaml` | `yaml.tmLanguage.json`, `language-configuration.json` | The `vscode.yaml` extension 1.95.3. The grammar is converted from https://github.com/textmate/yaml.tmbundle at commit `e54ceae3` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`); MIT, FichteFoll (`yaml/LICENSE-yaml.tmbundle.txt`) |
| `toml` | `toml.tmLanguage.json`, `language-configuration.json` | The `tamasfe.even-better-toml` extension 0.21.2 (open-vsx.org), from https://github.com/tamasfe/taplo | MIT, Ferenc Tamás (`toml/LICENSE.md`) |
| `python` | `MagicPython.tmLanguage.json`, `MagicRegExp.tmLanguage.json`, `language-configuration.json` | The `vscode.python` extension 1.95.3. From https://github.com/MagicStack/MagicPython at commit `7d0f2b22` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`); MIT, MagicStack Inc. (`python/LICENSE-MagicPython.txt`) |
| `javascript` | `JavaScript.tmLanguage.json`, `JavaScriptReact.tmLanguage.json`, `javascript-language-configuration.json`, `tags-language-configuration.json` | The `vscode.javascript` extension 1.95.3. Derived from https://github.com/microsoft/TypeScript-TmLanguage at commit `3133e3d9`. Its third grammar, for regular expressions, is in the plist format and is left out | MIT, Microsoft Corporation (`LICENSE-vscode.txt`, `javascript/LICENSE-TypeScript-TmLanguage.txt`) |
| `typescript` | `TypeScript.tmLanguage.json`, `TypeScriptReact.tmLanguage.json`, `jsdoc.ts.injection.tmLanguage.json`, `jsdoc.js.injection.tmLanguage.json`, `language-configuration.json` | The `vscode.typescript` extension 1.95.3. Derived from https://github.com/microsoft/TypeScript-TmLanguage at commit `b80b7509` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`, `typescript/LICENSE-TypeScript-TmLanguage.txt`) |
| `rust` | `rust.tmLanguage.json`, `language-configuration.json` | The `vscode.rust` extension 1.95.3. From https://github.com/dustypomerleau/rust-syntax at commit `e90d3dbd` | MIT, Microsoft Corporation; MIT, Dustin Pomerleau (`rust/LICENSE-rust-syntax.txt`) |
| `go` | `go.tmLanguage.json`, `language-configuration.json` | The `vscode.go` extension 1.95.3. From https://github.com/worlpaker/go-syntax at commit `ce0d1d19` | MIT, Microsoft Corporation; MIT, Furkan Ozalp (`go/LICENSE-go-syntax.txt`) |
| `cpp` | `c.tmLanguage.json`, `cpp.tmLanguage.json`, `cpp.embedded.macro.tmLanguage.json`, `cuda-cpp.tmLanguage.json`, `platform.tmLanguage.json`, `language-configuration.json` | The `vscode.cpp` extension 1.95.3. From https://github.com/jeff-hykin/better-cpp-syntax at `f1d127a8`, https://github.com/jeff-hykin/better-c-syntax at `34712a61`, https://github.com/textmate/c.tmbundle at `60daf83b` and https://github.com/NVIDIA/cuda-cpp-grammar at `81e88eae` | MIT, Microsoft Corporation; MIT, Jeff Hykin (`cpp/LICENSE-better-cpp-syntax.txt`, `cpp/LICENSE-better-c-syntax.txt`); the TextMate bundle licence (`cpp/LICENSE-c.tmbundle.txt`); MIT, NVIDIA Corporation (`cpp/LICENSE-cuda-cpp-grammar.txt`) |
| `csharp` | `csharp.tmLanguage.json`, `language-configuration.json` | The `vscode.csharp` extension 1.95.3. From https://github.com/dotnet/csharp-tmLanguage at commit `d63e2661` | MIT, Microsoft Corporation; MIT, .NET Foundation (`csharp/LICENSE-csharp-tmLanguage.txt`) |
| `java` | `java.tmLanguage.json`, `language-configuration.json` | The `vscode.java` extension 1.95.3. From https://github.com/redhat-developer/vscode-java at commit `f09b712f`, derived from https://github.com/atom/language-java | MIT, Microsoft Corporation; MIT, GitHub Inc. (`java/LICENSE-language-java.txt`) |
| `html` | `html.tmLanguage.json`, `html-derivative.tmLanguage.json`, `language-configuration.json` | The `vscode.html` extension 1.95.3. From https://github.com/textmate/html.tmbundle at commit `0c3d5ee5` | MIT, Microsoft Corporation; the TextMate bundle licence (`html/LICENSE-html.tmbundle.txt`) |
| `css` | `css.tmLanguage.json`, `language-configuration.json` | The `vscode.css` extension 1.95.3. From https://github.com/microsoft/vscode-css at commit `c216f777` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`, `css/LICENSE-vscode-css.txt`) |
| `shellscript` | `shell-unix-bash.tmLanguage.json`, `language-configuration.json` | The `vscode.shellscript` extension 1.95.3. From https://github.com/jeff-hykin/better-shell-syntax at commit `35020b0b` | MIT, Microsoft Corporation; MIT, Jeff Hykin (`shellscript/LICENSE-better-shell-syntax.txt`) |

The licence statements for the VS Code extensions were read from `extensions/<name>/cgmanifest.json` in https://github.com/microsoft/vscode at tag `1.95.3`: on 2026-11-14 for the first three, on 2026-11-15 for the eleven languages. Where that file gave no copyright line, the licence file was fetched from the grammar's own repository at the commit the file names.

The files of the eleven languages were taken from the extensions' archives on open-vsx.org (`vscode.<name>-1.95.3.vsix`); `python/MagicPython.tmLanguage.json` was compared with the archive's by hash.

**To update one:** replace its files with the new ones, update the version in its `package.json` and this table, check the licence again, and run `scripts/third-party-notices.ps1`.