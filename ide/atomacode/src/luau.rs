//! Luau tokenizer and highlighter (docs/ATOMACODE_DESIGN.md §3.6, §4.12).
//!
//! Adapted from rustudio's `src/script_editor.rs` tokenizer (same owner, MIT OR Apache-2.0).
//!
//! The lexer runs one line at a time ([`lex_line`]), carrying a [`LexState`] from each line
//! to the next, so the code view can re-lex from the first edited line instead of the
//! whole file (ADR 0006; research 0006 measured whole-file tokenizing at about 15 ms for
//! 100k lines).

use std::ops::Range;

use egui::FontId;
use egui::text::TextFormat;

use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tok {
    /// Identifiers, properties, whitespace, anything unclassified.
    Plain,
    Keyword,
    /// Strings: `'..'`, `".."`, long brackets `[[..]]` / `[==[..]==]`, and the literal
    /// text parts of backtick interpolated strings.
    Str,
    /// Numbers and `true` / `false` / `nil`.
    Num,
    /// `--` line comments and `--[[ ]]` / `--[==[ ]==]` block comments (italic).
    Comment,
    /// Function names at declaration (`function foo`, `local function foo`) and call sites
    /// (`foo(`, `obj:foo(`, `obj.foo(`).
    Function,
    /// Builtin globals, not after `.` or `:`.
    Builtin,
    /// Type names after `:` in annotations, after `::`, after `type X =`, and `@attributes`.
    Type,
    /// Operators, punctuation and the `{` `}` of backtick interpolation.
    Op,
    /// A grammar's token under an extension's colour theme (ADR 0020 decision 8): its own
    /// colour as `0xRRGGBB`, with [`Tok::ITALIC`] set for italics. The Luau lexer never
    /// gives it.
    Themed(u32),
}

impl Tok {
    /// The bit of a [`Tok::Themed`] value that says italics.
    pub const ITALIC: u32 = 1 << 24;
}

// §3.6 lists.
const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "for", "function", "if", "in", "local", "not",
    "or", "repeat", "return", "then", "until", "while", "continue", "export", "type",
];
const LITERALS: &[&str] = &["true", "false", "nil"];
const BUILTINS: &[&str] = &[
    "game",
    "workspace",
    "script",
    "self",
    "print",
    "warn",
    "error",
    "require",
    "task",
    "math",
    "string",
    "table",
    "typeof",
    "Instance",
    "Vector3",
    "CFrame",
    "Color3",
    "UDim2",
    "Enum",
    "pairs",
    "ipairs",
];

/// Where we are in a `type X<T> = Y` alias head.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Alias {
    #[default]
    None,
    /// Just saw the keyword `type`: the next identifier is the alias name.
    Name,
    /// Between the alias name and `=` (generic parameters).
    Head,
    /// Just saw `=`: the next identifier is the aliased type.
    AfterEq,
}

/// What the lexer carries from the end of one line to the start of the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LexState {
    /// Inside a long bracket that has not closed: (is a comment, number of `=`).
    long: Option<(bool, usize)>,
    /// Brace depth inside each open backtick interpolation, innermost last.
    interp: Vec<u32>,
    alias: Alias,
    after_function: bool,
    /// Inside a `"` or `'` string that a `\` (or `\z`) carried past the line break.
    quote: Option<u8>,
}

