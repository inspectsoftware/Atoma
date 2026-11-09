# Research 0002: Memory model paper experiment

- Date: 2026-11-09
- Question: can the candidate model from research 0001, section 3 (mutable value semantics with second-class borrows) express typical systems programs without escape hatches?
- Method: write the seven test programs on paper against precisely stated rules. Count escape hatches and annotations. Compare with Rust as a baseline.
- Limits: this is a paper experiment. There is no checker and no soundness proof. A program "passing" means the author believes the stated rules accept it. Claims about Rust are about stable Rust as the author knows it; items marked **(verify)** need checking.

## Notation

The code below uses a neutral pseudo-notation. **It is not Atom syntax.** Atom's syntax is designed separately, after this model is settled.

- `fn f(let x: T, inout y: U, sink z: V) -> R`: a function with parameter conventions.
- `proj f(...) -> let T { ... yield e ... }`: a projection. It yields access to part of an argument exactly once.
- `gen f(...) -> T { ... yield e ... }`: a generator. It yields many times.
- `scope s { s.spawn { ... } }`: structured tasks.
- `Box[T]`, `Option[T]`, `Vec[T]`, `some(x)`, `none`: owning library types.

## 1. The candidate model, stated as rules

These are the rules from research 0001, made precise.

- **R1, ownership:** every value has exactly one owner: a variable, a field, a collection element or a temporary. Assignment and `sink` parameters move. Only types declared copyable are copied implicitly.
- **R2, parameter conventions:** `let` is a shared, read-only borrow. `inout` is an exclusive, mutable borrow. `sink` takes ownership.
- **R3, second-class borrows:** a borrow exists only as a parameter, a local binding, or the result of a projection or generator. It cannot be stored in a field or collection, returned from an ordinary function, or captured by an escaping closure.
- **R4, projections:** a projection yields access to part of its arguments for the duration of the caller's use. The result is itself second-class.
- **R5, exclusivity:** while an `inout` borrow is live, no other access to the same value or an overlapping part of it is allowed. This is checked statically.
- **R6, closures:** non-escaping closures may capture borrows and are themselves second-class. Escaping closures capture only by move.
- **R7, structured tasks:** a spawned task behaves like a non-escaping closure. It may capture borrows from enclosing scopes. Exclusivity applies across tasks: any number of tasks may hold a `let` borrow of a value, and at most one may hold an `inout` borrow.

### What counts against a program

| Code | Meaning |
|---|---|
| **U** | `unsafe` in user code |
| **L** | `unsafe` inside a library type |
| **S** | shared ownership (reference counting) |
| **D** | a runtime check beyond ordinary bounds checks |
| **R** | restructuring: indices, spans or internal iteration instead of references. Safe, but different from the reference-based design. |
| **A** | annotations: Rust lifetime parameters; Atom markers (see N4) |

## 2. The programs

### P1: singly linked list, in-place reversal and tail append

```
type Node[T] { value: T, next: Option[Box[Node[T]]] }
type List[T] { head: Option[Box[Node[T]]] }

fn reverse(inout list: List[T]) {
  var prev: Option[Box[Node[T]]] = none
  var cur = take(inout list.head)        // move out, leave none behind
  while cur is some(node) {              // node: an owned Box, moved out of cur
    let next = take(inout node.next)
    node.next = prev
    prev = some(node)
    cur = next
  }
  list.head = prev
}

fn push_back(inout list: List[T], sink value: T) {
  var cursor = inout list.head           // a local inout borrow
  while cursor is some(inout node) {
    cursor = inout node.next             // rebind to a part of what it borrows
  }
  cursor = some(Box(Node { value, next: none }))
}
```

- **Reversal** uses only moves. No borrow is held across the loop.
- **Tail append** needs a local borrow variable that is rebound to a deeper part of the same structure. R3 allows local borrow bindings, but the rules did not say they can be rebound. **New rule N1:** a local borrow may be rebound to a borrow derived from its current target, and the checker attributes all of them to the original root (`list`). This is intra-procedural flow analysis. It needs no annotations.
- **Both languages:** the default recursive drop of a long list can overflow the stack, so the list needs an iterative drop. **Finding N6** applies to both.

