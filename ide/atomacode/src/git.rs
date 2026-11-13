//! Git through the CLI (ADR 0014): the user's own `git`, 2.25 or later, run on one worker
//! thread per folder through `proc.rs`. The UI only reads results.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::proc::{self, Proc};

/// The oldest git AtomaCode uses (`git switch` and `git restore` came in 2.23).
pub const MIN: (u32, u32) = (2, 25);
/// How long after a change on disk the status is asked for again.
const SETTLE: Duration = Duration::from_millis(300);

/// Whether git features are on for the folder, and why not.
#[derive(Clone, Debug, PartialEq)]
pub enum GitState {
    Checking,
    /// `git` isn't on `PATH`.
    Missing,
    /// Older than [`MIN`]: the version found.
    TooOld(String),
    /// The folder isn't in a git repository.
    NotRepo,
    Ready,
}

/// One changed path (`git status --porcelain=v1`): its index (`x`) and worktree (`y`)
/// letters, and for a rename or copy, where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// Relative to the repository's top, `/`-separated.
    pub path: String,
    pub x: char,
    pub y: char,
    pub from: Option<String>,
}

impl Change {
    pub fn untracked(&self) -> bool {
        self.x == '?'
    }
    pub fn conflicted(&self) -> bool {
        matches!(
            (self.x, self.y),
            ('D', 'D')
                | ('A', 'U')
                | ('U', 'D')
                | ('U', 'A')
                | ('D', 'U')
                | ('A', 'A')
                | ('U', 'U')
        )
    }
    /// Has changes in the index.
    pub fn staged(&self) -> bool {
        !self.conflicted() && !matches!(self.x, ' ' | '?' | '!')
    }
    /// Has changes in the worktree not staged (untracked counts).
    pub fn unstaged(&self) -> bool {
        !self.conflicted() && (self.untracked() || self.y != ' ')
    }
    /// The letter the Files tree shows: the worktree's, else the index's; `U` untracked.
    pub fn letter(&self) -> char {
        if self.conflicted() {
            '!'
        } else if self.untracked() {
            'U'
        } else if self.y != ' ' {
            self.y
        } else {
            self.x
        }
    }
}

/// `git status --porcelain=v1 -z --branch`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The branch, or `HEAD (detached)`.
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changes: Vec<Change>,
}

/// `git version 2.56.0.windows.4` as (2, 56).
pub fn parse_version(s: &str) -> Option<(u32, u32)> {
    let v = s.trim().strip_prefix("git version ")?;
    let mut parts = v.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts
        .next()?
        .trim_end_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()?;
    Some((major, minor))
}

/// Parses `git status --porcelain=v1 -z --branch` output: NUL-separated records, `XY path`,
/// with a rename's or copy's old path as the next record.
pub fn parse_status(out: &[u8]) -> Status {
    let text = String::from_utf8_lossy(out);
    let mut records = text.split('\0').filter(|r| !r.is_empty());
    let mut s = Status::default();
    while let Some(r) = records.next() {
        if let Some(head) = r.strip_prefix("## ") {
            parse_branch(head, &mut s);
            continue;
        }
        let mut chars = r.chars();
        let (Some(x), Some(y)) = (chars.next(), chars.next()) else {
            continue;
        };
        let path = r.get(3..).unwrap_or_default().to_owned();
        let from = matches!(x, 'R' | 'C')
            .then(|| records.next().map(str::to_owned))
            .flatten();
        s.changes.push(Change { path, x, y, from });
    }
    s
}

/// `main...origin/main [ahead 1, behind 2]`, `No commits yet on main`, `HEAD (no branch)`.
fn parse_branch(head: &str, s: &mut Status) {
    let (names, counts) = match head.split_once(" [") {
        Some((n, c)) => (n, c.trim_end_matches(']')),
        None => (head, ""),
    };
    let names = names
        .strip_prefix("No commits yet on ")
        .or_else(|| names.strip_prefix("Initial commit on "))
        .unwrap_or(names);
    match names.split_once("...") {
        Some((b, u)) => {
            s.branch = b.to_owned();
            s.upstream = Some(u.to_owned());
        }
        None if names.starts_with("HEAD (no branch)") => s.branch = "HEAD (detached)".to_owned(),
        None => s.branch = names.to_owned(),
    }
    for part in counts.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            s.ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            s.behind = n.parse().unwrap_or(0);
        }
    }
}

