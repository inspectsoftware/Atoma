//! The agent window's to-do board and automations (ADR 0025), kept per folder in
//! `board.json` beside the folder's threads.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    #[serde(default)]
    pub todos: Vec<Todo>,
    #[serde(default)]
    pub automations: Vec<Automation>,
    /// Pull requests whose failing checks go to an agent (ADR 0026).
    #[serde(default)]
    pub autofix: Vec<AutoFix>,
    /// The last id given out, for both lists.
    #[serde(default)]
    last_id: u64,
}

/// CI auto-fix for one pull request: `tried` is the commit last given to an agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AutoFix {
    pub number: u64,
    #[serde(default)]
    pub tried: String,
}

/// One to-do. Once started, its column follows its thread's state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub id: u64,
    pub text: String,
    /// The thread started for it, by id.
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Every `minutes` minutes from the last run.
    Every { minutes: u32 },
    /// Once a day at this local time.
    Daily { hour: u8, minute: u8 },
}

/// A prompt sent to an agent on a schedule, while Atoma Code runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Automation {
    pub id: u64,
    pub name: String,
    pub prompt: String,
    /// The agent's id.
    pub agent: String,
    pub schedule: Schedule,
    /// Each run goes to the same thread, which builds on the runs before; else each run
    /// gets a new thread.
    #[serde(default)]
    pub same_thread: bool,
    /// The thread of the last run, by id.
    #[serde(default)]
    pub thread: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Seconds since the Unix epoch.
    #[serde(default)]
    pub last_run: Option<u64>,
}

fn yes() -> bool {
    true
}

const FILE: &str = "board.json";

impl Board {
    /// The board in `dir`, or an empty one when there is none or it can't be read.
    pub fn load(dir: &Path) -> Board {
        std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't save the board: {e}"))?;
        crate::files::write_atomic(&dir.join(FILE), text.as_bytes())
            .map_err(|e| format!("Couldn't save the board: {e}"))
    }

    pub fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }
}

impl Automation {
    /// Whether a run is due at `now` (seconds since the epoch), `tod` seconds into the local
    /// day. A daily run is due once the time has passed today and it hasn't run since.
    pub fn due(&self, now: u64, tod: u64) -> bool {
        if !self.enabled {
            return false;
        }
        match self.schedule {
            Schedule::Every { minutes } => self
                .last_run
                .is_none_or(|t| now >= t + u64::from(minutes.max(1)) * 60),
            Schedule::Daily { hour, minute } => {
                let at = u64::from(hour) * 3600 + u64::from(minute) * 60;
                tod >= at && self.last_run.is_none_or(|t| t < now - (tod - at))
            }
        }
    }

    /// `every 30 min`, `daily at 09:00`.
    pub fn when(&self) -> String {
        match self.schedule {
            Schedule::Every { minutes } => format!("every {minutes} min"),
            Schedule::Daily { hour, minute } => format!("daily at {hour:02}:{minute:02}"),
        }
    }
}

/// Seconds into the local day, from the OS clock; `None` if the OS can't say.
pub fn local_tod() -> Option<u64> {
    let hms = crate::output::local_hms();
    let mut p = hms.split(':').map(|n| n.parse::<u64>().ok());
    Some(p.next()?? * 3600 + p.next()?? * 60 + p.next()??)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(schedule: Schedule, last_run: Option<u64>) -> Automation {
        Automation {
            id: 1,
            name: "n".into(),
            prompt: "p".into(),
            agent: "claude".into(),
            schedule,
            same_thread: false,
            thread: None,
            enabled: true,
            last_run,
        }
    }

    #[test]
    fn automations_are_due_on_their_schedule() {
        let every = Schedule::Every { minutes: 30 };
        assert!(auto(every, None).due(10_000, 0));
        assert!(!auto(every, Some(10_000)).due(10_000 + 29 * 60, 0));
        assert!(auto(every, Some(10_000)).due(10_000 + 30 * 60, 0));
        let mut off = auto(every, None);
        off.enabled = false;
        assert!(!off.due(10_000, 0));
        // Daily at 09:00; `now` is 09:30 local on some day.
        let daily = Schedule::Daily { hour: 9, minute: 0 };
        let (now, tod) = (1_000_000, 9 * 3600 + 1800);
        assert!(auto(daily, None).due(now, tod));
        // Ran at 09:00 today: not again.
        assert!(!auto(daily, Some(now - 1800)).due(now, tod));
        // Ran yesterday: due.
        assert!(auto(daily, Some(now - 86_400)).due(now, tod));
        // Before 09:00: not yet.
        assert!(!auto(daily, None).due(now, 8 * 3600));
    }

    #[test]
    fn a_board_survives_a_save() {
        let dir = std::env::temp_dir().join(format!("atoma-board-{}", std::process::id()));
        let mut b = Board::default();
        let id = b.next_id();
        b.todos.push(Todo {
            id,
            text: "write tests".into(),
            thread: None,
            done: false,
        });
        b.save(&dir).unwrap();
        assert_eq!(Board::load(&dir), b);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