Tally: Atom 0. Rust 0. Rust accepts the same cursor pattern.

### P2: binary tree, insertion and in-order iteration

```
type Tree { root: Option[Box[TNode]] }
type TNode { key: Int, left: Option[Box[TNode]], right: Option[Box[TNode]] }

fn insert(inout t: Option[Box[TNode]], sink k: Int) {
  match t {
    none          => t = some(Box(TNode { key: k, left: none, right: none }))
    some(inout n) => if k < n.key { insert(inout n.left, k) }
                     else         { insert(inout n.right, k) }
  }
}

gen inorder(let t: Tree) -> let Int {
  var stack: Vec[let TNode] = []         // a local collection of borrows
  var cur = let t.root
  loop {
    while cur is some(let n) { stack.push(let n); cur = let n.left }
    if stack.pop() is some(let n) { yield let n.key; cur = let n.right }
    else { return }
  }
}

// use: the generator frame lives in the loop's scope
for k in inorder(let tree) { print(k) }
```

- **Insertion** uses only `inout` recursion. 0 hatches.
- **Iteration** is the classic external-iterator problem. Rust uses an iterator struct with a lifetime parameter (`Iter<'a>`) holding `Vec<&'a TNode>`. Under R3 an iterator object cannot hold borrows. Three options:
  1. Internal iteration, `for_each(let t, f)` with a non-escaping closure. 0 hatches, but no early exit without extra machinery, and no zipping two trees. Counts as **R**.
  2. **New rule N3, second-class generators:** a generator is a projection that can yield many times. Its frame is a stackless state machine in the caller's scope, so it can never escape. Two generators can live side by side in one scope, so zipping works.
  3. A recursive generator. Its frame size is unbounded, so it needs heap allocation, as recursive async functions do in Rust.
- With option 2, the explicit stack `Vec[let TNode]` holds borrows inside a collection. R3 forbids that. **New rule N2, second-class types:** a type that contains a borrow (a struct field or a generic argument) becomes second-class itself. It may be a local, a parameter or a projection or generator result, but it cannot be stored in a first-class type or returned from an ordinary function.
- **Mutable iteration** (`inout` each key) needs `Vec[inout TNode]`. This is sound only if `inout` borrows are affine values (used at most once), created by splitting disjoint parts: destructure a node into disjoint `inout` borrows of `left`, `right` and `key`. Safe Rust iterators over `&mut` work the same way. N2 adopts this: both kinds of borrow may be generic arguments, and `inout` borrows are affine.

Tally: Atom 0, with N2 and N3. Without N3: **R** (internal iteration only). Rust: **A** 1 (`Iter<'a>`).

### P3: graph with cycles

```
type NodeId = Int
type Graph { data: Vec[NodeData], edges: Vec[Vec[NodeId]] }

fn dfs(let g: Graph, start: NodeId, inout visited: Vec[Bool]) {
  var stack = [start]
  while stack.pop() is some(id) {
    if visited[id] { continue }
    visited[id] = true
    for next in let g.edges[id] { stack.push(next) }
  }
}

fn transfer(inout g: Graph, a: NodeId, b: NodeId) {
  let (inout x, inout y) = pair_mut(inout g.data, a, b)   // panics if a == b
  move_weight(inout x, inout y)
}
```

- Ownership cannot express cycles directly. An arena plus indices is the safe design, as in idiomatic Rust. The alternative is reference counting plus runtime-checked cells (**S** + **D**).
- **Two `inout` borrows of elements** `a` and `b`: the static checker cannot prove `a != b`. A library projection `pair_mut` checks it at runtime. Rust does the same (`split_at_mut`, `get_disjoint_mut` **(verify)** stabilization).
- **Stale indices** are memory-safe (bounds-checked) but can be logic bugs. Generational indices are a library option in both languages.

Tally: Atom **R** 1 + **D** 1. Rust **R** 1 + **D** 1.

### P4: tokenizer returning slices of its input

Rust baseline: `struct Lexer<'a> { src: &'a str, pos: usize }` and `struct Token<'a> { text: &'a str }`. The lifetime then spreads to the parser and the AST (`Ast<'src>`).

Atom, option (a), spans:

