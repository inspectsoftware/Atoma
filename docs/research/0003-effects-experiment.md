# Research 0003: Errors and effects paper experiment

- Date: 2026-11-09
- Question: can failure, suspension and allocation work as second-class capabilities, scoped like borrows (research 0001, section 5), on top of ADR 0002's memory model?
- Method: state the candidate rules, write seven effect-focused programs on paper, and count annotations, call-site markers and escape hatches against Rust.
- Limits: as in research 0002, this is a paper experiment. The notation is neutral pseudo-notation, **not Atom syntax**. Rust claims are about stable Rust as the author knows it; items marked **(verify)** need checking.

## 1. The candidate rules

- **F-R1, failure.** A function declares the errors it can fail with: `fn f() -> T fails IoError, ParseError`. The clause is a set of nominal error types. Sets merge automatically, and a smaller set fits where a larger one is expected. There are no anonymous union types elsewhere in the language.
- **F-R2, explicit exits.** Every call that can exit early is marked `try`, and so is a `for` loop over a generator that can fail (`for try x in g`). `catch` handles errors. Owned values are dropped on every exit, as ADR 0002 already requires.
- **F-R3, compilation.** Failure compiles to a tagged return value with one branch after each `try` call. There is no unwinding and no unwind tables, and the success path costs one predictable branch.
- **S-R1, suspension.** Two suspension effects: `yields T` (generators, ADR 0002 N3; handled by the `for` loop) and `suspends` (asynchronous tasks; handled by the executor that runs a task scope). Both compile to stackless state machines with a frame size known at compile time.
- **S-R2, coloring.** A function that suspends declares `suspends`. A non-suspending function cannot call it directly. It must start a task scope with an executor.
- **C-R1, contextual effect polymorphism.** When a call passes second-class closures or generators, the call's effects are the callee's declared effects **plus** the effects of those arguments. This is sound because second-class arguments can run only during the call (ADR 0002). The callee cannot see or catch the argument's errors; they pass through to the caller. Generic code needs no effect variables. Generics are monomorphized, so each instance knows exactly which errors pass through it.
- **C-R2, first-class function values** (escaping closures, stored callbacks) declare their effects in their type: `fn(T) -> U fails E`.
- **A-R1, allocation (hypothesis from research 0001).** Allocation is a tracked effect, `uses alloc`, with the allocator supplied by the enclosing scope.

## 2. The programs

### E1: copy a file, with cleanup on failure

```
fn copy(let from: Path, let to: Path) -> Int fails IoError {
  var src = try open(let from)
  var dst = try create(let to)            // if this fails, src is dropped (closed)
  var buf = [0u8; 4096]
  var total = 0
  loop {
    let n = try src.read(inout buf)
    if n == 0 { return total }
    try dst.write(let buf[0 .. n])
    total += n
  }
}
```

- Same shape as Rust with `?` and `io::Result<usize>`. Cleanup on early exit comes from ownership in both languages.

Tally: Atom 1 clause, 4 markers. Rust 1 return type, 4 markers.

### E2: a fallible closure inside an iterator chain

```
fn sum_ints(let lines: Vec[Str]) -> Int fails ParseError {
  try fold(map(iter(let lines), |l| try parse_int(let l)), 0, |a, x| a + x)
}
```

- `map` and `fold` are the plain generators from research 0002, P5. By C-R1, the outer call's effects are `fold`'s effects (none) plus the closure's (`ParseError`). So the caller needs `try`, and the library needs nothing extra.
- **Rust** needs parallel library entry points for the fallible case: `try_fold`, `try_for_each`, and `Sum`/`FromIterator` implementations for `Result`. Iterator adapters cannot pass a `?` through a closure. Atom needs **no** duplicate library functions.

Tally: Atom 1 clause, 2 markers, 0 extra library functions. Rust 1 return type, special combinators.

### E3: a generator that can fail

```
gen tokens(let src: Str) -> Token fails LexError {
  ...
  if bad { fail LexError.BadChar(pos) }
  yield tok
}

fn count_idents(let src: Str) -> Int fails LexError {
  var n = 0
  for try tok in tokens(let src) { if tok.kind == Ident { n += 1 } }
  n
}
```

