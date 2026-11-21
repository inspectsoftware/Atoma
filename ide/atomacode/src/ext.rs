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
    /// Compiled into AtomaCode (`BUILTIN`): it can't be uninstalled.
    pub builtin: bool,
    pub languages: Vec<Language>,
    pub grammars: Vec<Grammar>,
    /// AtomaCode's own entries (ADR 0020 decision 3): programs it may start.
    pub programs: Vec<Program>,
    /// Its colour themes (`contributes.themes`).
    pub themes: Vec<ThemeRef>,
    /// Its problem matchers (`contributes.problemMatchers`), by name: a task names one as
    /// `problem_matcher = "$name"`.
    pub matchers: Vec<(String, crate::tasks::Matcher)>,
    /// The tasks it offers (`atomacode.tasks`).
    pub tasks: Vec<OfferedTask>,
    /// Its snippet files (`contributes.snippets`): the language id and the file.
    pub snippets: Vec<(String, PathBuf)>,
    /// Its icon (`icon`), a picture inside its folder; none for a built-in one.
    pub icon: Option<PathBuf>,
}

/// One thing an extension gives, for its page (decision 13): a heading and its lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Gift {
    pub title: &'static str,
    pub lines: Vec<String>,
    /// AtomaCode uses it. `false` for what only VS Code would run.
    pub used: bool,
}

/// What a manifest gives, read from its JSON as written: an installed extension's
/// `package.json`, or the one Open VSX sent for a search result. `nls` holds its `%key%`
/// texts (`package.nls.json`), or nothing.
pub fn gives(manifest: &serde_json::Value, nls: &serde_json::Value) -> Vec<Gift> {
    use serde_json::Value;
    let c = &manifest["contributes"];
    let text = |v: &Value| -> String {
        let s = v.as_str().unwrap_or_default();
        let key = s.strip_prefix('%').and_then(|k| k.strip_suffix('%'));
        let found = key
            .map(|k| &nls[k])
            .and_then(|v| v.as_str().or_else(|| v["message"].as_str()));
        found.unwrap_or(s).to_owned()
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let strings = |v: &Value| -> Vec<String> { list(v).iter().map(&text).collect() };
    // No doubles, in the order first seen.
    let unique = |all: Vec<String>| {
        let mut out: Vec<String> = Vec::new();
        for s in all.into_iter().filter(|s| !s.is_empty()) {
            if !out.contains(&s) {
                out.push(s);
            }
        }
        out
    };
    let line = |command: &Value, args: &Value| {
        std::iter::once(text(command))
            .chain(strings(args))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out = Vec::new();
    let mut used = |title: &'static str, lines: Vec<String>| {
        if !lines.is_empty() {
            out.push(Gift {
                title,
                lines,
                used: true,
            });
        }
    };

    let languages = list(&c["languages"])
        .iter()
        .filter(|l| l["id"].as_str().is_some_and(|id| !id.is_empty()))
        .map(|l| {
            let name = strings(&l["aliases"]).into_iter().next();
            let name = name.unwrap_or_else(|| text(&l["id"]));
            let mut files = strings(&l["extensions"]);
            files.extend(strings(&l["filenames"]));
            let more = files.len().saturating_sub(8);
            files.truncate(8);
            match (files.is_empty(), more) {
                (true, _) => name,
                (false, 0) => format!("{name}: {}", files.join(" ")),
                (false, n) => format!("{name}: {} and {n} more", files.join(" ")),
            }
        })
        .collect();
    used("Languages", languages);

    let grammars = list(&c["grammars"]);
    let coloured = unique(grammars.iter().map(|g| text(&g["language"])).collect());
    let helpers = grammars.iter().filter(|g| g["language"].as_str().is_none());
    let mut colours = Vec::new();
    if !coloured.is_empty() {
        colours.push(coloured.join(", "));
    }
    match helpers.count() {
        0 => {}
        1 => colours.push("and 1 grammar that others build on".to_owned()),
        n => colours.push(format!("and {n} grammars that others build on")),
    }
    used("Colours for the code of", colours);

    let themes = list(&c["themes"])
        .iter()
        .map(|t| {
            let label = [text(&t["label"]), text(&t["id"]), text(&t["path"])]
                .into_iter()
                .find(|l| !l.is_empty())
                .unwrap_or_default();
            let dark = matches!(t["uiTheme"].as_str(), Some("vs-dark" | "hc-black"));
            format!("{label} ({})", if dark { "dark" } else { "light" })
        })
        .collect();
    used("Colour themes", themes);

    let snippets = unique(
        list(&c["snippets"])
            .iter()
            .map(|s| text(&s["language"]))
            .collect(),
    );
    if !snippets.is_empty() {
        used("Snippets for", vec![snippets.join(", ")]);
    }

    let own = &manifest["atomacode"];
    let servers = list(&own["languageServers"])
        .iter()
        .map(|p| format!("{}: {}", text(&p["name"]), line(&p["command"], &p["args"])))
        .collect();
    used("Language servers", servers);
    let formatters = list(&own["formatters"])
        .iter()
        .map(|p| line(&p["command"], &p["args"]))
        .collect();
    used("Formatters", formatters);
    let tasks = list(&own["tasks"])
        .iter()
        .map(|t| {
            let runs = match t["command"].as_str() {
                Some(c) => c.to_owned(),
                None => line(&t["program"], &t["args"]),
            };
            format!("{}: {runs}", text(&t["name"]))
        })
        .collect();
    used("Tasks", tasks);
    let matchers = list(&c["problemMatchers"])
        .iter()
        .filter_map(|m| m["name"].as_str())
        .map(|n| format!("${n}"))
        .collect::<Vec<_>>();
    if !matchers.is_empty() {
        used("Problem matchers", vec![matchers.join(", ")]);
    }

    // What only VS Code would run: counted, so the page can say what is missing here.
    let count = |v: &Value| match v {
        Value::Array(a) => a.len(),
        // `menus` and `views` are lists by place; settings are `properties` by name.
        Value::Object(o) => o.values().map(|v| v.as_array().map_or(1, Vec::len)).sum(),
        _ => 0,
    };
    let settings: usize = match &c["configuration"] {
        Value::Array(parts) => parts.iter().map(|p| count(&p["properties"])).sum(),
        one => count(&one["properties"]),
    };
    let mut rest = Vec::new();
    if !manifest["main"].is_null() || !manifest["browser"].is_null() {
        rest.push("Its program code".to_owned());
    }
    for (n, one, many) in [
        (count(&c["commands"]), "command", "commands"),
        (settings, "setting", "settings"),
        (
            count(&c["keybindings"]),
            "keyboard shortcut",
            "keyboard shortcuts",
        ),
        (count(&c["menus"]), "menu entry", "menu entries"),
        (count(&c["views"]), "view", "views"),
        (count(&c["debuggers"]), "debugger", "debuggers"),
        (count(&c["iconThemes"]), "icon theme", "icon themes"),
        (count(&c["taskDefinitions"]), "task type", "task types"),
        (
            count(&c["customEditors"]),
            "custom editor",
            "custom editors",
        ),
        (count(&c["notebooks"]), "notebook type", "notebook types"),
        (count(&c["walkthroughs"]), "walkthrough", "walkthroughs"),
    ] {
        match n {
            0 => {}
            1 => rest.push(format!("1 {one}")),
            n => rest.push(format!("{n} {many}")),
        }
    }
    if !rest.is_empty() {
        out.push(Gift {
            title: "For VS Code only",
            lines: rest,
            used: false,
        });
    }
    out
}

/// A manifest's places on the web, by name: its repository, home page and issues. Only
/// `https` addresses; a `git+` address and a `.git` ending are read as the page they mean.
pub fn links(manifest: &serde_json::Value) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for (name, key) in [
        ("Repository", "repository"),
        ("Home page", "homepage"),
        ("Issues", "bugs"),
    ] {
        let v = &manifest[key];
        let url = v.as_str().or_else(|| v["url"].as_str()).unwrap_or_default();
        let url = url.strip_prefix("git+").unwrap_or(url);
        let url = url.strip_suffix(".git").unwrap_or(url);
        let plain = url.starts_with("https://") && !url.contains(char::is_whitespace);
        if plain && !out.iter().any(|(_, u)| u == url) {
            out.push((name, url.to_owned()));
        }
    }
    out
}