```
type Span { start: Int, end: Int }               // copyable
type Token { kind: Kind, span: Span }             // copyable, first-class
type Lexer { pos: Int }

fn next(inout lx: Lexer, let src: Str) -> Option[Token] { ... }
proj text(let src: Str, span: Span) -> let Str { yield let src[span.start .. span.end] }
```

Atom, option (b), slices, using N2:

```
type Parser { src: let Str, lx: Lexer }           // contains a borrow, so second-class
fn parse(let src: Str) -> Ast {
  var p = Parser { src: let src, lx: Lexer { pos: 0 } }   // a local; never escapes
  parse_items(inout p)
}
```

- **Option (a)** stores tokens freely, for example in a `Vec[Token]` for lookahead, and has no lifetime anywhere. rustc and rust-analyzer use spans for exactly this reason. Counts as **R**.
- **Option (b)** gives slice ergonomics inside the parsing scope. The AST must still own its strings or use spans, because it outlives the parse call.
- **Not expressible:** a struct that owns the source and holds slices into it (a self-referential struct). Rust cannot express this in safe code either.

Tally: Atom 0 with option (b), or **R** 1 with option (a). Rust **A** 2+ (spreads).

### P5: iterator chain over a borrowed collection

```
gen iter(let v: Vec[T]) -> let T { for i in 0 .. v.len() { yield let v[i] } }

gen map(let g: gen T, let f: fn(let T) -> U) -> U    { for x in g { yield f(x) } }
gen filter(let g: gen T, let p: fn(let T) -> Bool) -> T { for x in g { if p(x) { yield x } } }

fn total_weight(let items: Vec[Item], let min: Int) -> Int {
  fold(filter(map(iter(let items), |it| it.weight), |w| w >= min), 0, |acc, w| acc + w)
}
```

- **Adapters are generators** that take a second-class generator and yield (N3). The closures capture `min` by borrow. They are non-escaping, so R6 allows it.
- **A generator result borrows from its arguments.** With no annotations, the checker has to assume the result borrows from *every* borrowed argument. **New rule N4, derives-from default:** a projection or generator result is attributed to all of its borrowed parameters, unless a parameter is marked as not yielded from. That marker is per parameter, not a lifetime variable.
- **When the default is too strict:** `proj get(let map: Map, let key: Key) -> let Value` would keep `key` borrowed while the caller holds the value. Then a caller that reassigns `key` gets a false error. Marking `key` as not yielded from fixes it. This is one marker in the library and none in user code.
- **Modular checking:** the marker cannot be inferred from the body, because then a signature would depend on its implementation. That breaks modular checking and incremental compilation.

Tally: Atom 0 in user code, **A** 1 in the library (on `get`). Rust 0 in user code; library adapters carry lifetimes through generics.

### P6: ring buffer shared by a producer task and a consumer task

```
fn pipeline(inout ring: SpscRing[Msg, 64]) {
  let (inout tx, inout rx) = split(inout ring)   // a projection yielding two disjoint handles
  scope s {
    s.spawn { loop { tx.push(produce()) } }
    s.spawn { loop { consume(rx.pop()) } }
  }
}
```

- **Exclusivity forbids** two tasks mutating one value, so the library splits the buffer into two handles. Each handle is held `inout` by exactly one task, which satisfies R7. Inside, the handles use atomics on shared memory. That is `unsafe` code in the library, exactly as in typical Rust single-producer, single-consumer queue crates (`Producer<'a>`, `Consumer<'a>`).
- **Finding N5:** a task can share a `let` borrow safely only if the type has no interior mutability, or only thread-safe interior mutability. A value can move to another task only if it holds no thread-local state, such as a non-atomic reference count. **The candidate model does not remove Rust's `Send` and `Sync` distinction.** It confines it: interior mutability exists only in library types built with `unsafe`, so plain user types get both properties automatically. Atom still needs two auto-derived marker properties.
- **The simpler user-level alternative** is a channel that moves messages (`sink`). It needs 0 hatches in user code.

Tally: Atom **L** 1, with 0 in user code. Rust **L** 1 + **A** 1.

### P7: request handler borrowing a configuration from a long-lived server scope

