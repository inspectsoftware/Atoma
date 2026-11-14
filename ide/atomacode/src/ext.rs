//! Installed extensions (ADR 0020): folders in VS Code's package format, read as data.
//! Nothing in them is run.

use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

/// Where extensions are installed, inside the state folder.
pub fn dir(state: &Path) -> PathBuf {
    state.join("extensions")
}

/// One installed extension: what AtomaCode uses from its `package.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    /// `publisher.name`.
    pub id: String,
    /// Its name for people: `displayName`, else `name`.
    pub title: String,
    pub description: String,
    pub version: String,
    pub dir: PathBuf,
    /// It has `main` or `browser`: code that AtomaCode doesn't run.
    pub has_code: bool,
    pub languages: Vec<Language>,
    pub grammars: Vec<Grammar>,
}

/// A `contributes.languages` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Language {
    pub id: String,
    /// File-name endings, lower case, as written: `.rs`, `.d.ts`.
    pub extensions: Vec<String>,
    /// Whole file names, lower case: `makefile`.
    pub filenames: Vec<String>,
    /// The line-comment token from its language configuration.
    pub comment: Option<String>,
}

/// A `contributes.grammars` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Grammar {
    /// The language it colours; `None` for a grammar that others include or that injects.
    pub language: Option<String>,
    pub scope: String,
    pub path: PathBuf,
    pub inject_to: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Manifest {
    name: String,
    publisher: String,
    version: String,
    #[serde(rename = "displayName")]
    display_name: String,
    description: String,
    main: Option<serde_json::Value>,
    browser: Option<serde_json::Value>,
    contributes: Contributes,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Contributes {
    languages: Vec<RawLanguage>,
    grammars: Vec<RawGrammar>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawLanguage {
    id: String,
    extensions: Vec<String>,
    filenames: Vec<String>,
    configuration: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawGrammar {
    language: Option<String>,
    scope_name: String,
    path: String,
    inject_to: Vec<String>,
}

/// The id (`publisher.name`) and the version in a `package.json`, for an install. Both go
/// into a folder name, so their characters are limited.
pub fn identity(manifest: &str) -> Result<(String, String), String> {
    let m: Manifest = serde_json::from_str(manifest.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("package.json: {e}"))?;
    let plain = |s: &str, also: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c) || also.contains(c))
    };
    if !plain(&m.publisher, "") || !plain(&m.name, "") {
        return Err(
            "package.json needs a name and a publisher made of letters, digits, `-`, `_` and `.`"
                .to_owned(),
        );
    }
    let version = if m.version.is_empty() {
        "0.0.0".to_owned()
    } else {
        m.version
    };
    if !plain(&version, "+") {
        return Err(format!("package.json has an unusable version: {version:?}"));
    }
    Ok((format!("{}.{}", m.publisher, m.name), version))
}

/// Every extension folder in `dir`, in name order. A broken one is skipped and reported; a
/// missing `dir` means none is installed. Folders starting with `.` are installs in progress.
pub fn scan(dir: &Path) -> (Vec<Extension>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (found, problems);
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !name_of(p).starts_with('.'))
        .collect();
    dirs.sort();
    for d in dirs {
        match load(&d, &mut problems) {
            Ok(e) => found.push(e),
            Err(e) => problems.push(format!("Extension {}: {e}", name_of(&d))),
        }
    }
    (found, problems)
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `rel` inside `dir`, if it stays inside: a manifest must not point outside its extension.
fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    rel.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then(|| dir.join(rel))
}

