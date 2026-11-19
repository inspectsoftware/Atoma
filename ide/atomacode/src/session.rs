//! Hot exit and session restore (roadmap M3, ADR 0007 decision 4): per folder, the open tabs,
//! carets, scroll, panels and the full text of unsaved buffers, kept in the state folder.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};

use crate::files::{fnv1a, write_atomic};

/// One folder's session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub folder: PathBuf,
    pub tabs: Vec<Tab>,
    pub active: Option<usize>,
    pub side_tab: usize,
    pub show_side: bool,
    pub show_output: bool,
    /// Files opened most recently, newest first (Go to file, §4.24).
    #[serde(default)]
    pub recent: Vec<PathBuf>,
    /// The side panel's width and the bottom panel's height (ADR 0008).
    #[serde(default)]
    pub side_width: Option<f32>,
    #[serde(default)]
    pub bottom_height: Option<f32>,
    /// The agent window (§4.35, ADR 0022): open, and its size. Before ADR 0022 the width
    /// was the agent panel's.
    #[serde(default)]
    pub show_agent: bool,
    #[serde(default)]
    pub agent_width: Option<f32>,
    #[serde(default)]
    pub agent_height: Option<f32>,
    /// The thread the agent panel showed, reopened after a restart (M11).
    #[serde(default)]
    pub agent_thread: Option<PathBuf>,
    /// `Not a Roblox project` on the Roblox types chip: the download isn't offered here.
    #[serde(default)]
    pub not_roblox: bool,
    /// Go back and Go forward's places (§7), oldest first.
    #[serde(default)]
    pub back: Vec<Place>,
    #[serde(default)]
    pub forward: Vec<Place>,
}

/// A place in a file Go back or Go forward returns to: a 0-based line and a char column.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
}

/// One open tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub path: PathBuf,
    /// The primary caret, in chars.
    pub caret: usize,
    /// The code view's vertical scroll offset, in points.
    pub scroll_y: f32,
    /// The buffer's text when it had unsaved edits.
    pub unsaved: Option<String>,
    /// FNV-1a of the bytes last known on disk, so a restore can tell whether the file
    /// changed while AtomaCode was closed.
    pub disk_hash: u64,
    /// The CHANGED ON DISK banner was showing.
    #[serde(default)]
    pub disk_changed: bool,
    /// The closed folds (§4.29), each as its 0-based header line and last hidden line.
    #[serde(default)]
    pub folds: Vec<(usize, usize)>,
}

/// `sessions/<hash>.json` for `folder`, the hash taken over the folder path as compared
/// for trust (canonical, `/`, case-folded on Windows).
pub fn session_path(state: &Path, folder: &Path) -> PathBuf {
    let key = folder.to_string_lossy().replace('\\', "/");
    let key = if cfg!(windows) {
        key.to_lowercase()
    } else {
        key
    };
    state
        .join("sessions")
        .join(format!("{:016x}.json", fnv1a(key.as_bytes())))
}

/// `sessions/<hash>.lock`, next to the folder's session: one lock per folder whatever its
/// spelling, as for the session.
fn lock_path(state: &Path, folder: &Path) -> PathBuf {
    session_path(state, folder).with_extension("lock")
}

/// The lock of one folder's session (ADR 0007 decision 4, amended 2026-11-16): the window
/// that holds it is the only one that keeps unsaved text for the folder and writes its
/// session. The OS releases it when the file closes: on drop, at exit, or in a crash.
pub struct Lock {
    _file: Option<std::fs::File>,
    /// Why there is no real lock (locking unsupported or failing in the state folder, or the
    /// file couldn't be made): the window then behaves as before there were locks.
    pub problem: Option<String>,
}

/// Another process (another AtomaCode window) holds the folder's lock.
#[derive(Debug, PartialEq, Eq)]
pub struct Held;

