# rustudio link, protocol v1

This is how rustudio streams its Output to AtomaCode. Script sync and the instance tree do not use this protocol: they use rustudio's existing project-folder file sync and its `sourcemap.json` (ADR 0005).

## Transport

- **AtomaCode listens** on TCP `127.0.0.1:47801`. The default port can be changed with `atomacode --port N`. It binds to the loopback address only.
- **rustudio connects** as a client. One rustudio connection is served at a time. A new connection replaces the old one.
- **Framing:** UTF-8, one JSON object per line, ending in `\n`.
- **Size limit:** AtomaCode drops lines longer than 64 KiB, and skips lines that are not valid JSON.
- **Direction:** v1 is one-way, from rustudio to AtomaCode. AtomaCode never sends anything.

## Messages

Every message has a type field `t`. Receivers must ignore unknown types and unknown fields, so the protocol can grow without breaking older versions.

### `hello`

The first message after connecting:

```json
{"t":"hello","v":1,"project":"C:/Users/me/MyGame","name":"MyGame"}
```

| Field | Meaning |
|---|---|
| `v` | Protocol version. This document is version 1. |
| `project` | Absolute path of the open project folder (the folder holding `*.project.json`). |
| `name` | The project name. |

If `project` is not the folder open in AtomaCode, AtomaCode shows a project-mismatch warning but still shows the output.

### `log`

One Output line, sent for every line that rustudio's Output panel shows:

```json
{"t":"log","level":"error","at":"14:03:22.118","text":"ServerScriptService.Main:12: attempt to index nil"}
```

| Field | Meaning |
|---|---|
| `level` | `info`, `warn` or `error` |
| `at` | rustudio's Output timestamp, `HH:MM:SS.mmm` local time |
| `text` | The line text exactly as rustudio's Output shows it |

**Jumping to errors.** When `text` starts with `Full.Name:line:` (the format rustudio's `error_origin` parses), AtomaCode resolves `Full.Name` through `sourcemap.json` to a file. Clicking the line opens that file at that line.

## rustudio side (connector)

Not built yet. This is the implementation guide:

- **Config:** `[atomacode] enabled = true` and `port = 47801` in `rustudio.toml`. These keys must also be written by `ProjectConfig::save`, which rewrites the file.
- **Start:** when a project is opened with the link enabled, a background thread connects, sends `hello`, then sends `log` lines.
- **Retry:** while AtomaCode is not running, the thread retries every 2 seconds.
- **Backlog:** it keeps the last 500 lines and sends them after connecting, so an AtomaCode started later still sees recent output.
- **Never block a frame:** `Editor::push_log` hands lines to the thread through a bounded channel (4096 lines) and drops lines when it is full.

## Setting up a project for AtomaCode

In the project's `rustudio.toml`:

```toml
[sourcemap]
enabled = true
include_non_scripts = true   # list every instance, not only scripts

[atomacode]                  # once the rustudio connector exists
enabled = true
```
