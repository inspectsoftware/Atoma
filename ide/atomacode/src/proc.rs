//! Child processes (ADR 0009). Every program AtomaCode runs is found and started here:
//!
//! - found on `PATH` (and `PATHEXT` on Windows) without a shell; an npm `.cmd` shim is read and
//!   run as `node <script>`, never through `cmd.exe`;
//! - started with no console window, in its own Windows Job Object (killed with AtomaCode,
//!   even on a crash) or Unix process group, so stopping it stops everything it started;
//! - on macOS and Linux, given the login shell's environment when AtomaCode was not started
//!   from a terminal;
//! - looked up on a `PATH` that [`refresh_path`] can extend with the folders an installer
//!   added since AtomaCode started, so a new program is found without a restart.
//!
//! The `unsafe` for Job Objects and process groups lives only in this file.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{LazyLock, Mutex, RwLock};
use std::time::{Duration, Instant};

/// The login shell's environment, read once (macOS and Linux GUI launches only).
static LOGIN_ENV: LazyLock<Option<Vec<(OsString, OsString)>>> = LazyLock::new(login_env);

/// The `PATH` once [`refresh_path`] added folders to it; `None` until then.
static PATH_NOW: RwLock<Option<OsString>> = RwLock::new(None);

/// Starts reading the login shell's environment in the background, so the first program
/// started later does not wait for it. Call once at startup.
pub fn warm_up() {
    std::thread::spawn(|| LazyLock::force(&LOGIN_ENV));
}

/// The error [`command`] returns when an npm shim needs `node` and none is found.
pub const NODE_MISSING: &str = "node was not found on PATH (an npm shim needs it)";

/// The `PATH` programs are looked up on: the refreshed one ([`refresh_path`]), else the
/// login shell's, else AtomaCode's own.
fn path_var() -> Option<OsString> {
    refreshed_path().or_else(start_path)
}

/// The `PATH` AtomaCode started with: the login shell's, else its own.
fn start_path() -> Option<OsString> {
    LOGIN_ENV
        .as_deref()
        .and_then(|e| e.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v.clone()))
        .or_else(|| std::env::var_os("PATH"))
}

/// The `PATH` with the folders [`refresh_path`] added, once it added any: what a program
/// started some other way than [`command`] (the terminal's shell) is given.
pub fn refreshed_path() -> Option<OsString> {
    PATH_NOW.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Reads the user's `PATH` as it is now, as a program started from scratch would get it (on
/// Windows from the registry, the machine's folders then the user's; elsewhere from the
/// login shell), and adds the folders AtomaCode's `PATH` lacks at its end, so a program
/// installed since AtomaCode started is found, and the programs started from then on get
/// the same `PATH`. Folders already there keep their order. Blocks for a few milliseconds on
/// Windows (two `reg query` runs, each given up after 5 s) and for the login shell elsewhere
/// (given up after 10 s): call it off the UI thread ([`refresh_path_in_background`]).
/// Returns the folders added; none when nothing can be read.
pub fn refresh_path() -> Vec<PathBuf> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    add_to_path(user_path_now())
}

/// [`refresh_path`] on a thread of its own. The folders added come on the channel, and
/// `ctx`, when given, repaints then.
pub fn refresh_path_in_background(ctx: Option<egui::Context>) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(refresh_path());
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    });
    rx
}

/// Adds those of `folders` that are not on the `PATH` yet to its end (the lock-guarded
/// setter [`refresh_path`] uses). Returns the folders added.
pub fn add_to_path(folders: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut now = PATH_NOW.write().unwrap_or_else(|e| e.into_inner());
    let current = now.clone().or_else(start_path).unwrap_or_default();
    let (merged, added) = merge_path(&current, folders);
    if !added.is_empty() {
        *now = Some(merged);
    }
    added
}

/// `current` with those of `folders` it lacks added at its end, compared without a trailing
/// separator and, on Windows, ignoring case; and the folders added. A folder that can't be
/// written into a `PATH` (one with `"` on Windows, `:` elsewhere) is left out; `current`
/// itself is kept as it is.
fn merge_path(current: &OsStr, folders: Vec<PathBuf>) -> (OsString, Vec<PathBuf>) {
    let key = |p: &Path| {
        let s = p.to_string_lossy();
        let t = s.trim_end_matches(['\\', '/']);
        let t = if t.is_empty() { &*s } else { t };
        if cfg!(windows) {
            t.to_lowercase()
        } else {
            t.to_owned()
        }
    };
    let mut seen: HashSet<String> = std::env::split_paths(current).map(|p| key(&p)).collect();
    let added: Vec<PathBuf> = folders
        .into_iter()
        .filter(|f| !f.as_os_str().is_empty() && std::env::join_paths([f]).is_ok())
        .filter(|f| seen.insert(key(f)))
        .collect();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut merged = current.to_owned();
    for f in &added {
        if !merged.is_empty() && !merged.to_string_lossy().ends_with(sep) {
            merged.push(sep);
        }
        if let Ok(one) = std::env::join_paths([f]) {
            merged.push(one);
        }
    }
    (merged, added)
}

