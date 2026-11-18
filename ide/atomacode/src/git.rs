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
    /// A merge, rebase, cherry-pick or revert that stopped part-way (not in the porcelain:
    /// read from the files git keeps for it).
    pub progress: Option<Progress>,
    /// What git wrote to stderr while it went through (`warning: could not open directory
    /// ...`), one entry a line: files under a folder it couldn't read aren't in `changes`.
    pub warnings: Vec<String>,
    /// [`unreadable`] of `warnings`, worked out once with them (the view reads it each frame).
    pub unreadable: Vec<(String, usize)>,
}

/// A git command that stopped part-way, for conflicts or by request (ADR 0014, amended
/// 2026-11-16).
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// `other` (as `MERGE_MSG` names it) into the branch; `head` is `MERGE_HEAD`, and
    /// `message` is `MERGE_MSG` without its comment lines.
    Merging {
        other: String,
        head: String,
        message: String,
    },
    /// `branch` onto `onto` (a ref pointing at it, else its short hash), at step `n` of `m`.
    Rebasing {
        branch: String,
        onto: String,
        step: Option<(u32, u32)>,
    },
    /// The short hash of the commit being picked or reverted.
    CherryPicking(String),
    Reverting(String),
}

/// The git command a [`Progress`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

/// What can be done to a stopped [`Op`]: `git <op> --abort`, `--continue` or `--skip`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Abort,
    Continue,
    Skip,
}

impl Op {
    /// The git command, which is also the word the UI uses.
    pub fn command(self) -> &'static str {
        match self {
            Op::Merge => "merge",
            Op::Rebase => "rebase",
            Op::CherryPick => "cherry-pick",
            Op::Revert => "revert",
        }
    }
}

impl Progress {
    pub fn op(&self) -> Op {
        match self {
            Progress::Merging { .. } => Op::Merge,
            Progress::Rebasing { .. } => Op::Rebase,
            Progress::CherryPicking(_) => Op::CherryPick,
            Progress::Reverting(_) => Op::Revert,
        }
    }

    /// The banner's line: `Merging feature/x into main`, `Rebasing main onto origin/main
    /// (step 2 of 5)`, `Cherry-picking abc1234`, `Reverting abc1234`.
    pub fn title(&self, branch: &str) -> String {
        match self {
            Progress::Merging { other, .. } => format!("Merging {other} into {branch}"),
            Progress::Rebasing { branch, onto, step } => match step {
                Some((n, m)) => format!("Rebasing {branch} onto {onto} (step {n} of {m})"),
                None => format!("Rebasing {branch} onto {onto}"),
            },
            Progress::CherryPicking(c) => format!("Cherry-picking {c}"),
            Progress::Reverting(c) => format!("Reverting {c}"),
        }
    }
}

/// Runs git with these arguments in the repository's top folder.
type GitIn<'a> = dyn Fn(&[&str]) -> Result<Vec<u8>, String> + 'a;

/// Where git keeps the state of a stopped command (`git rev-parse --git-path`, so a linked
/// worktree's own are found).
struct GitPaths {
    merge_head: PathBuf,
    merge_msg: PathBuf,
    rebase_merge: PathBuf,
    rebase_apply: PathBuf,
    cherry_pick_head: PathBuf,
    revert_head: PathBuf,
}

impl GitPaths {
    /// Asks git once; its paths are relative to `root` or absolute.
    fn ask(root: &Path, run: &GitIn<'_>) -> Option<GitPaths> {
        let names = [
            "MERGE_HEAD",
            "MERGE_MSG",
            "rebase-merge",
            "rebase-apply",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
        ];
        let mut args = vec!["rev-parse"];
        for n in names {
            args.extend(["--git-path", n]);
        }
        let out = String::from_utf8_lossy(&run(&args).ok()?).into_owned();
        let mut p = out.lines().map(|l| root.join(l.trim()));
        Some(GitPaths {
            merge_head: p.next()?,
            merge_msg: p.next()?,
            rebase_merge: p.next()?,
            rebase_apply: p.next()?,
            cherry_pick_head: p.next()?,
            revert_head: p.next()?,
        })
    }

    /// The command that stopped, if any. `run` names a rebase's `onto`, and the remote a
    /// `git pull` merges from (one more git call, only while rebasing or merging a pull).
    fn progress(&self, run: &GitIn<'_>) -> Option<Progress> {
        let read = |p: &Path| std::fs::read_to_string(p).ok();
        let short = |s: &str| s.trim().chars().take(7).collect::<String>();
        for dir in [&self.rebase_merge, &self.rebase_apply] {
            // `rebase-apply` with `applying` in it is `git am`'s, not a rebase.
            if !dir.is_dir() || dir.join("applying").exists() {
                continue;
            }
            let file = |n: &str| read(&dir.join(n)).map(|s| s.trim().to_owned());
            let branch = file("head-name").unwrap_or_else(|| "HEAD".to_owned());
            let branch = branch
                .strip_prefix("refs/heads/")
                .unwrap_or(&branch)
                .to_owned();
            let sha = file("onto").unwrap_or_default();
            // `%(symref)` is set on a symbolic ref such as `refs/remotes/origin/HEAD`, whose
            // short name `origin` would sort before `origin/main`: those are left out.
            let named = run(&[
                "for-each-ref",
                "--points-at",
                &sha,
                "--format=%(refname:short)%00%(symref)",
                "refs/heads",
                "refs/remotes",
                "refs/tags",
            ])
            .ok()
            .and_then(|o| {
                let o = String::from_utf8_lossy(&o).into_owned();
                o.lines()
                    .filter_map(|l| l.strip_suffix('\0'))
                    .find(|n| !n.is_empty())
                    .map(str::to_owned)
            });
            let num = |a: &str, b: &str| Some((file(a)?.parse().ok()?, file(b)?.parse().ok()?));
            return Some(Progress::Rebasing {
                branch,
                onto: named.unwrap_or_else(|| short(&sha)),
                step: num("msgnum", "end").or_else(|| num("next", "last")),
            });
        }
        if let Some(head) = read(&self.merge_head) {
            let msg = read(&self.merge_msg).unwrap_or_default();
            let head = head.lines().next().unwrap_or_default().trim().to_owned();
            // shortcut: `#` is taken as the comment char; a repo with another
            // core.commentChar keeps its comment lines in the prefilled message.
            let message: Vec<&str> = msg.lines().filter(|l| !l.starts_with('#')).collect();
            let remote_of = |url: &str| {
                let out = run(&["config", "--get-regexp", r"^remote\..*\.url$"]).ok()?;
                let out = String::from_utf8_lossy(&out).into_owned();
                out.lines().find_map(|l| {
                    let (key, u) = l.split_once(' ')?;
                    let name = key.strip_prefix("remote.")?.strip_suffix(".url")?;
                    (bare_url(u) == bare_url(url)).then(|| name.to_owned())
                })
            };
            return Some(Progress::Merging {
                other: merge_name(&msg, &remote_of).unwrap_or_else(|| short(&head)),
                message: format!("{}\n", message.join("\n").trim()),
                head,
            });
        }
        if let Some(c) = read(&self.cherry_pick_head) {
            return Some(Progress::CherryPicking(short(&c)));
        }
        read(&self.revert_head).map(|c| Progress::Reverting(short(&c)))
    }
}

/// What a merge message's first line merges: `Merge branch 'x' into y` gives `x`, as do
/// `Merge remote-tracking branch 'x'`, `Merge tag 'x'` and `Merge commit 'x'`. A `git pull`
/// writes `Merge branch 'x' of <url>`: that gives `x of <remote>`, the remote named by
/// `remote_of(url)`, else the url's last part.
fn merge_name(msg: &str, remote_of: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let first = msg.lines().next()?;
    let (_, rest) = first.split_once('\'')?;
    let (name, rest) = rest.split_once('\'')?;
    if name.is_empty() {
        return None;
    }
    let Some(url) = rest.strip_prefix(" of ") else {
        return Some(name.to_owned());
    };
    let url = url.rsplit_once(" into ").map_or(url, |(u, _)| u).trim();
    let from = remote_of(url).unwrap_or_else(|| {
        let tail = bare_url(url).rsplit(['/', '\\', ':']).next();
        tail.filter(|t| !t.is_empty()).unwrap_or(url).to_owned()
    });
    Some(format!("{name} of {from}"))
}

