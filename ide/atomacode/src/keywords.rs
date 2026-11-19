//! AtomaCode's own notes on the keywords of the languages it colours (owner, 2026-11-15).
//!
//! A language server explains names: functions, parameters, modules. It says nothing about
//! `async`, `def` or `await` [measured with pyright]. So a hover on a keyword shows the note
//! from this table, also when no language server is installed. The notes are AtomaCode's own
//! text, one or two sentences each, in Markdown.
//!
//! It also holds a short list of each language's common built-in names (`print`, `len`,
//! `pairs`), which word completion offers after the keywords (§4.28). They have no notes, so
//! a hover on them shows nothing without a server.

use std::path::Path;

/// A language that has notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Luau,
    Python,
    JavaScript,
    TypeScript,
    Rust,
    Go,
    C,
    Cpp,
    CSharp,
    Java,
    Shell,
}

impl Language {
    /// The language of a file, from its ending.
    pub fn of(path: &Path) -> Option<Language> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
        Some(match ending {
            "luau" | "lua" => Language::Luau,
            "py" | "pyi" | "pyw" => Language::Python,
            "js" | "mjs" | "cjs" | "jsx" => Language::JavaScript,
            "ts" | "mts" | "cts" | "tsx" => Language::TypeScript,
            "rs" => Language::Rust,
            "go" => Language::Go,
            "c" => Language::C,
            // A header may be either; C++'s notes fall back on C's.
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "h" | "cu" | "cuh" | "ino" => {
                Language::Cpp
            }
            "cs" | "csx" => Language::CSharp,
            "java" => Language::Java,
            "sh" | "bash" | "zsh" | "ksh" => Language::Shell,
            _ => return None,
        })
    }

    /// Its name, as the hover card shows it.
    pub fn label(self) -> &'static str {
        match self {
            Language::Luau => "Luau",
            Language::Python => "Python",
            Language::JavaScript => "JavaScript",
            Language::TypeScript => "TypeScript",
            Language::Rust => "Rust",
            Language::Go => "Go",
            Language::C => "C",
            Language::Cpp => "C++",
            Language::CSharp => "C#",
            Language::Java => "Java",
            Language::Shell => "shell",
        }
    }

    /// Its tables: its own first, then the language it builds on.
    fn tables(self) -> &'static [&'static [(&'static str, &'static str)]] {
        match self {
            Language::Luau => &[LUAU],
            Language::Python => &[PYTHON],
            Language::JavaScript => &[JAVASCRIPT],
            Language::TypeScript => &[TYPESCRIPT, JAVASCRIPT],
            Language::Rust => &[RUST],
            Language::Go => &[GO],
            Language::C => &[C],
            Language::Cpp => &[CPP, C],
            Language::CSharp => &[CSHARP],
            Language::Java => &[JAVA],
            Language::Shell => &[SHELL],
        }
    }

    /// The note on `word`, when it is one of this language's keywords.
    pub fn note(self, word: &str) -> Option<&'static str> {
        let mut all = self.tables().iter().flat_map(|t| t.iter());
        all.find(|(k, _)| *k == word).map(|(_, note)| *note)
    }
}

/// The keywords of the file's language, each once: what word completion offers after the
/// file's own words (§4.28). Empty for a file whose language has no table.
pub fn of_file(path: &Path) -> Vec<&'static str> {
    let Some(language) = Language::of(path) else {
        return Vec::new();
    };
    let mut out: Vec<&'static str> = Vec::new();
    for (k, _) in language.tables().iter().flat_map(|t| t.iter()) {
        if !out.contains(k) {
            out.push(k);
        }
    }
    out
}

/// What a built-in name is, for its completion icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    Function,
    /// A type or class: `int`, `Vector3`, `Promise`.
    Type,
    /// A library table or namespace: `math`, `table`, `JSON`.
    Module,
    /// A global value: `game`, `document`.
    Value,
}

/// The common built-in names of the file's language that word completion offers after the
/// keywords (§4.28), each once and none of them a keyword. Empty for a language without a
/// list. Not notes: [`card`] doesn't know them.
pub fn builtins_of_file(path: &Path) -> &'static [(&'static str, Builtin)] {
    match Language::of(path) {
        Some(Language::Python) => PYTHON_BUILTINS,
        Some(Language::Luau) => LUAU_BUILTINS,
        Some(Language::JavaScript | Language::TypeScript) => JAVASCRIPT_BUILTINS,
        _ => &[],
    }
}

use Builtin::{Function as F, Module as M, Type as T, Value as V};

const PYTHON_BUILTINS: &[(&str, Builtin)] = &[
    ("abs", F),
    ("all", F),
    ("any", F),
    ("bool", T),
    ("dict", T),
    ("enumerate", F),
    ("Exception", T),
    ("filter", F),
    ("float", T),
    ("format", F),
    ("getattr", F),
    ("hasattr", F),
    ("input", F),
    ("int", T),
    ("isinstance", F),
    ("KeyError", T),
    ("len", F),
    ("list", T),
    ("map", F),
    ("max", F),
    ("min", F),
    ("object", T),
    ("open", F),
    ("print", F),
    ("range", F),
    ("repr", F),
    ("reversed", F),
    ("round", F),
    ("self", V),
    ("set", T),
    ("setattr", F),
    ("sorted", F),
    ("str", T),
    ("sum", F),
    ("super", F),
    ("tuple", T),
    ("TypeError", T),
    ("ValueError", T),
    ("zip", F),
];

const LUAU_BUILTINS: &[(&str, Builtin)] = &[
    ("assert", F),
    ("bit32", M),
    ("buffer", M),
    ("CFrame", T),
    ("Color3", T),
    ("coroutine", M),
    ("debug", M),
    ("Enum", M),
    ("error", F),
    ("game", V),
    ("getmetatable", F),
    ("Instance", T),
    ("ipairs", F),
    ("math", M),
    ("next", F),
    ("os", M),
    ("pairs", F),
    ("pcall", F),
    ("print", F),
    ("rawget", F),
    ("rawset", F),
    ("require", F),
    ("script", V),
    ("select", F),
    ("setmetatable", F),
    ("string", M),
    ("table", M),
    ("task", M),
    ("tonumber", F),
    ("tostring", F),
    ("UDim2", T),
    ("utf8", M),
    ("Vector2", T),
    ("Vector3", T),
    ("warn", F),
    ("workspace", V),
    ("xpcall", F),
];

const JAVASCRIPT_BUILTINS: &[(&str, Builtin)] = &[
    ("Array", T),
    ("Boolean", T),
    ("clearInterval", F),
    ("clearTimeout", F),
    ("console", M),
    ("Date", T),
    ("document", V),
    ("Error", T),
    ("fetch", F),
    ("JSON", M),
    ("Map", T),
    ("Math", M),
    ("Number", T),
    ("Object", T),
    ("parseFloat", F),
    ("parseInt", F),
    ("Promise", T),
    ("require", F),
    ("Set", T),
    ("setInterval", F),
    ("setTimeout", F),
    ("String", T),
    ("window", V),
];

/// The hover card's Markdown for `word` in the file `path`, when `word` is a keyword there.
pub fn card(path: &Path, word: &str) -> Option<String> {
    let language = Language::of(path)?;
    let note = language.note(word)?;
    let kind = if language == Language::Shell {
        "shell keyword or built-in command"
    } else {
        "keyword"
    };
    let name = match language {
        Language::Shell => String::new(),
        l => format!("{} ", l.label()),
    };
    Some(format!("`{word}` · {name}{kind}\n\n{note}"))
}

