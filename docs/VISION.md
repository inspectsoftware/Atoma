# Vision

Status: draft, Phase 0. Statements marked **hypothesis** must be validated before they become decisions.

## What Atom is

Atom is a systems programming language. It targets software where performance and predictable memory behavior decide the design: operating-system components, engines, embedded software, databases, runtimes and latency-sensitive infrastructure.

Atom compiles ahead of time to native code. There is no garbage collector.

## The thesis

**Hypothesis:** memory safety, data-race freedom and safe error and effect handling can come from one model instead of several separate mechanisms:

- **Memory:** ownership with no GC. References are scoped and cannot outlive what they borrow. Unlike Rust's model, they need no lifetime annotations.
- **Concurrency:** structured. A task cannot outlive the scope that started it, so tasks can safely borrow from that scope. The same exclusivity rule that prevents aliasing bugs prevents data races.
- **Errors and effects:** effects such as failure, suspension and allocation are capabilities passed through scopes, with the same scoping rules as references. They compile to direct code, without runtime stacks or a GC.
- **Tooling:** the compiler is built as incremental queries over a lossless syntax tree from day one, so the IDE, incremental builds, formatting and profiling share one engine.

If this holds, Atom has one thing for a programmer to learn ("scopes own things; borrows and tasks cannot escape their scope"), not four. If it fails, we fall back area by area. Each fallback becomes an ADR.

## Syntax

Atom's syntax is new and its own. Novelty must serve the semantics: parameter conventions, scopes, effects and ownership should be visible in the syntax, not hidden behind familiar-looking punctuation. Hard constraints:

- It parses without type information and without ambiguity.
- Every declaration starts with a keyword, so tools can index a file without type checking it.
- There is one canonical format, enforced by the formatter from the first release.
- No textual macros and no preprocessor.

## The role of the VM

Atom's main output is native code, so the Atom VM is not the main way to run programs. It has three jobs:

1. **Compile-time evaluation:** running Atom code inside the compiler.
2. **Reference interpreter:** the baseline that native output is checked against in differential tests.
3. **Fast development runs and debugging**, with a JIT later where it pays off.

## What Atom is not

- Not garbage-collected.
- Not a copy of Rust. Ownership is the goal; Rust's lifetime system is not.
- Not a scripting language.
- Not compatible with the JVM or any other runtime.

## How success is measured

- Runtime speed and memory use on defined workloads, compared with C, C++, Rust and Zig.
- Compile times, cold and incremental, compared with Rust, Zig and Go.
- The fraction of a defined set of systems programs that can be written in safe Atom without escape hatches.
- IDE responsiveness: completion and diagnostics latency on large projects.

All measurements follow section 9 of the masterplan: published source, hardware, settings and raw results.