- **Rust:** `Iterator<Item = Result<Token, LexError>>`. The consumer handles a `Result` per item, and nothing stops it from continuing after an error. In Atom, a failure ends the generator, and the loop exits through `try`.

Tally: Atom 1 clause, 1 marker. Rust 1 return type, 1 `?` per item.

### E4: an asynchronous server (research 0002, P7, with I/O)

```
fn serve(let cfg: Config, inout listener: Listener) suspends fails IoError {
  scope tasks {
    loop {
      let conn = try listener.accept()
      tasks.spawn { handle(let cfg, sink conn) catch e { log(let e) } }
    }
  }
}

fn handle(let cfg: Config, sink conn: Conn) suspends fails IoError {
  let req = try conn.read_request()
  try conn.write(let respond(let cfg, let req))
}
```

- **The default policy for a failed child task** (Trio, Swift task groups): the scope cancels the siblings and the failure passes to the parent. A server must not die because of one connection, so `handle`'s failure is caught inside the task. The policy is explicit at the call site.
- **Suspension points are not marked** at call sites. `accept`, `read_request` and `write` are marked only because they can fail. See finding 4.
- **Rust:** `async fn` plus `.await?`. With `tokio::spawn`, `Arc<Config>` is needed (research 0002, P7).

Tally: Atom 2 clauses per function, 3 markers. Rust `async` plus return type per function, 3 `.await?`, plus `Arc`.

### E5: arena-allocated AST

With A-R1 (allocation as an effect), `parse` and every helper it calls that allocates must declare `uses alloc`. That is roughly 1 clause per parser function, around 20 in a real parser, and the same in every program in research 0002 that pushes to a `Vec`. That is too much noise for the benefit.

