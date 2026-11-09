# Status

**Phase 0: research and architecture.** No code yet.

## Done

- Masterplan written (`docs/MASTERPLAN.md`).
- Repository created with `AGENTS.md`.
- Vision draft (`docs/VISION.md`).
- ADR 0001, language direction: systems language, ownership with no GC, novel syntax, original design in memory, concurrency, effects and tooling.
- Week 1 technology survey (`docs/research/0001-technology-survey.md`).
- Masterplan updated for ADR 0001: VM role, memory model, Phase 4 scope, benchmark competitors.
- Memory model paper experiment (`docs/research/0002-memory-model-experiment.md`). The candidate model survives with six added rules. ADR 0002 is **accepted, conditional** on a formal core of the rules and a prototype checker.
- Errors and effects paper experiment (`docs/research/0003-effects-experiment.md`). ADR 0003 is **accepted**: failure plus suspension as effects, and allocators as values, not an effect.
- ADR 0004, syntax foundations (**accepted**): ownership sigils (`~` mutable, `^` move, plain read) and braces.
- Syntax sketch (`docs/research/0004-syntax-sketch.md`): the test programs written in draft Atom syntax. The owner accepted all 8 surface proposals.
- `docs/LANGUAGE_SPEC.md` 0.1 draft: lexical and syntactic grammar, semantics summary, and subset S0 for the Week 4 prototype. The owner accepted the 10 formalization decisions.

## Open decisions for Phase 0

Record each decision as an ADR in `docs/decisions/`.

- Soundness check for ADR 0002: a formal core of the rules plus a prototype checker that accepts the seven programs and rejects known-unsound variants.
- Restricted contexts (`noalloc`, `nopanic`, real-time): a later ADR.
- Syntax: the items not designed yet are listed in research 0004, section 7.
- VM: register-based bytecode is recommended; not yet decided.
- Backend: Cranelift first is recommended; not yet decided.
- IDE UI framework: GPUI or egui, chosen with a small prototype.

## Next

`ARCHITECTURE.md` for the Week 4 prototype (subset S0).