/// Takes `folder`'s lock for this window, and writes this process's id into it for
/// diagnostics (on Windows the lock keeps other processes from reading it while it is held).
pub fn lock(state: &Path, folder: &Path) -> Result<Lock, Held> {
    use std::io::Write;
    let path = lock_path(state, folder);
    let unlocked = |e: String| Lock {
        _file: None,
        problem: Some(e),
    };
    if let Err(e) = std::fs::create_dir_all(path.parent().unwrap_or(state)) {
        return Ok(unlocked(format!("{}: {e}", path.display())));
    }
    // Not truncated on open: the file may be another process's, locked.
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
    {
        Ok(f) => f,
        Err(e) => return Ok(unlocked(format!("{}: {e}", path.display()))),
    };
    match file.try_lock() {
        Ok(()) => {
            let mut f = &file;
            let _ = file
                .set_len(0)
                .and_then(|()| write!(f, "{}", std::process::id()));
            Ok(Lock {
                _file: Some(file),
                problem: None,
            })
        }
        Err(std::fs::TryLockError::WouldBlock) => Err(Held),
        Err(std::fs::TryLockError::Error(e)) => Ok(unlocked(format!("{}: {e}", path.display()))),
    }
}

/// Whether another window holds `folder`'s lock, for the command line's hand-off to it.
/// It looks with a shared lock, which keeps a window from taking the lock for that instant.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "for the command-line hand-off (plan item edit-31)"
    )
)]
pub fn lock_holder(state: &Path, folder: &Path) -> Option<Held> {
    let file = std::fs::File::open(lock_path(state, folder)).ok()?;
    match file.try_lock_shared() {
        Err(std::fs::TryLockError::WouldBlock) => Some(Held),
        _ => None,
    }
}

/// Whether a window keeps unsaved text for next time (hot exit): the setting, and only in the
/// window that holds the folder's lock (or where locking isn't possible).
pub fn hot_exit(setting: bool, held_elsewhere: bool) -> bool {
    setting && !held_elsewhere
}

fn last_folder_path(state: &Path) -> PathBuf {
    state.join("last-folder.json")
}

/// The session saved for `folder`, if there is a readable one.
pub fn load(state: &Path, folder: &Path) -> Option<Session> {
    let text = std::fs::read_to_string(session_path(state, folder)).ok()?;
    serde_json::from_str::<Session>(&text)
        .ok()
        .filter(|s| s.folder == folder)
}

