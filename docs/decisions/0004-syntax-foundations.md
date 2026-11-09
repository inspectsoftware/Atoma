# ADR 0004: Syntax foundations

- Status: **accepted**
- Date: 2026-11-09
- Decided by: project owner
- Details: `docs/research/0004-syntax-sketch.md`

## Context

ADR 0001 calls for a novel syntax that makes Atom's semantics visible. Two choices shape every line of code: how ownership is shown, and how blocks are delimited.

## Decision

1. **Ownership sigils.**
   - Parameters and arguments: plain means read borrow, `~` means mutable (borrow or variable), and `^` means move or owned.
   - Bindings: `x := e` declares an immutable variable and `~x := e` a mutable one.
   - Logic operators are words (`and`, `or`, `not`), so the sigils are reserved for ownership.
2. **Braces** delimit every block and scope.

## Consequences

- **Ownership is visible at every call site.** Every move is marked.
- **`~` and `^` cannot also be bitwise operators.** The bitwise operators must be words or functions. This is decided in the syntax sketch, section 6.
- **Braces give the IDE robust error recovery.** The novelty of the syntax sits in the sigils and effect clauses.
- On 2026-11-09 the owner also accepted the 8 surface choices in research 0004, section 6:
  - alias, pattern and constructor forms;
  - owned bindings need `~` to be mutated;
  - method receivers are implicit at the call site;
  - `try` covers everything to its right;
  - the `|>` pipeline operator;
  - word operators for bits;
  - types holding borrows are declared `scoped`;
  - the keywords `choice`, `extend` and `proj`.