/// Runs `git args` in `dir` with `stdin` given (ADR 0014 decision 2). The output, or the
/// first lines git wrote to stderr.
pub fn run(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<Vec<u8>, String> {
    let mut cmd = proc::command("git").map_err(|_| "git was not found on PATH".to_owned())?;
    cmd.args(["-c", "core.quotepath=off", "-c", "color.ui=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = Proc::spawn(cmd).map_err(|e| format!("Couldn't run git: {e}"))?;
    if let (Some(text), Some(mut w)) = (stdin, p.child().stdin.take()) {
        let text = text.to_owned();
        std::thread::spawn(move || {
            let _ = w.write_all(text.as_bytes());
        });
    }
    let mut err_pipe = p.child().stderr.take();
    let err = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(e) = &mut err_pipe {
            let _ = e.read_to_end(&mut v);
        }
        v
    });
    let mut out = Vec::new();
    if let Some(o) = &mut p.child().stdout {
        let _ = o.read_to_end(&mut out);
    }
    let status = p.child().wait().map_err(|e| e.to_string())?;
    let err = err.join().unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        let text = String::from_utf8_lossy(&err);
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(3)
            .collect();
        Err(if lines.is_empty() {
            format!("git {} failed", args.first().unwrap_or(&""))
        } else {
            lines.join(" ")
        })
    }
}

enum Job {
    Status,
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Commit {
        message: String,
        amend: bool,
    },
    /// The index's text of a path (`git show :path`).
    Show(String),
}

enum Done {
    /// The state, and when ready the repository's top and the folder's place in it.
    State(GitState, Option<(PathBuf, String)>),
    Status(Result<Status, String>),
    /// An action's outcome: (what, result).
    Did(String, Result<String, String>),
    Index(String, Option<String>),
}

/// What a poll hands to the app.
pub enum GitEvent {
    /// A status-bar message; `true` for an error.
    Status(String, bool),
    /// Output for the `Git` channel (hooks, errors).
    Log(String),
}

/// One folder's git (ADR 0014).
pub struct Git {
    tx: Sender<Job>,
    rx: Receiver<Done>,
    pub state: GitState,
    /// The repository's top folder.
    pub root: Option<PathBuf>,
    /// The folder AtomaCode opened, and its path inside the repository (`sub/`, or empty).
    folder: PathBuf,
    prefix: String,
    pub status: Status,
    /// Changed paths by repository path, for the Files tree.
    by_path: HashMap<String, usize>,
    /// The index's text by repo path; `None` when it has none (untracked, added).
    index: HashMap<String, Option<String>>,
    asked: HashSet<String>,
    /// When to ask for the status again after changes on disk.
    due: Option<Instant>,
    /// Actions still running.
    pub busy: usize,
    /// Counts status refreshes: the index (and so the gutter) may have changed with each.
    pub generation: u64,
}

