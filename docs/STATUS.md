# Status

**Phase 0: research and architecture.** No code yet.

## Done

- Masterplan written (`docs/MASTERPLAN.md`).
- Repository created with `AGENTS.md`.

## Open decisions for Phase 0

Record each decision as an ADR in `docs/decisions/`.

- Memory model: ownership, tracing GC, reference counting, regions or a hybrid.
- VM: stack-based or register-based bytecode.
- Backend: Cranelift, LLVM or both.
- IDE UI framework: GPUI or egui, chosen with a small prototype.
- Language: classes or not, structural or nominal typing, nullability.
- Phase 1 reference implementation: a tree-walking interpreter first, or straight to bytecode as in the Week 4 prototype.

## Next

Week 1 of the plan: a research report on what to adopt, what to extend and what to build independently.