/// Scans a short string's body from `from` for its closing `quote`, skipping escapes.
/// Returns the index after the quote and `true`, or the line's end and `false`.
fn short_string(b: &[u8], from: usize, quote: u8) -> (usize, bool) {
    let mut i = from;
    while i < b.len() && b[i] != quote {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    if i < b.len() {
        (i + 1, true)
    } else {
        (b.len(), false)
    }
}

/// Whether an unclosed string body goes on to the next line: it ends with an escaping `\`,
/// or with `\z` and spaces (Luau skips the line break then).
fn continues(body: &[u8]) -> bool {
    let odd_before = |end: usize| {
        body[..end]
            .iter()
            .rev()
            .take_while(|&&c| c == b'\\')
            .count()
            % 2
            == 1
    };
    let n = body.len();
    if n > 0 && odd_before(n) {
        return true;
    }
    let t = body.trim_ascii_end();
    t.len() >= 2 && t.ends_with(b"z") && odd_before(t.len() - 1)
}

/// Appends a token, merging it into the previous one when the kind is the same.
fn push(out: &mut Vec<(Range<usize>, Tok)>, r: Range<usize>, t: Tok) {
    if r.is_empty() {
        return;
    }
    if let Some((last, lt)) = out.last_mut()
        && *lt == t
        && last.end == r.start
    {
        last.end = r.end;
        return;
    }
    out.push((r, t));
}

/// A long-bracket opener `[[` / `[==[` at `at`: (index after it, level).
fn long_open(b: &[u8], at: usize) -> Option<(usize, usize)> {
    if b.get(at) != Some(&b'[') {
        return None;
    }
    let mut j = at + 1;
    while b.get(j) == Some(&b'=') {
        j += 1;
    }
    (b.get(j) == Some(&b'[')).then_some((j + 1, j - at - 1))
}

/// The index after the closer `]]` / `]==]` of `level`, searching from `from`.
fn long_close(src: &str, from: usize, level: usize) -> Option<usize> {
    let close = format!("]{}]", "=".repeat(level));
    src[from..].find(&close).map(|p| from + p + close.len())
}

/// Scans backtick-string text from `from` (just after the opening backtick or a closing
/// interpolation `}`). Stops after the closing backtick, at the end of the line, or at an
/// interpolation `{`, which it emits as `Op` and opens on `interp`. Returns the next index.
fn backtick_text(
    b: &[u8],
    from: usize,
    out: &mut Vec<(Range<usize>, Tok)>,
    interp: &mut Vec<u32>,
) -> usize {
    let mut i = from;
    while i < b.len() && b[i] != b'`' && b[i] != b'{' {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    let i = i.min(b.len());
    match b.get(i) {
        Some(b'`') => {
            push(out, from..i + 1, Tok::Str);
            i + 1
        }
        Some(b'{') => {
            push(out, from..i, Tok::Str);
            push(out, i..i + 1, Tok::Op);
            interp.push(0);
            i + 1
        }
        _ => {
            push(out, from..i, Tok::Str);
            i
        }
    }
}

/// Lexes one line, given without its line break, starting from `state`. Appends coloured
/// byte ranges covering the whole line, in order and never splitting a UTF-8 character, to
/// `out`, and leaves in `state` what the next line starts from. Never panics.
///
/// Strings and backtick strings end at the end of their line, unless a `"` or `'` string
/// ends it with an escaping `\` or `\z`: then it goes on.
pub fn lex_line(src: &str, state: &mut LexState, out: &mut Vec<(Range<usize>, Tok)>) {
    let b = src.as_bytes();
    let mut i = 0;
    if let Some(q) = state.quote {
        let (end, closed) = short_string(b, 0, q);
        push(out, 0..end, Tok::Str);
        if !closed {
            if !continues(b) {
                state.quote = None;
            }
            return;
        }
        state.quote = None;
        i = end;
    }
    if let Some((comment, level)) = state.long {
        let kind = if comment { Tok::Comment } else { Tok::Str };
        match long_close(src, 0, level) {
            Some(end) => {
                push(out, 0..end, kind);
                state.long = None;
                i = end;
            }
            None => {
                push(out, 0..b.len(), kind);
                return;
            }
        }
    }
    while i < b.len() {
        let c = b[i];
        let start = i;

        // Comments and whitespace leave the "previous token" state alone.
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            i = match long_open(b, i + 2) {
                Some((from, level)) => long_close(src, from, level).unwrap_or_else(|| {
                    state.long = Some((true, level));
                    b.len()
                }),
                None => b.len(),
            };
            push(out, start..i, Tok::Comment);
            continue;
        }
        if c.is_ascii_whitespace() {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            push(out, start..i, Tok::Plain);
            continue;
        }

        let mut was_function_kw = false;
        if c == b'"' || c == b'\'' {
            let (end, closed) = short_string(b, i + 1, c);
            if !closed && continues(&b[i + 1..]) {
                state.quote = Some(c);
            }
            i = end;
            push(out, start..i, Tok::Str);
            state.alias = Alias::None;
        } else if c == b'`' {
            i = backtick_text(b, i + 1, out, &mut state.interp);
            // The opening backtick belongs to the first text part.
            if let Some((r, _)) = out.iter_mut().rev().find(|(r, _)| r.start == start + 1) {
                r.start = start;
            } else {
                push(out, start..start + 1, Tok::Str);
            }
            state.alias = Alias::None;
        } else if let Some((from, level)) = long_open(b, i) {
            i = long_close(src, from, level).unwrap_or_else(|| {
                state.long = Some((false, level));
                b.len()
            });
            push(out, start..i, Tok::Str);
            state.alias = Alias::None;
        } else if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let hex = src[start..].starts_with("0x") || src[start..].starts_with("0X");
            while i < b.len() {
                let d = b[i];
                let exp_sign = !hex
                    && (d == b'+' || d == b'-')
                    && i > start
                    && matches!(b[i - 1], b'e' | b'E');
                if d.is_ascii_alphanumeric() || d == b'.' || d == b'_' || exp_sign {
                    i += 1;
                } else {
                    break;
                }
            }
            push(out, start..i, Tok::Num);
            state.alias = Alias::None;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            let t = if KEYWORDS.contains(&word) {
                Tok::Keyword
            } else if LITERALS.contains(&word) {
                Tok::Num
            } else {
                classify_name(b, start, i, state.after_function, state.alias)
            };
            state.alias = match (state.alias, t) {
                (_, Tok::Keyword) if word == "type" => Alias::Name,
                (Alias::Name, Tok::Type) => Alias::Head,
                (Alias::Head, _) => Alias::Head,
                _ => Alias::None,
            };
            was_function_kw = word == "function";
            push(out, start..i, t);
        } else if c == b'@'
            && b.get(i + 1)
                .is_some_and(|d| d.is_ascii_alphabetic() || *d == b'_')
        {
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            push(out, start..i, Tok::Type);
            state.alias = Alias::None;
        } else if c.is_ascii_punctuation() {
            i += 1;
            match (c, state.interp.last_mut()) {
                (b'{', Some(depth)) => *depth += 1,
                (b'}', Some(0)) => {
                    push(out, start..i, Tok::Op);
                    state.interp.pop();
                    i = backtick_text(b, i, out, &mut state.interp);
                    state.alias = Alias::None;
                    state.after_function = false;
                    continue;
                }
                (b'}', Some(depth)) => *depth -= 1,
                _ => {}
            }
            push(out, start..i, Tok::Op);
            state.alias = match (state.alias, c) {
                (Alias::Head, b'=') => Alias::AfterEq,
                (Alias::Head, b'<' | b'>' | b',' | b'.') => Alias::Head,
                _ => Alias::None,
            };
        } else {
            // Anything else, including multi-byte UTF-8.
            i += 1;
            while i < b.len() && !src.is_char_boundary(i) {
                i += 1;
            }
            push(out, start..i, Tok::Plain);
        }
        state.after_function = was_function_kw;
    }
}