/// The user's `PATH` folders as Windows would give them to a program started now: the
/// machine's (`HKLM`), then the user's (`HKCU`), read with `reg query`. A key that can't be
/// read adds nothing.
#[cfg(windows)]
fn user_path_now() -> Vec<PathBuf> {
    const KEYS: [&str; 2] = [
        r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        r"HKCU\Environment",
    ];
    let reg = std::env::var_os("SystemRoot")
        .map(|r| Path::new(&r).join("System32").join("reg.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("reg.exe"));
    let env = |name: &str| std::env::var(name).ok();
    KEYS.iter()
        .filter_map(|key| {
            let mut cmd = Command::new(&reg);
            cmd.args(["query", key, "/v", "Path"]);
            let out = capture(cmd, Duration::from_secs(5))?;
            parse_reg_path(&String::from_utf8_lossy(&out))
        })
        .flat_map(|(value, expand)| registry_folders(&value, expand, &env))
        .collect()
}

/// The login shell's `PATH` folders as they are now.
#[cfg(not(windows))]
fn user_path_now() -> Vec<PathBuf> {
    read_login_env()
        .and_then(|env| env.into_iter().find(|(k, _)| k == "PATH"))
        .map(|(_, v)| std::env::split_paths(&v).collect())
        .unwrap_or_default()
}

/// The `Path` value in `reg query <key> /v Path`'s output, and whether it is a
/// `REG_EXPAND_SZ` (its `%NAME%`s are expanded) rather than a `REG_SZ`. The value's line is
/// `    Path    REG_EXPAND_SZ    C:\a;%USERPROFILE%\b`, its columns 4 spaces apart.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_reg_path(out: &str) -> Option<(String, bool)> {
    out.lines().find_map(|line| {
        let (name, rest) = line.trim().split_once("    ")?;
        if !name.eq_ignore_ascii_case("path") {
            return None;
        }
        let rest = rest.trim_start();
        let (kind, value) = rest.split_once("    ").unwrap_or((rest, ""));
        let expand = match kind {
            "REG_EXPAND_SZ" => true,
            "REG_SZ" => false,
            _ => return None,
        };
        Some((value.to_owned(), expand))
    })
}

/// The folders of a registry `Path` value: split at `;` outside double quotes, quotes
/// dropped, each one trimmed, `%NAME%` expanded from `env` when `expand`. Left out: empty
/// entries, those naming a variable `env` doesn't have (Windows would keep the `%NAME%` as
/// text, a folder that doesn't exist), and those `reg`'s output garbled (`U+FFFD`: `reg`
/// writes non-ASCII text in the console's code page, not UTF-8).
#[cfg_attr(not(windows), allow(dead_code))]
fn registry_folders(
    value: &str,
    expand: bool,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in split_windows_path(value) {
        let folders = if expand && entry.contains('%') {
            // A variable's value can hold several folders.
            match expand_vars(&entry, env) {
                Some(e) => split_windows_path(&e),
                None => continue,
            }
        } else {
            vec![entry]
        };
        out.extend(
            folders
                .into_iter()
                .filter(|f| !f.contains('\u{FFFD}'))
                .map(PathBuf::from),
        );
    }
    out
}

/// A Windows `PATH`'s entries: split at `;` outside double quotes, quotes dropped, each
/// trimmed, empty ones left out (as `std::env::split_paths` does on Windows, on any system).
#[cfg_attr(not(windows), allow(dead_code))]
fn split_windows_path(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in value.chars() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty())
        .collect()
}

/// `s` with each `%NAME%` replaced by `env`'s value for it; `None` when `env` has no value
/// for one. A `%` with no closing `%`, and `%%`, stay as they are.
#[cfg_attr(not(windows), allow(dead_code))]
fn expand_vars(s: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 => {
                out.push_str(&env(&after[..j])?);
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Some(out)
}

/// Runs `cmd` with no window and returns what it wrote on stdout (at most 4 MB), or `None`
/// when it can't start or is still running after `limit`; it is killed then.
fn capture(mut cmd: Command, limit: Duration) -> Option<Vec<u8>> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut p = Proc::spawn(cmd).ok()?;
    let out = p.child().stdout.take()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.take(4 << 20).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let buf = rx.recv_timeout(limit).ok()?;
    drop(p);
    Some(buf)
}