fn load(dir: &Path, problems: &mut Vec<String>) -> Result<Extension, String> {
    let text = std::fs::read_to_string(dir.join("package.json"))
        .map_err(|e| format!("can't read package.json: {e}"))?;
    let m: Manifest = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("package.json: {e}"))?;
    if m.name.is_empty() || m.publisher.is_empty() {
        return Err("package.json needs a name and a publisher".to_owned());
    }
    let id = format!("{}.{}", m.publisher, m.name);
    let languages = m
        .contributes
        .languages
        .into_iter()
        .filter(|l| !l.id.is_empty())
        .map(|l| {
            let comment = l.configuration.as_deref().and_then(|c| {
                let read = inside(dir, c)
                    .ok_or_else(|| "it points outside the extension".to_owned())
                    .and_then(|p| line_comment(&p));
                read.unwrap_or_else(|e| {
                    problems.push(format!("Extension {id}: {c}: {e}"));
                    None
                })
            });
            Language {
                id: l.id,
                extensions: l.extensions.iter().map(|e| e.to_lowercase()).collect(),
                filenames: l.filenames.iter().map(|f| f.to_lowercase()).collect(),
                comment,
            }
        })
        .collect();
    let grammars = m
        .contributes
        .grammars
        .into_iter()
        .filter_map(|g| {
            let Some(path) = inside(dir, &g.path).filter(|_| !g.scope_name.is_empty()) else {
                problems.push(format!(
                    "Extension {id}: a grammar needs a scopeName and a path inside the extension"
                ));
                return None;
            };
            Some(Grammar {
                language: g.language,
                scope: g.scope_name,
                path,
                inject_to: g.inject_to,
            })
        })
        .collect();
    // `%key%` texts are in package.nls.json, as a string or as `{ "message": … }`.
    let nls: serde_json::Value = std::fs::read_to_string(dir.join("package.nls.json"))
        .ok()
        .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default();
    let text = |s: String| {
        let key = s.strip_prefix('%').and_then(|k| k.strip_suffix('%'));
        let found = key
            .map(|k| &nls[k])
            .and_then(|v| v.as_str().or_else(|| v["message"].as_str()));
        found.map(str::to_owned).unwrap_or(s)
    };
    let title = text(m.display_name);
    Ok(Extension {
        id,
        title: if title.is_empty() { m.name } else { title },
        description: text(m.description),
        version: m.version,
        dir: dir.to_path_buf(),
        has_code: m.main.is_some() || m.browser.is_some(),
        languages,
        grammars,
    })
}