impl Git {
    /// Starts the folder's worker: it checks git's version and the repository first.
    pub fn open(folder: &Path, ctx: Option<egui::Context>) -> Git {
        let (tx, jobs) = channel::<Job>();
        let (done_tx, rx) = channel::<Done>();
        let folder_given = folder.to_path_buf();
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            let send = |d: Done| {
                let _ = done_tx.send(d);
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            };
            let version = match run(&folder, &["--version"], None) {
                Ok(v) => String::from_utf8_lossy(&v).into_owned(),
                Err(_) => {
                    send(Done::State(GitState::Missing, None));
                    return;
                }
            };
            if parse_version(&version).is_none_or(|v| v < MIN) {
                let v = version.trim().trim_start_matches("git version ").to_owned();
                send(Done::State(GitState::TooOld(v), None));
                return;
            }
            let (root, prefix) = match run(
                &folder,
                &["rev-parse", "--show-toplevel", "--show-prefix"],
                None,
            ) {
                Ok(r) => {
                    let text = String::from_utf8_lossy(&r).into_owned();
                    let mut lines = text.lines();
                    let root = PathBuf::from(lines.next().unwrap_or_default().trim());
                    (root, lines.next().unwrap_or_default().trim().to_owned())
                }
                Err(_) => {
                    send(Done::State(GitState::NotRepo, None));
                    return;
                }
            };
            send(Done::State(GitState::Ready, Some((root.clone(), prefix))));
            let status = |root: &Path| {
                run(
                    root,
                    &[
                        "status",
                        "--porcelain=v1",
                        "-z",
                        "--branch",
                        "--untracked-files=all",
                    ],
                    None,
                )
                .map(|o| parse_status(&o))
            };
            send(Done::Status(status(&root)));
            while let Ok(job) = jobs.recv() {
                let (what, result) = match job {
                    Job::Status => {
                        send(Done::Status(status(&root)));
                        continue;
                    }
                    Job::Show(path) => {
                        let text = run(&root, &["show", &format!(":{path}")], None)
                            .ok()
                            .map(|t| String::from_utf8_lossy(&t).into_owned());
                        send(Done::Index(path, text));
                        continue;
                    }
                    Job::Stage(paths) => {
                        let mut args = vec!["add", "--"];
                        args.extend(paths.iter().map(String::as_str));
                        ("Staged", run(&root, &args, None))
                    }
                    Job::Unstage(paths) => {
                        let mut args = vec!["restore", "--staged", "--"];
                        args.extend(paths.iter().map(String::as_str));
                        let r = run(&root, &args, None).or_else(|e| {
                            // No commit yet, so no HEAD to restore from: drop them from the
                            // index instead (the files stay).
                            if e.contains("HEAD") {
                                let mut args = vec!["rm", "--cached", "-q", "--"];
                                args.extend(paths.iter().map(String::as_str));
                                run(&root, &args, None)
                            } else {
                                Err(e)
                            }
                        });
                        ("Unstaged", r)
                    }
                    Job::Commit { message, amend } => {
                        let mut args = vec!["commit", "-F", "-"];
                        if amend {
                            args.push("--amend");
                        }
                        ("Committed", run(&root, &args, Some(&message)))
                    }
                };
                let result = result.map(|o| String::from_utf8_lossy(&o).into_owned());
                send(Done::Did(what.to_owned(), result));
                send(Done::Status(status(&root)));
            }
        });
        Git {
            tx,
            rx,
            state: GitState::Checking,
            root: None,
            folder: folder_given,
            prefix: String::new(),
            status: Status::default(),
            by_path: HashMap::new(),
            index: HashMap::new(),
            asked: HashSet::new(),
            due: None,
            busy: 0,
            generation: 0,
        }
    }

    pub fn ready(&self) -> bool {
        self.state == GitState::Ready
    }

    /// Something changed on disk, or the window came back: ask for the status soon.
    pub fn touch(&mut self) {
        if self.ready() {
            self.due = Some(Instant::now() + SETTLE);
        }
    }

    pub fn stage(&mut self, paths: Vec<String>) {
        self.busy += 1;
        let _ = self.tx.send(Job::Stage(paths));
    }

    pub fn unstage(&mut self, paths: Vec<String>) {
        self.busy += 1;
        let _ = self.tx.send(Job::Unstage(paths));
    }

    pub fn commit(&mut self, message: String, amend: bool) {
        self.busy += 1;
        let _ = self.tx.send(Job::Commit { message, amend });
    }

    /// The path relative to the repository's top, `/`-separated: the folder's place in the
    /// repository, then the path inside the folder (as the app spells it, so no file system
    /// call).
    pub fn rel(&self, abs: &Path) -> Option<String> {
        self.root.as_ref()?;
        let inside = abs.strip_prefix(&self.folder).ok()?;
        Some(format!(
            "{}{}",
            self.prefix,
            inside.to_string_lossy().replace('\\', "/")
        ))
    }

    /// The change at an absolute path inside the folder, if it has one.
    pub fn change_at(&self, abs: &Path) -> Option<&Change> {
        let rel = self.rel(abs)?;
        self.by_path
            .get(&rel)
            .and_then(|&i| self.status.changes.get(i))
    }

    /// The index's text of `abs` for the gutter: `Some(None)` when it has none (untracked,
    /// added); `None` until git has answered.
    pub fn index_text(&mut self, abs: &Path) -> Option<Option<&str>> {
        let rel = self.rel(abs)?;
        if let Some(t) = self.index.get(&rel) {
            return Some(t.as_deref());
        }
        if self.ready() && self.asked.insert(rel.clone()) {
            let _ = self.tx.send(Job::Show(rel));
        }
        None
    }

    /// Takes in the worker's results, and asks for the status when due.
    pub fn poll(&mut self) -> Vec<GitEvent> {
        let mut out = Vec::new();
        if self.due.is_some_and(|d| Instant::now() >= d) {
            self.due = None;
            let _ = self.tx.send(Job::Status);
        }
        while let Ok(d) = self.rx.try_recv() {
            match d {
                Done::State(s, at) => {
                    self.state = s;
                    if let Some((root, prefix)) = at {
                        self.root = Some(root);
                        self.prefix = prefix;
                    }
                }
                Done::Status(Ok(s)) => {
                    self.status = s;
                    self.by_path = self
                        .status
                        .changes
                        .iter()
                        .enumerate()
                        .map(|(i, c)| (c.path.clone(), i))
                        .collect();
                    // The index may have changed with it.
                    self.index.clear();
                    self.asked.clear();
                    self.generation += 1;
                }
                Done::Status(Err(e)) => out.push(GitEvent::Log(format!("git status: {e}"))),
                Done::Index(path, text) => {
                    self.index.insert(path, text);
                }
                Done::Did(what, result) => {
                    self.busy = self.busy.saturating_sub(1);
                    match result {
                        Ok(text) => {
                            if !text.trim().is_empty() {
                                out.push(GitEvent::Log(text.trim_end().to_owned()));
                            }
                            out.push(GitEvent::Status(what, false));
                        }
                        Err(e) => {
                            out.push(GitEvent::Log(e.clone()));
                            out.push(GitEvent::Status(format!("git: {e}"), true));
                        }
                    }
                }
            }
        }
        out
    }

    /// Whether a delayed status is pending (the app keeps a repaint scheduled).
    pub fn due_in(&self) -> Option<Duration> {
        self.due
            .map(|d| d.saturating_duration_since(Instant::now()))
    }
}

