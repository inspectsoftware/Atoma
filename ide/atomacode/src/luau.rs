//! Luau tokenizer and highlighter (docs/ATOMACODE_DESIGN.md §3.6, §4.12).
//!
//! Adapted from rustudio's `src/script_editor.rs` tokenizer (same owner, MIT OR Apache-2.0).

use std::ops::Range;

use egui::FontId;
use egui::text::LayoutJob;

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
}

/// Splits Luau source into coloured byte ranges covering the whole input, in order,
/// never splitting a UTF-8 character. Must never panic, including on unterminated
/// strings and comments (they run to the end of the line, or of the file for long brackets).
pub fn tokenize(src: &str) -> Vec<(Range<usize>, Tok)> {
    let _ = src;
    todo!()
}

/// Builds the highlighted job: one section per token, `line_height = Some(theme::CODE_LINE)`,
/// italics for comments, colours from `theme::SYN_*`, no wrapping (`wrap.max_width = INFINITY`).
pub fn highlight(src: &str, font: FontId) -> LayoutJob {
    let _ = (src, font);
    todo!()
}
