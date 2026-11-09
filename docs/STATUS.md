# Status

**Phase 0: research and architecture.** No code yet.

## Done

- Masterplan written (`docs/MASTERPLAN.md`).
- Repository created with `AGENTS.md`.
- Vision draft (`docs/VISION.md`).
- ADR 0001, language direction: systems language, ownership with no GC, novel syntax, original design in memory, concurrency, effects and tooling.
- Week 1 technology survey (`docs/research/0001-technology-survey.md`).
- Masterplan updated for ADR 0001: VM role, memory model, Phase 4 scope, benchmark competitors.

## Open decisions for Phase 0

Record each decision as an ADR in `docs/decisions/`.

- Memory model specifics. The working hypothesis is mutable value semantics with second-class borrows. It is tested by the paper experiment in research 0001, section 3. Outcome: ADR 0002.
- Effects: the hypothesis is a fixed set (failure, suspension, allocation) as scoped capabilities. Outcome: ADR 0003.
- Syntax: a first draft, written against the seven test programs.
- VM: register-based bytecode is recommended; not yet decided.
- Backend: Cranelift first is recommended; not yet decided.
- IDE UI framework: GPUI or egui, chosen with a small prototype.

## Next

The memory model paper experiment (research 0001, section 3).