/// How a gutter line differs from the index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Added,
    Modified,
    /// Lines were removed just above this line.
    Deleted,
}

impl Mark {
    /// The gutter bar's colour: mint added, blue changed, red deleted.
    pub fn colour(self) -> egui::Color32 {
        match self {
            Mark::Added => crate::theme::ACCENT(),
            Mark::Modified => crate::theme::GLYPH_LOCAL(),
            Mark::Deleted => crate::theme::ERROR(),
        }
    }
}

/// The Files tree's colour for a status letter: amber changed, mint new, red deleted or in
/// conflict, blue renamed or copied.
pub fn letter_colour(letter: char) -> egui::Color32 {
    match letter {
        'M' | 'T' => crate::theme::WARN(),
        'A' | 'U' | '?' => crate::theme::ACCENT(),
        'D' | '!' => crate::theme::ERROR(),
        _ => crate::theme::LINK(),
    }
}

/// The gutter (ADR 0014 decision 4): `text`'s lines against the index's, line breaks
/// compared as LF so `core.autocrlf` changes nothing. Line ranges are 0-based.
pub fn gutter(index: &str, text: &str) -> Vec<(Range<usize>, Mark)> {
    let lf = |s: &str| s.replace("\r\n", "\n");
    crate::diff::hunks(&lf(index), &lf(text))
        .into_iter()
        .map(|h| {
            if h.before.is_empty() {
                (h.after, Mark::Added)
            } else if h.after.is_empty() {
                (h.after.start..h.after.start + 1, Mark::Deleted)
            } else {
                (h.after, Mark::Modified)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_porcelain() {
        assert_eq!(
            parse_version("git version 2.56.0.windows.4\n"),
            Some((2, 56))
        );
        assert_eq!(parse_version("git version 2.25.1"), Some((2, 25)));
        assert_eq!(
            parse_version("git version 2.39.5 (Apple Git-154)"),
            Some((2, 39))
        );
        assert!(parse_version("git version 2.20.1").is_some_and(|v| v < MIN));
        let out = b"## main...origin/main [ahead 2, behind 1]\0 M src/a.luau\0A  new file.luau\0R  b.luau\0old b.luau\0?? caf\xc3\xa9.txt\0UU both.luau\0";
        let s = parse_status(out);
        assert_eq!(s.branch, "main");
        assert_eq!(s.upstream.as_deref(), Some("origin/main"));
        assert_eq!((s.ahead, s.behind), (2, 1));
        let paths: Vec<&str> = s.changes.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "src/a.luau",
                "new file.luau",
                "b.luau",
                "café.txt",
                "both.luau"
            ]
        );
        assert_eq!(s.changes[2].from.as_deref(), Some("old b.luau"));
        let c = &s.changes;
        assert!(c[0].unstaged() && !c[0].staged() && c[0].letter() == 'M');
        assert!(c[1].staged() && !c[1].unstaged() && c[1].letter() == 'A');
        assert!(c[3].untracked() && c[3].unstaged() && c[3].letter() == 'U');
        assert!(c[4].conflicted() && !c[4].staged() && !c[4].unstaged());
        let s = parse_status(b"## No commits yet on trunk\0");
        assert_eq!((s.branch.as_str(), s.upstream), ("trunk", None));
        let s = parse_status(b"## HEAD (no branch)\0");
        assert_eq!(s.branch, "HEAD (detached)");
    }

    #[test]
    fn the_gutter_ignores_line_endings() {
        let index = "a\nb\nc\nd\n";
        assert_eq!(gutter(index, "a\r\nb\r\nc\r\nd\r\n"), vec![], "autocrlf");
        assert_eq!(
            gutter(index, "a\nB\nc\nd\nnew\n"),
            vec![(1..2, Mark::Modified), (4..5, Mark::Added)]
        );
        assert_eq!(gutter(index, "a\nd\n"), vec![(1..2, Mark::Deleted)]);
    }

    /// A temp repository through the real git (roadmap M9: temp-repo tests in CI on each
    /// OS): status, stage, unstage, commit and amend, and the index's text.
    #[test]
    fn a_temp_repo_round_trip() {
        let dir = std::env::temp_dir().join(format!("atomacode-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| run(&dir, args, None).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "AtomaCode Test"]);
        g(&["config", "user.email", "test@example.invalid"]);
        g(&["config", "core.autocrlf", "true"]);
        std::fs::write(dir.join("a.luau"), "local a = 1\r\n").unwrap();
        let mut git = Git::open(&dir, None);
        let wait = |git: &mut Git, done: &dyn Fn(&Git) -> bool| {
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                for e in git.poll() {
                    if let GitEvent::Status(m, true) = e {
                        panic!("{m}");
                    }
                }
                if done(git) {
                    return;
                }
                assert!(Instant::now() < until, "timed out: {:?}", git.status);
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&mut git, &|g| g.ready() && !g.status.changes.is_empty());
        assert_eq!(git.status.branch, "main");
        let a = dir.join("a.luau");
        assert!(git.change_at(&a).is_some_and(Change::untracked));
        git.stage(vec!["a.luau".into()]);
        wait(&mut git, &|g| {
            g.busy == 0 && g.change_at(&a).is_some_and(Change::staged)
        });
        git.unstage(vec!["a.luau".into()]);
        wait(&mut git, &|g| {
            g.busy == 0 && g.change_at(&a).is_some_and(Change::untracked)
        });
        git.stage(vec!["a.luau".into()]);
        git.commit("First\n".into(), false);
        wait(&mut git, &|g| g.busy == 0 && g.status.changes.is_empty());
        git.commit("First, amended\n".into(), true);
        wait(&mut git, &|g| g.busy == 0);
        let log = String::from_utf8(g(&["log", "--format=%s"])).unwrap();
        assert_eq!(log.trim(), "First, amended", "one commit, amended");
        // The index holds LF (autocrlf): the CRLF buffer has no gutter marks.
        let index = loop {
            git.poll();
            if let Some(t) = git.index_text(&a) {
                break t.map(str::to_owned);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(index.as_deref(), Some("local a = 1\n"));
        assert!(gutter(index.as_deref().unwrap(), "local a = 1\r\n").is_empty());
        drop(git);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
