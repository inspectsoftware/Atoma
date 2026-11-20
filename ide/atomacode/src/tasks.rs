//! Tasks (M12, ADR 0018): `.atomacode/tasks.toml` in the folder. Each task is a shell
//! command or a program with arguments, run in its own terminal tab; `depends_on` tasks run
//! first, in order, and stop the chain if one fails; a `background` task is started and not
//! waited for. A problem matcher reads the task's output when it ends and its findings join
//! the Problems tab. Tasks run programs, so a folder's tasks run only once it is trusted.
//!
//! ADR 0021 added: tasks made from a folder's build files ([`detect`]), running one file
//! ([`file_runner`]), `env`, the `${input:Label}` and `${file}` placeholders ([`asks`],
//! [`fill`]), and `problems_after` for a task that watches and builds again ([`latest`]).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};
use regex::Regex;
use serde::Deserialize;

use crate::terminal::{ShellSpec, Terminals};

pub const TASKS_FILE: &str = "tasks.toml";

/// `.atomacode/tasks.toml` for `root`.
pub fn tasks_file(root: &Path) -> PathBuf {
    root.join(".atomacode").join(TASKS_FILE)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "task")]
    tasks: Vec<Task>,
}

/// One `[[task]]`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub name: String,
    /// A command line for the user's shell. Either this or `program`.
    pub command: Option<String>,
    /// A program to run directly, with `args`.
    pub program: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// The working folder, relative to the folder's root.
    pub cwd: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Started and not waited for, such as a server (`rojo serve`).
    #[serde(default)]
    pub background: bool,
    /// The task Ctrl+Shift+B runs.
    #[serde(default)]
    pub default: bool,
    /// The task F5 runs (ADR 0021).
    #[serde(default)]
    pub run: bool,
    pub problem_matcher: Option<Matcher>,
    /// Environment variables for the task, on top of AtomaCode's own (ADR 0021 decision 4).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// A regex, for a task that watches the files and builds again. A line that matches
    /// starts a new build: problems are read from the output after the last such line.
    pub problems_after: Option<String>,
    /// Its output is read while it runs even with no problem matcher: the test runner reads
    /// the results from it (ADR 0021 decision 6). Not a key of `tasks.toml`.
    #[serde(skip)]
    pub watch: bool,
}

/// The built-in problem matchers, by name.
pub const BUILTIN: [&str; 6] = ["luau", "selene", "generic", "rustc", "tsc", "go"];

/// How to read problems from a task's output.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Matcher {
    /// One of [`BUILTIN`]: `luau` (luau-lsp analyze), `selene` (`--display-style=quiet`),
    /// `generic` (`path:line:col: severity: message`), `rustc` (cargo with
    /// `--message-format short`), `tsc` (also MSBuild) and `go`.
    Builtin(String),
    /// A regex with capture group numbers.
    Custom {
        regex: String,
        file: usize,
        line: usize,
        column: Option<usize>,
        severity: Option<usize>,
        message: usize,
        /// A group that holds the place as `line` or `line,column`, as VS Code's patterns
        /// give it (ADR 0020 decision 10). It is read in place of `line` and `column`.
        #[serde(default)]
        location: Option<usize>,
    },
}

/// Checks a task's problem matcher, and puts an extension's matcher (ADR 0020 decision 10)
/// in place of its `$name`. `named` are the matchers the installed extensions give.
pub fn resolve(t: &mut Task, named: &[(String, Matcher)]) -> Result<(), String> {
    match &t.problem_matcher {
        Some(Matcher::Builtin(b)) if b.starts_with('$') => {
            let found = named.iter().find(|(n, _)| *n == b[1..]).ok_or_else(|| {
                format!(
                    "Task {}: no installed extension gives the problem matcher {b}",
                    t.name
                )
            })?;
            t.problem_matcher = Some(found.1.clone());
        }
        Some(Matcher::Builtin(b)) if !BUILTIN.contains(&b.as_str()) => {
            return Err(format!(
                "Task {}: no problem matcher {b} ({})",
                t.name,
                BUILTIN.join(", ")
            ));
        }
        Some(Matcher::Custom { regex, .. }) => {
            Regex::new(regex).map_err(|e| format!("Task {}: {e}", t.name))?;
        }
        _ => {}
    }
    if let Some(after) = &t.problems_after {
        Regex::new(after).map_err(|e| format!("Task {}: problems_after: {e}", t.name))?;
    }
    Ok(())
}

/// Calls `f` on each text of `t` a placeholder may be in.
fn each_text(t: &mut Task, f: impl FnMut(&mut String)) {
    let Task {
        command,
        program,
        args,
        cwd,
        env,
        ..
    } = t;
    command
        .iter_mut()
        .chain(program)
        .chain(args)
        .chain(cwd)
        .chain(env.values_mut())
        .for_each(f);
}

/// `${input:Label}`: AtomaCode asks for the value before the task runs.
fn input() -> Regex {
    Regex::new(r"\$\{input:([^}]+)\}").expect("valid")
}

/// What `steps` need before they run (ADR 0021 decision 4): the labels of their
/// `${input:Label}` placeholders, each once and in order, and whether one names `${file}`.
pub fn asks(steps: &[Task]) -> (Vec<String>, bool) {
    let re = input();
    let (mut labels, mut file): (Vec<String>, bool) = (Vec::new(), false);
    for t in steps {
        each_text(&mut t.clone(), |s| {
            file |= s.contains("${file}");
            for c in re.captures_iter(s) {
                if !labels.iter().any(|l| *l == c[1]) {
                    labels.push(c[1].to_owned());
                }
            }
        });
    }
    (labels, file)
}

/// Marks the open file's path in a `command` until [`spec`] quotes it for the shell. A NUL
/// is in no path and can't be typed as an answer.
const MARK: char = '\0';

/// `path` as a word of a `command` that [`spec`] quotes for the shell that runs the line.
pub(crate) fn file_word(path: &str) -> String {
    format!("{MARK}{path}{MARK}")
}

/// Puts the open file's path and the answers in place of the placeholders. A placeholder
/// with no answer stays. An answer is put in as it is: text inside it is not replaced again.
/// In a `command` the path is marked ([`file_word`]) and [`spec`] quotes it for the shell
/// that runs the line.
pub fn fill(steps: &mut [Task], answers: &[(String, String)], file: Option<&Path>) {
    let re = input();
    for t in steps {
        if let (Some(f), Some(c)) = (file, t.command.as_mut()) {
            *c = c.replace("${file}", &file_word(&f.to_string_lossy()));
        }
        each_text(t, |s| {
            if let Some(f) = file {
                *s = s.replace("${file}", &f.to_string_lossy());
            }
            *s = re
                .replace_all(s, |c: &regex::Captures| {
                    let answer = answers.iter().find(|(l, _)| *l == c[1]);
                    answer.map_or_else(|| c[0].to_owned(), |(_, v)| v.clone())
                })
                .into_owned();
        });
    }
}

/// The part of `output` a matcher reads: all of it, or what follows the last line `after`
/// matches, which is a watching task's latest build.
pub fn latest<'a>(output: &'a str, after: Option<&str>) -> &'a str {
    // `(?m)`: `^` and `$` in the task's regex mean a line's ends.
    let Some(re) = after.and_then(|a| Regex::new(&format!("(?m){a}")).ok()) else {
        return output;
    };
    re.find_iter(output)
        .last()
        .map_or(output, |m| &output[m.end()..])
}

/// Parses and checks a tasks file: unique names, one of `command` and `program`, known
/// dependencies, no cycles, known matchers and valid regexes. `named` are the matchers the
/// installed extensions give, for `problem_matcher = "$name"`.
pub fn parse(text: &str, named: &[(String, Matcher)]) -> Result<Vec<Task>, String> {
    let mut file: File = toml::from_str(text).map_err(|e| e.message().trim().to_owned())?;
    for t in &mut file.tasks {
        resolve(t, named)?;
    }
    let mut seen = HashMap::new();
    for t in &file.tasks {
        if seen.insert(t.name.as_str(), ()).is_some() {
            return Err(format!("Two tasks are named {}", t.name));
        }
        if t.command.is_some() == t.program.is_some() {
            return Err(format!(
                "Task {} needs exactly one of command and program",
                t.name
            ));
        }
    }
    for t in &file.tasks {
        if let Some(d) = t.depends_on.iter().find(|d| !seen.contains_key(d.as_str())) {
            return Err(format!(
                "Task {} depends on {d}, which isn't a task",
                t.name
            ));
        }
    }
    for t in &file.tasks {
        order(&file.tasks, &t.name)?;
    }
    Ok(file.tasks)
}

/// The tasks to run for `name`, dependencies first, each once.
pub fn order(tasks: &[Task], name: &str) -> Result<Vec<Task>, String> {
    fn visit(
        tasks: &[Task],
        name: &str,
        path: &mut Vec<String>,
        out: &mut Vec<Task>,
    ) -> Result<(), String> {
        if out.iter().any(|t| t.name == name) {
            return Ok(());
        }
        if path.iter().any(|p| p == name) {
            path.push(name.to_owned());
            return Err(format!("Tasks depend on each other: {}", path.join(" → ")));
        }
        let t = tasks
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| format!("No task {name}"))?;
        path.push(name.to_owned());
        for d in &t.depends_on {
            visit(tasks, d, path, out)?;
        }
        path.pop();
        out.push(t.clone());
        Ok(())
    }
    let mut out = Vec::new();
    visit(tasks, name, &mut Vec::new(), &mut out)?;
    Ok(out)
}

/// The Python that Debug and Test start, chosen as F5 chooses one ([`pick`]): `python`,
/// `python3` or `py` (`python` when none is found, so the failure names it).
pub fn python() -> &'static str {
    pick(&["python", "python3", "py"], &|p| crate::proc::find(p)).map_or("python", |(n, _)| n)
}

/// The Python [`python`] would choose, when one is found that is not a possible stand-in
/// ([`stand_in`]): one to offer a `pip` command with.
pub fn python_found() -> Option<&'static str> {
    pick(&["python", "python3", "py"], &|p| crate::proc::find(p))
        .filter(|(n, found)| !stand_in(n, found))
        .map(|(n, _)| n)
}