const LUAU: &[(&str, &str)] = &[
    (
        "and",
        "Logical AND. It gives its first operand when that is `false` or `nil`, else its second: `a and b`.",
    ),
    ("break", "Leaves the innermost loop at once."),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one. Luau adds it to Lua.",
    ),
    (
        "do",
        "Opens a block: the body of a `while` or `for` loop, or a scope of its own with `do ... end`.",
    ),
    (
        "else",
        "The branch of an `if` that runs when no condition before it was true. In an `if` expression it gives the fallback value.",
    ),
    (
        "elseif",
        "Another condition in an `if`, tested only when the ones before it were false.",
    ),
    (
        "end",
        "Closes a block opened by `function`, `if`, `for`, `while` or `do`.",
    ),
    (
        "export",
        "With `type`, makes a type alias visible to modules that `require` this one: `export type Id = number`.",
    ),
    (
        "false",
        "The boolean false. Only `false` and `nil` count as false in a condition; `0` and `\"\"` are true.",
    ),
    (
        "for",
        "A loop. Numeric: `for i = 1, 10 do`. Generic: `for key, value in pairs(t) do`, or `for key, value in t do`.",
    ),
    (
        "function",
        "Declares a function: `function name(a, b) ... end`. As a value it is anonymous: `function(x) return x end`.",
    ),
    (
        "if",
        "Runs a block when a condition is true: `if x then ... end`. As an expression: `if x then a else b`.",
    ),
    (
        "in",
        "Separates the loop variables from what a generic `for` loops over: `for k, v in t do`.",
    ),
    (
        "local",
        "Declares a variable or function visible only in the current block: `local x = 1`. Without it, an assignment makes a global.",
    ),
    (
        "nil",
        "The absence of a value. Reading a missing table key gives `nil`; assigning `nil` to a key removes it.",
    ),
    (
        "not",
        "Logical NOT: `true` when its operand is `false` or `nil`, else `false`.",
    ),
    (
        "or",
        "Logical OR. It gives its first operand unless that is `false` or `nil`, else its second: `x or default`.",
    ),
    (
        "repeat",
        "A loop that runs its body first and tests after: `repeat ... until condition`.",
    ),
    (
        "return",
        "Ends the function and gives values back to the caller: `return a, b`.",
    ),
    (
        "then",
        "Follows the condition of an `if` or `elseif` and opens its block.",
    ),
    ("true", "The boolean true."),
    (
        "type",
        "Declares a type alias: `type Point = { x: number, y: number }`.",
    ),
    (
        "typeof",
        "In a type annotation, the type of an expression: `local copy: typeof(original)`. Called as a function, it gives a value's type name, also for Roblox types.",
    ),
    (
        "until",
        "Ends a `repeat` loop with the condition that stops it.",
    ),
    (
        "while",
        "Loops while its condition is true: `while condition do ... end`.",
    ),
];

const PYTHON: &[(&str, &str)] = &[
    (
        "False",
        "The boolean false. `0`, empty strings and empty containers also count as false in a condition.",
    ),
    (
        "None",
        "The value that means no value. A function without `return` gives `None`. Test for it with `is None`.",
    ),
    ("True", "The boolean true."),
    (
        "and",
        "Logical AND. It gives its first operand when that is falsy, else its second.",
    ),
    (
        "as",
        "Gives a name: to an import (`import numpy as np`), to a caught exception (`except OSError as e`), or to a context manager's value (`with open(p) as f`).",
    ),
    (
        "assert",
        "Raises `AssertionError` when its condition is false: `assert n > 0, 'n must be positive'`. Python run with `-O` removes asserts, so don't use them to check input.",
    ),
    (
        "async",
        "Marks a coroutine function (`async def`), or an asynchronous `for` or `with`. Calling an `async def` function gives a coroutine, which runs when it is awaited.",
    ),
    (
        "await",
        "Waits for an awaitable (a coroutine, a task, a future) and gives its result. Allowed only inside an `async def` function. While it waits, the event loop runs other tasks.",
    ),
    (
        "break",
        "Leaves the innermost `for` or `while` loop at once. The loop's `else` block is skipped.",
    ),
    (
        "case",
        "One pattern of a `match` statement: `case 200:`, `case [x, y]:`, or `case _:` for anything else.",
    ),
    (
        "class",
        "Defines a class: `class Dog(Animal):`. The names in parentheses are its base classes.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "def",
        "Defines a function or a method: `def name(a, b=2) -> int:`. A method's first parameter is the instance, by convention `self`.",
    ),
    (
        "del",
        "Deletes a name, an item or a slice: `del x`, `del items[0]`, `del data['key']`.",
    ),
    (
        "elif",
        "Another condition in an `if`, tested only when the ones before it were false.",
    ),
    (
        "else",
        "Runs when the `if` conditions were false. After a loop it runs when the loop ended without `break`. After `try` it runs when no exception was raised.",
    ),
    (
        "except",
        "Handles an exception raised in the `try` block: `except ValueError as e:`. A bare `except:` catches everything, `KeyboardInterrupt` too.",
    ),
    (
        "finally",
        "A block that always runs after `try`, whether or not an exception was raised: the place for cleanup.",
    ),
    (
        "for",
        "Loops over the items of an iterable: `for item in items:`. Also in comprehensions: `[x * 2 for x in xs]`.",
    ),
    (
        "from",
        "Imports names from a module (`from os import path`), names the cause of an exception (`raise X from err`), or hands over to another generator (`yield from gen`).",
    ),
    (
        "global",
        "Says that a name assigned in this function is the module's variable, not a new local one.",
    ),
    (
        "if",
        "Runs a block when a condition is true. As an expression: `a if condition else b`. In a comprehension it filters: `[x for x in xs if x > 0]`.",
    ),
    (
        "import",
        "Loads a module and binds its name: `import json`, `import os.path`, `from typing import Any`.",
    ),
    (
        "in",
        "Membership test (`x in items`), or the separator of a `for` loop (`for x in items`).",
    ),
    (
        "is",
        "Identity test: true when both sides are the same object. Use it for `None` (`if x is None`). For equal values use `==`.",
    ),
    (
        "lambda",
        "A small anonymous function made of one expression: `lambda x: x * 2`.",
    ),
    (
        "match",
        "Structural pattern matching (Python 3.10): compares a value with the `case` patterns below it and runs the first that fits.",
    ),
    (
        "nonlocal",
        "Says that a name assigned in this nested function is the variable of the enclosing function.",
    ),
    ("not", "Logical NOT. Also part of `not in` and `is not`."),
    (
        "or",
        "Logical OR. It gives its first operand when that is truthy, else its second: `name or 'unknown'`.",
    ),
    (
        "pass",
        "Does nothing. It fills a block that may not be empty: `class Empty: pass`.",
    ),
    (
        "raise",
        "Raises an exception: `raise ValueError('bad input')`. Alone, inside `except`, it raises the current one again.",
    ),
    (
        "return",
        "Ends the function and gives a value back to the caller. Without a value it gives `None`.",
    ),
    (
        "try",
        "Starts a block whose exceptions the `except` blocks after it handle, with optional `else` and `finally`.",
    ),
    (
        "type",
        "Declares a type alias (Python 3.12): `type Point = tuple[float, float]`. Called as a function, `type(x)` gives an object's class.",
    ),
    (
        "while",
        "Loops while its condition is true: `while n > 0:`.",
    ),
    (
        "with",
        "Runs a block inside a context manager, which sets up and always cleans up: `with open(path) as f:` closes the file at the end, also after an exception.",
    ),
    (
        "yield",
        "Makes the function a generator: it hands a value to the caller and pauses until the next value is asked for.",
    ),
];

