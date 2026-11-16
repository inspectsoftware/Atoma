# Architecture

The current architecture of what exists in this repository. Plans live in `docs/MASTERPLAN.md`, decisions in `docs/decisions/`.

## Repository

| Path | What |
|---|---|
| `Cargo.toml` | Rust workspace |
| `ide/atomacode/` | AtomaCode, the IDE (ADR 0005) |
| `docs/` | Plan, vision, specs, research, ADRs, status |

## The Atom compiler, VM and runtime

**Pending.** The language is specified in `docs/LANGUAGE_SPEC.md` (syntax) and ADRs 0002–0004 (semantics). The Week 4 prototype (subset S0) will add the first compiler crates here.

## AtomaCode

A native egui 0.37 app (eframe, wgpu). It edits Luau today, for rustudio projects. Atom support comes later through a language server. The visual design is `docs/ATOMACODE_DESIGN.md`.

### Modules (`ide/atomacode/src/`)

| Module | Responsibility |
|---|---|
| `main.rs` | Arguments (`[FOLDER] [--port N] [--screenshot OUT.ppm]`), window, start |
| `app.rs` | The shell: panels, status bar, link chip, empty states, unsaved-changes sheet, shortcuts, window title, close handling |
| `theme.rs` | Design tokens, system fonts, egui style |
| `paint.rs` | Every custom-painted control and glyph: pills, chips, segmented switch, arc, orb, beam, metal ring |
| `luau.rs` | Luau tokenizer and highlighter |
| `files.rs` | Files tab tree and the folder watcher (`notify`) |
| `editor.rs` | Buffers, tabs, banners, code view, save, reload, jump to line |
| `rustudio.rs` | Project detection, `sourcemap.json`, Output locations, Instances tab |
| `link.rs` | The link server: protocol v1 over a loopback TCP socket (`docs/RUSTUDIO_LINK.md`) |
| `output.rs` | The Output panel model and view |

### Threads

- **UI thread:** egui. It owns all state.
- **Watcher thread** (`notify`): reports changed paths over a channel to a thread of the watcher's own, which drops repeats, stats each path and sorts it by the folder's ignore files and `[files]` settings (`files::Rules`). The UI thread takes at most 1,000 changes a frame.
- **Link thread:** listens on `127.0.0.1:47801`, decodes lines, and sends events over a channel.

Both background threads wake the UI with `request_repaint_after(50 ms)`. An idle window repaints nothing.

### Data flow with rustudio

| Data | Direction | Mechanism |
|---|---|---|
| Script edits | Both ways | Files in the project folder. AtomaCode saves `.luau` files; rustudio's project sync picks them up, and its own edits are written back to the files. |
| Instance tree | rustudio to AtomaCode | `sourcemap.json`, which rustudio rewrites when synced instances change |
| Output | rustudio to AtomaCode | Protocol v1. The rustudio-side connector is not built yet. |

### Trust boundaries

- **Socket input:** loopback only; lines over 64 KiB are dropped; invalid JSON is skipped; nothing is sent back.
- **Sourcemap file paths:** every path is checked to stay inside the open folder before it is opened.
- **Sourcemap nesting:** depth is capped.