/// Where `program` would be found by [`command`], if anywhere.
pub fn find(program: &str) -> Option<PathBuf> {
    find_program(
        program,
        path_var().as_deref(),
        std::env::var_os("PATHEXT").as_deref(),
    )
}

/// A `Command` for `program` (a name looked up on `PATH`, or a path) that runs without a
/// shell, with the login environment applied. Callers add arguments, the working folder and
/// pipes, then call [`Proc::spawn`].
pub fn command(program: &str) -> Result<Command, String> {
    let env = LOGIN_ENV.as_deref();
    let path_var = path_var();
    let found = find(program).ok_or_else(|| format!("{program} was not found on PATH"))?;
    let mut cmd = match extension(&found).as_deref() {
        Some("cmd" | "bat") => {
            let text = std::fs::read_to_string(&found)
                .map_err(|e| format!("Couldn't read {}: {e}", found.display()))?;
            let shim = parse_npm_shim(&text, found.parent().unwrap_or(Path::new("."))).ok_or_else(
                || {
                    format!(
                        "{} is a batch file. Atoma Code runs programs without cmd.exe, so give the \
                         program itself (for npm packages, `node` and the package's script).",
                        found.display()
                    )
                },
            )?;
            let node = match shim.node {
                Some(n) if n.is_file() => n,
                Some(_) | None => {
                    find_program("node", path_var.as_deref(), None).ok_or(NODE_MISSING)?
                }
            };
            let mut c = Command::new(node);
            c.args(shim.args).arg(shim.script);
            c
        }
        _ => Command::new(&found),
    };
    if let Some(env) = env {
        cmd.envs(env.iter().map(|(k, v)| (k, v)));
    }
    if let Some(path) = refreshed_path() {
        cmd.env("PATH", path);
    }
    Ok(cmd)
}

fn extension(p: &Path) -> Option<String> {
    p.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
}

/// Finds `name` the way a shell would, without running one: a path is checked as it is;
/// a bare name is looked up in each `PATH` folder. On Windows a name without an extension
/// also tries each `PATHEXT` extension (default `.COM;.EXE;.BAT;.CMD`).
pub fn find_program(name: &str, path: Option<&OsStr>, pathext: Option<&OsStr>) -> Option<PathBuf> {
    let exts: Vec<String> = if cfg!(windows) {
        pathext
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| e.starts_with('.'))
            .map(str::to_ascii_lowercase)
            .collect()
    } else {
        Vec::new()
    };
    let candidates = |base: PathBuf| -> Vec<PathBuf> {
        let mut out = vec![base.clone()];
        if base.extension().is_none() {
            out.extend(exts.iter().map(|e| {
                let mut s = base.clone().into_os_string();
                s.push(e);
                PathBuf::from(s)
            }));
        }
        out
    };
    let runnable = |p: &Path| p.is_file() && is_executable(p);
    if name.contains(['/', '\\']) {
        return candidates(PathBuf::from(name))
            .into_iter()
            .find(|p| runnable(p));
    }
    std::env::split_paths(path?)
        .filter(|d| !d.as_os_str().is_empty())
        .flat_map(|d| candidates(d.join(name)))
        .find(|p| runnable(p))
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    // A bare name must have a runnable extension (`find_program` only builds those); an
    // extensionless file is not a program on Windows.
    p.extension().is_some()
}

/// What an npm `.cmd` shim runs: `node` (the copy next to the shim when there is one) with
/// optional arguments and a script, or a native program directly (`node` is `None` then and
/// `script` is the program).
#[derive(Debug, PartialEq, Eq)]
pub struct Shim {
    pub node: Option<PathBuf>,
    pub args: Vec<String>,
    pub script: PathBuf,
}