const JAVASCRIPT: &[(&str, &str)] = &[
    (
        "async",
        "Marks a function as asynchronous: it returns a `Promise`, and `await` may be used inside it.",
    ),
    (
        "await",
        "Waits for a `Promise` to settle and gives its value; a rejected one is thrown. Allowed in `async` functions and at the top level of modules.",
    ),
    (
        "break",
        "Leaves the innermost loop or `switch`. With a label it leaves the labelled statement.",
    ),
    (
        "case",
        "One value to compare in a `switch`. Execution runs on into the next `case` unless it meets `break` or `return`.",
    ),
    (
        "catch",
        "Handles an error thrown in the `try` block: `catch (err) { ... }`.",
    ),
    (
        "class",
        "Declares a class: `class Dog extends Animal { ... }`. Classes are a syntax over prototypes.",
    ),
    (
        "const",
        "Declares a block-scoped binding that can't be reassigned. An object or array it holds can still be changed.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "debugger",
        "Pauses execution here when a debugger is attached.",
    ),
    (
        "default",
        "The branch of a `switch` that runs when no `case` matched. Also a module's default export: `export default`.",
    ),
    (
        "delete",
        "Removes a property from an object: `delete obj.key`.",
    ),
    (
        "do",
        "A loop that runs its body first and tests after: `do { ... } while (condition)`.",
    ),
    (
        "else",
        "The branch of an `if` that runs when its condition was false.",
    ),
    (
        "export",
        "Makes a binding of this module available to others: `export function f() {}`, `export { a, b }`, `export default value`.",
    ),
    (
        "extends",
        "Names the class this class inherits from: `class B extends A`.",
    ),
    (
        "false",
        "The boolean false. `0`, `''`, `null`, `undefined` and `NaN` also count as false in a condition.",
    ),
    (
        "finally",
        "A block that always runs after `try` and `catch`, whether or not an error was thrown.",
    ),
    (
        "for",
        "A loop: `for (let i = 0; i < n; i++)`; `for (const item of items)` over values; `for (const key in obj)` over property names.",
    ),
    (
        "function",
        "Declares a function. `function*` declares a generator.",
    ),
    (
        "get",
        "Defines a getter: a property whose value is computed when it is read: `get area() { return this.w * this.h }`.",
    ),
    (
        "if",
        "Runs a statement or block when a condition is truthy: `if (x) { ... } else { ... }`.",
    ),
    (
        "import",
        "Loads bindings from another module: `import { a } from './a.js'`. Called as `import(path)`, it loads a module at run time and returns a `Promise`.",
    ),
    (
        "in",
        "True when an object has the property, also through its prototype: `'key' in obj`. In `for...in` it loops over property names.",
    ),
    (
        "instanceof",
        "True when the object's prototype chain holds the constructor's `prototype`: `err instanceof TypeError`.",
    ),
    (
        "let",
        "Declares a block-scoped variable that can be reassigned.",
    ),
    (
        "new",
        "Creates an object from a class or a constructor function: `new Map()`.",
    ),
    (
        "null",
        "The intended absence of an object. `typeof null` is `'object'`, for historical reasons.",
    ),
    (
        "of",
        "In `for...of`, loops over the values of an iterable: an array, a string, a `Map`, a `Set`.",
    ),
    (
        "return",
        "Ends the function and gives a value back to the caller. Without a value it gives `undefined`.",
    ),
    (
        "set",
        "Defines a setter: a function that runs when the property is assigned.",
    ),
    (
        "static",
        "Declares a member of the class itself, not of its instances: `static create() { ... }`.",
    ),
    (
        "super",
        "The parent class: `super(...)` calls its constructor, `super.method()` calls its method.",
    ),
    (
        "switch",
        "Compares a value with each `case` using `===` and runs from the first match.",
    ),
    (
        "this",
        "The object the function was called on. In an arrow function it is the `this` of the surrounding code.",
    ),
    (
        "throw",
        "Throws a value as an error; the nearest `catch` handles it: `throw new Error('message')`.",
    ),
    ("true", "The boolean true."),
    (
        "try",
        "Starts a block whose errors the `catch` after it handles, with an optional `finally`.",
    ),
    (
        "typeof",
        "Gives a value's type as a string: `'string'`, `'number'`, `'boolean'`, `'undefined'`, `'object'`, `'function'`, `'bigint'` or `'symbol'`.",
    ),
    (
        "undefined",
        "The value of a variable that was not assigned, of a missing property, and of a function that returned nothing.",
    ),
    (
        "var",
        "Declares a function-scoped variable, hoisted to the top of its function. Prefer `let` or `const`.",
    ),
    ("void", "Evaluates an expression and gives `undefined`."),
    (
        "while",
        "Loops while its condition is truthy: `while (condition) { ... }`.",
    ),
    (
        "with",
        "Adds an object's properties to the scope. Not allowed in strict mode or in modules; avoid it.",
    ),
    (
        "yield",
        "In a generator function, hands a value to the caller and pauses until `next()` is called again.",
    ),
];

const TYPESCRIPT: &[(&str, &str)] = &[
    (
        "abstract",
        "Marks a class that can't be instantiated, or a member that subclasses must implement.",
    ),
    (
        "any",
        "Turns type checking off for a value. Prefer `unknown` when the type is not known.",
    ),
    (
        "as",
        "A type assertion: it tells the compiler to treat a value as a type, with no check at run time: `value as string`. Also renames an import or export.",
    ),
    (
        "asserts",
        "In a return type, says the function throws unless the condition holds: `asserts value is string`.",
    ),
    (
        "declare",
        "Describes something that exists elsewhere, and emits no code: `declare const VERSION: string`.",
    ),
    (
        "enum",
        "Declares a set of named constants: `enum Color { Red, Green }`.",
    ),
    (
        "implements",
        "Checks that a class satisfies an interface: `class Circle implements Shape`.",
    ),
    (
        "infer",
        "In a conditional type, names a type to be inferred: `T extends Array<infer U> ? U : never`.",
    ),
    (
        "interface",
        "Declares the shape of an object. Interfaces of the same name merge, and one can extend others.",
    ),
    (
        "is",
        "A type predicate in a return type: `function isString(x: unknown): x is string`. A true result narrows the argument's type.",
    ),
    (
        "keyof",
        "The union of an object type's property names: `keyof Point` is `'x' | 'y'`.",
    ),
    (
        "module",
        "An older spelling of `namespace`. `declare module 'name'` describes the types of a module.",
    ),
    (
        "namespace",
        "Groups declarations under a name: `namespace Util { ... }`. Prefer ES modules in new code.",
    ),
    (
        "never",
        "The type with no values: the result of a function that never returns, or of a case that can't happen.",
    ),
    (
        "override",
        "Says that a method replaces one of the base class; an error when the base has none.",
    ),
    (
        "private",
        "Visible only inside the class. Checked at compile time only; `#name` is private at run time too.",
    ),
    ("protected", "Visible inside the class and its subclasses."),
    (
        "public",
        "Visible everywhere. The default for class members.",
    ),
    (
        "readonly",
        "A property that can be assigned only where it is declared or in the constructor.",
    ),
    (
        "satisfies",
        "Checks that an expression fits a type without changing the type inferred for it.",
    ),
    (
        "type",
        "Declares a type alias: `type Id = string | number`. `import type` imports types only.",
    ),
    (
        "unknown",
        "The safe counterpart of `any`: it holds any value, but must be narrowed before use.",
    ),
];

