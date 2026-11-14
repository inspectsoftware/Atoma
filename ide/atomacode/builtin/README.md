# Built-in extensions

These extensions are compiled into AtomaCode (`src/ext.rs`, `BUILTIN`).

## Known language servers

`servers/package.json` is AtomaCode's own data (ADR 0020 decision 4): 13 language servers that start when their program is already installed. Each command line was checked against Helix's `languages.toml` on 2026-11-14. It holds no third-party file.

## Grammars

Four extensions are compiled in (`src/ext.rs`, `BUILTIN`), so that JSON, Markdown, YAML and TOML files have colours without an install (ADR 0020 decision 11). Each `package.json` here is AtomaCode's own. The grammars and language configurations are third-party files, copied byte for byte: do not edit them. Their notices ship in `installer/third-party/grammars.txt`.

| Folder | Files | From | Licence |
|---|---|---|---|
| `json` | `JSON.tmLanguage.json`, `JSONC.tmLanguage.json`, `JSONL.tmLanguage.json`, `language-configuration.json` | The `vscode.json` extension 1.95.3 (open-vsx.org). The grammars are converted from https://github.com/microsoft/vscode-JSON.tmLanguage at commit `9bd83f1c` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`) |
| `markdown` | `markdown.tmLanguage.json`, `language-configuration.json` | The `vscode.markdown` extension 1.95.3. The grammar is converted from https://github.com/microsoft/vscode-markdown-tm-grammar at commit `7418dd20`, which builds on https://github.com/textmate/markdown.tmbundle | MIT, Microsoft Corporation (`LICENSE-vscode.txt`); the TextMate bundle licence (`markdown/LICENSE-markdown.tmbundle.txt`) |
| `yaml` | `yaml.tmLanguage.json`, `language-configuration.json` | The `vscode.yaml` extension 1.95.3. The grammar is converted from https://github.com/textmate/yaml.tmbundle at commit `e54ceae3` | MIT, Microsoft Corporation (`LICENSE-vscode.txt`); MIT, FichteFoll (`yaml/LICENSE-yaml.tmbundle.txt`) |
| `toml` | `toml.tmLanguage.json`, `language-configuration.json` | The `tamasfe.even-better-toml` extension 0.21.2 (open-vsx.org), from https://github.com/tamasfe/taplo | MIT, Ferenc Tamás (`toml/LICENSE.md`) |

The licence statements for the three VS Code extensions were read from `extensions/<name>/cgmanifest.json` in https://github.com/microsoft/vscode at tag `1.95.3`, on 2026-11-14.

**To update one:** replace its files with the new ones, update the version in its `package.json` and this table, check the licence again, and run `scripts/third-party-notices.ps1`.