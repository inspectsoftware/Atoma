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
/// `${input:Label}` placeholders, each once and in order, and whether one names ``.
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

/// Puts the open file's path and the answers in place of the placeholders. A placeholder
/// with no answer stays. An answer is put in as it is: text inside it is not replaced again.
pub fn fill(steps: &mut [Task], answers: &[(String, String)], file: Option<&Path>) {
    let re = input();
    for t in steps {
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

/// The Python on `PATH`: `python`, else `python3` (`python` when neither is found, so the
/// failure names it).
pub fn python() -> &'static str {
    first_found(&["python", "python3"])
}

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

/// The tasks a folder's own build files imply (ADR 0021 decision 1), so a project can be
/// built and run with no `tasks.toml`. Each known build file in the root gives a few. The
/// first build task found is the `default` one (Ctrl+Shift+B), and the first run task is
/// the `run` one (F5).
pub fn detect(root: &Path) -> Vec<Task> {
    let has = |name: &str| root.join(name).is_file();
    let mut out: Vec<Task> = Vec::new();
    let mut add = |mut t: Task, default: bool, run: bool| {
        (t.default, t.run) = (default, run);
        out.push(t);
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

/// A task that runs one file with its interpreter (ADR 0021 decision 2), for F5 in a folder
/// with no run task. `None` for a file type AtomaCode has no way to run.
pub fn file_runner(file: &Path) -> Option<Task> {
    let ext = file.extension()?.to_string_lossy().to_ascii_lowercase();
    let path = file.to_string_lossy();
    let first = first_found;
    let (program, args): (&str, Vec<&str>) = match ext.as_str() {
        "py" => (python(), vec![&path]),
        "js" | "mjs" | "cjs" => ("node", vec![&path]),
        "go" => ("go", vec!["run", &path]),
        "sh" => (first(&["bash", "sh"]), vec![&path]),
        "ps1" => (
            first(&["pwsh", "powershell"]),
            vec!["-NoProfile", "-File", &path],
        ),
        "rb" => ("ruby", vec![&path]),
        "php" => ("php", vec![&path]),
        "pl" => ("perl", vec![&path]),
        "lua" => ("lua", vec![&path]),
        "luau" => ("luau", vec![&path]),
        _ => return None,
    };
    let name = file.file_name()?.to_string_lossy();
    let mut task = made(&format!("Run {name}"), program, &args, Some("generic"));
    // In the file's own folder, as when it is run by hand.
    task.cwd = file.parent().map(|d| d.to_string_lossy().into_owned());
    Some(task)
}

/// What the terminal runs for `task`: the program, or `shell` running the command line.
pub fn spec(task: &Task, shell: &ShellSpec) -> ShellSpec {
    if let Some(p) = &task.program {
        return ShellSpec {
            program: p.clone(),
            args: task.args.clone(),
        };
    }
    let line = task.command.clone().unwrap_or_default();
    let name = Path::new(&shell.program)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let args = match name.as_str() {
        "pwsh" | "powershell" => vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-Command".into(),
            line,
        ],
        "cmd" => vec!["/d".into(), "/c".into(), line],
        _ => vec!["-c".into(), line],
    };
    ShellSpec {
        program: shell.program.clone(),
        args,
    }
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
}

impl Default for Runner {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            watch: Vec::new(),
            every: PROBLEMS_EVERY,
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
        });
    }

    /// Once per frame, after the terminals were polled: reads the running steps' problems,
    /// then moves each chain on.
    pub fn tick(&mut self, terminals: &mut Terminals, sink: Sink<'_>) -> Tick {
        let mut tick = Tick {
            waiting: self.read_problems(terminals, &mut *sink),
            ..Default::default()
        };
        for run in std::mem::take(&mut self.runs) {
            let name = run.name.clone();
            let before = tick.status.len();
            match self.advance(run, terminals, &mut *sink, &mut tick.status) {
                Some(run) => self.runs.push(run),
                // Its last message is an error unless every step ended well.
                None => {
                    let failed = tick.status[before..].last().is_some_and(|(_, e)| *e);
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
            let started =
                terminals.start_task(&task.name, &spec(&task, &shell), Some(&cwd), &task.env);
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
        assert_eq!(spec(&t(None, Some("rojo")), &shell("pwsh")).args, ["a"]);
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
            ["/d", "/c", "echo hi"]
        );
        assert_eq!(
            spec(&t(Some("echo hi"), None), &shell("/bin/zsh")).args,
            ["-c", "echo hi"]
        );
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
                .start_task(&t.name, &spec(t, &shell), Some(&dir), &t.env)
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

    /// F5 with no run task runs the open file with its interpreter, in the file's folder.
    #[test]
    fn a_file_runs_with_its_interpreter() {
        let file = Path::new("/work/tools/gen.js");
        let t = file_runner(file).unwrap();
        assert_eq!(t.name, "Run gen.js");
        assert_eq!(t.program.as_deref(), Some("node"));
        assert_eq!(t.args, [file.to_string_lossy()]);
        assert_eq!(
            t.cwd.as_deref(),
            Some(&*Path::new("/work/tools").to_string_lossy())
        );
        let t = file_runner(Path::new("/work/main.GO")).unwrap();
        assert_eq!(t.args[0], "run");
        let t = file_runner(Path::new("/work/x.ps1")).unwrap();
        assert_eq!(t.args[..2], ["-NoProfile", "-File"]);
        // A type with no interpreter, and a file with no ending.
        assert!(file_runner(Path::new("/work/main.rs")).is_none());
        assert!(file_runner(Path::new("/work/Makefile")).is_none());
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
            Some("serve --port 8080 /p/a b.txt")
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