/// A remote url as `git fetch` writes it in a merge message: no trailing `/` or `.git`.
fn bare_url(url: &str) -> &str {
    let u = url.trim().trim_end_matches(['/', '\\']);
    u.strip_suffix(".git").unwrap_or(u)
}

/// One complete conflict block in a file (`<<<<<<<`, optional diff3 `|||||||`, `=======`,
/// `>>>>>>>`): its markers' 0-based lines and the names after the outer two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub start: usize,
    pub base: Option<usize>,
    pub mid: usize,
    pub end: usize,
    /// The current side's name (`HEAD`), and the incoming side's (`feature/x`).
    pub current: String,
    pub incoming: String,
}

/// Which side of a [`Conflict`] to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    Current,
    Incoming,
    Both,
}

/// The name after a 7-char marker of `c` that starts `line` (line break taken off), or
/// `None` when it isn't one. A marker is the chars alone or followed by a space.
fn marker(line: &str, c: u8) -> Option<&str> {
    let b = line.as_bytes();
    if b.len() < 7 || b[..7].iter().any(|&x| x != c) {
        return None;
    }
    let rest = &line[7..];
    if rest.is_empty() {
        Some("")
    } else {
        rest.strip_prefix(' ').map(str::trim)
    }
}

/// The complete conflict blocks of `text`, in order. A block missing a marker is left out,
/// and a `<<<<<<<` inside one starts again from there.
// shortcut: the markers are git's default 7 chars; a `conflict-marker-size` attribute
// isn't read. Lone-CR line breaks aren't split. Upgrade if users ask.
pub fn conflict_blocks(text: &str) -> Vec<Conflict> {
    let mut out = Vec::new();
    let mut open: Option<Conflict> = None;
    for (i, l) in text.split('\n').enumerate() {
        let l = l.strip_suffix('\r').unwrap_or(l);
        if let Some(name) = marker(l, b'<') {
            open = Some(Conflict {
                start: i,
                base: None,
                mid: usize::MAX,
                end: usize::MAX,
                current: name.to_owned(),
                incoming: String::new(),
            });
            continue;
        }
        let Some(c) = &mut open else {
            continue;
        };
        if c.mid == usize::MAX {
            if c.base.is_none() && marker(l, b'|').is_some() {
                c.base = Some(i);
            } else if l == "=======" {
                c.mid = i;
            } else if marker(l, b'>').is_some() {
                open = None;
            }
        } else if let Some(name) = marker(l, b'>') {
            c.end = i;
            c.incoming = name.to_owned();
            out.extend(open.take());
        }
    }
    out
}

/// How many conflict blocks `text` still has, counting `<<<<<<<` and `>>>>>>>` lines (the
/// larger), so a block missing a marker counts too.
pub fn marker_count(text: &str) -> usize {
    let lines = || text.lines();
    let starts = lines().filter(|l| marker(l, b'<').is_some()).count();
    let ends = lines().filter(|l| marker(l, b'>').is_some()).count();
    starts.max(ends)
}

/// Resolving block `c` of `text` (`c` from [`conflict_blocks`] of the same text): the char
/// range of its lines, markers included, and the lines kept, with their own line breaks.
pub fn accept(text: &str, c: &Conflict, take: Take) -> (Range<usize>, String) {
    let ls = lines(text);
    let chars = |ls: &[&str]| ls.iter().map(|l| l.chars().count()).sum::<usize>();
    let start = chars(&ls[..c.start]);
    let end = start + chars(&ls[c.start..=c.end]);
    let current = ls[c.start + 1..c.base.unwrap_or(c.mid)].concat();
    let incoming = ls[c.mid + 1..c.end].concat();
    let mut kept = match take {
        Take::Current => current,
        Take::Incoming => incoming,
        Take::Both => current + &incoming,
    };
    // The block ended the file with no line break: so does what replaces it.
    if !ls[c.end].ends_with('\n') {
        let trimmed = kept
            .strip_suffix('\n')
            .map_or(kept.as_str(), |k| k.strip_suffix('\r').unwrap_or(k))
            .len();
        kept.truncate(trimmed);
    }
    (start..end, kept)
}

