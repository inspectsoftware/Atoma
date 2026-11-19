//! Agent threads (ADR 0010 decisions 5 and 6): a thread is one ACP session with one agent in
//! one folder; its turns hold items built from ACP `session/update`s. Threads are kept as
//! append-only JSONL files in the state folder: a header line, then one line per item state.

use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{
    ContentBlock, PermissionOption, Plan, SessionUpdate, StopReason, ToolCall, ToolCallContent,
    ToolCallStatus, ToolCallUpdate, ToolKind,
};
use serde::{Deserialize, Serialize};

use crate::files::fnv1a;

/// The JSONL format version, in the header line.
const VERSION: u32 = 1;

/// What is known about a thread besides its items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    /// The agent's id (`agent::AgentSpec::id`).
    pub agent: String,
    pub folder: PathBuf,
    /// The first prompt's first line, cut to 60 characters.
    pub title: String,
    /// Seconds since the Unix epoch.
    pub created: u64,
    /// The ACP session id, for `session/load`.
    pub session_id: Option<String>,
    /// The session's current mode id.
    pub mode: Option<String>,
    /// The thread's own git worktree (ADR 0016): the folder the agent works in, inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    /// The worktree's first checkpoint: its work is the diff from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_base: Option<String>,
    /// The worktree's checkpoint last applied to the folder (Apply to folder). `None` before
    /// the first Apply, and in files written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_applied: Option<String>,
    /// Pinned threads list first in the Tasks column (ADR 0025).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Archived threads are left out of the Tasks column unless asked for (ADR 0025).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// What the thread works toward; with `keep_going` the next turn starts by itself
    /// until the agent says the goal is met (ADR 0025).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_going: bool,
    /// The thread this one was forked or opened as a side chat from, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// A side chat: a quick question beside `parent`, listed under it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub side: bool,
    /// The conversation a fork or side chat carries: it goes with the first message, once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
    /// The message being written when the thread was last left.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub draft: String,
    /// The automation that started the thread, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation: Option<String>,
    /// Hidden from the Tasks column until then, seconds since the epoch (ADR 0026).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze_until: Option<u64>,
    /// Pinned messages, by item index (ADR 0026).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<usize>,
    /// A turn was running when Atoma Code closed: offer to resume it (ADR 0026).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resume: bool,
    /// The session's cost as its agent last reported it, in millionths, and the currency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<(u64, String)>,
    /// The context in use and the window, as last reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<(u64, u64)>,
    /// Started by another thread's agent (`thread_create`, ADR 0026): listed under `parent`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worker: bool,
    /// A hub's coordinator, with how many workers it may start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<u8>,
    /// The user let this thread's agent see the screen and use the mouse and keyboard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub computer: bool,
}

impl Meta {
    /// Where the agent works: its worktree, or the folder.
    pub fn work_folder(&self) -> &Path {
        self.worktree.as_deref().unwrap_or(&self.folder)
    }

    /// What the worktree's work not yet in the folder is measured from: the last Apply, or
    /// the worktree's base.
    pub fn worktree_from(&self) -> Option<&str> {
        self.worktree_applied
            .as_deref()
            .or(self.worktree_base.as_deref())
    }
}

/// The answer given to a permission request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// The option the user picked, by id.
    Selected(String),
    /// The turn was cancelled first, or the agent went away.
    Cancelled,
}

/// One thing in a turn. Tool calls and plans are kept as ACP sends them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    User {
        text: String,
        /// The attached editor selection, as `path:a-b` (design §4.26).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<String>,
    },
    Agent {
        text: String,
    },
    Thought {
        text: String,
    },
    Tool {
        call: ToolCall,
    },
    Plan {
        plan: Plan,
    },
    Permission {
        tool_call: ToolCallUpdate,
        options: Vec<PermissionOption>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Answer>,
    },
    Error {
        text: String,
    },
    /// The files the turn changed (ADR 0010 decision 8), just before its `TurnEnd`.
    Changes {
        files: Vec<FileChange>,
        /// The checkpoints before and after the turn (ADR 0016), when the folder is in a
        /// git repository; restore uses `before`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        checkpoint: Option<TurnRefs>,
    },
    /// Something AtomaCode explains once, in the transcript (the checkpoint refs).
    Notice {
        text: String,
    },
    /// A card the agent showed with `show_visual` (ADR 0026): Markdown, and choices the user
    /// can click to answer.
    Visual {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        markdown: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        picked: Option<String>,
    },
    /// The turn ended. `stop` is the ACP stop reason, or `None` when the prompt failed (an
    /// `Error` item comes before it).
    TurnEnd {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop: Option<StopReason>,
        /// How long the turn took, in seconds ("Worked for", ADR 0025); `None` in files
        /// written before it was kept.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secs: Option<u64>,
    },
}

/// One file a turn changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    /// What `after` was before each Undo this part, oldest first (ADR 0029): a Ctrl+Z of
    /// one brings the file back to one of these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier: Vec<String>,
    pub path: PathBuf,
    /// The text before the turn's first change to it; `None` when the turn created it.
    pub before: Option<String>,
    /// The text after the turn's last change to it.
    pub after: String,
    /// AtomaCode wrote it for the agent (`fs/write_text_file`), so both texts are exact.
    /// Otherwise the agent wrote it itself and reported a diff in a tool call.
    pub ours: bool,
    /// `Reject file` put it back.
    #[serde(default)]
    pub rejected: bool,
    /// Not UTF-8: no text diff, and restore goes through the checkpoint's bytes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// The turn deleted it (`after` is empty).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// Whether the change is this thread's alone (ADR 0016, amended 2026-11-16): its writes
    /// or tool calls name the file, and no other thread and no save in AtomaCode touched it
    /// during the turn. `Some(false)`: the turn's checkpoints show it changed, but nothing
    /// ties it to this thread alone, so Reject asks first, saying so, and Restore all leaves
    /// it. `None` only in a thread saved before this existed, until [`Thread::load`] fills it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributed: Option<bool>,
    /// Another thread, or the user through AtomaCode, is known to have touched it during the
    /// turn or just after it (ADR 0016, amended 2026-11-16 B6 follow-up). Such a row is never
    /// in Restore all; an unattributed row without it may be, when the user says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
}

/// How long after a turn ends a report of another writer still marks its rows shared: the
/// report may be of a write made before the turn's last checkpoint, heard a frame later.
const LATE: std::time::Duration = std::time::Duration::from_secs(10);

/// Whether `set` holds the [`path_key`] `key`, or a folder above it (a folder the Files tree
/// renamed, moved or deleted).
fn names(set: &HashSet<String>, key: &str) -> bool {
    set.contains(key) || key.match_indices('/').any(|(i, _)| set.contains(&key[..i]))
}

/// `"\r\n"` as `"\n"`: an agent's reported text may not keep the file's line ends.
fn lf(s: &str) -> std::borrow::Cow<'_, str> {
    if s.contains("\r\n") {
        s.replace("\r\n", "\n").into()
    } else {
        s.into()
    }
}

