# Research 0004: Syntax sketch

- Date: 2026-11-09
- Status: **accepted draft.** The owner chose the two foundations (ADR 0004: sigils for ownership, braces for blocks). On 2026-11-09 the owner also accepted all 8 proposals in section 6. Section 7 is still open.
- Inputs: ADR 0001 (syntax constraints), ADR 0002 (memory model), ADR 0003 (effects). The test programs come from research 0002 and 0003.

## 1. Principles

1. **Symbols mean ownership.** `~` means "can change" and `^` means "handed over". Logic and bitwise operators are words, so these sigils are never overloaded.
2. **Plain means read.** The most common access, a shared read borrow, has no mark.
3. **`:=` declares and `=` assigns.** A declaration can never be mistaken for an assignment.
4. **Every declaration starts with a keyword:** `fn`, `proj`, `type`, `choice`, `trait`, `extend`, `const` or `use`.
5. **The grammar is LL(1) at the statement level, with Pratt expressions.** There are no constructs that need type information or unbounded lookahead to parse.
6. **Effects sit in the signature,** after the return type, in a fixed order: `yields`, `suspends`, `fails`.

## 2. Ownership and access

| Where | Plain | `~` | `^` |
|---|---|---|---|
| Parameter type | `x: T`, read borrow | `x: ~T`, mutable borrow | `x: ^T`, owned (sink) |
| Call argument | `f(x)`, read | `f(~x)`, mutable | `f(^x)`, move |
| Binder | `x := e`, immutable variable | `~x := e`, mutable variable | |
| Place in an expression | `x := p.f` binds a read alias (a copy for copyable types) | `x := ~p.f` binds a mutable alias | `x := ^p.f` moves out |
| Type in a field or generic argument | `T`, owned | `~T`, mutable borrow | `&T`, read borrow |

- **Copyable types copy** wherever a read would happen. `^` is never needed for them.
- **Passing a non-copyable value to a `^T` parameter needs `^`** at the call site. Without it, the compiler says "this parameter takes ownership; write `^x`". Ownership transfer is always visible.
- **Method receivers are implicit at the call site:** `list.push(^v)`, not `~list.push(^v)`. The receiver's convention is declared on `self`.
- **Aliases** (local borrows, ADR 0002 rule 7): `cur := ~list.head` declares one, and `cur -> ~node.next` rebinds it. Assigning through an alias is plain assignment: `cur = some(...)`.
- **Patterns take their access mode from the scrutinee.** `cur is some(n)` binds `n` as a read borrow, `~cur is some(n)` as a mutable borrow, and `^cur is some(n)` as an owned value. A `~` on a binder means "mutable variable", exactly as in `~x := e`.
- **Closures get escape rules from the same sigils.** A closure parameter `f: fn(T): U` is a borrow, so the closure is second-class and may capture borrows. A stored closure `f: ^fn(T): U fails E` is owned. It may capture only by move and must declare its effects (ADR 0003, decision 6).

## 3. Declarations

```
use std.io

const LIMIT := 64

type Point is Copy { x: F64, y: F64 }               // a struct; is Copy makes it copyable
type List[T] { head: Box[Node[T]]? }                 // T? is sugar for Option[T]
type Parser scoped { src: &Str, lx: Lexer }          // holds a borrow, so it must be declared scoped (ADR 0002 rule 4)

choice Shape { circle(r: F64), rect(w: F64, h: F64) }
choice IoError { not_found(path: Path), denied, other(code: Int) }

trait Show { fn show(self): Str }

extend Point is Show {
  fn show(self): Str { format("({}, {})", self.x, self.y) }
}

extend[T] List[T] {
  fn push_back(~self, value: ^T) { ... }
}

fn max[T is Ord](a: T, b: T): T { if a > b { a } else { b } }

proj get[K is Hash, V](map: Map[K, V], key: K): V from map { ... }   // the result borrows only from map (ADR 0002 rule 8)
fn tokens(src: Str) yields Token fails LexError { ... }              // a generator
fn serve(cfg: Config, listener: ~Listener) suspends fails IoError { ... }
```

