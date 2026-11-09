# Atom Language Specification

- Version: 0.1 draft (Phase 0)
- Date: 2026-11-09
- Sources: ADR 0002 (memory model), ADR 0003 (errors and effects), ADR 0004 and research 0004 (syntax).
- **This document is normative for the syntax.** For semantics it summarizes the ADRs and refers to them. If this document and an ADR disagree on semantics, the ADR wins until this document is corrected. Section 9 lists decisions made while formalizing the grammar. The owner accepted them on 2026-11-09.

## 1. Notation

The grammar uses EBNF:

- `"x"` is a terminal.
- `X?` means optional, `X*` zero or more, `X+` one or more.
- `X | Y` is a choice, and `( )` groups.
- `List(X)` is shorthand for `X ("," X)* ","?`, a comma-separated list with an optional trailing comma.

## 2. Lexical structure

### 2.1 Source text

Source files are UTF-8. Identifiers are ASCII in version 0.1; Unicode identifiers are deferred.

### 2.2 Whitespace, newlines and comments

- Whitespace is space, tab, carriage return and line feed.
- `//` starts a comment that runs to the end of the line. `///` starts a documentation comment, which attaches to the next item. There are no block comments.
- Newlines are tokens only in the sense of section 4.1. The lexer records, for every token, whether a newline precedes it.

### 2.3 Identifiers and keywords

```
Ident = [A-Za-z_] [A-Za-z0-9_]*      (except reserved keywords and "_")
```

**Reserved keywords:**

```
and band bnot bor break bxor catch choice const continue else extend fail false fn
for if in is loop match not or proj pub return scope scoped self shl shr spawn
trait true try type unsafe use while yield
```

`pub` is reserved for visibility, which is not designed yet.

**Contextual keywords** are keywords only in the position given and identifiers everywhere else:

| Keyword | Position |
|---|---|
| `yields`, `suspends`, `fails` | the effects clause |
| `from` | the from clause of a projection |

`_` is the wildcard pattern and is not an identifier.

### 2.4 Literals

```
IntLit   = Dec | "0x" [0-9a-fA-F_]+ | "0o" [0-7_]+ | "0b" [01_]+
Dec      = [0-9] [0-9_]*
FloatLit = Dec "." [0-9] [0-9_]* ([eE] [+-]? [0-9]+)?
StrLit   = '"' (char | Escape)* '"'
CharLit  = "'" (char | Escape) "'"
Escape   = "\n" | "\t" | "\r" | "\0" | "\\" | '\"' | "\'" | "\u{" [0-9a-fA-F]+ "}"
BoolLit  = "true" | "false"
```

- A float needs a digit after the `.`, so `1..n` lexes as `1`, `..`, `n`.
- There are no literal type suffixes. Integer literal typing is not designed yet.

### 2.5 Punctuation

Tokens are formed by maximal munch:

```
( ) [ ] { } , : ; . .. ..= := = -> => |> ? ~ ^ &
+ - * / % == != < <= > >= += -= *= /= %=
```

- `&` and `?` appear only in types.
- `@` is reserved for attributes.

## 3. Items

```
File       = Item*
Item       = UseDecl | ConstDecl | FnDecl | ProjDecl | TypeDecl
           | ChoiceDecl | TraitDecl | ExtendDecl

UseDecl    = "use" Path
Path       = Ident ("." Ident)*
ConstDecl  = "const" Ident (":" Type)? ":=" Expr

FnDecl     = "unsafe"? "fn" Ident Generics? Params (":" Type)? Effects (Block | ε)
ProjDecl   = "proj" Ident Generics? Params ":" ParamType Effects FromClause? (Block | ε)
Effects    = ("yields" ParamType)? "suspends"? ("fails" TypeList)?
FromClause = "from" Ident ("," Ident)*
TypeList   = Type ("," Type)*

Generics     = "[" List(GenericParam) "]"
GenericParam = Ident ("is" Bounds)? | Ident ":" Type        // a type parameter, or a const parameter
Bounds       = Type ("+" Type)*

Params     = "(" List(Param)? ")"
Param      = SelfParam | "~"? Ident ":" ParamType
SelfParam  = ("~" | "^")? "self"
ParamType  = ("~" | "^")? Type

TypeDecl   = "type" Ident Generics? "scoped"? ("is" Bounds)? "{" List(Field)? "}"
Field      = Ident ":" Type
ChoiceDecl = "choice" Ident Generics? ("is" Bounds)? "{" List(Variant) "}"
Variant    = Ident ("(" List(Field) ")")?
TraitDecl  = "trait" Ident Generics? "{" (FnDecl | ProjDecl)* "}"
ExtendDecl = "extend" Generics? Type ("is" Bounds)? "{" (FnDecl | ProjDecl)* "}"
```

