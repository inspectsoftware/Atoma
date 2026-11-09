# ADR 0002: Memory model

- Status: **accepted, conditional**. The project owner approved it on 2026-11-09. It stays conditional on the soundness check under Consequences.
- Date: 2026-11-09
- Decided by: project owner
- Evidence: `docs/research/0002-memory-model-experiment.md`

## Context

ADR 0001 set the direction: ownership with no garbage collector, and not a copy of Rust's model. Research 0002 tested a candidate model on seven systems programs on paper.

## Decision

Atom uses **mutable value semantics with second-class borrows**:

1. **Single ownership.** Assignment and `sink` parameters move. Only declared-copyable types copy implicitly.
2. **Three parameter conventions:** `let` (shared, read-only borrow), `inout` (exclusive, mutable borrow) and `sink` (ownership). The names are provisional; syntax is decided separately.
3. **Borrows are second-class.** They cannot be stored in first-class types, returned from ordinary functions, or captured by escaping closures. There are no lifetime variables.
4. **Second-class types.** A type that contains a borrow is second-class itself. `inout` borrows are affine.
5. **Projections and generators** are the only way to hand a borrow back to a caller. Generators compile to stackless state machines in the caller's scope.
6. **Exclusivity is checked statically.** Disjoint access to collection elements goes through library projections with a runtime check.
7. **Local borrows can be rebound** to a borrow derived from their current target. The checker tracks them to their root.
8. **Derives-from default:** a projection or generator result borrows from all of its borrowed parameters. A per-parameter marker opts a parameter out.
9. **Structured tasks** may borrow from their enclosing scope. Two auto-derived properties, "shareable across tasks" and "transferable to another task", govern concurrency. Only library types built with `unsafe` can lack them.
10. **Escape hatches are library types:** owning boxes, arenas with indices, opt-in reference counting, and `unsafe` raw pointers.

## Consequences

- **No lifetime annotations in user code.** In the experiment, all seven programs needed no `unsafe`, no reference counting and no lifetime variables in user code.
- **Graphs and arenas use indices,** at the cost of a bounds check per access. Rust can use `&'arena` references there.
- **A first-class struct can never hold a borrow.** Code that needs one uses a second-class struct, indices or spans.
- **Generators become a core feature,** so ADR 0003 (effects) must support suspension in this form.
- **The rules are not yet proven sound.** Acceptance is conditional on the next step: a small formal core of the rules plus a prototype checker that accepts the seven programs and rejects a set of known-unsound variants. If that fails, this ADR is revisited.

## Alternatives considered

- **Rust-style first-class references with lifetimes:** more expressive (G1, G2 in research 0002), but lifetime annotations spread through APIs, and ADR 0001 rules out copying Rust's model.
- **Generational references (Vale):** a runtime check on every dereference conflicts with the systems-performance goal.
- **Linear types plus regions (Austral):** simple and auditable, but more verbose for the same programs.