/// Splits Luau source into coloured byte ranges covering the whole input, in order,
/// never splitting a UTF-8 character. Must never panic, including on unterminated
/// strings and comments (strings run to the end of the line, long brackets to the end of
/// the file). Line breaks are `Plain`. The same lexer as [`lex_line`], run line by line.
/// The code view lexes per line; tests and the benchmarks use this whole-text form.
#[cfg(test)]
pub fn tokenize(src: &str) -> Vec<(Range<usize>, Tok)> {
    let mut out = Vec::new();
    let mut state = LexState::default();
    let mut line_toks = Vec::new();
    let mut at = 0;
    for line in src.split_inclusive('\n') {
        let content = line
            .strip_suffix('\n')
            .map_or(line, |l| l.strip_suffix('\r').unwrap_or(l));
        line_toks.clear();
        lex_line(content, &mut state, &mut line_toks);
        for (r, t) in line_toks.drain(..) {
            push(&mut out, at + r.start..at + r.end, t);
        }
        push(&mut out, at + content.len()..at + line.len(), Tok::Plain);
        at += line.len();
    }
    out
}

/// Kind of a non-keyword identifier at `start..end` of a line, from its neighbours.
fn classify_name(b: &[u8], start: usize, end: usize, after_function: bool, alias: Alias) -> Tok {
    let before = |k: usize| -> Option<u8> {
        b[..start]
            .iter()
            .rev()
            .filter(|c| !c.is_ascii_whitespace())
            .nth(k)
            .copied()
    };
    let next = b[end..]
        .iter()
        .find(|c| **c != b' ' && **c != b'\t')
        .copied();
    let p = before(0);
    let member = p == Some(b':') || (p == Some(b'.') && before(1) != Some(b'.'));
    let call = next == Some(b'(');
    if after_function {
        return Tok::Function;
    }
    if matches!(alias, Alias::Name | Alias::Head | Alias::AfterEq) {
        return Tok::Type;
    }
    if p == Some(b':') {
        if before(1) == Some(b':') {
            return Tok::Type;
        }
        // `obj:method(..)` / `obj:method "s"` / `obj:method {..}` versus `x: Type`.
        return match next {
            Some(b'(' | b'"' | b'\'' | b'`' | b'{') => Tok::Function,
            _ => Tok::Type,
        };
    }
    let word = std::str::from_utf8(&b[start..end]).unwrap_or("");
    if BUILTINS.contains(&word) && !member {
        Tok::Builtin
    } else if call {
        Tok::Function
    } else {
        Tok::Plain
    }
}