- **A body may be omitted (`ε`)** only inside a `trait`, where it declares a required function.
- **On a parameter,** `~` before the name makes the parameter a mutable variable. `~` or `^` before the type is the parameter's convention: mutable borrow or owned.
- **On `self`,** the sigil is the convention (`~self` is a mutable borrow, `^self` is owned), because `self` has no written type. An owned `self` is an immutable variable; rebind it with `~s := ^self` to mutate it.
- **In a `trait`,** the `TraitDecl` grammar allows `FnDecl` with or without a body. A body is a default implementation.

## 4. Statements and blocks

### 4.1 Statement termination

Inside a block, a statement ends at:

- a `;`,
- the closing `}`, or
- a newline, unless the token after the newline is a **continuation token** or the expression is incomplete.

Continuation tokens are tokens that can only continue an expression, never start one:

```
|> . and or catch else is .. ..= = -> += -= *= /= %=
+ * / % == != < <= > >= band bor bxor shl shr
```

- `-`, `(` and `[` are not continuation tokens. A line starting with them starts a new statement.
- An optional operand (`return e`) must start on the same line as its keyword. Otherwise the keyword stands alone.
- Newlines are significant only when the innermost open delimiter is the `{` of a block. Inside `( )`, `[ ]`, and the braces of `type`, `choice` and `match` bodies, newlines are ignored. A block nested inside those turns significance back on until it closes.

### 4.2 Grammar

```
Block    = "{" (Stmt Term)* Expr? "}"
Term     = ";" | newline (section 4.1)
Stmt     = LetStmt | Expr
LetStmt  = Binder ("," Binder)* (":" Type)? ":=" Expr
Binder   = "~"? Ident
```

- **Deciding the statement kind:** the parser parses a leading expression, then looks at the next token. If it is `:`, `:=` or `,` (at statement level), the leading expression must be a binder (an identifier, optionally prefixed by `~`), and the statement is a `LetStmt`. Otherwise the statement is an expression.
- **Item declarations** are not allowed inside blocks in version 0.1.

## 5. Expressions

### 5.1 Precedence

From lowest to highest. This table supersedes the one in research 0004, section 4.

| Level | Operators | Associativity |
|---|---|---|
| 1 | `=` `+=` `-=` `*=` `/=` `%=` (assignment), `->` (alias rebind) | none |
| 2 | `e catch x { }` | left |
| 3 | `try` (prefix) | covers everything to its right, up to `catch` |
| 4 | `\|>` | left |
| 5 | `or` | left |
| 6 | `and` | left |
| 7 | `not` (prefix) | |
| 8 | `==` `!=` `<` `<=` `>` `>=`, `is` Pattern | none |
| 9 | `..` `..=` | none |
| 10 | `bor` | left |
| 11 | `bxor` | left |
| 12 | `band` | left |
| 13 | `shl` `shr` | left |
| 14 | `+` `-` | left |
| 15 | `*` `/` `%` | left |
| 16 | `-` `bnot` (prefix) | |
| 17 | `~` `^` (prefix, places only) | |
| 18 | call `( )`, bracket application `[ ]`, field `.x` | left |

### 5.2 Grammar

