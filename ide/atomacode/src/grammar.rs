//! Highlighting from VS Code grammars (ADR 0020 decision 7).
//!
//! Every call into the engine (`irosashi`) is in this module, so the engine can be replaced.
//! The engine tokenizes one line at a time from the state of the line before, as the Luau
//! lexer does, and the code view caches that state per line.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};

use egui::Color32;
use irosashi::{Highlighter, HighlighterBuilder, Session, StateStack, Theme, TokenizeOptions};
use serde_json::Value;

use crate::ext::{Extension, ThemeRef};
use crate::luau::Tok;
use crate::theme::Code;

/// Lines longer than this many bytes are drawn plain, as VS Code does; the code view holds
/// every lexer to it (B3).
pub(crate) const MAX_LINE: usize = 20_000;

/// The token classes as a theme in VS Code's format. Each colour stands for a `Tok`
/// (`CLASSES`), so the engine matches scopes the way VS Code does, and the real colours stay
/// in theme.rs, where Paper and Ink differ. A longer selector wins over a shorter one.
const CLASS_THEME: &str = r##"{
  "name": "atomacode-classes",
  "colors": { "editor.foreground": "#000000" },
  "tokenColors": [
    { "scope": ["meta.embedded", "meta.template.expression"],
      "settings": { "foreground": "#000000" } },
    { "scope": ["keyword", "storage", "entity.name.tag", "markup.heading", "entity.name.section",
                "keyword.operator.new", "keyword.operator.expression", "keyword.operator.cast",
                "keyword.operator.sizeof", "keyword.operator.alignof", "keyword.operator.typeid",
                "keyword.operator.instanceof", "keyword.operator.logical.python",
                "keyword.operator.wordlike"],
      "settings": { "foreground": "#000001" } },
    { "scope": ["string", "punctuation.definition.string", "markup.inline.raw", "markup.raw",
                "markup.fenced_code", "markup.underline.link", "markup.quote"],
      "settings": { "foreground": "#000002" } },
    { "scope": ["constant"], "settings": { "foreground": "#000003" } },
    { "scope": ["comment", "punctuation.definition.comment"],
      "settings": { "foreground": "#000004" } },
    { "scope": ["entity.name.function", "support.function", "variable.function",
                "meta.function-call.generic"],
      "settings": { "foreground": "#000005" } },
    { "scope": ["support", "variable.language", "entity.other.attribute-name",
                "support.type.property-name"],
      "settings": { "foreground": "#000006" } },
    { "scope": ["entity.name.type", "entity.name.class", "entity.name.namespace",
                "entity.name.scope-resolution", "entity.other.inherited-class", "support.type",
                "support.class", "storage.type.built-in", "storage.type.primitive",
                "storage.type.java", "storage.type.cs", "storage.type.numeric.go",
                "storage.type.string.go", "storage.type.boolean.go", "storage.type.byte.go",
                "storage.type.error.go", "storage.type.rune.go", "storage.type.uintptr.go"],
      "settings": { "foreground": "#000007" } },
    { "scope": ["keyword.operator", "punctuation", "meta.brace"],
      "settings": { "foreground": "#000008" } }
  ]
}"##;

/// What each colour of `CLASS_THEME` stands for, by its number.
const CLASSES: [Tok; 9] = [
    Tok::Plain,
    Tok::Keyword,
    Tok::Str,
    Tok::Num,
    Tok::Comment,
    Tok::Function,
    Tok::Builtin,
    Tok::Type,
    Tok::Op,
];

/// What installed extensions say about one language.
#[derive(Clone, Debug, PartialEq)]
pub struct Language {
    pub id: String,
    /// The line-comment token and the block-comment pair.
    pub comment: Option<String>,
    pub block_comment: Option<(String, String)>,
    /// Its grammar's name in the engine.
    grammar: Option<String>,
}

/// The languages and grammars of the installed extensions.
pub struct Grammars {
    engine: Highlighter,
    /// What token colours are matched against: the class theme, or a colour theme.
    theme: Arc<Theme>,
    /// `theme` is an extension's colour theme: tokens take its colours as they are.
    themed: bool,
    languages: Vec<Language>,
    /// File-name ending (`.rs`, `.d.ts`) to an index into `languages`.
    by_ending: HashMap<String, usize>,
    /// Whole file name to an index into `languages`.
    by_name: HashMap<String, usize>,
    /// Grammars that failed to load: each is reported once.
    failed: Mutex<(HashSet<String>, Vec<String>)>,
}