Alternative tested: **allocators as capability values.** Containers take an allocator type parameter that defaults to the global allocator (like Rust's unstable `allocator_api` **(verify)** status). An arena is borrowed:

```
fn parse_file(let src: Str) -> Summary fails ParseError {
  var arena = Arena.new()
  let ast: Vec[Node, let Arena] = try parse(let src, let arena)   // contains a borrow, so second-class
  summarize(let ast)                                              // returns an owned Summary
}                                                                  // arena freed here; ast cannot escape
```

- `Vec[Node, let Arena]` contains a borrow, so it is second-class (ADR 0002, N2). **An arena-allocated container cannot outlive its arena.** That safety comes free from the memory model, with no lifetime annotations. Rust's `bumpalo` needs `'bump` lifetimes for the same guarantee.
- `Arena` changes its bump pointer through a shared borrow. That is interior mutability inside a library type (**L**), so by ADR 0002 rule 9 it is not shareable across tasks unless it is a thread-safe arena.

Tally: allocation as an effect means about 1 clause per allocating function. Allocators as values mean 1 parameter at the arena site, and 0 elsewhere.

### E6: a real-time audio callback (no allocation, no suspension, no failure)

```
fn audio_callback(inout out: Buffer, let state: Synth) { ... }   // no fails, no suspends
```

- **Already guaranteed:** no `suspends` means the callback cannot suspend (S-R2), and no `fails` clause means it cannot fail (it can still panic).
- **Not guaranteed:** that it never allocates. With allocators as values, global allocation is ambient and untracked. A `noalloc` guarantee needs a separate, checkable property, like D's `@nogc` **(verify)** experience with attribute burden. The same goes for "never panics".
- This is a real need for a systems language, but it is a different kind of property: a restriction checked over the call graph, not an effect handled by a scope.

Tally: Atom 0 annotations, and `noalloc` is not checkable yet. Rust: no checker either (no-allocation is checked only by convention or external tools).

### E7: cancellation (fetch two URLs, take the first)

```
fn first_of(let a: Url, let b: Url) -> Bytes suspends fails IoError {
  scope s {
    let ta = s.spawn { try fetch(let a) }
    let tb = s.spawn { try fetch(let b) }
    try s.race(ta, tb)       // first success wins; the loser is cancelled
  }
}
```

- **The loser** observes cancellation as a failure (`Cancelled`) at its next suspension point. It exits through the normal failure path, so its owned resources (sockets, buffers) are dropped in the usual way.
- **Cancellation is level-triggered** (as in Trio): a task may catch `Cancelled` to clean up, but every later suspension point in a cancelled scope fails again. A task cannot ignore cancellation.
- **Every suspending function can fail with `Cancelled`.** That is implied by `suspends` and not written in the `fails` clause, so every suspending call can exit early. Under F-R2 the call needs `try` anyway.
- **Rust:** `tokio::select!` drops the losing future at an `.await`. There is no error path, so a future dropped mid-operation can lose data, which is Rust's "cancellation safety" problem. In Atom, whether a half-done operation loses data is still a contract of the I/O library (it must either complete or not start), **not** a language guarantee. Atom makes cancellation visible, but cannot make every operation atomic.

Tally: Atom 1 clause set, 3 markers. Rust `select!` with implicit drop.

## 3. Results

| Program | Atom: clauses / markers | Rust | Note |
|---|---|---|---|
| E1 file copy | 1 / 4 | 1 / 4 | equal |
| E2 fallible closure in chain | 1 / 2 | 1 / special combinators | no `try_` duplicates in Atom |
| E3 fallible generator | 1 / 1 | 1 / 1 per item | errors end the loop |
| E4 async server | 2 per fn / 3 | async + 1 per fn / 3, plus `Arc` | |
| E5 arena AST | 0 extra (allocator as value) | `'bump` lifetimes | A-R1 rejected |
| E6 real-time callback | 0; `noalloc` not checkable | not checkable | gap in both |
| E7 cancellation | 1 / 3 | `select!`, implicit drop | cancellation is visible in Atom |

## 4. Findings

1. **Contextual effect polymorphism works** (C-R1). Second-class closures and generators carry their errors and suspension through generic code. No effect variables, and no duplicate fallible library functions (E2, E3). This is the main payoff of combining ADR 0002 with effects.
2. **First-class function values declare effects in their types** (C-R2). None of the seven programs needed one; stored callbacks will.
3. **Cancellation is a failure at suspension points**, level-triggered, and implied by `suspends` (E4, E7).
4. **One marker for exits, none for suspension.** `try` marks every call that can exit early, including `for try`. Suspension points are unmarked. This departs deliberately from Swift and Rust, which mark every suspension (`await`). The justification: ADR 0002's exclusivity means no other task can change data the current task holds while it is suspended, so an unmarked suspension point cannot break the task's invariants. It can only add latency. **This is a hypothesis.** The risk is that latency and blocking become harder to see when reading code, so it needs testing with real users.
5. **Allocation is not an effect.** A-R1 costs about one clause per allocating function (E5). Allocators as capability values cost one parameter at the arena site, and ADR 0002 already makes arena-backed containers unable to outlive their arena. **This overturns the research 0001 hypothesis.**
6. **Restricted contexts are a separate feature.** `noalloc`, `nopanic` and real-time guarantees are checks over the call graph (E6), not handled effects. They get their own ADR later.
7. **Panics are not effects.** Proposal: a panic aborts the process. That means no unwind tables and no unwinding paths, and it matches embedded and kernel practice. **Open:** a server cannot isolate a bug in one request. Revisit with per-task isolation if the concurrency runtime needs it.
8. **Coloring remains for named functions** (`suspends` in the signature, and an explicit scope at the sync/async boundary), but **not for higher-order code**: a generic `map` works with both suspending and non-suspending closures (C-R1). Rust has to duplicate that machinery.
9. **Error sets** (`fails A, B`) merge automatically. Converting between error types is an explicit `catch`-and-`fail`, with no implicit conversion at `try` (unlike Rust's `From` at `?`). Whether that is too verbose in large programs is untested.

## 5. Risks

1. **Compiling C-R1 with suspension:** a monomorphized `map` instance whose closure suspends becomes a state machine itself. Frame sizes stay known, but code size grows with each instance.
2. **Unmarked suspension points** (finding 4): unproven with users.
3. **Panics abort** (finding 7): unsuitable for long-running servers that want per-request isolation.
4. **Blocking calls** (a blocking OS read inside suspending code) cannot be detected. This is the same problem as in Rust and Swift.