/// The folders `python -m pip install` puts a package's programs in, asked of that Python:
/// its own `Scripts` (or `bin`) folder, and the one of a user install (pip's choice when it
/// can't write to the first, which is never on PATH by itself). Blocks up to 10 s: call it
/// off the UI thread. Empty when the Python can't be run.
pub fn python_scripts(python: &str) -> Vec<PathBuf> {
    // `-I`: nothing from the working folder or PYTHON* variables; `-X utf8`: the folders
    // come out in UTF-8 whatever the code page.
    const ASK: &str = "import os,sysconfig as s;u=getattr(s,'get_preferred_scheme',None);\
                       print(s.get_path('scripts'));\
                       print(s.get_path('scripts',u('user') if u else os.name+'_user'))";
    let Ok(mut cmd) = crate::proc::command(python) else {
        return Vec::new();
    };
    cmd.args(["-I", "-X", "utf8", "-c", ASK]);
    crate::proc::capture(cmd, std::time::Duration::from_secs(10))
        .map(|out| {
            String::from_utf8_lossy(&out)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default()
}

/// The first of the command lines `lines` whose program `find` finds and that is not a
/// possible stand-in ([`stand_in`]), else the first stand-in found, with where it was found.
/// A Python installed from the Store is in the stand-in's folder too, so a stand-in is the
/// last resort, not refused. Every other program keeps the first-found order, in that
/// folder or not (PowerShell 7 from the Store is a `pwsh` alias there).
fn pick<'a>(
    lines: &[&'a str],
    find: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<(&'a str, PathBuf)> {
    let mut store = None;
    for line in lines {
        let program = line.split_whitespace().next().unwrap_or_default();
        let Some(found) = find(program) else {
            continue;
        };
        if !stand_in(program, &found) {
            return Some((line, found));
        }
        store.get_or_insert((*line, found));
    }
    store
}

/// Whether `program`, found at `found`, may be the Microsoft Store's stand-in that only
/// offers to install Python: a `python` or `python3` in the Store's app aliases' folder
/// ([`in_store_apps`]). `py` is never one: the Store's set has none, and python.org's
/// install manager puts a working `py` beside its `python` there.
fn stand_in(program: &str, found: &Path) -> bool {
    matches!(program, "python" | "python3") && in_store_apps(found)
}

/// Whether `path` is in `%LOCALAPPDATA%\Microsoft\WindowsApps`, where Windows keeps the
/// Microsoft Store's app aliases. Compared by its start, ignoring case; never off Windows.
fn in_store_apps(path: &Path) -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|l| cfg!(windows) && !l.is_empty())
    else {
        return false;
    };
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    lower(path).starts_with(lower(
        &Path::new(&local).join("Microsoft").join("WindowsApps"),
    ))
}

/// What F5 says, once, when the only Python it found may be the Store's stand-in.
const STORE_PYTHON: &str = "The python on your PATH may be the Microsoft Store's installer \
     stand-in. If the terminal says Python was not found, install it from python.org and tick \
     \"Add python.exe to PATH\".";

/// The first of `names` found on `PATH`; the first name when none is.
fn first_found(names: &[&'static str]) -> &'static str {
    let found = names.iter().find(|n| crate::proc::find(n).is_some());
    found.copied().unwrap_or(names[0])
}

/// The package manager whose lock file is in `root`; npm otherwise.
pub fn package_manager(root: &Path) -> &'static str {
    [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
    ]
    .iter()
    .find(|(lock, _)| root.join(lock).is_file())
    .map_or("npm", |(_, m)| m)
}

/// A task that runs `program` with `args`.
pub(crate) fn made(name: &str, program: &str, args: &[&str], matcher: Option<&str>) -> Task {
    Task {
        name: name.to_owned(),
        command: None,
        program: Some(program.to_owned()),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: None,
        depends_on: Vec::new(),
        background: false,
        default: false,
        run: false,
        problem_matcher: matcher.map(|m| Matcher::Builtin(m.to_owned())),
        env: BTreeMap::new(),
        problems_after: None,
        watch: false,
    }
}

/// The most `package.json` scripts and Makefile targets that become tasks.
const MAX_DETECTED: usize = 30;

/// More build systems, each known by a file in the folder's root, with the command lines it
/// gives: `!` marks the build task and `>` the run task. The command lines are from each
/// tool's documentation; none of these tools was run.
const BUILD_FILES: &[(&str, &[&str])] = &[
    ("pom.xml", &["!mvn compile", "mvn test", "mvn package"]),
    (
        "build.gradle",
        &["!gradle build", ">gradle run", "gradle test"],
    ),
    (
        "build.gradle.kts",
        &["!gradle build", ">gradle run", "gradle test"],
    ),
    (
        "build.zig",
        &["!zig build", ">zig build run", "zig build test"],
    ),
    (
        "Package.swift",
        &["!swift build", ">swift run", "swift test"],
    ),
    ("mix.exs", &["!mix compile", ">mix run", "mix test"]),
    ("pubspec.yaml", &[">dart run", "dart test", "dart analyze"]),
    ("build.sbt", &["!sbt compile", ">sbt run", "sbt test"]),
    ("stack.yaml", &["!stack build", ">stack run", "stack test"]),
    ("dune-project", &["!dune build", "dune test"]),
    ("shard.yml", &["!shards build", "crystal spec"]),
    ("xmake.lua", &["!xmake", ">xmake run"]),
    ("MODULE.bazel", &["!bazel build //...", "bazel test //..."]),
    ("build.xml", &["!ant"]),
    ("Rakefile", &["!rake"]),
    ("SConstruct", &["!scons"]),
    ("build.ninja", &["!ninja"]),
];

/// The tasks a folder's own build files imply (ADR 0021 decision 1), so a project can be
/// built and run with no `tasks.toml`. Each known build file in the root gives a few. The
/// first build task found is the `default` one (Ctrl+Shift+B), and the first run task is
/// the `run` one (F5).
pub fn detect(root: &Path) -> Vec<Task> {
    let has = |name: &str| root.join(name).is_file();
    let mut out: Vec<Task> = Vec::new();
    let mut add = |mut t: Task, default: bool, run: bool| {
        (t.default, t.run) = (default, run);
        // Two build files of one system (`build.gradle` and `build.gradle.kts`) give one.
        if !out.iter().any(|o| o.name == t.name) {
            out.push(t);
        }
    };
    if has("Cargo.toml") {
        // The short format puts each message on one line with its place first.
        let short = "--message-format=short";
        add(
            made("cargo build", "cargo", &["build", short], Some("rustc")),
            true,
            false,
        );
        add(
            made("cargo run", "cargo", &["run", short], Some("rustc")),
            false,
            true,
        );
        add(
            made("cargo test", "cargo", &["test", short], Some("rustc")),
            false,
            false,
        );
        add(
            made("cargo check", "cargo", &["check", short], Some("rustc")),
            false,
            false,
        );
        add(
            made("cargo clippy", "cargo", &["clippy", short], Some("rustc")),
            false,
            false,
        );
    }
    if let Ok(text) = std::fs::read_to_string(root.join("package.json"))
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(scripts) = v["scripts"].as_object()
    {
        let manager = package_manager(root);
        let run = ["start", "dev"]
            .into_iter()
            .find(|s| scripts.contains_key(*s));
        // A name that needs no quoting in any shell; the rest are left out.
        let plain = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ":_.@/-".contains(c))
        };
        for (script, line) in scripts.iter().filter(|(s, _)| plain(s)).take(MAX_DETECTED) {
            let matcher = if line.as_str().is_some_and(|l| l.contains("tsc")) {
                "tsc"
            } else {
                "generic"
            };
            let name = format!("{manager} run {script}");
            // Through the shell: on Windows npm, pnpm and yarn are scripts, which only a
            // shell finds by their bare name.
            let mut task = made(&name, manager, &[], Some(matcher));
            (task.program, task.command) = (None, Some(name.clone()));
            add(task, script == "build", run == Some(script.as_str()));
        }
    }
    if has("go.mod") {
        add(
            made("go build", "go", &["build", "./..."], Some("go")),
            true,
            false,
        );
        add(made("go run", "go", &["run", "."], Some("go")), false, true);
        add(
            made("go test", "go", &["test", "./..."], Some("go")),
            false,
            false,
        );
        add(
            made("go vet", "go", &["vet", "./..."], Some("go")),
            false,
            false,
        );
    }
    if has("CMakeLists.txt") {
        add(
            made(
                "cmake configure",
                "cmake",
                &["-S", ".", "-B", "build"],
                None,
            ),
            false,
            false,
        );
        let mut build = made(
            "cmake build",
            "cmake",
            &["--build", "build"],
            Some("generic"),
        );
        build.depends_on = vec!["cmake configure".to_owned()];
        add(build, true, false);
    }
    let dotnet = std::fs::read_dir(root).is_ok_and(|d| {
        d.flatten().any(|e| {
            let p = e.path();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase());
            matches!(ext.as_deref(), Some("sln" | "csproj" | "fsproj" | "vbproj"))
        })
    });
    if dotnet {
        add(
            made("dotnet build", "dotnet", &["build"], Some("tsc")),
            true,
            false,
        );
        add(
            made("dotnet run", "dotnet", &["run"], Some("tsc")),
            false,
            true,
        );
        add(
            made("dotnet test", "dotnet", &["test"], Some("tsc")),
            false,
            false,
        );
    }
    for (file, lines) in BUILD_FILES {
        if !has(file) {
            continue;
        }
        for line in *lines {
            let name = line.trim_start_matches(['!', '>']);
            let mut words = name.split_whitespace();
            let program = words.next().unwrap_or_default();
            let args: Vec<&str> = words.collect();
            let mut task = made(name, program, &args, Some("generic"));
            // A project's own Gradle, when it brings one.
            let wrapper = root.join(if cfg!(windows) {
                "gradlew.bat"
            } else {
                "gradlew"
            });
            if program == "gradle" && wrapper.is_file() {
                task.program = Some(wrapper.to_string_lossy().into_owned());
            }
            add(task, line.starts_with('!'), line.starts_with('>'));
        }
    }
    let makefile = ["GNUmakefile", "makefile", "Makefile"]
        .into_iter()
        .find(|m| has(m));
    if let Some(text) = makefile.and_then(|m| std::fs::read_to_string(root.join(m)).ok()) {
        add(made("make", "make", &[], Some("generic")), true, false);
        // A line `name:` that isn't an assignment (`name := x`) or a pattern rule.
        let target =
            Regex::new(r"(?m)^([A-Za-z0-9][A-Za-z0-9_.-]*)[ \t]*:(?:[^=]|$)").expect("valid");
        let mut seen = Vec::new();
        for c in target.captures_iter(&text) {
            let name = &c[1];
            if !seen.iter().any(|s| s == name) && seen.len() < MAX_DETECTED {
                seen.push(name.to_owned());
                add(
                    made(&format!("make {name}"), "make", &[name], Some("generic")),
                    false,
                    name == "run",
                );
            }
        }
    }
    // One default and one run task: the first of each.
    let (mut has_default, mut has_run) = (false, false);
    for t in &mut out {
        t.default &= !has_default;
        has_default |= t.default;
        t.run &= !has_run;
        has_run |= t.run;
    }
    out
}

/// How the files of one language are run (ADR 0021 decision 2).
struct Lang {
    /// File endings, lower case, without the dot.
    exts: &'static [&'static str],
    /// Command lines in the order they are tried: the first whose program is on `PATH` is
    /// used. `{file}` is the file, `{out}` the program a compiler writes, and `{stem}` the
    /// same without `.exe`.
    tools: &'static [&'static str],
    /// What runs once a compiler is done; empty when the tool runs the file itself.
    then: &'static str,
    /// The problem matcher that reads the tool's messages.
    matcher: &'static str,
    /// For a language whose program may be several files of one folder (C, C++, CUDA): what
    /// marks the file that holds the program's start. The build then takes every file of the
    /// language in that folder that has no start of its own.
    start: Option<&'static str>,
}

/// The start of a C, C++ or CUDA program: `main(`.
const C_MAIN: &str = r"\bmain\s*\(";
/// The most files a program of several files is built from.
const MAX_SOURCES: usize = 200;

/// A language whose tool runs the file itself.
const fn runs(exts: &'static [&'static str], tools: &'static [&'static str]) -> Lang {
    builds(exts, tools, "")
}

/// A language whose tool builds a program, which `then` runs.
const fn builds(
    exts: &'static [&'static str],
    tools: &'static [&'static str],
    then: &'static str,
) -> Lang {
    Lang {
        exts,
        tools,
        then,
        matcher: "generic",
        start: None,
    }
}

/// The languages a lone file is run in. Only the tools on this machine were run for real
/// (`docs/STATUS.md` says which); the other command lines are from each tool's documentation.
const LANGS: &[Lang] = &[
    runs(
        &["py", "pyw"],
        &["python {file}", "python3 {file}", "py {file}"],
    ),
    runs(
        &["js", "mjs", "cjs"],
        &["node {file}", "bun {file}", "deno run {file}"],
    ),
    // Node runs TypeScript itself from 22.18 on; an older one says so.
    runs(
        &["ts", "mts", "cts"],
        &["tsx {file}", "bun {file}", "deno run {file}", "node {file}"],
    ),
    Lang {
        matcher: "go",
        ..runs(&["go"], &["go run {file}"])
    },
    runs(&["sh", "bash"], &["bash {file}", "sh {file}"]),
    runs(&["zsh"], &["zsh {file}"]),
    runs(&["fish"], &["fish {file}"]),
    runs(
        &["ps1"],
        &[
            "pwsh -NoProfile -File {file}",
            "powershell -NoProfile -File {file}",
        ],
    ),
    runs(&["bat", "cmd"], &["cmd /d /c {file}"]),
    runs(&["rb"], &["ruby {file}"]),
    runs(&["php"], &["php {file}"]),
    runs(&["pl"], &["perl {file}"]),
    runs(&["lua"], &["lua {file}", "luajit {file}"]),
    runs(&["luau"], &["luau {file}", "lune run {file}"]),
    runs(&["r"], &["Rscript {file}"]),
    runs(&["jl"], &["julia {file}"]),
    runs(&["dart"], &["dart run {file}"]),
    runs(&["swift"], &["swift {file}"]),
    runs(&["kts"], &["kotlinc -script {file}"]),
    runs(&["scala"], &["scala-cli run {file}", "scala {file}"]),
    runs(&["groovy"], &["groovy {file}"]),
    runs(&["exs", "ex"], &["elixir {file}"]),
    runs(&["erl"], &["escript {file}"]),
    runs(&["hs"], &["runghc {file}", "runhaskell {file}"]),
    runs(&["ml"], &["ocaml {file}"]),
    runs(&["fsx"], &["dotnet fsi {file}"]),
    runs(&["clj"], &["clojure -M {file}", "bb {file}"]),
    runs(&["lisp"], &["sbcl --script {file}"]),
    runs(&["rkt"], &["racket {file}"]),
    runs(&["tcl"], &["tclsh {file}"]),
    runs(&["awk"], &["awk -f {file}"]),
    runs(&["nim"], &["nim r {file}"]),
    runs(&["zig"], &["zig run {file}"]),
    runs(&["cr"], &["crystal run {file}"]),
    runs(&["odin"], &["odin run {file} -file"]),
    runs(
        &["d"],
        &["rdmd {file}", "dmd -run {file}", "ldc2 -run {file}"],
    ),
    // One file, as the JDK (11 on) and the .NET SDK (10 on) run it.
    runs(&["java"], &["java {file}"]),
    runs(&["cs"], &["dotnet run {file}"]),
    Lang {
        start: Some(C_MAIN),
        ..builds(
            &["c"],
            &[
                "gcc {file} -o {out}",
                "clang {file} -o {out}",
                "cc {file} -o {out}",
                "zig cc {file} -o {out}",
                "cl /nologo {file} /Fe:{out} /Fo:{dir}",
            ],
            "{out}",
        )
    },
    Lang {
        start: Some(C_MAIN),
        ..builds(
            &["cpp", "cc", "cxx", "c++"],
            &[
                "g++ {file} -o {out}",
                "clang++ {file} -o {out}",
                "c++ {file} -o {out}",
                "zig c++ {file} -o {out}",
                "cl /nologo /EHsc {file} /Fe:{out} /Fo:{dir}",
            ],
            "{out}",
        )
    },
    Lang {
        matcher: "rustc",
        ..builds(
            &["rs"],
            &["rustc --error-format=short {file} -o {out}"],
            "{out}",
        )
    },
    builds(
        &["kt"],
        &["kotlinc {file} -include-runtime -d {stem}.jar"],
        "java -jar {stem}.jar",
    ),
    builds(
        &["f90", "f95", "f03", "f08", "f", "for"],
        &["gfortran {file} -o {out}"],
        "{out}",
    ),
    builds(&["pas"], &["fpc {file} -o{out}"], "{out}"),
    builds(&["cob", "cbl"], &["cobc -x {file} -o {out}"], "{out}"),
    Lang {
        start: Some(C_MAIN),
        ..builds(&["cu"], &["nvcc {file} -o {out}"], "{out}")
    },
];