const RUST: &[(&str, &str)] = &[
    (
        "Self",
        "The type being implemented or defined, inside an `impl` or a trait.",
    ),
    (
        "as",
        "Converts between primitive types (`x as u32`), or renames an import (`use std::io::Result as IoResult`).",
    ),
    (
        "async",
        "Makes a function, block or closure return a `Future` instead of running at once. The future does nothing until it is awaited or polled.",
    ),
    (
        "await",
        "Waits for a `Future` and gives its output: `fut.await`. Allowed only in `async` code. While it waits, the executor can run other tasks.",
    ),
    (
        "break",
        "Leaves the innermost loop. It can carry a value out of a `loop` (`break value`) and name a label (`break 'outer`).",
    ),
    (
        "const",
        "A compile-time constant, inlined where it is used: `const MAX: u32 = 10;`. `const fn` is a function usable at compile time.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one. It can name a label: `continue 'outer`.",
    ),
    (
        "crate",
        "The root of the current crate, in a path: `crate::module::Item`. `pub(crate)` means visible in this crate only.",
    ),
    (
        "dyn",
        "A trait object, whose method calls are looked up at run time: `Box<dyn Error>`, `&dyn Fn()`.",
    ),
    (
        "else",
        "The branch of an `if` that runs when its condition was false. In `let ... else`, the block that must leave when the pattern doesn't match.",
    ),
    (
        "enum",
        "A type that is one of several variants, each of which may hold data: `enum Shape { Circle(f64), Square { side: f64 } }`.",
    ),
    (
        "extern",
        "Links to code outside the crate (`extern \"C\" { fn abs(x: i32) -> i32; }`), or gives a function a foreign calling convention.",
    ),
    ("false", "The boolean false."),
    (
        "fn",
        "Declares a function: `fn add(a: i32, b: i32) -> i32 { a + b }`. Also the type of a function pointer: `fn(i32) -> i32`.",
    ),
    (
        "for",
        "Loops over an iterator: `for item in items`. Also in `impl Trait for Type`, and in higher-ranked lifetimes (`for<'a>`).",
    ),
    (
        "if",
        "Runs a block when a condition is true. It is an expression: `let x = if a { 1 } else { 2 };`. `if let` also matches a pattern.",
    ),
    (
        "impl",
        "Implements methods on a type (`impl Point { ... }`) or a trait for a type (`impl Display for Point`). In a signature, `impl Trait` means some type that implements the trait.",
    ),
    (
        "in",
        "Separates the pattern from the iterator in a `for` loop.",
    ),
    (
        "let",
        "Binds a value to a pattern: `let x = 5;`, `let (a, b) = pair;`. A binding is immutable unless it is `mut`.",
    ),
    (
        "loop",
        "Loops until `break`. `break value` makes the loop an expression.",
    ),
    (
        "match",
        "Compares a value with patterns and runs the first arm that fits. Every possible value must be covered.",
    ),
    (
        "mod",
        "Declares a module: `mod name;` loads it from a file, `mod name { ... }` defines it in place.",
    ),
    (
        "move",
        "Makes a closure or an async block take ownership of the variables it uses, instead of borrowing them.",
    ),
    (
        "mut",
        "Makes a binding or a reference mutable: `let mut count = 0;`, `&mut value`.",
    ),
    (
        "pub",
        "Makes an item visible outside its module. `pub(crate)` and `pub(super)` limit how far.",
    ),
    (
        "ref",
        "In a pattern, binds by reference instead of moving the value.",
    ),
    (
        "return",
        "Ends the function with a value. A function's last expression is returned without it.",
    ),
    (
        "self",
        "The value a method is called on: `&self`, `&mut self` or `self`. In a path, the current module.",
    ),
    (
        "static",
        "A value that lives for the whole program at one fixed address: `static NAME: &str = \"x\";`. `'static` is the lifetime of the whole program.",
    ),
    (
        "struct",
        "Declares a type made of fields: `struct Point { x: f64, y: f64 }`, a tuple struct (`struct Id(u32);`) or a unit struct.",
    ),
    ("super", "The parent module, in a path: `super::helper()`."),
    (
        "trait",
        "Declares shared behaviour: methods that types implement. Like an interface, with optional default methods.",
    ),
    ("true", "The boolean true."),
    (
        "type",
        "Declares a type alias (`type Result<T> = std::result::Result<T, Error>;`), or an associated type in a trait.",
    ),
    (
        "union",
        "A type whose fields share one piece of memory. Reading a field is `unsafe`.",
    ),
    (
        "unsafe",
        "Allows what the compiler can't check: dereferencing raw pointers, calling unsafe functions, using mutable statics. There you vouch for memory safety yourself.",
    ),
    (
        "use",
        "Brings a path into scope: `use std::collections::HashMap;`.",
    ),
    (
        "where",
        "Lists bounds on generic types after the signature: `where T: Clone + Debug`.",
    ),
    (
        "while",
        "Loops while a condition is true. `while let` loops while a pattern matches.",
    ),
];

const GO: &[(&str, &str)] = &[
    (
        "break",
        "Leaves the innermost `for`, `switch` or `select`. With a label it leaves the labelled statement.",
    ),
    (
        "case",
        "One branch of a `switch` or `select`. A `switch` case may list several values: `case 1, 2:`.",
    ),
    (
        "chan",
        "A channel type: a typed pipe between goroutines. `ch <- v` sends, `v := <-ch` receives.",
    ),
    (
        "const",
        "Declares a constant, fixed at compile time: `const Max = 10`.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "default",
        "The branch of a `switch` that runs when no case matched. In a `select`, it runs when no channel is ready.",
    ),
    (
        "defer",
        "Runs a call when the surrounding function returns, also after a panic. Deferred calls run last in, first out.",
    ),
    (
        "else",
        "The branch of an `if` that runs when its condition was false.",
    ),
    (
        "fallthrough",
        "In a `switch`, goes on into the next case's body. Go's cases don't fall through by themselves.",
    ),
    ("false", "The boolean false."),
    (
        "for",
        "Go's only loop: `for i := 0; i < n; i++`, `for condition`, `for` alone (forever), and `for i, v := range items`.",
    ),
    (
        "func",
        "Declares a function or a method: `func (p Point) Len() float64`. As a value it is a function literal.",
    ),
    (
        "go",
        "Starts a function call in a new goroutine, a lightweight thread run by the Go runtime.",
    ),
    ("goto", "Jumps to a label in the same function."),
    (
        "if",
        "Runs a block when a condition is true. It may start with a short statement: `if err := f(); err != nil { ... }`.",
    ),
    (
        "import",
        "Makes a package available in this file: `import \"fmt\"`.",
    ),
    (
        "interface",
        "A set of methods. A type satisfies it by having those methods; nothing has to be declared.",
    ),
    (
        "iota",
        "A counter in a `const` block: 0 on its first line, one more on each line after.",
    ),
    (
        "map",
        "A hash table type: `map[string]int`. Make one with `make` or a literal. Reading a missing key gives the zero value.",
    ),
    (
        "nil",
        "The zero value of pointers, slices, maps, channels, functions and interfaces.",
    ),
    (
        "package",
        "Names the package this file belongs to. `package main` with a `main` function makes a program.",
    ),
    (
        "range",
        "In a `for`, loops over a slice, array, string, map or channel, giving the index and value, or the key and value.",
    ),
    (
        "return",
        "Ends the function and gives its results back: `return value, err`.",
    ),
    (
        "select",
        "Waits on several channel operations and runs the first that is ready.",
    ),
    (
        "struct",
        "A type made of named fields: `type Point struct { X, Y float64 }`.",
    ),
    (
        "switch",
        "Runs the first case that matches. Cases don't fall through. With no value, it runs the first case whose condition is true.",
    ),
    ("true", "The boolean true."),
    (
        "type",
        "Declares a type: `type Celsius float64`, `type Point struct { ... }`, `type Reader interface { ... }`.",
    ),
    (
        "var",
        "Declares a variable: `var count int`, `var name = \"x\"`. Inside a function, `:=` is the short form.",
    ),
];