/// `comments.lineComment` of a language configuration file: a string, or `{ "comment": … }`.
fn line_comment(path: &Path) -> Result<Option<String>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("can't read it: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&strip_jsonc(&text)).map_err(|e| e.to_string())?;
    let c = &v["comments"]["lineComment"];
    Ok(c.as_str()
        .or_else(|| c["comment"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned))
}

/// JSON with `//` and `/* */` comments and trailing commas removed. VS Code's language
/// configurations and themes allow both.
pub fn strip_jsonc(text: &str) -> String {
    // Pass 1: comments out, strings kept as they are.
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            plain.push(c);
            match c {
                '\\' => plain.extend(chars.next()),
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('"', _) => {
                in_str = true;
                plain.push(c);
            }
            ('/', Some('/')) => {
                // The line break stays, so error positions keep their line.
                if chars.by_ref().any(|n| n == '\n') {
                    plain.push('\n');
                }
            }
            ('/', Some('*')) => {
                chars.next();
                let mut prev = ' ';
                for n in chars.by_ref() {
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
            }
            _ => plain.push(c),
        }
    }
    // Pass 2: a comma with only white space before `}` or `]` is dropped.
    let mut out = String::with_capacity(plain.len());
    let mut in_str = false;
    let mut chars = plain.char_indices();
    while let Some((i, c)) = chars.next() {
        if in_str {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next().map(|(_, n)| n)),
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        let trailing = c == ',' && plain[i + 1..].trim_start().starts_with(['}', ']']);
        if !trailing {
            in_str = c == '"';
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;

    /// A folder that is removed when the test ends.
    pub struct Temp(pub PathBuf);
    impl Temp {
        pub fn new(name: &str) -> Self {
            let p =
                std::env::temp_dir().join(format!("atomacode-ext-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Temp(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A small grammar: block and line comments, strings, two keywords, numbers.
    pub const GRAMMAR: &str = r#"{
        "scopeName": "source.toy",
        "patterns": [
            { "name": "comment.block.toy", "begin": "/\\*", "end": "\\*/" },
            { "name": "comment.line.double-slash.toy", "match": "//.*$" },
            { "name": "string.quoted.double.toy", "begin": "\"", "end": "\"" },
            { "name": "keyword.control.toy", "match": "\\b(if|fn)\\b" },
            { "name": "constant.numeric.toy", "match": "\\b\\d+\\b" }
        ]
    }"#;

    /// Writes the `toy` extension into `root`: files ending `.toy` and the file `Toyfile`.
    pub fn write_toy(root: &Path) -> PathBuf {
        let dir = root.join("acme.toy-1.0.0");
        fs::create_dir_all(dir.join("syntaxes")).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{
                "name": "toy", "publisher": "acme", "version": "1.0.0", "main": "./out/main.js",
                "contributes": {
                    "languages": [{ "id": "toy", "extensions": [".TOY", ".d.toy"],
                                    "filenames": ["Toyfile"], "configuration": "./lang.json" }],
                    "grammars": [{ "language": "toy", "scopeName": "source.toy",
                                   "path": "./syntaxes/toy.tmLanguage.json" }]
                }
            }"#,
        )
        .unwrap();
        fs::write(
            dir.join("lang.json"),
            "{\n  // how this language comments\n  \"comments\": { \"lineComment\": \"//\", /* and blocks */ \"blockComment\": [\"/*\", \"*/\"], },\n}",
        )
        .unwrap();
        fs::write(dir.join("syntaxes/toy.tmLanguage.json"), GRAMMAR).unwrap();
        dir
    }

    #[test]
    fn reads_an_extension_folder() {
        let t = Temp::new("scan");
        let dir = write_toy(&t.0);
        fs::create_dir_all(t.0.join(".installing")).unwrap();
        let (found, problems) = scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(found.len(), 1);
        let e = &found[0];
        assert_eq!((e.id.as_str(), e.version.as_str()), ("acme.toy", "1.0.0"));
        assert!(e.has_code, "main means code that isn't run");
        assert_eq!(
            e.languages,
            vec![Language {
                id: "toy".into(),
                extensions: vec![".toy".into(), ".d.toy".into()],
                filenames: vec!["toyfile".into()],
                comment: Some("//".into()),
            }]
        );
        assert_eq!(e.grammars[0].scope, "source.toy");
        assert_eq!(
            e.grammars[0].path,
            dir.join("./syntaxes/toy.tmLanguage.json")
        );
    }

    #[test]
    fn a_missing_folder_is_no_extensions() {
        let (found, problems) = scan(Path::new("no/such/folder"));
        assert!(found.is_empty() && problems.is_empty());
    }

    #[test]
    fn a_broken_extension_is_reported_and_skipped() {
        let t = Temp::new("broken");
        write_toy(&t.0);
        for (name, manifest) in [
            ("bad-json", "{ nope"),
            ("no-name", r#"{ "version": "1" }"#),
            (
                "escapes",
                r#"{ "name": "x", "publisher": "p", "contributes": { "grammars": [
                    { "scopeName": "source.x", "path": "../acme.toy-1.0.0/syntaxes/toy.tmLanguage.json" } ],
                    "languages": [{ "id": "x", "configuration": "../acme.toy-1.0.0/lang.json" }] } }"#,
            ),
        ] {
            fs::create_dir_all(t.0.join(name)).unwrap();
            fs::write(t.0.join(name).join("package.json"), manifest).unwrap();
        }
        fs::create_dir_all(t.0.join("no-manifest")).unwrap();
        let (found, problems) = scan(&t.0);
        let ids: Vec<&str> = found.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["acme.toy", "p.x"]);
        // p.x loads, but its two paths outside the folder are dropped.
        assert!(found[1].grammars.is_empty());
        assert_eq!(found[1].languages[0].comment, None);
        assert_eq!(problems.len(), 5, "{problems:#?}");
        assert!(
            problems
                .iter()
                .any(|p| p.starts_with("Extension bad-json: package.json:"))
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("needs a name and a publisher"))
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("can't read package.json"))
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("points outside the extension"))
        );
    }

    #[test]
    fn jsonc_loses_comments_and_trailing_commas_only() {
        let src = "{ // c\n \"a\": \"x // not, a comment /* */\", /* b */ \"b\": [1, 2, ], \"c\": \"q\\\",}\", }";
        let v: serde_json::Value = serde_json::from_str(&strip_jsonc(src)).unwrap();
        assert_eq!(v["a"], "x // not, a comment /* */");
        assert_eq!(v["b"], serde_json::json!([1, 2]));
        assert_eq!(v["c"], "q\",}");
    }
}