```
Expr        = AssignExpr
AssignExpr  = CatchExpr (AssignOp CatchExpr | "->" CatchExpr)?
AssignOp    = "=" | "+=" | "-=" | "*=" | "/=" | "%="
CatchExpr   = TryExpr ("catch" Ident Block)*
TryExpr     = "try" TryExpr | PipeExpr
PipeExpr    = OrExpr ("|>" PostfixExpr)*
OrExpr      = AndExpr ("or" AndExpr)*
AndExpr     = NotExpr ("and" NotExpr)*
NotExpr     = "not" NotExpr | CmpExpr
CmpExpr     = RangeExpr (CmpOp RangeExpr | "is" Pattern)?
CmpOp       = "==" | "!=" | "<" | "<=" | ">" | ">="
RangeExpr   = BorExpr ((".." | "..=") BorExpr)?
BorExpr     = BxorExpr ("bor" BxorExpr)*
BxorExpr    = BandExpr ("bxor" BandExpr)*
BandExpr    = ShiftExpr ("band" ShiftExpr)*
ShiftExpr   = AddExpr (("shl" | "shr") AddExpr)*
AddExpr     = MulExpr (("+" | "-") MulExpr)*
MulExpr     = UnaryExpr (("*" | "/" | "%") UnaryExpr)*
UnaryExpr   = ("-" | "bnot") UnaryExpr | SigilExpr
SigilExpr   = ("~" | "^") PostfixExpr | PostfixExpr
PostfixExpr = Primary ("(" List(Arg)? ")" | "[" List(Arg) "]" | "." Ident)*
Arg         = (Ident ":")? Expr

Primary     = Literal | Ident | "self" | "(" ")" | "(" Expr ")" | "(" Expr "," List(Expr) ")"
            | "[" List(Expr)? "]" | Block | "unsafe" Block
            | IfExpr | WhileExpr | LoopExpr | ForExpr | MatchExpr
            | ScopeExpr | SpawnExpr | ClosureExpr
            | "return" Expr? | "break" | "continue" | "fail" Expr | "yield" Expr
Literal     = IntLit | FloatLit | StrLit | CharLit | BoolLit

IfExpr      = "if" Expr Block ("else" (IfExpr | Block))?
WhileExpr   = "while" Expr Block
LoopExpr    = "loop" Block
ForExpr     = "for" "try"? Binder "in" Expr Block
MatchExpr   = "match" Expr "{" List(Arm) "}"
Arm         = Pattern "=>" Expr
ScopeExpr   = "scope" Ident Block
SpawnExpr   = "spawn" Ident Block
ClosureExpr = "fn" "(" List(ClosureParam)? ")" (":" Type)? Effects ("=>" Expr | Block)
ClosureParam= "~"? Ident (":" ParamType)?
```

**Rules that the grammar alone does not express:**

1. **Sigil operands** (level 17) must be places: a variable, a field, or a bracket application of a place.
2. **Assignment and rebind targets** must be places. Assignment writes through an alias. `->` rebinds an alias to a new place (ADR 0002 rule 7).
3. **`try` appears only at level 3.** It cannot be an operand of a binary operator: write `try a + f()`, not `a + try f()`.
4. **The right side of `|>`** must end in a call. `a |> f(b)` means `f(a, b)`, and `a` is passed with its own sigil (plain means a read borrow).
5. **Bracket application** `e[args]` is either indexing or generic instantiation. Name resolution decides, not the parser.
6. **A named argument** (`Ident ":" Expr`) needs two tokens of lookahead. It appears only in argument lists.
7. **`{` at the start of an expression** is always a block. There are no struct literals (construction is a call), and no trailing closures, so `if f(x) { }` is never ambiguous.
8. **In expression context,** generic arguments are expressions, so a type such as `&Arena` cannot be written there. Use a type annotation on the binding instead (`ast: Vec[Node, &Arena] := ...`).

## 6. Types

```
Type      = BaseType "?"*
BaseType  = "&" BaseType | "~" BaseType | FnType | "(" ")" | "(" Type ")" | "(" Type "," List(Type) ")"
          | Path ("[" List(GenericArg) "]")?
GenericArg= Type | IntLit
FnType    = "fn" "(" List(ParamType)? ")" (":" Type)? Effects
```

- **`T?`** is `Option[T]`. `?` applies to the whole prefix type, so `&T?` is `Option[&T]`.
- **An effects clause after a function type's return type** belongs to the innermost function type. Parenthesize to group: `fn make(): (fn(Int): Int) fails E`.
- **The meaning of a sigil depends on position** (ADR 0004):

| Position | `T` | `~T` | `&T` | `^T` |
|---|---|---|---|---|
| Parameter | read borrow | mutable borrow | read borrow (canonical form `T`) | owned |
| Field, generic argument, binding annotation | owned | mutable borrow | read borrow | — |