const C: &[(&str, &str)] = &[
    (
        "NULL",
        "A null pointer constant: a pointer that points at nothing. Defined in `<stddef.h>`.",
    ),
    (
        "auto",
        "The default storage class of local variables; rarely written. C23 also lets it deduce a type.",
    ),
    ("break", "Leaves the innermost loop or `switch`."),
    (
        "case",
        "One value to compare in a `switch`. Execution runs on into the next `case` unless it meets `break`.",
    ),
    (
        "char",
        "A one-byte integer type that holds a character. Whether it is signed depends on the platform.",
    ),
    (
        "const",
        "Says a value must not be changed through this name: `const int max = 10;`, `const char *text`.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "default",
        "The branch of a `switch` that runs when no `case` matched.",
    ),
    (
        "do",
        "A loop that runs its body first and tests after: `do { ... } while (condition);`.",
    ),
    (
        "double",
        "A double-precision floating-point type, usually 64 bits.",
    ),
    (
        "else",
        "The branch of an `if` that runs when its condition was false.",
    ),
    (
        "enum",
        "Declares named integer constants: `enum color { RED, GREEN };`.",
    ),
    (
        "extern",
        "Declares something defined in another file, without defining it here: `extern int count;`.",
    ),
    (
        "float",
        "A single-precision floating-point type, usually 32 bits.",
    ),
    (
        "for",
        "A loop with a start, a condition and a step: `for (int i = 0; i < n; i++)`.",
    ),
    ("goto", "Jumps to a label in the same function."),
    (
        "if",
        "Runs a statement or block when its condition is not zero.",
    ),
    (
        "inline",
        "Suggests that calls of the function be replaced by its body.",
    ),
    (
        "int",
        "The basic integer type, at least 16 bits and usually 32.",
    ),
    (
        "long",
        "An integer type of at least 32 bits. `long long` has at least 64.",
    ),
    (
        "register",
        "Suggests keeping a variable in a CPU register. Its address can't be taken. Compilers mostly ignore it.",
    ),
    (
        "restrict",
        "Promises that, in this scope, the memory is reached only through this pointer, which lets the compiler optimise.",
    ),
    (
        "return",
        "Ends the function and gives a value back to the caller.",
    ),
    ("short", "An integer type of at least 16 bits."),
    (
        "signed",
        "Makes an integer type able to hold negative values. The default, except possibly for `char`.",
    ),
    (
        "sizeof",
        "The size of a type or an object in bytes, as a `size_t`: `sizeof(int)`, `sizeof buffer`.",
    ),
    (
        "static",
        "For a local variable: it keeps its value between calls. For a function or a global: it is visible in this file only.",
    ),
    (
        "struct",
        "Declares a type made of members laid out one after another: `struct point { int x; int y; };`.",
    ),
    (
        "switch",
        "Jumps to the `case` equal to an integer value, or to `default`.",
    ),
    (
        "typedef",
        "Gives a type another name: `typedef unsigned long ulong;`.",
    ),
    (
        "union",
        "Declares a type whose members share one piece of memory; it holds one of them at a time.",
    ),
    (
        "unsigned",
        "Makes an integer type hold only non-negative values, doubling its upper limit. Its arithmetic wraps around.",
    ),
    (
        "void",
        "No value: a function that returns nothing, or takes no parameters (`int f(void)`). `void *` is a pointer to any type.",
    ),
    (
        "volatile",
        "Says a variable may change outside the program's control (hardware, a signal handler), so every read and write must really happen.",
    ),
    (
        "while",
        "Loops while its condition is not zero: `while (condition) { ... }`.",
    ),
];

const CPP: &[(&str, &str)] = &[
    (
        "alignas",
        "Sets the alignment of a variable or a type: `alignas(16) float data[4];`.",
    ),
    ("alignof", "The alignment a type needs, in bytes."),
    (
        "auto",
        "Lets the compiler deduce a variable's type from its initialiser: `auto it = items.begin();`. Also deduces a function's return type.",
    ),
    (
        "bool",
        "The boolean type, with the values `true` and `false`.",
    ),
    (
        "catch",
        "Handles an exception thrown in the `try` block: `catch (const std::exception& e)`. `catch (...)` catches anything.",
    ),
    (
        "class",
        "Declares a class. Its members are private unless said otherwise; in a `struct` they are public.",
    ),
    (
        "co_await",
        "In a coroutine, suspends until the awaited operation is done, and gives its result.",
    ),
    ("co_return", "Ends a coroutine, with or without a result."),
    (
        "co_yield",
        "In a coroutine, hands a value to the caller and suspends.",
    ),
    (
        "concept",
        "Names a set of requirements on template arguments: `template<typename T> concept Number = std::is_arithmetic_v<T>;`.",
    ),
    (
        "const_cast",
        "Adds or removes `const` on a pointer or a reference. Changing an object that really is const is undefined behaviour.",
    ),
    (
        "consteval",
        "Declares a function that must be evaluated at compile time.",
    ),
    (
        "constexpr",
        "Says a value or a function can be evaluated at compile time.",
    ),
    (
        "constinit",
        "Requires a static variable to be initialised at compile time. Unlike `constexpr`, the variable can change later.",
    ),
    (
        "decltype",
        "The type of an expression: `decltype(a + b) sum = a + b;`.",
    ),
    (
        "delete",
        "Destroys an object made with `new` and frees its memory; use `delete[]` for arrays. `= delete` forbids a function.",
    ),
    (
        "dynamic_cast",
        "Converts a pointer or reference down a class hierarchy, checked at run time: a wrong pointer cast gives `nullptr`.",
    ),
    (
        "explicit",
        "Forbids a constructor or a conversion operator from being used for implicit conversions.",
    ),
    (
        "export",
        "Makes a declaration available to code that imports this module (C++20 modules).",
    ),
    ("false", "The boolean false."),
    (
        "final",
        "Forbids deriving from a class, or overriding a virtual function, any further.",
    ),
    (
        "friend",
        "Gives a function or another class access to this class's private and protected members.",
    ),
    (
        "mutable",
        "Lets a member be changed in a `const` object, or lets a lambda change what it captured by copy.",
    ),
    (
        "namespace",
        "Groups names to avoid clashes: `namespace app { ... }`, used as `app::name`.",
    ),
    (
        "new",
        "Creates an object on the heap and gives a pointer to it. Prefer `std::make_unique` or `std::make_shared`.",
    ),
    (
        "noexcept",
        "Promises a function throws no exception; breaking the promise ends the program. Also an operator that tests it.",
    ),
    (
        "nullptr",
        "The null pointer, of its own type `std::nullptr_t`. Use it in place of `NULL` or `0`.",
    ),
    (
        "operator",
        "Defines what an operator does for a type: `Point operator+(const Point& other) const;`.",
    ),
    (
        "override",
        "Says a member function overrides a virtual one of a base class; an error when it doesn't.",
    ),
    (
        "private",
        "Members visible only inside the class and to its friends. The default in a `class`.",
    ),
    (
        "protected",
        "Members visible inside the class, to its friends and to derived classes.",
    ),
    (
        "public",
        "Members visible everywhere. The default in a `struct`.",
    ),
    (
        "reinterpret_cast",
        "Treats a value's bits as another type, such as one pointer type as another. Rarely safe.",
    ),
    (
        "requires",
        "States the constraints on a template, or tests whether an expression is valid: `requires std::integral<T>`.",
    ),
    (
        "static_assert",
        "Checks a condition at compile time, and stops the build with a message when it is false.",
    ),
    (
        "static_cast",
        "A conversion checked at compile time: between numeric types, or up and down a class hierarchy with no run-time check.",
    ),
    (
        "template",
        "Declares a template: a class, function or variable written once for many types: `template<typename T> T max(T a, T b);`.",
    ),
    (
        "this",
        "A pointer to the object a member function was called on.",
    ),
    (
        "thread_local",
        "Gives each thread its own copy of a variable.",
    ),
    (
        "throw",
        "Throws an exception; the nearest matching `catch` handles it. Alone, in a `catch`, it throws the current one again.",
    ),
    ("true", "The boolean true."),
    (
        "try",
        "Starts a block whose exceptions the `catch` blocks after it handle.",
    ),
    (
        "typeid",
        "Gives run-time information about a type or an expression's type, as a `std::type_info`.",
    ),
    (
        "typename",
        "Introduces a type parameter of a template, or says that a name depending on one is a type.",
    ),
    (
        "using",
        "Declares a type alias (`using Id = unsigned long;`), brings a name into scope (`using std::string;`) or a whole namespace.",
    ),
    (
        "virtual",
        "Makes a member function overridable in derived classes, chosen at run time by the object's real type.",
    ),
];