/// The §3.6 text format of a token: its colour, `line_height = Some(theme::code_line())`, and
/// italics for comments.
pub fn text_format(t: Tok, font: &FontId) -> TextFormat {
    TextFormat {
        font_id: font.clone(),
        color: colour(t),
        italics: match t {
            Tok::Themed(v) => v & Tok::ITALIC != 0,
            _ => t == Tok::Comment,
        },
        line_height: Some(theme::code_line()),
        ..Default::default()
    }
}

/// A token's colour (§3.6), through `theme::code`, so an extension's colour theme recolours
/// Luau too.
pub fn colour(t: Tok) -> egui::Color32 {
    use theme::Code;
    match t {
        Tok::Plain => theme::code(Code::Foreground),
        Tok::Keyword => theme::code(Code::Keyword),
        Tok::Str => theme::code(Code::Str),
        Tok::Num => theme::code(Code::Num),
        Tok::Comment => theme::code(Code::Comment),
        Tok::Function => theme::code(Code::Function),
        Tok::Builtin => theme::code(Code::Builtin),
        Tok::Type => theme::code(Code::Type),
        Tok::Op => theme::code(Code::Op),
        Tok::Themed(v) => egui::Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8),
    }
}

/// The whole text as one highlighted job, with no wrapping. Only the pre-ADR-0006 `TextEdit`
/// baseline in `bench.rs` uses this; the code view lays out one line at a time.
#[cfg(test)]
pub fn highlight(src: &str, font: FontId) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if src.is_empty() {
        // One empty section so the empty buffer still has a code-height row.
        job.append("", 0.0, text_format(Tok::Plain, &font));
    }
    for (r, t) in tokenize(src) {
        job.append(&src[r], 0.0, text_format(t, &font));
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kind of the token that contains the first occurrence of `needle` in `src`.
    fn kind(src: &str, needle: &str) -> Tok {
        let at = src.find(needle).expect("needle in source");
        let toks = tokenize(src);
        let (r, t) = toks.iter().find(|(r, _)| r.contains(&at)).unwrap();
        assert!(
            r.end >= at + needle.len(),
            "{needle:?} is split: token {:?} in {src:?}",
            &src[r.clone()]
        );
        *t
    }

    fn assert_covers(src: &str) {
        let toks = tokenize(src);
        let mut at = 0;
        for (r, _) in &toks {
            assert_eq!(r.start, at, "gap or overlap in {src:?}");
            assert!(r.end > r.start, "empty token in {src:?}");
            assert!(src.is_char_boundary(r.end), "split char in {src:?}");
            at = r.end;
        }
        assert_eq!(at, src.len(), "tokens stop early in {src:?}");
    }

    #[test]
    fn covers_input_without_splitting_chars() {
        for src in [
            "",
            "local x = 5 -- hi\nprint(\"a\")",
            "\"unterminated\nlocal",
            "'é\\",
            "\\",
            "--[[ never closed",
            "[==[ never closed",
            "`a {b {c} } é`",
            "`{",
            "}`}",
            "x = `{`{`{}`}`}`",
            "@",
            "1e-",
            "ü€😀 -- ÿ",
            "a\r\nb\rc\n",
        ] {
            assert_covers(src);
        }
        // Pseudo-random soup of the characters the tokenizer branches on.
        let alphabet: Vec<char> = "ab_1.e-+x\"'`{}[]=:@ \n\r\\é😀(),<>".chars().collect();
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..3000 {
            let len = (seed % 24) as usize;
            let mut s = String::new();
            for _ in 0..len {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                s.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
            }
            assert_covers(&s);
        }
    }

    #[test]
    fn classifies_basic_tokens() {
        let src = "local x = 5 -- hi\nprint(\"a\")";
        assert_eq!(kind(src, "local"), Tok::Keyword);
        assert_eq!(kind(src, "5"), Tok::Num);
        assert_eq!(kind(src, "-- hi"), Tok::Comment);
        assert_eq!(kind(src, "print"), Tok::Builtin);
        assert_eq!(kind(src, "\"a\""), Tok::Str);
        assert_eq!(kind(src, "("), Tok::Op);
        for lit in ["nil", "true", "false"] {
            assert_eq!(kind("x = nil or true or false", lit), Tok::Num);
        }
        assert_eq!(kind("x = 1e-5 + y", "1e-5"), Tok::Num);
        assert_eq!(kind("x = 0x1F - 2", "0x1F"), Tok::Num);
        assert_eq!(kind("x = 0x1F - 2", "-"), Tok::Op);
    }

    #[test]
    fn classifies_functions_and_builtins() {
        assert_eq!(kind("local function foo() end", "foo"), Tok::Function);
        assert_eq!(kind("function M.bar() end", "M"), Tok::Function);
        assert_eq!(kind("function M.bar() end", "bar"), Tok::Function);
        assert_eq!(kind("foo(1)", "foo"), Tok::Function);
        assert_eq!(kind("obj:baz(1)", "baz"), Tok::Function);
        assert_eq!(kind("obj:baz \"s\"", "baz"), Tok::Function);
        assert_eq!(kind("obj.print(x)", "print"), Tok::Function);
        assert_eq!(kind("obj.game", "game"), Tok::Plain);
        assert_eq!(kind("s = \"a\" .. game", "game"), Tok::Builtin);
        assert_eq!(kind("game:GetService(\"Players\")", "game"), Tok::Builtin);
        // The declared name may sit on the next line.
        assert_eq!(kind("local function\nlater()", "later"), Tok::Function);
    }

    #[test]
    fn classifies_types() {
        assert_eq!(kind("local n: number = 1", "number"), Tok::Type);
        assert_eq!(kind("local s = x :: string", "string"), Tok::Type);
        assert_eq!(kind("type Point = Vector", "Point"), Tok::Type);
        assert_eq!(kind("type Point = Vector", "Vector"), Tok::Type);
        assert_eq!(kind("export type Box<T> = Wrap", "T"), Tok::Type);
        assert_eq!(kind("export type Box<T> = Wrap", "Wrap"), Tok::Type);
        assert_eq!(kind("type Point = Vector\nlocal y = z", "z"), Tok::Plain);
        assert_eq!(kind("@native function f() end", "@native"), Tok::Type);
        assert_eq!(kind("@native function go() end", "go"), Tok::Function);
    }

    #[test]
    fn strings_comments_and_interpolation() {
        let src = "`a {x} b`";
        assert_eq!(kind(src, "`a "), Tok::Str);
        assert_eq!(kind(src, "{"), Tok::Op);
        assert_eq!(kind(src, "x"), Tok::Plain);
        assert_eq!(kind(src, "}"), Tok::Op);
        assert_eq!(kind(src, " b`"), Tok::Str);
        // Table braces inside an interpolation do not close it.
        let nested = "`{ {1} } tail`";
        assert_eq!(kind(nested, " tail`"), Tok::Str);
        assert_eq!(kind(nested, "1"), Tok::Num);
        // An interpolation may span lines; the string resumes after its `}`.
        let multi = "x = `a {f(\n1)} tail`";
        assert_eq!(kind(multi, "1"), Tok::Num);
        assert_eq!(kind(multi, " tail`"), Tok::Str);
        assert_eq!(kind("--[[ a\nb ]] x", "b ]]"), Tok::Comment);
        assert_eq!(kind("--[[ a\nb ]] x", " x"), Tok::Plain);
        assert_eq!(kind("s = [==[ a\n]] b ]==] y", "]] b ]==]"), Tok::Str);
        assert_eq!(kind("s = [==[ a\n]] b ]==] y", " y"), Tok::Plain);
        // An unterminated string stops at the end of its line.
        assert_eq!(kind("\"abc\nlocal", "local"), Tok::Keyword);
        assert_eq!(kind("'it\\'s' x", "'it\\'s'"), Tok::Str);
        // A `\` or `\z` at the line's end carries the string on; without one it ends there.
        let cont = "s = \"a\\\nb\" x";
        assert_eq!(kind(cont, "b\""), Tok::Str);
        assert_ne!(kind(cont, "x"), Tok::Str);
        let z = "s = 'a\\z  \n   b' y";
        assert_eq!(kind(z, "   b'"), Tok::Str);
        assert_ne!(kind(z, "y"), Tok::Str);
        let plain = "s = \"a\nb\" x";
        assert_ne!(kind(plain, "b"), Tok::Str, "no `\\`: the string ended");
        let even = "s = \"a\\\\\nb\" x";
        assert_ne!(
            kind(even, "b"),
            Tok::Str,
            "an escaped `\\` doesn't carry on"
        );
    }

    #[test]
    fn line_lexing_matches_whole_text() {
        // Lexing line by line, carrying the state, gives the same tokens as `tokenize`.
        let src = "local s = [[a\nb]] --[==[ c\nd ]==] x = `{f(\n2)} t`\nfunction\nname() end";
        let mut state = LexState::default();
        let mut joined = Vec::new();
        let mut at = 0;
        for line in src.split('\n') {
            let mut toks = Vec::new();
            lex_line(line, &mut state, &mut toks);
            for (r, t) in toks {
                push(&mut joined, at + r.start..at + r.end, t);
            }
            push(
                &mut joined,
                at + line.len()..at + line.len() + 1,
                Tok::Plain,
            );
            at += line.len() + 1;
        }
        joined.last_mut().unwrap().0.end -= 1; // no break after the last line
        if joined.last().unwrap().0.is_empty() {
            joined.pop();
        }
        assert_eq!(joined, tokenize(src));
        assert_eq!(state, LexState::default(), "everything closed");
    }

    #[test]
    fn text_format_follows_the_spec() {
        let font = theme::mono(theme::code_size());
        assert!(text_format(Tok::Comment, &font).italics);
        assert!(!text_format(Tok::Keyword, &font).italics);
        assert_eq!(text_format(Tok::Keyword, &font).color, theme::SYN_KEYWORD());
        // A grammar's token under a colour theme: its own colour, italic by its bit.
        let themed = text_format(Tok::Themed(0x10_20_30 | Tok::ITALIC), &font);
        assert_eq!(themed.color, egui::Color32::from_rgb(0x10, 0x20, 0x30));
        assert!(themed.italics && !text_format(Tok::Themed(0x10_20_30), &font).italics);
        assert_eq!(
            text_format(Tok::Plain, &font).line_height,
            Some(theme::code_line())
        );
        let job = highlight("-- c\nlocal x", font);
        assert_eq!(job.text, "-- c\nlocal x");
        assert!(job.wrap.max_width.is_infinite());
        assert_eq!(highlight("", theme::mono(14.0)).sections.len(), 1);
    }
}
