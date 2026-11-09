# Research 0001: Technology survey (Phase 0, Week 1)

- Date: 2026-11-09
- Scope: the Week 1 topics in the masterplan, filtered through ADR 0001 (systems language, ownership with no GC, novel syntax).
- Sources: the author's knowledge as of mid-2026, without web verification. Every claim about a project's *current status* is marked **(verify)**. Check those before an ADR depends on them. Design facts about published languages and papers are stable and not marked.

## 1. Summary: adopt, extend, build

| Area | Decision | Why |
|---|---|---|
| Implementation language | **Adopt** Rust | Already chosen; memory safety for the compiler itself. |
| Parser | **Build**: hand-written recursive descent with Pratt expression parsing | The syntax is new; best error recovery and diagnostics; the practice of rustc, Go, Roslyn and rust-analyzer. |
| Syntax tree | **Extend** the red-green / lossless tree design (Roslyn; the `rowan` crate in Rust) | Lossless trees serve the IDE and formatter directly. Whether to use `rowan` or write our own is a later ADR. |
| Incremental compilation | **Extend** the query-based design (rustc queries, `salsa`) | A tooling-native compiler needs it. The prototype can start without it if its interfaces stay query-shaped. |
| Memory model and checker | **Build** | This is Atom's core originality (section 3). |
| Effects and errors | **Build**, informed by Effekt, Koka, Zig and Swift | Section 5. |
| Concurrency model | **Build**, informed by structured concurrency, Swift 6 and Verona | Section 4. |
| IR (SSA) | **Build** | The masterplan requires our own IR; language-specific optimizations live here. |
| Native backend | **Adopt** Cranelift first; **evaluate** LLVM for release builds later | Section 6. |
| Bytecode VM | **Build**: register-based, small | Its job is compile-time evaluation and reference execution (section 7). |
| Editor protocols | **Adopt** LSP and DAP | Standard; lets any editor work before AtomaCode exists. |
| Test tooling | **Adopt** when first needed: snapshot tests (`insta`), fuzzing (`cargo-fuzz`), property tests (`proptest`) | Standard in the Rust ecosystem. |

## 2. Compiler architecture

**Lessons that matter for Atom:**