/// A command line of [`LANGS`] as a program and its arguments. `{file}` alone as a word is
/// every one of `files`; `{dir}` is the build folder with a separator at its end.
fn filled(template: &str, files: &[String], stem: &Path) -> (String, Vec<String>) {
    let out = format!("{}{}", stem.display(), std::env::consts::EXE_SUFFIX);
    let dir = stem.parent().map_or_else(String::new, |d| {
        format!("{}{}", d.display(), std::path::MAIN_SEPARATOR)
    });
    let stem = stem.to_string_lossy();
    let mut words = Vec::new();
    for w in template.split_whitespace() {
        if w == "{file}" {
            words.extend(files.iter().cloned());
            continue;
        }
        let first = files.first().map(String::as_str).unwrap_or_default();
        words.push(
            w.replace("{file}", first)
                .replace("{out}", &out)
                .replace("{dir}", &dir)
                .replace("{stem}", &stem),
        );
    }
    let mut words = words.into_iter();
    (words.next().unwrap_or_default(), words.collect())
}

/// The files a program of several files is built from (ADR 0021 decision 2): the one with
/// the start, first, then every other file of the language in its folder with no start of
/// its own. The start is `file` when it has one; otherwise the only file of the folder that
/// does. With none, or with several and `file` not among them, `file` alone.
fn sources(file: &Path, lang: &Lang) -> Vec<PathBuf> {
    let alone = vec![file.to_path_buf()];
    let (Some(start), Some(dir)) = (lang.start, file.parent()) else {
        return alone;
    };
    let start = Regex::new(start).expect("valid");
    let ours = |p: &Path| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        p.is_file() && ext.is_some_and(|e| lang.exts.contains(&e.as_str()))
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return alone;
    };
    let mut all: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| ours(p))
        .collect();
    all.sort();
    if all.len() > MAX_SOURCES {
        return alone;
    }
    let (starts, rest): (Vec<PathBuf>, Vec<PathBuf>) = all
        .into_iter()
        .partition(|p| std::fs::read_to_string(p).is_ok_and(|text| start.is_match(&text)));
    let first = match starts.as_slice() {
        [only] => only.clone(),
        _ if starts.iter().any(|s| s == file) => file.to_path_buf(),
        _ => return alone,
    };
    std::iter::once(first).chain(rest).collect()
}

/// `a, b or c`.
fn any_of(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

/// The steps that run one file (ADR 0021 decision 2), for F5 with no run task: its
/// interpreter, or its compiler and then the program that made. `build_only` stops after the
/// compiler. With them, a note for the status bar when the tool may be a stand-in (the
/// Store's `python`). The error is a sentence for the status bar: AtomaCode knows no way to
/// run the file, or none of its language's tools is on `PATH`.
pub fn file_runner(file: &Path, build_only: bool) -> Result<FileRun, String> {
    // What a compiler writes goes to a folder of its own in the temp folder, not beside the
    // source.
    let key = crate::files::fnv1a(file.to_string_lossy().as_bytes());
    let dir = std::env::temp_dir()
        .join("atomacode-run")
        .join(format!("{key:016x}"));
    file_steps(file, build_only, &dir, &|p| crate::proc::find(p))
}

/// What [`file_runner`] gives: the steps, and a note for the status bar.
pub type FileRun = (Vec<Task>, Option<&'static str>);

/// [`file_runner`] with the build folder and the `PATH` lookup given.
fn file_steps(
    file: &Path,
    build_only: bool,
    dir: &Path,
    find: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<FileRun, String> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = file
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let lang = ext
        .and_then(|e| LANGS.iter().find(|l| l.exts.contains(&e.as_str())))
        .ok_or_else(|| {
            format!(
                "Atoma Code has no way to run {name}. Give a task run = true in \
                 .atomacode/tasks.toml."
            )
        })?;
    if build_only && lang.then.is_empty() {
        return Err(format!("{name} needs no build: Run runs it."));
    }
    let program = |t: &str| t.split_whitespace().next().unwrap_or_default().to_owned();
    let (tool, found) = pick(lang.tools, find).ok_or_else(|| {
        let mut names: Vec<String> = lang.tools.iter().map(|t| program(t)).collect();
        names.dedup();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        format!(
            "To run {name}, Atoma Code needs {} on PATH: none was found.",
            any_of(&names)
        )
    })?;
    let note = stand_in(&program(tool), &found).then_some(STORE_PYTHON);
    let files: Vec<String> = sources(file, lang)
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    // A batch file's arguments pass through cmd.exe, which reads these signs as its own.
    if is_batch(&found)
        && let Some(sign) = files.concat().chars().find(|c| "&|<>^%!".contains(*c))
    {
        return Err(format!(
            "{} is a batch file, which can't take a path with {sign} in it: rename {name} or \
             its folder.",
            program(tool)
        ));
    }
    // The program is named after the file with its start.
    let stem = dir.join(Path::new(&files[0]).file_stem().unwrap_or_default());
    let step = |title: &str, template: &str, matcher: Option<&str>| {
        let (program, args) = filled(template, &files, &stem);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut task = made(&format!("{title} {name}"), &program, &args, matcher);
        // In the file's own folder, as when it is run by hand.
        task.cwd = file.parent().map(|d| d.to_string_lossy().into_owned());
        task
    };
    if lang.then.is_empty() {
        return Ok((vec![step("Run", tool, Some(lang.matcher))], note));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let mut steps = vec![step("Build", tool, Some(lang.matcher))];
    if !build_only {
        steps.push(step("Run", lang.then, None));
    }
    Ok((steps, note))
}

/// Whether `program` is a Windows batch file. Windows starts one through cmd.exe, so it
/// can't be started as a program with an argument list.
fn is_batch(program: &Path) -> bool {
    let ext = program
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    cfg!(windows) && matches!(ext.as_deref(), Some("bat" | "cmd"))
}

/// `word` in PowerShell's single quotes: nothing inside them is read as PowerShell. A quote
/// in it is doubled, also the typographic ones PowerShell takes for `'`.
fn ps_quote(word: &str) -> String {
    let mut out = String::from('\'');
    for c in word.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

/// A PowerShell line that calls `program` with `args`, each word in single quotes.
fn call_line(program: &str, args: &[String]) -> String {
    std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .fold("&".to_owned(), |line, word| {
            format!("{line} {}", ps_quote(word))
        })
}

/// A sign as an error message names it.
fn sign_name(c: char) -> String {
    if c == '\n' || c == '\r' {
        "a line break".to_owned()
    } else {
        c.to_string()
    }
}

/// Where a shell line leaves its reader: outside quotes, or inside the user's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Quoted {
    No,
    Single,
    Double,
}

/// A single quote to PowerShell, which reads the typographic ones as `'` ([`ps_quote`]).
fn ps_single(c: char) -> bool {
    matches!(c, '\'' | '\u{2018}'..='\u{201B}')
}

/// A double quote to PowerShell, which reads the typographic ones as `"`.
fn ps_double(c: char) -> bool {
    matches!(c, '"' | '\u{201C}'..='\u{201E}')
}

/// Reads `text`, a part of a line for `shell` (as [`quote_path`] names it), from inside
/// `stack`'s last frame: its quote and the count of `(` open in it. `$(` outside single
/// quotes starts a frame read as outside quotes, which its `)` ends. Gives whether the last
/// sign read opened a quote. Here-strings, comments and sh's backticks are not read.
fn read_quotes(text: &str, shell: &str, stack: &mut Vec<(Quoted, u32)>) -> bool {
    let ps = shell == "powershell";
    let single = |c: char| if ps { ps_single(c) } else { c == '\'' };
    let double = |c: char| if ps { ps_double(c) } else { c == '"' };
    let mut opened = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        opened = false;
        let last = stack.len() - 1;
        let (quote, parens) = stack[last];
        if shell == "cmd" {
            // cmd has no single quotes, no `$(`, and `^` escapes only outside quotes.
            match (quote, c) {
                (Quoted::No, '^') => {
                    chars.next();
                }
                (Quoted::No, '"') => (stack[last].0, opened) = (Quoted::Double, true),
                (Quoted::Double, '"') => stack[last].0 = Quoted::No,
                _ => {}
            }
            continue;
        }
        let escape = if ps { '`' } else { '\\' };
        if c == escape && (quote != Quoted::Single || shell == "fish") {
            chars.next();
        } else if quote != Quoted::Single && c == '$' && chars.peek() == Some(&'(') {
            chars.next();
            stack.push((Quoted::No, 0));
        } else if quote == Quoted::No {
            if single(c) {
                (stack[last].0, opened) = (Quoted::Single, true);
            } else if double(c) {
                (stack[last].0, opened) = (Quoted::Double, true);
            } else if c == '(' {
                stack[last].1 += 1;
            } else if c == ')' && parens > 0 {
                stack[last].1 -= 1;
            } else if c == ')' && last > 0 {
                stack.pop();
            }
        } else {
            let closer = |c| match quote {
                Quoted::Single => single(c),
                _ => double(c),
            };
            if closer(c) {
                // In PowerShell a doubled quote is one quote inside the string.
                if ps && chars.peek().is_some_and(|&n| closer(n)) {
                    chars.next();
                } else {
                    stack[last].0 = Quoted::No;
                }
            }
        }
    }
    opened
}

/// Whether `text`, which follows a path inside a `quote` that was opened right before it,
/// starts with the sign that closes that quote again.
fn closes(text: &str, quote: Quoted, shell: &str) -> bool {
    let mut chars = text.chars();
    let (first, second) = (chars.next(), chars.next());
    match (shell, quote) {
        ("powershell", Quoted::Single) => {
            first.is_some_and(ps_single) && !second.is_some_and(ps_single)
        }
        ("powershell", Quoted::Double) => {
            first.is_some_and(ps_double) && !second.is_some_and(ps_double)
        }
        (_, Quoted::Single) => first == Some('\''),
        (_, Quoted::Double) => first == Some('"'),
        (_, Quoted::No) => false,
    }
}

/// `path` as one word of a line for `shell` (its program's name, lower case, no extension;
/// `powershell` for pwsh too), or, `inside` the user's own quotes, as text those quotes
/// keep as it is. cmd can't keep `"`, `%` or `!` in a word, nor a line break: such a path is
/// refused.
fn quote_path(path: &str, shell: &str, inside: Quoted) -> Result<String, String> {
    let escaped = |signs: &str, escape: char| {
        path.chars().fold(String::new(), |mut out, c| {
            if signs.contains(c) {
                out.push(escape);
            }
            out.push(c);
            out
        })
    };
    Ok(match (shell, inside) {
        ("powershell", Quoted::No) => ps_quote(path),
        ("powershell", Quoted::Single) => {
            let quoted = ps_quote(path);
            quoted[1..quoted.len() - 1].to_owned()
        }
        ("powershell", Quoted::Double) => escaped("`$\"\u{201C}\u{201D}\u{201E}", '`'),
        ("cmd", _) => {
            if let Some(sign) = path.chars().find(|c| "\"%!\r\n".contains(*c)) {
                let name = Path::new(path).file_name().unwrap_or_default();
                return Err(format!(
                    "cmd can't take a path with {} in it: rename {} or its folder.",
                    sign_name(sign),
                    name.to_string_lossy()
                ));
            }
            match inside {
                Quoted::No => format!("\"{path}\""),
                _ => path.to_owned(),
            }
        }
        // In fish's single quotes `\` escapes `'` and `\`.
        ("fish", Quoted::No) => format!("'{}'", escaped("\\'", '\\')),
        ("fish", Quoted::Single) => escaped("\\'", '\\'),
        ("fish", Quoted::Double) => escaped("\\\"$", '\\'),
        (_, Quoted::No) => format!("'{}'", path.replace('\'', r"'\''")),
        (_, Quoted::Single) => path.replace('\'', r"'\''"),
        (_, Quoted::Double) => escaped("\\\"$`", '\\'),
    })
}

/// `line` with each marked path ([`file_word`]) quoted for `shell` ([`quote_path`]): one word
/// where it stands alone, text kept as it is inside the user's own quotes. Quotes the user put
/// right around it (`'${file}'`, `"${file}"`) are dropped, so they don't double; cmd's are
/// `"` only, but `'` right around it is dropped there too, as the same line may be written
/// for sh. A PowerShell line that starts with the path gets `& ` in front: else the path is a
/// string, which PowerShell prints.
fn fill_line(line: &str, shell: &str) -> Result<String, String> {
    let mut parts = line.split(MARK);
    let mut text = parts.next().unwrap_or_default();
    let mut stack = vec![(Quoted::No, 0)];
    let mut out = String::new();
    loop {
        let opened = read_quotes(text, shell, &mut stack);
        let Some(path) = parts.next() else {
            out.push_str(text);
            return Ok(out);
        };
        let mut next = parts.next().unwrap_or_default();
        let last = stack.len() - 1;
        let quote = stack[last].0;
        let stray = shell == "cmd" && quote == Quoted::No && text.ends_with('\'');
        if (opened && closes(next, quote, shell)) || (stray && next.starts_with('\'')) {
            let open = text.chars().next_back().map_or(0, char::len_utf8);
            text = &text[..text.len() - open];
            let close = next.chars().next().map_or(0, char::len_utf8);
            next = &next[close..];
            stack[last].0 = Quoted::No;
        }
        out.push_str(text);
        let inside = stack[last].0;
        if shell == "powershell" && inside == Quoted::No && out.trim().is_empty() {
            out = "& ".to_owned();
        }
        out.push_str(&quote_path(path, shell, inside)?);
        text = next;
    }
}

/// What the terminal runs for `task`: the program, or `shell` running the command line,
/// with the open file's path ([`fill`]) quoted for that shell. A program that is a batch file
/// (`mvn`, `gradle`, `kotlinc` and npm's tools on Windows) is called from PowerShell, and
/// refused an argument that cmd.exe, which runs it, would read as its own signs. cmd is given
/// `/s /c "line"`, which the terminal passes to it as it is.
pub fn spec(task: &Task, shell: &ShellSpec) -> Result<ShellSpec, String> {
    let name = Path::new(&shell.program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut powershell = matches!(name.as_str(), "pwsh" | "powershell");
    let mut program = shell.program.clone();
    let line = match &task.program {
        Some(p) => match crate::proc::find(p).filter(|found| is_batch(found)) {
            Some(batch) => {
                let bad = task.args.iter().find_map(|a| {
                    let sign = a.chars().find(|c| "&|<>^%!\r\n".contains(*c));
                    sign.map(|s| (a, s))
                });
                if let Some((arg, sign)) = bad {
                    let file = batch.file_name().unwrap_or_default().to_string_lossy();
                    return Err(format!(
                        "{file} is a batch file, which can't take an argument with {} in it: {}",
                        sign_name(sign),
                        arg.replace("\r\n", "⏎").replace(['\r', '\n'], "⏎")
                    ));
                }
                if !powershell {
                    program = first_found(&["pwsh", "powershell"]).to_owned();
                    powershell = true;
                }
                call_line(&batch.to_string_lossy(), &task.args)
            }
            None => {
                return Ok(ShellSpec {
                    program: p.clone(),
                    args: task.args.clone(),
                });
            }
        },
        None => task.command.clone().unwrap_or_default(),
    };
    let filled = fill_line(&line, if powershell { "powershell" } else { &name })?;
    let args = match name.as_str() {
        _ if powershell => vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-Command".into(),
            filled,
        ],
        "cmd" => vec![
            "/d".into(),
            "/s".into(),
            "/c".into(),
            format!("\"{filled}\""),
        ],
        _ => vec!["-c".into(), filled],
    };
    Ok(ShellSpec { program, args })
}

/// A chain being run: what was asked for, the steps left, and the step whose terminal is
/// being waited on.
struct Run {
    name: String,
    /// Where its steps run and its problems' paths start: the open folder, or the folder of
    /// a lone file being run.
    dir: PathBuf,
    steps: VecDeque<Task>,
    current: Option<(Task, egui::Id)>,
    /// Added to the message the chain fails with ([`Runner::note`]).
    note: Option<String>,
}

/// A started step whose output is read for problems while it runs (ADR 0021 decision 4), so
/// a long build and a watching task report before they end.
struct Watch {
    task: Task,
    /// Its terminal.
    id: egui::Id,
    dir: PathBuf,
    /// The terminal's change count at the last reading, and when that was.
    seen: u64,
    at: Instant,
}

/// How often a running task's output is read again while it changes.
pub const PROBLEMS_EVERY: Duration = Duration::from_secs(1);

/// What one [`Runner::tick`] did.
#[derive(Default)]
pub struct Tick {
    /// Messages for the status bar, and whether each is an error.
    pub status: Vec<(String, bool)>,
    /// A task's output changed and waits to be read: tick again in [`PROBLEMS_EVERY`].
    pub waiting: bool,
    /// The chains that ended in this tick, by the name they were started as, and whether
    /// every step ended well. What waits for a build (the debugger) reads it.
    pub finished: Vec<(String, bool)>,
}

/// Where a task's readings go: the task's name, the output read (empty when the task is
/// about to start), and its problems by file. An empty map clears them.
pub type Sink<'a> = &'a mut dyn FnMut(&str, &str, HashMap<PathBuf, Vec<Diagnostic>>);

/// The task chains that are running. Several run side by side (ADR 0021 decision 4); each
/// step is a terminal tab. A step with a problem matcher has its output read while it runs.
pub struct Runner {
    runs: Vec<Run>,
    watch: Vec<Watch>,
    /// [`PROBLEMS_EVERY`]; tests shorten it.
    every: Duration,
    /// Whether a note was given ([`Runner::note`]): once per runner, so once a session.
    noted: bool,
}

impl Default for Runner {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            watch: Vec::new(),
            every: PROBLEMS_EVERY,
            noted: false,
        }
    }
}