/// The folder open when AtomaCode last quit.
pub fn last_folder(state: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(last_folder_path(state)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes `session` and the last-folder pointer, each atomically.
pub fn save(state: &Path, session: &Session) -> std::io::Result<()> {
    let path = session_path(state, &session.folder);
    std::fs::create_dir_all(path.parent().unwrap_or(state))?;
    let json = serde_json::to_vec(session).map_err(std::io::Error::other)?;
    write_atomic(&path, &json)?;
    let pointer = serde_json::to_vec(&session.folder).map_err(std::io::Error::other)?;
    write_atomic(&last_folder_path(state), &pointer)
}

/// Writes sessions on a background thread, so a big unsaved buffer never stalls a frame.
/// Only the newest queued session is written. `finish` writes what is queued and waits.
pub struct Writer {
    tx: Option<Sender<Session>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn start(state: PathBuf) -> Self {
        let (tx, rx) = channel::<Session>();
        let thread = std::thread::spawn(move || {
            while let Ok(mut s) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    s = newer;
                }
                if let Err(e) = save(&state, &s) {
                    eprintln!("atomacode: couldn't save the session: {e}");
                }
            }
        });
        Writer {
            tx: Some(tx),
            thread: Some(thread),
        }
    }

    pub fn send(&self, s: Session) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(s);
        }
    }

    /// Writes everything queued and waits for it (quit).
    pub fn finish(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn round_trips_per_folder_and_remembers_the_last() {
        let state = std::env::temp_dir().join(format!("atomacode-session-{}", std::process::id()));
        let _ = fs::remove_dir_all(&state);
        let a = PathBuf::from("C:/game");
        let b = PathBuf::from("C:/other");
        let s = Session {
            folder: a.clone(),
            tabs: vec![Tab {
                path: a.join("init.luau"),
                caret: 7,
                scroll_y: 120.5,
                unsaved: Some("local x = 1\r\n-- ünïcode\n".into()),
                disk_hash: 42,
                disk_changed: true,
                folds: vec![(3, 9)],
            }],
            active: Some(0),
            side_tab: 1,
            show_side: false,
            show_output: true,
            recent: vec![a.join("init.luau")],
            side_width: Some(300.0),
            bottom_height: None,
            show_agent: true,
            agent_width: Some(1180.0),
            agent_height: Some(760.0),
            agent_thread: Some(a.join("thread.jsonl")),
            not_roblox: true,
            back: vec![Place {
                path: a.join("init.luau"),
                line: 4,
                col: 2,
            }],
            forward: Vec::new(),
        };
        assert_eq!(load(&state, &a), None);
        let mut w = Writer::start(state.clone());
        w.send(Session {
            folder: b.clone(),
            ..Default::default()
        });
        w.send(s.clone());
        w.finish();
        assert_eq!(load(&state, &a), Some(s), "exact, unsaved text included");
        assert_eq!(last_folder(&state), Some(a.clone()));
        assert_ne!(session_path(&state, &a), session_path(&state, &b));
        if cfg!(windows) {
            assert_eq!(
                session_path(&state, Path::new(r"C:\GAME")),
                session_path(&state, &a),
                "one session per folder whatever the spelling"
            );
        }
        let _ = fs::remove_dir_all(&state);
    }

    /// One window per folder holds the lock: a second handle is refused while the first
    /// lives (two handles conflict in one process too: LockFileEx on Windows, flock on
    /// Unix), and gets it once the first is dropped. Other folders are not affected.
    #[test]
    fn a_folder_has_one_lock_whatever_its_spelling() {
        let state = std::env::temp_dir().join(format!("atomacode-lock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&state);
        let a = PathBuf::from("C:/game");
        let first = lock(&state, &a).expect("free");
        assert!(first.problem.is_none(), "{:?}", first.problem);
        assert!(first._file.is_some());
        assert_eq!(lock(&state, &a).err(), Some(Held), "held by the first");
        assert_eq!(lock_holder(&state, &a), Some(Held));
        if cfg!(windows) {
            assert_eq!(
                lock(&state, Path::new(r"C:\GAME")).err(),
                Some(Held),
                "another spelling of the same folder"
            );
        }
        let other = lock(&state, Path::new("C:/other")).expect("another folder is free");
        assert_eq!(lock_holder(&state, Path::new("C:/third")), None, "no file");
        drop(first);
        assert_eq!(lock_holder(&state, &a), None, "released on drop");
        let again = lock(&state, &a).expect("free again");
        assert!(again.problem.is_none());
        // The pid is written for diagnostics; readable once the lock is gone.
        drop(again);
        let pid = fs::read_to_string(lock_path(&state, &a)).unwrap();
        assert_eq!(pid, std::process::id().to_string());
        drop(other);
        let _ = fs::remove_dir_all(&state);
    }

    /// A state folder where the lock file can't be made: no lock, and the window behaves as
    /// before (it is not told another window holds it).
    #[test]
    fn a_lock_that_cant_be_made_is_a_problem_not_held() {
        let base = std::env::temp_dir().join(format!("atomacode-nolock-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        // A file where the state folder should be: nothing can be created under it.
        let state = base.join("state");
        fs::write(&state, "not a folder").unwrap();
        let l = lock(&state, Path::new("C:/game")).expect("not held");
        assert!(l.problem.is_some());
        assert!(l._file.is_none());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn hot_exit_only_where_the_lock_is_not_held_elsewhere() {
        assert!(hot_exit(true, false));
        assert!(!hot_exit(true, true), "another window owns the session");
        assert!(!hot_exit(false, false));
        assert!(!hot_exit(false, true));
    }
}