impl FileChange {
    /// The change is this thread's alone: Restore all may put it back.
    pub fn is_own(&self) -> bool {
        self.attributed == Some(true)
    }

    /// Not attributed, but no one else is known to have touched it either (most often a
    /// command the thread ran): Restore all puts it back only when the user asks by name.
    pub fn unclaimed(&self) -> bool {
        !self.is_own() && !self.shared
    }
}

/// A path as attribution compares them: `/` separators, and on Windows no `\\?\` prefix and
/// lower case, since git, the agent and the editor may each spell one file differently.
// shortcut: 8.3 short names and symlinked folders still differ; canonicalize if one shows up.
pub fn path_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        s.trim_start_matches("//?/").to_lowercase()
    } else {
        s
    }
}

/// The files a tool call says it changes: its diffs, and its locations when it is an edit,
/// a delete or a move (a read's locations change nothing).
fn written_paths(call: &ToolCall) -> impl Iterator<Item = &Path> {
    let writes = matches!(
        call.kind,
        ToolKind::Edit | ToolKind::Delete | ToolKind::Move
    );
    let diffs = call.content.iter().filter_map(|c| match c {
        ToolCallContent::Diff(d) => Some(d.path.as_path()),
        _ => None,
    });
    let locations = call
        .locations
        .iter()
        .filter(move |_| writes)
        .map(|l| l.path.as_path());
    diffs.chain(locations)
}

/// The checkpoint commits around a turn (ADR 0016).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnRefs {
    pub before: String,
    pub after: String,
}

/// Shown once per repository, with the turn that made its first checkpoint ref.
pub const CHECKPOINT_NOTICE: &str = "Atoma Code saves a checkpoint of this folder's files \
before and after each turn, as hidden git refs (refs/atomacode/checkpoints/…) in this \
repository. Your branches, index and history aren't touched. Restore and Reject use them. \
Remove them with: git for-each-ref --format=\"delete %(refname)\" refs/atomacode | git update-ref --stdin";

impl Item {
    /// Whether this item can no longer change, so it can be written out.
    fn settled(&self, is_last: bool) -> bool {
        match self {
            Item::User { .. } | Item::Agent { .. } | Item::Thought { .. } => !is_last,
            Item::Tool { call } => matches!(
                call.status,
                ToolCallStatus::Completed | ToolCallStatus::Failed
            ),
            Item::Plan { .. } => false,
            Item::Permission { answer, .. } => answer.is_some(),
            Item::Error { .. }
            | Item::Changes { .. }
            | Item::Notice { .. }
            | Item::Visual { .. }
            | Item::TurnEnd { .. } => true,
        }
    }
}

/// The conversation as Markdown: the messages, and one line per tool call and file change.
/// Thoughts, permissions and notices are left out.
pub fn transcript_text(items: &[Item]) -> String {
    let mut out = String::new();
    for item in items {
        match item {
            Item::User { text, selection } => {
                out += &format!("## User\n\n{text}\n\n");
                if let Some(s) = selection {
                    out += &format!("(with the selection {s})\n\n");
                }
            }
            Item::Agent { text } => out += &format!("## Agent\n\n{text}\n\n"),
            Item::Tool { call } => out += &format!("- Tool: {}\n\n", call.title),
            Item::Changes { files, .. } => {
                for f in files.iter().filter(|f| !f.rejected) {
                    out += &format!("- Changed {}\n", f.path.display());
                }
                out.push('\n');
            }
            Item::Error { text } => out += &format!("- Error: {text}\n\n"),
            Item::Visual { markdown, .. } => out += &format!("{markdown}\n\n"),
            _ => {}
        }
    }
    out
}

/// One JSONL line after the header.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    /// Item `set` now has this state.
    Set { set: usize, item: Box<Item> },
    /// The thread's fields changed (the session id, the mode, the worktree's base).
    Meta { meta: Box<Meta> },
}

#[derive(Serialize, Deserialize)]
struct Header {
    v: u32,
    meta: Meta,
}

/// A thread and its items, plus the file it is kept in.
#[derive(Debug)]
pub struct Thread {
    pub meta: Meta,
    pub items: Vec<Item>,
    /// Where the current turn starts, while one runs.
    turn_start: Option<usize>,
    /// When the current turn started, for "Working for" and the turn's `secs`.
    turn_began: Option<std::time::Instant>,
    /// The running turn's writes made for the agent, for its Changes item.
    writes: Vec<FileChange>,
    /// Files another thread changed, or the user saved in AtomaCode, while this turn ran, by
    /// [`path_key`]: not this thread's alone.
    others: HashSet<String>,
    /// Files this thread wrote or its tool calls named since [`Thread::take_touched`], for
    /// the panel to tell the other threads.
    touched: Vec<PathBuf>,
    /// The last turn's Changes item and when the turn ended, for a report heard late.
    ended: Option<(usize, std::time::Instant)>,
    /// Items changed since they were last written.
    dirty: BTreeSet<usize>,
    meta_dirty: bool,
    /// The file on disk doesn't match `items` index for index (a skipped line, or an item
    /// that was never settled before a crash), so the next flush rewrites it whole.
    rewrite: bool,
    file: Option<PathBuf>,
}