const CSHARP: &[(&str, &str)] = &[
    (
        "abstract",
        "Marks a class that can't be instantiated, or a member that derived classes must implement.",
    ),
    (
        "as",
        "Converts to a reference or nullable type, giving `null` when the conversion fails, where a cast would throw.",
    ),
    (
        "async",
        "Marks a method that may use `await`. It returns a `Task`, a `Task<T>` or `void`, and runs synchronously until its first unfinished await.",
    ),
    (
        "await",
        "Waits for a task without blocking the thread, and gives its result. Allowed in `async` methods.",
    ),
    (
        "base",
        "The base class: `base.Method()` calls its method, `: base(args)` calls its constructor.",
    ),
    (
        "bool",
        "The boolean type, `System.Boolean`: `true` or `false`.",
    ),
    ("break", "Leaves the innermost loop or `switch` section."),
    ("byte", "An unsigned 8-bit integer: 0 to 255."),
    (
        "case",
        "One label of a `switch`. A section can't run on into the next one.",
    ),
    (
        "catch",
        "Handles an exception thrown in the `try` block: `catch (IOException e)`. `when` adds a filter.",
    ),
    ("char", "One UTF-16 code unit."),
    (
        "checked",
        "Makes integer overflow throw `OverflowException` in a block or an expression.",
    ),
    (
        "class",
        "Declares a reference type: its variables hold references to objects on the heap.",
    ),
    (
        "const",
        "A compile-time constant, copied into the code that uses it.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "decimal",
        "A 128-bit decimal number with 28 to 29 digits, for money and other exact decimal values.",
    ),
    (
        "default",
        "The branch of a `switch` that runs when nothing matched. `default(T)`, or `default` alone, is a type's default value.",
    ),
    (
        "delegate",
        "Declares a type that refers to methods of one signature: `delegate int Compare(int a, int b);`.",
    ),
    (
        "do",
        "A loop that runs its body first and tests after: `do { ... } while (condition);`.",
    ),
    ("double", "A 64-bit floating-point number."),
    (
        "else",
        "The branch of an `if` that runs when its condition was false.",
    ),
    (
        "enum",
        "Declares a set of named integer constants: `enum Color { Red, Green }`.",
    ),
    (
        "event",
        "Declares a member that other objects subscribe to with `+=`; only the declaring type can raise it.",
    ),
    (
        "explicit",
        "Declares a conversion operator that needs a cast.",
    ),
    (
        "extern",
        "Declares a method implemented outside the code, usually in a native library through `DllImport`.",
    ),
    ("false", "The boolean false."),
    (
        "finally",
        "A block that always runs after `try`, whether or not an exception was thrown.",
    ),
    (
        "fixed",
        "Pins an object so the garbage collector won't move it while a pointer to it is in use. Needs `unsafe`.",
    ),
    ("float", "A 32-bit floating-point number."),
    (
        "for",
        "A loop with a start, a condition and a step: `for (int i = 0; i < n; i++)`.",
    ),
    (
        "foreach",
        "Loops over the items of a collection: `foreach (var item in items)`.",
    ),
    (
        "get",
        "The accessor that runs when a property or an indexer is read.",
    ),
    (
        "goto",
        "Jumps to a label, or to another `case` of a `switch`.",
    ),
    ("if", "Runs a statement or block when a condition is true."),
    (
        "implicit",
        "Declares a conversion operator that needs no cast.",
    ),
    (
        "in",
        "In `foreach`, separates the variable from the collection. On a parameter, passes by read-only reference.",
    ),
    (
        "init",
        "A property accessor that can be used only while the object is being created.",
    ),
    ("int", "A signed 32-bit integer, `System.Int32`."),
    (
        "interface",
        "Declares a contract of members that a class or struct implements.",
    ),
    ("internal", "Visible only inside the same assembly."),
    (
        "is",
        "Tests whether a value has a type or fits a pattern: `if (shape is Circle c)`, `if (x is null)`.",
    ),
    (
        "lock",
        "Lets only one thread at a time run a block, by holding the lock of an object.",
    ),
    ("long", "A signed 64-bit integer."),
    (
        "namespace",
        "Groups types under a name: `namespace App.Models;`.",
    ),
    (
        "new",
        "Creates an object or an array. As a modifier, it hides an inherited member.",
    ),
    ("null", "A reference that points at no object."),
    ("object", "The base type of every type, `System.Object`."),
    (
        "operator",
        "Defines what an operator does for a type: `public static Point operator +(Point a, Point b)`.",
    ),
    (
        "out",
        "A parameter the method must assign before it returns; the caller passes a variable by reference: `int.TryParse(text, out var n)`.",
    ),
    (
        "override",
        "Replaces a `virtual` or `abstract` member of the base class.",
    ),
    (
        "params",
        "Lets a method take any number of arguments as one array: `Sum(params int[] values)`.",
    ),
    (
        "partial",
        "Splits the definition of a type or a method over several files.",
    ),
    (
        "private",
        "Visible only inside the containing type. The default for members.",
    ),
    (
        "protected",
        "Visible inside the type and in types derived from it.",
    ),
    ("public", "Visible everywhere."),
    (
        "readonly",
        "A field that can be assigned only where it is declared or in a constructor.",
    ),
    (
        "record",
        "Declares a type whose equality compares its values, with concise syntax for immutable data: `record Point(int X, int Y);`.",
    ),
    (
        "ref",
        "Passes or returns a variable by reference, so the method can change the caller's variable.",
    ),
    (
        "return",
        "Ends the method and gives a value back to the caller.",
    ),
    ("sbyte", "A signed 8-bit integer: -128 to 127."),
    (
        "sealed",
        "Forbids deriving from a class, or overriding a member any further.",
    ),
    (
        "set",
        "The accessor that runs when a property or an indexer is assigned; the new value is `value`.",
    ),
    ("short", "A signed 16-bit integer."),
    ("sizeof", "The size of an unmanaged type in bytes."),
    (
        "stackalloc",
        "Allocates a block of memory on the stack, freed when the method returns.",
    ),
    (
        "static",
        "A member of the type itself, not of an instance. A `static class` has only static members.",
    ),
    (
        "string",
        "A sequence of characters that can't be changed, `System.String`.",
    ),
    (
        "struct",
        "Declares a value type: its variables hold the data itself, and assigning copies it.",
    ),
    (
        "switch",
        "Picks a section by a value or a pattern. As an expression: `x switch { 1 => \"one\", _ => \"other\" }`.",
    ),
    (
        "this",
        "The current instance. `this(args)` calls another constructor of the same type.",
    ),
    (
        "throw",
        "Throws an exception: `throw new ArgumentException(\"bad\");`. Alone, in a `catch`, it throws the current one again.",
    ),
    ("true", "The boolean true."),
    (
        "try",
        "Starts a block whose exceptions the `catch` blocks after it handle, with an optional `finally`.",
    ),
    (
        "typeof",
        "Gives the `System.Type` of a type: `typeof(string)`.",
    ),
    ("uint", "An unsigned 32-bit integer."),
    ("ulong", "An unsigned 64-bit integer."),
    (
        "unchecked",
        "Lets integer overflow wrap around without an exception, in a block or an expression.",
    ),
    (
        "unsafe",
        "Allows pointers and other code the runtime can't verify.",
    ),
    ("ushort", "An unsigned 16-bit integer."),
    (
        "using",
        "Imports a namespace (`using System.IO;`), or disposes an object at the end of a block: `using var file = File.OpenRead(path);`.",
    ),
    (
        "var",
        "Lets the compiler deduce a local variable's type from its initialiser. The variable is still strongly typed.",
    ),
    (
        "virtual",
        "Lets derived classes replace a member with `override`.",
    ),
    ("void", "A method that returns nothing."),
    (
        "volatile",
        "Says a field may be changed by several threads, so every read and write must really happen.",
    ),
    (
        "when",
        "Adds a condition to a `catch` or to a `switch` case: `case int n when n > 0:`.",
    ),
    (
        "where",
        "Constrains a generic type parameter (`where T : class, new()`). Also filters in a LINQ query.",
    ),
    ("while", "Loops while its condition is true."),
    (
        "yield",
        "In an iterator, `yield return` hands the next item to the caller and pauses; `yield break` ends it.",
    ),
];

