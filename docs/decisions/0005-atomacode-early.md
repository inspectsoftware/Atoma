# ADR 0005: Build AtomaCode early, for Luau and rustudio first

- Status: **accepted**
- Date: 2026-11-09
- Decided by: project owner

## Context

The masterplan puts AtomaCode in Phase 5, because an IDE for Atom needs Atom's compiler and language server. The owner also builds rustudio, a Rust rewrite of Roblox Studio (egui, Luau). They want an IDE now, to test rustudio by connecting the two. That need does not depend on Atom.

## Decision

1. **Build AtomaCode's shell now,** before Phase 5. It lives in this repo at `ide/atomacode`.
2. **Luau first.** Atom support comes later, through Atom LSP, once the compiler exists.
3. **egui** (0.36, the version rustudio uses) is the UI framework. The owner chose it directly, without the small GPUI/egui prototype that masterplan §7.1 asked for.
   - **Amended 2026-11-12 (roadmap M2a):** AtomaCode is on egui/eframe **0.37**. rustudio can stay on 0.36, because the two share no crate (consequence 3 below).
   - **Policy:** AtomaCode moves to a new egui minor release within one milestone of its release. Each upgrade re-runs the research 0006 benchmark (median and p95 no more than 10% worse) and the screenshot comparison.
4. **The visual design** follows `docs/ATOMACODE_DESIGN.md`. It was derived from two reference videos the owner supplied, and the owner approved it.
5. **Integrations are compiled in.** The first one is rustudio. There is no extension API yet. One is designed once a second integration exists.
6. **rustudio integration v1:**
   - **Script sync** goes through rustudio's existing two-way file sync for project folders.
   - **The instance tree** comes from rustudio's `sourcemap.json`.
   - **Output** streams over a local socket using protocol v1 (`docs/RUSTUDIO_LINK.md`).
   - The rustudio side of that protocol is a small built-in connector in the rustudio repo.

## Consequences

- **AtomaCode work starts before any compiler work.** Phase 5's AtomaCode deliverable becomes "add Atom support to an existing shell".
- **egui's text editing must hold up for code.** If large files are too slow, that is measured and recorded as a known issue before switching frameworks.
- **AtomaCode is independent of rustudio's internals.** It reads only files rustudio already writes, plus the protocol.
- **The masterplan's UI prototype requirement is waived** for this decision.