/// `threads/<folder hash>` in the state folder, with the hash `session.rs` uses.
pub fn threads_dir(state: &Path, folder: &Path) -> PathBuf {
    let session = crate::session::session_path(state, folder);
    let key = session
        .file_stem()
        .map(|s| s.to_owned())
        .unwrap_or_default();
    state.join("threads").join(key)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl Thread {
    /// A new, empty thread. Its file is created on the first write; `dir` is `None` for a
    /// thread that is never saved.
    pub fn new(agent: &str, folder: &Path, dir: Option<&Path>) -> Thread {
        let created = now_secs();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        // Time first, so names sort by age; the hash keeps two threads in one second apart.
        let id = format!(
            "{created:012}-{:08x}",
            fnv1a(format!("{agent}{nanos}{}", std::process::id()).as_bytes()) as u32
        );
        Thread {
            file: dir.map(|d| d.join(format!("{id}.jsonl"))),
            meta: Meta {
                id,
                agent: agent.to_owned(),
                folder: folder.to_path_buf(),
                title: String::new(),
                created,
                session_id: None,
                mode: None,
                worktree: None,
                worktree_base: None,
                worktree_applied: None,
                pinned: false,
                archived: false,
                goal: None,
                keep_going: false,
                parent: None,
                side: false,
                seed: None,
                draft: String::new(),
                automation: None,
                snooze_until: None,
                pins: Vec::new(),
                resume: false,
                cost: None,
                context: None,
                worker: false,
                hub: None,
                computer: false,
            },
            items: Vec::new(),
            turn_start: None,
            turn_began: None,
            writes: Vec::new(),
            others: HashSet::new(),
            touched: Vec::new(),
            ended: None,
            dirty: BTreeSet::new(),
            meta_dirty: true,
            rewrite: false,
        }
    }

    /// Reads a thread back. Lines that don't parse are skipped: a torn last line is what a
    /// crash during a write leaves. Items are written once settled, so a crash can also leave
    /// a gap (a tool call that never finished); the items around it are kept. Returns the
    /// thread and how many lines were skipped.
    pub fn load(path: &Path) -> Result<(Thread, usize), String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut lines = text.lines();
        let header: Header = lines
            .next()
            .and_then(|l| serde_json::from_str(l).ok())
            .ok_or("the first line is not a thread header")?;
        if header.v != VERSION {
            return Err(format!("unknown thread format version {}", header.v));
        }
        let mut meta = header.meta;
        let mut by_index = std::collections::BTreeMap::new();
        let mut skipped = 0;
        for line in lines.filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<Line>(line) {
                Ok(Line::Set { set, item }) => {
                    by_index.insert(set, *item);
                }
                Ok(Line::Meta { meta: m }) => meta = *m,
                Err(_) => skipped += 1,
            }
        }
        let gaps = by_index.keys().enumerate().any(|(i, &k)| i != k);
        let mut items: Vec<Item> = by_index.into_values().collect();
        // Saved before attribution: AtomaCode's own writes, and every row of a turn without
        // checkpoints (only reported changes), were the thread's; other rows can't be told.
        for item in &mut items {
            if let Item::Changes { files, checkpoint } = item {
                for f in files.iter_mut().filter(|f| f.attributed.is_none()) {
                    f.attributed = Some(f.ours || checkpoint.is_none());
                }
            }
        }
        Ok((
            Thread {
                meta,
                items,
                turn_start: None,
                turn_began: None,
                writes: Vec::new(),
                others: HashSet::new(),
                touched: Vec::new(),
                ended: None,
                dirty: BTreeSet::new(),
                meta_dirty: false,
                rewrite: gaps || skipped > 0,
                file: Some(path.to_path_buf()),
            },
            skipped,
        ))
    }

    /// The saved threads in `dir`, newest first, as (path, meta). Unreadable files are left
    /// out.
    pub fn list(dir: &Path) -> Vec<(PathBuf, Meta)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out: Vec<(PathBuf, Meta)> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .filter_map(|p| Thread::load(&p).ok().map(|(t, _)| (p, t.meta)))
            .collect();
        out.sort_by(|a, b| b.1.id.cmp(&a.1.id));
        out
    }

    /// Changes the thread's fields (rename, pin, archive, goal, draft); written on the next
    /// flush.
    pub fn edit_meta(&mut self, f: impl FnOnce(&mut Meta)) {
        let before = self.meta.clone();
        f(&mut self.meta);
        if self.meta != before {
            self.meta_dirty = true;
        }
    }

    /// When the running turn started.
    pub fn turn_began(&self) -> Option<std::time::Instant> {
        self.turn_began
    }

    /// A new thread holding this one's items before `upto` (a fork, or a side chat with
    /// `upto` the item count). The agent's session isn't copied, so the conversation goes
    /// with the new thread's first message as its seed (ADR 0025: ACP has no fork).
    pub fn fork(&self, upto: usize, dir: Option<&Path>, side: bool) -> Thread {
        let upto = upto.min(self.items.len());
        let mut t = Thread::new(&self.meta.agent, &self.meta.folder, dir);
        t.items = self.items[..upto].to_vec();
        // A turn cut in the middle ends where the fork does.
        if t.items.iter().rposition(|i| matches!(i, Item::User { .. }))
            > t.items
                .iter()
                .rposition(|i| matches!(i, Item::TurnEnd { .. }))
        {
            t.items.push(Item::TurnEnd {
                stop: Some(StopReason::Cancelled),
                secs: None,
            });
        }
        let what = if side { "Side chat" } else { "Fork" };
        let title = if self.meta.title.is_empty() {
            "New thread"
        } else {
            &self.meta.title
        };
        t.items.push(Item::Notice {
            text: format!(
                "{what} of “{title}”. The agent starts a new session: the conversation \
                 above goes with your first message."
            ),
        });
        t.dirty = (0..t.items.len()).collect();
        t.meta.title = if side {
            String::new()
        } else {
            format!("{title} (fork)").chars().take(60).collect()
        };
        t.meta.parent = Some(self.meta.id.clone());
        t.meta.side = side;
        t.meta.seed = Some(transcript_text(&self.items[..upto]));
        t
    }

    /// A card from `show_visual`, in the running turn.
    pub fn add_visual(&mut self, title: Option<String>, markdown: String, choices: Vec<String>) {
        self.push(Item::Visual {
            title,
            markdown,
            choices,
            picked: None,
        });
    }

    /// A line of the computer-use log, in the running turn.
    pub fn note_action(&mut self, text: String) {
        self.push(Item::Notice { text });
    }

    /// The user picked `choice` on the card at item `index`.
    pub fn pick(&mut self, index: usize, choice: &str) {
        if let Some(Item::Visual { picked, .. }) = self.items.get_mut(index) {
            *picked = Some(choice.to_owned());
            self.dirty.insert(index);
        }
    }

    /// Every message's text, lowercase, for the Tasks column's search (ADR 0026).
    pub fn search_text(&self) -> String {
        let mut out = self.meta.title.to_lowercase();
        for i in &self.items {
            if let Item::User { text, .. } | Item::Agent { text } = i {
                out.push(' ');
                out.push_str(&text.to_lowercase());
            }
        }
        out
    }

    /// The thread as Markdown (`Export…`, ADR 0025).
    pub fn markdown(&self) -> String {
        let title = if self.meta.title.is_empty() {
            "New thread"
        } else {
            &self.meta.title
        };
        format!(
            "# {title}\n\nAgent: {}\n\n{}",
            self.meta.agent,
            transcript_text(&self.items)
        )
    }

    /// The file the thread is kept in.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    pub fn is_turn_running(&self) -> bool {
        self.turn_start.is_some()
    }

    fn push(&mut self, item: Item) -> usize {
        self.items.push(item);
        let i = self.items.len() - 1;
        self.dirty.insert(i);
        i
    }

    /// Starts a turn with the user's message.
    pub fn begin_turn(&mut self, text: &str, selection: Option<String>) {
        if self.meta.title.is_empty() {
            let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            self.meta.title = first.trim().chars().take(60).collect();
            self.meta_dirty = true;
        }
        let i = self.push(Item::User {
            text: text.to_owned(),
            selection,
        });
        self.turn_start = Some(i);
        self.turn_began = Some(std::time::Instant::now());
        self.writes.clear();
        self.others.clear();
        self.ended = None;
    }

    /// Another thread changed `path`, or the user wrote it in AtomaCode: while a turn runs,
    /// the file is no longer this turn's alone. Heard within [`LATE`] of the turn's end, the
    /// write may be in its checkpoint, so its rows of that file become shared.
    pub fn touched_by_other(&mut self, path: &Path) {
        let key = path_key(path);
        if self.is_turn_running() {
            self.others.insert(key);
            return;
        }
        let Some((i, at)) = self.ended else { return };
        if at.elapsed() > LATE {
            return;
        }
        if let Some(Item::Changes { files, .. }) = self.items.get_mut(i) {
            let hit = HashSet::from([key]);
            for f in files
                .iter_mut()
                .filter(|f| !f.rejected && names(&hit, &path_key(&f.path)))
            {
                f.attributed = Some(false);
                f.shared = true;
                self.dirty.insert(i);
            }
        }
    }

    /// The files this thread wrote or its tool calls named since the last call.
    pub fn take_touched(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.touched)
    }

    /// The files the running turn's own writes and tool calls name, by [`path_key`].
    fn own_paths(&self, writes: &[FileChange]) -> HashSet<String> {
        let from = self
            .turn_start
            .unwrap_or(self.items.len())
            .min(self.items.len());
        let calls = self.items[from..].iter().filter_map(|i| match i {
            Item::Tool { call } => Some(call),
            _ => None,
        });
        writes
            .iter()
            .map(|w| path_key(&w.path))
            .chain(calls.flat_map(written_paths).map(path_key))
            .collect()
    }

    /// Ends the running turn. An error is recorded as an `Error` item first, then the
    /// files the turn changed as a `Changes` item: from the turn's checkpoints when there
    /// are any (ADR 0016: they catch writes from shells too), else from what the agent wrote
    /// through AtomaCode and reported.
    pub fn end_turn(
        &mut self,
        result: Result<StopReason, String>,
        turn: Option<crate::checkpoint::Turn>,
    ) {
        let stop = match result {
            Ok(s) => Some(s),
            Err(e) => {
                self.push(Item::Error { text: e });
                None
            }
        };
        let (files, checkpoint) = match turn {
            Some(t) => {
                if t.first {
                    self.push(Item::Notice {
                        text: CHECKPOINT_NOTICE.to_owned(),
                    });
                }
                let refs = TurnRefs {
                    before: t.before.clone(),
                    after: t.after.clone(),
                };
                (self.checkpoint_changes(t), Some(refs))
            }
            None => (self.turn_changes(), None),
        };
        self.ended = (!files.is_empty()).then(|| {
            (
                self.push(Item::Changes { files, checkpoint }),
                std::time::Instant::now(),
            )
        });
        let secs = self.turn_began.take().map(|t| t.elapsed().as_secs());
        self.push(Item::TurnEnd { stop, secs });
        self.turn_start = None;
    }

    /// The checkpoint diff as Changes rows; a file AtomaCode wrote for the agent is `ours`.
    /// The diff holds every writer's changes, so a file only other threads or the user
    /// touched is left out, and one that nothing ties to this thread alone (a shell command,
    /// another program, or this thread and another actor both) is listed unattributed. So is
    /// one whose last text from this thread (AtomaCode's write, or a reported diff of the
    /// whole file) isn't what the checkpoint holds: something else wrote over it.
    fn checkpoint_changes(&mut self, t: crate::checkpoint::Turn) -> Vec<FileChange> {
        let writes = std::mem::take(&mut self.writes);
        let own = self.own_paths(&writes);
        let from = self.turn_start.unwrap_or(self.items.len());
        // Each file's last reported diff in the turn.
        let mut diffs = std::collections::HashMap::new();
        for item in &self.items[from.min(self.items.len())..] {
            if let Item::Tool { call } = item {
                for c in &call.content {
                    if let ToolCallContent::Diff(d) = c {
                        diffs.insert(path_key(&d.path), d);
                    }
                }
            }
        }
        t.files
            .into_iter()
            .filter_map(|f| {
                let key = path_key(&f.path);
                let mine = own.contains(&key);
                let shared = names(&self.others, &key);
                if shared && !mine {
                    return None;
                }
                let as_text = |b: &Option<Vec<u8>>| match b {
                    None => Some(None),
                    Some(b) => String::from_utf8(b.clone()).ok().map(Some),
                };
                let (before, after) = (as_text(&f.before), as_text(&f.after));
                let binary = before.is_none() || after.is_none();
                let ours = writes.iter().find(|w| path_key(&w.path) == key);
                let now = after.as_ref().and_then(|a| a.as_deref());
                let overwritten = match (ours, diffs.get(&key)) {
                    (Some(w), _) => f.after.as_deref() != Some(w.after.as_bytes()),
                    // No old text (a new file, or a whole write), or the whole old file.
                    (None, Some(d))
                        if d.old_text.is_none()
                            || d.old_text.as_deref().map(str::as_bytes) == f.before.as_deref() =>
                    {
                        now.map(lf) != Some(lf(&d.new_text))
                    }
                    _ => false,
                };
                Some(FileChange {
                    earlier: Vec::new(),
                    ours: ours.is_some(),
                    deleted: f.after.is_none(),
                    before: before.flatten(),
                    after: after.flatten().unwrap_or_default(),
                    path: f.path,
                    rejected: false,
                    binary,
                    attributed: Some(mine && !shared && !overwritten),
                    shared,
                })
            })
            .collect()
    }

    /// AtomaCode wrote `after` to `path` for the agent; `before` is what was there (`None`:
    /// no file).
    pub fn record_write(&mut self, path: &Path, before: Option<String>, after: &str) {
        self.touched.push(path.to_path_buf());
        match self.writes.iter_mut().find(|c| c.path == path) {
            Some(c) => c.after = after.to_owned(),
            None => self.writes.push(FileChange {
                earlier: Vec::new(),
                path: path.to_path_buf(),
                before,
                after: after.to_owned(),
                ours: true,
                rejected: false,
                binary: false,
                deleted: false,
                attributed: Some(true),
                shared: false,
            }),
        }
    }

    /// The running turn's changed files: AtomaCode's own writes, then the diffs the agent
    /// reported in its tool calls for files it wrote itself. A file changed several times
    /// keeps its first `before` and its last `after`; a change back to the same text is
    /// dropped.
    fn turn_changes(&mut self) -> Vec<FileChange> {
        let mut files = std::mem::take(&mut self.writes);
        let from = self.turn_start.unwrap_or(self.items.len());
        for item in &self.items[from.min(self.items.len())..] {
            let Item::Tool { call } = item else { continue };
            for c in &call.content {
                let ToolCallContent::Diff(d) = c else {
                    continue;
                };
                match files.iter_mut().find(|f| f.path == d.path) {
                    Some(f) if f.ours => {}
                    Some(f) => f.after = d.new_text.clone(),
                    None => files.push(FileChange {
                        earlier: Vec::new(),
                        path: d.path.clone(),
                        before: d.old_text.clone(),
                        after: d.new_text.clone(),
                        ours: false,
                        rejected: false,
                        binary: false,
                        deleted: false,
                        attributed: Some(true),
                        shared: false,
                    }),
                }
            }
        }
        files.retain(|f| f.before.as_deref() != Some(f.after.as_str()));
        for f in &mut files {
            f.shared = names(&self.others, &path_key(&f.path));
            f.attributed = Some(!f.shared);
        }
        files
    }

    /// File `file` of the `Changes` item at `index` now holds `after` (a hunk was rejected).
    pub fn set_after(&mut self, index: usize, file: usize, after: String) {
        if let Some(Item::Changes { files, .. }) = self.items.get_mut(index)
            && let Some(f) = files.get_mut(file)
        {
            let old = std::mem::replace(&mut f.after, after);
            f.earlier.push(old);
            if f.earlier.len() > 8 {
                f.earlier.remove(0);
            }
            self.dirty.insert(index);
        }
    }

    /// The file holds `earlier[k]` again (an undo of a reject): that is its `after` now, and
    /// it isn't rejected.
    pub fn restore_after(&mut self, index: usize, file: usize, k: usize) {
        if let Some(Item::Changes { files, .. }) = self.items.get_mut(index)
            && let Some(f) = files.get_mut(file)
            && k < f.earlier.len()
        {
            f.after = f.earlier[k].clone();
            f.earlier.truncate(k);
            f.rejected = false;
            self.dirty.insert(index);
        }
    }

    /// Sets the thread's worktree (ADR 0016), or clears it once it is removed.
    pub fn set_worktree(&mut self, worktree: Option<(PathBuf, String)>) {
        (self.meta.worktree, self.meta.worktree_base) = match worktree {
            Some((w, b)) => (Some(w), Some(b)),
            None => (None, None),
        };
        self.meta.worktree_applied = None;
        self.meta_dirty = true;
    }

    /// The worktree's checkpoint `commit` was applied to the folder: the next Apply and
    /// Remove measure from it (ADR 0016, amended 2026-11-16).
    pub fn set_applied(&mut self, commit: String) {
        self.meta.worktree_applied = Some(commit);
        self.meta_dirty = true;
    }

    /// Marks file `file` of the `Changes` item at `index` as rejected.
    pub fn reject(&mut self, index: usize, file: usize) {
        if let Some(Item::Changes { files, .. }) = self.items.get_mut(index)
            && let Some(f) = files.get_mut(file)
        {
            f.rejected = true;
            self.dirty.insert(index);
        }
    }

    pub fn set_session(&mut self, session_id: &str, mode: Option<String>) {
        self.meta.session_id = Some(session_id.to_owned());
        self.meta.mode = mode;
        self.meta_dirty = true;
    }

    pub fn set_mode(&mut self, mode: &str) {
        self.meta.mode = Some(mode.to_owned());
        self.meta_dirty = true;
    }

    /// Adds a pending permission request and returns its item index.
    pub fn ask(&mut self, tool_call: ToolCallUpdate, options: Vec<PermissionOption>) -> usize {
        self.push(Item::Permission {
            tool_call,
            options,
            answer: None,
        })
    }

    pub fn answer(&mut self, index: usize, answer: Answer) {
        if let Some(Item::Permission { answer: a, .. }) = self.items.get_mut(index) {
            *a = Some(answer);
            self.dirty.insert(index);
        }
    }

    pub fn error(&mut self, text: String) {
        self.push(Item::Error { text });
    }

    /// Applies one ACP `session/update`. Updates the M5 panel doesn't show are ignored
    /// (ADR 0010 decision 5).
    pub fn apply(&mut self, update: SessionUpdate) {
        match update {
            SessionUpdate::AgentMessageChunk(c) => self.append_text(c.content, TextKind::Agent),
            SessionUpdate::AgentThoughtChunk(c) => self.append_text(c.content, TextKind::Thought),
            // Only sent while `session/load` replays a past session.
            SessionUpdate::UserMessageChunk(c) => self.append_text(c.content, TextKind::User),
            SessionUpdate::ToolCall(call) => {
                let i = match self.tool_index(&call.tool_call_id.0) {
                    Some(i) => {
                        self.items[i] = Item::Tool { call };
                        self.dirty.insert(i);
                        i
                    }
                    None => self.push(Item::Tool { call }),
                };
                self.note_written(i);
            }
            SessionUpdate::ToolCallUpdate(u) => {
                let i = self.update_tool(u);
                self.note_written(i);
            }
            SessionUpdate::Plan(plan) => {
                let from = self.turn_start.unwrap_or(0);
                let found = (from..self.items.len())
                    .rev()
                    .find(|&i| matches!(self.items[i], Item::Plan { .. }));
                match found {
                    Some(i) => {
                        self.items[i] = Item::Plan { plan };
                        self.dirty.insert(i);
                    }
                    None => {
                        self.push(Item::Plan { plan });
                    }
                }
            }
            SessionUpdate::CurrentModeUpdate(m) => self.set_mode(&m.current_mode_id.0),
            _ => {}
        }
    }

    fn tool_index(&self, id: &str) -> Option<usize> {
        self.items
            .iter()
            .rposition(|it| matches!(it, Item::Tool { call } if &*call.tool_call_id.0 == id))
    }

    /// Applies a tool call's update; returns the call's item index.
    fn update_tool(&mut self, u: ToolCallUpdate) -> usize {
        match self.tool_index(&u.tool_call_id.0) {
            Some(i) => {
                if let Item::Tool { call } = &mut self.items[i] {
                    call.update(u.fields);
                }
                self.dirty.insert(i);
                i
            }
            None => {
                // An update for a call never announced: start it from the update.
                let title = u.fields.title.clone().unwrap_or_else(|| "Tool call".into());
                let mut call = ToolCall::new(u.tool_call_id, title);
                call.update(u.fields);
                self.push(Item::Tool { call })
            }
        }
    }

    /// The files tool call `i` says it changes go out to the other threads.
    fn note_written(&mut self, i: usize) {
        if let Some(Item::Tool { call }) = self.items.get(i) {
            self.touched
                .extend(written_paths(call).map(Path::to_path_buf));
        }
    }

    fn append_text(&mut self, block: ContentBlock, kind: TextKind) {
        let text = match block {
            ContentBlock::Text(t) => t.text,
            ContentBlock::ResourceLink(l) => format!("[{}]({})", l.name, l.uri),
            ContentBlock::Image(_) => "[image]".into(),
            _ => return,
        };
        let last = self.items.len().checked_sub(1);
        let same = match (last.map(|i| &mut self.items[i]), kind) {
            (Some(Item::Agent { text: t }), TextKind::Agent)
            | (Some(Item::Thought { text: t }), TextKind::Thought)
            | (Some(Item::User { text: t, .. }), TextKind::User) => {
                t.push_str(&text);
                true
            }
            _ => false,
        };
        if same {
            self.dirty.extend(last);
        } else {
            self.push(match kind {
                TextKind::Agent => Item::Agent { text },
                TextKind::Thought => Item::Thought { text },
                TextKind::User => Item::User {
                    text,
                    selection: None,
                },
            });
        }
    }

    /// Writes the settled items that changed, or every changed item when no turn runs. A
    /// thread with no items is not written. Errors are returned for the AtomaCode channel.
    // shortcut: appends on the UI thread; move to the session writer thread if a profile
    // shows a frame spent here.
    pub fn flush(&mut self) -> Result<(), String> {
        let Some(path) = self.file.clone() else {
            self.dirty.clear();
            return Ok(());
        };
        if self.items.is_empty() {
            return Ok(());
        }
        let line = |l: &Line| serde_json::to_string(l).map_err(|e| e.to_string());
        if self.rewrite {
            let header = Header {
                v: VERSION,
                meta: self.meta.clone(),
            };
            let mut out = serde_json::to_string(&header).map_err(|e| e.to_string())? + "\n";
            for (i, item) in self.items.iter().enumerate() {
                out += &line(&Line::Set {
                    set: i,
                    item: Box::new(item.clone()),
                })?;
                out.push('\n');
            }
            crate::files::write_atomic(&path, out.as_bytes())
                .map_err(|e| format!("Couldn't save the thread {}: {e}", path.display()))?;
            self.rewrite = false;
            self.dirty.clear();
            self.meta_dirty = false;
            return Ok(());
        }
        let all = self.turn_start.is_none();
        let last = self.items.len() - 1;
        let ready: Vec<usize> = self
            .dirty
            .iter()
            .copied()
            .filter(|&i| all || self.items[i].settled(i == last))
            .collect();
        if ready.is_empty() && !self.meta_dirty {
            return Ok(());
        }
        let mut out = String::new();
        let new_file = !path.exists();
        if new_file {
            let header = Header {
                v: VERSION,
                meta: self.meta.clone(),
            };
            out.push_str(&serde_json::to_string(&header).map_err(|e| e.to_string())?);
            out.push('\n');
        } else if self.meta_dirty {
            out += &line(&Line::Meta {
                meta: Box::new(self.meta.clone()),
            })?;
            out.push('\n');
        }
        for &i in &ready {
            out += &line(&Line::Set {
                set: i,
                item: Box::new(self.items[i].clone()),
            })?;
            out.push('\n');
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("Couldn't save the thread {}: {e}", path.display()))?;
        f.write_all(out.as_bytes())
            .map_err(|e| format!("Couldn't save the thread {}: {e}", path.display()))?;
        for i in ready {
            self.dirty.remove(&i);
        }
        self.meta_dirty = false;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum TextKind {
    Agent,
    Thought,
    User,
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_client_protocol::v1::schema::{
        ContentChunk, Diff, PermissionOptionKind, PlanEntry, PlanEntryPriority, PlanEntryStatus,
        TextContent, ToolCallContent, ToolCallUpdateFields, ToolKind,
    };

    fn chunk(t: &str) -> ContentChunk {
        ContentChunk::new(ContentBlock::Text(TextContent::new(t)))
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("atomacode-thread-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A turn with every kind of item.
    fn sample(t: &mut Thread) {
        t.begin_turn("Fix the bug\nin Main", Some("Main.luau:3-4".into()));
        t.apply(SessionUpdate::AgentThoughtChunk(chunk("Look")));
        t.apply(SessionUpdate::AgentThoughtChunk(chunk("ing")));
        t.apply(SessionUpdate::AgentMessageChunk(chunk("I'll ")));
        t.apply(SessionUpdate::AgentMessageChunk(chunk("edit it.")));
        let mut call = ToolCall::new("t1", "Edit Main.luau");
        call.kind = ToolKind::Edit;
        t.apply(SessionUpdate::ToolCall(call));
        let opts = vec![
            PermissionOption::new("a", "Allow", PermissionOptionKind::AllowOnce),
            PermissionOption::new("r", "Reject", PermissionOptionKind::RejectOnce),
        ];
        let p = t.ask(ToolCallUpdate::new("t1", ToolCallUpdateFields::new()), opts);
        t.answer(p, Answer::Selected("a".into()));
        let diff = Diff::new("/p/Main.luau", "new\n").old_text("old\n".to_string());
        t.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
            "t1",
            ToolCallUpdateFields::new()
                .status(ToolCallStatus::Completed)
                .content(vec![ToolCallContent::Diff(diff)]),
        )));
        let entry = |s| PlanEntry::new("step", PlanEntryPriority::High, s);
        t.apply(SessionUpdate::Plan(Plan::new(vec![entry(
            PlanEntryStatus::InProgress,
        )])));
        t.apply(SessionUpdate::Plan(Plan::new(vec![entry(
            PlanEntryStatus::Completed,
        )])));
        t.apply(SessionUpdate::AgentMessageChunk(chunk("Done.")));
        t.end_turn(Ok(StopReason::EndTurn), None);
    }

    #[test]
    fn threads_live_next_to_the_folder_session() {
        let state = Path::new("/state");
        let folder = Path::new("/projects/castle");
        let session = crate::session::session_path(state, folder);
        let dir = threads_dir(state, folder);
        assert_eq!(dir.parent(), Some(state.join("threads").as_path()));
        assert_eq!(dir.file_name(), session.file_stem());
    }

    #[test]
    fn updates_build_items() {
        let mut t = Thread::new("claude", Path::new("/p"), None);
        sample(&mut t);
        assert_eq!(t.meta.title, "Fix the bug");
        let kinds: Vec<_> = t
            .items
            .iter()
            .map(|i| match i {
                Item::User { .. } => "user",
                Item::Agent { .. } => "agent",
                Item::Thought { .. } => "thought",
                Item::Tool { .. } => "tool",
                Item::Plan { .. } => "plan",
                Item::Permission { .. } => "permission",
                Item::Error { .. } => "error",
                Item::Changes { .. } => "changes",
                Item::Notice { .. } => "notice",
                Item::Visual { .. } => "visual",
                Item::TurnEnd { .. } => "end",
            })
            .collect();
        // Chunks merge; the second plan replaces the first; the tool call's diff becomes the
        // turn's Changes.
        assert_eq!(
            kinds,
            [
                "user",
                "thought",
                "agent",
                "tool",
                "permission",
                "plan",
                "agent",
                "changes",
                "end"
            ]
        );
        assert_eq!(
            t.items[1],
            Item::Thought {
                text: "Looking".into()
            }
        );
        let Item::Tool { call } = &t.items[3] else {
            panic!()
        };
        assert_eq!(call.status, ToolCallStatus::Completed);
        assert_eq!(call.content.len(), 1);
        let Item::Plan { plan } = &t.items[5] else {
            panic!()
        };
        assert_eq!(plan.entries[0].status, PlanEntryStatus::Completed);
        assert!(!t.is_turn_running());
    }

    #[test]
    fn a_turn_lists_the_files_it_changed() {
        let dir = temp_dir("changes");
        let mut t = Thread::new("gemini", Path::new("/p"), Some(&dir));
        t.begin_turn("go", None);
        let (a, b, c, d) = (
            PathBuf::from("/p/a.luau"),
            PathBuf::from("/p/b.luau"),
            PathBuf::from("/p/c.luau"),
            PathBuf::from("/p/d.luau"),
        );
        // Two writes to a.luau keep the first before and the last after.
        t.record_write(&a, Some("1\n".into()), "2\n");
        t.record_write(&a, Some("2\n".into()), "3\n");
        // A new file, written by AtomaCode.
        t.record_write(&b, None, "new\n");
        // The agent reports a.luau too (ours wins), c.luau it wrote itself, and d.luau back to
        // the same text (dropped).
        let mut call = ToolCall::new("t1", "Edit");
        call.content = vec![
            ToolCallContent::Diff(Diff::new(a.clone(), "x\n").old_text("y\n".to_string())),
            ToolCallContent::Diff(Diff::new(c.clone(), "c2\n").old_text("c1\n".to_string())),
            ToolCallContent::Diff(Diff::new(d.clone(), "same\n").old_text("same\n".to_string())),
        ];
        t.apply(SessionUpdate::ToolCall(call));
        t.end_turn(Ok(StopReason::EndTurn), None);
        let n = t.items.len();
        assert!(matches!(
            t.items[n - 1],
            Item::TurnEnd {
                stop: Some(StopReason::EndTurn),
                ..
            }
        ));
        let Item::Changes { files, .. } = &t.items[n - 2] else {
            panic!("{:?}", t.items[n - 2])
        };
        let got: Vec<_> = files
            .iter()
            .map(|f| (f.path.clone(), f.before.clone(), f.after.clone(), f.ours))
            .collect();
        assert_eq!(
            got,
            [
                (a, Some("1\n".into()), "3\n".into(), true),
                (b, None, "new\n".into(), true),
                (c, Some("c1\n".into()), "c2\n".into(), false),
            ]
        );
        t.reject(n - 2, 1);
        t.flush().unwrap();
        let (back, _) = Thread::load(&dir.join(format!("{}.jsonl", t.meta.id))).unwrap();
        assert!(matches!(&back.items[n - 2], Item::Changes { files, .. } if files[1].rejected));
        // The next turn starts with no writes, and a turn with no changes has no item.
        t.begin_turn("again", None);
        t.end_turn(Ok(StopReason::EndTurn), None);
        assert!(!matches!(t.items[t.items.len() - 2], Item::Changes { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ADR 0016, amended 2026-11-16: the checkpoint diff holds every writer's changes. A row
    /// is this thread's alone when its own writes or edit tool calls name the file and no one
    /// else touched it; a file only others touched is left out; the rest are unattributed.
    #[test]
    fn checkpoint_rows_are_attributed_to_the_thread() {
        use crate::checkpoint::{FileDiff, Turn};
        use agent_client_protocol::v1::schema::ToolCallLocation;
        let p = |n: &str| PathBuf::from(format!("/p/{n}"));
        let mut t = Thread::new("claude", Path::new("/p"), None);
        // Outside a turn, nothing is recorded.
        t.touched_by_other(&p("a.luau"));
        t.begin_turn("go", None);
        // Every file holds "new\n" at the turn's end.
        t.record_write(&p("a.luau"), Some("a1\n".into()), "new\n");
        // Something else wrote over this one after AtomaCode wrote it for the thread.
        t.record_write(&p("w.luau"), Some("old\n".into()), "w2\n");
        let mut edit = ToolCall::new("t1", "Edit");
        edit.kind = ToolKind::Edit;
        edit.content = vec![
            ToolCallContent::Diff(Diff::new(p("b.luau"), "b2\n").old_text("b1\n".to_string())),
            // Whole-file diffs: one the file still holds (line ends aside), one it doesn't.
            ToolCallContent::Diff(Diff::new(p("e.luau"), "new\r\n").old_text("old\n".to_string())),
            ToolCallContent::Diff(Diff::new(p("d.luau"), "d2\n")),
        ];
        edit.locations = vec![ToolCallLocation::new(p("m.luau"))];
        t.apply(SessionUpdate::ToolCall(edit));
        // A read's location changes nothing.
        let mut read = ToolCall::new("t2", "Read");
        read.kind = ToolKind::Read;
        read.locations = vec![ToolCallLocation::new(p("r.luau"))];
        t.apply(SessionUpdate::ToolCall(read));
        let mut told = t.take_touched();
        told.sort();
        assert_eq!(
            told,
            ["a.luau", "b.luau", "d.luau", "e.luau", "m.luau", "w.luau"].map(p)
        );
        assert!(t.take_touched().is_empty());
        // Another thread wrote o.luau, and b.luau too; the user renamed the folder dir.
        t.touched_by_other(&p("o.luau"));
        t.touched_by_other(&p("b.luau"));
        t.touched_by_other(&p("dir"));
        let diff = |n: &str, before: Option<&str>| FileDiff {
            path: p(n),
            before: before.map(|b| b.as_bytes().to_vec()),
            after: Some(b"new\n".to_vec()),
        };
        let files = [
            "a.luau",
            "b.luau",
            "d.luau",
            "dir/f.luau",
            "e.luau",
            "m.luau",
            "o.luau",
            "r.luau",
            "shell.out",
            "w.luau",
        ]
        .map(|n| diff(n, (n != "shell.out").then_some("old\n")))
        .to_vec();
        let turn = Turn {
            before: "b".into(),
            after: "a".into(),
            files,
            first: false,
        };
        t.end_turn(Ok(StopReason::EndTurn), Some(turn));
        let Item::Changes { files, .. } = &t.items[t.items.len() - 2] else {
            panic!()
        };
        let got: Vec<_> = files
            .iter()
            .map(|f| {
                let name = f.path.file_name().unwrap().to_string_lossy().into_owned();
                (name, f.is_own(), f.ours, f.shared)
            })
            .collect();
        let row = |n: &str, own, ours, shared| (n.to_owned(), own, ours, shared);
        assert_eq!(
            got,
            [
                row("a.luau", true, true, false),
                row("b.luau", false, false, true),
                row("d.luau", false, false, false),
                row("e.luau", true, false, false),
                row("m.luau", true, false, false),
                row("r.luau", false, false, false),
                row("shell.out", false, false, false),
                row("w.luau", false, true, false),
            ]
        );
        // Another thread's report of a.luau heard just after the turn: it is shared now.
        let n = t.items.len() - 2;
        t.dirty.clear();
        t.touched_by_other(&p("a.luau"));
        let Item::Changes { files, .. } = &t.items[n] else {
            panic!()
        };
        assert!(!files[0].is_own() && files[0].shared);
        assert!(t.dirty.contains(&n));
        // Once that is long ago, a report changes nothing.
        t.ended = t.ended.map(|(i, at)| (i, at - LATE - LATE));
        t.touched_by_other(&p("m.luau"));
        let Item::Changes { files, .. } = &t.items[n] else {
            panic!()
        };
        assert!(files[4].is_own());
        // The next turn starts with no one else's files.
        t.begin_turn("again", None);
        assert!(t.others.is_empty() && t.ended.is_none());
    }

    /// A thread saved before attribution: AtomaCode's own writes, and every row of a turn
    /// without checkpoints, were the thread's; other checkpoint rows can't be told.
    #[test]
    fn rows_saved_before_attribution_load_conservatively() {
        use crate::checkpoint::{FileDiff, Turn};
        let dir = temp_dir("legacy");
        let mut t = Thread::new("claude", Path::new("/p"), Some(&dir));
        let (ours, shell) = (PathBuf::from("/p/ours.luau"), PathBuf::from("/p/shell.out"));
        t.begin_turn("checkpointed", None);
        t.record_write(&ours, Some("1\n".into()), "2\n");
        let files = [&ours, &shell]
            .map(|path| FileDiff {
                path: path.clone(),
                before: Some(b"1\n".to_vec()),
                after: Some(b"2\n".to_vec()),
            })
            .to_vec();
        let turn = Turn {
            before: "b".into(),
            after: "a".into(),
            files,
            first: false,
        };
        t.end_turn(Ok(StopReason::EndTurn), Some(turn));
        t.begin_turn("reported", None);
        let mut call = ToolCall::new("t1", "Edit");
        call.content = vec![ToolCallContent::Diff(
            Diff::new(PathBuf::from("/p/r.luau"), "y\n").old_text("x\n".to_string()),
        )];
        t.apply(SessionUpdate::ToolCall(call));
        t.end_turn(Ok(StopReason::EndTurn), None);
        t.flush().unwrap();
        let path = dir.join(format!("{}.jsonl", t.meta.id));
        let old = std::fs::read_to_string(&path)
            .unwrap()
            .replace(r#","attributed":true"#, "")
            .replace(r#","attributed":false"#, "");
        assert!(!old.contains("attributed"));
        std::fs::write(&path, old).unwrap();
        let (back, _) = Thread::load(&path).unwrap();
        let own: Vec<Vec<bool>> = back
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Changes { files, .. } => Some(files.iter().map(FileChange::is_own).collect()),
                _ => None,
            })
            .collect();
        assert_eq!(own, [vec![true, false], vec![true]]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_keys_ignore_how_a_path_is_spelled() {
        assert_eq!(
            path_key(Path::new("/p/sub/a.luau")),
            path_key(&Path::new("/p").join("sub/a.luau"))
        );
        if cfg!(windows) {
            assert_eq!(
                path_key(Path::new(r"\\?\C:\Work\Sub\a.luau")),
                path_key(Path::new("c:/work/sub\\A.luau"))
            );
        }
    }

    #[test]
    fn a_failed_prompt_ends_the_turn_with_an_error() {
        let mut t = Thread::new("codex", Path::new("/p"), None);
        t.begin_turn("hi", None);
        t.end_turn(Err("Authentication required".into()), None);
        assert_eq!(
            t.items[1..],
            [
                Item::Error {
                    text: "Authentication required".into()
                },
                Item::TurnEnd {
                    stop: None,
                    secs: Some(0)
                }
            ]
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_dir("roundtrip");
        let mut t = Thread::new("claude", Path::new("/p"), Some(&dir));
        t.set_session("sess-1", Some("default".into()));
        t.begin_turn("Fix the bug", None);
        // Mid-turn, only settled items are written.
        t.apply(SessionUpdate::AgentMessageChunk(chunk("partial")));
        t.flush().unwrap();
        sample(&mut t);
        t.flush().unwrap();
        let path = dir.join(format!("{}.jsonl", t.meta.id));
        let (back, skipped) = Thread::load(&path).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(back.meta, t.meta);
        assert_eq!(back.items, t.items);
        assert_eq!(Thread::list(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// ADR 0016, amended 2026-11-16: the snapshot last applied from a worktree is kept, and a
    /// file from before it was (no `worktree_applied`) measures from the worktree's base.
    #[test]
    fn the_applied_worktree_base_round_trips() {
        let dir = temp_dir("applied");
        let mut t = Thread::new("claude", Path::new("/p"), Some(&dir));
        t.begin_turn("go", None);
        t.end_turn(Ok(StopReason::EndTurn), None);
        t.set_worktree(Some((PathBuf::from("/wt/x"), "base1".into())));
        t.flush().unwrap();
        let path = t.file().unwrap().to_path_buf();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("worktree_applied"), "{text}");
        let (old, _) = Thread::load(&path).unwrap();
        assert_eq!(old.meta.worktree_from(), Some("base1"));
        t.set_applied("applied2".into());
        t.flush().unwrap();
        let (back, _) = Thread::load(&path).unwrap();
        assert_eq!(back.meta.worktree_applied.as_deref(), Some("applied2"));
        assert_eq!(back.meta.worktree_from(), Some("applied2"));
        // Removing the worktree forgets both.
        t.set_worktree(None);
        assert_eq!(t.meta.worktree_from(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_torn_last_line_is_skipped() {
        let dir = temp_dir("torn");
        let mut t = Thread::new("gemini", Path::new("/p"), Some(&dir));
        sample(&mut t);
        t.flush().unwrap();
        let path = dir.join(format!("{}.jsonl", t.meta.id));
        // A crash in the middle of the next write.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(br#"{"set":8,"item":{"kind":"agent","te"#)
            .unwrap();
        drop(f);
        let (back, skipped) = Thread::load(&path).unwrap();
        assert_eq!(skipped, 1);
        assert_eq!(back.items, t.items);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_crash_gap_is_closed_by_a_rewrite() {
        let dir = temp_dir("gap");
        let mut t = Thread::new("claude", Path::new("/p"), Some(&dir));
        t.begin_turn("go", None);
        t.apply(SessionUpdate::ToolCall(ToolCall::new("t1", "Run")));
        t.apply(SessionUpdate::AgentMessageChunk(chunk("a")));
        t.apply(SessionUpdate::AgentThoughtChunk(chunk("b")));
        // Writes items 0 and 2; the running tool call (1) is not settled. Then a crash.
        t.flush().unwrap();
        let path = dir.join(format!("{}.jsonl", t.meta.id));
        let (mut back, skipped) = Thread::load(&path).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(back.items, [t.items[0].clone(), t.items[2].clone()]);
        // New items must not land on the old indexes.
        back.error("after the crash".into());
        back.flush().unwrap();
        let (again, _) = Thread::load(&path).unwrap();
        assert_eq!(again.items, back.items);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsettled_items_wait_for_the_turn_end() {
        let dir = temp_dir("settle");
        let mut t = Thread::new("claude", Path::new("/p"), Some(&dir));
        t.begin_turn("go", None);
        t.apply(SessionUpdate::ToolCall(ToolCall::new("t1", "Run")));
        t.apply(SessionUpdate::AgentMessageChunk(chunk("streaming")));
        t.flush().unwrap();
        let path = dir.join(format!("{}.jsonl", t.meta.id));
        let (mid, _) = Thread::load(&path).unwrap();
        // The user message is settled; the running tool and the streaming text are not.
        assert_eq!(mid.items.len(), 1);
        t.end_turn(Ok(StopReason::Cancelled), None);
        t.flush().unwrap();
        let (end, _) = Thread::load(&path).unwrap();
        assert_eq!(end.items, t.items);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