- **Construction is a call with named arguments:** `Point(x: 1.0, y: 2.0)`. There is no `Name { ... }` literal, which avoids Rust's struct-literal-in-condition ambiguity.
- **Generic parameters and arguments use `[ ]`.** Indexing also uses `[ ]`. The parser produces one "bracket application" node, and name resolution, which runs before type checking, decides which it is. Parsing never needs type information.
- **`fails`, `yields`, `suspends` and `from` are contextual keywords,** so `from` and `to` stay usable as names (E1).

## 4. Expressions and statements

- **Control flow:** `if c { } else { }`, `while c { }`, `loop { }`, `for x in g { }`, `for try x in g { }`, `match e { pat => expr, ... }`, `break`, `continue`, `return e`. Blocks are expressions, and the last expression is the value.
- **Pattern tests:** `e is pat` is a boolean expression. Its bindings are in scope in the true branch or loop body.
- **Errors:** `try e` covers every early exit in the whole expression to its right, as in Swift. `fail E.case(...)` raises an error. `e catch err { handler }` handles errors, and a handled call needs no `try`.
- **Tasks:** `scope s { ... }` is a task scope (an expression). `spawn s { ... }` starts a task in scope `s` and returns its handle. Both are keywords. There are no trailing-closure arguments anywhere, so `if f(x) { ... }` is never ambiguous.
- **Closures:** `fn(x) => expr` or `fn(x) { block }`.
- **Pipelines:** `a |> f(b)` means `f(a, b)`. With plain `a` this is a read borrow; `^a |> f()` moves.
- **Words for logic and bits:** `and`, `or`, `not`; `band`, `bor`, `bxor`, `bnot`, `shl`, `shr` (as in OCaml).
- **Ranges and slices:** `0 .. n` (exclusive), `0 ..= n` (inclusive), `buf[0 .. n]`.
- **`unsafe { }` and `unsafe fn`** for the escape hatches in ADR 0002 rule 10.
- **Comments:** `//` for comments and `///` for documentation. No block comments.

**Operator precedence, lowest to highest:**

1. `catch`
2. `try`
3. `|>`
4. `or`
5. `and`
6. `not`
7. comparisons and `is` (non-associative)
8. `bor`
9. `bxor`
10. `band`
11. `shl`, `shr`
12. `+`, `-`
13. `*`, `/`, `%`
14. unary `-`, `bnot`
15. sigils `~`, `^` (on places only)
16. postfix: call, `[ ]`, `.field`

## 5. The test programs in Atom

### P1: linked list (research 0002)

```
type Node[T] { value: T, next: Box[Node[T]]? }
type List[T] { head: Box[Node[T]]? }

extend[T] List[T] {
  fn reverse(~self) {
    ~prev: Box[Node[T]]? := none
    ~cur := take(~self.head)
    while ^cur is some(~node) {        // node: an owned, mutable box
      cur = take(~node.next)
      node.next = ^prev
      prev = some(^node)
    }
    self.head = ^prev
  }

  fn push_back(~self, value: ^T) {
    cur := ~self.head                    // a mutable alias
    while ~cur is some(node) {
      cur -> ~node.next                  // rebind the alias
    }
    cur = some(Box(Node(value: ^value, next: none)))
  }
}
```

### P2: tree insertion and in-order generator

```
type TNode { key: Int, left: Box[TNode]?, right: Box[TNode]? }
type Tree { root: Box[TNode]? }

fn insert(t: ~Box[TNode]?, k: Int) {
  match ~t {
    none    => t = some(Box(TNode(key: k, left: none, right: none))),
    some(n) => if k < n.key { insert(~n.left, k) } else { insert(~n.right, k) },
  }
}

fn inorder(t: Tree) yields Int {
  ~stack: Vec[&TNode] := Vec.new()       // a scoped instantiation (holds borrows)
  cur := t.root
  loop {
    while cur is some(n) { stack.push(n); cur -> n.left }
    if stack.pop() is some(n) { yield n.key; cur -> n.right } else { return }
  }
}

for k in inorder(tree) { print(k) }
```

### P4: tokenizer with a scoped parser

```
type Span is Copy { start: Int, end: Int }
type Lexer is Copy { pos: Int }
type Parser scoped { src: &Str, lx: Lexer }

fn parse(src: Str): Ast fails ParseError {
  ~p := Parser(src: src, lx: Lexer(pos: 0))
  try parse_items(~p)
}

proj text(src: Str, span: Span): Str { yield src[span.start .. span.end] }
```