/// What an installed extension's page shows beyond the [`Extension`] itself (decision 13).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub gives: Vec<Gift>,
    pub readme: Option<String>,
    pub changelog: Option<String>,
    pub licence: String,
    pub links: Vec<(&'static str, String)>,
    /// The picture key of its icon: `file:` and its path.
    pub icon: Option<String>,
}

/// The most of a README or a changelog that is read.
const MAX_DOC: u64 = 1 << 20;

/// Reads an extension's page from its folder, or from the built-in table: what its manifest
/// gives, its README and its changelog. What can't be read is left out.
pub fn about(e: &Extension) -> About {
    let builtin = e.dir.file_name().and_then(|n| {
        let files = BUILTIN.iter().find(|(id, _)| *id == n.to_string_lossy());
        files.filter(|_| e.builtin).map(|f| f.1)
    });
    let read = |name: &str| -> Option<String> {
        match builtin {
            Some(files) => embedded(files, name).map(str::to_owned),
            None => std::fs::read_to_string(e.dir.join(name)).ok(),
        }
    };
    let json = |name: &str| -> serde_json::Value {
        read(name)
            .and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    };
    // `README.md` in any case, as the packaging tools leave it.
    let doc = |want: &str| -> Option<String> {
        let entries = std::fs::read_dir(&e.dir)
            .ok()
            .filter(|_| builtin.is_none())?;
        let file = entries
            .flatten()
            .map(|f| f.path())
            .find(|p| p.is_file() && name_of(p).eq_ignore_ascii_case(want))?;
        let small = std::fs::metadata(&file).is_ok_and(|m| m.len() <= MAX_DOC);
        std::fs::read_to_string(file).ok().filter(|_| small)
    };
    let manifest = json("package.json");
    About {
        gives: gives(&manifest, &json("package.nls.json")),
        readme: doc("readme.md"),
        changelog: doc("changelog.md"),
        licence: manifest["license"].as_str().unwrap_or_default().to_owned(),
        links: links(&manifest),
        icon: e.icon.as_ref().map(|p| format!("file:{}", p.display())),
    }
}

/// One snippet from an extension's snippet file (ADR 0020 decision 9).
#[derive(Clone, Debug, PartialEq)]
pub struct Snippet {
    /// What is typed to find it.
    pub prefix: String,
    pub name: String,
    /// Its text, in the snippet syntax: `$1`, `${1:placeholder}`, `$0`.
    pub body: String,
    pub description: String,
}

/// A task an extension offers for folders that hold a certain file.
#[derive(Clone, Debug, PartialEq)]
pub struct OfferedTask {
    /// A file or folder that must be in the open folder's root, such as `Cargo.toml`;
    /// `None` offers the task everywhere.
    pub when: Option<String>,
    pub task: crate::tasks::Task,
}

impl OfferedTask {
    /// What it runs, as a person reads it and as the allow list keeps it.
    pub fn line(&self) -> String {
        let t = &self.task;
        let run = match (&t.command, &t.program) {
            (Some(c), _) => c.clone(),
            (None, Some(p)) => std::iter::once(p.as_str())
                .chain(t.args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
            (None, None) => String::new(),
        };
        // Its environment is part of what the user allows.
        let env: String = t.env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
        format!("task {}: {env}{run}", t.name)
    }
}

/// A colour theme an extension offers (ADR 0020 decision 8).
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeRef {
    pub label: String,
    /// It is a dark theme (`uiTheme` `vs-dark` or `hc-black`).
    pub dark: bool,
    pub path: PathBuf,
}

/// What a program an extension names is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    /// A language server (`atomacode.languageServers`).
    Server,
    /// A formatter that reads the text on stdin and writes it to stdout
    /// (`atomacode.formatters`).
    Formatter,
}

/// A program an extension asks AtomaCode to start for some files. It is a program on `PATH`
/// or an absolute path, never a file of the extension.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub kind: ProgramKind,
    /// A server's name: its Output channel and its `[lsp.<name>]` key. Empty for a formatter.
    pub name: String,
    /// A server's name as people read it (`label`, else its name): its status-bar chip, its
    /// install sheet and its Output channel. `JavaScript and TypeScript` for `typescript`.
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    /// File endings it is for (no dot, lower case), each with its LSP language id.
    pub files: Vec<(String, String)>,
    /// Language ids it is for: [`files_of`] adds the endings extensions give them.
    pub languages: Vec<String>,
    /// A server's `workspace/configuration` answer and the section it is given for.
    pub settings: serde_json::Value,
    pub section: Option<String>,
    /// A server's `initializationOptions`, sent in its `initialize` request; null sends none.
    pub init_options: serde_json::Value,
    /// How to get the program when it is missing: a command line for a terminal, and a
    /// sentence for when there is no such command. AtomaCode offers them only for its own
    /// list of known servers (ADR 0020 decision 4): an installed extension's are not used.
    pub install: Option<String>,
    pub install_help: Option<String>,
    /// `runsProjectCode`: the server runs code of the folder it is started in (build
    /// scripts, its toolchain, programs found there), so it waits until that folder is
    /// trusted (ADR 0007, amended 2026-11-15). AtomaCode's own list says it for each of its
    /// servers; an installed extension's servers need Allow instead.
    pub runs_project_code: bool,
}

