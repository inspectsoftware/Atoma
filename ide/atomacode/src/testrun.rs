//! The test runner (ADR 0021 decision 6): which tests a file holds, the task that runs all
//! the tests, one file's or one test, and what a run's output says about each test.
//!
//! A run is a task (`tasks::Runner`), so it has a terminal tab like any other. This module
//! only knows the tools: Cargo, Go, pytest, and Node (its own runner, vitest, jest, mocha).

use std::path::Path;

use regex::Regex;

use crate::tasks::Task;

/// A test tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cargo,
    Go,
    Pytest,
    Node,
}

impl Kind {
    /// The tool of the folder `root`, from its build files: the one `Run all tests` uses.
    pub fn of_folder(root: &Path) -> Option<Kind> {
        let has = |n: &str| root.join(n).is_file();
        let python = [
            "pytest.ini",
            "pyproject.toml",
            "conftest.py",
            "setup.py",
            "setup.cfg",
            "tox.ini",
            "requirements.txt",
        ];
        if has("Cargo.toml") {
            Some(Kind::Cargo)
        } else if has("go.mod") {
            Some(Kind::Go)
        } else if python.iter().any(|n| has(n)) {
            Some(Kind::Pytest)
        } else if has("package.json") {
            Some(Kind::Node)
        } else {
            None
        }
    }

    /// The tool that runs the tests in `file`, from its ending.
    pub fn of_file(file: &Path) -> Option<Kind> {
        let name = file.file_name()?.to_string_lossy().to_lowercase();
        let ext = name.rsplit_once('.')?.1;
        match ext {
            "rs" => Some(Kind::Cargo),
            "go" if name.ends_with("_test.go") => Some(Kind::Go),
            "py" => Some(Kind::Pytest),
            "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "jsx" | "tsx" => Some(Kind::Node),
            _ => None,
        }
    }
}

/// A test in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// As the tool names it inside its file: `adds`, `TestAdds`, `TestApi::test_adds`,
    /// `adds numbers`.
    pub name: String,
    /// The 0-based line of its declaration.
    pub line: usize,
}

/// The tests declared in `text`, the content of `file`.
pub fn find(file: &Path, text: &str) -> Vec<Found> {
    let by_line = |re: &str| -> Vec<Found> {
        let re = Regex::new(re).expect("valid");
        let found = |(line, l): (usize, &str)| {
            let c = re.captures(l)?;
            let name = c.iter().skip(1).flatten().next()?.as_str().to_owned();
            Some(Found { name, line })
        };
        text.lines().enumerate().filter_map(found).collect()
    };
    match Kind::of_file(file) {
        Some(Kind::Cargo) => rust_tests(text),
        Some(Kind::Go) => by_line(r"^func\s+(Test\w*)\s*\("),
        Some(Kind::Pytest) => python_tests(text),
        // `it('name', …)` and `test("name", …)`, also with `.only` and the like.
        Some(Kind::Node) => {
            by_line(r#"^\s*(?:it|test)(?:\.\w+)?\(\s*(?:'([^']+)'|"([^"]+)"|`([^`]+)`)"#)
        }
        None => Vec::new(),
    }
}

/// `fn name` after a `#[test]` attribute (`#[tokio::test]` and the like too), with other
/// attributes, comments and blank lines allowed between the two.
fn rust_tests(text: &str) -> Vec<Found> {
    let attr = Regex::new(r"^#\[(?:\w+::)*test\b").expect("valid");
    let func = Regex::new(r"^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)").expect("valid");
    let mut out = Vec::new();
    let mut marked = false;
    for (line, l) in text.lines().enumerate() {
        let l = l.trim();
        if attr.is_match(l) {
            marked = true;
        } else if l.is_empty() || l.starts_with("#[") || l.starts_with("//") {
            // Between the attribute and its function.
        } else {
            if marked && let Some(c) = func.captures(l) {
                out.push(Found {
                    name: c[1].to_owned(),
                    line,
                });
            }
            marked = false;
        }
    }
    out
}

/// `def test_x` at the top level, and inside a `class Test…` as `Class::test_x`, which is
/// how pytest names it.
fn python_tests(text: &str) -> Vec<Found> {
    let class = Regex::new(r"^class\s+(Test\w*)").expect("valid");
    let func = Regex::new(r"^(\s*)(?:async\s+)?def\s+(test\w*)\s*\(").expect("valid");
    let mut out = Vec::new();
    let mut inside: Option<String> = None;
    for (line, l) in text.lines().enumerate() {
        if l.trim().is_empty() || l.trim_start().starts_with('#') {
            continue;
        }
        let top = !l.starts_with([' ', '\t']);
        if top {
            inside = class.captures(l).map(|c| c[1].to_owned());
        }
        if let Some(c) = func.captures(l) {
            let name = match (&inside, top) {
                (Some(class), false) => format!("{class}::{}", &c[2]),
                (_, true) => c[2].to_owned(),
                // An indented `def test…` outside a test class: a nested helper.
                (None, false) => continue,
            };
            out.push(Found { name, line });
        }
    }
    out
}

/// What to run.
#[derive(Clone, Copy, Debug)]
pub enum Scope<'a> {
    All,
    File(&'a Path),
    /// One test of a file, by its [`Found::name`].
    One(&'a Path, &'a str),
}

/// `path` relative to `root` with `/` between its parts; `None` outside it.
fn rel(root: &Path, path: &Path) -> Option<String> {
    let r = path.strip_prefix(root).ok()?;
    Some(r.to_string_lossy().replace('\\', "/"))
}

/// For a Rust file: the `cargo test` arguments that pick its package and target, and the
/// module path of its tests (`a::b` for `src/a/b.rs`), from the nearest `Cargo.toml` at or
/// above it inside `root`.
fn cargo_target(root: &Path, file: &Path) -> (Vec<String>, Option<String>) {
    let mut args = Vec::new();
    let krate = file
        .ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .find(|d| d.join("Cargo.toml").is_file());
    let Some(krate) = krate else {
        return (args, None);
    };
    let manifest = std::fs::read_to_string(krate.join("Cargo.toml")).unwrap_or_default();
    let name = toml::from_str::<toml::Table>(&manifest)
        .ok()
        .and_then(|t| t.get("package")?.get("name")?.as_str().map(str::to_owned));
    if let Some(name) = name {
        args.extend(["-p".to_owned(), name]);
    }
    let inside = rel(krate, file).unwrap_or_default();
    let stem = |s: &str| s.trim_end_matches(".rs").to_owned();
    let mut module = None;
    if let Some(t) = inside.strip_prefix("tests/") {
        // `tests/api.rs`, or `tests/api/main.rs`.
        let target = t.split('/').next().unwrap_or(t);
        args.extend(["--test".to_owned(), stem(target)]);
    } else if let Some(b) = inside.strip_prefix("src/bin/") {
        let target = b.split('/').next().unwrap_or(b);
        args.extend(["--bin".to_owned(), stem(target)]);
    } else if let Some(m) = inside.strip_prefix("src/") {
        let m = stem(m);
        let m = m.strip_suffix("/mod").unwrap_or(&m);
        if !matches!(m, "lib" | "main") {
            module = Some(m.replace('/', "::"));
        }
    }
    (args, module)
}

/// Whether `s` can sit between double quotes in any shell's command line as it is.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || " _.,:()/+-".contains(c))
}

