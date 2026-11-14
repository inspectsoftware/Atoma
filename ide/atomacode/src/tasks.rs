//! Tasks (M12, ADR 0018): `.atomacode/tasks.toml` in the folder. Each task is a shell
//! command or a program with arguments, run in its own terminal tab; `depends_on` tasks run
//! first, in order, and stop the chain if one fails; a `background` task is started and not
//! waited for. A problem matcher reads the task's output when it ends and its findings join
//! the Problems tab. Tasks run programs, so a folder's tasks run only once it is trusted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};
use regex::Regex;
use serde::Deserialize;

use crate::terminal::ShellSpec;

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
    pub problem_matcher: Option<Matcher>,
}

/// How to read problems from a task's output.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Matcher {
    /// `luau` (luau-lsp analyze), `selene` (`--display-style=quiet`) or `generic`
    /// (`path:line:col: severity: message`).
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
        Some(Matcher::Builtin(b)) if !["luau", "selene", "generic"].contains(&b.as_str()) => {
            return Err(format!(
                "Task {}: no problem matcher {b} (luau, selene or generic)",
                t.name
            ));
        }
        Some(Matcher::Custom { regex, .. }) => {
            Regex::new(regex).map_err(|e| format!("Task {}: {e}", t.name))?;
        }
        _ => {}
    }
    Ok(())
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

fn diag(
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
pub fn problems(
    matcher: &Matcher,
    output: &str,
    root: &Path,
    task: &str,
) -> HashMap<PathBuf, Vec<Diagnostic>> {
    let mut out: HashMap<PathBuf, Vec<Diagnostic>> = HashMap::new();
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
                if let Some(c) = re.captures(l.trim()) {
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
            // selene quiet: `src/a.luau:3:7: warning[unused_variable]: message`;
            // generic: `path:line:col: error: message`.
            let re = if b == "selene" {
                Regex::new(r"^(.+?):(\d+):(\d+): (\w+)(?:\[[^\]]*\])?: (.*)$")
            } else {
                Regex::new(r"^(.+?):(\d+):(?:(\d+):)? ?(error|warning|info|note|hint)\w*:? (.*)$")
            }
            .expect("valid");
            for l in output.lines() {
                if let Some(c) = re.captures(l.trim()) {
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
                let Some(c) = re.captures(l) else { continue };
                let (Some(f), Some(m)) = (c.get(*file), c.get(*message)) else {
                    continue;
                };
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
            problem_matcher: None,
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
            problem_matcher: Some(Matcher::Builtin("luau".into())),
        };
        let dir = std::env::temp_dir();
        let run = |terms: &mut crate::terminal::Terminals, t: &Task| -> (Option<i32>, String) {
            let id = terms
                .start_task(&t.name, &spec(t, &shell), Some(&dir))
                .unwrap();
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                terms.poll(&ctx);
                let term = terms.by_id(id).unwrap();
                if term.exited.is_some() {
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
}