const JAVA: &[(&str, &str)] = &[
    (
        "abstract",
        "Marks a class that can't be instantiated, or a method that subclasses must implement.",
    ),
    (
        "assert",
        "Throws `AssertionError` when its condition is false. Checked only when the JVM runs with `-ea`.",
    ),
    (
        "boolean",
        "The primitive type with the values `true` and `false`.",
    ),
    (
        "break",
        "Leaves the innermost loop or `switch`. With a label it leaves the labelled statement.",
    ),
    ("byte", "A signed 8-bit integer: -128 to 127."),
    (
        "case",
        "One label of a `switch`. With `:` execution runs on into the next case unless it meets `break`; with `->` it doesn't.",
    ),
    (
        "catch",
        "Handles an exception thrown in the `try` block: `catch (IOException e)`. One clause can name several types with `|`.",
    ),
    ("char", "One UTF-16 code unit."),
    (
        "class",
        "Declares a class. Its variables hold references to objects.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "default",
        "The branch of a `switch` that runs when nothing matched. In an interface, a method with a body.",
    ),
    (
        "do",
        "A loop that runs its body first and tests after: `do { ... } while (condition);`.",
    ),
    ("double", "A 64-bit floating-point number."),
    (
        "else",
        "The branch of an `if` that runs when its condition was false.",
    ),
    (
        "enum",
        "Declares a type with a fixed set of instances: `enum Color { RED, GREEN }`. It can have fields and methods.",
    ),
    (
        "extends",
        "Names the class this class inherits from, or the interfaces an interface extends. In generics, an upper bound: `<T extends Number>`.",
    ),
    ("false", "The boolean false."),
    (
        "final",
        "A variable that is assigned once, a method that can't be overridden, or a class that can't be extended.",
    ),
    (
        "finally",
        "A block that always runs after `try`, whether or not an exception was thrown.",
    ),
    ("float", "A 32-bit floating-point number."),
    (
        "for",
        "A loop: `for (int i = 0; i < n; i++)`, or over a collection or an array: `for (String s : items)`.",
    ),
    ("if", "Runs a statement or block when a condition is true."),
    (
        "implements",
        "Names the interfaces a class provides: `class Circle implements Shape`.",
    ),
    (
        "import",
        "Lets a type be used by its short name: `import java.util.List;`. `import static` does it for static members.",
    ),
    (
        "instanceof",
        "Tests whether an object is of a type, and can bind it: `if (obj instanceof String s)`.",
    ),
    ("int", "A signed 32-bit integer."),
    (
        "interface",
        "Declares a contract of methods that classes implement. A class can implement several.",
    ),
    ("long", "A signed 64-bit integer; its literals end in `L`."),
    (
        "native",
        "A method implemented in native code, through JNI.",
    ),
    ("new", "Creates an object or an array: `new ArrayList<>()`."),
    (
        "null",
        "A reference that points at no object. Using it as an object throws `NullPointerException`.",
    ),
    (
        "package",
        "Names the package this file's types belong to: `package com.example.app;`.",
    ),
    (
        "permits",
        "Lists the classes allowed to extend a `sealed` class or interface.",
    ),
    ("private", "Visible only inside the class."),
    (
        "protected",
        "Visible in the same package and in subclasses.",
    ),
    ("public", "Visible everywhere."),
    (
        "record",
        "Declares an immutable data class with its constructor, accessors, `equals`, `hashCode` and `toString` generated: `record Point(int x, int y) {}`.",
    ),
    (
        "return",
        "Ends the method and gives a value back to the caller.",
    ),
    (
        "sealed",
        "Restricts which classes may extend a class or implement an interface, named after `permits`.",
    ),
    ("short", "A signed 16-bit integer."),
    (
        "static",
        "A member of the class itself, not of an instance.",
    ),
    (
        "super",
        "The parent class: `super(args)` calls its constructor, `super.method()` its method. In generics, a lower bound: `<? super T>`.",
    ),
    (
        "switch",
        "Picks a branch by a value: an integer, a string, an enum or, in newer versions, a pattern. With `->` it can be an expression.",
    ),
    (
        "synchronized",
        "Lets only one thread at a time run a method or a block, by holding an object's monitor.",
    ),
    (
        "this",
        "The current object. `this(args)` calls another constructor of the same class.",
    ),
    (
        "throw",
        "Throws an exception: `throw new IllegalArgumentException(\"bad\");`.",
    ),
    (
        "throws",
        "Lists the checked exceptions a method may throw; its callers must handle or declare them.",
    ),
    (
        "transient",
        "A field that is left out when the object is serialised.",
    ),
    ("true", "The boolean true."),
    (
        "try",
        "Starts a block whose exceptions the `catch` blocks after it handle. `try (resource)` closes the resource at the end.",
    ),
    (
        "var",
        "Lets the compiler deduce a local variable's type from its initialiser.",
    ),
    ("void", "A method that returns nothing."),
    (
        "volatile",
        "A field whose reads and writes are seen by all threads at once, never from a thread's cached copy.",
    ),
    ("while", "Loops while its condition is true."),
    (
        "yield",
        "Gives the value of a `switch` expression's block: `yield result;`.",
    ),
];