impl Runner {
    /// Whether the chain started as `name` is still running.
    pub fn running(&self, name: &str) -> bool {
        self.runs.iter().any(|r| r.name == name)
    }

    /// Adds a chain of steps to run in `dir`. Its first step starts at the next
    /// [`Runner::tick`].
    pub fn start(&mut self, name: &str, steps: Vec<Task>, dir: PathBuf) {
        self.runs.push(Run {
            name: name.to_owned(),
            dir,
            steps: steps.into(),
            current: None,
            note: None,
        });
    }

    /// Gives the running chain `name` a note that its failure message ends with, so a step
    /// that fails at once (the Store's Python stand-in exits with 9009) doesn't hide it.
    /// Once per runner: whether the note was given, so the caller shows it now too.
    pub fn note(&mut self, name: &str, note: &str) -> bool {
        let run = self.runs.iter_mut().find(|r| r.name == name);
        let Some(run) = run.filter(|_| !self.noted) else {
            return false;
        };
        run.note = Some(note.to_owned());
        self.noted = true;
        true
    }

    /// Once per frame, after the terminals were polled: reads the running steps' problems,
    /// then moves each chain on.
    pub fn tick(&mut self, terminals: &mut Terminals, sink: Sink<'_>) -> Tick {
        let mut tick = Tick {
            waiting: self.read_problems(terminals, &mut *sink),
            ..Default::default()
        };
        for run in std::mem::take(&mut self.runs) {
            let (name, note) = (run.name.clone(), run.note.clone());
            let before = tick.status.len();
            match self.advance(run, terminals, &mut *sink, &mut tick.status) {
                Some(run) => self.runs.push(run),
                // Its last message is an error unless every step ended well.
                None => {
                    let last = tick.status[before..].last_mut();
                    let failed = last.as_ref().is_some_and(|(_, e)| *e);
                    if let (true, Some((text, _)), Some(note)) = (failed, last, note) {
                        let stop = if text.ends_with('.') { " " } else { ". " };
                        *text = format!("{text}{stop}{note}");
                    }
                    tick.finished.push((name, !failed));
                }
            }
        }
        tick
    }

    /// Reads the problems in each watched step's output: at most once per `every` while the
    /// output changes, and once more when the step ends. A step whose terminal was closed
    /// is forgotten. Returns whether a changed output waits for its turn.
    fn read_problems(&mut self, terminals: &Terminals, sink: Sink<'_>) -> bool {
        let mut waiting = false;
        let every = self.every;
        self.watch.retain_mut(|w| {
            let Some(t) = terminals.by_id(w.id) else {
                return false;
            };
            let ended = t.ended();
            let changed = t.changes != w.seen;
            if ended || (changed && w.at.elapsed() >= every) {
                let text = t.all_text();
                let from = latest(&text, w.task.problems_after.as_deref());
                let max = if ended { usize::MAX } else { LIVE_MAX };
                let found = w
                    .task
                    .problem_matcher
                    .as_ref()
                    .map_or_else(HashMap::new, |m| {
                        problems_up_to(m, from, &w.dir, &w.task.name, max)
                    });
                sink(&w.task.name, from, found);
                (w.seen, w.at) = (t.changes, Instant::now());
            } else {
                waiting |= changed;
            }
            !ended
        });
        waiting
    }

    /// Moves one chain on: a failed step stops it; when a step's terminal ends, the next
    /// step starts. Background steps aren't waited for. `None` once the chain is over.
    fn advance(
        &mut self,
        mut run: Run,
        terminals: &mut Terminals,
        sink: Sink<'_>,
        status: &mut Vec<(String, bool)>,
    ) -> Option<Run> {
        if let Some((task, id)) = &run.current {
            let Some(t) = terminals.by_id(*id) else {
                status.push((format!("Task {} was closed", task.name), true));
                return None;
            };
            if !t.ended() {
                return Some(run);
            }
            // Its problems were read by `read_problems`, in this same tick.
            if t.code != Some(0) {
                let how = t.code.map_or("without an exit code".to_owned(), |c| {
                    format!("with code {c}")
                });
                status.push((format!("Task {} failed {how}", task.name), true));
                return None;
            }
            run.current = None;
        }
        while let Some(task) = run.steps.pop_front() {
            sink(&task.name, "", HashMap::new());
            let shell = match terminals.shell.clone() {
                Some(s) => s,
                None => match crate::terminal::default_shell() {
                    Ok(s) => s,
                    Err(e) => {
                        status.push((e, true));
                        return None;
                    }
                },
            };
            let cwd = run.dir.join(task.cwd.as_deref().unwrap_or("."));
            let started = spec(&task, &shell)
                .and_then(|s| terminals.start_task(&task.name, &s, Some(&cwd), &task.env));
            let id = match started {
                Ok(id) => id,
                Err(e) => {
                    status.push((format!("Task {}: {e}", task.name), true));
                    return None;
                }
            };
            if task.problem_matcher.is_some() || task.watch {
                self.watch.push(Watch {
                    task: task.clone(),
                    id,
                    dir: run.dir.clone(),
                    seen: 0,
                    at: Instant::now(),
                });
            }
            if !task.background {
                status.push((format!("Running task {}", task.name), false));
                run.current = Some((task, id));
                return Some(run);
            }
        }
        status.push((format!("Task {} finished", run.name), false));
        None
    }
}
pub(crate) fn diag(
    line: usize,
    col: usize,
    severity: DiagnosticSeverity,
    message: &str,
    source: &str,
) -> Diagnostic {
    let pos = Position::new(line.saturating_sub(1) as u32, col.saturating_sub(1) as u32);
    Diagnostic {
        range: Range::new(pos, pos),
        severity: Some(severity),
        message: message.trim().to_owned(),
        source: Some(source.to_owned()),
        ..Default::default()
    }
}

fn severity(word: &str) -> DiagnosticSeverity {
    let w = word.to_lowercase();
    if w.contains("warn") {
        DiagnosticSeverity::WARNING
    } else if w.contains("info") || w.contains("note") {
        DiagnosticSeverity::INFORMATION
    } else if w.contains("hint") {
        DiagnosticSeverity::HINT
    } else {
        DiagnosticSeverity::ERROR
    }
}

/// The problems in `output` by file (absolute, from `root`), labelled with the task's name.
/// The runner reads through [`problems_up_to`].
#[cfg(test)]
pub fn problems(
    matcher: &Matcher,
    output: &str,
    root: &Path,
    task: &str,
) -> HashMap<PathBuf, Vec<Diagnostic>> {
    problems_up_to(matcher, output, root, task, usize::MAX)
}

/// The most problems read from a task that is still running. Its reading costs a frame's
/// time on a full scrollback when every line is a problem (measured, STATUS M15c); the
/// reading when the task ends has no limit.
pub const LIVE_MAX: usize = 1000;