/// The lexer state between two lines.
pub type State = StateStack;

/// A tokenizer for one open file.
pub struct Lexer {
    session: Session,
    theme: Arc<Theme>,
    themed: bool,
    /// What each theme colour seen so far stands for, by the colour's id: a class, or under
    /// a colour theme the colour itself.
    classes: Vec<Option<Tok>>,
}

/// An extension's colour theme, loaded (ADR 0020 decision 8).
pub struct ColourTheme {
    engine: Arc<Theme>,
    /// The code view's colours it sets, for `theme::set_code_colours`.
    pub code: Vec<(Code, Color32)>,
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` as red, green, blue and alpha.
fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let digits: Option<Vec<u8>> = text
        .trim()
        .strip_prefix('#')?
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect();
    let d = digits?;
    let pair = |i: usize| d[i] * 16 + d[i + 1];
    match d.len() {
        3 => Some([d[0] * 17, d[1] * 17, d[2] * 17, 255]),
        4 => Some([d[0] * 17, d[1] * 17, d[2] * 17, d[3] * 17]),
        6 => Some([pair(0), pair(2), pair(4), 255]),
        8 => Some([pair(0), pair(2), pair(4), pair(6)]),
        _ => None,
    }
}

/// `over` laid on `under` by its alpha: themes give selections and bands that way.
fn blend(over: [u8; 4], under: Color32) -> Color32 {
    let a = u32::from(over[3]);
    let mix = |o: u8, u: u8| ((u32::from(o) * a + u32::from(u) * (255 - a)) / 255) as u8;
    Color32::from_rgb(
        mix(over[0], under.r()),
        mix(over[1], under.g()),
        mix(over[2], under.b()),
    )
}

/// A theme file with the files it includes: its `colors`, then its token rules, parents
/// first. Themes may hold comments and trailing commas.
fn read_theme(
    path: &Path,
    depth: usize,
) -> Result<(serde_json::Map<String, Value>, Vec<Value>), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if depth > 8 {
        return Err(format!("{name}: its includes nest too deeply"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{name}: can't read it: {e}"))?;
    let v: Value = serde_json::from_str(&crate::ext::strip_jsonc(&text))
        .map_err(|e| format!("{name}: {e}"))?;
    let (mut colors, mut rules) = match v["include"].as_str() {
        Some(rel) => {
            let parent = path
                .parent()
                .and_then(|dir| crate::ext::inside(dir, rel))
                .ok_or_else(|| format!("{name}: its include points outside the extension"))?;
            read_theme(&parent, depth + 1)?
        }
        None => Default::default(),
    };
    if let Some(c) = v["colors"].as_object() {
        colors.extend(c.clone());
    }
    match &v["tokenColors"] {
        Value::Array(list) => rules.extend(list.iter().cloned()),
        Value::String(_) => {
            return Err(format!(
                "{name}: its colours are in a .tmTheme file, which isn't supported"
            ));
        }
        _ => {}
    }
    Ok((colors, rules))
}

/// Loads an extension's colour theme: the rules the engine matches tokens against, and the
/// code view's own colours.
pub fn load_theme(theme: &ThemeRef) -> Result<ColourTheme, String> {
    let (mut colors, rules) = read_theme(&theme.path, 0)?;
    // Older themes give the default colours in a rule without a scope.
    if let Some(s) = rules
        .iter()
        .find(|r| r.get("scope").is_none())
        .map(|r| &r["settings"])
    {
        for (key, from) in [
            ("editor.foreground", "foreground"),
            ("editor.background", "background"),
        ] {
            if let (false, Some(c)) = (colors.contains_key(key), s[from].as_str()) {
                colors.insert(key.to_owned(), Value::String(c.to_owned()));
            }
        }
    }
    let json = serde_json::json!({
        "name": theme.label,
        "type": if theme.dark { "dark" } else { "light" },
        "colors": colors,
        "tokenColors": rules,
    });
    let engine = Theme::parse(&serde_json::to_vec(&json).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let colour = |key: &str| engine.colors().get(key).and_then(|c| parse_hex(c));
    let own = crate::theme::BG_CODE();
    let background = colour("editor.background").map(|c| blend(c, own));
    let under = background.unwrap_or(own);
    let mut code: Vec<(Code, Color32)> = background
        .map(|c| (Code::Background, c))
        .into_iter()
        .collect();
    for (key, slot) in [
        ("editor.foreground", Code::Foreground),
        ("editor.lineHighlightBackground", Code::CurrentLine),
        ("editor.selectionBackground", Code::Selection),
        ("editorLineNumber.foreground", Code::Gutter),
    ] {
        code.extend(colour(key).map(|c| (slot, blend(c, under))));
    }
    // AtomaCode's own token classes (Luau, and the language server's semantic colours) take
    // the theme's colour for a scope that stands for each class.
    for (scope, slot) in [
        ("keyword.control", Code::Keyword),
        ("string.quoted.double", Code::Str),
        ("constant.numeric", Code::Num),
        ("comment.line", Code::Comment),
        ("entity.name.function", Code::Function),
        ("support.function", Code::Builtin),
        ("entity.name.type", Code::Type),
        ("keyword.operator", Code::Op),
    ] {
        let found = engine.resolve(&["source", scope]).foreground;
        let rgba = found.and_then(|id| parse_hex(engine.color(id)));
        code.extend(rgba.map(|c| (slot, blend(c, under))));
    }
    Ok(ColourTheme {
        engine: Arc::new(engine),
        code,
    })
}

/// The name a grammar gets in the engine. The engine looks names up in lower case.
fn engine_name(scope: &str) -> String {
    scope.to_ascii_lowercase()
}

/// A grammar file's bytes for the engine, which reads `injectTo` from the grammar itself;
/// VS Code keeps it in `package.json`.
fn grammar_bytes(g: &crate::ext::Grammar) -> Result<Vec<u8>, String> {
    let bytes = match g.embedded {
        Some(text) => text.as_bytes().to_vec(),
        None => std::fs::read(&g.path).map_err(|e| format!("can't read it: {e}"))?,
    };
    #[derive(serde::Deserialize)]
    struct Probe {
        #[serde(rename = "scopeName")]
        _scope_name: String,
    }
    // Checked here, because one bad grammar would fail the engine's whole registry.
    serde_json::from_slice::<Probe>(&bytes).map_err(|e| {
        if g.path.extension().is_some_and(|x| x == "json") {
            e.to_string()
        } else {
            "only JSON grammars are supported".to_owned()
        }
    })?;
    if g.inject_to.is_empty() {
        return Ok(bytes);
    }
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    v["injectTo"] = serde_json::json!(g.inject_to);
    serde_json::to_vec(&v).map_err(|e| e.to_string())
}

impl Grammars {
    /// The registry for `extensions`. Problems come back as messages; a bad grammar is
    /// skipped on its own. With two claims on a language or a file type, the first
    /// extension wins. With `colour`, tokens take that colour theme's colours; without, one
    /// of AtomaCode's nine classes.
    pub fn new(extensions: &[Extension], colour: Option<&ColourTheme>) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut builder = HighlighterBuilder::without_bundled_assets();
        let mut names = HashSet::new();
        for (e, g) in extensions
            .iter()
            .flat_map(|e| e.grammars.iter().map(move |g| (e, g)))
        {
            let name = engine_name(&g.scope);
            if names.contains(&name) {
                continue;
            }
            let file = g.path.file_name().unwrap_or_default().to_string_lossy();
            match grammar_bytes(g) {
                Ok(bytes) => {
                    // The builder refuses only a name it already has, and `names` rules that out.
                    builder = builder
                        .grammar(&name, bytes)
                        .expect("grammar names are unique");
                    names.insert(name);
                }
                Err(err) => problems.push(format!("Extension {}: {file}: {err}", e.id)),
            }
        }
        let engine = builder.build().unwrap_or_else(|err| {
            problems.push(format!("Extension grammars couldn't be loaded: {err}"));
            names.clear();
            HighlighterBuilder::without_bundled_assets()
                .build()
                .expect("an empty registry builds")
        });

        let mut languages: Vec<Language> = Vec::new();
        let mut by_ending = HashMap::new();
        let mut by_name = HashMap::new();
        for e in extensions {
            for l in &e.languages {
                let i = match languages.iter().position(|x| x.id == l.id) {
                    Some(i) => i,
                    None => {
                        languages.push(Language {
                            id: l.id.clone(),
                            comment: None,
                            block_comment: None,
                            grammar: None,
                        });
                        languages.len() - 1
                    }
                };
                if languages[i].comment.is_none() {
                    languages[i].comment.clone_from(&l.comment);
                }
                if languages[i].block_comment.is_none() {
                    languages[i].block_comment.clone_from(&l.block_comment);
                }
                for x in &l.extensions {
                    by_ending.entry(x.clone()).or_insert(i);
                }
                for f in &l.filenames {
                    by_name.entry(f.clone()).or_insert(i);
                }
            }
        }
        // Across extensions the first one to colour a language wins. Inside one extension
        // the last grammar that names a language is its grammar, as in VS Code: its C++
        // extension names `cpp` twice, a grammar for macros and then the language's own.
        for e in extensions {
            let mut own: Vec<(usize, String)> = Vec::new();
            for g in &e.grammars {
                let name = engine_name(&g.scope);
                let at = g
                    .language
                    .as_ref()
                    .and_then(|id| languages.iter().position(|l| &l.id == id));
                if let Some(i) = at.filter(|_| names.contains(&name)) {
                    own.retain(|(j, _)| *j != i);
                    own.push((i, name));
                }
            }
            for (i, name) in own {
                if languages[i].grammar.is_none() {
                    languages[i].grammar = Some(name);
                }
            }
        }
        let theme = match colour {
            Some(c) => c.engine.clone(),
            None => Arc::new(Theme::parse(CLASS_THEME.as_bytes()).expect("the class theme parses")),
        };
        let grammars = Grammars {
            engine,
            theme,
            themed: colour.is_some(),
            languages,
            by_ending,
            by_name,
            failed: Mutex::default(),
        };
        (grammars, problems)
    }

    /// The language of a file, from its whole name, then from its longest known ending.
    pub fn language(&self, path: &Path) -> Option<&Language> {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        let i = self.by_name.get(&name).or_else(|| {
            name.match_indices('.')
                .find_map(|(dot, _)| self.by_ending.get(&name[dot..]))
        })?;
        self.languages.get(*i)
    }

    /// A tokenizer for `language`, when it has a grammar that loads.
    pub fn lexer(&self, language: &Language) -> Option<Lexer> {
        let name = language.grammar.as_ref()?;
        match self.engine.session(name) {
            Ok(session) => Some(Lexer {
                session,
                theme: self.theme.clone(),
                themed: self.themed,
                classes: Vec::new(),
            }),
            Err(e) => {
                let mut failed = self.failed.lock().unwrap_or_else(|p| p.into_inner());
                if failed.0.insert(name.clone()) {
                    failed.1.push(format!(
                        "The {} grammar couldn't be loaded: {e}",
                        language.id
                    ));
                }
                None
            }
        }
    }

    /// Grammar failures since the last call, for Output.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut self.failed.lock().unwrap_or_else(|p| p.into_inner()).1)
    }
}

impl Lexer {
    /// The state before the first line.
    pub fn initial(&self) -> State {
        self.session.initial_state()
    }

    /// Tokenizes one line (without its line break) from `state`. `out` gets spans that cover
    /// the whole line, in order. Returns the state the next line starts from.
    pub fn line(
        &mut self,
        text: &str,
        state: &State,
        first: bool,
        out: &mut Vec<(Range<usize>, Tok)>,
    ) -> State {
        let options = TokenizeOptions {
            max_line_length: Some(MAX_LINE),
        };
        let result = self.session.tokenize_line(text, state, first, options);
        let mut at = 0;
        let mut push = |end: usize, class: Tok, at: &mut usize| {
            match out.last_mut() {
                Some((range, c)) if *c == class => range.end = end,
                _ => out.push((*at..end, class)),
            }
            *at = end;
        };
        for t in &result.tokens {
            let end = t.end.min(text.len());
            // The engine's ends are byte offsets in order; anything else is skipped, never
            // sliced.
            if end > at && text.is_char_boundary(end) {
                let class = self.class(t.scopes);
                push(end, class, &mut at);
            }
        }
        if at < text.len() {
            push(text.len(), Tok::Plain, &mut at);
        }
        result.state
    }

    fn class(&mut self, scopes: irosashi::ScopeListId) -> Tok {
        let style = self.session.style(&self.theme, scopes);
        let Some(colour) = style.color else {
            return Tok::Plain;
        };
        let i = colour.as_u32() as usize;
        if self.classes.len() <= i {
            self.classes.resize(i + 1, None);
        }
        let themed = self.themed;
        let known = *self.classes[i].get_or_insert_with(|| {
            let hex = self.theme.color(colour);
            if themed {
                parse_hex(hex).map_or(Tok::Plain, |c| {
                    Tok::Themed(u32::from(c[0]) << 16 | u32::from(c[1]) << 8 | u32::from(c[2]))
                })
            } else {
                usize::from_str_radix(hex.trim_start_matches('#'), 16)
                    .ok()
                    .and_then(|n| CLASSES.get(n).copied())
                    .unwrap_or(Tok::Plain)
            }
        });
        let italic = style.font_style.is_italic();
        match known {
            // The theme's default colour, unstyled, is plain text: the language server's
            // semantic colours land on plain text only.
            Tok::Themed(_) if colour == self.theme.default_foreground_id() && !italic => Tok::Plain,
            Tok::Themed(rgb) if italic => Tok::Themed(rgb | Tok::ITALIC),
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::tests::{Temp, write_toy};

    fn toy(t: &Temp) -> Grammars {
        write_toy(&t.0);
        let (found, problems) = crate::ext::scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        let (g, problems) = Grammars::new(&found, None);
        assert_eq!(problems, Vec::<String>::new());
        g
    }

    type Spans = Vec<(Range<usize>, Tok)>;

    fn lex(lexer: &mut Lexer, lines: &[&str]) -> (Vec<Spans>, Vec<State>) {
        let mut state = lexer.initial();
        let (mut all, mut states) = (Vec::new(), Vec::new());
        for (i, line) in lines.iter().enumerate() {
            let mut out = Vec::new();
            state = lexer.line(line, &state, i == 0, &mut out);
            all.push(out);
            states.push(state.clone());
        }
        (all, states)
    }

    #[test]
    fn files_get_their_language_by_name_and_ending() {
        let t = Temp::new("lang");
        let g = toy(&t);
        for file in ["a.toy", "DIR/B.TOY", "types.d.toy", "Toyfile"] {
            let l = g
                .language(Path::new(file))
                .unwrap_or_else(|| panic!("{file}"));
            assert_eq!((l.id.as_str(), l.comment.as_deref()), ("toy", Some("//")));
            assert_eq!(l.block_comment, Some(("/*".into(), "*/".into())));
        }
        for file in ["a.rs", "toy", "a.toy.bak", ""] {
            assert_eq!(g.language(Path::new(file)), None, "{file}");
        }
    }

    #[test]
    fn a_grammar_colours_lines_and_carries_its_state() {
        let t = Temp::new("lex");
        let g = toy(&t);
        let mut lexer = g.lexer(g.language(Path::new("a.toy")).unwrap()).unwrap();
        let lines = [
            "fn x 12 \"s\" // c",
            "if /* open",
            "still fn 3",
            "done */ fn",
            "",
        ];
        let (toks, states) = lex(&mut lexer, &lines);
        assert_eq!(
            toks[0],
            vec![
                (0..2, Tok::Keyword),
                (2..5, Tok::Plain),
                (5..7, Tok::Num),
                (7..8, Tok::Plain),
                (8..11, Tok::Str),
                (11..12, Tok::Plain),
                (12..16, Tok::Comment),
            ]
        );
        assert_eq!(
            toks[1],
            vec![
                (0..2, Tok::Keyword),
                (2..3, Tok::Plain),
                (3..10, Tok::Comment)
            ]
        );
        assert_eq!(
            toks[2],
            vec![(0..10, Tok::Comment)],
            "inside the block comment"
        );
        assert_eq!(
            toks[3],
            vec![
                (0..7, Tok::Comment),
                (7..8, Tok::Plain),
                (8..10, Tok::Keyword)
            ]
        );
        assert_eq!(toks[4], vec![]);
        // The state says whether a line ends inside the comment: the cache key for edits.
        assert!(states[0] == lexer.initial() && states[3] == states[0]);
        assert!(states[1] != states[0] && states[1] == states[2]);
    }

    #[test]
    fn long_and_non_ascii_lines_stay_whole() {
        let t = Temp::new("long");
        let g = toy(&t);
        let mut lexer = g.lexer(g.language(Path::new("a.toy")).unwrap()).unwrap();
        let long = format!("fn {}", "x".repeat(MAX_LINE));
        let (toks, _) = lex(&mut lexer, &["é fn \"ü\" 7", &long]);
        assert_eq!(
            toks[0],
            vec![
                (0..3, Tok::Plain),
                (3..5, Tok::Keyword),
                (5..6, Tok::Plain),
                (6..10, Tok::Str),
                (10..11, Tok::Plain),
                (11..12, Tok::Num),
            ]
        );
        assert_eq!(
            toks[1],
            vec![(0..long.len(), Tok::Plain)],
            "over the limit: plain"
        );
    }

    /// Writes a colour theme of two files into `dir`: `child.json` includes `base.json`.
    fn write_theme(dir: &Path) -> ThemeRef {
        std::fs::write(
            dir.join("base.json"),
            r##"{
              // The parent: comments and trailing commas are allowed in themes.
              "colors": { "editor.background": "#102030", "editor.foreground": "#d0d0d0",
                          "editor.selectionBackground": "#ffffff80", },
              "tokenColors": [
                { "scope": "comment", "settings": { "foreground": "#808080", "fontStyle": "italic" } },
                { "scope": ["keyword", "storage"], "settings": { "foreground": "#ff0000" } },
              ],
            }"##,
        )
        .unwrap();
        std::fs::write(
            dir.join("child.json"),
            r##"{ "include": "./base.json",
                 "colors": { "editor.foreground": "#eeeeee", "editorLineNumber.foreground": "#445566" },
                 "tokenColors": [
                   { "scope": "string", "settings": { "foreground": "#0f0" } },
                   { "scope": "keyword.control", "settings": { "foreground": "#0000FF" } } ] }"##,
        )
        .unwrap();
        ThemeRef {
            label: "Child".into(),
            dark: true,
            path: dir.join("child.json"),
        }
    }

    #[test]
    fn a_colour_theme_gives_the_code_views_colours_and_the_tokens() {
        let t = Temp::new("theme");
        let theme = load_theme(&write_theme(&t.0)).unwrap();
        let rgb = Color32::from_rgb;
        // The child's colours over its parent's; the selection's alpha laid on the
        // background; the classes from the rule that fits each best.
        assert_eq!(
            theme.code,
            [
                (Code::Background, rgb(0x10, 0x20, 0x30)),
                (Code::Foreground, rgb(0xee, 0xee, 0xee)),
                (Code::Selection, rgb(135, 143, 151)),
                (Code::Gutter, rgb(0x44, 0x55, 0x66)),
                (Code::Keyword, rgb(0, 0, 255)),
                (Code::Str, rgb(0, 255, 0)),
                (Code::Comment, rgb(0x80, 0x80, 0x80)),
                // `keyword.operator` has no rule of its own: the `keyword` rule fits it.
                (Code::Op, rgb(255, 0, 0)),
            ],
            "nothing is said about the classes the theme has no rule for"
        );

        // A grammar's tokens take the theme's colours as they are.
        write_toy(&t.0);
        let (found, _) = crate::ext::scan(&t.0);
        let (g, problems) = Grammars::new(&found, Some(&theme));
        assert_eq!(problems, Vec::<String>::new());
        let mut lexer = g.lexer(g.language(Path::new("a.toy")).unwrap()).unwrap();
        let (toks, _) = lex(&mut lexer, &["fn x 12 \"s\" // c"]);
        assert_eq!(
            toks[0],
            vec![
                (0..2, Tok::Themed(0x0000ff)),
                // No rule for a number: the default colour, so plain text.
                (2..8, Tok::Plain),
                (8..11, Tok::Themed(0x00ff00)),
                (11..12, Tok::Plain),
                (12..16, Tok::Themed(0x808080 | Tok::ITALIC)),
            ]
        );
    }

    #[test]
    fn a_colour_theme_that_cannot_be_used_says_why() {
        let t = Temp::new("theme-bad");
        let theme = |name: &str, text: &str| {
            std::fs::write(t.0.join(name), text).unwrap();
            let r = ThemeRef {
                label: name.into(),
                dark: false,
                path: t.0.join(name),
            };
            load_theme(&r).map(|_| ()).unwrap_err()
        };
        assert!(theme("tm.json", r#"{ "tokenColors": "./old.tmTheme" }"#).contains(".tmTheme"));
        assert!(theme("out.json", r#"{ "include": "../x.json" }"#).contains("points outside"));
        assert!(theme("gone.json", r#"{ "include": "./nope.json" }"#).contains("can't read it"));
        assert!(theme("bad.json", "{ nope").starts_with("bad.json: "));
        assert!(theme("loop.json", r#"{ "include": "./loop.json" }"#).contains("too deeply"));
        // An older theme: the default colours are in a rule without a scope.
        std::fs::write(
            t.0.join("old.json"),
            r##"{ "tokenColors": [ { "settings": { "foreground": "#123", "background": "#fff" } } ] }"##,
        )
        .unwrap();
        let old = load_theme(&ThemeRef {
            label: "Old".into(),
            dark: false,
            path: t.0.join("old.json"),
        })
        .unwrap();
        assert_eq!(
            old.code,
            [
                (Code::Background, Color32::from_rgb(255, 255, 255)),
                (Code::Foreground, Color32::from_rgb(0x11, 0x22, 0x33)),
            ]
        );
        assert_eq!(parse_hex("#ABCD"), Some([0xaa, 0xbb, 0xcc, 0xdd]));
        assert_eq!(parse_hex("red"), None);
    }

    /// The extensions compiled into AtomaCode: each loads, and each of its languages gets
    /// a grammar that colours a line.
    #[test]
    fn the_built_in_extensions_colour_their_files() {
        let builtin = crate::ext::builtin();
        let ids: Vec<&str> = builtin.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "atomacode.cpp",
                "atomacode.csharp",
                "atomacode.css",
                "atomacode.go",
                "atomacode.html",
                "atomacode.java",
                "atomacode.javascript",
                "atomacode.json",
                "atomacode.markdown",
                "atomacode.python",
                "atomacode.rust",
                "atomacode.shellscript",
                "atomacode.toml",
                "atomacode.typescript",
                "atomacode.yaml",
                "atomacode.language-servers"
            ]
        );
        assert!(
            builtin
                .iter()
                .all(|e| e.builtin && !e.has_code && !e.title.is_empty())
        );
        let (g, problems) = Grammars::new(&builtin, None);
        assert_eq!(problems, Vec::<String>::new());
        let lex = |file: &str, line: &str| {
            let language = g
                .language(Path::new(file))
                .unwrap_or_else(|| panic!("{file}"));
            let mut lexer = g
                .lexer(language)
                .unwrap_or_else(|| panic!("{file}: no grammar"));
            let mut out = Vec::new();
            let state = lexer.initial();
            lexer.line(line, &state, true, &mut out);
            (language.id.clone(), language.comment.clone(), out)
        };
        let class_of = |out: &[(Range<usize>, Tok)], at: usize| {
            out.iter().find(|(r, _)| r.contains(&at)).map(|(_, t)| *t)
        };
        // `name = "atoma" # the app`, as in AtomaCode's own settings.
        let (id, comment, out) = lex("settings.toml", "name = \"atoma\" # the app");
        assert_eq!((id.as_str(), comment.as_deref()), ("toml", Some("#")));
        assert_eq!(class_of(&out, 8), Some(Tok::Str));
        assert_eq!(class_of(&out, 17), Some(Tok::Comment));
        let (id, _, out) = lex("Cargo.lock", "version = 3");
        assert_eq!((id.as_str(), class_of(&out, 10)), ("toml", Some(Tok::Num)));
        let (id, comment, out) = lex("a.json", "{ \"k\": [1, true, \"v\"] }");
        assert_eq!((id.as_str(), comment.as_deref()), ("json", Some("//")));
        assert_eq!(class_of(&out, 8), Some(Tok::Num));
        assert_eq!(class_of(&out, 18), Some(Tok::Str));
        assert_eq!(lex("tsconfig.jsonc", "// c").0, "jsonc");
        let (id, comment, out) = lex("ci.yml", "key: value # note");
        assert_eq!((id.as_str(), comment.as_deref()), ("yaml", Some("#")));
        assert_eq!(class_of(&out, 13), Some(Tok::Comment));
        let (id, _, out) = lex("README.md", "# Title");
        assert_eq!(
            (id.as_str(), class_of(&out, 3)),
            ("markdown", Some(Tok::Keyword))
        );
        // The main programming languages (owner, 2026-11-15): each file type has its
        // language, and a line of it has a coloured string and a coloured comment. In each
        // line the string is `"x"` and the comment's text is the last `c`.
        for (file, id, line) in [
            ("bot.py", "python", "def f(n): return \"x\"  # c"),
            ("app.js", "javascript", "const s = \"x\"; // c"),
            ("App.jsx", "javascriptreact", "const s = \"x\"; // c"),
            ("app.ts", "typescript", "const s: string = \"x\"; // c"),
            (
                "App.tsx",
                "typescriptreact",
                "const s: string = \"x\"; // c",
            ),
            ("main.rs", "rust", "fn main() { let s = \"x\"; } // c"),
            ("main.go", "go", "func main() { s := \"x\" } // c"),
            ("main.c", "c", "int main(void) { puts(\"x\"); } // c"),
            ("main.cpp", "cpp", "int main() { auto s = \"x\"; } // c"),
            ("api.h", "cpp", "const char *s = \"x\"; // c"),
            (
                "kernel.cu",
                "cuda-cpp",
                "int main() { auto s = \"x\"; } // c",
            ),
            ("App.cs", "csharp", "class A { string s = \"x\"; } // c"),
            ("App.java", "java", "class A { String s = \"x\"; } // c"),
            ("index.html", "html", "<p class=\"x\">t</p> <!-- c -->"),
            ("run.sh", "shellscript", "echo \"x\" # c"),
        ] {
            let (got, comment, out) = lex(file, line);
            assert_eq!(got, id, "{file}");
            // HTML has block comments only, so no line-comment token for Ctrl+/.
            assert_eq!(comment.is_some(), id != "html", "{file}: {comment:?}");
            let block = g.language(Path::new(file)).unwrap().block_comment.clone();
            assert_eq!(block.is_some(), id != "shellscript", "{file}: {block:?}");
            let string = line.find("\"x\"").unwrap() + 1;
            assert_eq!(class_of(&out, string), Some(Tok::Str), "{file}: {out:?}");
            let note = line.rfind('c').unwrap();
            assert_eq!(class_of(&out, note), Some(Tok::Comment), "{file}: {out:?}");
        }
        // Keywords, numbers and a function's name have their classes too.
        let (_, _, out) = lex("bot.py", "def total(n): return n + 42");
        assert_eq!(class_of(&out, 0), Some(Tok::Keyword), "{out:?}");
        assert_eq!(class_of(&out, 4), Some(Tok::Function), "{out:?}");
        assert_eq!(class_of(&out, 25), Some(Tok::Num), "{out:?}");
        let (id, _, out) = lex("site.css", "a { color: red; } /* c */");
        assert_eq!(
            (id.as_str(), class_of(&out, 21)),
            ("css", Some(Tok::Comment))
        );
        // The TypeScript extension gives its project files to JSON with comments.
        assert_eq!(lex("tsconfig.json", "// c").0, "jsonc");
        // Luau keeps AtomaCode's own lexer: no built-in grammar claims its files.
        assert!(g.language(Path::new("init.luau")).is_none());
        assert!(g.take_problems().is_empty());
    }
    #[test]
    fn a_bad_grammar_is_reported_and_the_rest_load() {
        let t = Temp::new("bad");
        write_toy(&t.0);
        let dir = t.0.join("acme.bad-1.0.0");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r#"{ "name": "bad", "publisher": "acme", "contributes": {
                "languages": [{ "id": "bad", "extensions": [".bad"] }, { "id": "old", "extensions": [".old"] }],
                "grammars": [{ "language": "bad", "scopeName": "source.bad", "path": "bad.json" },
                             { "language": "old", "scopeName": "source.old", "path": "old.tmLanguage" }] } }"#,
        )
        .unwrap();
        std::fs::write(dir.join("bad.json"), "[1, 2").unwrap();
        std::fs::write(
            dir.join("old.tmLanguage"),
            "<?xml version=\"1.0\"?><plist/>",
        )
        .unwrap();
        let (found, problems) = crate::ext::scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        let (g, problems) = Grammars::new(&found, None);
        assert_eq!(problems.len(), 2, "{problems:#?}");
        assert!(problems[0].starts_with("Extension acme.bad: bad.json: "));
        assert_eq!(
            problems[1],
            "Extension acme.bad: old.tmLanguage: only JSON grammars are supported"
        );
        // Known languages without a grammar; the good extension still works.
        let bad = g.language(Path::new("x.bad")).unwrap();
        assert!(g.lexer(bad).is_none() && g.take_problems().is_empty());
        assert!(g.lexer(g.language(Path::new("a.toy")).unwrap()).is_some());
    }
}