/// The task that runs the tests of `scope` in the folder `root`, and its tool. `None` when
/// no tool is known for it. The task's name starts with `test: `.
pub fn task(root: &Path, scope: Scope<'_>) -> Option<(Kind, Task)> {
    let (kind, file, one) = match scope {
        Scope::All => (Kind::of_folder(root)?, None, None),
        Scope::File(f) => (Kind::of_file(f)?, Some(f), None),
        Scope::One(f, name) => (Kind::of_file(f)?, Some(f), Some(name)),
    };
    let what = match (file, one) {
        (_, Some(name)) => name.to_owned(),
        (Some(f), None) => f.file_name()?.to_string_lossy().into_owned(),
        (None, None) => "all".to_owned(),
    };
    let name = format!("test: {what}");
    let file_rel = file.and_then(|f| rel(root, f));
    let strs = |v: &[&str]| -> Vec<String> { v.iter().map(|s| (*s).to_owned()).collect() };
    // A program with arguments, or a line for the shell.
    let (program, args, matcher): (&str, Vec<String>, Option<&str>) = match kind {
        Kind::Cargo => {
            // Every target runs, also after one failed.
            let mut args = strs(&["test", "--no-fail-fast", "--message-format=short"]);
            if let Some(f) = file {
                let (target, module) = cargo_target(root, f);
                args.extend(target);
                // One filter is all cargo takes: the test's name, else the file's module.
                args.extend(one.map(str::to_owned).or(module));
            }
            ("cargo", args, Some("rustc"))
        }
        Kind::Go => {
            let mut args = strs(&["test", "-v"]);
            match &file_rel {
                Some(f) => {
                    let dir = f.rsplit_once('/').map_or(".", |(d, _)| d);
                    args.push(format!("./{dir}"));
                }
                None => args.push("./...".to_owned()),
            }
            if let Some(n) = one {
                args.extend(["-run".to_owned(), format!("^{n}$")]);
            }
            ("go", args, Some("go"))
        }
        Kind::Pytest => {
            let mut args = strs(&["-m", "pytest", "-v"]);
            match (&file_rel, one) {
                (Some(f), Some(n)) => args.push(format!("{f}::{n}")),
                (Some(f), None) => args.push(f.clone()),
                _ => {}
            }
            (crate::tasks::python(), args, None)
        }
        Kind::Node => {
            let mut task = node_task(root, &name, file_rel.as_deref(), one);
            task.watch = true;
            return Some((kind, task));
        }
    };
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut task = crate::tasks::made(&name, program, &args, matcher);
    // The results are read from its output, also with no matcher (pytest).
    task.watch = true;
    Some((kind, task))
}