/// Reads an npm shim (the formats of npm's `cmd-shim` 8.0.0 and older). `dir` is the folder
/// the shim is in. `None` for anything else, which AtomaCode then refuses to run.
pub fn parse_npm_shim(text: &str, dir: &Path) -> Option<Shim> {
    let line = text.lines().find(|l| l.contains("%*"))?;
    // Quoted tokens and where each one ends.
    let mut tokens = Vec::new();
    let mut rest = line;
    let mut offset = 0;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let len = after.find('"')?;
        tokens.push((&after[..len], offset + start + 1 + len + 1));
        offset += start + 1 + len + 1;
        rest = &after[len + 1..];
    }
    let local = |t: &str| {
        t.strip_prefix("%dp0%\\")
            .or_else(|| t.strip_prefix("%~dp0\\"))
            .map(|r| dir.join(r.replace('\\', std::path::MAIN_SEPARATOR_STR)))
    };
    let (first, first_end) = *tokens.first()?;
    let is_node = first == "%_prog%"
        || local(first).is_some_and(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("node.exe"))
        });
    if !is_node {
        // `"%dp0%\native.exe" %*`: a native program.
        return (tokens.len() == 1)
            .then(|| local(first))
            .flatten()
            .map(|script| Shim {
                node: None,
                args: Vec::new(),
                script,
            });
    }
    let (script_tok, _) = *tokens.get(1)?;
    let script = local(script_tok)?;
    let script_at = line[first_end..].find(&format!("\"{script_tok}\""))? + first_end;
    let args = line[first_end..script_at]
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    Some(Shim {
        node: Some(dir.join("node.exe")),
        args,
        script,
    })
}

/// A running child process and everything it started.
pub struct Proc {
    child: Child,
    #[cfg(windows)]
    job: win::Job,
}

impl Proc {
    /// Starts `cmd` with no console window, in its own Job Object (Windows) or process group
    /// (Unix).
    pub fn spawn(mut cmd: Command) -> io::Result<Proc> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
            // Suspended until it is in the job, so it cannot start anything outside it.
            cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
            let mut child = cmd.spawn()?;
            let job = match win::Job::new().and_then(|job| {
                job.assign(&child)?;
                win::resume(child.id())?;
                Ok(job)
            }) {
                Ok(job) => job,
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            };
            Ok(Proc { child, job })
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
            Ok(Proc {
                child: cmd.spawn()?,
            })
        }
    }

    /// The child, to take its pipes or check whether it exited.
    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Kills the process and everything it started.
    pub fn kill(&mut self) -> io::Result<()> {
        #[cfg(windows)]
        {
            self.job.terminate()
        }
        #[cfg(unix)]
        {
            // shortcut: if the whole group already exited, a new group could in theory reuse
            // the id; the kernel keeps it reserved while any member lives, which is the case
            // this exists for.
            let pgid = self.child.id() as libc::pid_t;
            // SAFETY: kill(2) with a negative pid signals that process group; it takes no
            // pointers and cannot break memory safety.
            if unsafe { libc::kill(-pgid, libc::SIGKILL) } == 0 {
                Ok(())
            } else {
                let e = io::Error::last_os_error();
                // No such group: everything already exited.
                if e.raw_os_error() == Some(libc::ESRCH) {
                    Ok(())
                } else {
                    Err(e)
                }
            }
        }
    }

    /// Stops the process politely: closes its stdin, waits up to `grace` for it to exit,
    /// then kills everything it started (S1's order, ADR 0009).
    pub fn stop(mut self, grace: Duration) -> Option<ExitStatus> {
        drop(self.child.stdin.take());
        let until = Instant::now() + grace;
        let mut status = None;
        while Instant::now() < until {
            if let Ok(Some(s)) = self.child.try_wait() {
                status = Some(s);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.kill();
        status.or_else(|| self.child.wait().ok())
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.kill();
        // Reap it, so it does not linger as a zombie on Unix.
        let _ = self.child.wait();
    }
}

/// Reads `r` line by line on its own thread (lossy UTF-8, line breaks removed) into a
/// channel, waking the UI for each batch. The channel closes at EOF.
pub fn lines<R: Read + Send + 'static>(r: R, ctx: Option<egui::Context>) -> Receiver<String> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut r = BufReader::new(r);
        let mut buf = Vec::new();
        while matches!(r.read_until(b'\n', &mut buf), Ok(n) if n > 0) {
            let line = String::from_utf8_lossy(&buf);
            if tx
                .send(line.trim_end_matches(['\n', '\r']).to_owned())
                .is_err()
            {
                break;
            }
            buf.clear();
            if let Some(ctx) = &ctx {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
    });
    rx
}

/// The login shell's environment, for programs started from a GUI launch on macOS and
/// Linux, where the desktop does not give the user's `PATH`. `None` on Windows, when
/// started from a terminal, or when the shell fails or takes over 10 s.
fn login_env() -> Option<Vec<(OsString, OsString)>> {
    use std::io::IsTerminal;
    if cfg!(windows) || io::stdin().is_terminal() || io::stdout().is_terminal() {
        return None;
    }
    read_login_env()
}

