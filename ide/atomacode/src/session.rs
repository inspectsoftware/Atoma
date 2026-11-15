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
}
