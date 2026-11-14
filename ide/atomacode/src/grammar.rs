//! Highlighting from VS Code grammars (ADR 0020 decision 7).
//!
//! Every call into the engine (`irosashi`) is in this module, so the engine can be replaced.
//! The engine tokenizes one line at a time from the state of the line before, as the Luau
//! lexer does, and the code view caches that state per line.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};

use irosashi::{Highlighter, HighlighterBuilder, Session, StateStack, Theme, TokenizeOptions};

use crate::ext::Extension;
use crate::luau::Tok;

/// Lines longer than this many bytes are drawn plain, as VS Code does.
const MAX_LINE: usize = 20_000;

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
    /// The line-comment token.
    pub comment: Option<String>,
    /// Its grammar's name in the engine.
    grammar: Option<String>,
}

/// The languages and grammars of the installed extensions.
pub struct Grammars {
    engine: Highlighter,
    theme: Arc<Theme>,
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
    /// The class of each theme colour seen so far, by the colour's id.
    classes: Vec<Option<Tok>>,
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
    /// extension wins.
    pub fn new(extensions: &[Extension]) -> (Self, Vec<String>) {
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
                            grammar: None,
                        });
                        languages.len() - 1
                    }
                };
                if languages[i].comment.is_none() {
                    languages[i].comment.clone_from(&l.comment);
                }
                for x in &l.extensions {
                    by_ending.entry(x.clone()).or_insert(i);
                }
                for f in &l.filenames {
                    by_name.entry(f.clone()).or_insert(i);
                }
            }
        }
        for g in extensions.iter().flat_map(|e| &e.grammars) {
            let name = engine_name(&g.scope);
            let lang = g
                .language
                .as_ref()
                .and_then(|id| languages.iter_mut().find(|l| &l.id == id));
            if let Some(lang) = lang.filter(|l| l.grammar.is_none() && names.contains(&name)) {
                lang.grammar = Some(name);
            }
        }
        let theme = Arc::new(Theme::parse(CLASS_THEME.as_bytes()).expect("the class theme parses"));
        let grammars = Grammars {
            engine,
            theme,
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
        let Some(colour) = self.session.style(&self.theme, scopes).color else {
            return Tok::Plain;
        };
        let i = colour.as_u32() as usize;
        if self.classes.len() <= i {
            self.classes.resize(i + 1, None);
        }
        *self.classes[i].get_or_insert_with(|| {
            let hex = self.theme.color(colour).trim_start_matches('#');
            usize::from_str_radix(hex, 16)
                .ok()
                .and_then(|n| CLASSES.get(n).copied())
                .unwrap_or(Tok::Plain)
        })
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
        let (g, problems) = Grammars::new(&found);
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

    /// The extensions compiled into AtomaCode: each loads, and each of its languages gets
    /// a grammar that colours a line.
    #[test]
    fn the_built_in_extensions_colour_their_files() {
        let builtin = crate::ext::builtin();
        let ids: Vec<&str> = builtin.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "atomacode.json",
                "atomacode.markdown",
                "atomacode.toml",
                "atomacode.yaml",
                "atomacode.language-servers"
            ]
        );
        assert!(
            builtin
                .iter()
                .all(|e| e.builtin && !e.has_code && !e.title.is_empty())
        );
        let (g, problems) = Grammars::new(&builtin);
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
        let (g, problems) = Grammars::new(&found);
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