/// The login shell's environment as it is now (`$SHELL -l -i -c 'env -0'`); `None` when
/// there is no `$SHELL`, or it fails or takes over 10 s.
fn read_login_env() -> Option<Vec<(OsString, OsString)>> {
    let shell = std::env::var_os("SHELL")?;
    const MARK: &str = "__ATOMACODE_ENV__";
    let mut cmd = Command::new(shell);
    cmd.args(["-l", "-i", "-c"])
        .arg(format!("printf '{MARK}'; env -0; printf '{MARK}'"));
    let buf = capture(cmd, Duration::from_secs(10))?;
    parse_env(&buf, MARK.as_bytes())
}

/// The `env -0` output between the two `mark`s, without the variables that describe the
/// shell itself.
fn parse_env(out: &[u8], mark: &[u8]) -> Option<Vec<(OsString, OsString)>> {
    let find = |from: usize| {
        out[from..]
            .windows(mark.len())
            .position(|w| w == mark)
            .map(|i| from + i)
    };
    let start = find(0)? + mark.len();
    let end = find(start)?;
    let vars = out[start..end]
        .split(|&b| b == 0)
        .filter_map(|kv| {
            let kv = String::from_utf8_lossy(kv);
            let (k, v) = kv.split_once('=')?;
            let k = k.trim_start_matches('\n');
            (!k.is_empty() && !matches!(k, "_" | "SHLVL" | "PWD" | "OLDPWD"))
                .then(|| (OsString::from(k), OsString::from(v)))
        })
        .collect::<Vec<_>>();
    (!vars.is_empty()).then_some(vars)
}

/// A kill-on-close Job Object holding a process another library started: the terminal's
/// shell, which `alacritty_terminal`'s ConPTY creates (ADR 0013 decision 3). Dropping it
/// kills that process and everything it started since.
#[cfg(windows)]
pub struct Adopted {
    _job: win::Job,
}

#[cfg(windows)]
impl Adopted {
    /// `process` must be an open process handle, valid for the duration of this call.
    pub fn new(process: *mut std::ffi::c_void) -> io::Result<Adopted> {
        let job = win::Job::new()?;
        job.assign_handle(process)?;
        Ok(Adopted { _job: job })
    }
}

#[cfg(windows)]
mod win {
    //! Job Objects. Every call checks its result; handles are owned and closed once.