- **Query-based compilers** (rustc's query system, `salsa` as used by rust-analyzer) compute everything as memoized functions of inputs, which gives incremental rebuilds and IDE responsiveness from one mechanism. Retrofitting this later is expensive: rustc did it over many years. So Atom's frontend should be query-shaped from the first prototype, even with no caching.
- **Lossless syntax trees** keep every token and every space or comment. The formatter, refactorings and IDE work on the same tree as the compiler. Roslyn introduced the red-green tree split: immutable shared green nodes, plus red nodes with parent pointers built on demand.
- **Error-tolerant parsing:** the parser always produces a tree, even for broken code. The IDE spends most of its time on broken code.
- **Go's fast compiles** come mostly from the language design: no cyclic imports, keyword-led declarations, cheap parsing, and dependency information kept in compiled packages. Atom's syntax rules in `VISION.md` follow from this.
- **Zig** shows that compile-time evaluation through an interpreter can replace macros and much of a generics system. **(verify)**: the state of Zig's incremental compilation work.

**Recommendation:** files parse independently into lossless trees. Name resolution and type checking are queries per declaration. Codegen is per function. The Week 4 prototype keeps this shape without caching.

## 3. Memory models without GC

This is the critical path. Candidates:

| Model | Idea | Strengths | Weaknesses |
|---|---|---|---|
| Rust | First-class references with lifetime parameters; borrow checker (NLL; Polonius in progress **(verify)**) | Proven at scale; very expressive | Lifetime annotations and borrow-checker friction are the most cited learning cost |
| Hylo (formerly Val) | Mutable value semantics: no first-class references; parameter conventions (`let`, `inout`, `sink`, `set`); projections instead of returned references | No lifetimes; simple mental model | Research language **(verify status)**; patterns that need stored references must be redesigned |
| Swift | Value types plus ARC for classes; newer `borrowing` and `consuming` parameters and noncopyable (`~Copyable`) types | Shows ownership can be added gradually | ARC is reference counting, which ADR 0001 rules out as the default |
| Austral | Linear types plus regions; the checker is deliberately small | Simple, auditable rules | Verbose; small ecosystem |
| Vale | Generational references: a cheap runtime check on dereference; regions | No borrow checker, still safe | Runtime cost; **(verify)** whether still developed |
| Mojo | Ownership with argument conventions and origins | Ownership in an approachable surface | **(verify)** current terminology and semantics; evolving fast |
| Lobster | Compile-time reference counting; ownership analysis removes most RC operations | Low annotation burden | Still RC at its core |
| Cyclone | Region-based memory for C | Historical basis of Rust's lifetimes | Research, discontinued |

**Hypothesis for Atom:** mutable value semantics plus second-class borrows.

- Values have one owner. Assignment moves; copying is explicit for types that are not trivially copyable.
- Borrows are second-class: they can be passed down and used in a scope, but cannot be stored in structs or returned. Exception: projections, a controlled form of returning access to part of a value (Hylo's idea).
- That rule removes the need for lifetime annotations. A borrow cannot outlive its scope by construction.
- The law of exclusivity (Swift, Hylo): a mutable borrow excludes every other access for its duration.
- Escape hatches live in the standard library: owned heap boxes, arenas with indices, and opt-in reference-counted types, plus `unsafe` raw pointers.

**The main risk is expressiveness.** Some systems patterns lean on stored references: iterators over borrowed data, parsers holding slices of their input, intrusive linked structures, graphs.

**Experiment (Phase 0, before any checker code):** write these programs on paper in the candidate model and count escape hatches:

1. A singly linked list with in-place reversal.
2. A binary tree with insertion and in-order iteration.
3. A graph with cycles (arena plus indices).
4. A tokenizer that returns slices of its input buffer.
5. An iterator chain (`map`, `filter`, `fold`) over a borrowed collection.
6. A fixed-capacity ring buffer shared by a producer task and a consumer task.
7. A request handler that borrows a configuration from a long-lived server scope.

If programs 4 and 5 need escape hatches, projections or borrow-carrying iterators must be designed before the model is accepted.

## 4. Concurrency

- **Structured concurrency** (the Trio nursery model; Swift task groups; Kotlin coroutine scopes): child tasks cannot outlive their parent scope. Rust's `std::thread::scope` shows the payoff: scoped threads can borrow from the parent stack.
- **Data-race freedom:** Rust uses `Send` and `Sync` marker traits. Swift 6 uses `Sendable` plus region-based isolation. Pony uses reference capabilities, but with a GC. Verona (Microsoft Research) uses regions and behaviour-oriented concurrency **(verify status)**.

**Hypothesis:** the synergy with section 3 is direct. If borrows are second-class and tasks are scoped, then a task may borrow anything from its starting scope, and the exclusivity law prevents data races: two tasks cannot both hold a mutable borrow. Data that must cross scopes moves, or goes through a synchronization type from the standard library. Program 6 and program 7 above test this.

**Open:** async I/O without function coloring. Section 5 may solve it: suspension as an effect.

## 5. Errors and effects

- **Algebraic effects and handlers** (Koka, OCaml 5, Effekt, Unison abilities) express exceptions, generators and async as one mechanism.
- **Implementation cost matters for a systems language.** OCaml 5 implements effects with runtime fibers (separate stacks). Effekt's research (Brachthäuser et al., "effects as capabilities") makes effect handlers second-class capabilities passed lexically, which can compile to direct code without runtime stacks.
- **Errors as values:** Zig error unions with `try`; Rust `Result` with `?`; Swift typed `throws`. They are all explicit at the call site and zero-cost on the success path.
- **Zig passes allocators explicitly.** Allocation as an effect or capability generalizes this.

**Hypothesis:** effects are second-class capabilities, scoped exactly like borrows. Start with a fixed, small set of effects: failure, suspension and allocation. No user-defined effects until those three work and are fast. Failure keeps a visible propagation marker at call sites, as Zig and Rust do.

## 6. Native backend

- **Cranelift:** written in Rust; designed for fast compilation (it backs Wasmtime and an alternative rustc backend); supports x86-64, AArch64, RISC-V 64 and s390x; has an e-graph mid-end for basic optimizations; supports JIT and object-file output. It does less optimization than LLVM, especially on loops and vectorization.
- **LLVM:** the strongest optimizer and the widest target list. It is a large C++ dependency, compiles slowly, and its IR changes between versions.

**Recommendation:** Cranelift first, as the masterplan says. Atom's own SSA IR does language-aware optimizations, because ownership information enables alias analysis that is stronger than C's. Evaluate an LLVM release backend only when benchmarks show where Cranelift falls short.

## 7. Bytecode VM

- **Stack vs register:** Lua 5.0 moved from a stack VM to a register VM. A comparative study (Shi, Gregg, Beatty and Ertl, "Virtual Machine Showdown: Stack Versus Registers") found register VMs execute fewer instructions and run faster overall, with larger bytecode.
- **Dispatch in Rust:** there is no computed goto. Options: a `match` loop (simplest), tail-call threading (depends on guaranteed tail calls; **(verify)** the status of Rust's explicit tail calls, `become`), or closure compilation.
- **The VM's job (ADR 0001):** compile-time evaluation and reference execution. Correctness and simplicity matter more than peak speed.

**Recommendation:** a register-based bytecode with a `match` dispatch loop. Optimize dispatch only after a benchmark shows that compile-time evaluation is a bottleneck.

## 8. Novel syntax: constraints from the tooling side

Atom's syntax will be new, but these lessons apply to any syntax:

- **Generics with `<` and `>` are ambiguous** with comparison operators: C++'s `a < b > c` problem, which led to Rust's turbofish `::<>`. Use a bracket that is not also an operator.
- **Declarations must be recognizable from their first token**, so files can be indexed without type checking.
- **gofmt shows** that one canonical format, shipped from the start, ends style debates and simplifies tooling.
- **Every construct should have one obvious parse** that a Pratt parser can handle with bounded lookahead.
- **Spend the novelty on semantics:** ownership conventions, scopes, effects. These are the places the syntax should make Atom's model visible.

## 9. Proposed next Phase 0 steps

1. **Memory model paper experiment** (section 3), with the concurrency programs 6 and 7. Outcome: ADR 0002.
2. **Syntax sketch:** write the same seven programs in a first draft of Atom's syntax. Outcome: a draft `LANGUAGE_SPEC.md`.
3. **Effects sketch:** failure, suspension and allocation in those same programs. Outcome: ADR 0003.
4. **Architecture document:** the pipeline and the crate boundaries for the Week 4 prototype. Outcome: `ARCHITECTURE.md`.
5. **Benchmark strategy:** workloads and competitors (C, C++, Rust, Zig). Outcome: `BENCHMARKING.md`.

## Items to verify before an ADR depends on them

- The status of Hylo, Vale and Verona.
- Current Mojo ownership terminology.
- The status of Polonius in Rust.
- The status of Rust explicit tail calls (`become`).
- The state of Zig incremental compilation.
- Cranelift's current target list and optimization features.