/// Node's task: the package's own `test` script for all the tests; for a file or one test,
/// the runner the package names (vitest, jest or mocha, through `npx`), else `node --test`.
fn node_task(root: &Path, name: &str, file: Option<&str>, one: Option<&str>) -> Task {
    let package = std::fs::read_to_string(root.join("package.json")).unwrap_or_default();
    let shell = |line: String| {
        let mut t = crate::tasks::made(name, "", &[], Some("generic"));
        (t.program, t.command) = (None, Some(line));
        t
    };
    let Some(file) = file else {
        let has_script = serde_json::from_str::<serde_json::Value>(&package)
            .is_ok_and(|v| v["scripts"]["test"].is_string());
        return if has_script {
            shell(format!("{} test", crate::tasks::package_manager(root)))
        } else {
            crate::tasks::made(name, "node", &["--test"], Some("generic"))
        };
    };
    // A name that would need escaping in a shell line: the whole file runs.
    let one = one.filter(|n| plain(n));
    let with = |runner: &str, flag: &str| {
        let pick = one.map_or_else(String::new, |n| format!(" {flag} \"{n}\""));
        let file = crate::tasks::file_word(file);
        shell(format!("npx {runner} {file}{pick}"))
    };
    if package.contains("vitest") {
        with("vitest run", "-t")
    } else if package.contains("jest") {
        with("jest", "-t")
    } else if package.contains("mocha") {
        with("mocha", "-g")
    } else {
        let pattern = one.map(|n| format!("--test-name-pattern={n}"));
        let mut args = vec!["--test"];
        args.extend(pattern.as_deref());
        args.push(file);
        crate::tasks::made(name, "node", &args, Some("generic"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Skipped,
}

/// What a run said about one test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestResult {
    /// As the tool printed it: `shapes::tests::area` (cargo), `TestAdds` (go),
    /// `TestApi::test_adds` (pytest), `adds numbers` (node).
    pub name: String,
    pub outcome: Outcome,
    /// Where it failed, as printed: the path, and the 1-based line and column.
    pub at: Option<(String, usize, usize)>,
    /// Why it failed: the first line of the tool's message.
    pub message: String,
}

/// Each test's result in a run's `output`. A test printed twice keeps its last outcome.
pub fn results(kind: Kind, output: &str) -> Vec<TestResult> {
    let mut out: Vec<TestResult> = Vec::new();
    let set = |out: &mut Vec<TestResult>, name: &str, outcome: Outcome| match out
        .iter_mut()
        .find(|r| r.name == name)
    {
        Some(r) => r.outcome = outcome,
        None => out.push(TestResult {
            name: name.to_owned(),
            outcome,
            at: None,
            message: String::new(),
        }),
    };
    let num = |s: &str| s.parse::<usize>().unwrap_or(1);
    let lines: Vec<&str> = output.lines().collect();
    // The first line after `i` that says something.
    let next_text = |i: usize| -> String {
        let rest = lines.iter().skip(i + 1).map(|l| l.trim());
        rest.take(4)
            .find(|l| !l.is_empty())
            .unwrap_or_default()
            .to_owned()
    };
    match kind {
        Kind::Cargo => {
            let test = Regex::new(r"^test (.+?) \.\.\. (ok|FAILED|ignored)").expect("valid");
            // `thread 'tests::adds' (1234) panicked at src\lib.rs:18:9:`, the message below.
            let panic =
                Regex::new(r"^thread '(.+?)' (?:\(\d+\) )?panicked at (.+?):(\d+):(\d+):?$")
                    .expect("valid");
            for (i, l) in lines.iter().enumerate() {
                if let Some(c) = test.captures(l) {
                    let outcome = match &c[2] {
                        "ok" => Outcome::Passed,
                        "FAILED" => Outcome::Failed,
                        _ => Outcome::Skipped,
                    };
                    // `name - should panic ... ok`.
                    let name = c[1].split(" - ").next().unwrap_or(&c[1]);
                    set(&mut out, name, outcome);
                } else if let Some(c) = panic.captures(l.trim())
                    && let Some(r) = out.iter_mut().find(|r| r.name == c[1])
                {
                    r.at = Some((c[2].to_owned(), num(&c[3]), num(&c[4])));
                    r.message = next_text(i);
                }
            }
        }
        Kind::Go => {
            // With `-v`: `=== RUN   TestX`, then `    x_test.go:12: message`, then
            // `--- FAIL: TestX (0.00s)`.
            let end = Regex::new(r"^\s*--- (PASS|FAIL|SKIP): (\S+)").expect("valid");
            let at = Regex::new(r"^\s+(\S+\.go):(\d+): (.*)$").expect("valid");
            let mut place: Option<(String, usize, String)> = None;
            for l in &lines {
                if l.starts_with("=== RUN") {
                    place = None;
                } else if let Some(c) = at.captures(l) {
                    place.get_or_insert((c[1].to_owned(), num(&c[2]), c[3].to_owned()));
                } else if let Some(c) = end.captures(l) {
                    let outcome = match &c[1] {
                        "PASS" => Outcome::Passed,
                        "FAIL" => Outcome::Failed,
                        _ => Outcome::Skipped,
                    };
                    set(&mut out, &c[2], outcome);
                    if outcome == Outcome::Failed
                        && let Some((file, line, message)) = place.take()
                        && let Some(r) = out.iter_mut().find(|r| r.name == c[2])
                    {
                        r.at = Some((file, line, 1));
                        r.message = message;
                    }
                }
            }
        }
        Kind::Pytest => {
            // With `-v`: `tests/test_a.py::TestApi::test_x PASSED   [ 50%]`.
            let test = Regex::new(r"^(\S+?)::(\S+) (PASSED|FAILED|ERROR|SKIPPED|XFAIL|XPASS)")
                .expect("valid");
            // In the failures: `___ TestApi.test_x ___`, `E   assert 1 == 2`, then
            // `tests/test_a.py:12: AssertionError`.
            let head = Regex::new(r"^_{3,} (\S+) _{3,}$").expect("valid");
            let at = Regex::new(r"^(\S+\.py):(\d+): (.*)$").expect("valid");
            let (mut current, mut why): (Option<String>, String) = (None, String::new());
            for l in &lines {
                if let Some(c) = test.captures(l) {
                    let outcome = match &c[3] {
                        "PASSED" | "XFAIL" => Outcome::Passed,
                        "SKIPPED" => Outcome::Skipped,
                        _ => Outcome::Failed,
                    };
                    set(&mut out, &c[2], outcome);
                } else if let Some(c) = head.captures(l) {
                    current = Some(c[1].replace('.', "::"));
                    why.clear();
                } else if let Some(e) = l.strip_prefix("E ") {
                    if why.is_empty() {
                        why = e.trim().to_owned();
                    }
                } else if let Some(c) = at.captures(l)
                    && let Some(name) = &current
                    && let Some(r) = out.iter_mut().find(|r| r.name == *name)
                {
                    r.at = Some((c[1].to_owned(), num(&c[2]), 1));
                    r.message = if why.is_empty() {
                        c[3].to_owned()
                    } else {
                        why.clone()
                    };
                }
            }
        }
        Kind::Node => {
            // `✔ adds numbers (1.2ms)`, `✖ subtracts numbers (1.9ms)`, `﹣ is skipped (0.3ms)
            // # SKIP`: node's own runner. vitest and jest use `✓` and `×` or `✕`.
            let test =
                Regex::new(r"^\s*([✔✓√✖✗×✕﹣])\s+(.+?)(?:\s+\([\d.]+\s?ms\))?(?:\s+# SKIP.*)?$")
                    .expect("valid");
            // `test at math.test.js:8:1`, on the line before the failed test's name.
            let at = Regex::new(r"^\s*test at (.+?):(\d+):(\d+)$").expect("valid");
            let mut place: Option<(String, usize, usize)> = None;
            for (i, l) in lines.iter().enumerate() {
                if let Some(c) = at.captures(l) {
                    place = Some((c[1].to_owned(), num(&c[2]), num(&c[3])));
                } else if let Some(c) = test.captures(l) {
                    // `✖ failing tests:` is the runner's own heading.
                    if c[2].ends_with(':') {
                        continue;
                    }
                    let outcome = match &c[1] {
                        "✔" | "✓" | "√" => Outcome::Passed,
                        "﹣" => Outcome::Skipped,
                        _ => Outcome::Failed,
                    };
                    set(&mut out, &c[2], outcome);
                    if let Some(p) = place.take()
                        && let Some(r) = out.iter_mut().find(|r| r.name == c[2])
                    {
                        r.at = Some(p);
                        r.message = next_text(i);
                    }
                } else if !l.trim().is_empty() {
                    place = None;
                }
            }
        }
    }
    out
}

/// What the run said about the test `name` of a file ([`Found::name`]). A result's name may
/// have the module path in front (`shapes::tests::area` for `area`); among several, those
/// under `module` (the file's own, if known) count, and a failure wins.
pub fn outcome_of(results: &[TestResult], module: Option<&str>, name: &str) -> Option<Outcome> {
    let tail = format!("::{name}");
    let named: Vec<&TestResult> = results
        .iter()
        .filter(|r| r.name == name || r.name.ends_with(&tail))
        .collect();
    let under = |r: &&TestResult| module.is_some_and(|m| r.name.starts_with(&format!("{m}::")));
    let mine: Vec<&TestResult> = named.iter().copied().filter(under).collect();
    let pool = if mine.is_empty() { named } else { mine };
    let has = |o: Outcome| pool.iter().any(|r| r.outcome == o);
    [Outcome::Failed, Outcome::Passed, Outcome::Skipped]
        .into_iter()
        .find(|o| has(*o))
}

/// The module path of the tests in the Rust file `file` (`a::b` for `src/a/b.rs`), for
/// [`outcome_of`]. `None` for other files and for a crate's root file.
pub fn module_of(root: &Path, file: &Path) -> Option<String> {
    (Kind::of_file(file)? == Kind::Cargo)
        .then(|| cargo_target(root, file).1)
        .flatten()
}

/// `5 passed, 2 failed, 1 skipped`, leaving out what is zero; empty for no results.
pub fn summary(results: &[TestResult]) -> String {
    let count = |o: Outcome| results.iter().filter(|r| r.outcome == o).count();
    [
        (count(Outcome::Passed), "passed"),
        (count(Outcome::Failed), "failed"),
        (count(Outcome::Skipped), "skipped"),
    ]
    .iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect::<Vec<_>>()
    .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(found: &[Found]) -> Vec<(&str, usize)> {
        found.iter().map(|f| (f.name.as_str(), f.line)).collect()
    }

    #[test]
    fn finds_the_tests_in_a_file() {
        let rust = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n\n    #[test]\n    #[ignore = \"slow\"]\n    // why\n    fn slow_one() {}\n\n    #[tokio::test]\n    async fn waits() {}\n\n    fn helper() {}\n\n    #[test]\n    const X: u8 = 1;\n    fn not_a_test() {}\n}\n";
        assert_eq!(
            names(&find(Path::new("src/lib.rs"), rust)),
            [("adds", 5), ("slow_one", 10), ("waits", 13)]
        );
        let go = "package a\n\nfunc TestAdds(t *testing.T) {\n}\n\nfunc helper() {}\nfunc Test(t *testing.T) {}\n";
        assert_eq!(
            names(&find(Path::new("a/math_test.go"), go)),
            [("TestAdds", 2), ("Test", 6)]
        );
        // A Go file that isn't a test file has no tests.
        assert!(find(Path::new("a/math.go"), go).is_empty());
        let py = "import x\n\ndef test_top():\n    def test_inner():\n        pass\n\nclass TestApi:\n    # a comment\n    def test_adds(self):\n        pass\n\n    async def test_waits(self):\n        pass\n\nclass Helper:\n    def test_not_collected(self):\n        pass\n\ndef test_last():\n    pass\n";
        assert_eq!(
            names(&find(Path::new("tests/test_api.py"), py)),
            [
                ("test_top", 2),
                ("TestApi::test_adds", 8),
                ("TestApi::test_waits", 11),
                ("test_last", 18)
            ]
        );
        let js = "const test = require('node:test');\ntest('adds numbers', () => {});\n  it(\"subtracts\", async () => {});\ntest.skip(`is skipped`, () => {});\ntestHelper('no');\n";
        assert_eq!(
            names(&find(Path::new("math.test.js"), js)),
            [("adds numbers", 1), ("subtracts", 2), ("is skipped", 3)]
        );
        assert!(find(Path::new("notes.md"), "#[test]\nfn x() {}").is_empty());
    }

    /// What runs, as `program args` or `sh: line` (as `sh` is given it).
    fn runs(t: &Task) -> String {
        let sh = crate::terminal::ShellSpec {
            program: "sh".into(),
            args: vec![],
        };
        match (&t.command, &t.program) {
            (Some(_), _) => format!("sh: {}", crate::tasks::spec(t, &sh).unwrap().args[1]),
            (_, Some(p)) => format!("{p} {}", t.args.join(" ")),
            _ => String::new(),
        }
    }

    #[test]
    fn makes_the_task_for_each_scope() {
        let dir = std::env::temp_dir().join(format!("atomacode-testrun-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |rel: &str, text: &str| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        // No build file: no tool for all the tests.
        std::fs::create_dir_all(&dir).unwrap();
        assert!(task(&dir, Scope::All).is_none());

        // A Cargo workspace with a member.
        write("Cargo.toml", "[workspace]\nmembers = ['crates/app']\n");
        write("crates/app/Cargo.toml", "[package]\nname = 'app'\n");
        let lib = write("crates/app/src/lib.rs", "");
        let shapes = write("crates/app/src/geo/shapes.rs", "");
        let module = write("crates/app/src/geo/mod.rs", "");
        let api = write("crates/app/tests/api.rs", "");
        let (kind, all) = task(&dir, Scope::All).unwrap();
        assert_eq!(kind, Kind::Cargo);
        assert_eq!(all.name, "test: all");
        assert_eq!(
            runs(&all),
            "cargo test --no-fail-fast --message-format=short"
        );
        let base = "cargo test --no-fail-fast --message-format=short -p app";
        let of = |scope| runs(&task(&dir, scope).unwrap().1);
        assert_eq!(of(Scope::File(&lib)), base);
        assert_eq!(of(Scope::File(&shapes)), format!("{base} geo::shapes"));
        assert_eq!(of(Scope::File(&module)), format!("{base} geo"));
        assert_eq!(of(Scope::File(&api)), format!("{base} --test api"));
        assert_eq!(of(Scope::One(&shapes, "area")), format!("{base} area"));
        assert_eq!(
            of(Scope::One(&api, "the_api_adds")),
            format!("{base} --test api the_api_adds")
        );
        assert_eq!(
            task(&dir, Scope::One(&shapes, "area")).unwrap().1.name,
            "test: area"
        );
        assert_eq!(module_of(&dir, &shapes).as_deref(), Some("geo::shapes"));
        assert_eq!(module_of(&dir, &lib), None);

        // Go and pytest files run with their own tools, whatever the folder's is.
        let go = write("pkg/math/math_test.go", "");
        assert_eq!(of(Scope::File(&go)), "go test -v ./pkg/math");
        assert_eq!(
            of(Scope::One(&go, "TestAdds")),
            "go test -v ./pkg/math -run ^TestAdds$"
        );
        let py = write("tests/test_api.py", "");
        let python = crate::tasks::python();
        assert_eq!(
            of(Scope::One(&py, "TestApi::test_adds")),
            format!("{python} -m pytest -v tests/test_api.py::TestApi::test_adds")
        );
        assert_eq!(
            of(Scope::File(&py)),
            format!("{python} -m pytest -v tests/test_api.py")
        );

        // Node: its own runner, until the package names another.
        let js = write("src/math.test.js", "");
        assert_eq!(of(Scope::File(&js)), "node --test src/math.test.js");
        assert_eq!(
            of(Scope::One(&js, "adds numbers")),
            "node --test --test-name-pattern=adds numbers src/math.test.js"
        );
        write(
            "package.json",
            r#"{"scripts": {"test": "vitest run"}, "devDependencies": {"vitest": "^3"}}"#,
        );
        assert_eq!(
            of(Scope::One(&js, "adds numbers")),
            "sh: npx vitest run 'src/math.test.js' -t \"adds numbers\""
        );
        // A name a shell line can't hold as it is: the whole file runs.
        assert_eq!(
            of(Scope::One(&js, "costs $5 `now`")),
            "sh: npx vitest run 'src/math.test.js'"
        );
        // The file is one word for the shell, whatever its name.
        let spaced = write("src/my tests/it's $x.test.js", "");
        assert_eq!(
            of(Scope::File(&spaced)),
            r"sh: npx vitest run 'src/my tests/it'\''s $x.test.js'"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// cargo's lines are the real output of `cargo test` on a small crate (this project's
    /// toolchain, Windows).
    #[test]
    fn reads_cargos_real_output() {
        let out = "running 5 tests\n\
            test tests::slow_one ... ignored, slow\n\
            test shapes::tests::area_of_a_square ... ok\n\
            test tests::adds ... ok\n\
            test tests::adds_wrong ... FAILED\n\
            test shapes::tests::panics_plainly ... FAILED\n\
            \n\
            failures:\n\
            \n\
            ---- tests::adds_wrong stdout ----\n\
            \n\
            thread 'tests::adds_wrong' (13288) panicked at src\\lib.rs:18:9:\n\
            assertion `left == right` failed: one and one\n\
            \x20 left: 2\n\
            \x20right: 3\n\
            \n\
            ---- shapes::tests::panics_plainly stdout ----\n\
            \n\
            thread 'shapes::tests::panics_plainly' (10360) panicked at src\\shapes.rs:15:18:\n\
            index out of bounds: the len is 0 but the index is 3\n\
            note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\
            \n\
            test result: FAILED. 2 passed; 2 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        let r = results(Kind::Cargo, out);
        assert_eq!(r.len(), 5);
        assert_eq!(summary(&r), "2 passed, 2 failed, 1 skipped");
        let wrong = r.iter().find(|r| r.name == "tests::adds_wrong").unwrap();
        assert_eq!(wrong.at, Some(("src\\lib.rs".to_owned(), 18, 9)));
        assert_eq!(
            wrong.message,
            "assertion `left == right` failed: one and one"
        );
        let plain = &r[4];
        assert_eq!(plain.at, Some(("src\\shapes.rs".to_owned(), 15, 18)));
        assert_eq!(
            plain.message,
            "index out of bounds: the len is 0 but the index is 3"
        );
        // A file's test finds its result by the end of the name, under the file's module.
        assert_eq!(outcome_of(&r, None, "adds"), Some(Outcome::Passed));
        assert_eq!(outcome_of(&r, None, "adds_wrong"), Some(Outcome::Failed));
        assert_eq!(outcome_of(&r, None, "slow_one"), Some(Outcome::Skipped));
        assert_eq!(outcome_of(&r, None, "never_ran"), None);
        // `dds` is not the end of a path part.
        assert_eq!(outcome_of(&r, None, "dds"), None);
        let twice = results(
            Kind::Cargo,
            "test a::tests::same ... ok\ntest b::tests::same ... FAILED\n",
        );
        assert_eq!(outcome_of(&twice, Some("a"), "same"), Some(Outcome::Passed));
        assert_eq!(outcome_of(&twice, Some("b"), "same"), Some(Outcome::Failed));
        assert_eq!(outcome_of(&twice, None, "same"), Some(Outcome::Failed));
        assert_eq!(summary(&[]), "");
    }

    /// node's lines are the real output of `node --test` (v24) on a file with a passing, a
    /// failing and a skipped test.
    #[test]
    fn reads_nodes_real_output() {
        let out = "✔ adds numbers (1.2141ms)\n\
            ✖ subtracts numbers (1.9852ms)\n\
            ﹣ is skipped (0.3779ms) # SKIP\n\
            ℹ tests 3\n\
            ℹ pass 1\n\
            ℹ fail 1\n\
            \n\
            ✖ failing tests:\n\
            \n\
            test at math.test.js:8:1\n\
            ✖ subtracts numbers (1.9852ms)\n\
            \x20 AssertionError [ERR_ASSERTION]: Expected values to be strictly equal:\n\
            \x20 \n\
            \x20 2 !== 1\n";
        let r = results(Kind::Node, out);
        let by = |n: &str| r.iter().find(|r| r.name == n).unwrap();
        assert_eq!(by("adds numbers").outcome, Outcome::Passed);
        assert_eq!(by("is skipped").outcome, Outcome::Skipped);
        let failed = by("subtracts numbers");
        assert_eq!(failed.outcome, Outcome::Failed);
        assert_eq!(failed.at, Some(("math.test.js".to_owned(), 8, 1)));
        assert_eq!(
            failed.message,
            "AssertionError [ERR_ASSERTION]: Expected values to be strictly equal:"
        );
        // `✖ failing tests:` is the runner's heading, not a test.
        assert_eq!(summary(&r), "1 passed, 1 failed, 1 skipped");
        assert_eq!(
            outcome_of(&r, None, "subtracts numbers"),
            Some(Outcome::Failed)
        );
    }

    /// Go's and pytest's lines are from the tools' documentation: neither is on the
    /// development machine.
    #[test]
    fn reads_go_and_pytest_output() {
        let go = "=== RUN   TestAdds\n\
            --- PASS: TestAdds (0.00s)\n\
            === RUN   TestSubtracts\n\
            \x20   math_test.go:12: got 2, want 1\n\
            \x20   math_test.go:14: and more\n\
            --- FAIL: TestSubtracts (0.00s)\n\
            === RUN   TestSlow\n\
            \x20   math_test.go:20: skipping in short mode\n\
            --- SKIP: TestSlow (0.00s)\n\
            FAIL\n";
        let r = results(Kind::Go, go);
        assert_eq!(summary(&r), "1 passed, 1 failed, 1 skipped");
        assert_eq!(r[1].at, Some(("math_test.go".to_owned(), 12, 1)));
        assert_eq!(r[1].message, "got 2, want 1");
        assert_eq!(r[2].at, None);

        let py = "tests/test_api.py::test_top PASSED                     [ 33%]\n\
            tests/test_api.py::TestApi::test_adds FAILED            [ 66%]\n\
            tests/test_api.py::test_last SKIPPED (slow)             [100%]\n\
            \n\
            =================================== FAILURES ===================================\n\
            ______________________________ TestApi.test_adds _______________________________\n\
            \n\
            self = <test_api.TestApi object at 0x1>\n\
            \n\
            \x20   def test_adds(self):\n\
            >       assert 1 + 1 == 3\n\
            E       assert (1 + 1) == 3\n\
            \n\
            tests/test_api.py:9: AssertionError\n";
        let r = results(Kind::Pytest, py);
        assert_eq!(summary(&r), "1 passed, 1 failed, 1 skipped");
        let failed = r.iter().find(|r| r.name == "TestApi::test_adds").unwrap();
        assert_eq!(failed.at, Some(("tests/test_api.py".to_owned(), 9, 1)));
        assert_eq!(failed.message, "assert (1 + 1) == 3");
        assert_eq!(
            outcome_of(&r, None, "TestApi::test_adds"),
            Some(Outcome::Failed)
        );
    }

    /// The whole path with the real tools: the task from [`task`], run by the tasks runner
    /// in a real terminal 80 columns wide, and its output read by [`results`]. One test's
    /// name is long enough to wrap its lines.
    #[test]
    #[ignore = "runs cargo and node from PATH, and builds a small crate"]
    fn runs_real_cargo_and_node_tests() {
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("atomacode-realtests-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |rel: &str, text: &str| {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            p
        };
        write(
            "Cargo.toml",
            "[package]\nname = \"sample\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n",
        );
        let lib = write(
            "src/lib.rs",
            "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn adds() {\n        assert_eq!(add(1, 1), 2);\n    }\n\n    #[test]\n    fn a_test_with_a_name_so_long_that_its_lines_wrap_in_a_narrow_terminal() {\n        assert_eq!(add(1, 1), 3, \"one and one\");\n    }\n\n    #[test]\n    #[ignore = \"slow\"]\n    fn slow_one() {}\n}\n",
        );
        write(
            "tests/api.rs",
            "#[test]\nfn the_api_adds() {\n    assert_eq!(sample::add(2, 2), 4);\n}\n",
        );
        let js = write(
            "math.test.js",
            "const test = require('node:test');\nconst assert = require('node:assert');\n\ntest('adds numbers', () => {\n  assert.strictEqual(1 + 1, 2);\n});\n\ntest('subtracts numbers', () => {\n  assert.strictEqual(3 - 1, 1);\n});\n\ntest.skip('is skipped', () => {});\n",
        );

        let ctx = egui::Context::default();
        let mut terms = crate::terminal::Terminals::default();
        terms.poll(&ctx);
        // Runs `scope` to its end; returns the tool and the last output read.
        let mut run = |scope: Scope<'_>| -> (Kind, String) {
            let (kind, task) = task(&dir, scope).expect("a task");
            let name = task.name.clone();
            let mut runner = crate::tasks::Runner::default();
            runner.start(&name, vec![task], dir.clone());
            let mut output = String::new();
            let until = Instant::now() + Duration::from_secs(300);
            loop {
                terms.poll(&ctx);
                runner.tick(&mut terms, &mut |task, text, _| {
                    if task == name && !text.is_empty() {
                        output = text.to_owned();
                    }
                });
                if !runner.running(&name) {
                    return (kind, output);
                }
                assert!(Instant::now() < until, "the run didn't end:\n{output}");
                std::thread::sleep(Duration::from_millis(30));
            }
        };

        let (kind, output) = run(Scope::All);
        assert_eq!(kind, Kind::Cargo);
        let r = results(kind, &output);
        println!("--- cargo, all\n{output}\n{r:#?}");
        // `--no-fail-fast`: the `tests/api.rs` target ran after the library's failure.
        assert_eq!(summary(&r), "2 passed, 1 failed, 1 skipped", "{output}");
        let long = "a_test_with_a_name_so_long_that_its_lines_wrap_in_a_narrow_terminal";
        assert_eq!(outcome_of(&r, None, long), Some(Outcome::Failed));
        let failed = r.iter().find(|r| r.name.ends_with(long)).unwrap();
        let (file, line, _) = failed.at.clone().expect("the place of the failure");
        assert_eq!((file.replace('\\', "/").as_str(), line), ("src/lib.rs", 16));
        assert!(failed.message.contains("one and one"), "{}", failed.message);
        // The tests of the file get their marks from that run.
        let text = std::fs::read_to_string(&lib).unwrap();
        let marks: Vec<(String, Option<Outcome>)> = find(&lib, &text)
            .into_iter()
            .map(|t| (t.name.clone(), outcome_of(&r, None, &t.name)))
            .collect();
        assert_eq!(marks[0], ("adds".to_owned(), Some(Outcome::Passed)));
        assert_eq!(marks[2], ("slow_one".to_owned(), Some(Outcome::Skipped)));

        // One test by name, in its target.
        let (kind, output) = run(Scope::One(&dir.join("tests/api.rs"), "the_api_adds"));
        let r = results(kind, &output);
        assert_eq!(summary(&r), "1 passed", "{output}");

        // node's own runner on one file, and on one test of it.
        let (kind, output) = run(Scope::File(&js));
        assert_eq!(kind, Kind::Node);
        let r = results(kind, &output);
        println!("--- node, file\n{output}\n{r:#?}");
        assert_eq!(summary(&r), "1 passed, 1 failed, 1 skipped", "{output}");
        let failed = r.iter().find(|r| r.name == "subtracts numbers").unwrap();
        assert_eq!(failed.at.as_ref().map(|a| a.1), Some(8), "{failed:?}");
        let (kind, output) = run(Scope::One(&js, "adds numbers"));
        let r = results(kind, &output);
        assert_eq!(outcome_of(&r, None, "adds numbers"), Some(Outcome::Passed));
        assert_ne!(
            outcome_of(&r, None, "subtracts numbers"),
            Some(Outcome::Failed),
            "only the named test ran: {output}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