    use std::io;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};

    /// A handle closed on drop.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful Win32 call and is closed only here.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn check(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// A Job Object that kills every process in it when the last handle closes: when this
    /// is dropped, or when AtomaCode exits or crashes.
    pub struct Job(Handle);

    // SAFETY: a job handle is a kernel object reference; Win32 job calls may be made from
    // any thread.
    unsafe impl Send for Job {}

    impl Job {
        pub fn new() -> io::Result<Job> {
            // SAFETY: null attributes and name are allowed: an unnamed job with default
            // security.
            let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(Handle(h));
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `info` is a valid JOBOBJECT_EXTENDED_LIMIT_INFORMATION for the class
            // given, and the size passed is its exact size.
            check(unsafe {
                SetInformationJobObject(
                    job.0.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            })?;
            Ok(job)
        }

        pub fn assign(&self, child: &Child) -> io::Result<()> {
            // SAFETY: both handles are open: the job is ours, and `child` owns its process
            // handle for as long as this borrow lasts.
            check(unsafe { AssignProcessToJobObject(self.0.0, child.as_raw_handle()) })
        }

        /// Puts a process another library started into the job (the terminal's shell,
        /// ADR 0013 decision 3).
        pub fn assign_handle(&self, process: HANDLE) -> io::Result<()> {
            // SAFETY: the job handle is ours and open. The caller passes an open process
            // handle, valid for this call (`Adopted::new`'s contract).
            check(unsafe { AssignProcessToJobObject(self.0.0, process) })
        }

        /// Kills every process in the job.
        pub fn terminate(&self) -> io::Result<()> {
            // SAFETY: the job handle is open.
            check(unsafe { TerminateJobObject(self.0.0, 1) })
        }
    }

    /// Resumes the threads of a process started suspended (std gives no thread handle, so
    /// they are found in a thread snapshot, as process-wrap does).
    pub fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a flags value and a pid; the result is checked below.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snap = Handle(snap);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut resumed = false;
        // SAFETY: `entry` is a valid THREADENTRY32 with `dwSize` set, as the API requires.
        let mut more = unsafe { Thread32First(snap.0, &mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: an access mask, no inheritance and a thread id from the snapshot.
                let t = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if t.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let t = Handle(t);
                // SAFETY: `t` is an open thread handle with THREAD_SUSPEND_RESUME access.
                if unsafe { ResumeThread(t.0) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed = true;
            }
            // SAFETY: as for Thread32First.
            more = unsafe { Thread32Next(snap.0, &mut entry) } != 0;
        }
        if resumed {
            Ok(())
        } else {
            Err(io::Error::other("no thread of the new process was found"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    #[test]
    fn reads_npm_shims_of_both_formats() {
        let dir = Path::new("/npm");
        let modern = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\n\
            SETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n\
            ) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\n\
            endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\" --no-warnings \
            \"%dp0%\\node_modules\\@google\\gemini-cli\\bundle\\gemini.js\" %*\r\n";
        let s = parse_npm_shim(modern, dir).unwrap();
        assert_eq!(s.node, Some(dir.join("node.exe")));
        assert_eq!(s.args, ["--no-warnings"]);
        assert!(
            s.script.ends_with(
                [
                    "node_modules",
                    "@google",
                    "gemini-cli",
                    "bundle",
                    "gemini.js"
                ]
                .iter()
                .collect::<PathBuf>()
            )
        );
        // The older format, as Node's own corepack.cmd has it.
        let old = "@SETLOCAL\r\n@IF EXIST \"%~dp0\\node.exe\" (\r\n  \"%~dp0\\node.exe\"  \
            \"%~dp0\\node_modules\\corepack\\dist\\corepack.js\" %*\r\n) ELSE (\r\n  \
            @SET PATHEXT=%PATHEXT:;.JS;=;%\r\n  node  \"%~dp0\\node_modules\\corepack\\dist\\corepack.js\" %*\r\n)\r\n";
        let s = parse_npm_shim(old, dir).unwrap();
        assert!(s.args.is_empty() && s.script.ends_with("corepack.js"));
        // A shim to a native program.
        let native = "@ECHO off\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\x\\bin\\x.exe\"   %*\r\n";
        let s = parse_npm_shim(native, dir).unwrap();
        assert_eq!((s.node, s.script.ends_with("x.exe")), (None, true));
        // Anything else is refused.
        assert!(
            parse_npm_shim("@echo off\r\n\"%NODE_EXE%\" \"%NPX_CLI_JS%\" %*\r\n", dir).is_none()
        );
        assert!(parse_npm_shim("cl.exe /c %1\r\n", dir).is_none());
    }

    #[test]
    fn finds_programs_on_path_with_pathext() {
        let d = std::env::temp_dir().join(format!("atomacode-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("bin")).unwrap();
        let tool = d
            .join("bin")
            .join(if cfg!(windows) { "tool.EXE" } else { "tool" });
        std::fs::write(&tool, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::write(d.join("bin").join("plain"), "").unwrap();
        }
        let path = std::env::join_paths([d.join("nope"), d.join("bin")]).unwrap();
        let found = find_program("tool", Some(&path), Some(OsStr::new(".COM;.EXE"))).unwrap();
        assert!(
            found
                .to_string_lossy()
                .to_lowercase()
                .ends_with(if cfg!(windows) { "tool.exe" } else { "tool" })
        );
        assert!(find_program("missing", Some(&path), None).is_none());
        if cfg!(unix) {
            assert!(
                find_program("plain", Some(&path), None).is_none(),
                "not executable"
            );
        }
        assert!(
            find_program(tool.to_str().unwrap(), None, None).is_some(),
            "a path as it is"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parses_the_login_environment_between_marks() {
        let out = b"motd noise__M__PATH=/opt/bin:/usr/bin\0HOME=/home/u\0_=/usr/bin/env\0SHLVL=2\0X=a=b\0__M__";
        let env = parse_env(out, b"__M__").unwrap();
        let keys: Vec<&OsStr> = env.iter().map(|(k, _)| k.as_os_str()).collect();
        assert_eq!(keys, ["PATH", "HOME", "X"]);
        assert_eq!(env[2].1, "a=b");
        assert!(parse_env(b"no marks", b"__M__").is_none());
    }

    /// `reg query`'s output as Windows 10 writes it (the folders made up).
    const REG_USER: &str = "\r\nHKEY_CURRENT_USER\\Environment\r\n    Path    REG_EXPAND_SZ    \
        %USERPROFILE%\\.cargo\\bin;C:\\Tools; \"C:\\With;Semi\" ;%NOPE%\\gone;;%APPDATA%\\npm;\
        %MULTI%\r\n\r\n";
    const REG_MACHINE: &str = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Control\\\
        Session Manager\\Environment\r\n    Path    REG_SZ    C:\\Windows\\system32;\
        %USERPROFILE%\\kept;C:\\Program Files\\nodejs\\\r\n\r\n";

    #[test]
    fn reads_the_registry_path_and_expands_its_variables() {
        let env = |name: &str| match name.to_ascii_uppercase().as_str() {
            "USERPROFILE" => Some(r"C:\Users\u".to_owned()),
            "APPDATA" => Some(r"C:\Users\u\AppData\Roaming".to_owned()),
            "MULTI" => Some(r"C:\One;C:\Two".to_owned()),
            _ => None,
        };
        let folders = |out: &str| {
            let (value, expand) = parse_reg_path(out).unwrap();
            registry_folders(&value, expand, &env)
        };
        // REG_EXPAND_SZ: variables expanded, one that isn't set left out, quotes dropped, a
        // variable's several folders split, empty entries skipped.
        assert_eq!(
            folders(REG_USER),
            [
                r"C:\Users\u\.cargo\bin",
                r"C:\Tools",
                r"C:\With;Semi",
                r"C:\Users\u\AppData\Roaming\npm",
                r"C:\One",
                r"C:\Two",
            ]
            .map(PathBuf::from)
        );
        // REG_SZ: taken as written, as Windows does.
        assert_eq!(
            folders(REG_MACHINE),
            [
                r"C:\Windows\system32",
                r"%USERPROFILE%\kept",
                r"C:\Program Files\nodejs\",
            ]
            .map(PathBuf::from)
        );
        // No such value, another value, an empty one, an unknown type.
        let missing = "ERROR: The system was unable to find the specified registry key or value.";
        assert_eq!(parse_reg_path(missing), None);
        assert_eq!(parse_reg_path("    PATHEXT    REG_SZ    .COM;.EXE"), None);
        assert_eq!(
            parse_reg_path("    Path    REG_SZ    \r\n"),
            Some((String::new(), false))
        );
        assert_eq!(parse_reg_path("    Path    REG_BINARY    00ff"), None);
        // `reg` writes non-ASCII in the console's code page: a folder it garbled is left out.
        let garbled = "C:\\Users\\Jos\u{FFFD}\\bin;C:\\ok";
        assert_eq!(
            registry_folders(garbled, false, &env),
            [PathBuf::from(r"C:\ok")]
        );
    }

    #[test]
    fn expands_variables_as_windows_does() {
        let env = |name: &str| (name == "X").then(|| "v".to_owned());
        assert_eq!(expand_vars("a%X%b%X%", &env).as_deref(), Some("avbv"));
        assert_eq!(expand_vars("C:\\50%", &env).as_deref(), Some("C:\\50%"));
        assert_eq!(expand_vars("a%%b", &env).as_deref(), Some("a%%b"));
        assert_eq!(expand_vars("%X", &env).as_deref(), Some("%X"));
        assert_eq!(expand_vars("%Y%\\bin", &env), None);
        assert_eq!(
            split_windows_path(" a ;\"b;c\";;d"),
            ["a", "b;c", "d"].map(String::from)
        );
    }

    #[test]
    fn merging_adds_new_folders_once_at_the_end() {
        let (sep, a, b, c) = if cfg!(windows) {
            (";", r"C:\A", r"C:\B", r"C:\C")
        } else {
            (":", "/a", "/b", "/c")
        };
        let current = OsString::from(format!("{a}{sep}{b}"));
        // `b` again, with a trailing separator (and another case on Windows), is not new.
        let b_again = if cfg!(windows) { r"c:\b\" } else { "/b/" };
        let (merged, added) = merge_path(&current, [b_again, c, c, ""].map(PathBuf::from).to_vec());
        assert_eq!(added, [PathBuf::from(c)]);
        assert_eq!(merged, OsString::from(format!("{a}{sep}{b}{sep}{c}")));
        // Nothing new: the PATH is kept as it is, its trailing separator too.
        let trailing = OsString::from(format!("{a}{sep}"));
        let (merged, added) = merge_path(&trailing, vec![PathBuf::from(a)]);
        assert!(added.is_empty());
        assert_eq!(merged, trailing);
        let (merged, _) = merge_path(&trailing, vec![PathBuf::from(c)]);
        assert_eq!(merged, OsString::from(format!("{a}{sep}{c}")));
        let (merged, _) = merge_path(OsStr::new(""), vec![PathBuf::from(c)]);
        assert_eq!(merged, OsString::from(c));
        if cfg!(windows) {
            // A folder with `;` is quoted; one with `"` can't be on PATH.
            let (merged, added) = merge_path(
                OsStr::new(a),
                [r"C:\With;Semi", "C:\\Bad\"Quote"]
                    .map(PathBuf::from)
                    .to_vec(),
            );
            assert_eq!(added, [PathBuf::from(r"C:\With;Semi")]);
            assert_eq!(merged, OsString::from(format!("{a};\"C:\\With;Semi\"")));
            assert_eq!(
                std::env::split_paths(&merged).nth(1),
                Some(PathBuf::from(r"C:\With;Semi"))
            );
        }
    }

    /// The real registry and `reg.exe` (Windows): every folder read is one Windows would put
    /// on PATH, and a second refresh adds nothing new.
    #[cfg(windows)]
    #[test]
    fn the_registry_path_is_read() {
        let t = Instant::now();
        let folders = user_path_now();
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "took {:?}",
            t.elapsed()
        );
        assert!(
            folders
                .iter()
                .any(|f| f.to_string_lossy().to_lowercase().contains("system32")),
            "the machine's PATH has System32: {folders:?}"
        );
        refresh_path();
        assert!(refresh_path().is_empty(), "nothing new the second time");
    }

    /// Whether process `pid` is still running, asked of the OS's own tools.
    fn alive(pid: u32) -> bool {
        if cfg!(windows) {
            let out = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
        } else {
            Command::new("kill")
                .args(["-0", &pid.to_string()])
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        }
    }

    /// The roadmap M4 gate: killing a child kills the grandchild it started.
    #[test]
    fn killing_a_child_kills_its_grandchild() {
        let mut cmd = if cfg!(windows) {
            let mut c = command("powershell").unwrap();
            c.args([
                "-NoProfile",
                "-Command",
                "$p = Start-Process ping -ArgumentList '-n','300','127.0.0.1' -NoNewWindow -PassThru; \
                 Write-Output $p.Id; Start-Sleep 300",
            ]);
            c
        } else {
            let mut c = command("sh").unwrap();
            c.args(["-c", "sleep 300 & echo $!; wait"]);
            c
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut p = Proc::spawn(cmd).unwrap();
        let out = lines(p.child().stdout.take().unwrap(), None);
        // The grandchild shares stdout (ping prints too): take the first line that is a pid.
        let grandchild: u32 = std::iter::from_fn(|| out.recv_timeout(Duration::from_secs(30)).ok())
            .find_map(|l| l.trim().parse().ok())
            .expect("the child prints the grandchild's pid");
        assert!(alive(grandchild), "the grandchild runs");
        p.kill().unwrap();
        let t = Instant::now();
        while alive(grandchild) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!alive(grandchild), "the grandchild died with its parent");
    }

    /// What a crash relies on: when AtomaCode dies, Windows closes the job handle, and
    /// kill-on-close ends the tree with no `TerminateJobObject` call.
    #[cfg(windows)]
    #[test]
    fn closing_the_job_handle_kills_the_tree() {
        let mut cmd = command("powershell").unwrap();
        cmd.args([
            "-NoProfile",
            "-Command",
            "$p = Start-Process ping -ArgumentList '-n','300','127.0.0.1' -NoNewWindow -PassThru; \
             Write-Output $p.Id; Start-Sleep 300",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        let p = Proc::spawn(cmd).unwrap();
        let mut p = std::mem::ManuallyDrop::new(p);
        let out = lines(p.child().stdout.take().unwrap(), None);
        let grandchild: u32 = std::iter::from_fn(|| out.recv_timeout(Duration::from_secs(30)).ok())
            .find_map(|l| l.trim().parse().ok())
            .unwrap();
        let child = p.child.id();
        // Close only the job handle, as the OS does for a crashed process.
        // SAFETY: `p` is never used or dropped again; its job is dropped once, here.
        drop(unsafe { std::ptr::read(&p.job) });
        let t = Instant::now();
        while (alive(grandchild) || alive(child)) && t.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!alive(grandchild) && !alive(child), "the whole tree died");
    }

    #[test]
    fn stop_closes_stdin_first() {
        let mut cmd = if cfg!(windows) {
            let mut c = command("powershell").unwrap();
            c.args([
                "-NoProfile",
                "-Command",
                "$null = [Console]::In.ReadToEnd(); exit 7",
            ]);
            c
        } else {
            let mut c = command("sh").unwrap();
            c.args(["-c", "cat >/dev/null; exit 7"]);
            c
        };
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let p = Proc::spawn(cmd).unwrap();
        let status = p.stop(Duration::from_secs(20)).unwrap();
        assert_eq!(status.code(), Some(7), "it exited on EOF, before any kill");
    }
}
