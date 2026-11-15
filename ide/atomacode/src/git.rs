//! Git through the CLI (ADR 0014): the user's own `git`, 2.25 or later, run on one worker
//! thread per folder through `proc.rs`. The UI only reads results.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// The folder isn't trusted, so no git runs in it (ADR 0007, amended 2026-11-15).
    Untrusted,
    Ready,
}

/// Whether git may run at all: the open folder is trusted (ADR 0007, amended 2026-11-15).
/// A repository's own `.git/config` names programs git runs by itself (`core.fsmonitor`,
/// hooks, filters, `diff.external`, `core.sshCommand`), so in an untrusted folder AtomaCode
/// runs no git command. One folder is open per process, so one switch; the app sets it with
/// the trust list. Tests start with it on.
static ALLOWED: AtomicBool = AtomicBool::new(cfg!(test));

/// What a refused git command says.
pub const OFF: &str = "Git is off until you trust this folder";

/// Turns git on or off for the whole process ([`ALLOWED`]).
pub fn set_allowed(trusted: bool) {
    ALLOWED.store(trusted, Ordering::SeqCst);
}

#[cfg(test)]
thread_local! {
    /// A test's own "not trusted", so it doesn't turn git off for the tests beside it.
    static DENIED_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns git off (or on again) for the calling test's thread only.
#[cfg(test)]
pub(crate) fn deny_here(denied: bool) {
    DENIED_HERE.with(|d| d.set(denied));
}

fn allowed() -> bool {
    #[cfg(test)]
    if DENIED_HERE.with(std::cell::Cell::get) {
        return false;
    }
    ALLOWED.load(Ordering::SeqCst)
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
#[cfg(test)]
pub fn run(dir: &Path, args: &[&str], stdin: Option<&str>) -> Result<Vec<u8>, String> {
    run_with("git", dir, args, stdin)
}

/// [`run`] with another program in git's place (tests: a git that isn't there).
fn run_with(
    program: &str,
    dir: &Path,
    args: &[&str],
    stdin: Option<&str>,
) -> Result<Vec<u8>, String> {
    run_env_with(
        program,
        dir,
        args,
        stdin.map(|s| s.as_bytes().to_vec()),
        &[],
    )
}

/// Runs `git args` in `dir` with raw `stdin` and extra environment variables (checkpoints,
/// ADR 0016: a temporary `GIT_INDEX_FILE` and AtomaCode's identity).
pub fn run_env(
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    run_env_with("git", dir, args, stdin, env)
}

fn run_env_with(
    program: &str,
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    // The one place every git command passes: status, checkpoints and worktrees alike.
    if !allowed() {
        return Err(OFF.to_owned());
    }
    let mut cmd = proc::command(program).map_err(|_| format!("{program} was not found on PATH"))?;
    cmd.args(["-c", "core.quotepath=off", "-c", "color.ui=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .envs(env.iter().copied())
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = Proc::spawn(cmd).map_err(|e| format!("Couldn't run git: {e}"))?;
    if let (Some(bytes), Some(mut w)) = (stdin, p.child().stdin.take()) {
        std::thread::spawn(move || {
            let _ = w.write_all(&bytes);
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
    /// A patch for the index (`git apply --cached --unidiff-zero`), and what it does.
    Apply(String, &'static str),
    /// The local branches.
    Branches,
    Switch {
        name: String,
        create: bool,
    },
    Remote(Remote),
    /// `blame --porcelain` of one 1-based line.
    Blame {
        path: String,
        line: usize,
    },
    /// HEAD's text of a path, for `Diff against HEAD`.
    Head(String),
}

/// A command that talks to a remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Fetch,
    Pull,
    Push,
}

enum Done {
    /// The state, and when ready the repository's top and the folder's place in it.
    State(GitState, Option<(PathBuf, String)>),
    Status(Result<Status, String>),
    /// An action's outcome: (what, result).
    Did(String, Result<String, String>),
    Index(String, Option<String>),
    Branches(Vec<String>),
    Blame(Result<String, String>),
    Head(String, Option<String>),
    /// A remote command failed for want of credentials: the command line to run in a
    /// terminal instead.
    Auth(String),
}

/// What a poll hands to the app.
pub enum GitEvent {
    /// A status-bar message; `true` for an error.
    Status(String, bool),
    /// Output for the `Git` channel (hooks, errors).
    Log(String),
    /// `git ...` needs credentials: offer to run this command line in a terminal.
    AuthFailed(String),
    /// HEAD's text of a repository path (`None`: not in HEAD), for `Diff against HEAD`.
    Head(String, Option<String>),
}

/// Whether git's error means it wanted credentials it couldn't prompt for.
fn needs_auth(err: &str) -> bool {
    let e = err.to_ascii_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "host key verification failed",
    ]
    .iter()
    .any(|s| e.contains(s))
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
    /// The local branches, as last asked for.
    pub branches: Vec<String>,
    /// What [`Git::set_trusted`] starts the worker again with.
    ctx: Option<egui::Context>,
    program: &'static str,
}

impl Git {
    /// Starts the folder's worker: it checks git's version and the repository first. In a
    /// folder that isn't `trusted` nothing starts and nothing runs ([`GitState::Untrusted`]).
    pub fn open(folder: &Path, ctx: Option<egui::Context>, trusted: bool) -> Git {
        Git::open_with(folder, ctx, "git", trusted)
    }

    /// The folder was trusted, or stopped being: git starts, or stops, without reopening it.
    pub fn set_trusted(&mut self, trusted: bool) {
        if trusted != (self.state == GitState::Untrusted) {
            return;
        }
        let generation = self.generation + 1;
        *self = Git::open_with(&self.folder, self.ctx.clone(), self.program, trusted);
        // The gutter keys on the generation: a restart must not reuse an old one.
        self.generation = generation;
    }

    /// [`Git::open`] with another program in git's place (tests).
    fn open_with(
        folder: &Path,
        ctx: Option<egui::Context>,
        program: &'static str,
        trusted: bool,
    ) -> Git {
        let (tx, jobs) = channel::<Job>();
        let (done_tx, rx) = channel::<Done>();
        let folder_given = folder.to_path_buf();
        let folder = folder.to_path_buf();
        let worker_ctx = ctx.clone();
        let mut git = Git {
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
            branches: Vec::new(),
            ctx,
            program,
        };
        if !trusted {
            // No worker: the jobs channel's receiver is dropped, so a job sent is dropped too.
            git.state = GitState::Untrusted;
            return git;
        }
        let ctx = worker_ctx;
        std::thread::spawn(move || {
            let send = |d: Done| {
                let _ = done_tx.send(d);
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            };
            let run = |dir: &Path, args: &[&str], stdin: Option<&str>| {
                run_with(program, dir, args, stdin)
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
                    Job::Apply(patch, what) => (
                        what,
                        run(
                            &root,
                            &["apply", "--cached", "--unidiff-zero", "-"],
                            Some(&patch),
                        ),
                    ),
                    Job::Branches => {
                        let out = run(&root, &["branch", "--format=%(refname:short)"], None)
                            .map(|o| String::from_utf8_lossy(&o).into_owned())
                            .unwrap_or_default();
                        send(Done::Branches(out.lines().map(str::to_owned).collect()));
                        continue;
                    }
                    Job::Switch { name, create } => {
                        let args: Vec<&str> = if create {
                            vec!["switch", "-c", &name]
                        } else {
                            vec!["switch", &name]
                        };
                        ("Switched branch", run(&root, &args, None))
                    }
                    Job::Remote(kind) => {
                        let args: Vec<String> = match kind {
                            Remote::Fetch => vec!["fetch".into(), "--prune".into()],
                            Remote::Pull => vec!["pull".into(), "--ff-only".into()],
                            Remote::Push => {
                                // A branch with no upstream gets one on its first push.
                                let has_upstream =
                                    run(&root, &["rev-parse", "--abbrev-ref", "@{upstream}"], None)
                                        .is_ok();
                                if has_upstream {
                                    vec!["push".into()]
                                } else {
                                    vec!["push".into(), "-u".into(), "origin".into(), "HEAD".into()]
                                }
                            }
                        };
                        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                        let r = run(&root, &refs, None);
                        if let Err(e) = &r
                            && needs_auth(e)
                        {
                            send(Done::Auth(format!("git {}", args.join(" "))));
                        }
                        let what = match kind {
                            Remote::Fetch => "Fetched",
                            Remote::Pull => "Pulled",
                            Remote::Push => "Pushed",
                        };
                        (what, r)
                    }
                    Job::Blame { path, line } => {
                        let l = format!("{line},{line}");
                        let r = run(
                            &root,
                            &["blame", "--porcelain", "-L", &l, "--", &path],
                            None,
                        )
                        .map(|o| parse_blame(&String::from_utf8_lossy(&o)));
                        send(Done::Blame(r));
                        continue;
                    }
                    Job::Head(path) => {
                        let text = run(&root, &["show", &format!("HEAD:{path}")], None)
                            .ok()
                            .map(|t| String::from_utf8_lossy(&t).into_owned());
                        send(Done::Head(path, text));
                        continue;
                    }
                };
                let result = result.map(|o| String::from_utf8_lossy(&o).into_owned());
                send(Done::Did(what.to_owned(), result));
                send(Done::Status(status(&root)));
            }
        });
        git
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

    /// Applies a patch to the index (staging a hunk), as `what` (`Staged hunk`).
    pub fn apply(&mut self, patch: String, what: &'static str) {
        self.busy += 1;
        let _ = self.tx.send(Job::Apply(patch, what));
    }

    /// Asks for the local branches again ([`Git::branches`]).
    pub fn list_branches(&self) {
        let _ = self.tx.send(Job::Branches);
    }

    pub fn switch(&mut self, name: String, create: bool) {
        self.busy += 1;
        let _ = self.tx.send(Job::Switch { name, create });
    }

    /// Fetch, pull or push, in the background with no prompt (ADR 0014 decision 8).
    pub fn remote(&mut self, kind: Remote) {
        self.busy += 1;
        let _ = self.tx.send(Job::Remote(kind));
    }

    /// The commit that last changed 1-based line `line` of `abs` (shown in the status bar).
    pub fn blame(&self, abs: &Path, line: usize) {
        if let Some(path) = self.rel(abs) {
            let _ = self.tx.send(Job::Blame { path, line });
        }
    }

    /// HEAD's text of `abs`, for `Diff against HEAD` (comes back as [`GitEvent::Head`]).
    pub fn head(&self, abs: &Path) {
        if let Some(path) = self.rel(abs) {
            let _ = self.tx.send(Job::Head(path));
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
                Done::Branches(b) => self.branches = b,
                Done::Blame(Ok(line)) => out.push(GitEvent::Status(line, false)),
                Done::Blame(Err(e)) => out.push(GitEvent::Status(format!("git blame: {e}"), true)),
                Done::Head(path, text) => out.push(GitEvent::Head(path, text)),
                Done::Auth(cmd) => out.push(GitEvent::AuthFailed(cmd)),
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

/// `blame --porcelain` of one line as `{hash} {author}, {date}: {summary}`; a line not
/// committed yet as `Not committed yet`.
pub fn parse_blame(out: &str) -> String {
    let mut lines = out.lines();
    let hash = lines
        .next()
        .and_then(|l| l.split_whitespace().next())
        .unwrap_or_default();
    if hash.chars().all(|c| c == '0') {
        return "Not committed yet".to_owned();
    }
    let (mut author, mut time, mut summary) = ("", 0i64, "");
    for l in lines {
        if let Some(a) = l.strip_prefix("author ") {
            author = a;
        } else if let Some(t) = l.strip_prefix("author-time ") {
            time = t.trim().parse().unwrap_or(0);
        } else if let Some(s) = l.strip_prefix("summary ") {
            summary = s;
        }
    }
    let (y, m, d) = ymd(time);
    format!(
        "{} {author}, {y:04}-{m:02}-{d:02}: {summary}",
        &hash[..hash.len().min(8)]
    )
}

/// A Unix time's UTC calendar date (Howard Hinnant's days-from-civil, inverted).
fn ymd(secs: i64) -> (i64, u32, u32) {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// The hunk of `text` against `index` that line `line` (0-based) is in, or sits just below
/// (a deletion), line breaks compared as LF.
pub fn hunk_at(index: &str, text: &str, line: usize) -> Option<crate::diff::Hunk> {
    let lf = |s: &str| s.replace("\r\n", "\n");
    crate::diff::hunks(&lf(index), &lf(text))
        .into_iter()
        .find(|h| h.after.contains(&line) || (h.after.is_empty() && h.after.start == line))
}

/// Lines split after each `\n`, kept.
fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// A zero-context patch that turns hunk `h` of `index` into `text`'s lines, for
/// `git apply --cached --unidiff-zero` (staging one hunk, ADR 0014 decision 5). New lines take
/// the index's line endings (LF when it has no CR), as `git add` would store them.
pub fn hunk_patch(path: &str, index: &str, text: &str, h: &crate::diff::Hunk) -> String {
    let old = lines(index);
    let new = lines(text);
    let lf_index = !index.contains('\r');
    let start = |r: &Range<usize>| if r.is_empty() { r.start } else { r.start + 1 };
    let mut p = format!(
        "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -{},{} +{},{} @@\n",
        start(&h.before),
        h.before.len(),
        start(&h.after),
        h.after.len()
    );
    let mut push = |sign: char, l: &str| {
        let l = if sign == '+' && lf_index {
            l.strip_suffix("\r\n")
                .map_or_else(|| l.to_owned(), |s| format!("{s}\n"))
        } else {
            l.to_owned()
        };
        p.push(sign);
        p.push_str(&l);
        if !l.ends_with('\n') {
            p.push_str("\n\\ No newline at end of file\n");
        }
    };
    for l in &old[h.before.clone()] {
        push('-', l);
    }
    for l in &new[h.after.clone()] {
        push('+', l);
    }
    p
}

/// Discarding hunk `h`: the char range of `text` to replace and the index's lines that go
/// there, in `text`'s line endings (`newline`).
pub fn discard(
    index: &str,
    text: &str,
    h: &crate::diff::Hunk,
    newline: &str,
) -> (Range<usize>, String) {
    let new = lines(text);
    let chars = |ls: &[&str]| ls.iter().map(|l| l.chars().count()).sum::<usize>();
    let start = chars(&new[..h.after.start]);
    let end = start + chars(&new[h.after.clone()]);
    let old: String = lines(index)[h.before.clone()].concat();
    let old = old.replace("\r\n", "\n");
    let old = if newline == "\r\n" {
        old.replace('\n', "\r\n")
    } else {
        old
    };
    (start..end, old)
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

    /// An untrusted folder runs no git (ADR 0007, amended 2026-11-15). Its `.git/config`
    /// names an fsmonitor program that writes a marker file, as a hostile repository would:
    /// git runs it on `status`. The marker stays absent until the folder is trusted, then
    /// appears, which also proves the program is a real one git would run.
    #[test]
    fn an_untrusted_folder_runs_no_git_until_trusted() {
        let dir = std::env::temp_dir().join(format!("atomacode-git-trust-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| run(&dir, args, None).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "AtomaCode Test"]);
        g(&["config", "user.email", "test@example.invalid"]);
        std::fs::write(dir.join("a.luau"), "local a = 1\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "base"]);
        let marker = dir.join(".git").join("fsmonitor-ran");
        let sh_path = marker.to_string_lossy().replace('\\', "/");
        g(&[
            "config",
            "core.fsmonitor",
            &format!("echo ran >> '{sh_path}'"),
        ]);
        let _ = std::fs::remove_file(&marker);

        // The entry point every git command passes refuses, and so do checkpoints.
        DENIED_HERE.with(|d| d.set(true));
        assert_eq!(run(&dir, &["status"], None), Err(OFF.to_owned()));
        assert!(crate::checkpoint::Checkpoints::open(&dir, "t").is_none());
        let wt = crate::worktree::create(&dir, &dir.join("wts"), "t");
        assert!(wt.is_err_and(|e| e.contains(OFF)));
        DENIED_HERE.with(|d| d.set(false));

        // The folder's worker doesn't start: asking for anything runs nothing.
        let mut git = Git::open(&dir, None, false);
        assert_eq!(git.state, GitState::Untrusted);
        git.touch();
        assert_eq!(git.index_text(&dir.join("a.luau")), None);
        git.blame(&dir.join("a.luau"), 1);
        std::thread::sleep(Duration::from_millis(300));
        assert!(git.poll().is_empty());
        assert_eq!(git.state, GitState::Untrusted);
        assert!(!marker.exists(), "git ran in an untrusted folder");

        // Trusted: git starts without reopening, and runs the folder's fsmonitor.
        let before = git.generation;
        git.set_trusted(true);
        let until = Instant::now() + Duration::from_secs(30);
        while !(git.ready() && git.generation > before + 1 && marker.exists()) {
            git.poll();
            assert!(Instant::now() < until, "{:?} {:?}", git.state, git.status);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(git.status.branch, "main");
        // Trust taken back: off again.
        git.set_trusted(false);
        assert_eq!(git.state, GitState::Untrusted);
        assert!(!git.ready() && git.status.branch.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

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

    #[test]
    fn blame_dates_and_auth_errors() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(ymd(1_700_000_000), (2023, 11, 14));
        assert_eq!(ymd(951_782_400), (2000, 2, 29));
        let out = "1234567890abcdef1234567890abcdef12345678 1 1 1\nauthor Ada\nauthor-time 1700000000\nsummary Fix the thing\n\tline\n";
        assert_eq!(parse_blame(out), "12345678 Ada, 2023-11-14: Fix the thing");
        assert_eq!(
            parse_blame(
                "0000000000000000000000000000000000000000 1 1 1\nauthor Not Committed Yet\n"
            ),
            "Not committed yet"
        );
        assert!(needs_auth(
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled"
        ));
        assert!(needs_auth("git@github.com: Permission denied (publickey)."));
        assert!(!needs_auth("fatal: not a git repository"));
    }

    /// Hunks, branches, blame and HEAD through the real git, and a git that isn't there.
    #[test]
    fn hunks_branches_blame_and_missing_git() {
        let dir = std::env::temp_dir().join(format!("atomacode-git2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| run(&dir, args, None).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "user.name", "AtomaCode Test"]);
        g(&["config", "user.email", "test@example.invalid"]);
        g(&["config", "core.autocrlf", "false"]);
        let base = "a\nb\nc\nd\ne\nf\ng\n";
        std::fs::write(dir.join("f.txt"), base).unwrap();
        g(&["add", "f.txt"]);
        g(&["commit", "-q", "-m", "base"]);
        // Two separate hunks; stage only the first.
        let text = "a\nB\nc\nd\ne\nF\ng\n";
        std::fs::write(dir.join("f.txt"), text).unwrap();
        let h = hunk_at(base, text, 1).unwrap();
        let patch = hunk_patch("f.txt", base, text, &h);
        run(
            &dir,
            &["apply", "--cached", "--unidiff-zero", "-"],
            Some(&patch),
        )
        .unwrap();
        let cached = String::from_utf8(g(&["diff", "--cached", "-U0"])).unwrap();
        assert!(cached.contains("+B") && !cached.contains("+F"), "{cached}");
        // Discarding the second gives back the index's line.
        let h2 = hunk_at(base, text, 5).unwrap();
        let (range, old) = discard(base, text, &h2, "\n");
        let mut fixed: Vec<char> = text.chars().collect();
        fixed.splice(range, old.chars());
        assert_eq!(
            fixed.into_iter().collect::<String>(),
            "a\nB\nc\nd\ne\nf\ng\n"
        );
        // A pure insertion and a pure deletion as patches.
        for after in ["a\nb\nNEW\nc\nd\ne\nf\ng\n", "a\nb\nc\ne\nf\ng\n"] {
            g(&["reset", "-q"]);
            let h = hunk_at(base, after, 2)
                .or_else(|| hunk_at(base, after, 3))
                .unwrap();
            let patch = hunk_patch("f.txt", base, after, &h);
            run(
                &dir,
                &["apply", "--cached", "--unidiff-zero", "-"],
                Some(&patch),
            )
            .unwrap_or_else(|e| panic!("{e}\n{patch}"));
            let staged = String::from_utf8(g(&["show", ":f.txt"])).unwrap();
            assert_eq!(staged, after);
        }
        g(&["reset", "-q", "--hard"]);
        // Branches, blame and HEAD through the worker.
        let mut git = Git::open(&dir, None, true);
        let until = Instant::now() + Duration::from_secs(30);
        let pump = |git: &mut Git| {
            let mut events = Vec::new();
            for e in git.poll() {
                if let GitEvent::Status(m, true) = &e {
                    panic!("{m}");
                }
                events.push(e);
            }
            std::thread::sleep(Duration::from_millis(20));
            events
        };
        while !(git.ready() && git.status.branch == "main") {
            pump(&mut git);
            assert!(Instant::now() < until);
        }
        git.switch("feature/x".into(), true);
        while git.busy > 0 || git.status.branch != "feature/x" {
            pump(&mut git);
            assert!(Instant::now() < until, "{:?}", git.status);
        }
        git.list_branches();
        while git.branches.len() < 2 {
            pump(&mut git);
            assert!(Instant::now() < until);
        }
        assert_eq!(git.branches, ["feature/x", "main"]);
        let f = dir.join("f.txt");
        git.blame(&f, 2);
        git.head(&f);
        let (mut blame, mut head) = (None, None);
        while blame.is_none() || head.is_none() {
            for e in pump(&mut git) {
                match e {
                    GitEvent::Status(s, false) => blame = Some(s),
                    GitEvent::Head(p, t) => head = Some((p, t)),
                    _ => {}
                }
            }
            assert!(Instant::now() < until);
        }
        let blame = blame.unwrap();
        assert!(
            blame.contains("AtomaCode Test") && blame.ends_with(": base"),
            "{blame}"
        );
        assert_eq!(head, Some(("f.txt".to_owned(), Some(base.to_owned()))));
        drop(git);
        // No git on PATH: the features stay off.
        let mut none = Git::open_with(&dir, None, "atomacode-no-such-git", true);
        while none.state == GitState::Checking {
            pump(&mut none);
            assert!(Instant::now() < until);
        }
        assert_eq!(none.state, GitState::Missing);
        let _ = std::fs::remove_dir_all(&dir);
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
        let mut git = Git::open(&dir, None, true);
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