### P5 and E2: iterator chains, plain and fallible

```
fn total_weight(items: Vec[Item], min: Int): Int {
  items
    |> iter()
    |> map(fn(it) => it.weight)
    |> filter(fn(w) => w >= min)
    |> fold(0, fn(acc, w) => acc + w)
}

fn sum_ints(lines: Vec[Str]): Int fails ParseError {
  try lines
    |> iter()
    |> map(fn(l) => try parse_int(l))      // the closure's failure passes through map and fold (ADR 0003)
    |> fold(0, fn(a, x) => a + x)
}

fn map[T, U](g: Gen[T], f: fn(T): U) yields U {
  for x in g { yield f(x) }
}
```

### P6: ring buffer split between two tasks

```
fn pipeline(ring: ~SpscRing[Msg, 64]) {
  tx, rx := split(~ring)                  // a projection yielding two disjoint mutable handles
  scope s {
    spawn s { loop { tx.push(produce()) } }
    spawn s { loop { consume(rx.pop()) } }
  }
}
```

### E1: file copy

```
fn copy(from: Path, to: Path): Int fails IoError {
  ~src := try open(from)
  ~dst := try create(to)                  // if this fails, src is dropped (closed)
  ~buf := Array[U8, 4096].zeroed()
  ~total := 0
  loop {
    n := try src.read(~buf)
    if n == 0 { return total }
    try dst.write(buf[0 .. n])
    total += n
  }
}
```

### E4: async server

```
fn serve(cfg: Config, listener: ~Listener) suspends fails IoError {
  scope tasks {
    loop {
      conn := try listener.accept()
      spawn tasks { handle(cfg, ^conn) catch e { log(e) } }
    }
  }
}

fn handle(cfg: Config, ~conn: ^Conn) suspends fails IoError {
  req := try conn.read_request()
  try conn.write(respond(cfg, req))
}
```

### E5: arena

```
fn parse_file(src: Str): Summary fails ParseError {
  arena := Arena.new()
  ast: Vec[Node, &Arena] := try parse(src, arena)   // scoped: cannot outlive arena
  summarize(ast)
}
```

### E7: cancellation

```
fn first_of(a: Url, b: Url): Bytes suspends fails IoError {
  scope s {
    ta := spawn s { try fetch(a) }
    tb := spawn s { try fetch(b) }
    try s.race(^ta, ^tb)                  // the loser gets Cancelled at its next suspension point
  }
}
```

### Choice and match

```
fn area(s: Shape): F64 {
  match s {
    circle(r)  => 3.14159 * r * r,
    rect(w, h) => w * h,
  }
}
```

## 6. Proposals the owner accepted

The owner accepted all 8 on 2026-11-09.

1. **Changes from the preview you approved:**
   - Aliases are declared with `:=` and rebound with `->` (the preview used `->` for both).
   - Patterns take their access mode from the scrutinee: `~cur is some(n)`, not `cur is some(~n)`. This keeps `~` on a binder meaning "mutable variable" everywhere.
   - Construction is a call, `Node(value: ^v, next: none)`, not a braces literal.
2. **An owned binding needs `~` to be mutated:** `~conn: ^Conn` in E4. This is consistent, but it puts two sigils on one parameter. The alternative is that owned values are always locally mutable.
3. **Method receivers are implicit at the call site** (`list.push(^v)`). This is less visible, but writing `~list.push(...)` on every mutating call would be very noisy.
4. **`try` covers everything to its right** (Swift's rule), not just the next call.
5. **The pipeline operator `|>`** instead of method chains on generators.
6. **Word operators for bits** (`band`, `bor`, `bxor`, `shl`, `shr`). Bit manipulation is common in systems code, so this is a real readability trade.
7. **Types holding borrows must be declared `scoped`,** even though the compiler could infer it from the fields. The marker is there for readers.
8. **Keywords:** `choice` for sum types, `extend` for methods and trait implementations, `proj` for projections.

## 7. Not designed yet

- Compile-time evaluation syntax.
- Modules beyond `use`, and visibility (`pub`).
- String interpolation.
- Attributes.
- Integer literal typing and overflow behavior.
- Restricted contexts (`noalloc`).
- The formal grammar. That comes once section 6 is settled, as part of `LANGUAGE_SPEC.md`.