```
fn serve(let cfg: Config, inout listener: Listener) {
  scope tasks {
    loop {
      let conn = accept(inout listener)
      tasks.spawn { handle(let cfg, sink conn) }   // borrows cfg, owns conn
    }
  }                                                // every task ends before serve returns
}
```

- **Tasks borrow `cfg`** because they cannot outlive `serve`'s scope (R7). `Config` is plain data, so N5 lets any number of tasks share it.
- **Rust:** `std::thread::scope` gives the same result for threads. The common async pattern (`tokio::spawn`) requires `'static`, which forces `Arc<Config>` (**S**).
- **Runtime requirement:** a scope in an unbounded loop must reclaim finished tasks as it goes, or memory grows. This concerns the concurrency runtime, not the memory model.
- **Variant, live config reload:** replacing `cfg` while tasks read it needs a library type that atomically swaps an owned value, plus reference counting for readers that still hold the old version (**S**). Rust needs the same (`ArcSwap`-style).

Tally: Atom 0. Rust 0 with scoped threads, **S** 1 with the typical async spawn.

## 3. Results

| Program | Atom (candidate) | Rust |
|---|---|---|
| P1 list | 0 | 0 |
| P2 tree | 0 (needs N2, N3) | A1 |
| P3 graph | R1, D1 | R1, D1 |
| P4 tokenizer | 0 (slices, N2) or R1 (spans) | A2+, spreads |
| P5 iterator chain | 0 user, A1 library | 0 user |
| P6 ring buffer | L1 | L1, A1 |
| P7 handler | 0 | 0 (scoped), S1 (async) |
| **User-code unsafe** | **0** | **0** |
| **Lifetime variables** | **0** | **4+** |

### Rules the experiment added to the hypothesis

| Rule | Content | Forced by |
|---|---|---|
| N1 | Local borrows can be rebound to a borrow derived from their current target; tracked to the root | P1 |
| N2 | Second-class types: a type containing a borrow is itself second-class; `inout` borrows are affine | P2, P4, P5 |
| N3 | Second-class generators: multi-yield projections compiled to stackless state machines | P2, P5 |
| N4 | Derives-from default: results borrow from all borrowed parameters, unless one is marked | P5 |
| N5 | Two auto-derived marker properties, "shareable across tasks" and "transferable to another task" | P6 |
| N6 | Recursive owned structures need an iterative drop (a library concern, as in Rust) | P1, P2 |

### Where the candidate is weaker than Rust

- **G1:** arena nodes cannot point at each other with references, so they use indices, which costs a bounds check per access. Rust programs can store `&'arena Node` fields. Branded indices (generative types) might remove the check later. Not designed yet.
- **G2:** a first-class struct can never hold a borrow, even when the borrowed value clearly outlives it. Rust allows that with a lifetime parameter. In Atom the struct must be second-class (N2) or use indices or spans.
- **G3:** recursive generators need allocation for their frames.

### Where the candidate is stronger

- No lifetime variables anywhere, and no lifetimes spreading through APIs (P4).
- Exclusivity is fully static, except disjoint index access. There are no classes or shared mutable references, so there is nothing to check at runtime, unlike Swift's dynamic exclusivity checks.
- Structured tasks borrow from their parent scope without reference counting (P7). The async story is cleaner than Rust's `'static` spawn.

## 4. Verdict

**The hypothesis survives on paper**, with rules N1–N6 added. In all seven programs, user code needs no `unsafe`, no reference counting and no lifetime variables. The costs are indices for graphs and arenas (G1), and one optional derives-from marker in library signatures (N4).

**This is not proof.** The main risks, in order:

1. **Soundness of N2 with N3 and R7 combined:** generators that hold `inout` borrows, running inside spawned tasks. The next step is a small formal core of the rules and a prototype checker that runs on these programs.
2. **Diagnostics:** "borrow attributed to root X through rebinding" (N1) and "result derives from parameter Y" (N4) must be explainable in one error message.
3. **N3 depends on the effects design:** generators are suspension. ADR 0003 (effects) must accommodate them.

Related work to read before the formal core: Hylo's mutable value semantics; second-class values (Osvald et al., OOPSLA 2016, **(verify)** citation); Effekt's second-class capabilities; Swift's law of exclusivity.
