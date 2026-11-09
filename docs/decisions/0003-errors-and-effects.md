# ADR 0003: Errors and effects

- Status: **accepted**. The project owner approved it as written on 2026-11-09, including decisions 5 and 9.
- Date: 2026-11-09
- Decided by: project owner
- Evidence: `docs/research/0003-effects-experiment.md`
- Depends on: ADR 0002 (second-class borrows, generators)

## Context

ADR 0001 made errors and effects an area of original design. ADR 0002 needs generators, which are a form of suspension. Research 0003 tested failure, suspension and allocation as scoped capabilities on seven programs.

## Decision

1. **Two effects: failure and suspension.** Allocation is not an effect.
2. **Failure.** Functions declare a set of nominal error types (`fails A, B`). Sets merge automatically. Failure compiles to a tagged return value: no unwinding, no unwind tables.
3. **`try` marks every early exit,** including loops over failing generators (`for try`). Converting between error types is explicit.
4. **Suspension has two forms.** `yields T` (generators, handled by `for`) and `suspends` (async tasks, handled by the executor of a task scope). Both compile to stackless state machines with a known frame size. Recursive suspending functions need boxed frames.
5. **Suspension points are not marked** at call sites. ADR 0002's exclusivity means another task cannot change what the current task holds while it is suspended.
6. **Contextual effect polymorphism.** A call's effects are the callee's declared effects plus those of its second-class closure and generator arguments. Generic code needs no effect variables. First-class function values declare their effects in their type.
7. **Cancellation** is a level-triggered `Cancelled` failure at suspension points, implied by `suspends`. A failed child task cancels its scope by default.
8. **Allocators are capability values,** a container type parameter that defaults to the global allocator. Arena-backed containers are second-class (ADR 0002), so they cannot outlive their arena.
9. **Panics abort the process.** Panics are not effects.

## Confirmed by the owner

These two are the least conventional parts, and the experiment could not settle them. The owner confirmed both. Revisit them if user testing or the concurrency runtime shows a problem.

- **Decision 5 (unmarked suspension).** Swift and Rust mark every suspension point (`await`). Atom would mark only exits. The gain is less noise. The risk is that latency and blocking are harder to see when reading code.
- **Decision 9 (panics abort).** This is simple and costs nothing at runtime, but a server cannot survive a bug in a single request. The alternative, unwinding or per-task isolation, adds unwind tables and a second exit path.

## Consequences

- **No duplicate fallible or async versions** of higher-order library functions (`try_fold`, async iterator adapters).
- **Arena safety without lifetimes.**
- **Coloring remains for named functions:** `suspends` in the signature, and an explicit scope at the boundary between synchronous and asynchronous code.
- **Real-time guarantees** (`noalloc`, `nopanic`) are not covered. A later ADR on restricted contexts handles them.
- **Code size:** each monomorphized instance of a suspending higher-order function is its own state machine.
- **I/O cancellation safety** (an operation either completes or did not start) is a contract of the I/O library, not a language guarantee.

## Alternatives considered

- **User-defined algebraic effects** (Koka, OCaml 5, Effekt): more general, but deferred until the fixed set works and is fast (research 0001, section 5).
- **Stackful coroutines** (Go, OCaml 5 fibers): no coloring, but every task needs its own stack, and stacks cannot be moved in a language without a GC that holds raw pointers.
- **Allocation as a tracked effect:** about one clause per allocating function (research 0003, E5).
- **`Result` types with `?` (Rust):** the same runtime model, but no effect polymorphism through closures and generators.
