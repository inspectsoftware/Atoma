# ADR 0001: Language direction

- Status: accepted
- Date: 2026-11-09
- Decided by: project owner

## Context

Phase 0 needs a direction before syntax, the memory model or the compiler pipeline can be designed. The masterplan left Atom's purpose, memory model and syntax open.

## Decision

1. **Purpose:** Atom is a systems programming language.
2. **Memory model:** ownership with no garbage collector. Per the masterplan, it must not simply reproduce Rust's ownership model.
3. **Syntax:** novel. It is not modeled on the C, Rust or Python families.
4. **Areas of original design:** memory model, concurrency, errors and effects, and tooling-native compiler design.

## Consequences

- **The masterplan's emphasis shifts.** Native AOT compilation becomes the main way to run Atom. The VM becomes the compile-time evaluator, the reference interpreter and the fast development runner. Masterplan Phase 4 (adaptive compilation, speculative optimization, deoptimization) loses most of its value for a native, no-GC language and should be re-scoped.
- **The benchmark competitors change.** The main comparisons become C, C++, Rust and Zig, not HotSpot, GraalVM or .NET.
- **Risk:** four original areas plus a novel syntax is a large innovation budget. Mitigation: design memory, concurrency and effects as one scoping model (see `docs/VISION.md`), and validate it on paper with the test programs in the Week 1 research report before writing compiler code.
- **Syntax constraints:** the novel syntax must stay unambiguous without type information, keyword-led and formatter-canonical, so the tooling goals are not compromised.
- **The memory model is the critical path.** Syntax, concurrency and effects all depend on it, so it is the first Phase 0 experiment.

## Masterplan changes this implies

The owner approved these on 2026-11-09, and they are applied to `docs/MASTERPLAN.md`. Sections 1.3 and 3.1 were also updated to say "systems language".

- Section 5 (VM) and Phase 4: re-scope as above.
- Section 9.2: replace the benchmark competitors.
- Section 6.1: drop the tracing GC and reference counting as default strategies. Keep reference counting as an opt-in library type.