- **A type with a `~` or `&` field** must be declared `scoped`. A generic instantiation with a borrow argument (such as `Vec[&TNode]`) is scoped automatically (ADR 0002 rule 4).
- **A closure parameter typed `fn(...)`** is a borrow, so the closure is second-class. A field or `^` parameter of `fn` type holds an owned closure, which must capture by move only and declare its effects (ADR 0003, decision 6).
- **`()`** is the unit type. A function without `: Type` returns unit.

## 7. Patterns

```
Pattern = "_" | Literal | Binder | Path "(" List(Pattern)? ")" | Path
        | "(" Pattern "," List(Pattern) ")"
```

- **A bare identifier or path** is a variant if name resolution finds a variant of that name. Otherwise it is a binder.
- **Variant payloads match by position,** in declaration order.
- **Bindings take their access mode from the scrutinee:** a read borrow for a plain scrutinee, a mutable borrow for `~e`, ownership for `^e`. A `~` on a binder makes it a mutable variable.
- **The bindings of `e is p`** are in scope in the right operand of an enclosing `and` chain, and in the true branch of the enclosing `if` or the body of the enclosing `while`. They are in scope nowhere else. Example: `if x is some(n) and n > 0 { use(n) }`.

## 8. Semantics summary

This section is informative. The ADRs are normative.

- **Ownership and borrowing:** ADR 0002. Single owners, three conventions, second-class borrows, scoped types, projections and generators, static exclusivity, alias rebinding, the derives-from default and the `from` clause, task-shareability properties, and library escape hatches.
- **Errors and effects:** ADR 0003. `fails` sets merge, `try` marks exits, `yields` and `suspends` compile to state machines, contextual effect polymorphism, cancellation as a `Cancelled` failure at suspension points, allocators as values, and panics abort.
- **Tasks:** a `scope s { }` does not complete until every task spawned in `s` has completed. A failed task cancels its siblings, and the failure passes to the scope's caller (ADR 0003, decision 7).
- **Construction:** `T(args)` for a `type`, and `variant(args)` or `Choice.variant(args)` for a `choice`. Arguments are positional in field order, or named.

### Subset S0: the Week 4 prototype

The prototype implements only:

- `fn` declarations with `Int` and `Bool` parameters, plain or `~`.
- `x := e` and `~x := e`, assignment and compound assignment.
- `if`, `while`, `loop`, `break`, `continue`, `return`.
- Integer arithmetic, comparisons, `and`, `or`, `not`.
- Calls to user functions and to a built-in `print`.

Everything else in this document is out of scope for S0.

## 9. Decisions made while formalizing

These were not settled in research 0004. **The owner accepted all 10 on 2026-11-09.**

1. **Statement termination** (section 4.1): newlines end statements, with continuation tokens and delimiter-based significance.
2. **Assignment and `->` are expressions of unit type** at the lowest precedence, so match arms can assign (`none => t = ...`). `:=` stays statement-only.
3. **Ranges sit at level 9,** between comparisons and `bor`, so `0 .. n + 1` means `0 .. (n + 1)`.
4. **`not` binds looser than comparisons,** as in Python: `not a == b` means `not (a == b)`.
5. **`try` cannot appear inside a binary operand** (section 5.2, rule 3).
6. **The sigil on `self`** is its convention, an exception to "a sigil on a name means mutable variable" (section 3).
7. **No tuple field access** (`t.0`) in 0.1. Use destructuring. This avoids lexer conflicts with floats.
8. **No items inside blocks** in 0.1.
9. **Effects after a function-type return type** bind to the innermost function type. Parenthesized types group (section 6).
10. **`is` bindings flow into `and` chains** (section 7), like Rust's let-chains.

### Checked against

The programs in research 0004, section 5 were walked through this grammar by hand: P1, P2, P4, P5/E2, P6, E1, E4, E5, E7, and the `choice`/`match` example. They all parse as intended. That check found and fixed three gaps: the same-line rule for `return`, parenthesized types, and `and`-chain scoping. **There is no machine-checked parser yet.** The first parser in the prototype must include these programs as parse tests.