const SHELL: &[(&str, &str)] = &[
    (
        "alias",
        "Gives a command line another name: `alias ll='ls -l'`.",
    ),
    ("break", "Leaves the innermost loop. `break 2` leaves two."),
    (
        "case",
        "Matches a word against patterns and runs the first that fits: `case \"$x\" in a) ... ;; *) ... ;; esac`.",
    ),
    (
        "cd",
        "Changes the shell's current folder. `cd -` goes back to the one before.",
    ),
    (
        "continue",
        "Skips the rest of this loop iteration and starts the next one.",
    ),
    (
        "declare",
        "Declares a variable with attributes (bash): `-i` integer, `-a` array, `-A` associative array, `-r` read-only, `-x` exported.",
    ),
    ("do", "Opens the body of a `for`, `while` or `until` loop."),
    ("done", "Closes the body of a loop."),
    (
        "echo",
        "Prints its arguments and a line break. `printf` is more predictable for anything but plain text.",
    ),
    (
        "elif",
        "Another condition in an `if`, tested only when the ones before it failed.",
    ),
    (
        "else",
        "The branch of an `if` that runs when no condition succeeded.",
    ),
    ("esac", "Closes a `case` statement."),
    (
        "eval",
        "Runs its arguments as a command line, after one more round of expansion. Dangerous with text you don't control.",
    ),
    (
        "exec",
        "Replaces the shell with a command, which keeps the same process. With no command, it applies redirections to the shell itself.",
    ),
    (
        "exit",
        "Ends the shell or the script with a status: 0 for success, another number for failure.",
    ),
    (
        "export",
        "Passes a variable to the programs the shell starts: `export PATH=\"$HOME/bin:$PATH\"`.",
    ),
    ("fi", "Closes an `if` statement."),
    (
        "for",
        "Loops over a list of words: `for f in *.txt; do ... done`. Bash also has `for ((i = 0; i < n; i++))`.",
    ),
    (
        "function",
        "Declares a function (bash): `function name { ... }`. The portable form is `name() { ... }`.",
    ),
    (
        "if",
        "Runs commands when a command succeeds, which means it exits with status 0: `if grep -q x file; then ... fi`.",
    ),
    (
        "in",
        "Separates the variable from the list in a `for` loop, and the word from the patterns in a `case`.",
    ),
    (
        "local",
        "Declares a variable visible only inside the current function.",
    ),
    (
        "read",
        "Reads a line of input into variables: `read -r line`. `-r` keeps backslashes as they are.",
    ),
    (
        "readonly",
        "Makes a variable unchangeable for the rest of the shell's life.",
    ),
    (
        "return",
        "Ends a function with a status, which the caller reads in `$?`.",
    ),
    (
        "select",
        "Prints a numbered menu of words and loops while the user picks from it (bash).",
    ),
    (
        "set",
        "Sets shell options or the positional parameters. `set -e` stops the script at a failing command, `set -u` at an unset variable, `set -x` prints each command.",
    ),
    (
        "shift",
        "Drops the first positional parameter, so `$2` becomes `$1`.",
    ),
    (
        "source",
        "Runs a file in the current shell, so its variables and functions stay. The portable form is `.`.",
    ),
    (
        "test",
        "Evaluates a condition and exits with 0 when it is true: `test -f file`. `[ -f file ]` is the same command.",
    ),
    (
        "then",
        "Follows the condition of an `if` or `elif` and opens its commands.",
    ),
    (
        "trap",
        "Runs a command when the shell gets a signal or exits: `trap 'rm -f \"$tmp\"' EXIT`.",
    ),
    ("unset", "Removes a variable or a function."),
    (
        "until",
        "Loops until a command succeeds: `until ping -c1 host; do sleep 1; done`.",
    ),
    (
        "while",
        "Loops while a command succeeds: `while read -r line; do ... done < file`.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Language; 11] = [
        Language::Luau,
        Language::Python,
        Language::JavaScript,
        Language::TypeScript,
        Language::Rust,
        Language::Go,
        Language::C,
        Language::Cpp,
        Language::CSharp,
        Language::Java,
        Language::Shell,
    ];

    /// Every note is a sentence about one keyword, and no table names a word twice.
    #[test]
    fn the_tables_are_well_formed() {
        let mut total = 0;
        for l in ALL {
            let own = l.tables()[0];
            assert!(own.len() >= 20, "{l:?}: {}", own.len());
            total += own.len();
            for (i, (word, note)) in own.iter().enumerate() {
                assert!(!word.is_empty() && !word.contains(' '), "{l:?}: {word:?}");
                assert!(
                    note.len() >= 15 && (note.ends_with('.') || note.ends_with("`.")),
                    "{l:?} {word}: {note:?}"
                );
                // Inline code is closed: an even number of backticks.
                assert_eq!(note.matches('`').count() % 2, 0, "{l:?} {word}: {note}");
                assert!(
                    own[..i].iter().all(|(w, _)| w != word),
                    "{l:?}: {word} is there twice"
                );
            }
            // In word order, so a missing or doubled keyword is easy to see in a diff.
            let mut sorted: Vec<&str> = own.iter().map(|(w, _)| *w).collect();
            sorted.sort_unstable();
            let written: Vec<&str> = own.iter().map(|(w, _)| *w).collect();
            assert_eq!(written, sorted, "{l:?} is not in order");
        }
        assert!(total >= 420, "{total} notes");
    }

    #[test]
    fn a_keyword_has_its_languages_note() {
        let py = Path::new("bot.py");
        let card = card(py, "async").unwrap();
        assert!(card.starts_with("`async` · Python keyword\n\n"), "{card}");
        assert!(card.contains("coroutine"), "{card}");
        assert!(super::card(py, "await").unwrap().contains("event loop"));
        // A name is not a keyword, and a keyword of another language is not one here.
        assert_eq!(super::card(py, "setup_hook"), None);
        assert_eq!(super::card(py, "function"), None);
        assert_eq!(super::card(Path::new("notes.txt"), "if"), None);
        // The same word says what it means in each language.
        let rust = super::card(Path::new("main.rs"), "async").unwrap();
        assert!(
            rust.contains("Rust keyword") && rust.contains("Future"),
            "{rust}"
        );
        let luau = super::card(Path::new("Main.server.luau"), "local").unwrap();
        assert!(luau.starts_with("`local` · Luau keyword"), "{luau}");
        // TypeScript has JavaScript's keywords and its own; C++ has C's.
        let ts = Language::of(Path::new("App.tsx")).unwrap();
        assert_eq!(ts, Language::TypeScript);
        assert!(ts.note("interface").is_some() && ts.note("await").is_some());
        assert!(Language::JavaScript.note("interface").is_none());
        let cpp = Language::of(Path::new("api.h")).unwrap();
        assert!(cpp.note("template").is_some() && cpp.note("sizeof").is_some());
        // C++'s `auto` deduces a type; C's does not.
        assert!(
            cpp.note("auto")
                .unwrap()
                .contains("deduce a variable's type")
        );
        assert!(Language::C.note("template").is_none());
        // Case matters: Python's `None` and Rust's `Self` are keywords, `none` is a name.
        assert!(Language::Python.note("None").is_some() && Language::Python.note("none").is_none());
        assert!(Language::Rust.note("Self").is_some() && Language::Rust.note("self").is_some());
        let sh = super::card(Path::new("run.sh"), "trap").unwrap();
        assert!(
            sh.starts_with("`trap` · shell keyword or built-in command"),
            "{sh}"
        );
    }

    /// The built-in names for completion: none twice, none a keyword of its language, and no
    /// hover note for them (a hover on `print` shows nothing without a server).
    #[test]
    fn the_builtins_are_not_keywords() {
        for (file, min) in [("a.py", 30), ("a.luau", 30), ("a.js", 20), ("a.ts", 20)] {
            let path = Path::new(file);
            let list = builtins_of_file(path);
            assert!(list.len() >= min, "{file}: {}", list.len());
            let keywords = of_file(path);
            for (i, (name, _)) in list.iter().enumerate() {
                assert!(!keywords.contains(name), "{file}: {name} is a keyword");
                assert!(
                    list[..i].iter().all(|(n, _)| n != name),
                    "{file}: {name} twice"
                );
                assert_eq!(card(path, name), None, "{file}: {name}");
            }
        }
        let py = builtins_of_file(Path::new("a.py"));
        assert!(
            py.contains(&("print", Builtin::Function)) && py.contains(&("len", Builtin::Function))
        );
        assert!(builtins_of_file(Path::new("a.rs")).is_empty());
        assert!(builtins_of_file(Path::new("notes.txt")).is_empty());
    }
}