/// The code view's tinted bands for `blocks` (§4.31): the current side green, the incoming
/// side indigo, a diff3 base grey, each marker line stronger than its side.
pub fn conflict_bands(blocks: &[Conflict]) -> Vec<(Range<usize>, egui::Color32)> {
    let (cur, inc, base) = (
        crate::theme::GLYPH_LOCAL(),
        crate::theme::LINK(),
        crate::theme::TEXT_MUTED(),
    );
    let (soft, strong) = (0.12, 0.30);
    let mut out = Vec::new();
    for c in blocks {
        let split = c.base.unwrap_or(c.mid);
        out.push((c.start..c.start + 1, cur.gamma_multiply(strong)));
        out.push((c.start + 1..split, cur.gamma_multiply(soft)));
        if let Some(b) = c.base {
            out.push((b..b + 1, base.gamma_multiply(strong)));
            out.push((b + 1..c.mid, base.gamma_multiply(soft)));
        }
        out.push((c.mid..c.mid + 1, base.gamma_multiply(strong)));
        out.push((c.mid + 1..c.end, inc.gamma_multiply(soft)));
        out.push((c.end..c.end + 1, inc.gamma_multiply(strong)));
    }
    out.retain(|(r, _)| !r.is_empty());
    out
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

/// [`run_env`] with another program in git's place. A failure is the first three lines git
/// wrote to stderr, as checkpoints and worktrees have always had it.
fn run_env_with(
    program: &str,
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, String> {
    match exec(program, dir, args, stdin, env) {
        Ok(r) => Ok(r.out),
        Err(f) => {
            let lines: Vec<&str> = f
                .err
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
}

/// What a git command that went through wrote: its output, and its stderr (warnings, a
/// hook's output, a fetch's progress), which the Source control actions log.
#[derive(Debug)]
struct Ran {
    out: Vec<u8>,
    err: String,
}

impl Ran {
    /// Everything it wrote, for Output › Git.
    fn log(&self) -> String {
        join_log(&String::from_utf8_lossy(&self.out), &self.err)
    }
}

/// A git command that failed (ADR 0014 decision 2, amended 2026-11-16): all it wrote, and
/// the one line that says why.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    /// stdout, then stderr, whole.
    pub log: String,
    /// stderr alone.
    err: String,
    /// [`why`] of it.
    pub why: String,
}

impl Failure {
    /// A failure that isn't git's (refused, not found): its one message is everything.
    fn plain(msg: String) -> Failure {
        Failure {
            log: msg.clone(),
            err: msg.clone(),
            why: msg,
        }
    }
}

/// The status bar's text for a failed command: why, then where the rest is.
fn failed_text(why: &str) -> String {
    let why = why.trim();
    let stop = if why.ends_with(['.', '!', '?']) {
        ""
    } else {
        "."
    };
    format!("git: {why}{stop} See Output › Git.")
}

fn join_log(out: &str, err: &str) -> String {
    let (out, err) = (out.trim_end(), err.trim_end());
    match (out.is_empty(), err.is_empty()) {
        (_, true) => out.to_owned(),
        (true, false) => err.to_owned(),
        (false, false) => format!("{out}\n{err}"),
    }
}

/// The line of a failed git command's output that says why: the first `fatal:` or `error:`
/// line of stderr, else its last line that isn't a `hint:`, else stdout's last line.
pub fn why(out: &str, err: &str) -> Option<String> {
    let lines = |t: &str| -> Vec<String> {
        t.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let e = lines(err);
    e.iter()
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .or_else(|| e.iter().rev().find(|l| !l.starts_with("hint:")))
        .cloned()
        .or_else(|| lines(out).pop())
}

/// The one place every git command passes: status, checkpoints and worktrees alike. Its
/// output and stderr either way.
fn exec(
    program: &str,
    dir: &Path,
    args: &[&str],
    stdin: Option<Vec<u8>>,
    env: &[(&str, &str)],
) -> Result<Ran, Failure> {
    if !allowed() {
        return Err(Failure::plain(OFF.to_owned()));
    }
    let mut cmd = proc::command(program)
        .map_err(|_| Failure::plain(format!("{program} was not found on PATH")))?;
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
    let mut p = Proc::spawn(cmd).map_err(|e| Failure::plain(format!("Couldn't run git: {e}")))?;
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
    let status = p
        .child()
        .wait()
        .map_err(|e| Failure::plain(e.to_string()))?;
    let err = String::from_utf8_lossy(&err.join().unwrap_or_default()).into_owned();
    if status.success() {
        Ok(Ran { out, err })
    } else {
        let text = String::from_utf8_lossy(&out);
        let why = why(&text, &err)
            .unwrap_or_else(|| format!("git {} failed", args.first().unwrap_or(&"")));
        Err(Failure {
            log: join_log(&text, &err),
            err,
            why,
        })
    }
}

/// `paths` for `--pathspec-from-file=- --pathspec-file-nul`: each ends in a NUL.
fn nul_list(paths: &[String]) -> Vec<u8> {
    let mut v = Vec::with_capacity(paths.iter().map(|p| p.len() + 1).sum());
    for p in paths {
        v.extend_from_slice(p.as_bytes());
        v.push(0);
    }
    v
}

/// The folders a status couldn't read, from its warnings (`warning: could not open
/// directory 'x/': Filename too long`): how many for each reason, in the order first seen.
pub fn unreadable(warnings: &[String]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for w in warnings {
        let Some((_, rest)) = w.split_once("could not open directory '") else {
            continue;
        };
        let reason = rest.rsplit_once("': ").map_or("", |(_, r)| r.trim());
        match out.iter_mut().find(|(r, _)| r == reason) {
            Some((_, n)) => *n += 1,
            None => out.push((reason.to_owned(), 1)),
        }
    }
    out
}

/// Line-ending warnings shown one by one before the rest are counted.
const EOL_SHOWN: usize = 5;

/// What the Output log gets when a status's warnings change: only the lines `old` didn't
/// have, so a file that becomes modified doesn't repeat the rest. Line-ending warnings
/// (`in the working copy of 'a.txt', LF will be replaced by CRLF ...`, one for each
/// modified file under `core.autocrlf`) past the first few are counted, not listed.
fn new_warnings(old: &[String], new: &[String]) -> Option<String> {
    let mut seen: HashSet<&str> = old.iter().map(String::as_str).collect();
    let mut lines = Vec::new();
    let mut eol = 0;
    for w in new {
        if !seen.insert(w) {
            continue;
        }
        if w.contains(" will be replaced by ") {
            eol += 1;
            if eol > EOL_SHOWN {
                continue;
            }
        }
        lines.push(w.as_str());
    }
    if lines.is_empty() {
        return None;
    }
    let mut text = format!("git status:\n{}", lines.join("\n"));
    if eol > EOL_SHOWN {
        let more = eol - EOL_SHOWN;
        let s = if more == 1 { "" } else { "s" };
        text.push_str(&format!(
            "\n… and {more} more line-ending warning{s} like these"
        ));
    }
    Some(text)
}

/// Whether a reason [`unreadable`] gave is Windows' path length limit, which
/// `core.longpaths` lifts.
pub fn too_long(reason: &str) -> bool {
    reason.to_ascii_lowercase().contains("too long")
}

/// `git rev-list --left-right --count A...B`: (ahead, behind).
fn parse_counts(out: &str) -> Option<(u32, u32)> {
    let mut n = out.split_whitespace().map(str::parse::<u32>);
    Some((n.next()?.ok()?, n.next()?.ok()?))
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
    /// `git <op> --abort`, `--continue` or `--skip`, with no editor to wait for.
    Step(Op, Step),
    /// A conflicted path marked resolved: `git add`, or `git rm` to take its deletion.
    Resolve {
        path: String,
        delete: bool,
    },
    /// `git config core.longpaths true`, for this repository.
    LongPaths,
}

/// A command that talks to a remote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Fetch,
    /// Fast-forward only; a branch that diverged asks which of the two below.
    Pull,
    /// `git pull --no-rebase`: a merge commit joins the two.
    PullMerge,
    /// `git pull --rebase`: the branch's own commits go on top of the remote's.
    PullRebase,
    Push,
}

/// A branch and its upstream that both have commits the other hasn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diverged {
    pub branch: String,
    pub upstream: String,
    /// The branch's own commits, and the upstream's.
    pub ahead: u32,
    pub behind: u32,
}

enum Done {
    /// The state, and when ready the repository's top and the folder's place in it.
    State(GitState, Option<(PathBuf, String)>),
    /// The `origin` remote's address, as git has it.
    Remote(String),
    Status(Result<Status, Failure>),
    /// An action's outcome: (what, what it wrote, or why it failed).
    Did(String, Result<String, Failure>),
    /// A pull found the branch diverged: it did nothing but fetch.
    Diverged(Diverged),
    /// Text for Output › Git alone.
    Log(String),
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
    /// A pull can't fast-forward: ask Merge, Rebase or Cancel.
    Diverged(Diverged),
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
    /// The `origin` remote as a web address without its secrets (`presence::repo_url`),
    /// when it is one.
    pub remote: Option<String>,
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
            remote: None,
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
            let in_root = |args: &[&str]| run(&root, args, None);
            // shortcut: asked once, so a remote changed later shows at the folder's next
            // open, upgrade to asking with each status if that is missed.
            if let Ok(url) = in_root(&["config", "--get", "remote.origin.url"]) {
                send(Done::Remote(String::from_utf8_lossy(&url).into_owned()));
            }
            let paths = GitPaths::ask(&root, &in_root);
            // An action: its output and stderr, or the whole of why it failed.
            let act = |args: &[&str], stdin: Option<Vec<u8>>, env: &[(&str, &str)]| {
                exec(program, &root, args, stdin, env)
            };
            let status = |root: &Path| {
                exec(
                    program,
                    root,
                    &[
                        "status",
                        "--porcelain=v1",
                        "-z",
                        "--branch",
                        "--untracked-files=all",
                    ],
                    None,
                    &[],
                )
                .map(|r| {
                    let mut s = parse_status(&r.out);
                    s.progress = paths.as_ref().and_then(|p| p.progress(&in_root));
                    s.warnings = r
                        .err
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(str::to_owned)
                        .collect();
                    s.unreadable = unreadable(&s.warnings);
                    s
                })
            };
            // Paths go on stdin, NUL-separated, so any number fit (a command line on
            // Windows holds 32,767 chars), and literally, so `*` or `:` is a name.
            let with_paths = |args: &[&str], paths: &[String]| {
                let mut a = args.to_vec();
                a.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
                exec(
                    program,
                    &root,
                    &a,
                    Some(nul_list(paths)),
                    &[("GIT_LITERAL_PATHSPECS", "1")],
                )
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
                    Job::Stage(paths) => ("Staged", with_paths(&["add"], &paths)),
                    // `reset` takes a path list from 2.25 (`rm --cached` only from 2.26),
                    // and works with no commit yet: the paths leave the index, files stay.
                    Job::Unstage(paths) => ("Unstaged", with_paths(&["reset", "-q"], &paths)),
                    Job::Commit { message, amend } => {
                        let mut args = vec!["commit", "-F", "-"];
                        if amend {
                            args.push("--amend");
                        }
                        ("Committed", act(&args, Some(message.into_bytes()), &[]))
                    }
                    Job::Apply(patch, what) => (
                        what,
                        act(
                            &["apply", "--cached", "--unidiff-zero", "-"],
                            Some(patch.into_bytes()),
                            &[],
                        ),
                    ),
                    Job::LongPaths => (
                        "Long paths are on for this repository",
                        act(&["config", "core.longpaths", "true"], None, &[]),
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
                        ("Switched branch", act(&args, None, &[]))
                    }
                    Job::Remote(kind) => {
                        let upstream = run(
                            &root,
                            &[
                                "rev-parse",
                                "--abbrev-ref",
                                "--symbolic-full-name",
                                "@{upstream}",
                            ],
                            None,
                        )
                        .ok()
                        .map(|o| String::from_utf8_lossy(&o).trim().to_owned())
                        .filter(|u| !u.is_empty());
                        let args: Vec<&str> = match kind {
                            Remote::Fetch => vec!["fetch", "--prune"],
                            Remote::Pull => vec!["pull", "--ff-only"],
                            Remote::PullMerge => vec!["pull", "--no-rebase", "--ff"],
                            Remote::PullRebase => vec!["pull", "--rebase"],
                            // A branch with no upstream gets one on its first push.
                            Remote::Push if upstream.is_some() => vec!["push"],
                            Remote::Push => vec!["push", "-u", "origin", "HEAD"],
                        };
                        // No editor opens for a merge's message, and none is waited for.
                        let quiet = [("GIT_EDITOR", "true"), ("GIT_MERGE_AUTOEDIT", "no")];
                        let r = match (kind, &upstream) {
                            // Fetch first, then the counts say whether it can fast-forward
                            // (not git's words, which vary by version and language).
                            (Remote::Pull, Some(up)) => match act(&["fetch"], None, &[]) {
                                Err(e) => Err(e),
                                Ok(fetched) => {
                                    let counts = run(
                                        &root,
                                        &[
                                            "rev-list",
                                            "--left-right",
                                            "--count",
                                            "HEAD...@{upstream}",
                                        ],
                                        None,
                                    )
                                    .ok()
                                    .and_then(|o| parse_counts(&String::from_utf8_lossy(&o)));
                                    if let Some((ahead, behind)) = counts
                                        && ahead > 0
                                        && behind > 0
                                    {
                                        let branch =
                                            run(&root, &["branch", "--show-current"], None)
                                                .map(|o| {
                                                    String::from_utf8_lossy(&o).trim().to_owned()
                                                })
                                                .unwrap_or_default();
                                        let log = fetched.log();
                                        if !log.is_empty() {
                                            send(Done::Log(log));
                                        }
                                        send(Done::Diverged(Diverged {
                                            branch,
                                            upstream: up.clone(),
                                            ahead,
                                            behind,
                                        }));
                                        send(Done::Status(status(&root)));
                                        continue;
                                    }
                                    let f = fetched.log();
                                    act(&["merge", "--ff-only", "@{upstream}"], None, &quiet)
                                        .map(|m| Ran {
                                            out: join_log(&f, &m.log()).into_bytes(),
                                            err: String::new(),
                                        })
                                        .map_err(|mut e| {
                                            e.log = join_log(&f, &e.log);
                                            e
                                        })
                                }
                            },
                            _ => act(&args, None, &quiet),
                        };
                        if let Err(e) = &r
                            && needs_auth(&e.log)
                        {
                            send(Done::Auth(format!("git {}", args.join(" "))));
                        }
                        let what = match kind {
                            Remote::Fetch => "Fetched",
                            Remote::Pull => "Pulled",
                            Remote::PullMerge => "Pulled and merged",
                            Remote::PullRebase => "Pulled and rebased",
                            Remote::Push => "Pushed",
                        };
                        // A pull that stopped on conflicts says so: the banner takes over.
                        let r = r.map_err(|mut e| {
                            let stopped =
                                paths.as_ref().and_then(|p| p.progress(&in_root)).is_some();
                            if stopped && matches!(kind, Remote::PullMerge | Remote::PullRebase) {
                                e.why = "The pull stopped on conflicts: resolve them in \
                                         Source control"
                                    .to_owned();
                            }
                            e
                        });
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
                    Job::Step(op, step) => {
                        let flag = match step {
                            Step::Abort => "--abort",
                            Step::Continue => "--continue",
                            Step::Skip => "--skip",
                        };
                        // `true` as the editor: a continue keeps the message git has, and
                        // nothing waits for a window that will never open.
                        let r = act(&[op.command(), flag], None, &[("GIT_EDITOR", "true")]);
                        let what = match step {
                            Step::Abort => format!("Aborted the {}", op.command()),
                            Step::Continue => format!("Continued the {}", op.command()),
                            Step::Skip => "Skipped the commit".to_owned(),
                        };
                        send(Done::Did(what, r.map(|r| r.log())));
                        send(Done::Status(status(&root)));
                        continue;
                    }
                    Job::Resolve { path, delete } => {
                        let args: &[&str] = if delete {
                            &["rm", "-q", "--", &path]
                        } else {
                            &["add", "--", &path]
                        };
                        let what = if delete {
                            "Deleted, and marked resolved"
                        } else {
                            "Marked resolved"
                        };
                        (what, act(args, None, &[]))
                    }
                };
                send(Done::Did(what.to_owned(), result.map(|r| r.log())));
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

    /// Stages `paths`; none is nothing to do.
    pub fn stage(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        self.busy += 1;
        let _ = self.tx.send(Job::Stage(paths));
    }

    /// Unstages `paths`; none is nothing to do (`reset` with an empty path list would
    /// unstage everything).
    pub fn unstage(&mut self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        self.busy += 1;
        let _ = self.tx.send(Job::Unstage(paths));
    }

    pub fn commit(&mut self, message: String, amend: bool) {
        self.busy += 1;
        let _ = self.tx.send(Job::Commit { message, amend });
    }

    /// Aborts, continues or skips the stopped merge, rebase, cherry-pick or revert.
    pub fn step(&mut self, op: Op, step: Step) {
        self.busy += 1;
        let _ = self.tx.send(Job::Step(op, step));
    }

    /// Marks conflicted repository path `path` resolved: as it is on disk, or deleted.
    pub fn resolve(&mut self, path: String, delete: bool) {
        self.busy += 1;
        let _ = self.tx.send(Job::Resolve { path, delete });
    }

    /// Sets `core.longpaths` for this repository (Windows: paths past 260 chars), then asks
    /// for the status again.
    pub fn long_paths(&mut self) {
        self.busy += 1;
        let _ = self.tx.send(Job::LongPaths);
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
                Done::Remote(url) => self.remote = crate::presence::repo_url(&url),
                Done::Status(Ok(s)) => {
                    // Warnings are logged as they appear, not on every refresh.
                    if let Some(text) = new_warnings(&self.status.warnings, &s.warnings) {
                        out.push(GitEvent::Log(text));
                    }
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
                Done::Status(Err(e)) => out.push(GitEvent::Log(format!("git status:\n{}", e.log))),
                Done::Log(text) => out.push(GitEvent::Log(text)),
                Done::Diverged(d) => {
                    self.busy = self.busy.saturating_sub(1);
                    out.push(GitEvent::Diverged(d));
                }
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
                            if !e.log.trim().is_empty() {
                                out.push(GitEvent::Log(e.log.trim_end().to_owned()));
                            }
                            out.push(GitEvent::Status(failed_text(&e.why), true));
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
        let origin = "https://me:secret@example.invalid/o/r.git";
        g(&["remote", "add", "origin", origin]);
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
        // The remote, for the Discord card's button: without the name and the password.
        assert_eq!(git.remote.as_deref(), Some("https://example.invalid/o/r"));
        // Trust taken back: off again.
        git.set_trusted(false);
        assert_eq!(git.state, GitState::Untrusted);
        assert!(!git.ready() && git.status.branch.is_empty() && git.remote.is_none());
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
        let none = |_: &str| None;
        assert_eq!(
            merge_name("Merge branch 'feature/discount'\n\n# Conflicts:\n", &none),
            Some("feature/discount".to_owned())
        );
        assert_eq!(
            merge_name(
                "Merge remote-tracking branch 'origin/main' into main",
                &none
            ),
            Some("origin/main".to_owned())
        );
        assert_eq!(merge_name("Merge abc", &none), None);
        // A `git pull`'s merge: the remote's name when it is known, else the url's tail.
        let pull = "Merge branch 'main' of https://github.com/ada/shop into dev\n";
        let origin = |u: &str| (u == "https://github.com/ada/shop").then(|| "origin".to_owned());
        assert_eq!(merge_name(pull, &origin), Some("main of origin".into()));
        assert_eq!(merge_name(pull, &none), Some("main of shop".into()));
        assert_eq!(
            merge_name("Merge branch 'main' of git@host:ada/shop.git", &none),
            Some("main of shop".into())
        );
        assert_eq!(
            bare_url("https://github.com/ada/shop.git/"),
            "https://github.com/ada/shop"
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

    /// `text` with block `i` resolved by `take`.
    fn resolved(text: &str, i: usize, take: Take) -> String {
        let blocks = conflict_blocks(text);
        let (range, kept) = accept(text, &blocks[i], take);
        let mut chars: Vec<char> = text.chars().collect();
        chars.splice(range, kept.chars());
        chars.into_iter().collect()
    }

    #[test]
    fn conflict_blocks_two_way_diff3_crlf_and_malformed() {
        // Two-way, with a second block, and markers that only look like ones.
        let text = "a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> feature/x\nb\n\
                    <<<<<<<< not a marker\n<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> feature/x\n";
        let blocks = conflict_blocks(text);
        assert_eq!(blocks.len(), 2);
        let c = &blocks[0];
        assert_eq!((c.start, c.base, c.mid, c.end), (1, None, 3, 5));
        assert_eq!(
            (c.current.as_str(), c.incoming.as_str()),
            ("HEAD", "feature/x")
        );
        assert_eq!((blocks[1].start, blocks[1].end), (8, 12));
        assert_eq!(marker_count(text), 2);
        assert_eq!(
            resolved(text, 0, Take::Current),
            "a\nours\nb\n<<<<<<<< not a marker\n<<<<<<< HEAD\n1\n=======\n2\n>>>>>>> feature/x\n"
        );
        assert!(resolved(text, 0, Take::Incoming).starts_with("a\ntheirs\nb\n"));
        assert!(resolved(text, 1, Take::Both).ends_with("b\n<<<<<<<< not a marker\n1\n2\n"));
        // diff3: the base is neither side.
        let d3 = "<<<<<<< HEAD\nours\n||||||| base\nold\n=======\ntheirs\n>>>>>>> topic\n";
        let c = &conflict_blocks(d3)[0];
        assert_eq!((c.base, c.mid, c.end), (Some(2), 4, 6));
        assert_eq!(resolved(d3, 0, Take::Current), "ours\n");
        assert_eq!(resolved(d3, 0, Take::Both), "ours\ntheirs\n");
        let bands = conflict_bands(&conflict_blocks(d3));
        let lines: Vec<Range<usize>> = bands.iter().map(|(r, _)| r.clone()).collect();
        assert_eq!(lines, [0..1, 1..2, 2..3, 3..4, 4..5, 5..6, 6..7]);
        // CRLF stays CRLF, and a block at the end with no line break leaves none.
        let crlf = "x\r\n<<<<<<< HEAD\r\nours\r\n=======\r\ntheirs\r\n>>>>>>> b\r\ny\r\n";
        assert_eq!(
            resolved(crlf, 0, Take::Both),
            "x\r\nours\r\ntheirs\r\ny\r\n"
        );
        let eof = "x\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> b";
        assert_eq!(resolved(eof, 0, Take::Incoming), "x\ntheirs");
        // Only the last line break goes: a kept blank line stays, with LF or CRLF.
        let blank = "<<<<<<< HEAD\na\n\n=======\nb\n>>>>>>> b";
        assert_eq!(resolved(blank, 0, Take::Current), "a\n");
        let blank = "<<<<<<< HEAD\r\na\r\n\r\n=======\r\nb\r\n>>>>>>> b";
        assert_eq!(resolved(blank, 0, Take::Current), "a\r\n");
        // Non-ASCII before a block: char offsets, not bytes.
        let wide = "café ☕\n<<<<<<< HEAD\nä\n=======\nö\n>>>>>>> b\n";
        assert_eq!(resolved(wide, 0, Take::Incoming), "café ☕\nö\n");
        // Malformed: no `=======`, no end, an end before the middle. None are blocks, but
        // each still counts as one left.
        for bad in [
            "<<<<<<< HEAD\nours\n>>>>>>> b\n",
            "<<<<<<< HEAD\nours\n=======\ntheirs\n",
            "ours\n=======\ntheirs\n>>>>>>> b\n",
        ] {
            assert!(conflict_blocks(bad).is_empty(), "{bad}");
            assert_eq!(marker_count(bad), 1, "{bad}");
        }
        // A start inside an unfinished block starts again from there.
        let again = "<<<<<<< HEAD\nx\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> b\n";
        assert_eq!(conflict_blocks(again)[0].start, 2);
    }

    /// A temp repository with `main` and `feature/discount` changing one line of `cart.js`
    /// both ways, `main` checked out.
    fn conflict_repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("atomacode-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| run(&dir, args, None).unwrap();
        g(&["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "AtomaCode Test"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
            ("merge.conflictStyle", "merge"),
            ("commit.gpgSign", "false"),
        ] {
            g(&["config", k, v]);
        }
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 0;\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-q", "-m", "base"]);
        g(&["switch", "-q", "-c", "feature/discount"]);
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 10;\n").unwrap();
        g(&["commit", "-q", "-am", "ten off"]);
        g(&["switch", "-q", "main"]);
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 5;\n").unwrap();
        g(&["commit", "-q", "-am", "five off"]);
        dir
    }

    /// Polls `git` until `done`, failing after 30 s (so a git that waits for an editor fails
    /// the test rather than hanging it). An error status fails it too.
    fn wait_for(git: &mut Git, done: &dyn Fn(&Git) -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            for e in git.poll() {
                if let GitEvent::Status(m, true) = e {
                    panic!("{m}");
                }
            }
            if git.busy == 0 && done(git) {
                return;
            }
            assert!(Instant::now() < until, "timed out: {:?}", git.status);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A conflicting merge through the worker: the banner's names, accept incoming, mark
    /// resolved, and a commit with MERGE_MSG's message and two parents; then a second
    /// merge aborted, back where it was.
    #[test]
    fn a_conflicting_merge_is_resolved_or_aborted() {
        let dir = conflict_repo("merge");
        let g = |args: &[&str]| run(&dir, args, None);
        assert!(g(&["merge", "feature/discount"]).is_err(), "it conflicts");
        let mut git = Git::open(&dir, None, true);
        wait_for(&mut git, &|g| g.status.progress.is_some());
        let p = git.status.progress.clone().unwrap();
        assert_eq!(
            p.title(&git.status.branch),
            "Merging feature/discount into main"
        );
        let Progress::Merging { message, .. } = &p else {
            panic!("{p:?}")
        };
        assert_eq!(message, "Merge branch 'feature/discount'\n");
        let cart = dir.join("cart.js");
        assert!(git.change_at(&cart).is_some_and(Change::conflicted));
        let text = std::fs::read_to_string(&cart).unwrap();
        let c = &conflict_blocks(&text)[0];
        assert_eq!(
            (c.current.as_str(), c.incoming.as_str()),
            ("HEAD", "feature/discount")
        );
        let (range, kept) = accept(&text, c, Take::Incoming);
        let mut chars: Vec<char> = text.chars().collect();
        chars.splice(range, kept.chars());
        std::fs::write(&cart, chars.into_iter().collect::<String>()).unwrap();
        git.resolve("cart.js".into(), false);
        wait_for(&mut git, &|g| {
            g.status.changes.iter().all(|c| !c.conflicted())
        });
        git.commit(message.clone(), false);
        wait_for(&mut git, &|g| g.status.progress.is_none());
        let parents =
            String::from_utf8(g(&["rev-list", "--parents", "-n", "1", "HEAD"]).unwrap()).unwrap();
        assert_eq!(parents.split_whitespace().count(), 3, "{parents}");
        let subject = String::from_utf8(g(&["log", "-1", "--format=%s"]).unwrap()).unwrap();
        assert_eq!(subject.trim(), "Merge branch 'feature/discount'");
        assert_eq!(
            std::fs::read_to_string(&cart).unwrap(),
            "let total = 0;\nlet discount = 10;\n"
        );
        // Another conflicting merge, aborted: HEAD and the file are as before.
        g(&["reset", "-q", "--hard", "HEAD~1"]).unwrap();
        let head = g(&["rev-parse", "HEAD"]).unwrap();
        assert!(g(&["merge", "feature/discount"]).is_err());
        git.touch();
        wait_for(&mut git, &|g| g.status.progress.is_some());
        git.step(Op::Merge, Step::Abort);
        wait_for(&mut git, &|g| g.status.progress.is_none());
        assert_eq!(g(&["rev-parse", "HEAD"]).unwrap(), head);
        assert!(git.status.changes.is_empty(), "{:?}", git.status);
        drop(git);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A conflicting rebase and cherry-pick through the worker: each shows its banner, and
    /// after the file is resolved, Continue finishes with no editor waited for.
    #[test]
    fn a_rebase_and_a_cherry_pick_continue_after_a_conflict() {
        let dir = conflict_repo("rebase");
        let g = |args: &[&str]| run(&dir, args, None);
        let ours = "let total = 0;\nlet discount = 5;\n";
        g(&["switch", "-q", "feature/discount"]).unwrap();
        assert!(g(&["rebase", "main"]).is_err(), "it conflicts");
        let mut git = Git::open(&dir, None, true);
        wait_for(&mut git, &|g| g.status.progress.is_some());
        assert_eq!(
            git.status
                .progress
                .as_ref()
                .unwrap()
                .title(&git.status.branch),
            "Rebasing feature/discount onto main (step 1 of 1)"
        );
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 15;\n").unwrap();
        git.resolve("cart.js".into(), false);
        wait_for(&mut git, &|g| {
            g.status.changes.iter().all(|c| !c.conflicted())
        });
        git.step(Op::Rebase, Step::Continue);
        wait_for(&mut git, &|g| g.status.progress.is_none());
        assert_eq!(git.status.branch, "feature/discount");
        let log = String::from_utf8(g(&["log", "--format=%s"]).unwrap()).unwrap();
        assert_eq!(
            log.lines().collect::<Vec<_>>(),
            ["ten off", "five off", "base"]
        );
        // A cherry-pick of main's commit onto a branch that changed the line too.
        g(&["switch", "-q", "-c", "other", "HEAD~1"]).unwrap();
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 1;\n").unwrap();
        g(&["commit", "-q", "-am", "one off"]).unwrap();
        let pick = String::from_utf8(g(&["rev-parse", "--short=7", "main"]).unwrap()).unwrap();
        assert!(g(&["cherry-pick", "main"]).is_err(), "it conflicts");
        git.touch();
        wait_for(&mut git, &|g| g.status.progress.is_some());
        assert_eq!(
            git.status.progress,
            Some(Progress::CherryPicking(pick.trim().to_owned()))
        );
        std::fs::write(dir.join("cart.js"), ours).unwrap();
        git.resolve("cart.js".into(), false);
        wait_for(&mut git, &|g| {
            g.status.changes.iter().all(|c| !c.conflicted())
        });
        git.step(Op::CherryPick, Step::Continue);
        wait_for(&mut git, &|g| g.status.progress.is_none());
        let subject = String::from_utf8(g(&["log", "-1", "--format=%s"]).unwrap()).unwrap();
        assert_eq!(subject.trim(), "five off");
        drop(git);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A conflicting `git pull` in a clone, which has the symbolic `origin/HEAD`: the rebase
    /// banner names `origin/main`, and the merge one says where the branch came from.
    #[test]
    fn a_conflicting_pull_names_the_remote_branch() {
        let origin = conflict_repo("pull-origin");
        let dir = origin.with_file_name(format!("atomacode-pull-clone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let parent = dir.parent().unwrap();
        let (o, d) = (origin.to_str().unwrap(), dir.to_str().unwrap());
        run(parent, &["clone", "-q", o, d], None).unwrap();
        let g = |args: &[&str]| run(&dir, args, None);
        for (k, v) in [
            ("user.name", "AtomaCode Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgSign", "false"),
        ] {
            g(&["config", k, v]).unwrap();
        }
        std::fs::write(
            origin.join("cart.js"),
            "let total = 0;\nlet discount = 7;\n",
        )
        .unwrap();
        run(&origin, &["commit", "-q", "-am", "seven off"], None).unwrap();
        std::fs::write(dir.join("cart.js"), "let total = 0;\nlet discount = 9;\n").unwrap();
        g(&["commit", "-q", "-am", "nine off"]).unwrap();
        assert!(g(&["pull", "-q", "--rebase"]).is_err(), "it conflicts");
        let mut git = Git::open(&dir, None, true);
        wait_for(&mut git, &|g| g.status.progress.is_some());
        let title = |git: &Git| {
            git.status
                .progress
                .as_ref()
                .unwrap()
                .title(&git.status.branch)
        };
        assert_eq!(title(&git), "Rebasing main onto origin/main (step 1 of 1)");
        g(&["rebase", "--abort"]).unwrap();
        assert!(
            g(&["pull", "-q", "--no-rebase", "--no-ff"]).is_err(),
            "it conflicts"
        );
        git.touch();
        wait_for(&mut git, &|g| {
            matches!(g.status.progress, Some(Progress::Merging { .. }))
        });
        assert_eq!(title(&git), "Merging main of origin into main");
        drop(git);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&origin);
    }

    /// The line a failed command's status shows (ADR 0014 decision 2, amended 2026-11-16),
    /// first on the stderr of junior-1's diverged `pull --ff-only`, where the fatal line is
    /// the 11th of 12 and came after the first three kept before.
    #[test]
    fn the_error_line_is_the_one_that_says_why() {
        let pull = "From C:/Users/x/remote\n   d3672f9..e24d8e6  main       -> origin/main\n\
                    hint: Diverging branches can't be fast-forwarded, you need to either:\n\
                    hint:\nhint: \tgit merge --no-ff\nhint:\nhint: or:\nhint:\n\
                    hint: \tgit rebase\nhint:\n\
                    hint: Disable this message with \"git config advice.diverging false\"\n\
                    fatal: Not possible to fast-forward, aborting.\n";
        assert_eq!(
            why("", pull).as_deref(),
            Some("fatal: Not possible to fast-forward, aborting.")
        );
        assert_eq!(
            failed_text(&why("", pull).unwrap()),
            "git: fatal: Not possible to fast-forward, aborting. See Output › Git."
        );
        // The first of several; `error:` counts as much as `fatal:`.
        let push = "To https://example.invalid/shop.git\n ! [rejected]        main -> main (fetch first)\n\
                    error: failed to push some refs to 'https://example.invalid/shop.git'\n\
                    hint: Updates were rejected because the remote contains work\n";
        assert_eq!(
            why("", push).as_deref(),
            Some("error: failed to push some refs to 'https://example.invalid/shop.git'")
        );
        // A hook's own words: its last line that isn't a hint.
        let hook = "Running checks...\ntrailing whitespace in a.rs\nhint: fix it\n";
        assert_eq!(
            why("", hook).as_deref(),
            Some("trailing whitespace in a.rs")
        );
        assert_eq!(failed_text("no stop"), "git: no stop. See Output › Git.");
        // Only stdout said anything (a merge's conflict summary).
        let out = "Auto-merging a.rs\nCONFLICT (content): Merge conflict in a.rs\n\
                   Automatic merge failed; fix conflicts and then commit the result.\n";
        assert_eq!(
            why(out, "\n").as_deref(),
            Some("Automatic merge failed; fix conflicts and then commit the result.")
        );
        assert_eq!(why("", ""), None);
        // Checkpoints and worktrees keep the first three stderr lines.
        let dir = std::env::temp_dir().join(format!("atomacode-git-why-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let e = run_env(&dir, &["rev-parse", "--no-such-option-at-all"], None, &[]);
        assert!(e.is_err());
        let f = exec("git", &dir, &["no-such-command-at-all"], None, &[]).unwrap_err();
        assert!(f.why.contains("no-such-command-at-all"), "{f:?}");
        assert!(f.log.contains(&f.why));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Status warnings: folders git couldn't read are counted by reason, and the Output log
    /// gets them once for each change of the set, not on every refresh.
    #[test]
    fn status_warnings_are_counted_and_logged_once() {
        let deep =
            "warning: could not open directory 'app/src/main/java/de/firma/x/': Filename too long";
        let warnings = vec![
            deep.to_owned(),
            "warning: could not open directory 'b/c/': Filename too long".to_owned(),
            "warning: could not open directory 'd/': Permission denied".to_owned(),
            "warning: something else".to_owned(),
        ];
        assert_eq!(
            unreadable(&warnings),
            [
                ("Filename too long".to_owned(), 2),
                ("Permission denied".to_owned(), 1)
            ]
        );
        assert!(too_long("Filename too long") && !too_long("Permission denied"));
        let mut git = Git::open(Path::new("repo"), None, false);
        let (tx, rx) = channel();
        git.rx = rx;
        let logs = |git: &mut Git, warnings: &[&str]| {
            let status = Status {
                branch: "main".into(),
                warnings: warnings.iter().map(|w| (*w).to_owned()).collect(),
                ..Status::default()
            };
            tx.send(Done::Status(Ok(status))).unwrap();
            git.poll()
                .into_iter()
                .filter_map(|e| match e {
                    GitEvent::Log(t) => Some(t),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(logs(&mut git, &[deep]), [format!("git status:\n{deep}")]);
        assert!(logs(&mut git, &[deep]).is_empty(), "the same set again");
        assert!(logs(&mut git, &[]).is_empty(), "gone: nothing to say");
        assert_eq!(logs(&mut git, &[deep]).len(), 1, "back again");
        // The set grows by one line: only that line is logged.
        assert_eq!(
            logs(&mut git, &[deep, "warning: x"]),
            ["git status:\nwarning: x"]
        );
        assert!(
            logs(&mut git, &[deep]).is_empty(),
            "a line went: nothing new"
        );
        // Line-ending warnings, one a modified file: the first few, then a count.
        let eol = |f: usize| {
            format!(
                "warning: in the working copy of 'f{f}.txt', LF will be replaced by CRLF the next time Git touches it"
            )
        };
        let many: Vec<String> = (0..300).map(eol).collect();
        let mut set: Vec<&str> = vec![deep];
        set.extend(many.iter().map(String::as_str));
        let first = logs(&mut git, &set);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].lines().count(), 1 + EOL_SHOWN + 1, "{}", first[0]);
        assert!(first[0].starts_with(&format!("git status:\n{}", eol(0))));
        assert!(first[0].ends_with("… and 295 more line-ending warnings like these"));
        let one_more = eol(300);
        set.push(&one_more);
        assert_eq!(
            logs(&mut git, &set),
            [format!("git status:\n{one_more}")],
            "one more modified file: one line"
        );
    }

    /// Stage and Unstage of ~700 untracked paths of 50 chars in one action each, a command
    /// line longer than Windows' 32,767 chars, in a repository with no commit yet and in
    /// one with commits. Names with spaces, non-ASCII, a leading `-` and glob characters
    /// are taken as they are.
    #[test]
    fn stage_and_unstage_any_number_of_paths() {
        for committed in [false, true] {
            let dir = std::env::temp_dir().join(format!(
                "atomacode-git-many-{committed}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("d")).unwrap();
            let g = |args: &[&str]| run(&dir, args, None).unwrap();
            g(&["init", "-q", "-b", "main"]);
            g(&["config", "user.name", "AtomaCode Test"]);
            g(&["config", "user.email", "test@example.invalid"]);
            g(&["config", "commit.gpgSign", "false"]);
            if committed {
                std::fs::write(dir.join("base.txt"), "base\n").unwrap();
                g(&["add", "base.txt"]);
                g(&["commit", "-q", "-m", "base"]);
                std::fs::write(dir.join("base.txt"), "changed\n").unwrap();
            }
            let mut names: Vec<String> = (0..700)
                .map(|i| format!("d/{i:04}-{}", "x".repeat(43)))
                .collect();
            // `d/[a]1.txt` as a pattern would match `d/a1.txt` too.
            names.extend(
                [
                    "d/with space.txt",
                    "d/café ☕.txt",
                    "-leading.txt",
                    "d/[a]1.txt",
                    "d/a1.txt",
                ]
                .map(String::from),
            );
            for n in &names {
                std::fs::write(dir.join(n), "x\n").unwrap();
            }
            if committed {
                names.push("base.txt".into());
            }
            let line: usize = names.iter().map(|n| n.len() + 1).sum();
            assert!(line > 32_767, "{line} chars");
            let mut git = Git::open(&dir, None, true);
            wait_for(&mut git, &|g| g.status.changes.len() == names.len());
            git.stage(names.clone());
            wait_for(&mut git, &|g| {
                g.status.changes.len() == names.len()
                    && g.status.changes.iter().all(|c| c.staged() && !c.unstaged())
            });
            git.unstage(names.clone());
            wait_for(&mut git, &|g| {
                g.status.changes.len() == names.len()
                    && g.status.changes.iter().all(|c| !c.staged() && c.unstaged())
            });
            // `d/[a]1.txt` is a name, not a pattern matching `d/a1.txt` as well.
            git.stage(vec!["d/[a]1.txt".into()]);
            wait_for(&mut git, &|g| g.status.changes.iter().any(|c| c.staged()));
            let staged: Vec<&str> = git
                .status
                .changes
                .iter()
                .filter(|c| c.staged())
                .map(|c| c.path.as_str())
                .collect();
            assert_eq!(staged, ["d/[a]1.txt"]);
            // No paths is nothing to do: `reset` with an empty list would unstage everything.
            let busy = git.busy;
            git.unstage(Vec::new());
            git.stage(Vec::new());
            assert_eq!(git.busy, busy, "no job was sent");
            drop(git);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Two clones of a bare repository that diverged: Pull fetches and asks (it doesn't
    /// read git's words), and Rebase and Merge each end with the remote's commits in HEAD.
    /// A rebase that conflicts says so and leaves the banner to it.
    #[test]
    fn a_diverged_pull_asks_and_then_merges_or_rebases() {
        let base = std::env::temp_dir().join(format!("atomacode-diverge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let bare = base.join("remote.git");
        let (a, b) = (base.join("a"), base.join("b"));
        let s = |p: &Path| p.to_str().unwrap().to_owned();
        run(
            &base,
            &["init", "-q", "--bare", "-b", "main", &s(&bare)],
            None,
        )
        .unwrap();
        let setup = |dir: &Path| {
            // autocrlf set at clone time, so the checkout isn't changed files already.
            let args = [
                "clone",
                "-q",
                "-c",
                "core.autocrlf=false",
                &s(&bare),
                &s(dir),
            ];
            run(&base, &args, None).unwrap();
            for (k, v) in [
                ("user.name", "AtomaCode Test"),
                ("user.email", "test@example.invalid"),
                ("commit.gpgSign", "false"),
                ("core.autocrlf", "false"),
            ] {
                run(dir, &["config", k, v], None).unwrap();
            }
        };
        let commit = |dir: &Path, file: &str, text: &str| {
            std::fs::write(dir.join(file), text).unwrap();
            run(dir, &["add", file], None).unwrap();
            run(dir, &["commit", "-q", "-m", file], None).unwrap();
        };
        setup(&a);
        commit(&a, "base.txt", "base\n");
        run(&a, &["push", "-q", "origin", "main"], None).unwrap();
        setup(&b);
        for i in 0..3 {
            commit(&a, &format!("theirs{i}.txt"), "x\n");
        }
        run(&a, &["push", "-q"], None).unwrap();
        for i in 0..2 {
            commit(&b, &format!("mine{i}.txt"), "y\n");
        }
        let head = |dir: &Path| run(dir, &["rev-parse", "HEAD"], None).unwrap();
        let start = head(&b);
        let theirs = String::from_utf8(head(&a)).unwrap().trim().to_owned();
        let in_head =
            |dir: &Path| run(dir, &["merge-base", "--is-ancestor", &theirs, "HEAD"], None).is_ok();
        // The plain ff-only pull fails, as the worker's fetch-then-count avoids.
        assert!(run(&b, &["pull", "--ff-only"], None).is_err());
        let mut git = Git::open(&b, None, true);
        let until = Instant::now() + Duration::from_secs(60);
        let pump = |git: &mut Git, done: &dyn Fn(&Git, &[GitEvent]) -> bool| {
            let mut seen = Vec::new();
            loop {
                seen.extend(git.poll());
                if git.busy == 0 && done(git, &seen) {
                    return seen;
                }
                assert!(Instant::now() < until, "timed out: {:?}", git.status);
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        pump(&mut git, &|g, _| g.ready() && !g.status.branch.is_empty());
        let diverged = |e: &[GitEvent]| {
            e.iter().find_map(|e| match e {
                GitEvent::Diverged(d) => Some(d.clone()),
                _ => None,
            })
        };
        git.remote(Remote::Pull);
        let seen = pump(&mut git, &|_, e| diverged(e).is_some());
        assert_eq!(
            diverged(&seen),
            Some(Diverged {
                branch: "main".into(),
                upstream: "origin/main".into(),
                ahead: 2,
                behind: 3,
            })
        );
        assert!(
            !seen.iter().any(|e| matches!(e, GitEvent::Status(_, true))),
            "asking isn't an error"
        );
        assert_eq!(head(&b), start, "nothing but a fetch");
        assert!(!in_head(&b));
        // Rebase: linear, theirs then mine.
        git.remote(Remote::PullRebase);
        let seen = pump(&mut git, &|_, e| {
            e.iter().any(|e| matches!(e, GitEvent::Status(..)))
        });
        assert!(
            seen.iter()
                .any(|e| matches!(e, GitEvent::Status(t, false) if t == "Pulled and rebased")),
            "{:?}",
            seen.iter()
                .filter_map(|e| match e {
                    GitEvent::Status(t, _) | GitEvent::Log(t) => Some(t),
                    _ => None,
                })
                .collect::<Vec<_>>()
        );
        assert!(in_head(&b));
        let count = |dir: &Path, args: &[&str]| {
            String::from_utf8(run(dir, args, None).unwrap())
                .unwrap()
                .trim()
                .to_owned()
        };
        assert_eq!(count(&b, &["rev-list", "--count", "--merges", "HEAD"]), "0");
        assert_eq!(count(&b, &["rev-list", "--count", "HEAD"]), "6");
        // Merge, from the same start: a merge commit with both sides.
        let start = String::from_utf8(start).unwrap().trim().to_owned();
        run(&b, &["reset", "-q", "--hard", &start], None).unwrap();
        git.remote(Remote::Pull);
        pump(&mut git, &|_, e| diverged(e).is_some());
        // `pull.ff=only` doesn't refuse the merge the user chose.
        run(&b, &["config", "pull.ff", "only"], None).unwrap();
        git.remote(Remote::PullMerge);
        let seen = pump(&mut git, &|_, e| {
            e.iter().any(|e| matches!(e, GitEvent::Status(..)))
        });
        assert!(
            seen.iter()
                .any(|e| matches!(e, GitEvent::Status(t, false) if t == "Pulled and merged"))
        );
        assert!(in_head(&b));
        assert_eq!(count(&b, &["rev-list", "--count", "--merges", "HEAD"]), "1");
        // Behind only: Pull fast-forwards with no question.
        commit(&a, "more.txt", "z\n");
        run(&a, &["push", "-q"], None).unwrap();
        // b's origin/main is the 3 commits it merged; `more.txt` isn't fetched yet.
        run(&b, &["reset", "-q", "--hard", "origin/main"], None).unwrap();
        git.remote(Remote::Pull);
        let seen = pump(&mut git, &|_, e| {
            e.iter().any(|e| matches!(e, GitEvent::Status(..)))
        });
        assert!(diverged(&seen).is_none());
        assert!(
            seen.iter()
                .any(|e| matches!(e, GitEvent::Status(t, false) if t == "Pulled"))
        );
        assert_eq!(
            count(&b, &["rev-parse", "HEAD"]),
            count(&a, &["rev-parse", "HEAD"])
        );
        // A rebase that conflicts: the error says so, and the banner shows.
        commit(&a, "base.txt", "theirs\n");
        run(&a, &["push", "-q"], None).unwrap();
        commit(&b, "base.txt", "mine\n");
        git.remote(Remote::PullRebase);
        let seen = pump(&mut git, &|g, _| g.status.progress.is_some());
        assert!(
            seen.iter().any(
                |e| matches!(e, GitEvent::Status(t, true) if t.contains("stopped on conflicts"))
            )
        );
        drop(git);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A folder deeper than Windows' MAX_PATH, made through a `\\?\` path: git can't read
    /// it without `core.longpaths`, says so on stderr and exits 0. The warning reaches the
    /// Output log and the status, and turning long paths on lists the file under it.
    #[cfg(windows)]
    #[test]
    fn a_folder_past_max_path_is_a_warning_until_long_paths_are_on() {
        let dir = std::env::temp_dir().join(format!("atomacode-git-deep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = |args: &[&str]| run(&dir, args, None).unwrap();
        g(&["init", "-q", "-b", "main"]);
        g(&["config", "core.longpaths", "false"]);
        std::fs::write(dir.join("short.txt"), "x\n").unwrap();
        let mut deep = PathBuf::from(format!(r"\\?\{}", dir.display()));
        for i in 0..6 {
            deep.push(format!("{i}{}", "d".repeat(50)));
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("Deep.java"), "class Deep {}\n").unwrap();
        assert!(deep.as_os_str().len() > 300);
        let mut git = Git::open(&dir, None, true);
        let until = Instant::now() + Duration::from_secs(30);
        let mut logged = String::new();
        while git.status.warnings.is_empty() {
            for e in git.poll() {
                if let GitEvent::Log(t) = e {
                    logged.push_str(&t);
                }
            }
            assert!(Instant::now() < until, "{:?}", git.status);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(logged.contains("could not open directory"), "{logged}");
        let reasons = &git.status.unreadable;
        assert_eq!(reasons.len(), 1, "{:?}", git.status.warnings);
        assert!(too_long(&reasons[0].0), "{reasons:?}");
        assert!(git.status.changes.iter().all(|c| !c.path.contains("Deep")));
        git.long_paths();
        wait_for(&mut git, &|g| {
            g.status.warnings.is_empty()
                && g.status.unreadable.is_empty()
                && g.status
                    .changes
                    .iter()
                    .any(|c| c.path.ends_with("Deep.java"))
        });
        drop(git);
        let _ = std::fs::remove_dir_all(PathBuf::from(format!(r"\\?\{}", dir.display())));
    }
}