/// [`problems`], stopping after the first `max`.
pub fn problems_up_to(
    matcher: &Matcher,
    output: &str,
    root: &Path,
    task: &str,
    max: usize,
) -> HashMap<PathBuf, Vec<Diagnostic>> {
    let mut out: HashMap<PathBuf, Vec<Diagnostic>> = HashMap::new();
    let mut count = 0;
    let mut add = |file: &str, d: Diagnostic| {
        let p = Path::new(file.trim());
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        out.entry(abs).or_default().push(d);
    };
    let n = |s: Option<regex::Match>| s.and_then(|m| m.as_str().parse::<usize>().ok());
    match matcher {
        Matcher::Builtin(b) if b == "luau" => {
            // `src/a.luau(15,13): TypeError: message`; lint kinds are warnings.
            let re = Regex::new(r"^(.+?)\((\d+),(\d+)\): (\w+): (.*)$").expect("valid");
            for l in output.lines() {
                if count >= max {
                    break;
                }
                if let Some(c) = re.captures(l.trim()) {
                    count += 1;
                    let kind = &c[4];
                    let sev = if kind.ends_with("Error") {
                        DiagnosticSeverity::ERROR
                    } else {
                        DiagnosticSeverity::WARNING
                    };
                    let msg = format!("{kind}: {}", &c[5]);
                    add(
                        &c[1],
                        diag(
                            n(c.get(2)).unwrap_or(1),
                            n(c.get(3)).unwrap_or(1),
                            sev,
                            &msg,
                            task,
                        ),
                    );
                }
            }
        }
        Matcher::Builtin(b) => {
            // Each has the file, line, column, severity and message in groups 1 to 5.
            let re = Regex::new(match b.as_str() {
                // selene quiet: `src/a.luau:3:7: warning[unused_variable]: message`. cargo with
                // `--message-format short`: `src/main.rs:4:5: error[E0308]: message`.
                "selene" | "rustc" => r"^(.+?):(\d+):(\d+): (\w+)(?:\[[^\]]*\])?: (.*)$",
                // tsc and MSBuild: `src/a.ts(3,7): error TS2304: message`.
                "tsc" => r"^(.+?)\((\d+),(\d+)\): (error|warning|info)\w* (.*)$",
                // go build, vet and test: `./main.go:5:2: message`. It names no severity: the
                // empty group makes each one an error.
                "go" => r"^(.+?\.go):(\d+):(?:(\d+):)? ()(.*)$",
                // generic: `path:line:col: error: message`; the column and a `[code]` may be
                // missing.
                _ => {
                    r"^(.+?):(\d+):(?:(\d+):)? ?(error|warning|info|note|hint)\w*(?:\[[^\]]*\])?:? (.*)$"
                }
            })
            .expect("valid");
            for l in output.lines() {
                if count >= max {
                    break;
                }
                if let Some(c) = re.captures(l.trim()) {
                    count += 1;
                    add(
                        &c[1],
                        diag(
                            n(c.get(2)).unwrap_or(1),
                            n(c.get(3)).unwrap_or(1),
                            severity(&c[4]),
                            &c[5],
                            task,
                        ),
                    );
                }
            }
        }
        Matcher::Custom {
            regex,
            file,
            line,
            column,
            severity: sev,
            message,
            location,
        } => {
            let Ok(re) = Regex::new(regex) else {
                return out;
            };
            for l in output.lines() {
                if count >= max {
                    break;
                }
                let Some(c) = re.captures(l) else { continue };
                let (Some(f), Some(m)) = (c.get(*file), c.get(*message)) else {
                    continue;
                };
                count += 1;
                let s = sev
                    .and_then(|i| c.get(i))
                    .map_or(DiagnosticSeverity::ERROR, |m| severity(m.as_str()));
                let (at_line, at_col) = match location.and_then(|i| c.get(i)) {
                    Some(place) => {
                        let mut parts = place.as_str().split(',').map(|p| p.trim().parse().ok());
                        (parts.next().flatten(), parts.next().flatten())
                    }
                    None => (n(c.get(*line)), column.and_then(|i| n(c.get(i)))),
                };
                add(
                    f.as_str(),
                    diag(
                        at_line.unwrap_or(1),
                        at_col.unwrap_or(1),
                        s,
                        m.as_str(),
                        task,
                    ),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A task names an extension's problem matcher as `$name` (ADR 0020 decision 10).
    #[test]
    fn a_task_takes_an_extensions_matcher_by_name() {
        let named = vec![(
            "tsc".to_owned(),
            Matcher::Custom {
                regex: r"^(.+)\((\d+),(\d+)\): (error|warning) (.*)$".into(),
                file: 1,
                line: 2,
                column: Some(3),
                severity: Some(4),
                message: 5,
                location: None,
            },
        )];
        let text = "[[task]]\nname = 'check'\ncommand = 'tsc'\nproblem_matcher = '$tsc'\n";
        let tasks = parse(text, &named).unwrap();
        assert_eq!(tasks[0].problem_matcher.as_ref(), Some(&named[0].1));
        let found = problems(
            tasks[0].problem_matcher.as_ref().unwrap(),
            "src/a.ts(3,7): error TS2304: Cannot find name 'x'.\n",
            Path::new("/p"),
            "check",
        );
        let d = &found[&Path::new("/p").join("src/a.ts")][0];
        assert_eq!((d.range.start.line, d.range.start.character), (2, 6));
        assert_eq!(d.message, "TS2304: Cannot find name 'x'.");
        // Without that extension the task says which matcher is missing.
        let e = parse(text, &[]).unwrap_err();
        assert_eq!(
            e,
            "Task check: no installed extension gives the problem matcher $tsc"
        );
    }

    const FILE: &str = r#"
[[task]]
name = "lint"
command = "selene src --display-style=quiet"
problem_matcher = "selene"

[[task]]
name = "build"
program = "rojo"
args = ["build", "-o", "build.rbxlx"]
depends_on = ["lint"]
default = true

[[task]]
name = "serve"
command = "rojo serve"
background = true
depends_on = ["build"]
"#;

    #[test]
    fn parses_orders_and_checks() {
        let tasks = parse(FILE, &[]).unwrap();
        assert_eq!(tasks.len(), 3);
        let names: Vec<String> = order(&tasks, "serve")
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["lint", "build", "serve"]);
        assert!(tasks[1].default && tasks[2].background);
        let bad = [
            ("[[task]]\nname='a'\n", "exactly one"),
            (
                "[[task]]\nname='a'\ncommand='x'\nprogram='y'\n",
                "exactly one",
            ),
            (
                "[[task]]\nname='a'\ncommand='x'\n[[task]]\nname='a'\ncommand='y'\n",
                "Two tasks",
            ),
            (
                "[[task]]\nname='a'\ncommand='x'\ndepends_on=['b']\n",
                "isn't a task",
            ),
            (
                "[[task]]\nname='a'\ncommand='x'\ndepends_on=['b']\n[[task]]\nname='b'\ncommand='y'\ndepends_on=['a']\n",
                "depend on each other",
            ),
            (
                "[[task]]\nname='a'\ncommand='x'\nproblem_matcher='gcc'\n",
                "no problem matcher",
            ),
            ("[[task]]\nname='a'\ncommand='x'\nnope=1\n", "unknown field"),
        ];
        for (text, want) in bad {
            let e = parse(text, &[]).unwrap_err();
            assert!(e.contains(want), "{text}: {e}");
        }
    }

    #[test]
    fn shell_and_program_specs() {
        let t = |command: Option<&str>, program: Option<&str>| Task {
            name: "t".into(),
            command: command.map(Into::into),
            program: program.map(Into::into),
            args: vec!["a".into()],
            cwd: None,
            depends_on: vec![],
            background: false,
            default: false,
            run: false,
            problem_matcher: None,
            env: BTreeMap::new(),
            problems_after: None,
            watch: false,
        };
        let shell = |p: &str| ShellSpec {
            program: p.into(),
            args: vec![],
        };
        let spec = |t: &Task, s: &ShellSpec| spec(t, s).unwrap();
        // A program that isn't found, or isn't a batch file, is started as it is.
        assert_eq!(spec(&t(None, Some("rojo")), &shell("pwsh")).args, ["a"]);
        assert_eq!(spec(&t(None, Some("rojo")), &shell("pwsh")).program, "rojo");
        assert_eq!(
            spec(
                &t(Some("echo hi"), None),
                &shell(r"C:\Program Files\PowerShell\7\pwsh.exe")
            )
            .args,
            ["-NoLogo", "-NoProfile", "-Command", "echo hi"]
        );
        assert_eq!(
            spec(&t(Some("echo hi"), None), &shell("cmd.exe")).args,
            ["/d", "/s", "/c", "\"echo hi\""]
        );
        assert_eq!(
            spec(&t(Some("echo hi"), None), &shell("/bin/zsh")).args,
            ["-c", "echo hi"]
        );
    }

    /// `${file}` in a `command` is one word for the shell that runs the line; elsewhere it is
    /// the path as it is.
    #[test]
    fn the_open_file_is_quoted_for_the_shell() {
        let line = |command: &str, file: &str, shell: &str| -> Result<String, String> {
            let mut steps = vec![made("t", "", &[], None)];
            (steps[0].program, steps[0].command) = (None, Some(command.to_owned()));
            steps[0].args = vec!["${file}".into()];
            fill(&mut steps, &[], Some(Path::new(file)));
            // Not quoted where it is one argument already.
            assert_eq!(steps[0].args, [file]);
            let shell = ShellSpec {
                program: shell.into(),
                args: vec![],
            };
            spec(&steps[0], &shell).map(|s| s.args.last().unwrap().clone())
        };
        let odd = "C:/My Code/it's $HOME; calc.py";
        for ps in [
            "pwsh",
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        ] {
            assert_eq!(
                line("python ${file} -v", odd, ps).unwrap(),
                "python 'C:/My Code/it''s $HOME; calc.py' -v"
            );
            // At the start it is a string to PowerShell: `&` runs it.
            assert_eq!(
                line("  ${file} -v", "C:/a b/x.ps1", ps).unwrap(),
                "& 'C:/a b/x.ps1' -v"
            );
            // The quotes the user wrote are dropped, not doubled.
            for quoted in ["python '${file}'", "python \"${file}\""] {
                assert_eq!(line(quoted, odd, ps), line("python ${file}", odd, ps));
            }
            // PowerShell reads the typographic single quotes as `'`.
            assert_eq!(
                line("type ${file}", "C:/é/a\u{2019};calc.txt", ps).unwrap(),
                "type 'C:/é/a\u{2019}\u{2019};calc.txt'"
            );
        }
        assert_eq!(
            line("python ${file}", "C:/My Code/it's & $x.py", "cmd.exe").unwrap(),
            "\"python \"C:/My Code/it's & $x.py\"\""
        );
        for bad in ["C:/a%PATH%.py", "C:/a!b.py", "C:/a\"b.py"] {
            let e = line("python ${file}", bad, "cmd").unwrap_err();
            assert!(e.starts_with("cmd can't take a path with"), "{e}");
        }
        for sh in ["/bin/sh", "/usr/bin/bash", "zsh"] {
            assert_eq!(
                line("python3 '${file}'", odd, sh).unwrap(),
                r"python3 'C:/My Code/it'\''s $HOME; calc.py'"
            );
        }
        assert_eq!(
            line("python3 ${file}", r"/p/it's a\b.py", "/usr/bin/fish").unwrap(),
            r"python3 '/p/it\'s a\\b.py'"
        );

        // Inside a string the user quoted, the path is kept as text of that string.
        let copy = "cp \"${file}\" \"${file}.bak\"";
        let posix = r"cp 'C:/My Code/it'\''s $HOME; calc.py' ".to_owned()
            + r#""C:/My Code/it's \$HOME; calc.py.bak""#;
        assert_eq!(line(copy, odd, "bash").unwrap(), posix);
        let tricky = "/p/a \"b\" $c \\d `e`";
        for (command, want) in [
            (
                "echo \"Running ${file}\"",
                r#"echo "Running /p/a \"b\" \$c \\d \`e\`""#,
            ),
            ("echo 'at ${file}'", r#"echo 'at /p/a "b" $c \d `e`'"#),
            // `$(` inside quotes is outside them again.
            (
                "echo \"$(ls ${file})\"",
                r#"echo "$(ls '/p/a "b" $c \d `e`')""#,
            ),
            // An escaped quote opens nothing.
            (r"echo \'${file}\'", r#"echo \''/p/a "b" $c \d `e`'\'"#),
            // A quote left open still holds the path.
            ("echo \"${file}", r#"echo "/p/a \"b\" \$c \\d \`e\`"#),
        ] {
            assert_eq!(line(command, tricky, "sh").unwrap(), want, "{command}");
        }
        assert_eq!(
            line("echo 'at ${file}'", "/p/it's", "sh").unwrap(),
            r"echo 'at /p/it'\''s'"
        );
        assert_eq!(
            line("echo \"at ${file}\"", r#"/p/a"b$c\d"#, "fish").unwrap(),
            r#"echo "at /p/a\"b\$c\\d""#
        );
        assert_eq!(
            line("echo 'at ${file}'", r"/p/it's\", "fish").unwrap(),
            r"echo 'at /p/it\'s\\'"
        );
        for ps in ["pwsh", "powershell"] {
            assert_eq!(
                line("Copy-Item \"${file}\" \"${file}.bak\"", odd, ps).unwrap(),
                "Copy-Item 'C:/My Code/it''s $HOME; calc.py' \"C:/My Code/it's `$HOME; calc.py.bak\""
            );
            assert_eq!(
                line("echo \"at ${file}\"", "C:/a\u{201C}b`c\"d$e", ps).unwrap(),
                "echo \"at C:/a`\u{201C}b``c`\"d`$e\""
            );
            assert_eq!(
                line("echo 'at ${file}'", "C:/a\u{2019}b'c", ps).unwrap(),
                "echo 'at C:/a\u{2019}\u{2019}b''c'"
            );
            // `''` inside PowerShell's quotes is a quote, not the string's end.
            assert_eq!(
                line("echo '${file}'' copy'", "C:/a'b", ps).unwrap(),
                "echo 'C:/a''b'' copy'"
            );
            // A typographic quote opens a string too.
            assert_eq!(
                line("echo \u{201C}at ${file}\u{201D}", "C:/$x", ps).unwrap(),
                "echo \u{201C}at C:/`$x\u{201D}"
            );
        }
        assert_eq!(
            line("copy \"${file}\" \"${file}.bak\"", "C:/a b/x&y.py", "cmd").unwrap(),
            "\"copy \"C:/a b/x&y.py\" \"C:/a b/x&y.py.bak\"\""
        );
        // cmd has no single quotes; ones right around it are dropped, as for sh.
        assert_eq!(
            line("type '${file}'", "C:/a b.txt", "cmd"),
            line("type ${file}", "C:/a b.txt", "cmd")
        );
        let e = line("echo \"at ${file}\"", "C:/a%b%.py", "cmd").unwrap_err();
        assert!(e.starts_with("cmd can't take a path with %"), "{e}");
        // An answer that names `${file}` stays as typed.
        let mut steps = vec![made("t", "", &[], None)];
        (steps[0].program, steps[0].command) = (None, Some("echo ${input:X}".to_owned()));
        fill(
            &mut steps,
            &[("X".into(), "${file}".into())],
            Some(Path::new("/a")),
        );
        assert_eq!(steps[0].command.as_deref(), Some("echo ${file}"));
    }

    /// A program that is a batch file is refused an argument cmd.exe would read as its own.
    #[test]
    fn a_batch_program_refuses_cmds_signs() {
        if !cfg!(windows) {
            return;
        }
        let dir = Temp::new("batch signs");
        dir.write("show.cmd", "@echo off\r\necho got [%~1]\r\n");
        let program = dir.0.join("show.cmd").to_string_lossy().into_owned();
        let shell = ShellSpec {
            program: "pwsh".into(),
            args: vec![],
        };
        for arg in [
            "a&calc", "a|b", "a<b", "a>b", "a^b", "%PATH%", "a!b", "a\nb",
        ] {
            let e = spec(&made("show", &program, &["ok", arg], None), &shell).unwrap_err();
            assert!(
                e.starts_with("show.cmd is a batch file, which can't take an argument with"),
                "{e}"
            );
        }
        // The status bar is one line: the argument's line breaks are shown, not broken.
        let e = spec(&made("show", &program, &["a\r\nb\nc"], None), &shell).unwrap_err();
        assert!(e.ends_with("a line break in it: a⏎b⏎c"), "{e}");
        assert!(spec(&made("show", &program, &["it's a (b)"], None), &shell).is_ok());
    }

    /// A task runs in a real terminal through the user's shell, ends with its exit code, and
    /// its output feeds the matcher.
    #[test]
    fn a_task_runs_in_a_terminal_and_is_matched() {
        use std::time::{Duration, Instant};
        let Ok(shell) = crate::terminal::default_shell() else {
            return;
        };
        // cmd keeps the quotes `echo` is given; pwsh and sh don't.
        if shell.program.to_lowercase().contains("cmd") {
            return;
        }
        let ctx = egui::Context::default();
        let mut terms = crate::terminal::Terminals::default();
        terms.poll(&ctx);
        let task = |name: &str, command: &str| Task {
            name: name.into(),
            command: Some(command.into()),
            program: None,
            args: vec![],
            cwd: None,
            depends_on: vec![],
            background: false,
            default: false,
            run: false,
            problem_matcher: Some(Matcher::Builtin("luau".into())),
            env: BTreeMap::from([("ATOMA_TASK_TEST".to_owned(), "from env".to_owned())]),
            problems_after: None,
            watch: false,
        };
        let dir = std::env::temp_dir();
        let run = |terms: &mut crate::terminal::Terminals, t: &Task| -> (Option<i32>, String) {
            let id = terms
                .start_task(&t.name, &spec(t, &shell).unwrap(), Some(&dir), &t.env)
                .unwrap();
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                terms.poll(&ctx);
                let term = terms.by_id(id).unwrap();
                if term.ended() {
                    return (term.code, term.all_text());
                }
                assert!(Instant::now() < until, "the task didn't end");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let ok = task("check", "echo 'src/a.luau(3,1): TypeError: boom'");
        let (code, text) = run(&mut terms, &ok);
        assert_eq!(code, Some(0), "{text}");
        let found = problems(ok.problem_matcher.as_ref().unwrap(), &text, &dir, "check");
        assert_eq!(
            found[&dir.join("src/a.luau")][0].message,
            "TypeError: boom",
            "{text}"
        );
        let (code, _) = run(&mut terms, &task("fail", "exit 3"));
        assert_eq!(code, Some(3));
        // The task's `env` reaches the program (ADR 0021 decision 4).
        let var = if cfg!(windows) {
            "$env:ATOMA_TASK_TEST"
        } else {
            "$ATOMA_TASK_TEST"
        };
        let (code, text) = run(&mut terms, &task("env", &format!("echo \"got {var}\"")));
        assert_eq!(code, Some(0), "{text}");
        assert!(text.contains("got from env"), "{text}");
    }

    /// `${file}` reaches the program whole through each shell on this machine, for a path
    /// with a space, quotes, `$` and `;` in it: the file's text is printed.
    #[test]
    fn the_open_file_reaches_each_real_shell_whole() {
        use std::time::{Duration, Instant};
        let dir = Temp::new("file quoting");
        let name = "it's a \u{2019}b $x; calc.txt";
        dir.write(name, "inside the file\n");
        // Each copy goes to its own name, so one shell's can't stand in for another's.
        let shells: Vec<(&str, &str)> = if cfg!(windows) {
            vec![
                ("pwsh", "Get-Content ${file}"),
                ("powershell", "Get-Content '${file}'"),
                ("cmd", "type \"${file}\""),
                (
                    "pwsh",
                    "Copy-Item ${file} \"${file}.1\"; Get-Content '${file}.1'",
                ),
                (
                    "powershell",
                    "Copy-Item ${file} \"${file}.2\"; Get-Content '${file}.2'",
                ),
                (
                    "cmd",
                    "copy /y \"${file}\" \"${file}.3\" >nul & type \"${file}.3\"",
                ),
            ]
        } else {
            vec![
                ("sh", "cat ${file}"),
                ("bash", "cat '${file}'"),
                ("sh", "cp \"${file}\" \"${file}.1\" && cat \"${file}.1\""),
                ("bash", "cp ${file} '${file}.2' && cat \"${file}.2\""),
            ]
        };
        let ctx = egui::Context::default();
        let mut terms = crate::terminal::Terminals::default();
        terms.poll(&ctx);
        let mut ran = 0;
        for (shell, command) in shells {
            let Some(program) = crate::proc::find(shell) else {
                continue;
            };
            let shell = ShellSpec {
                program: program.to_string_lossy().into_owned(),
                args: vec![],
            };
            let mut steps = vec![made("show", "", &[], None)];
            (steps[0].program, steps[0].command) = (None, Some(command.to_owned()));
            fill(&mut steps, &[], Some(&dir.0.join(name)));
            let made = spec(&steps[0], &shell).unwrap();
            let id = terms
                .start_task("show", &made, Some(&dir.0), &BTreeMap::new())
                .unwrap();
            let until = Instant::now() + Duration::from_secs(30);
            let (code, text) = loop {
                terms.poll(&ctx);
                let term = terms.by_id(id).unwrap();
                if term.ended() {
                    break (term.code, term.all_text());
                }
                assert!(Instant::now() < until, "{shell:?} didn't end");
                std::thread::sleep(Duration::from_millis(20));
            };
            assert!(
                text.contains("inside the file"),
                "{shell:?} {made:?}: {text}"
            );
            assert_eq!(code, Some(0), "{shell:?}: {text}");
            ran += 1;
        }
        assert!(ran > 0, "no shell was found");
    }

    #[test]
    fn matchers_read_problems() {
        let root = Path::new("C:/game");
        let luau = "src/server/Main.server.luau(15,13): TypeError: Value of type 'Humanoid?' could be nil\n\
                    src/server/Main.server.luau(9,7): LocalUnused: Variable 'MAX_HP' is never used\n\
                    unrelated line";
        let p = problems(&Matcher::Builtin("luau".into()), luau, root, "check");
        let d = &p[&root.join("src/server/Main.server.luau")];
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].severity, Some(DiagnosticSeverity::ERROR));
        assert_eq!(
            (d[0].range.start.line, d[0].range.start.character),
            (14, 12)
        );
        assert_eq!(d[1].severity, Some(DiagnosticSeverity::WARNING));
        assert_eq!(d[0].source.as_deref(), Some("check"));
        let selene = "src/a.luau:3:7: warning[unused_variable]: x is unused\nResults: 1 warning";
        let p = problems(&Matcher::Builtin("selene".into()), selene, root, "lint");
        assert_eq!(p[&root.join("src/a.luau")][0].message, "x is unused");
        let generic = "build/x.c:10:2: error: missing ;\nlib.rs:4: warning: odd";
        let p = problems(&Matcher::Builtin("generic".into()), generic, root, "b");
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[&root.join("lib.rs")][0].severity,
            Some(DiagnosticSeverity::WARNING)
        );
        let custom = Matcher::Custom {
            regex: r"^ERR (\S+) line (\d+): (.*)$".into(),
            file: 1,
            line: 2,
            column: None,
            severity: None,
            message: 3,
            location: None,
        };
        let p = problems(&custom, "ERR src/b.luau line 4: boom", root, "c");
        assert_eq!(p[&root.join("src/b.luau")][0].range.start.line, 3);
    }

    /// A folder for one test, removed when it ends.
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("atomacode-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Each task as `name|what runs|D for default, R for run`.
    fn lines(tasks: &[Task]) -> Vec<String> {
        tasks
            .iter()
            .map(|t| {
                let runs = match (&t.command, &t.program) {
                    (Some(c), _) => format!("sh: {c}"),
                    (_, Some(p)) => format!("{p} {}", t.args.join(" ")),
                    _ => String::new(),
                };
                let flags = format!(
                    "{}{}",
                    if t.default { "D" } else { "" },
                    if t.run { "R" } else { "" }
                );
                format!("{}|{}|{flags}", t.name, runs.trim())
            })
            .collect()
    }

    /// A folder's build files become tasks with no `tasks.toml` (ADR 0021 decision 1).
    #[test]
    fn a_folders_build_files_give_tasks() {
        let dir = Temp::new("detect-none");
        assert!(detect(&dir.0).is_empty());

        let dir = Temp::new("detect-cargo");
        dir.write("Cargo.toml", "[package]\nname = 'a'\n");
        assert_eq!(
            lines(&detect(&dir.0)),
            [
                "cargo build|cargo build --message-format=short|D",
                "cargo run|cargo run --message-format=short|R",
                "cargo test|cargo test --message-format=short|",
                "cargo check|cargo check --message-format=short|",
                "cargo clippy|cargo clippy --message-format=short|",
            ]
        );

        // Scripts run through the shell with the package manager whose lock file is there.
        // `start` is the run task before `dev`; a name that needs quoting is left out.
        let dir = Temp::new("detect-node");
        dir.write(
            "package.json",
            r#"{"scripts": {"build": "tsc -p .", "dev": "vite", "start": "node .", "test:unit": "vitest", "odd name": "x"}}"#,
        );
        dir.write("pnpm-lock.yaml", "");
        let tasks = detect(&dir.0);
        assert_eq!(
            lines(&tasks),
            [
                "pnpm run build|sh: pnpm run build|D",
                "pnpm run dev|sh: pnpm run dev|",
                "pnpm run start|sh: pnpm run start|R",
                "pnpm run test:unit|sh: pnpm run test:unit|",
            ]
        );
        assert_eq!(
            tasks[0].problem_matcher,
            Some(Matcher::Builtin("tsc".into()))
        );
        assert_eq!(
            tasks[1].problem_matcher,
            Some(Matcher::Builtin("generic".into()))
        );
        // A package file that isn't JSON gives nothing, and no error.
        dir.write("package.json", "{ not json");
        assert!(detect(&dir.0).is_empty());

        let dir = Temp::new("detect-go");
        dir.write("go.mod", "module a\n");
        assert_eq!(
            lines(&detect(&dir.0)),
            [
                "go build|go build ./...|D",
                "go run|go run .|R",
                "go test|go test ./...|",
                "go vet|go vet ./...|",
            ]
        );

        // The build configures first. With two build systems the first found is the default.
        let dir = Temp::new("detect-mixed");
        dir.write("CMakeLists.txt", "project(a)\n");
        dir.write(
            "Makefile",
            "CC := gcc\nOUT = a\n.PHONY: all run\nall: main.o\n\t$(CC) -o $(OUT) main.o\nrun: all\n\t./a\n%.o: %.c\n\t$(CC) -c $<\nall: extra\n",
        );
        dir.write("app.csproj", "<Project/>");
        let tasks = detect(&dir.0);
        assert_eq!(
            lines(&tasks),
            [
                "cmake configure|cmake -S . -B build|",
                "cmake build|cmake --build build|D",
                "dotnet build|dotnet build|",
                "dotnet run|dotnet run|R",
                "dotnet test|dotnet test|",
                "make|make|",
                "make all|make all|",
                "make run|make run|",
            ]
        );
        let names: Vec<String> = order(&tasks, "cmake build")
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, ["cmake configure", "cmake build"]);
        // Every detected task passes the checks a written one does.
        for mut t in tasks {
            resolve(&mut t, &[]).unwrap();
        }
    }

    /// The other build systems, each by its file in the root: its build task is the default
    /// one and its run task the F5 one.
    #[test]
    fn more_build_files_give_tasks() {
        for (file, want) in BUILD_FILES {
            let dir = Temp::new("detect-more");
            dir.write(file, "");
            let tasks = detect(&dir.0);
            let got: Vec<String> = tasks
                .iter()
                .map(|t| {
                    let mark = match (t.default, t.run) {
                        (true, _) => "!",
                        (_, true) => ">",
                        _ => "",
                    };
                    let args = t.args.join(" ");
                    format!("{mark}{} {args}", t.program.as_deref().unwrap())
                })
                .collect();
            let got: Vec<&str> = got.iter().map(|g| g.trim()).collect();
            assert_eq!(got, *want, "{file}");
            for mut t in tasks {
                assert_eq!(
                    t.name,
                    format!("{} {}", t.program.as_deref().unwrap(), t.args.join(" ")).trim()
                );
                resolve(&mut t, &[]).unwrap();
            }
        }
        // Both Gradle files give one set of tasks, run by the project's own Gradle.
        let dir = Temp::new("detect-gradle");
        dir.write("build.gradle", "");
        dir.write("build.gradle.kts", "");
        let wrapper = if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        };
        dir.write(wrapper, "");
        let tasks = detect(&dir.0);
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].name, "gradle build");
        assert_eq!(
            tasks[0].program.as_deref(),
            Some(&*dir.0.join(wrapper).to_string_lossy())
        );
    }

    /// F5, Debug and Test take the first Python found outside the Microsoft Store's app
    /// aliases, then `py`; a Store alias only as the last resort, which F5 runs and warns about.
    #[test]
    fn python_is_not_the_store_stand_in() {
        let out = Path::new("/no/build");
        let file = Path::new("/work/a.py");
        // A fake PATH: each program and where the first of it is.
        let on = |found: Vec<(&'static str, PathBuf)>| {
            move |p: &str| found.iter().find(|(n, _)| *n == p).map(|(_, f)| f.clone())
        };
        let run = |find: &dyn Fn(&str) -> Option<PathBuf>| {
            let (steps, note) = file_steps(file, false, out, find).unwrap();
            (steps[0].program.clone().unwrap(), note)
        };
        let real = PathBuf::from(r"C:\Python313\python.exe");
        let venv = PathBuf::from(r"C:\work\.venv\Scripts\python.exe");
        let py = PathBuf::from(r"C:\Windows\py.exe");
        // Off Windows there are no Store aliases: the first found wins, as before.
        let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| cfg!(windows)) else {
            let both = on(vec![("python", real), ("py", py)]);
            assert_eq!(run(&both), ("python".to_owned(), None));
            return;
        };
        // The folder is matched in any case.
        let apps =
            PathBuf::from(local.to_string_lossy().to_uppercase()).join(r"microsoft\WindowsApps");
        let stub = apps.join("python.exe");
        let stub3 = apps.join("python3.exe");

        // Only the stand-in: it runs, and F5 says what to do if it asks to install Python.
        let only = on(vec![("python", stub.clone()), ("python3", stub3.clone())]);
        assert_eq!(run(&only), ("python".to_owned(), Some(STORE_PYTHON)));
        // With the launcher: py.
        let with_py = on(vec![("python", stub.clone()), ("py", py.clone())]);
        assert_eq!(run(&with_py), ("py".to_owned(), None));
        // A venv's python first on PATH still wins.
        let venv_first = on(vec![
            ("python", venv),
            ("python3", stub3),
            ("py", py.clone()),
        ]);
        assert_eq!(run(&venv_first), ("python".to_owned(), None));
        // py alone.
        assert_eq!(run(&on(vec![("py", py)])), ("py".to_owned(), None));
        // A real python is not passed over.
        assert_eq!(
            run(&on(vec![("python", real)])),
            ("python".to_owned(), None)
        );
        // None: the message names all three.
        assert_eq!(
            file_steps(file, false, out, &on(vec![])).unwrap_err(),
            "To run a.py, Atoma Code needs python, python3 or py on PATH: none was found."
        );
        // Debug and Test choose with the same function.
        let names = ["python", "python3", "py"];
        assert_eq!(pick(&names, &with_py).map(|(n, _)| n), Some("py"));
        assert_eq!(pick(&names, &only).map(|(n, _)| n), Some("python"));
        assert!(!in_store_apps(
            &apps.with_file_name("WindowsAppsX").join("python.exe")
        ));

        // python.org's install manager puts python, python3 and py all in that folder: py is
        // never a stand-in, so it is taken before them, with no note.
        let manager = on(vec![
            ("python", stub.clone()),
            ("python3", apps.join("python3.exe")),
            ("py", apps.join("py.exe")),
        ]);
        assert_eq!(run(&manager), ("py".to_owned(), None));
        assert_eq!(pick(&names, &manager).map(|(n, _)| n), Some("py"));
        // Only Python is passed over: PowerShell 7 from the Store is a pwsh alias there, and it
        // still comes before Windows PowerShell.
        let ps = on(vec![
            ("pwsh", apps.join("pwsh.exe")),
            (
                "powershell",
                PathBuf::from(r"C:\Windows\System32\powershell.exe"),
            ),
        ]);
        let (steps, note) = file_steps(Path::new("/work/a.ps1"), false, out, &ps).unwrap();
        assert_eq!((steps[0].program.as_deref(), note), (Some("pwsh"), None));
        assert!(!stand_in("node", &apps.join("node.exe")));
    }

    /// A note given to a chain ends the message it fails with, also when its step fails at
    /// once, as the Store's Python stand-in does; once per runner, and only to a running chain.
    #[test]
    fn a_chain_that_fails_at_once_keeps_its_note() {
        if crate::terminal::default_shell().is_err() {
            return;
        }
        let ctx = egui::Context::default();
        let mut terms = Terminals::default();
        terms.poll(&ctx);
        let fails = |name: &str| {
            let mut task = made(name, "", &[], None);
            (task.program, task.command) = (None, Some("exit 3".to_owned()));
            vec![task]
        };
        let mut runner = Runner::default();
        assert!(!runner.note("Run a.py", "Not yet."), "nothing is running");
        runner.start("Run a.py", fails("Run a.py"), std::env::temp_dir());
        runner.start("Run b.py", fails("Run b.py"), std::env::temp_dir());
        let mut status = Vec::new();
        status.extend(runner.tick(&mut terms, &mut |_, _, _| {}).status);
        assert!(runner.note("Run a.py", STORE_PYTHON));
        assert!(!runner.note("Run b.py", STORE_PYTHON), "once per runner");
        let until = Instant::now() + Duration::from_secs(60);
        while runner.running("Run a.py") || runner.running("Run b.py") {
            terms.poll(&ctx);
            status.extend(runner.tick(&mut terms, &mut |_, _, _| {}).status);
            assert!(Instant::now() < until, "{status:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        let failed: Vec<&str> = status
            .iter()
            .filter(|(_, error)| *error)
            .map(|(s, _)| s.as_str())
            .collect();
        let noted = format!("Task Run a.py failed with code 3. {STORE_PYTHON}");
        assert!(failed.contains(&noted.as_str()), "{status:?}");
        assert!(
            failed.contains(&"Task Run b.py failed with code 3"),
            "{status:?}"
        );
    }

    /// F5 with no run task runs the open file, in the file's folder: an interpreter runs it;
    /// a compiler builds it into the build folder, and the program runs next.
    #[test]
    fn a_file_runs_with_its_languages_tool() {
        let dir = Temp::new("file-run");
        let out = dir.0.join("out");
        // Only these programs are "on PATH".
        let have = |names: &'static [&'static str]| {
            move |p: &str| {
                names
                    .contains(&p)
                    .then(|| PathBuf::from(format!("/bin/{p}")))
            }
        };
        let file = Path::new("/work/tools/gen.js");
        let (steps, note) = file_steps(file, false, &out, &have(&["node", "deno"])).unwrap();
        assert_eq!(note, None);
        assert_eq!(
            lines(&steps),
            [format!("Run gen.js|node {}|", file.to_string_lossy())]
        );
        assert_eq!(
            steps[0].cwd.as_deref(),
            Some(&*Path::new("/work/tools").to_string_lossy())
        );
        assert!(!out.exists(), "an interpreter needs no build folder");
        // The first of the language's tools that is installed; the ending in any case.
        let ts = Path::new("/work/a.TS");
        let steps = file_steps(ts, false, &out, &have(&["node", "deno"]))
            .unwrap()
            .0;
        assert_eq!(steps[0].program.as_deref(), Some("deno"));
        assert_eq!(steps[0].args[0], "run");

        // A compiler, then the program it built.
        let file = Path::new("/work/main.rs");
        let exe = out.join(format!("main{}", std::env::consts::EXE_SUFFIX));
        let steps = file_steps(file, false, &out, &have(&["rustc"])).unwrap().0;
        assert_eq!(
            lines(&steps),
            [
                format!(
                    "Build main.rs|rustc --error-format=short {} -o {}|",
                    file.display(),
                    exe.display()
                ),
                format!("Run main.rs|{}|", exe.display()),
            ]
        );
        assert_eq!(
            steps[0].problem_matcher,
            Some(Matcher::Builtin("rustc".into()))
        );
        assert_eq!(steps[1].problem_matcher, None);
        assert!(out.is_dir(), "the build folder is made");
        // Build alone is the compiler; a file that isn't compiled has nothing to build.
        let steps = file_steps(file, true, &out, &have(&["rustc"])).unwrap().0;
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].name, "Build main.rs");
        let py = Path::new("/work/a.py");
        assert_eq!(
            file_steps(py, true, &out, &have(&["python"])).unwrap_err(),
            "a.py needs no build: Run runs it."
        );

        // None of the language's tools installed: the message names them.
        assert_eq!(
            file_steps(Path::new("/work/a.c"), false, &out, &have(&[])).unwrap_err(),
            "To run a.c, Atoma Code needs gcc, clang, cc, zig or cl on PATH: none was found."
        );
        assert_eq!(
            file_steps(Path::new("/work/a.rb"), false, &out, &have(&[])).unwrap_err(),
            "To run a.rb, Atoma Code needs ruby on PATH: none was found."
        );
        // A type AtomaCode can't run, and a file with no ending.
        for odd in ["/work/notes.txt", "/work/Makefile"] {
            let e = file_steps(Path::new(odd), false, &out, &have(&["node"])).unwrap_err();
            assert!(e.starts_with("Atoma Code has no way to run"), "{e}");
        }
        // A batch file's arguments go through cmd.exe: a path it would misread is refused.
        if cfg!(windows) {
            let batch = |p: &str| Some(PathBuf::from(format!(r"C:\kotlin\{p}.bat")));
            let e = file_steps(Path::new(r"C:\r&d\a.kt"), false, &out, &batch).unwrap_err();
            assert!(e.starts_with("kotlinc is a batch file"), "{e}");
            assert!(file_steps(Path::new(r"C:\rd\a.kt"), false, &out, &batch).is_ok());
        }

        // The table: every tool is given the file, a compiler says where its program goes,
        // and no ending is claimed twice.
        let mut seen: Vec<&str> = Vec::new();
        for l in LANGS {
            assert!(BUILTIN.contains(&l.matcher), "{}", l.exts[0]);
            for t in l.tools {
                assert!(t.contains("{file}"), "{}: {t}", l.exts[0]);
                let builds = t.contains("{out}") || t.contains("{stem}");
                assert_eq!(builds, !l.then.is_empty(), "{}: {t}", l.exts[0]);
            }
            for e in l.exts {
                assert!(!seen.contains(e), "{e} twice");
                assert_eq!(*e, e.to_lowercase());
                seen.push(e);
            }
        }
    }

    /// A C or C++ program in several files of one folder is built from all of them, named
    /// after the file with `main`; F5 in a helper file builds the same program.
    #[test]
    fn a_program_of_several_files_is_built_together() {
        let dir = Temp::new("several");
        dir.write(
            "main.c",
            "#include \"util.h\"\nint main(void) { return add(1, 2); }\n",
        );
        dir.write("util.c", "int add(int a, int b) { return a + b; }\n");
        dir.write("more.c", "int twice(int a) { return 2 * a; }\n");
        dir.write("notes.txt", "int main(void) {}\n");
        dir.write("view.cpp", "int main() {}\n");
        let out = dir.0.join("out");
        let gcc = |p: &str| (p == "gcc").then(|| PathBuf::from("/bin/gcc"));
        let build = |file: &str| {
            let steps = file_steps(&dir.0.join(file), true, &out, &gcc).unwrap().0;
            let names: Vec<String> = steps[0]
                .args
                .iter()
                .map(|a| {
                    Path::new(a)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                })
                .collect();
            (steps[0].name.clone(), names)
        };
        let exe = format!("main{}", std::env::consts::EXE_SUFFIX);
        let want = vec![
            "main.c".to_owned(),
            "more.c".into(),
            "util.c".into(),
            "-o".into(),
            exe,
        ];
        assert_eq!(build("main.c"), ("Build main.c".to_owned(), want.clone()));
        assert_eq!(
            build("util.c"),
            ("Build util.c".to_owned(), want),
            "from a helper file"
        );
        // Two programs in one folder: the open one with the helpers; a helper file alone.
        dir.write("other.c", "int main(void) { return 0; }\n");
        assert_eq!(
            build("other.c").1[..4],
            ["other.c", "more.c", "util.c", "-o"]
        );
        assert_eq!(build("util.c").1[..2], ["util.c", "-o"]);
        // C++ files are not C files, and the other way round.
        let gpp = |p: &str| (p == "g++").then(|| PathBuf::from("/bin/g++"));
        let steps = file_steps(&dir.0.join("view.cpp"), true, &out, &gpp)
            .unwrap()
            .0;
        assert_eq!(steps[0].args.len(), 3, "{:?}", steps[0].args);
        // Microsoft's compiler writes its object files into the build folder.
        let files = ["a.c".to_owned(), "b.c".to_owned()];
        let (program, args) = filled(
            "cl /nologo {file} /Fe:{out} /Fo:{dir}",
            &files,
            &out.join("a"),
        );
        assert_eq!(program, "cl");
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(args[..3], ["/nologo", "a.c", "b.c"]);
        assert_eq!(args[4], format!("/Fo:{}{sep}", out.display()));
    }

    /// Runs a chain of steps in real terminals to its end. Returns whether every step ended
    /// well, and each step's output by its name.
    fn run_chain(steps: Vec<Task>, dir: &Path) -> (bool, HashMap<String, String>) {
        let ctx = egui::Context::default();
        let mut terms = Terminals::default();
        terms.poll(&ctx);
        let mut runner = Runner::default();
        // Every step's output is read, with or without a matcher.
        let steps: Vec<Task> = steps
            .into_iter()
            .map(|t| Task { watch: true, ..t })
            .collect();
        runner.start("chain", steps, dir.to_path_buf());
        let mut output: HashMap<String, String> = HashMap::new();
        let until = Instant::now() + Duration::from_secs(120);
        loop {
            terms.poll(&ctx);
            let tick = runner.tick(&mut terms, &mut |name, text, _| {
                if !text.is_empty() {
                    output.insert(name.to_owned(), text.to_owned());
                }
            });
            if let Some((_, ok)) = tick.finished.first() {
                return (*ok, output);
            }
            assert!(Instant::now() < until, "the chain didn't end: {output:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A lone Rust file is compiled and run for real, from a folder with a space in its
    /// name; a mistake in it stops the chain at the compiler, with the problem read.
    #[test]
    fn a_rust_file_is_built_and_run() {
        if crate::proc::find("rustc").is_none() {
            return;
        }
        let dir = Temp::new("run rust");
        dir.write(
            "hello.rs",
            "fn main() {\n    println!(\"sum {}\", 20 + 22);\n}\n",
        );
        let file = dir.0.join("hello.rs");
        let find = |p: &str| crate::proc::find(p);
        let steps = file_steps(&file, false, &dir.0.join("out"), &find)
            .unwrap()
            .0;
        let (ok, output) = run_chain(steps, &dir.0);
        assert!(ok, "{output:?}");
        assert!(output["Run hello.rs"].contains("sum 42"), "{output:?}");

        dir.write("hello.rs", "fn main() {\n    let n: u8 = \"no\";\n}\n");
        let steps = file_steps(&file, false, &dir.0.join("out"), &find)
            .unwrap()
            .0;
        let matcher = steps[0].problem_matcher.clone().unwrap();
        let (ok, output) = run_chain(steps, &dir.0);
        assert!(!ok && !output.contains_key("Run hello.rs"), "{output:?}");
        let found = problems(&matcher, &output["Build hello.rs"], &dir.0, "t");
        let at = &found[&file][0];
        assert_eq!(at.range.start.line, 1, "{output:?}");
        assert!(at.message.contains("mismatched types"), "{output:?}");
    }

    /// On Windows a task whose program is a batch file is called from PowerShell, and its
    /// arguments arrive whole.
    #[test]
    fn a_batch_program_is_called_from_powershell() {
        let words = ["it's".to_owned(), "a b".to_owned()];
        assert_eq!(
            call_line(r"C:\k\kotlinc.bat", &words),
            r"& 'C:\k\kotlinc.bat' 'it''s' 'a b'"
        );
        if !cfg!(windows) {
            return;
        }
        let dir = Temp::new("batch task");
        dir.write("show.cmd", "@echo off\r\necho got [%~1] [%~2]\r\n");
        let program = dir.0.join("show.cmd").to_string_lossy().into_owned();
        let task = made("show", &program, &["a b", "c"], None);
        let cmd = ShellSpec {
            program: "cmd.exe".into(),
            args: vec![],
        };
        let made = spec(&task, &cmd).unwrap();
        assert!(made.program.contains("powershell") || made.program.contains("pwsh"));
        assert_eq!(made.args[..3], ["-NoLogo", "-NoProfile", "-Command"]);
        let (ok, output) = run_chain(vec![task], &dir.0);
        assert!(ok && output["show"].contains("got [a b] [c]"), "{output:?}");
    }

    /// The matchers of the detected tasks, on lines the real tools print. The cargo lines
    /// are from cargo 1.x with `--message-format=short` on this project's toolchain.
    #[test]
    fn the_build_tools_matchers_read_real_output() {
        let root = Path::new("C:/p");
        let at = |d: &Diagnostic| (d.range.start.line, d.range.start.character);
        let cargo = "    Checking broken v0.1.0 (C:\\p)\n\
            src\\main.rs:3:18: error[E0308]: mismatched types: expected `u32`, found `&str`\n\
            src\\main.rs:2:9: warning: unused variable: `unused`: help: if this is intentional, prefix it with an underscore: `_unused`\n\
            warning: `broken` (bin \"broken\") generated 1 warning (run `cargo fix --bin \"broken\" -p broken` to apply 1 suggestion)\n\
            error: could not compile `broken` (bin \"broken\") due to 1 previous error\n";
        let p = problems(
            &Matcher::Builtin("rustc".into()),
            cargo,
            root,
            "cargo build",
        );
        assert_eq!(p.len(), 1);
        let d = &p[&root.join("src\\main.rs")];
        assert_eq!(d.len(), 2);
        assert_eq!(at(&d[0]), (2, 17));
        assert_eq!(d[0].severity, Some(DiagnosticSeverity::ERROR));
        assert_eq!(
            d[0].message,
            "mismatched types: expected `u32`, found `&str`"
        );
        assert_eq!(d[1].severity, Some(DiagnosticSeverity::WARNING));

        // tsc, and MSBuild (dotnet build), which ends the line with the project.
        let tsc = "src/a.ts(3,7): error TS2304: Cannot find name 'x'.\n\
            C:\\p\\Program.cs(7,13): warning CS0168: The variable 'e' is declared but never used [C:\\p\\app.csproj]\n\
            Found 1 error in src/a.ts:3\n";
        let p = problems(&Matcher::Builtin("tsc".into()), tsc, root, "build");
        assert_eq!(p.len(), 2);
        assert_eq!(at(&p[&root.join("src/a.ts")][0]), (2, 6));
        let d = &p[Path::new("C:\\p\\Program.cs")][0];
        assert_eq!(d.severity, Some(DiagnosticSeverity::WARNING));
        assert!(
            d.message.starts_with("CS0168: The variable"),
            "{}",
            d.message
        );

        // go build and go vet: with a column, and without one.
        let go = "# example.com/a\n\
            ./main.go:5:2: declared and not used: x\n\
            pkg/b.go:12: undefined: y\n";
        let p = problems(&Matcher::Builtin("go".into()), go, root, "go build");
        assert_eq!(p.len(), 2);
        let d = &p[&root.join("./main.go")][0];
        assert_eq!(
            (at(d), d.message.as_str()),
            ((4, 1), "declared and not used: x")
        );
        assert_eq!(d.severity, Some(DiagnosticSeverity::ERROR));
        assert_eq!(at(&p[&root.join("pkg/b.go")][0]), (11, 0));

        // generic takes gcc's and clang's lines, and a `[code]` after the severity.
        let generic = "main.c:4:5: error: expected ';' before 'return'\n\
            lib.c:9:1: warning[W1]: odd\n";
        let p = problems(&Matcher::Builtin("generic".into()), generic, root, "make");
        assert_eq!(p.len(), 2);
        assert_eq!(p[&root.join("lib.c")][0].message, "odd");
    }

    /// `env`, `problems_after` and the placeholders (ADR 0021 decision 4).
    #[test]
    fn a_task_takes_env_inputs_and_the_open_file() {
        let text = r#"
[[task]]
name = "serve"
command = "serve --port ${input:Port} ${file}"
env = { MODE = "${input:Mode}", HOME_PORT = "${input:Port}" }
problems_after = "^Rebuilding"

[[task]]
name = "open"
program = "browser"
args = ["http://localhost:${input:Port}"]
cwd = "${input:Folder}"
depends_on = ["serve"]
"#;
        let tasks = parse(text, &[]).unwrap();
        assert_eq!(tasks[0].env["MODE"], "${input:Mode}");
        let mut steps = order(&tasks, "open").unwrap();
        // Each label once, in the order the steps name them; env values in key order.
        assert_eq!(
            asks(&steps),
            (
                vec!["Port".to_owned(), "Mode".to_owned(), "Folder".to_owned()],
                true
            )
        );
        let answers = [
            ("Port".to_owned(), "8080".to_owned()),
            // An answer that looks like a placeholder stays as typed.
            ("Mode".to_owned(), "${input:Port}".to_owned()),
        ];
        fill(&mut steps, &answers, Some(Path::new("/p/a b.txt")));
        assert_eq!(
            steps[0].command.as_deref(),
            Some("serve --port 8080 \0/p/a b.txt\0")
        );
        assert_eq!(steps[0].env["MODE"], "${input:Port}");
        assert_eq!(steps[0].env["HOME_PORT"], "8080");
        assert_eq!(steps[1].args, ["http://localhost:8080"]);
        // No answer for it: the placeholder stays.
        assert_eq!(steps[1].cwd.as_deref(), Some("${input:Folder}"));

        let bad = "[[task]]\nname='a'\ncommand='x'\nproblems_after='('\n";
        let e = parse(bad, &[]).unwrap_err();
        assert!(e.starts_with("Task a: problems_after:"), "{e}");
    }

    /// A watching task's problems come from its latest build only.
    #[test]
    fn a_watching_task_reads_its_latest_build() {
        let out = "Starting compilation in watch mode...\n\
                   src/a.ts(3,7): error TS2304: Cannot find name 'x'.\n\
                   File change detected. Starting incremental compilation...\n\
                   src/b.ts(1,1): error TS1005: ';' expected.\n";
        let after = Some(r"Starting (incremental )?compilation.*$");
        let root = Path::new("/p");
        let tsc = Matcher::Builtin("tsc".into());
        let found = problems(&tsc, latest(out, after), root, "watch");
        assert_eq!(found.len(), 1);
        assert!(found.contains_key(&root.join("src/b.ts")));
        // No such line yet, or no regex: the whole output.
        assert_eq!(latest(out, Some("^never$")), out);
        assert_eq!(latest(out, None), out);
        assert_eq!(problems(&tsc, latest(out, None), root, "watch").len(), 2);
        // A running task's reading stops at its limit.
        assert_eq!(problems_up_to(&tsc, out, root, "watch", 1).len(), 1);
    }

    /// Three chains side by side through the real default shell (ADR 0021 decision 4): a
    /// problem is read while its task still runs, and a failed step stops only its chain.
    #[test]
    fn the_runner_runs_chains_side_by_side_and_reads_as_they_run() {
        let Ok(shell) = crate::terminal::default_shell() else {
            return;
        };
        // cmd keeps the quotes `echo` is given, and has no `sleep`.
        if shell.program.to_lowercase().contains("cmd") {
            return;
        }
        let ctx = egui::Context::default();
        let mut terms = Terminals::default();
        terms.poll(&ctx);
        let task = |name: &str, command: &str| {
            let mut t = made(name, "", &[], Some("luau"));
            (t.program, t.command) = (None, Some(command.to_owned()));
            t
        };
        let dir = std::env::temp_dir();
        let mut runner = Runner {
            every: Duration::from_millis(50),
            ..Default::default()
        };
        // `slow` prints a problem, then keeps running.
        let slow = "echo 'src/a.luau(3,1): TypeError: boom'; sleep 3";
        runner.start("slow", vec![task("slow", slow)], dir.clone());
        let late = "echo 'src/b.luau(1,1): TypeError: late'";
        let steps = vec![task("first", "echo hi"), task("quick", late)];
        runner.start("quick", steps, dir.clone());
        let steps = vec![task("fails", "exit 3"), task("never", "echo no")];
        runner.start("broken", steps, dir.clone());
        assert!(runner.running("slow") && !runner.running("first"));

        // The number of problems last reported per task.
        let mut found: HashMap<String, usize> = HashMap::new();
        let mut status: Vec<String> = Vec::new();
        let mut finished: Vec<(String, bool)> = Vec::new();
        let mut read_while_running = false;
        let until = Instant::now() + Duration::from_secs(60);
        while ["slow", "quick", "broken"]
            .iter()
            .any(|n| runner.running(n))
        {
            terms.poll(&ctx);
            let tick = runner.tick(&mut terms, &mut |name, _, p| {
                found.insert(name.to_owned(), p.values().map(Vec::len).sum());
            });
            status.extend(tick.status.into_iter().map(|(s, _)| s));
            finished.extend(tick.finished);
            read_while_running |= found.get("slow") == Some(&1) && runner.running("slow");
            assert!(Instant::now() < until, "{status:?} {found:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(read_while_running, "{status:?} {found:?}");
        for want in [
            "Task slow finished",
            "Task quick finished",
            "Task fails failed with code 3",
        ] {
            assert!(status.iter().any(|s| s == want), "{want}: {status:?}");
        }
        // Each chain's end is reported once, with how it went.
        finished.sort();
        assert_eq!(
            finished,
            [
                ("broken".to_owned(), false),
                ("quick".to_owned(), true),
                ("slow".to_owned(), true)
            ]
        );
        assert_eq!(found["slow"], 1);
        assert_eq!(found["quick"], 1);
        assert_eq!(found["first"], 0);
        // The step after the failed one never started: no terminal, and nothing reported.
        assert!(!found.contains_key("never"));
        assert_eq!(terms.list.len(), 4);
    }
}