impl Program {
    /// The command line as a person reads it, and as the allow list keeps it.
    pub fn line(&self) -> String {
        std::iter::once(self.command.as_str())
            .chain(self.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A `contributes.languages` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Language {
    pub id: String,
    /// File-name endings, lower case, as written: `.rs`, `.d.ts`.
    pub extensions: Vec<String>,
    /// Whole file names, lower case: `makefile`.
    pub filenames: Vec<String>,
    /// The line-comment token and block-comment pair from its language configuration.
    pub comment: Option<String>,
    pub block_comment: Option<(String, String)>,
}

/// A `contributes.grammars` entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Grammar {
    /// The language it colours; `None` for a grammar that others include or that injects.
    pub language: Option<String>,
    pub scope: String,
    pub path: PathBuf,
    /// The grammar's text, for a built-in extension: `path` is then only a name.
    pub embedded: Option<&'static str>,
    pub inject_to: Vec<String>,
}

/// A built-in extension's files: (path inside it, content).
type Files = &'static [(&'static str, &'static str)];

/// The extensions compiled into AtomaCode (ADR 0020 decision 11): colours for the file types
/// every project has and for the main programming languages, so code has its colours with
/// no install. Each manifest is AtomaCode's own; the grammars and language configurations
/// are third-party files, unchanged (`builtin/README.md`). In folder-name order.
const BUILTIN: &[(&str, Files)] = &[
    (
        "atomacode.cpp",
        &[
            ("package.json", include_str!("../builtin/cpp/package.json")),
            (
                "c.tmLanguage.json",
                include_str!("../builtin/cpp/c.tmLanguage.json"),
            ),
            (
                "cpp.embedded.macro.tmLanguage.json",
                include_str!("../builtin/cpp/cpp.embedded.macro.tmLanguage.json"),
            ),
            (
                "cpp.tmLanguage.json",
                include_str!("../builtin/cpp/cpp.tmLanguage.json"),
            ),
            (
                "cuda-cpp.tmLanguage.json",
                include_str!("../builtin/cpp/cuda-cpp.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/cpp/language-configuration.json"),
            ),
            (
                "platform.tmLanguage.json",
                include_str!("../builtin/cpp/platform.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.csharp",
        &[
            (
                "package.json",
                include_str!("../builtin/csharp/package.json"),
            ),
            (
                "csharp.tmLanguage.json",
                include_str!("../builtin/csharp/csharp.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/csharp/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.css",
        &[
            ("package.json", include_str!("../builtin/css/package.json")),
            (
                "css.tmLanguage.json",
                include_str!("../builtin/css/css.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/css/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.go",
        &[
            ("package.json", include_str!("../builtin/go/package.json")),
            (
                "go.tmLanguage.json",
                include_str!("../builtin/go/go.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/go/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.html",
        &[
            ("package.json", include_str!("../builtin/html/package.json")),
            (
                "html.tmLanguage.json",
                include_str!("../builtin/html/html.tmLanguage.json"),
            ),
            (
                "html-derivative.tmLanguage.json",
                include_str!("../builtin/html/html-derivative.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/html/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.java",
        &[
            ("package.json", include_str!("../builtin/java/package.json")),
            (
                "java.tmLanguage.json",
                include_str!("../builtin/java/java.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/java/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.javascript",
        &[
            (
                "package.json",
                include_str!("../builtin/javascript/package.json"),
            ),
            (
                "JavaScript.tmLanguage.json",
                include_str!("../builtin/javascript/JavaScript.tmLanguage.json"),
            ),
            (
                "javascript-language-configuration.json",
                include_str!("../builtin/javascript/javascript-language-configuration.json"),
            ),
            (
                "JavaScriptReact.tmLanguage.json",
                include_str!("../builtin/javascript/JavaScriptReact.tmLanguage.json"),
            ),
            (
                "tags-language-configuration.json",
                include_str!("../builtin/javascript/tags-language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.json",
        &[
            ("package.json", include_str!("../builtin/json/package.json")),
            (
                "JSON.tmLanguage.json",
                include_str!("../builtin/json/JSON.tmLanguage.json"),
            ),
            (
                "JSONC.tmLanguage.json",
                include_str!("../builtin/json/JSONC.tmLanguage.json"),
            ),
            (
                "JSONL.tmLanguage.json",
                include_str!("../builtin/json/JSONL.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/json/language-configuration.json"),
            ),
        ],
    ),
    (
        "atomacode.markdown",
        &[
            (
                "package.json",
                include_str!("../builtin/markdown/package.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/markdown/language-configuration.json"),
            ),
            (
                "markdown.tmLanguage.json",
                include_str!("../builtin/markdown/markdown.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.python",
        &[
            (
                "package.json",
                include_str!("../builtin/python/package.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/python/language-configuration.json"),
            ),
            (
                "MagicPython.tmLanguage.json",
                include_str!("../builtin/python/MagicPython.tmLanguage.json"),
            ),
            (
                "MagicRegExp.tmLanguage.json",
                include_str!("../builtin/python/MagicRegExp.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.rust",
        &[
            ("package.json", include_str!("../builtin/rust/package.json")),
            (
                "language-configuration.json",
                include_str!("../builtin/rust/language-configuration.json"),
            ),
            (
                "rust.tmLanguage.json",
                include_str!("../builtin/rust/rust.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.shellscript",
        &[
            (
                "package.json",
                include_str!("../builtin/shellscript/package.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/shellscript/language-configuration.json"),
            ),
            (
                "shell-unix-bash.tmLanguage.json",
                include_str!("../builtin/shellscript/shell-unix-bash.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.toml",
        &[
            ("package.json", include_str!("../builtin/toml/package.json")),
            (
                "language-configuration.json",
                include_str!("../builtin/toml/language-configuration.json"),
            ),
            (
                "toml.tmLanguage.json",
                include_str!("../builtin/toml/toml.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.typescript",
        &[
            (
                "package.json",
                include_str!("../builtin/typescript/package.json"),
            ),
            (
                "jsdoc.js.injection.tmLanguage.json",
                include_str!("../builtin/typescript/jsdoc.js.injection.tmLanguage.json"),
            ),
            (
                "jsdoc.ts.injection.tmLanguage.json",
                include_str!("../builtin/typescript/jsdoc.ts.injection.tmLanguage.json"),
            ),
            (
                "language-configuration.json",
                include_str!("../builtin/typescript/language-configuration.json"),
            ),
            (
                "TypeScript.tmLanguage.json",
                include_str!("../builtin/typescript/TypeScript.tmLanguage.json"),
            ),
            (
                "TypeScriptReact.tmLanguage.json",
                include_str!("../builtin/typescript/TypeScriptReact.tmLanguage.json"),
            ),
        ],
    ),
    (
        "atomacode.yaml",
        &[
            ("package.json", include_str!("../builtin/yaml/package.json")),
            (
                "language-configuration.json",
                include_str!("../builtin/yaml/language-configuration.json"),
            ),
            (
                "yaml.tmLanguage.json",
                include_str!("../builtin/yaml/yaml.tmLanguage.json"),
            ),
        ],
    ),
    // AtomaCode's own data: no third-party file.
    (
        "atomacode.language-servers",
        &[(
            "package.json",
            include_str!("../builtin/servers/package.json"),
        )],
    ),
];

/// The built-in extensions. They come after the installed ones, so an installed extension
/// for the same language wins.
pub fn builtin() -> Vec<Extension> {
    BUILTIN
        .iter()
        .filter_map(|(id, files)| {
            let dir = Path::new("(built in)").join(id);
            // A test checks that each one loads with no problem.
            let mut e = load(&dir, Some(files), &mut Vec::new()).ok()?;
            e.builtin = true;
            Some(e)
        })
        .collect()
}

fn embedded(files: Files, rel: &str) -> Option<&'static str> {
    let rel = rel.trim_start_matches("./");
    files.iter().find(|(name, _)| *name == rel).map(|f| f.1)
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
    icon: String,
    main: Option<serde_json::Value>,
    browser: Option<serde_json::Value>,
    contributes: Contributes,
    atomacode: RawAtoma,
}

/// The top-level `atomacode` object: what VS Code extensions do in JavaScript, as data.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawAtoma {
    language_servers: Vec<RawProgram>,
    formatters: Vec<RawProgram>,
    tasks: Vec<serde_json::Value>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawProgram {
    name: String,
    label: Option<String>,
    command: String,
    args: Vec<String>,
    /// Language ids: every file ending the installed extensions give them.
    languages: Vec<String>,
    /// File endings, each with the language id the server is told: `{ "rs": "rust" }`.
    extensions: std::collections::BTreeMap<String, String>,
    settings: serde_json::Value,
    settings_section: Option<String>,
    initialization_options: serde_json::Value,
    install: Option<String>,
    install_help: Option<String>,
    runs_project_code: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Contributes {
    languages: Vec<RawLanguage>,
    grammars: Vec<RawGrammar>,
    themes: Vec<RawTheme>,
    #[serde(rename = "problemMatchers")]
    problem_matchers: Vec<serde_json::Value>,
    /// Patterns a matcher names as `$name`.
    #[serde(rename = "problemPatterns")]
    problem_patterns: Vec<serde_json::Value>,
    snippets: Vec<RawSnippets>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct RawSnippets {
    language: String,
    path: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawTheme {
    label: String,
    id: String,
    ui_theme: String,
    path: String,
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
        match load(&d, None, &mut problems) {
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
pub fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    rel.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then(|| dir.join(rel))
}

/// Reads the extension in `dir`, or the built-in one whose files are `files`.
fn load(dir: &Path, files: Option<Files>, problems: &mut Vec<String>) -> Result<Extension, String> {
    // One of its files, by the path its manifest gives.
    let read = |rel: &str| -> Result<String, String> {
        match files {
            Some(f) => embedded(f, rel)
                .map(str::to_owned)
                .ok_or_else(|| "it isn't in the extension".to_owned()),
            None => {
                let path = inside(dir, rel).ok_or("it points outside the extension")?;
                std::fs::read_to_string(path).map_err(|e| format!("can't read it: {e}"))
            }
        }
    };
    let text = read("package.json").map_err(|e| format!("package.json: {e}"))?;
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
            let (comment, block_comment) = l
                .configuration
                .as_deref()
                .map(|c| {
                    let found = read(c).and_then(|text| comments(&text));
                    found.unwrap_or_else(|e| {
                        problems.push(format!("Extension {id}: {c}: {e}"));
                        (None, None)
                    })
                })
                .unwrap_or_default();
            Language {
                id: l.id,
                extensions: l.extensions.iter().map(|e| e.to_lowercase()).collect(),
                filenames: l.filenames.iter().map(|f| f.to_lowercase()).collect(),
                comment,
                block_comment,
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
                embedded: files.and_then(|f| embedded(f, &g.path)),
                inject_to: g.inject_to,
            })
        })
        .collect();
    // `%key%` texts are in package.nls.json, as a string or as `{ "message": … }`.
    let nls: serde_json::Value = read("package.nls.json")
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
    let themes = m
        .contributes
        .themes
        .into_iter()
        .filter_map(|t| {
            let path = inside(dir, &t.path)?;
            let label = [text(t.label), t.id, name_of(&path)]
                .into_iter()
                .find(|l| !l.is_empty())?;
            let dark = matches!(t.ui_theme.as_str(), "vs-dark" | "hc-black");
            Some(ThemeRef { label, dark, path })
        })
        .collect();
    let mut programs = Vec::new();
    for (kind, list) in [
        (ProgramKind::Server, m.atomacode.language_servers),
        (ProgramKind::Formatter, m.atomacode.formatters),
    ] {
        for raw in list {
            match program(kind, raw) {
                Ok(p) => programs.push(p),
                Err(e) => problems.push(format!("Extension {id}: {e}")),
            }
        }
    }
    let snippets = m
        .contributes
        .snippets
        .iter()
        .filter(|s| !s.language.is_empty())
        .filter_map(|s| Some((s.language.clone(), inside(dir, &s.path)?)))
        .collect();
    let mut matchers = Vec::new();
    for v in &m.contributes.problem_matchers {
        match matcher(v, &m.contributes.problem_patterns) {
            Ok(found) => matchers.push(found),
            Err(e) => problems.push(format!("Extension {id}: {e}")),
        }
    }
    let mut tasks = Vec::new();
    for v in m.atomacode.tasks {
        match offered_task(v) {
            Ok(t) => tasks.push(t),
            Err(e) => problems.push(format!("Extension {id}: {e}")),
        }
    }
    Ok(Extension {
        id,
        title: if title.is_empty() { m.name } else { title },
        description: text(m.description),
        version: m.version,
        dir: dir.to_path_buf(),
        has_code: m.main.is_some() || m.browser.is_some(),
        builtin: false,
        languages,
        grammars,
        programs,
        themes,
        matchers,
        tasks,
        snippets,
        // A picture file of its own; a built-in one has none.
        icon: inside(dir, &m.icon).filter(|_| files.is_none() && !m.icon.is_empty()),
    })
}

/// One `contributes.problemMatchers` entry as a matcher AtomaCode can run: a single pattern
/// that names its file, line and message groups. Its regular expression is JavaScript's, and
/// must also be one the `regex` crate takes.
fn matcher(
    v: &serde_json::Value,
    patterns: &[serde_json::Value],
) -> Result<(String, crate::tasks::Matcher), String> {
    let name = v["name"].as_str().filter(|n| !n.is_empty());
    let name = name.ok_or("a problem matcher needs a name")?;
    // The pattern itself, or the name of one of the extension's `problemPatterns`.
    let p = match v["pattern"].as_str().map(|r| r.trim_start_matches('$')) {
        Some(wanted) => patterns
            .iter()
            .find(|p| p["name"].as_str() == Some(wanted))
            .ok_or_else(|| format!("problem matcher {name}: it has no pattern named {wanted}"))?,
        None => &v["pattern"],
    };
    let regexp = p["regexp"].as_str().ok_or_else(|| {
        format!("problem matcher {name}: only one pattern with a regexp is supported")
    })?;
    regex::Regex::new(regexp).map_err(|e| {
        let why = e.to_string();
        let why = why.lines().last().unwrap_or_default().trim();
        format!("problem matcher {name}: its regexp can't be used ({why})")
    })?;
    let group = |key: &str| p[key].as_u64().map(|n| n as usize);
    // The place is a `line` group, or one `location` group holding `line` or `line,column`.
    let location = group("location");
    let (Some(file), Some(line), Some(message)) =
        (group("file"), group("line").or(location), group("message"))
    else {
        return Err(format!(
            "problem matcher {name}: its pattern needs file, line and message"
        ));
    };
    let found = crate::tasks::Matcher::Custom {
        regex: regexp.to_owned(),
        file,
        line,
        column: group("column"),
        severity: group("severity"),
        message,
        location,
    };
    Ok((name.to_owned(), found))
}

/// One `atomacode.tasks` entry: a task as in `tasks.toml`, with an optional `when`.
fn offered_task(mut v: serde_json::Value) -> Result<OfferedTask, String> {
    let when = v.as_object_mut().and_then(|o| o.remove("when"));
    let when = when.and_then(|w| w.as_str().map(str::to_owned));
    // The folder's own file names only: a task is not offered by looking outside it.
    if when
        .as_deref()
        .is_some_and(|w| inside(Path::new(""), w).is_none())
    {
        return Err("a task's when must be a path inside the folder".to_owned());
    }
    let task: crate::tasks::Task =
        serde_json::from_value(v).map_err(|e| format!("a task can't be read: {e}"))?;
    if task.command.is_some() == task.program.is_some() {
        return Err(format!(
            "task {} needs exactly one of command and program",
            task.name
        ));
    }
    Ok(OfferedTask { when, task })
}

/// One `atomacode.languageServers` or `atomacode.formatters` entry, checked.
fn program(kind: ProgramKind, raw: RawProgram) -> Result<Program, String> {
    let what = match kind {
        ProgramKind::Server => "a language server",
        ProgramKind::Formatter => "a formatter",
    };
    let command = raw.command.trim();
    // A program on PATH or an absolute path (ADR 0020 decision 3): a relative path would
    // be a file of the extension, or of whatever folder is open.
    let named = !command.is_empty() && !command.contains(['/', '\\']);
    if !named && !Path::new(command).is_absolute() {
        return Err(format!(
            "{what} needs a command that is a program name or an absolute path, not {command:?}"
        ));
    }
    if kind == ProgramKind::Server && raw.name.trim().is_empty() {
        return Err(format!("{what} needs a name"));
    }
    if raw.languages.is_empty() && raw.extensions.is_empty() {
        return Err(format!("{what} needs languages or extensions"));
    }
    let name = raw.name.trim().to_owned();
    Ok(Program {
        kind,
        label: raw
            .label
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| name.clone()),
        name,
        command: command.to_owned(),
        args: raw.args,
        files: raw
            .extensions
            .into_iter()
            .map(|(ending, id)| (ending.trim_start_matches('.').to_lowercase(), id))
            .collect(),
        languages: raw.languages,
        settings: raw.settings,
        section: raw.settings_section,
        init_options: raw.initialization_options,
        install: raw.install.filter(|c| !c.trim().is_empty()),
        install_help: raw.install_help.filter(|c| !c.trim().is_empty()),
        runs_project_code: raw.runs_project_code.unwrap_or(false),
    })
}

/// The file in the config folder that lists the programs the user let extensions start.
const ALLOW_FILE: &str = "extension-programs.toml";

#[derive(serde::Serialize, Deserialize, Default)]
struct AllowFile {
    #[serde(default)]
    allowed: Vec<String>,
}

/// How a program is kept in the allow list: by its extension and its whole command line, so
/// an update that changes the command asks again.
pub fn allow_key(e: &Extension, p: &Program) -> String {
    format!("{}|{}", e.id, p.line())
}

/// The programs the user allowed (ADR 0020 decision 3). A missing or broken file allows
/// none.
pub fn allowed(config: &Path) -> Vec<String> {
    std::fs::read_to_string(config.join(ALLOW_FILE))
        .ok()
        .and_then(|t| toml::from_str::<AllowFile>(&t).ok())
        .unwrap_or_default()
        .allowed
}

/// The allow-list key of every program and task of `e`.
pub fn allow_keys(e: &Extension) -> Vec<String> {
    let programs = e.programs.iter().map(|p| allow_key(e, p));
    let tasks = e.tasks.iter().map(|t| format!("{}|{}", e.id, t.line()));
    programs.chain(tasks).collect()
}

/// Allows every program and task of `e`, or takes them all back.
pub fn set_allowed(config: &Path, e: &Extension, on: bool) -> std::io::Result<()> {
    let mut list = allowed(config);
    let keys = allow_keys(e);
    list.retain(|k| !keys.contains(k));
    if on {
        list.extend(keys);
    }
    std::fs::create_dir_all(config)?;
    let text = toml::to_string(&AllowFile { allowed: list }).map_err(std::io::Error::other)?;
    crate::files::write_atomic(&config.join(ALLOW_FILE), text.as_bytes())
}

/// The most a snippet file may hold: a larger one is not read.
const MAX_SNIPPETS: u64 = 2 << 20;

/// Text that a snippet file gives as one string or as a list of lines.
fn lines(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Array(a) => Some(
            a.iter()
                .filter_map(|l| l.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

/// The snippets in one snippet file: an object of named entries, each with a `prefix` (one
/// or several), a `body` and maybe a `description`. The file may hold comments.
fn read_snippets(path: &Path) -> Result<Vec<Snippet>, String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_SNIPPETS) {
        return Err("it is too large".to_owned());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("can't read it: {e}"))?;
    let v: serde_json::Value =
        serde_json::from_str(&strip_jsonc(&text)).map_err(|e| e.to_string())?;
    let entries = v.as_object().ok_or("it isn't a list of snippets")?;
    let mut out = Vec::new();
    for (name, s) in entries {
        let Some(body) = lines(&s["body"]) else {
            continue;
        };
        let prefixes: Vec<&str> = match &s["prefix"] {
            serde_json::Value::String(p) => vec![p.as_str()],
            serde_json::Value::Array(a) => a.iter().filter_map(|p| p.as_str()).collect(),
            _ => Vec::new(),
        };
        for prefix in prefixes.into_iter().filter(|p| !p.is_empty()) {
            out.push(Snippet {
                prefix: prefix.to_owned(),
                name: name.clone(),
                body: body.clone(),
                description: lines(&s["description"]).unwrap_or_default(),
            });
        }
    }
    Ok(out)
}

/// Every extension's snippets by simple file ending (`rs`, not `d.ts`): a snippet file is
/// for a language, and the language's endings come from all the extensions. Lua and Luau
/// share theirs, as AtomaCode's own lexer treats both. A broken file is skipped and reported.
pub fn snippets(
    extensions: &[Extension],
) -> (std::collections::HashMap<String, Vec<Snippet>>, Vec<String>) {
    let mut by_ending: std::collections::HashMap<String, Vec<Snippet>> = Default::default();
    let mut problems = Vec::new();
    for e in extensions {
        for (language, path) in &e.snippets {
            let found = match read_snippets(path) {
                // A file with nothing usable gives its file types no empty list.
                Ok(found) if found.is_empty() => continue,
                Ok(found) => found,
                Err(err) => {
                    problems.push(format!("Extension {}: {}: {err}", e.id, name_of(path)));
                    continue;
                }
            };
            let mut endings: Vec<String> = extensions
                .iter()
                .flat_map(|x| &x.languages)
                .filter(|l| &l.id == language)
                .flat_map(|l| &l.extensions)
                .filter_map(|x| x.strip_prefix('.'))
                .filter(|x| !x.is_empty() && !x.contains('.'))
                .map(str::to_owned)
                .collect();
            if matches!(language.as_str(), "lua" | "luau") {
                endings.extend(["lua".to_owned(), "luau".to_owned()]);
            }
            endings.sort();
            endings.dedup();
            for ending in endings {
                by_ending
                    .entry(ending)
                    .or_default()
                    .extend(found.iter().cloned());
            }
        }
    }
    (by_ending, problems)
}

/// The file in the config folder that names the colour theme in use.
const THEME_FILE: &str = "colour-theme.toml";

/// The colour theme the user chose: its extension's id and its label.
#[derive(serde::Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ThemeChoice {
    pub extension: String,
    pub label: String,
}

/// The chosen colour theme, if one is set and readable.
pub fn chosen_theme(config: &Path) -> Option<ThemeChoice> {
    let text = std::fs::read_to_string(config.join(THEME_FILE)).ok()?;
    toml::from_str(&text).ok()
}

/// Keeps the choice, or forgets it for `None`: AtomaCode's own colours.
pub fn set_chosen_theme(config: &Path, choice: Option<&ThemeChoice>) -> std::io::Result<()> {
    let file = config.join(THEME_FILE);
    let Some(choice) = choice else {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    std::fs::create_dir_all(config)?;
    let text = toml::to_string(choice).map_err(std::io::Error::other)?;
    crate::files::write_atomic(&file, text.as_bytes())
}

/// The theme `choice` names among `extensions`, while its extension is installed.
pub fn find_theme<'a>(extensions: &'a [Extension], choice: &ThemeChoice) -> Option<&'a ThemeRef> {
    let e = extensions.iter().find(|e| e.id == choice.extension)?;
    e.themes.iter().find(|t| t.label == choice.label)
}

/// Whether the colour theme in use is a dark one, read before the app exists: AtomaCode's
/// own light or dark look follows it (ADR 0020 decision 8).
pub fn chosen_theme_is_dark(config: Option<&Path>, state: Option<&Path>) -> Option<bool> {
    let choice = chosen_theme(config?)?;
    let (found, _) = scan(&dir(state?));
    find_theme(&found, &choice).map(|t| t.dark)
}

/// The files `p` is for: its own endings, and for each of its languages the simple endings
/// (`rs`, not `d.ts`) that any of `extensions` gives that language. Each ending once, as
/// (ending, LSP language id).
pub fn files_of(p: &Program, extensions: &[Extension]) -> Vec<(String, String)> {
    let mut files = p.files.clone();
    for id in &p.languages {
        let endings = extensions
            .iter()
            .flat_map(|e| &e.languages)
            .filter(|l| &l.id == id)
            .flat_map(|l| &l.extensions)
            .filter_map(|e| e.strip_prefix('.'))
            .filter(|e| !e.is_empty() && !e.contains('.'));
        files.extend(endings.map(|e| (e.to_owned(), id.clone())));
    }
    files.sort();
    files.dedup_by(|a, b| a.0 == b.0);
    files
}
/// The line token and block pair of a language configuration: `comments.lineComment` (a
/// string, or `{ "comment": … }`) and `comments.blockComment` (`[open, close]`).
type CommentSyntax = (Option<String>, Option<(String, String)>);
fn comments(text: &str) -> Result<CommentSyntax, String> {
    let v: serde_json::Value =
        serde_json::from_str(&strip_jsonc(text)).map_err(|e| e.to_string())?;
    let c = &v["comments"]["lineComment"];
    let line = c
        .as_str()
        .or_else(|| c["comment"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let b = &v["comments"]["blockComment"];
    let block = match (b[0].as_str(), b[1].as_str()) {
        (Some(o), Some(c)) if !o.is_empty() && !c.is_empty() => Some((o.to_owned(), c.to_owned())),
        _ => None,
    };
    Ok((line, block))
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
                block_comment: Some(("/*".into(), "*/".into())),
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
                .any(|p| p.contains("package.json: can't read it"))
        );
        assert!(
            problems
                .iter()
                .any(|p| p.contains("points outside the extension"))
        );
    }

    /// Writes `acme.tools`: a server for the toy language and `.x` files, a formatter, and
    /// four entries that must be refused.
    pub fn write_tools(root: &Path) -> PathBuf {
        let dir = root.join("acme.tools-1.0.0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{ "name": "tools", "publisher": "acme", "version": "1.0.0", "atomacode": {
                "languageServers": [
                    { "name": "toy-ls", "command": " toy-ls ", "args": ["--stdio"],
                      "languages": ["toy"], "extensions": { ".X": "ex" },
                      "settings": { "lint": true }, "settingsSection": "toy" },
                    { "name": "inside", "command": "./bin/server", "languages": ["toy"] },
                    { "name": "inside-too", "command": "bin\\server.exe", "languages": ["toy"] },
                    { "command": "nameless", "languages": ["toy"] },
                    { "name": "no-files", "command": "x" }
                ],
                "formatters": [
                    { "command": "toyfmt", "args": ["-"], "languages": ["toy"] }
                ] } }"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn the_atomacode_entries_name_programs_on_path_only() {
        let t = Temp::new("programs");
        write_toy(&t.0);
        write_tools(&t.0);
        let (found, problems) = scan(&t.0);
        assert_eq!(problems.len(), 4, "{problems:#?}");
        for (i, part) in [
            "program name or an absolute path, not \"./bin/server\"",
            "program name or an absolute path, not \"bin\\\\server.exe\"",
            "a language server needs a name",
            "needs languages or extensions",
        ]
        .iter()
        .enumerate()
        {
            assert!(
                problems[i].starts_with("Extension acme.tools: "),
                "{}",
                problems[i]
            );
            assert!(problems[i].contains(part), "{}", problems[i]);
        }
        let tools = found.iter().find(|e| e.id == "acme.tools").unwrap();
        assert_eq!(tools.programs.len(), 2);
        let (server, fmt) = (&tools.programs[0], &tools.programs[1]);
        assert_eq!(
            (server.kind, server.name.as_str()),
            (ProgramKind::Server, "toy-ls")
        );
        assert_eq!(server.line(), "toy-ls --stdio");
        assert_eq!(server.section.as_deref(), Some("toy"));
        assert_eq!(server.settings["lint"], true);
        // Its own endings, and the simple endings of its languages across all extensions:
        // `.toy` is from acme.toy; `.d.toy` is not a simple ending.
        assert_eq!(
            files_of(server, &found),
            [
                ("toy".to_owned(), "toy".to_owned()),
                ("x".to_owned(), "ex".to_owned())
            ]
        );
        assert_eq!(
            (fmt.kind, fmt.line().as_str()),
            (ProgramKind::Formatter, "toyfmt -")
        );
        assert_eq!(
            files_of(fmt, &found),
            [("toy".to_owned(), "toy".to_owned())]
        );
        assert_eq!(files_of(fmt, &[]), [], "its language's extension is gone");

        // The allow list: nothing at first; then both programs; a changed command line
        // would have another key.
        let config = t.0.join("config");
        assert_eq!(allowed(&config), Vec::<String>::new());
        set_allowed(&config, tools, true).unwrap();
        set_allowed(&config, tools, true).unwrap();
        assert_eq!(
            allowed(&config),
            ["acme.tools|toy-ls --stdio", "acme.tools|toyfmt -"]
        );
        assert_eq!(allow_key(tools, server), "acme.tools|toy-ls --stdio");
        set_allowed(&config, tools, false).unwrap();
        assert_eq!(allowed(&config), Vec::<String>::new());
    }

    #[test]
    fn themes_are_listed_and_the_choice_is_kept() {
        let t = Temp::new("themes");
        let dir = t.0.join("extensions").join("acme.looks-1.0.0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{ "name": "looks", "publisher": "acme", "contributes": { "themes": [
                { "label": "Night", "uiTheme": "vs-dark", "path": "./themes/night.json" },
                { "id": "day", "uiTheme": "vs", "path": "./themes/day.json" },
                { "uiTheme": "hc-black", "path": "./themes/contrast.json" },
                { "label": "Outside", "path": "../../other.json" } ] } }"#,
        )
        .unwrap();
        let (found, problems) = scan(&t.0.join("extensions"));
        assert_eq!(problems, Vec::<String>::new());
        // The label, else the id, else the file's name; a path outside is dropped.
        let got: Vec<(&str, bool)> = found[0]
            .themes
            .iter()
            .map(|t| (t.label.as_str(), t.dark))
            .collect();
        assert_eq!(
            got,
            [("Night", true), ("day", false), ("contrast.json", true)]
        );
        assert_eq!(found[0].themes[0].path, dir.join("./themes/night.json"));

        let config = t.0.join("config");
        assert_eq!(chosen_theme(&config), None);
        set_chosen_theme(&config, None).unwrap();
        let night = ThemeChoice {
            extension: "acme.looks".into(),
            label: "Night".into(),
        };
        set_chosen_theme(&config, Some(&night)).unwrap();
        assert_eq!(chosen_theme(&config), Some(night.clone()));
        assert_eq!(find_theme(&found, &night).map(|t| t.dark), Some(true));
        // Before the app exists, for its own light or dark look.
        assert_eq!(chosen_theme_is_dark(Some(&config), Some(&t.0)), Some(true));
        assert_eq!(chosen_theme_is_dark(Some(&config), None), None);
        // A theme whose extension is gone is not found; forgetting the choice removes the file.
        let gone = ThemeChoice {
            extension: "acme.gone".into(),
            label: "Night".into(),
        };
        assert!(find_theme(&found, &gone).is_none());
        set_chosen_theme(&config, None).unwrap();
        assert_eq!(chosen_theme(&config), None);
        assert_eq!(chosen_theme_is_dark(Some(&config), Some(&t.0)), None);
    }

    #[test]
    fn snippets_matchers_and_tasks_are_read_and_bad_ones_reported() {
        let t = Temp::new("more");
        write_toy(&t.0);
        let dir = t.0.join("acme.more-1.0.0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            r#"{ "name": "more", "publisher": "acme", "contributes": {
                "snippets": [ { "language": "toy", "path": "./toy.json" },
                              { "language": "luau", "path": "./luau.code-snippets" },
                              { "language": "toy", "path": "./broken.json" },
                              { "language": "toy", "path": "../outside.json" } ],
                "problemMatchers": [
                    { "name": "toyc", "pattern": { "regexp": "^(.+):(\\d+): (.*)$", "file": 1, "line": 2, "message": 3 } },
                    { "name": "multi", "pattern": [ { "regexp": "a" }, { "regexp": "b" } ] },
                    { "name": "look", "pattern": { "regexp": "(?<=x)y", "file": 1, "line": 2, "message": 3 } },
                    { "name": "bare", "pattern": { "regexp": "^(.+)$", "file": 1 } },
                    { "pattern": { "regexp": "x", "file": 1, "line": 1, "message": 1 } },
                    { "name": "byref", "pattern": "$place" },
                    { "name": "lost", "pattern": "$nowhere" } ],
                "problemPatterns": [
                    { "name": "place", "regexp": "^(.*)\\((\\d+)\\): (.*)$", "file": 1, "location": 2, "message": 3 } ] },
              "atomacode": { "tasks": [
                    { "name": "toy build", "command": "toyc build", "when": "Toyfile", "problem_matcher": "$toyc" },
                    { "name": "both", "command": "a", "program": "b" },
                    { "name": "far", "command": "a", "when": "../Toyfile" } ] } }"#,
        )
        .unwrap();
        fs::write(
            dir.join("toy.json"),
            r#"{
                // A loop, found by either word.
                "Loop": { "prefix": ["each", "loop"], "body": ["for ${1:x} in ${2:list} {", "\t$0", "}"],
                          "description": "A loop over a list" },
                "Plain": { "prefix": "fn", "body": "fn $1() {}" },
                "No body": { "prefix": "x" },
                "No prefix": { "body": "y" },
            }"#,
        )
        .unwrap();
        fs::write(
            dir.join("luau.code-snippets"),
            r#"{ "Print": { "prefix": "pr", "body": "print($0)" } }"#,
        )
        .unwrap();
        fs::write(dir.join("broken.json"), "[1, 2]").unwrap();
        let (found, problems) = scan(&t.0);
        let more = found.iter().find(|e| e.id == "acme.more").unwrap();
        assert_eq!(problems.len(), 7, "{problems:#?}");
        for part in [
            "problem matcher multi: only one pattern with a regexp is supported",
            "problem matcher look: its regexp can't be used",
            "problem matcher bare: its pattern needs file, line and message",
            "a problem matcher needs a name",
            "problem matcher lost: it has no pattern named nowhere",
            "task both needs exactly one of command and program",
            "a task's when must be a path inside the folder",
        ] {
            assert!(
                problems.iter().any(|p| p.contains(part)),
                "{part}: {problems:#?}"
            );
        }
        // One with its own pattern; one that names a pattern and gives the place as one group.
        let names: Vec<&str> = more.matchers.iter().map(|m| m.0.as_str()).collect();
        assert_eq!(names, ["toyc", "byref"]);
        let hits = crate::tasks::problems(
            &more.matchers[1].1,
            "src/a.toy(12): no such word\n",
            Path::new("/p"),
            "t",
        );
        let d = &hits[&Path::new("/p").join("src/a.toy")][0];
        assert_eq!(
            (d.range.start.line, d.message.as_str()),
            (11, "no such word")
        );
        assert_eq!(more.tasks.len(), 1);
        assert_eq!(more.tasks[0].when.as_deref(), Some("Toyfile"));
        assert_eq!(more.tasks[0].line(), "task toy build: toyc build");
        // A task is something to allow, like a program.
        assert_eq!(allow_keys(more), ["acme.more|task toy build: toyc build"]);

        // The snippet files: three in the manifest stay (one path left the folder).
        assert_eq!(more.snippets.len(), 3);
        let (by_ending, problems) = snippets(&found);
        assert_eq!(
            problems,
            ["Extension acme.more: broken.json: it isn't a list of snippets"]
        );
        // `toy` files, by acme.toy's language; Luau's snippets reach `.lua` too.
        let mut endings: Vec<&str> = by_ending.keys().map(String::as_str).collect();
        endings.sort();
        assert_eq!(endings, ["lua", "luau", "toy"]);
        let toy = &by_ending["toy"];
        let prefixes: Vec<&str> = toy.iter().map(|s| s.prefix.as_str()).collect();
        assert_eq!(
            prefixes,
            ["each", "loop", "fn"],
            "two prefixes, and the entries that lack a part are left out"
        );
        assert_eq!(toy[0].body, "for ${1:x} in ${2:list} {\n\t$0\n}");
        assert_eq!(
            (toy[0].name.as_str(), toy[0].description.as_str()),
            ("Loop", "A loop over a list")
        );
        assert_eq!(by_ending["lua"], by_ending["luau"]);
        assert_eq!(by_ending["luau"][0].body, "print($0)");
    }

    /// Each known server says how to get it: a command that starts with a tool AtomaCode
    /// can look for, or a sentence with where to download it (owner, 2026-11-15).
    #[test]
    fn each_known_server_says_how_to_install_it() {
        let all = builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        assert_eq!(list.programs.len(), 13);
        for p in &list.programs {
            match (&p.install, &p.install_help) {
                (Some(command), None) => {
                    let tool = command.split_whitespace().next().unwrap();
                    assert!(
                        ["npm", "cargo", "go", "rustup"].contains(&tool),
                        "{}: {command}",
                        p.name
                    );
                }
                (None, Some(help)) => assert!(help.contains("https://"), "{}: {help}", p.name),
                other => panic!("{}: one of install and installHelp, not {other:?}", p.name),
            }
        }
        let install = |name: &str| {
            let p = list.programs.iter().find(|p| p.name == name).unwrap();
            p.install.clone().unwrap()
        };
        assert_eq!(install("pyright"), "npm install -g pyright");
        assert_eq!(
            install("rust-analyzer"),
            "rustup component add rust-analyzer"
        );
        // TypeScript 7 has no tsserver.js, which typescript-language-server needs (measured
        // 2026-11-16 with typescript 7.0.2): the line pins 6.
        assert_eq!(
            install("typescript"),
            "npm install -g typescript-language-server typescript@6"
        );
        // An installed extension's own entries keep theirs out of the offer: only this
        // list's are used, and the app checks `builtin`.
        assert!(list.builtin);
    }

    /// Each known server has a label people read; its name stays the `[lsp.<name>]` key. A
    /// program without a label is shown by its name.
    #[test]
    fn a_server_is_shown_by_its_label() {
        let all = builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        let label = |name: &str| {
            let p = list.programs.iter().find(|p| p.name == name).unwrap();
            p.label.as_str()
        };
        assert_eq!(label("typescript"), "JavaScript and TypeScript");
        assert_eq!(label("pyright"), "Python (pyright)");
        assert!(
            list.programs.iter().all(|p| p.label != p.name),
            "each has one"
        );
        let raw = |label: &str| RawProgram {
            name: " srv ".into(),
            label: Some(label.into()),
            command: "srv".into(),
            languages: vec!["x".into()],
            ..RawProgram::default()
        };
        let p = program(ProgramKind::Server, raw(" Srv ")).unwrap();
        assert_eq!((p.name.as_str(), p.label.as_str()), ("srv", "Srv"));
        let p = program(ProgramKind::Server, raw("  ")).unwrap();
        assert_eq!(p.label, "srv");
    }

    /// Each known server says whether it runs the folder's code, and those that do wait for
    /// trust (ADR 0007, amended 2026-11-15, gives the reason for each).
    #[test]
    fn each_known_server_says_whether_it_runs_the_folders_code() {
        let raw: serde_json::Value =
            serde_json::from_str(include_str!("../builtin/servers/package.json")).unwrap();
        let entries = raw["atomacode"]["languageServers"].as_array().unwrap();
        for entry in entries {
            assert!(entry["runsProjectCode"].is_boolean(), "{}", entry["name"]);
        }
        let all = builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        let runs: Vec<&str> = list
            .programs
            .iter()
            .filter(|p| p.runs_project_code)
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(
            runs,
            [
                "rust-analyzer",
                "gopls",
                "clangd",
                "pyright",
                "typescript",
                "zls",
                "bash"
            ]
        );
    }

    #[test]
    fn the_built_in_server_list_is_well_formed() {
        let all = builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        let servers = &list.programs;
        assert_eq!(servers.len(), 13);
        let mut seen = std::collections::HashSet::new();
        for s in servers {
            assert_eq!(s.kind, ProgramKind::Server);
            // A plain program name: found on PATH, or left alone.
            assert!(
                !s.command.is_empty() && !s.command.contains(['/', '\\', ' ']),
                "{}",
                s.command
            );
            assert!(!s.files.is_empty() && s.languages.is_empty(), "{}", s.name);
            for (ending, id) in &s.files {
                assert!(!ending.is_empty() && !id.is_empty() && !ending.starts_with('.'));
                assert!(seen.insert(ending.clone()), "{ending} is served twice");
            }
            // Luau stays with luau-lsp.
            assert!(!s.files.iter().any(|f| f.0 == "lua" || f.0 == "luau"));
        }
        let ts = servers.iter().find(|s| s.name == "typescript").unwrap();
        assert_eq!(ts.line(), "typescript-language-server --stdio");
        assert!(
            ts.files
                .contains(&("tsx".to_owned(), "typescriptreact".to_owned()))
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

    /// An extension's page (decision 13): what its manifest gives AtomaCode, and what only
    /// VS Code would run.
    #[test]
    fn a_manifest_says_what_it_gives() {
        let manifest = serde_json::json!({
            "main": "./out/main.js",
            "contributes": {
                "languages": [
                    { "id": "toy", "aliases": ["%toy.name%", "toylang"],
                      "extensions": [".toy", ".d.toy"], "filenames": ["Toyfile"] },
                    { "id": "bare" },
                    { "id": "" }
                ],
                "grammars": [
                    { "language": "toy", "scopeName": "source.toy", "path": "a.json" },
                    { "language": "toy", "scopeName": "source.toy2", "path": "b.json" },
                    { "scopeName": "source.shared", "path": "c.json" }
                ],
                "themes": [
                    { "label": "Toy Night", "uiTheme": "vs-dark", "path": "n.json" },
                    { "id": "toy-day", "uiTheme": "vs", "path": "d.json" }
                ],
                "snippets": [{ "language": "toy", "path": "s.json" },
                             { "language": "toy", "path": "t.json" }],
                "problemMatchers": [{ "name": "toyc" }],
                "commands": [{ "command": "toy.run" }, { "command": "toy.stop" }],
                "configuration": [{ "properties": { "toy.a": {}, "toy.b": {} } },
                                  { "properties": { "toy.c": {} } }],
                "menus": { "editor/title": [{}, {}], "commandPalette": [{}] },
                "debuggers": [{ "type": "toy" }]
            },
            "atomacode": {
                "languageServers": [{ "name": "toy-ls", "command": "toy-ls", "args": ["--stdio"] }],
                "formatters": [{ "command": "toyfmt", "args": ["-"] }],
                "tasks": [{ "name": "toy build", "command": "toyc build" }]
            }
        });
        let nls = serde_json::json!({ "toy.name": "Toy" });
        let got: Vec<(&str, Vec<String>, bool)> = gives(&manifest, &nls)
            .into_iter()
            .map(|g| (g.title, g.lines, g.used))
            .collect();
        let s = |lines: &[&str]| lines.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            got,
            [
                ("Languages", s(&["Toy: .toy .d.toy Toyfile", "bare"]), true),
                (
                    "Colours for the code of",
                    s(&["toy", "and 1 grammar that others build on"]),
                    true
                ),
                (
                    "Colour themes",
                    s(&["Toy Night (dark)", "toy-day (light)"]),
                    true
                ),
                ("Snippets for", s(&["toy"]), true),
                ("Language servers", s(&["toy-ls: toy-ls --stdio"]), true),
                ("Formatters", s(&["toyfmt -"]), true),
                ("Tasks", s(&["toy build: toyc build"]), true),
                ("Problem matchers", s(&["$toyc"]), true),
                (
                    "For VS Code only",
                    s(&[
                        "Its program code",
                        "2 commands",
                        "3 settings",
                        "3 menu entries",
                        "1 debugger"
                    ]),
                    false
                ),
            ]
        );
        // Settings as one object; a manifest with nothing; one that is no object at all.
        let one = serde_json::json!({ "contributes": { "configuration": { "properties": { "a": {} } } } });
        assert_eq!(gives(&one, &nls)[0].lines, ["1 setting"]);
        assert!(gives(&serde_json::json!({}), &nls).is_empty());
        assert!(gives(&serde_json::json!("text"), &nls).is_empty());

        // Its places on the web: https only, as a browser takes them, each once.
        let web = serde_json::json!({
            "repository": { "type": "git", "url": "git+https://github.com/acme/toy.git" },
            "homepage": "https://github.com/acme/toy",
            "bugs": { "url": "http://plain.example/issues" }
        });
        assert_eq!(
            links(&web),
            [("Repository", "https://github.com/acme/toy".to_owned())]
        );
        let web = serde_json::json!({ "homepage": "https://toy.example/", "bugs": "https://toy.example/bugs" });
        assert_eq!(
            links(&web),
            [
                ("Home page", "https://toy.example/".to_owned()),
                ("Issues", "https://toy.example/bugs".to_owned())
            ]
        );
    }

    #[test]
    fn a_page_is_read_from_the_extensions_folder() {
        let t = Temp::new("about");
        let dir = write_toy(&t.0);
        fs::write(dir.join("ReadMe.MD"), "# Toy\n").unwrap();
        fs::write(dir.join("icon.png"), [0u8; 4]).unwrap();
        let manifest = fs::read_to_string(dir.join("package.json")).unwrap();
        let with_icon = manifest.replacen(
            "\"name\": \"toy\",",
            "\"name\": \"toy\", \"icon\": \"icon.png\", \"license\": \"MIT\",",
            1,
        );
        fs::write(dir.join("package.json"), with_icon).unwrap();
        let (found, problems) = scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        let about = about(&found[0]);
        assert_eq!(
            about.readme.as_deref(),
            Some("# Toy\n"),
            "its name in any case"
        );
        assert_eq!(about.changelog, None);
        assert_eq!(about.licence, "MIT");
        assert_eq!(
            about.icon,
            Some(format!("file:{}", dir.join("icon.png").display()))
        );
        let titles: Vec<&str> = about.gives.iter().map(|g| g.title).collect();
        assert_eq!(
            titles,
            ["Languages", "Colours for the code of", "For VS Code only"]
        );
        // An icon outside the folder is not one.
        let outside = fs::read_to_string(dir.join("package.json"))
            .unwrap()
            .replace("icon.png", "../icon.png");
        fs::write(dir.join("package.json"), outside).unwrap();
        assert_eq!(scan(&t.0).0[0].icon, None);

        // A built-in one has no files of its own: its manifest is read from the program.
        for e in builtin() {
            let about = super::about(&e);
            assert!(about.readme.is_none() && about.icon.is_none(), "{}", e.id);
            assert!(!about.gives.is_empty(), "{} gives something", e.id);
        }
    }
}
