//! The agent window (design §4.26 and §4.35; ADR 0010, 0011 and 0022): a window of its own
//! with three columns. Tasks lists the folder's threads. The conversation shows one thread:
//! a header (agent chip, thread title), the transcript, the state cards and the composer.
//! Code shows a file the thread changed, in a second view of the editor's own buffer. The
//! panel owns each thread's [`Session`] and answers the agents' file requests from the
//! editor's buffers.

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::v1::schema::{
    self as acp_schema, ContentBlock, PermissionOption, PermissionOptionKind, PlanEntry,
    PlanEntryStatus, StopReason, ToolCall, ToolCallContent, ToolCallStatus, ToolCallUpdate,
};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, CursorIcon, FontId, Frame, Galley, Id, Key, Label, Layout, Margin, Painter,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2,
    vec2,
};

/// A unified diff's rows: `@` header, ` ` context, `-` removed, `+` added.
type DiffRows = Arc<Vec<(char, String)>>;

use crate::acp::{self, Connection, Note, Session, Start, State};
use crate::agent::{self, AgentSpec, Agents, NotReady};
use crate::code_view::CodeView;
use crate::editor::Editors;
use crate::link::Level;
use crate::markdown::Markdown;
use crate::paint::{self, ChipGlyph, ChipStyle, PillKind, PillSize};
use crate::theme;
use crate::thread::{Answer, FileChange, Item, Meta, Thread, TurnRefs, threads_dir};

/// Lines a tool or permission card shows before `Show all`.
const PREVIEW_LINES: usize = 12;
/// The file index that means every file of a Changes card ("Restore all", ADR 0016).
pub const ALL_FILES: usize = usize::MAX;
/// [`ALL_FILES`], and the card's unattributed files no one else is known to have touched,
/// which the user asked for by name (ADR 0016, amended 2026-11-16 B6 follow-up).
pub const EVERY_FILE: usize = usize::MAX - 1;
/// Context lines around each diff hunk.
const DIFF_CONTEXT: usize = 2;
/// The `Starting…` row waits this long, so a quick start shows nothing.
const STARTING_DELAY: Duration = Duration::from_millis(150);

/// What the panel asks the app to do.
#[derive(Debug, PartialEq)]
pub enum PanelEvent {
    /// A row for the agent's own Output channel, named after the agent.
    AgentLog {
        agent: String,
        level: Level,
        text: String,
    },
    /// A row for the AtomaCode channel.
    Log(Level, String),
    /// `Open in editor`: bring the main window forward at a file's 1-based line.
    Jump(PathBuf, usize),
    /// `Save`, or Ctrl+S in the window: save this open file.
    Save(PathBuf),
    /// `Delete thread…` was picked: ask first, then call [`AgentPanel::delete_thread`].
    ConfirmDelete { path: PathBuf, title: String },
    /// The worktree strip's `Remove`: ask first, then call
    /// [`AgentPanel::remove_worktree_confirmed`] (ADR 0016, amended 2026-11-16).
    ConfirmRemoveWorktree {
        /// The thread asked about (its `meta.id`): the answer acts on it alone.
        thread: String,
        /// Files that differ in the worktree from what was last applied (or its base).
        unapplied: usize,
        /// Apply to folder ran before, so `unapplied` counts from it.
        applied_before: bool,
    },
    /// Esc in the composer with no turn running: back to the editor.
    FocusEditor,
    /// `Reject file` was clicked on a file that still matches the agent's text, or Restore
    /// all (`file` [`ALL_FILES`], or [`EVERY_FILE`] when only unclaimed files are left): ask
    /// first, then call [`AgentPanel::reject`] (§4.26 Changes card).
    ConfirmReject {
        item: usize,
        file: usize,
        name: String,
        /// The turn created the file, so rejecting deletes it.
        created: bool,
        /// The change is this thread's alone ([`FileChange::is_own`]); otherwise the sheet
        /// says it may not be (ADR 0016, amended 2026-11-16).
        attributed: bool,
        /// Restore all only: the names of the unattributed files no other thread and no
        /// write of the user's in AtomaCode touched. [`EVERY_FILE`] puts them back too.
        also: Vec<String>,
    },
    /// `Reject hunk` was clicked: call [`AgentPanel::reject_hunk`] (no sheet; the editor can
    /// undo it).
    RejectHunk {
        item: usize,
        file: usize,
        hunk: usize,
    },
    /// A status-bar message; `true` for an error.
    Status(String, bool),
    /// `Log in`: open a new terminal tab and type this command line into it (§4.26, ADR 0013
    /// decision 6).
    RunInTerminal(String),
    /// Something needs git, which is off until the folder is trusted: ask the trust question
    /// in the main window (ADR 0007, amended 2026-11-15).
    AskTrust,
    /// The window's Git menu (ADR 0025).
    Git(GitAsk),
    /// `Revert to here` on user message `item`: ask first, then call
    /// [`AgentPanel::revert_to`]. `turns` turns changed `files` files from there on.
    ConfirmRevert {
        item: usize,
        turns: usize,
        files: usize,
    },
    /// A background thread wants the user while neither window has the focus: flash the
    /// taskbar, and show this in a notification.
    Attention(String),
    /// Open `folder` in Atoma Code, then show the thread kept in `thread` (ADR 0026).
    OpenFolder { folder: PathBuf, thread: PathBuf },
}

/// Per-thread drawing state, dropped when another thread is shown.
#[derive(Default)]
struct View {
    /// The thread's folder: diff paths are shown relative to it.
    root: PathBuf,
    /// Agent messages as Markdown, by item index.
    md: HashMap<usize, Markdown>,
    /// Expanded thoughts and tool cards, by item index.
    open: HashSet<usize>,
    /// Tool cards showing all their lines.
    show_all: HashSet<usize>,
    /// Unified diffs by (item, content or file index), with the text lengths they were made
    /// from.
    diffs: HashMap<(usize, usize), (usize, usize, DiffRows)>,
    /// Expanded files of Changes cards, by (item, file).
    files_open: HashSet<(usize, usize)>,
    /// Changes-card files found changed since the agent wrote them: `Reject file` is off.
    stale: HashSet<(usize, usize)>,
    /// Each item's height as last drawn, or an estimate before that.
    heights: Vec<f32>,
    /// The state cards' height as last drawn.
    cards_h: f32,
    /// The Code column's diff, with what it was made from (ADR 0025).
    #[expect(clippy::type_complexity, reason = "a cache key and its rows")]
    pane_diff: Option<(
        (PathBuf, bool, usize, usize),
        Arc<Vec<(char, String, usize)>>,
    )>,
    /// Finished turns unfolded, by their user message's index (ADR 0025).
    turns_open: HashSet<usize>,
    /// The output of the agent's commands, by terminal id (ACP `terminal/*`, §4.26).
    terms: HashMap<String, Arc<Mutex<crate::acp::TermOut>>>,
    /// The files the thread changed, newest turn first, for the Code column (§4.35): each
    /// with the 1-based line of its first change and whether the thread deleted it. Made
    /// again when the thread has another number of items than `.0`.
    changed: (usize, Vec<(PathBuf, usize, bool)>),
}

/// The files a thread's turns changed, each once, the newest turn's first.
fn changed_files(items: &[Item]) -> Vec<(PathBuf, usize, bool)> {
    let mut out: Vec<(PathBuf, usize, bool)> = Vec::new();
    for item in items.iter().rev() {
        let Item::Changes { files, .. } = item else {
            continue;
        };
        for f in files {
            if f.rejected || out.iter().any(|(p, _, _)| *p == f.path) {
                continue;
            }
            let line = crate::diff::hunks(f.before.as_deref().unwrap_or(""), &f.after)
                .first()
                .map_or(1, |h| h.after.start + 1);
            out.push((f.path.clone(), line, f.deleted));
        }
    }
    out
}

/// The transcript's padding, and the space after each item that draws something.
const PAD: f32 = 12.0;

fn gap(height: f32) -> f32 {
    if height > 0.0 { PAD } else { 0.0 }
}

/// An item's height before it is first drawn.
fn estimate(item: &Item) -> f32 {
    match item {
        Item::User { text, selection } => {
            36.0 + 18.0 * (text.len() / 50) as f32 + if selection.is_some() { 18.0 } else { 0.0 }
        }
        Item::Agent { text } => 8.0 + 20.0 * text.lines().count().max(1) as f32,
        Item::Thought { .. } => 20.0,
        Item::Tool { .. } => 30.0,
        Item::Plan { plan } => 22.0 * plan.entries.len() as f32,
        Item::Permission { answer, .. } => {
            if answer.is_some() {
                18.0
            } else {
                100.0
            }
        }
        Item::Error { .. } => 30.0,
        Item::Notice { .. } => 48.0,
        Item::Visual { markdown, .. } => 40.0 + 20.0 * markdown.lines().count() as f32,
        Item::Changes { files, .. } => 34.0 + 28.0 * files.len() as f32,
        Item::TurnEnd { stop, .. } => {
            if stop_text(stop.as_ref()).is_some() {
                18.0
            } else {
                0.0
            }
        }
    }
}

/// The agent window's pages (ADR 0025): the conversation, the to-do board, automations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Chat,
    Board,
    Automations,
    Inbox,
    Usage,
    GitHub,
    Folders,
    Remote,
}

/// What the window's Git menu asks the main window's git to do (ADR 0025).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitAsk {
    /// Stage these paths (relative to the repository's top), then commit with this message.
    Commit(String, Vec<String>),
    /// Make a branch here and switch to it.
    NewBranch(String),
    Push,
    Pull,
    /// `gh pr create` in a terminal.
    PullRequest,
}

/// What the main window's git knows, for the agent window's git controls (ADR 0029): the
/// repository's top, the branch, its upstream and the changed paths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GitView {
    pub root: Option<PathBuf>,
    pub branch: String,
    pub upstream: Option<String>,
    pub changes: Vec<String>,
}

/// What the user did while the panel was drawn; applied afterwards.
#[derive(Clone)]
enum Click {
    Page(Page),
    /// Start renaming the thread kept in this file, from this title.
    Rename(PathBuf, String),
    CommitRename,
    CancelRename,
    Pin(PathBuf),
    Archive(PathBuf),
    ShowArchived,
    /// Show background thread `.0` beside the shown one.
    Split(usize),
    Unsplit,
    /// Fold or unfold the finished turn whose user message is item `.0`.
    ToggleTurn(usize),
    /// Copy item `.0`'s text.
    Copy(usize),
    /// A new thread with the items before `.0`.
    Fork(usize),
    /// Fork before user message `.0`, its text in the composer.
    EditResend(usize),
    /// Put back every file the turns from user message `.0` on changed.
    RevertTo(usize),
    SideChat,
    Export,
    /// Take queued message `.0` off the queue; `true` puts it in the composer.
    Unqueue(usize, bool),
    AttachFiles,
    RemoveFile(usize),
    ClearComments,
    /// The Code column shows the picked file's diff (`true`) or the file.
    DiffMode(bool),
    /// The diff is of every turn (`true`) or the last one that changed the file.
    DiffAll(bool),
    /// Start a review comment on 1-based line `.1` of `.0`.
    Comment(PathBuf, usize),
    AddComment,
    CancelComment,
    Git(GitAsk),
    /// Open the commit message box.
    CommitBox,
    CancelCommit,
    /// Open the goal box.
    SetGoalBox,
    CancelGoal,
    /// The find bar's previous (`true`) or next match.
    FindStep(bool),
    /// The query changed: the first match.
    FindFirst,
    CloseFind,
    /// Set the shown thread's goal; `None` clears it.
    SetGoal(Option<String>),
    KeepGoing,
    Board(BoardClick),
    ToggleTerminal,
    RestartTerminal,
    SendTermOutput,
    DropTermOutput,
    CloseTab(String),
    ShowThread(String),
    /// Snooze the thread kept in this file: minutes, or `None` for tomorrow 09:00.
    Snooze(PathBuf, Option<u64>),
    /// Pin or unpin message `.0`.
    PinMessage(usize),
    /// Quote message `.0` in the composer.
    Quote(usize),
    /// Scroll to item `.0`.
    GoTo(usize),
    Resume,
    DismissResume,
    /// Ask the agent to go on after a stop or an error.
    Continue,
    /// Hand the thread to this agent.
    HandOff(String),
    /// Answer thread `.0`'s question at item `.1` with option `.2`, from the Inbox.
    AnswerIn(String, usize, String),
    /// Choice `.1` on the card at item `.0`.
    Pick(usize, String),
    HubBox,
    CancelHub,
    StartHub,
    GhRefresh,
    /// A new thread with this message: sent (`true`) or left in the composer.
    GhSend(String, bool),
    /// Auto-fix CI on pull request `.0`, on or off.
    GhAutofix(u64),
    FoldersRefresh,
    RemoteToggle,
    /// A finished thread off the Inbox's review list.
    Reviewed(String),
    /// Fold the Threads column to the rail, or bring it back.
    FoldThreads,
    DropComment(usize),
    ToggleFollow,
    /// A mode that skips the agent's questions, asked first (id, name).
    AskMode(String, String),
    CancelMode,
    /// Pull or Push, asked first in a strip (ADR 0029).
    AskGit(GitAsk),
    CancelGitAsk,
    BranchBox,
    CancelBranch,
    /// A file in the Commit strip ticked or not.
    CommitToggle(String),
    /// Open the Code column.
    CodeOpen,
    /// The bar's side panel button: close the Code column, else show or hide the card.
    SideToggle,
    BrowserMode,
    BrowserGo,
    SendPage,
    DropPage,
    /// Computer use for the shown thread, on or off.
    ToggleComputer,
    /// App Snap: a picture of this window (`None`: the whole screen) for the next message.
    Snap(Option<crate::screen::Window>),
    /// Open folder `.0`, then the thread kept in `.1`.
    OtherFolder(PathBuf, PathBuf),
    Answer(usize, String),
    Toggle(usize),
    ShowAll(usize),
    Jump(PathBuf, usize),
    Restart,
    /// `Log in` with this command line.
    Login(String),
    SetMode(String),
    Send,
    Stop,
    NewThread(String),
    /// A new thread with this agent in its own git worktree (ADR 0016).
    NewWorktreeThread(String),
    ApplyWorktree,
    RemoveWorktree,
    Open(PathBuf),
    ToggleFile(usize, usize),
    Reject(usize, usize),
    /// Reject hunk `.2` of file `.1` of the Changes item `.0`.
    RejectHunk(usize, usize, usize),
    /// Show background thread `.0` (M11).
    SwitchThread(usize),
    /// Set the agent's session option `.0` (the model, say) to `.1`.
    SetConfig(String, acp_schema::SessionConfigOptionValue),
    /// `Delete thread…` on the thread kept in this file, with its title.
    DeleteThread(PathBuf, String),
    /// The Code column's `Open in editor` and `Save`.
    OpenInEditor,
    SavePane,
}

/// The Board and Automations pages' clicks.
#[derive(Clone)]
enum BoardClick {
    AddTodo,
    /// Start to-do `.0` in a new thread with the agent for new threads.
    /// Start a to-do's thread, with this agent (or the one for new threads).
    StartTodo(u64, Option<String>),
    TodoDone(u64),
    DeleteTodo(u64),
    /// Show to-do `.0`'s thread.
    OpenTodo(u64),
    AddAutomation,
    RunNow(u64),
    ToggleAutomation(u64),
    DeleteAutomation(u64),
    OpenAutomation(u64),
}

/// A file's text now: the open buffer's, else the disk's; `None` when there is no file.
fn current_text(editors: &Editors, path: &Path) -> Option<String> {
    editors
        .text_of(path)
        .or_else(|| std::fs::read_to_string(path).ok())
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Moves a file the thread may not have made to the Recycle Bin, as the Files tree's Delete
/// does (§4.32). Tests rename it to `<name>.in-bin` instead of filling this machine's bin.
fn to_bin(path: &Path) -> Result<(), String> {
    if cfg!(test) {
        let mut to = path.as_os_str().to_owned();
        to.push(".in-bin");
        return std::fs::rename(path, to).map_err(|e| e.to_string());
    }
    crate::fileops::trash(&[path.to_path_buf()])
}

/// What Restore all did, and each file it left and why.
fn restore_summary(done: usize, changed: &[String], unattributed: &[String]) -> String {
    let files = |n: usize| format!("{n} {}", if n == 1 { "file" } else { "files" });
    // A few names, then a count: it is a one-line status message.
    let names = |list: &[String]| match list.len() {
        0..=3 => list.join(", "),
        n => format!("{} and {} more", list[..3].join(", "), n - 3),
    };
    let mut left = Vec::new();
    if !changed.is_empty() {
        left.push(format!("{} (changed since the turn)", names(changed)));
    }
    if !unattributed.is_empty() {
        left.push(format!(
            "{} (not attributed to this thread)",
            names(unattributed)
        ));
    }
    let mut text = format!("Restored {} to before the turn", files(done));
    if !left.is_empty() {
        text += &format!(". Left as they are: {}", left.join("; "));
    }
    text
}

pub struct AgentPanel {
    agents: Agents,
    /// Whether each agent can start, checked when the list changes and when the menu opens.
    ready: Vec<Result<(), NotReady>>,
    /// The agent for new threads, by id.
    current: String,
    session: Option<Session>,
    view: View,
    folder: Option<PathBuf>,
    state: Option<PathBuf>,
    composer: String,
    /// The editor selection goes with the next message.
    attach: bool,
    /// Why the last start failed before any process ran.
    not_ready: Option<NotReady>,
    /// When the agent was started, for the `Starting…` row.
    started: Option<Instant>,
    /// `Stop` was pressed once in this turn: the next press stops the agent.
    stopping: bool,
    /// The folder's threads, read when the history menu opens.
    history: Vec<(PathBuf, Meta)>,
    /// Focus the composer on the next frame.
    focus: bool,
    /// AtomaCode's MCP server, offered to every new session (ADR 0017).
    mcp: Option<crate::mcp::Handle>,
    /// Live threads not shown (M11): still polled, so their agents keep working.
    parked: Vec<Parked>,
    /// Folder files matching the `@` mention being typed, from the app's index (M11).
    mentions: Vec<String>,
    /// The problems list, when the composer mentions `@problems`.
    problems: String,
    /// Images dropped on the panel for the next message: (name, mime, bytes).
    images: Vec<(String, String, Vec<u8>)>,
    /// The editor follows the agent's tool locations (M11).
    follow: bool,
    /// The location last followed, so each is followed once.
    followed: Option<(PathBuf, usize)>,
    /// The file in the Code column and its view there: a second view of the editor's own
    /// buffer (ADR 0022 decision 4).
    pane: Option<(PathBuf, CodeView)>,
    /// What the pane's gutter marks were made from (the buffer's revision and the thread's
    /// item count), and when they are due again after a change.
    marks: Option<(u64, usize)>,
    marks_due: Option<Instant>,
    /// The last status message, for the window's footer: its text, whether it is an error,
    /// and when it came.
    notice: Option<(String, bool, Instant)>,
    /// The folder is trusted: checkpoints and worktree threads run git, so they are off
    /// until it is (ADR 0007, amended 2026-11-15).
    trusted: bool,
    // ADR 0025, what the window took from Claude Code+:
    page: Page,
    /// The Tasks column's search.
    search: String,
    show_archived: bool,
    /// The thread being renamed: its file and the name typed so far.
    renaming: Option<(PathBuf, String)>,
    /// The background thread shown beside the shown one, by id.
    split: Option<String>,
    /// Ctrl+F in the window: the query, and which match is current.
    find: Option<(String, usize)>,
    /// Scroll the transcript to this item on the next frame.
    scroll_to: Option<usize>,
    /// Files attached with `Attach…` for the next message.
    files: Vec<PathBuf>,
    /// Review comments for the next message: file, 1-based line, text, and the line's text
    /// when it was written (ADR 0029: the number moves when the file changes).
    comments: Vec<(PathBuf, usize, String, String)>,
    /// The comment being written.
    commenting: Option<(PathBuf, usize, String)>,
    /// The Code column shows a diff; of every turn when `diff_all`.
    diff_mode: bool,
    diff_all: bool,
    /// The commit message being written, while the box is open.
    commit_msg: Option<String>,
    /// The first Esc of a running turn's two (ADR 0029).
    esc_at: Option<Instant>,
    /// The Commit strip's files left out, Pull or Push waiting for a yes, the new branch's
    /// name being written, and what the main window's git knows (ADR 0029).
    commit_skip: HashSet<String>,
    git_confirm: Option<GitAsk>,
    branch_new: Option<String>,
    git: GitView,
    /// A mode waiting for a yes: (id, name).
    mode_confirm: Option<(String, String)>,
    /// The goal being written, while the box is open.
    goal_edit: Option<String>,
    /// Turns started by Keep going, by thread id, so it stops after [`MAX_CONTINUES`].
    continues: HashMap<String, u32>,
    board: crate::board::Board,
    /// The Board's new to-do, and the Automations page's new automation.
    todo_text: String,
    auto_form: AutoForm,
    /// When automations were last looked at.
    last_tick: Option<Instant>,
    /// The window's terminal (ADR 0026): open, the shell, each thread's terminal by id,
    /// and a screen to send with the next message.
    term_open: bool,
    shell: Option<crate::terminal::ShellSpec>,
    terms: HashMap<String, crate::terminal::Terminal>,
    term_text: Option<String>,
    /// The open-thread tabs, by id, most recent first (ADR 0026).
    tabs: Vec<String>,
    /// Each earlier thread's text for the search, with its file's time.
    bodies: HashMap<PathBuf, (Option<std::time::SystemTime>, String)>,
    /// Threads a quit stopped mid-turn, offered for resuming; `None` before the folder's
    /// threads were looked at.
    resumable: Option<Vec<PathBuf>>,
    /// MCP session tokens and the thread each was minted for (ADR 0026).
    callers: Mutex<HashMap<String, String>>,
    /// The New hub box: its goal and how many workers.
    hub_box: Option<(String, u8)>,
    /// The GitHub page (ADR 0026): what gh last read, a read under way, its error, when.
    gh: Option<crate::github::Inbox>,
    gh_rx: Option<std::sync::mpsc::Receiver<Result<crate::github::Inbox, String>>>,
    gh_error: Option<String>,
    gh_at: Option<Instant>,
    /// The Code column's browser (ADR 0026): the view, shown instead of the code, the
    /// address being typed, one to open once the view exists, whether it was laid out this
    /// frame, and `Send page`'s text and its answer under way.
    browser: Option<crate::browser::Browser>,
    browser_mode: bool,
    browser_url: String,
    browser_pending: Option<String>,
    browser_drawn: bool,
    page_text: Option<String>,
    page_rx: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    /// What agents wrote a moment ago, for the editor to tint (ADR 0028).
    live: Vec<LiveEdit>,
    /// The window's frame (ADR 0027): the Threads column's search field shown, every
    /// earlier thread listed, the Code column open, the Environment card shown when it
    /// isn't, and the branch the card last read (when, where, its name).
    search_open: bool,
    /// The Code column's place last frame, and its file's find (the text, the match).
    code_rect: Option<Rect>,
    pane_find: Option<(String, usize)>,
    /// Usage shows today's threads only; the Threads column is folded to the rail.
    usage_today: bool,
    threads_folded: bool,
    /// Enter was pressed in the thread search this frame.
    search_enter: bool,
    more_threads: bool,
    code_open: bool,
    env_open: bool,
    branch: Option<(Instant, Option<PathBuf>, Option<String>)>,
    /// Remote access's server while it is on (ADR 0026).
    remote: Option<crate::remote::Server>,
    /// Computer use: each thread's last screenshot scale (ADR 0026).
    shot_scale: HashMap<String, f32>,
    /// The All folders page's list, read when it opens.
    #[expect(clippy::type_complexity, reason = "folders and their threads")]
    folders: Option<Vec<(PathBuf, Vec<(PathBuf, Meta)>)>>,
}

/// The Automations page's form.
#[derive(Default)]
struct AutoForm {
    name: String,
    prompt: String,
    /// Minutes for `every`, or `HH:MM` for a daily run.
    when: String,
    daily: bool,
    same_thread: bool,
    /// The agent's id; empty is the one for new threads.
    agent: String,
}

/// Keep going stops after this many turns in a row.
const MAX_CONTINUES: u32 = 20;
/// The agent says this when the goal is met.
const GOAL_MET: &str = "GOAL MET";

/// The biggest image a message takes.
const IMAGE_MAX: usize = 8 * 1024 * 1024;

mod browser_ui;
mod folders;
mod github_ui;
mod inbox;
mod more;
mod options;
mod pages;
mod remote_ui;
mod shell;
mod soft;
mod term;
mod tools;
mod work;

pub use browser_ui::{AGENT_WINDOW_TITLE, BROWSER_TOOLS};
pub use tools::AGENT_TOOLS;

/// The pane's gutter marks follow the text once it has rested this long.
const MARKS_REST: Duration = Duration::from_millis(300);
/// A file with more lines gets no gutter marks in the pane: the diff runs on the UI thread.
const MARKS_MAX_LINES: usize = 20_000;
/// How long the window's footer keeps a message.
const NOTICE_FOR: Duration = Duration::from_secs(10);

/// Special `@` mentions besides files (M11).
const MENTION_WORDS: [&str; 2] = ["problems", "selection"];

/// The `@` mention being typed: the composer's last word, if it starts with `@`.
fn mention_query(composer: &str) -> Option<&str> {
    if composer.ends_with(char::is_whitespace) {
        return None;
    }
    composer
        .rsplit(char::is_whitespace)
        .next()
        .and_then(|w| w.strip_prefix('@'))
}

/// The attachments a message's mentions name: `@problems`, the selection flag for
/// `@selection`, and `@path` or `@path:line` for a file of the folder.
fn mentioned(text: &str, root: &Path, problems: &str) -> (Vec<acp::Attachment>, bool) {
    let mut out = Vec::new();
    let mut selection = false;
    for word in text.split_whitespace() {
        let Some(m) = word.strip_prefix('@') else {
            continue;
        };
        let m = m.trim_end_matches(['.', ',', ';', ')', '!', '?']);
        match m {
            "problems" => out.push(acp::Attachment::Text {
                label: "Problems".into(),
                text: problems.to_owned(),
            }),
            "selection" => selection = true,
            _ => {
                let path = crate::index::line_suffix(m).0;
                let abs = root.join(path);
                if abs.is_file()
                    && crate::acp::confine(root, &abs).is_ok()
                    && !out.contains(&acp::Attachment::File(abs.clone()))
                {
                    out.push(acp::Attachment::File(abs));
                }
            }
        }
    }
    (out, selection)
}

/// The image types a dropped file may be.
fn image_mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// A live thread in the background.
struct Parked {
    session: Session,
    view: View,
    attention: Option<Attention>,
}

/// Why a background thread wants the user (M11), as its badge says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attention {
    /// A permission request is open.
    Waiting,
    /// Its turn ended.
    Finished,
    /// Its turn ended in an error, or the agent stopped.
    Failed,
}

/// Whether a session has a permission request open.
fn waiting(s: &Session) -> bool {
    s.thread
        .items
        .iter()
        .rev()
        .any(|i| matches!(i, Item::Permission { answer: None, .. }))
}

impl AgentPanel {
    /// The `@` mention being typed, for the app to rank folder files against (M11).
    pub fn mention_query(&self) -> Option<&str> {
        mention_query(&self.composer)
    }

    /// The files matching the mention being typed, relative to the folder.
    pub fn set_mentions(&mut self, files: Vec<String>) {
        self.mentions = files;
    }

    /// Whether the composer mentions `@problems`, so the app should hand them over.
    pub fn wants_problems(&self) -> bool {
        self.composer.contains("@problems")
    }

    pub fn set_problems(&mut self, text: String) {
        self.problems = text;
    }

    /// The shown thread's file, for the session to reopen after a restart (M11).
    pub fn thread_file(&self) -> Option<PathBuf> {
        self.session.as_ref()?.thread.file().map(Path::to_path_buf)
    }

    /// Reopens a thread after a restart; sending re-attaches it with `session/load`.
    pub fn resume(&mut self, path: &Path) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        if path.is_file() {
            self.open_thread(path, &mut out);
        }
        out
    }

    /// The shown thread's slash commands, as (name, description), for the palette (M11).
    pub fn slash_commands(&self) -> Vec<(String, String)> {
        self.session
            .as_ref()
            .map(|s| {
                s.commands
                    .iter()
                    .map(|c| (c.name.clone(), c.description.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Puts `/name ` in the composer and focuses it (a slash command picked in the palette).
    pub fn use_command(&mut self, name: &str) {
        self.composer = format!("/{name} ");
        self.focus = true;
    }

    /// Offers AtomaCode's MCP server to the sessions started from now on.
    pub fn set_mcp(&mut self, mcp: Option<crate::mcp::Handle>) {
        self.mcp = mcp;
    }

    pub fn new() -> Self {
        let mut panel = AgentPanel {
            mcp: None,
            parked: Vec::new(),
            mentions: Vec::new(),
            problems: String::new(),
            images: Vec::new(),
            follow: false,
            followed: None,
            agents: Agents::default(),
            ready: Vec::new(),
            current: String::new(),
            session: None,
            view: View::default(),
            folder: None,
            state: None,
            composer: String::new(),
            attach: false,
            not_ready: None,
            started: None,
            stopping: false,
            history: Vec::new(),
            focus: false,
            pane: None,
            marks: None,
            marks_due: None,
            notice: None,
            trusted: false,
            page: Page::Chat,
            search: String::new(),
            show_archived: false,
            renaming: None,
            split: None,
            find: None,
            scroll_to: None,
            files: Vec::new(),
            comments: Vec::new(),
            commenting: None,
            diff_mode: false,
            diff_all: false,
            commit_msg: None,
            esc_at: None,
            commit_skip: HashSet::new(),
            git_confirm: None,
            branch_new: None,
            git: GitView::default(),
            mode_confirm: None,
            goal_edit: None,
            continues: HashMap::new(),
            board: crate::board::Board::default(),
            todo_text: String::new(),
            auto_form: AutoForm::default(),
            last_tick: None,
            term_open: false,
            shell: None,
            terms: HashMap::new(),
            term_text: None,
            tabs: Vec::new(),
            bodies: HashMap::new(),
            resumable: None,
            callers: Mutex::new(HashMap::new()),
            hub_box: None,
            gh: None,
            gh_rx: None,
            gh_error: None,
            gh_at: None,
            folders: None,
            shot_scale: HashMap::new(),
            remote: None,
            live: Vec::new(),
            search_open: false,
            code_rect: None,
            pane_find: None,
            usage_today: false,
            threads_folded: false,
            search_enter: false,
            more_threads: false,
            code_open: false,
            env_open: true,
            branch: None,
            browser: None,
            browser_mode: false,
            browser_url: String::new(),
            browser_pending: None,
            browser_drawn: false,
            page_text: None,
            page_rx: None,
        };
        panel.set_agents(agent::from_settings(None).0);
        panel
    }

    /// Whether the open folder is trusted: sessions started from now on get checkpoints,
    /// and `New thread in a worktree` is on.
    pub fn set_trusted(&mut self, trusted: bool) {
        self.trusted = trusted;
    }

    /// Reads the folder's saved threads again, for the Tasks column: when the window
    /// opens, and when a thread is written out or deleted.
    pub fn refresh_threads(&mut self) {
        self.history = self
            .threads_dir()
            .map(|d| Thread::list(&d))
            .unwrap_or_default();
    }

    /// The file in the Code column.
    pub fn pane_path(&self) -> Option<&Path> {
        self.pane.as_ref().map(|(p, _)| p.as_path())
    }

    /// What the main window's git knows now.
    pub fn set_git(&mut self, git: GitView) {
        self.git = git;
    }

    /// Shows `text` in this window's notice, for what the app did for it (a reject, git).
    pub fn notify(&mut self, text: &str, error: bool) {
        self.notice = Some((text.to_owned(), error, Instant::now()));
    }

    /// Keeps the last status message of `events` for the window's footer.
    fn note(&mut self, events: &[PanelEvent]) {
        let last = events.iter().rev().find_map(|e| match e {
            PanelEvent::Status(text, error) => Some((text.clone(), *error)),
            _ => None,
        });
        if let Some((text, error)) = last {
            self.notice = Some((text, error, Instant::now()));
        }
    }

    /// Shows `path` at 1-based `line` in the Code column (ADR 0022 decision 4): the file
    /// opens as a tab of the editor, and both views go to the line.
    fn show_file(
        &mut self,
        editors: &mut Editors,
        path: &Path,
        line: usize,
        out: &mut Vec<PanelEvent>,
    ) {
        self.code_open = true;
        match editors.jump_to(path, line, 1) {
            Ok(status) => {
                if let Some(s) = status {
                    out.push(PanelEvent::Status(s.text, s.error));
                }
                let Some(b) = editors.active.and_then(|i| editors.bufs.get_mut(i)) else {
                    return;
                };
                if self.pane_path() != Some(b.path.as_path()) {
                    let path = b.path.clone();
                    self.pane = Some((path.clone(), editors.second_view(&path)));
                    self.marks = None;
                }
                let b = editors.active.and_then(|i| editors.bufs.get_mut(i));
                if let (Some((_, view)), Some(b)) = (&mut self.pane, b) {
                    view.jump(&mut b.text, line, 1);
                }
            }
            Err(e) => out.push(PanelEvent::Status(e, true)),
        }
    }

    /// In a folder that isn't trusted, a thread with a worktree or a checkpoint ref can't be
    /// deleted yet: removing them runs git, and once the file is gone nothing knows they are
    /// there (ADR 0007, amended 2026-11-15). The events that say so and ask the trust
    /// question, or `None` when it can go.
    fn delete_needs_trust(&self, path: &Path) -> Option<Vec<PanelEvent>> {
        if self.trusted {
            return None;
        }
        let (t, _) = Thread::load(path).ok()?;
        let checkpoints = t.items.iter().any(|i| {
            matches!(
                i,
                Item::Changes {
                    checkpoint: Some(_),
                    ..
                }
            )
        });
        let needs = t.meta.worktree.is_some()
            || checkpoints
            || crate::checkpoint::ref_on_disk(&t.meta.folder, &t.meta.id);
        needs.then(|| {
            let text = "Trust this folder to delete the thread: removing its worktree and \
                        checkpoints runs git.";
            vec![PanelEvent::Status(text.into(), false), PanelEvent::AskTrust]
        })
    }

    /// Deletes a thread for good (ADR 0022 decision 5): its file, its worktree and its
    /// checkpoint ref. Its agent is stopped first if it is live. In a folder that isn't
    /// trusted, a thread with a worktree or checkpoints stays, and the trust question is asked.
    pub fn delete_thread(&mut self, path: &Path) -> Vec<PanelEvent> {
        if let Some(out) = self.delete_needs_trust(path) {
            self.note(&out);
            return out;
        }
        let mut out = Vec::new();
        let meta = Thread::load(path).ok().map(|(t, _)| t.meta);
        let is = |s: &Session| s.thread.file() == Some(path);
        // A live one goes first, so nothing writes the file again.
        if self.session.as_ref().is_some_and(is) {
            if let Some(mut s) = self.session.take()
                && s.is_live()
            {
                s.stop();
            }
            self.view = View::default();
            self.not_ready = None;
        }
        if let Some(i) = self.parked.iter().position(|p| is(&p.session)) {
            let mut p = self.parked.remove(i);
            if p.session.is_live() {
                p.session.stop();
            }
        }
        if let Some(m) = &meta {
            if let Some(work) = &m.worktree
                && let Err(e) = crate::worktree::remove(&m.folder, work)
            {
                let text = format!("Couldn't remove the thread's worktree: {e}");
                out.push(PanelEvent::Log(Level::Warn, text));
            }
            crate::checkpoint::forget(&m.folder, &m.id);
        }
        out.push(match std::fs::remove_file(path) {
            Ok(()) => PanelEvent::Status("Deleted the thread".into(), false),
            Err(e) => PanelEvent::Status(format!("Couldn't delete the thread: {e}"), true),
        });
        self.refresh_threads();
        self.note(&out);
        out
    }

    /// The agents from the `[agents]` settings (ADR 0011 decision 8).
    pub fn set_agents(&mut self, agents: Agents) {
        if self.agents == agents && !self.ready.is_empty() {
            return;
        }
        self.agents = agents;
        self.check();
        if !self.agents.list.iter().any(|a| a.id == self.current) {
            self.current = self.agents.list[0].id.clone();
        }
    }

    /// Whether each agent can start now.
    fn check(&mut self) {
        self.ready = self
            .agents
            .list
            .iter()
            .map(|a| agent::command(a).map(|_| ()))
            .collect();
    }

    /// A folder was opened (or closed): the live agent stops and the panel starts empty.
    pub fn set_folder(
        &mut self,
        folder: Option<PathBuf>,
        state: Option<PathBuf>,
    ) -> Vec<PanelEvent> {
        let out = self.shutdown();
        self.session = None;
        self.view = View::default();
        self.folder = folder;
        self.state = state;
        self.not_ready = None;
        self.composer.clear();
        self.attach = false;
        self.split = None;
        self.tabs.clear();
        self.bodies.clear();
        self.resumable = None;
        self.gh = None;
        self.gh_rx = None;
        self.gh_error = None;
        self.gh_at = None;
        self.terms.clear();
        self.term_text = None;
        self.page_text = None;
        self.files.clear();
        self.comments.clear();
        self.board = crate::board::Board::default();
        self.last_tick = None;
        self.page = Page::Chat;
        out
    }

    /// Stops every live agent, shown or parked, and writes the threads out (quit, another
    /// folder).
    pub fn shutdown(&mut self) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        let parked = std::mem::take(&mut self.parked)
            .into_iter()
            .map(|p| p.session);
        for mut s in self.session.take().into_iter().chain(parked) {
            // Offered for resuming when the folder opens again (ADR 0026).
            if s.thread.is_turn_running() {
                s.thread.edit_meta(|m| m.resume = true);
            }
            if s.is_live() {
                s.stop();
            }
            if let Err(e) = s.thread.flush() {
                out.push(PanelEvent::Log(Level::Error, e));
            }
        }
        out
    }

    /// Moves the shown thread to the background if its agent is live (M11), else writes it
    /// out and lets it go.
    fn park(&mut self, out: &mut Vec<PanelEvent>) {
        let Some(mut s) = self.session.take() else {
            return;
        };
        // What was being written stays with the thread (ADR 0025).
        let draft = std::mem::take(&mut self.composer);
        s.thread.edit_meta(|m| m.draft = draft);
        self.find = None;
        // A thread nothing was said in isn't kept running: its agent started with it only
        // to offer its mode and options.
        if s.is_live() && !s.thread.items.is_empty() {
            let view = std::mem::take(&mut self.view);
            self.parked.push(Parked {
                session: s,
                view,
                attention: None,
            });
        } else {
            if let Err(e) = s.thread.flush() {
                out.push(PanelEvent::Log(Level::Error, e));
            }
            // It is one of the earlier threads now.
            drop(s);
            self.refresh_threads();
        }
    }

    /// Shows background thread `i`; the shown one is parked in its place.
    fn switch_to(&mut self, i: usize, out: &mut Vec<PanelEvent>) {
        if i >= self.parked.len() {
            return;
        }
        let p = self.parked.remove(i);
        self.park(out);
        self.current = p.session.thread.meta.agent.clone();
        if self.split.as_deref() == Some(p.session.thread.meta.id.as_str()) {
            self.split = None;
        }
        self.session = Some(p.session);
        self.take_draft();
        self.view = p.view;
        self.not_ready = None;
        self.stopping = false;
        self.focus = true;
    }

    /// The shown thread's draft goes back into the composer.
    fn take_draft(&mut self) {
        if let Some(s) = &mut self.session {
            let mut draft = String::new();
            s.thread.edit_meta(|m| draft = std::mem::take(&mut m.draft));
            self.composer = draft;
        }
    }

    /// Whether any thread's turn runs, shown or not.
    /// The tint for the lines of `path` an agent changed in the last [`LIVE_FOR`], fading
    /// out (ADR 0028); `ctx` is asked to draw again while one shows.
    pub fn live_bands(
        &mut self,
        path: &Path,
        ctx: &egui::Context,
    ) -> Vec<(std::ops::Range<usize>, Color32)> {
        let running: HashSet<String> = self
            .session
            .iter()
            .chain(self.parked.iter().map(|p| &p.session))
            .filter(|s| s.thread.is_turn_running())
            .map(|s| s.thread.meta.id.clone())
            .collect();
        // While its turn runs, an edit counts as just made.
        for l in &mut self.live {
            if running.contains(&l.thread) {
                l.at = Instant::now();
            }
        }
        self.live.retain(|l| l.at.elapsed() < LIVE_FOR);
        let Some(l) = self.live.iter().find(|l| l.path == path) else {
            return Vec::new();
        };
        ctx.request_repaint_after(Duration::from_millis(50));
        let left = 1.0 - l.at.elapsed().as_secs_f32() / LIVE_FOR.as_secs_f32();
        let tint = theme::ACCENT().gamma_multiply(0.22 * left.clamp(0.0, 1.0));
        l.lines.iter().map(|r| (r.clone(), tint)).collect()
    }

    pub fn any_running(&self) -> bool {
        self.session
            .iter()
            .chain(self.parked.iter().map(|p| &p.session))
            .any(|s| s.thread.is_turn_running())
    }

    /// `agents.notifications`.
    pub fn notifications(&self) -> bool {
        self.agents.notifications
    }

    /// `agents.keep_awake`.
    pub fn keep_awake(&self) -> bool {
        self.agents.keep_awake
    }

    /// Ctrl+Alt+B: focus the composer on the next frame.
    pub fn focus_composer(&mut self) {
        self.focus = true;
    }

    fn threads_dir(&self) -> Option<PathBuf> {
        Some(threads_dir(self.state.as_ref()?, self.folder.as_ref()?))
    }

    fn spec(&self, id: &str) -> Option<&AgentSpec> {
        self.agents.list.iter().find(|a| a.id == id)
    }

    fn name(&self, id: &str) -> String {
        self.spec(id)
            .map_or_else(|| id.to_owned(), |a| a.name.clone())
    }

    /// The agent the panel is about: the thread's, else the one for new threads.
    fn agent_id(&self) -> &str {
        self.session
            .as_ref()
            .map_or(&self.current, |s| &s.thread.meta.agent)
    }

    fn running(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.thread.is_turn_running())
    }

    fn new_thread(&mut self, agent: &str, out: &mut Vec<PanelEvent>) {
        // A live thread keeps running in the background (M11).
        self.park(out);
        self.view = View::default();
        self.not_ready = None;
        self.stopping = false;
        self.current = agent.to_owned();
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let dir = self.threads_dir();
        self.session = Some(Session::new(Thread::new(agent, &folder, dir.as_deref())));
        self.view.root = folder;
        self.focus = true;
    }

    /// A new thread whose agent works in its own git worktree (ADR 0016).
    fn new_worktree_thread(&mut self, agent: &str, out: &mut Vec<PanelEvent>) {
        self.new_thread(agent, out);
        let (Some(s), Some(folder)) = (&mut self.session, self.folder.clone()) else {
            return;
        };
        let Some(dir) = crate::settings::state_dir().map(|d| d.join("worktrees")) else {
            out.push(PanelEvent::Status(
                "No state folder for worktrees".into(),
                true,
            ));
            return;
        };
        match crate::worktree::create(&folder, &dir, &s.thread.meta.id) {
            Ok((work, base)) => {
                s.thread.set_worktree(Some((work, base)));
                if let Err(e) = s.thread.flush() {
                    out.push(PanelEvent::Log(Level::Error, e));
                }
                out.push(PanelEvent::Status(
                    "New thread in a worktree: the agent's changes stay there until you apply them"
                        .into(),
                    false,
                ));
            }
            Err(e) => out.push(PanelEvent::Status(
                format!("Couldn't make a worktree: {e}"),
                true,
            )),
        }
    }

    /// The worktree strip's buttons run git: in a folder that isn't trusted they ask the
    /// trust question instead (ADR 0007, amended 2026-11-15). `true` when they may run.
    fn worktree_git(&self, what: &str, out: &mut Vec<PanelEvent>) -> bool {
        if !self.trusted {
            let text = format!("Trust this folder to {what}: it runs git.");
            out.push(PanelEvent::Status(text, false));
            out.push(PanelEvent::AskTrust);
        }
        self.trusted
    }

    /// `Apply to folder`: the worktree's changes since the last Apply (or its base), as one
    /// patch; what was applied is then the base (ADR 0016, amended 2026-11-16). `true` when
    /// it applied, or there was nothing new to.
    fn apply_worktree(&mut self, out: &mut Vec<PanelEvent>) -> bool {
        if self.running() || !self.worktree_git("apply the worktree", out) {
            return false;
        }
        let Some(s) = &mut self.session else {
            return false;
        };
        let m = &s.thread.meta;
        let (Some(work), Some(from)) = (&m.worktree, m.worktree_from()) else {
            return false;
        };
        let again = m.worktree_applied.is_some();
        let from = from.to_owned();
        match crate::worktree::apply(&m.folder, work, &from, &m.id) {
            Ok((n, now)) => {
                if now != from {
                    s.thread.set_applied(now);
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
                let text = match n {
                    0 if again => "Nothing new to apply since the last Apply".to_owned(),
                    0 => "The worktree has no changes to apply".to_owned(),
                    1 => "Applied 1 file from the worktree".to_owned(),
                    n => format!("Applied {n} files from the worktree"),
                };
                out.push(PanelEvent::Status(text, false));
                true
            }
            Err(e) => {
                out.push(PanelEvent::Status(e, true));
                false
            }
        }
    }

    /// `Remove` on the worktree strip: asks first, saying how many files would go unapplied.
    /// A worktree whose folder was deleted by hand is forgotten at once; one that can't be
    /// read stays, and the status says why.
    fn ask_remove_worktree(&mut self, out: &mut Vec<PanelEvent>) {
        if self.running() || !self.worktree_git("remove the worktree", out) {
            return;
        }
        let Some(s) = &self.session else { return };
        let m = &s.thread.meta;
        let (Some(work), Some(from)) = (&m.worktree, m.worktree_from()) else {
            return;
        };
        if !work.exists() {
            self.remove_worktree(out);
            return;
        }
        match crate::worktree::unapplied(work, from, &m.id) {
            Ok(unapplied) => out.push(PanelEvent::ConfirmRemoveWorktree {
                thread: m.id.clone(),
                unapplied,
                applied_before: m.worktree_applied.is_some(),
            }),
            Err(e) => out.push(PanelEvent::Status(
                format!("Couldn't read the worktree, so it stays: {e}"),
                true,
            )),
        }
    }

    /// The Remove sheet's answer about thread `thread`: `Remove worktree`, or `Apply, then
    /// remove` (`apply` first; nothing is removed if that fails). Nothing happens when
    /// another thread is shown by then: the count was of that thread's worktree.
    pub fn remove_worktree_confirmed(&mut self, thread: &str, apply: bool) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        if self.session.as_ref().map(|s| s.thread.meta.id.as_str()) != Some(thread) {
            out.push(PanelEvent::Status(
                "Another thread is shown now, so no worktree was removed".into(),
                true,
            ));
            self.note(&out);
            return out;
        }
        if self.running() || !self.worktree_git("remove the worktree", &mut out) {
            self.note(&out);
            return out;
        }
        if !apply || self.apply_worktree(&mut out) {
            self.remove_worktree(&mut out);
        }
        self.note(&out);
        out
    }

    /// Deletes the worktree; the thread's history stays readable, and a new thread starts
    /// in the folder.
    fn remove_worktree(&mut self, out: &mut Vec<PanelEvent>) {
        let Some(s) = &mut self.session else { return };
        let Some(work) = s.thread.meta.worktree.clone() else {
            return;
        };
        let gone = !work.exists();
        let folder = s.thread.meta.folder.clone();
        // Only this thread's agent stops; background threads keep running.
        if s.is_live() {
            s.stop();
        }
        match crate::worktree::remove(&folder, &work) {
            Ok(()) => {
                if let Some(s) = &mut self.session {
                    s.thread.set_worktree(None);
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
                let agent = self.current.clone();
                self.new_thread(&agent, out);
                let text = if gone {
                    "The worktree's folder was already gone; the thread forgets it"
                } else {
                    "Removed the worktree"
                };
                out.push(PanelEvent::Status(text.into(), false));
            }
            Err(e) => out.push(PanelEvent::Status(
                format!("Couldn't remove the worktree: {e}"),
                true,
            )),
        }
    }

    /// `Reject hunk` (ADR 0016): hunk `hunk` of the file goes back to its text from before
    /// the turn, into the open buffer as one undo step (then saved) or onto disk. Nothing
    /// happens if the file changed since.
    pub fn reject_hunk(
        &mut self,
        item: usize,
        file: usize,
        hunk: usize,
        editors: &mut Editors,
    ) -> Vec<PanelEvent> {
        self.catch_up(editors, item, file);
        let Some(c) = self.change(item, file) else {
            return Vec::new();
        };
        let name = file_name(&c.path);
        if !c.is_own() {
            return vec![PanelEvent::Status(
                format!("{name} isn't this thread's alone: use Undo file, which asks first."),
                true,
            )];
        }
        if c.binary || c.deleted || c.before.is_none() || !self.untouched(editors, item, &c) {
            self.view.stale.insert((item, file));
            return vec![PanelEvent::Status(stale_text(&name), true)];
        }
        let before = c.before.clone().unwrap_or_default();
        let Some(text) = crate::diff::revert_hunk(&before, &c.after, hunk) else {
            return Vec::new();
        };
        let done = match editors.agent_write(&c.path, &text) {
            Some(status) if status.error => Err(status.text),
            Some(_) => Ok(()),
            None => crate::files::write_atomic(&c.path, text.as_bytes())
                .map_err(|e| format!("Couldn't write {name}: {e}")),
        };
        let mut out = Vec::new();
        match done {
            Ok(()) => {
                if let Some(s) = &mut self.session {
                    let all_back = text == before;
                    s.thread.set_after(item, file, text);
                    if all_back {
                        s.thread.reject(item, file);
                    }
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
                self.tell_others(None, std::slice::from_ref(&c.path));
                out.push(PanelEvent::Status(
                    format!("Rejected a hunk in {name}"),
                    false,
                ));
            }
            Err(e) => out.push(PanelEvent::Status(e, true)),
        }
        out
    }

    fn open_thread(&mut self, path: &Path, out: &mut Vec<PanelEvent>) {
        match Thread::load(path) {
            Ok((thread, skipped)) => {
                self.focus = true;
                let id = &thread.meta.id;
                if self
                    .session
                    .as_ref()
                    .is_some_and(|s| &s.thread.meta.id == id)
                {
                    return;
                }
                // Still live in the background: show that one, not a stale copy.
                if let Some(i) = self
                    .parked
                    .iter()
                    .position(|p| &p.session.thread.meta.id == id)
                {
                    self.switch_to(i, out);
                    return;
                }
                self.park(out);
                if skipped > 0 {
                    out.push(PanelEvent::Log(
                        Level::Warn,
                        format!("{}: {skipped} damaged lines were skipped", path.display()),
                    ));
                }
                self.current = thread.meta.agent.clone();
                self.view = View {
                    root: thread.meta.folder.clone(),
                    ..View::default()
                };
                self.session = Some(Session::new(thread));
                self.take_draft();
                self.not_ready = None;
                self.stopping = false;
            }
            Err(e) => out.push(PanelEvent::Log(
                Level::Error,
                format!("Couldn't open the thread {}: {e}", path.display()),
            )),
        }
    }

    /// Starts the thread's agent if it isn't running: a new session, or the thread's own
    /// one again with `session/load`. `false` when it couldn't start.
    fn start(&mut self, ctx: &egui::Context) -> bool {
        let Some(mut s) = self.session.take() else {
            return false;
        };
        let r = self.start_session(&mut s, ctx);
        self.session = Some(s);
        match r {
            Ok(started) => {
                self.not_ready = None;
                if started {
                    self.started = Some(Instant::now());
                }
                true
            }
            Err(e) => {
                if !matches!(e, NotReady::Other(_)) {
                    self.check();
                }
                self.not_ready = Some(e);
                false
            }
        }
    }

    fn send(&mut self, ctx: &egui::Context, editors: &Editors, out: &mut Vec<PanelEvent>) {
        let mut text = self.composer.trim().to_owned();
        // While a turn runs the session queues it (M11).
        if text.is_empty() || self.folder.is_none() {
            return;
        }
        // `@agent message` (ADR 0026): the message goes to that agent in a copy of the thread.
        if let Some((agent, rest)) = self.agent_mention(&text) {
            if self
                .session
                .as_ref()
                .is_some_and(|s| !s.thread.items.is_empty())
            {
                self.hand_off(&agent, out);
            } else {
                self.new_thread(&agent, out);
            }
            text = rest;
            self.composer = text.clone();
        }
        if self.session.is_none() {
            let id = self.current.clone();
            self.new_thread(&id, out);
        }
        if !self.start(ctx) {
            return;
        }
        // Mentions (M11): `@path`, `@problems`, `@selection`; and the dropped images.
        let root = self.folder.clone().unwrap_or_default();
        let (mut attachments, mention_selection) = mentioned(&text, &root, &self.problems);
        attachments.extend(self.extra_attachments());
        attachments.extend(
            self.images
                .iter()
                .map(|(name, mime, data)| acp::Attachment::Image {
                    name: name.clone(),
                    mime: mime.clone(),
                    data: data.clone(),
                }),
        );
        let selection = match (
            self.attach || mention_selection,
            editors.selection_lines(),
            editors.selected_text(),
        ) {
            (true, Some((path, first, last)), Some(text)) => Some(acp::Selection {
                path: path.to_path_buf(),
                first,
                last,
                text,
            }),
            _ => None,
        };
        if let Some(s) = &mut self.session
            && s.prompt_with(&text, selection, attachments)
        {
            self.composer.clear();
            self.attach = false;
            self.images.clear();
            self.stopping = false;
            self.sent_extras();
        }
    }

    /// Starts a new thread's agent as the thread is shown, so its mode and its options (the
    /// model) can be picked before the first message. Only in a trusted folder: an agent
    /// reads the folder's own configuration as it starts. Only an agent found ready, and
    /// once: a start that fails is left to `Send`.
    fn start_early(&mut self, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        if !self.trusted || self.folder.is_none() || self.not_ready.is_some() {
            return;
        }
        let i = self
            .agents
            .list
            .iter()
            .position(|a| a.id == self.agent_id());
        if !matches!(i.and_then(|i| self.ready.get(i)), Some(Ok(()))) {
            return;
        }
        if self.session.is_none() {
            let (id, focus) = (self.current.clone(), self.focus);
            self.new_thread(&id, out);
            self.focus = focus;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|s| !s.is_live() && s.thread.items.is_empty() && s.state == State::Idle)
        {
            self.start(ctx);
        }
    }

    /// `Stop`, then `Stop agent` (design §4.26).
    fn stop(&mut self) {
        if let Some(s) = &mut self.session {
            if self.stopping {
                s.kill();
            } else {
                s.cancel();
                self.stopping = true;
            }
        }
    }

    /// Takes in what the agent sent, once per frame, shown or not. File requests are
    /// answered from open buffers, or from disk for files that aren't open.
    pub fn poll(&mut self, editors: &mut Editors) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        self.poll_terms();
        let mut follow = None;
        // Who else wrote what, before any turn ends this frame (ADR 0016, amended 2026-11-16).
        let user = editors.take_user_writes();
        self.tell_others(None, &user);
        let mut wrote: Vec<(String, Vec<PathBuf>)> = Vec::new();
        if let Some(s) = self.session.as_mut() {
            let was_running = s.thread.is_turn_running();
            let had = self.live.len();
            poll_session(&self.agents, s, editors, &mut self.live, &mut out);
            // Follow goes to what it just wrote, before where its next tool points.
            if self.follow
                && self.live.len() > had
                && let Some(l) = self.live.last()
            {
                let at = (l.path.clone(), l.lines[0].start + 1);
                self.followed = Some(at.clone());
                follow = Some(at);
            }
            Self::keep_going(&mut self.continues, s, was_running, &mut out);
            wrote.push((s.thread.meta.id.clone(), s.thread.take_touched()));
            if !s.thread.is_turn_running() {
                self.stopping = false;
            }
            // Not logged in: the message goes back in the box, to send after logging in.
            if let Some(text) = s.unsent.take()
                && self.composer.trim().is_empty()
            {
                self.composer = text;
            }
            // Follow (M11): the latest tool location, once each.
            if self.follow
                && follow.is_none()
                && let Some(loc) = s.thread.items.iter().rev().find_map(|i| match i {
                    Item::Tool { call } => call.locations.first().cloned(),
                    _ => None,
                })
            {
                let at = (loc.path.clone(), loc.line.map_or(1, |l| l as usize));
                if self.followed.as_ref() != Some(&at) {
                    self.followed = Some(at.clone());
                    follow = Some(at);
                }
            }
        }
        // It shows in the Code column, and as the editor's tab.
        if let Some((path, line)) = follow {
            self.show_file(editors, &path, line, &mut out);
        }
        for (id, paths) in wrote.drain(..) {
            self.tell_others(Some(&id), &paths);
        }
        let mut hub_notes: Vec<(String, String)> = Vec::new();
        // Background threads (M11): polled the same way; a new reason to look gets a badge
        // and a status message.
        for p in &mut self.parked {
            let s = &mut p.session;
            let (was_running, was_waiting, was_live) =
                (s.thread.is_turn_running(), waiting(s), s.is_live());
            poll_session(&self.agents, s, editors, &mut self.live, &mut out);
            Self::keep_going(&mut self.continues, s, was_running, &mut out);
            wrote.push((s.thread.meta.id.clone(), s.thread.take_touched()));
            let failed = s
                .thread
                .items
                .iter()
                .rev()
                .take_while(|i| !matches!(i, Item::User { .. }))
                .any(|i| matches!(i, Item::Error { .. }));
            // Answered (in the Inbox, side by side) or working again: no longer needs you.
            if p.attention == Some(Attention::Waiting) && !waiting(s) {
                p.attention = None;
            }
            if p.attention.is_some() && s.thread.is_turn_running() && !waiting(s) {
                p.attention = None;
            }
            let attention = if waiting(s) && !was_waiting {
                Some(Attention::Waiting)
            } else if (was_running && !s.thread.is_turn_running()) || (was_live && !s.is_live()) {
                Some(if failed || !s.is_live() {
                    Attention::Failed
                } else {
                    Attention::Finished
                })
            } else {
                None
            };
            if let Some(a) = attention {
                p.attention = Some(a);
                // A hub's worker tells its coordinator (ADR 0029).
                if s.thread.meta.worker
                    && let Some(parent) = s.thread.meta.parent.clone()
                {
                    let what = match a {
                        Attention::Waiting => "is waiting for the user",
                        Attention::Finished => "finished its turn",
                        Attention::Failed => "stopped with an error",
                    };
                    let title = thread_title(&s.thread.meta);
                    hub_notes.push((
                        parent,
                        format!(
                            "[Atoma Code] Your worker \"{title}\" {what}. Read it with \
                             thread_read (id {}), then go on with the hub's goal.",
                            s.thread.meta.id
                        ),
                    ));
                }
                let name = agent_name(&self.agents, &s.thread.meta.agent);
                let title = thread_title(&s.thread.meta);
                let text = match a {
                    Attention::Waiting => format!("{name} is waiting for you in “{title}”"),
                    Attention::Finished => format!("{name} finished “{title}”"),
                    Attention::Failed => format!("{name} stopped with an error in “{title}”"),
                };
                out.push(PanelEvent::Attention(text.clone()));
                out.push(PanelEvent::Status(text, a == Attention::Failed));
            }
        }
        for (id, paths) in wrote {
            self.tell_others(Some(&id), &paths);
        }
        for (parent, note) in hub_notes {
            let parked = self.parked.iter_mut().map(|p| &mut p.session);
            if let Some(s) = self
                .session
                .iter_mut()
                .chain(parked)
                .find(|s| s.thread.meta.id == parent && s.is_live())
            {
                s.prompt_with(&note, None, Vec::new());
            }
        }
        self.note(&out);
        out
    }

    /// Tells every thread but `from` that `paths` changed while its turn ran: another
    /// thread wrote them, or (`from` `None`) the user did through AtomaCode.
    fn tell_others(&mut self, from: Option<&str>, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let parked = self.parked.iter_mut().map(|p| &mut p.session);
        for s in self.session.iter_mut().chain(parked) {
            if from != Some(s.thread.meta.id.as_str()) {
                for p in paths {
                    s.thread.touched_by_other(p);
                }
            }
        }
    }
}

/// A thread's state for its row in the Tasks column: the dot's colour and the word.
fn task_state(s: &Session, attention: Option<Attention>) -> (Color32, &'static str) {
    match attention {
        Some(Attention::Waiting) => (theme::WARN(), "Needs you"),
        Some(Attention::Failed) => (theme::ERROR(), "Stopped with an error"),
        Some(Attention::Finished) => (theme::TEXT_PRIMARY(), "Done"),
        None if waiting(s) => (theme::WARN(), "Needs you"),
        None if s.thread.is_turn_running() => (theme::ACCENT(), "Working"),
        None if matches!(s.state, State::Failed(_) | State::Exited(_)) => {
            (theme::ERROR(), "Stopped with an error")
        }
        None => (theme::TEXT_MUTED(), "Idle"),
    }
}

/// An agent's display name from its id.
fn agent_name(agents: &Agents, id: &str) -> String {
    agents
        .list
        .iter()
        .find(|a| a.id == id)
        .map_or_else(|| id.to_owned(), |a| a.name.clone())
}

fn thread_title(meta: &Meta) -> String {
    if meta.title.is_empty() {
        "New thread".into()
    } else {
        meta.title.clone()
    }
}

/// How soon a second Esc stops the turn.
const ESC_AGAIN: Duration = Duration::from_secs(2);

/// The narrowest the conversation gets beside the Code column or the Environment card.
const CONVERSATION_MIN: f32 = 420.0;

/// How long the editor tints the lines an agent changed (ADR 0028).
const LIVE_FOR: Duration = Duration::from_secs(4);

/// One write by an agent: the file, the 0-based lines it changed, and when.
struct LiveEdit {
    /// The thread that wrote it: its tint stays while its turn runs.
    thread: String,
    path: PathBuf,
    lines: Vec<std::ops::Range<usize>>,
    at: Instant,
}

/// Takes in what one session's agent sent. File requests are answered from open buffers,
/// or from disk for files that aren't open.
fn poll_session(
    agents: &Agents,
    s: &mut Session,
    editors: &mut Editors,
    live: &mut Vec<LiveEdit>,
    out: &mut Vec<PanelEvent>,
) {
    {
        let agent = agent_name(agents, &s.thread.meta.agent);
        let log = |level, text| PanelEvent::AgentLog {
            agent: agent.clone(),
            level,
            text,
        };
        // What it costs, kept with the thread for the Usage page (ADR 0026).
        if let Some(u) = &s.usage {
            let cost = u
                .cost
                .as_ref()
                .map(|c| ((c.amount.max(0.0) * 1e6) as u64, c.currency.clone()));
            let context = Some((u.used, u.size));
            let m = &s.thread.meta;
            let changed = m.context != context || (cost.is_some() && m.cost != cost);
            // Only on a change: `edit_meta` compares a whole copy of the fields.
            changed.then(|| {
                s.thread.edit_meta(|m| {
                    if cost.is_some() {
                        m.cost = cost;
                    }
                    m.context = context;
                })
            });
        }
        for note in s.poll() {
            match note {
                Note::Read(r) => match editors.text_of(&r.path) {
                    Some(text) => r.respond(&text),
                    None => r.respond_from_disk(),
                },
                Note::Write(w) => {
                    // What was there, for the turn's Changes card. A file that exists but
                    // isn't text can't be put back, so it isn't listed.
                    let before = current_text(editors, &w.path);
                    let listed = before.is_some() || !w.path.exists();
                    let (path, content) = (w.path.clone(), w.content.clone());
                    let written = match editors.agent_write(&w.path, &w.content) {
                        None => w.write_to_disk(),
                        Some(status) if status.error => {
                            w.fail(&status.text);
                            out.push(log(Level::Error, status.text));
                            false
                        }
                        Some(_) => {
                            w.done();
                            true
                        }
                    };
                    if written && listed {
                        // The lines it changed, for the editor to show as they land.
                        let old = before.as_deref().unwrap_or("");
                        let small = |t: &str| t.lines().count() <= MARKS_MAX_LINES;
                        if small(old) && small(&content) {
                            let lines: Vec<_> = crate::git::gutter(old, &content)
                                .into_iter()
                                .map(|(r, _)| r)
                                .collect();
                            if !lines.is_empty() {
                                live.retain(|l| l.path != path);
                                live.push(LiveEdit {
                                    thread: s.thread.meta.id.clone(),
                                    path: path.clone(),
                                    lines,
                                    at: Instant::now(),
                                });
                            }
                        }
                        s.thread.record_write(&path, before, &content);
                    }
                }
                Note::Stderr(line) => out.push(log(Level::Info, line)),
                Note::Refused(msg) => out.push(log(Level::Warn, msg)),
                Note::Log(msg) => out.push(PanelEvent::Log(Level::Error, msg)),
            }
        }
    }
}

/// One row of the Tasks column, gathered before drawing.
struct TaskRow {
    path: Option<PathBuf>,
    id: String,
    title: String,
    sub: String,
    /// `None` for an earlier thread, which gets a ring.
    dot: Option<Color32>,
    selected: bool,
    /// Lower lists first: 0 needs you, 1 failed, 2 done, 3 working, 4 idle, 5 earlier.
    rank: u8,
    meta: Meta,
    running: bool,
    /// What a click does.
    click: Option<Click>,
    /// A background thread, by its index in `parked`.
    parked: Option<usize>,
}

impl AgentPanel {
    /// Every thread of the folder as a Tasks row, in list order.
    fn task_rows(&self) -> Vec<TaskRow> {
        let mut rows: Vec<TaskRow> = Vec::new();
        let live = |s: &Session, attention, parked: Option<usize>, rows: &mut Vec<TaskRow>| {
            let (dot, state) = task_state(s, attention);
            let rank = match state {
                "Needs you" => 0,
                "Stopped with an error" => 1,
                "Done" => 2,
                "Working" => 3,
                _ => 4,
            };
            let mut sub = format!("{} · {state}", self.name(&s.thread.meta.agent));
            if let Some(a) = &s.thread.meta.automation {
                sub = format!("{a} · {sub}");
            }
            rows.push(TaskRow {
                path: s.thread.file().map(Path::to_path_buf),
                id: s.thread.meta.id.clone(),
                title: thread_title(&s.thread.meta),
                sub,
                dot: Some(dot),
                selected: parked.is_none(),
                rank,
                meta: s.thread.meta.clone(),
                running: s.thread.is_turn_running(),
                click: parked.map(Click::SwitchThread),
                parked,
            });
        };
        // The shown thread, once it has something in it or an agent running.
        if let Some(s) = self
            .session
            .as_ref()
            .filter(|s| s.is_live() || !s.thread.items.is_empty())
        {
            live(s, None, None, &mut rows);
        }
        for (i, p) in self.parked.iter().enumerate() {
            live(&p.session, p.attention, Some(i), &mut rows);
        }
        for (path, meta) in &self.history {
            if rows.iter().any(|r| r.id == meta.id) {
                continue;
            }
            rows.push(TaskRow {
                path: Some(path.clone()),
                id: meta.id.clone(),
                title: thread_title(meta),
                sub: format!("{} · {}", self.name(&meta.agent), ago(meta.created)),
                dot: None,
                selected: false,
                rank: 5,
                meta: meta.clone(),
                running: false,
                click: Some(Click::Open(path.clone())),
                parked: None,
            });
        }
        // Stable: within a rank, the order above (newest first for earlier threads).
        let hubs: Vec<(String, usize, usize, usize)> = rows
            .iter()
            .filter(|h| h.meta.hub.is_some())
            .map(|h| {
                let ws: Vec<&TaskRow> = rows
                    .iter()
                    .filter(|w| w.meta.worker && w.meta.parent.as_deref() == Some(h.id.as_str()))
                    .collect();
                let need = ws.iter().filter(|w| w.rank <= 1).count();
                let working = ws.iter().filter(|w| w.rank == 3).count();
                (h.id.clone(), ws.len(), need, working)
            })
            .collect();
        for (id, n, need, working) in hubs {
            let Some(h) = rows.iter_mut().find(|r| r.id == id).filter(|_| n > 0) else {
                continue;
            };
            if need > 0 {
                h.dot = Some(theme::WARN());
                h.rank = 0;
                h.sub = format!("{} · {need} need you", h.sub);
            } else if working > 0 {
                h.dot = Some(theme::ACCENT());
                h.rank = h.rank.min(3);
                h.sub = format!("{} · {working}/{n} working", h.sub);
            } else {
                h.sub = format!("{} · {n} workers done", h.sub);
            }
        }
        rows.sort_by_key(|r| (!r.meta.pinned, r.rank));
        // Side chats go right under their thread.
        let (sides, mut out): (Vec<TaskRow>, Vec<TaskRow>) = rows
            .into_iter()
            .partition(|r| (r.meta.side || r.meta.worker) && r.meta.parent.is_some());
        for side in sides {
            let at = out
                .iter()
                .position(|r| Some(&r.id) == side.meta.parent.as_ref())
                .map_or(out.len(), |i| i + 1);
            out.insert(at, side);
        }
        out
    }

    /// The Code column (§4.35, ADR 0022 decision 4): the files the thread changed, and the
    /// picked one in a second view of the editor's own buffer.
    fn code(
        &mut self,
        ui: &mut Ui,
        editors: &mut Editors,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        if self.browser_mode {
            self.browser_pane(ui, clicks, out);
            return;
        }
        self.refresh_changed();
        let live = self
            .pane_path()
            .map(Path::to_path_buf)
            .map(|p| self.live_bands(&p, ui.ctx()))
            .unwrap_or_default();
        if let (Some((query, at)), Some(path)) = (
            self.pane_find.clone(),
            self.pane_path().map(Path::to_path_buf),
        ) {
            self.pane_find_strip(ui, editors, &path, query, at, out);
        }
        let items: &[Item] = self.session.as_ref().map_or(&[], |s| &s.thread.items);
        // The file left the editor's tabs: nothing to show.
        if let Some((path, _)) = &self.pane
            && editors.text_of(path).is_none()
        {
            self.pane = None;
        }
        let shown = self.pane_path().map(Path::to_path_buf);
        egui::Panel::top("agent-code-head")
            .exact_size(36.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(theme::BG_PANEL()))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add_space(12.0);
                    let Some(path) = &shown else {
                        soft::micro_label(ui, "Code", theme::TEXT_MUTED());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            if soft::pill(ui, "Browser", PillKind::Ghost, PillSize::Inline)
                                .on_hover_text("A browser for previews, which agents can use too")
                                .clicked()
                            {
                                clicks.push(Click::BrowserMode);
                            }
                        });
                        return;
                    };
                    let dirty = editors.bufs.iter().any(|b| &b.path == path && b.dirty);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        let kind = if dirty {
                            PillKind::Primary
                        } else {
                            PillKind::Disabled
                        };
                        if soft::pill(ui, "Save", kind, PillSize::Inline).clicked() && dirty {
                            clicks.push(Click::SavePane);
                        }
                        if soft::pill(ui, "Open in editor", PillKind::Ghost, PillSize::Inline)
                            .on_hover_text("Show this file in the main window")
                            .clicked()
                        {
                            clicks.push(Click::OpenInEditor);
                        }
                        let (code, diff) = if self.diff_mode {
                            (PillKind::Ghost, PillKind::Outlined)
                        } else {
                            (PillKind::Outlined, PillKind::Ghost)
                        };
                        if soft::pill(ui, "Browser", PillKind::Ghost, PillSize::Inline)
                            .on_hover_text("A browser for previews, which agents can use too")
                            .clicked()
                        {
                            clicks.push(Click::BrowserMode);
                        }
                        if soft::pill(ui, "Diff", diff, PillSize::Inline)
                            .on_hover_text("What the thread changed in this file; click a line to comment on it")
                            .clicked()
                        {
                            clicks.push(Click::DiffMode(true));
                        }
                        if soft::pill(ui, "Code", code, PillSize::Inline).clicked() {
                            clicks.push(Click::DiffMode(false));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            // No room left beside the buttons: the name is in the list below.
                            if ui.available_width() < 48.0 {
                                return;
                            }
                            let (g, _) = ui.allocate_exact_size(vec2(14.0, 24.0), Sense::hover());
                            paint::file_glyph(
                                ui.painter(),
                                g.center(),
                                paint::FileGlyph::for_path(path),
                            );
                            let name = file_name(path) + if dirty { " •" } else { "" };
                            ui.add(
                                Label::new(
                                    RichText::new(name)
                                        .font(theme::ui_font(theme::BODY))
                                        .color(theme::TEXT_PRIMARY()),
                                )
                                .truncate(),
                            )
                            .on_hover_text(path.display().to_string());
                        });
                    });
                });
            });
        if !self.view.changed.1.is_empty() {
            let rows = self.view.changed.1.len().min(5) as f32;
            egui::Panel::top("agent-code-files")
                .exact_size(36.0 + rows * 26.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(theme::BG_PANEL()))
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        let n = self.view.changed.1.len();
                        let label = format!(
                            "Changed in this thread · {n} {}",
                            if n == 1 { "file" } else { "files" }
                        );
                        soft::micro_label(ui, &label, theme::TEXT_MUTED());
                    });
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("agent-code-files")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            for (path, line, deleted) in &self.view.changed.1 {
                                let picked = shown.as_ref() == Some(path);
                                if changed_row(ui, &self.view.root, path, *deleted, picked)
                                    .clicked()
                                    && !deleted
                                {
                                    clicks.push(Click::Jump(path.clone(), *line));
                                }
                            }
                        });
                });
        }
        if self.diff_mode && self.pane.is_some() {
            egui::Panel::top("agent-diff-scope")
                .exact_size(30.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::NONE
                        .fill(theme::BG_PANEL())
                        .inner_margin(Margin::symmetric(12, 0)),
                )
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        let (last, all) = if self.diff_all {
                            (PillKind::Ghost, PillKind::Outlined)
                        } else {
                            (PillKind::Outlined, PillKind::Ghost)
                        };
                        if soft::pill(ui, "Last turn", last, PillSize::Inline).clicked() {
                            clicks.push(Click::DiffAll(false));
                        }
                        if soft::pill(ui, "All turns", all, PillSize::Inline)
                            .on_hover_text(
                                "From before the thread's first change to the file as it is now",
                            )
                            .clicked()
                        {
                            clicks.push(Click::DiffAll(true));
                        }
                    });
                });
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(theme::BG_CODE()))
                .show(ui, |ui| self.diff_pane(ui, editors, clicks));
            return;
        }
        let drawn = match &mut self.pane {
            Some((path, view)) => {
                view.decorations.live = live;
                // The lines the thread changed, against the text before its first change.
                let b = editors.bufs.iter().find(|b| &b.path == path);
                let key = b.map(|b| (b.text.revision(), items.len()));
                if key.is_some() && key != self.marks {
                    let now = Instant::now();
                    let due = *self.marks_due.get_or_insert(now + MARKS_REST);
                    if self.marks.is_none() || now >= due {
                        let before = items.iter().find_map(|i| match i {
                            Item::Changes { files, .. } => files.iter().find(|f| &f.path == path),
                            _ => None,
                        });
                        let small = b.is_some_and(|b| b.text.rope().len_lines() <= MARKS_MAX_LINES);
                        view.decorations.git = match (before, b) {
                            (Some(f), Some(b)) if small => crate::git::gutter(
                                f.before.as_deref().unwrap_or(""),
                                &b.text.text(),
                            ),
                            _ => Vec::new(),
                        };
                        self.marks = key;
                        self.marks_due = None;
                    } else {
                        ui.ctx().request_repaint_after(due - now);
                    }
                }
                egui::CentralPanel::default()
                    .frame(Frame::NONE.fill(theme::BG_CODE()))
                    .show(ui, |ui| editors.show_in(ui, path, view))
                    .inner
            }
            None => false,
        };
        if !drawn {
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(theme::BG_CODE()))
                .show(ui, |ui| {
                    let text = if self.view.changed.1.is_empty() {
                        "The files this thread changes show here."
                    } else {
                        "Pick a file to read and edit it here."
                    };
                    centered(ui, text, None);
                });
        }
    }

    // ------------------------------------------------------------------ drawing

    /// The whole window (§4.35, ADR 0022): Tasks, the conversation, Code, and a footer for
    /// the last status message.
    pub fn window(&mut self, ui: &mut Ui, editors: &mut Editors) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        self.browser_drawn = false;
        self.poll_page(&mut out);
        let mut clicks = Vec::new();
        self.notice_toast(ui.ctx());
        egui::Panel::left("agent-rail")
            .exact_size(48.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(theme::BG_CODE()))
            .show(ui, |ui| self.rail(ui, &mut clicks));
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::B)) {
            clicks.push(Click::FoldThreads);
        }
        if !self.threads_folded {
            egui::Panel::left("agent-tasks")
                .resizable(true)
                .default_size(264.0)
                .size_range(232.0..=400.0)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(theme::BG_PANEL()))
                .show(ui, |ui| self.tasks(ui, &mut clicks));
        }
        if self.page == Page::Chat {
            self.terminal_panel(ui, &mut clicks, &mut out);
        }
        // Ctrl+1 to Ctrl+8 open the rail's pages, in its order (ADR 0029).
        for (key, page) in [
            (Key::Num1, Page::Chat),
            (Key::Num2, Page::Inbox),
            (Key::Num3, Page::Board),
            (Key::Num4, Page::Automations),
            (Key::Num5, Page::GitHub),
            (Key::Num6, Page::Usage),
            (Key::Num7, Page::Folders),
            (Key::Num8, Page::Remote),
        ] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                clicks.push(Click::Page(page));
            }
        }
        // Ctrl+K searches the threads (ADR 0029).
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K)) {
            self.search_open = true;
            ui.memory_mut(|m| m.request_focus(Id::unique("agent-thread-search")));
        }
        // Ctrl+L puts the cursor in the message box (ADR 0029).
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::L)) {
            self.page = Page::Chat;
            self.focus = true;
        }
        // Ctrl+` opens and closes the terminal (ADR 0026).
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, Key::Backtick)) {
            clicks.push(Click::ToggleTerminal);
        }
        if self.page != Page::Chat {
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(theme::BG_CODE()))
                .show(ui, |ui| {
                    if self.folder.is_none() {
                        centered(ui, "Open a folder to plan work for agents.", None);
                    } else {
                        match self.page {
                            Page::Board => self.board_page(ui, &mut clicks),
                            Page::Inbox => self.inbox_page(ui, &mut clicks),
                            Page::Usage => self.usage_page(ui, &mut clicks),
                            Page::GitHub => self.github_page(ui, &mut clicks),
                            Page::Folders => self.folders_page(ui, &mut clicks),
                            Page::Remote => self.remote_page(ui, &mut clicks),
                            _ => self.automations_page(ui, &mut clicks),
                        }
                    }
                });
            let ctx = ui.ctx().clone();
            for click in clicks {
                self.apply(click, &ctx, editors, &mut out);
            }
            self.note(&out);
            return out;
        }
        self.start_early(ui.ctx(), &mut out);
        // Ctrl+F looks through the shown thread (ADR 0025), or, last clicked in the Code
        // column's file, through that file (ADR 0029).
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F)) {
            let at = ui.input(|i| i.pointer.interact_pos());
            let in_code = self.code_open
                && self.pane.is_some()
                && !self.diff_mode
                && !self.browser_mode
                && self.code_rect.zip(at).is_some_and(|(r, p)| r.contains(p));
            if in_code {
                let q = self.pane_find.take().map(|(q, _)| q).unwrap_or_default();
                self.pane_find = Some((q, 0));
                ui.memory_mut(|m| m.request_focus(Id::unique("agent-pane-find")));
            } else {
                let q = self.find.take().map(|(q, _)| q).unwrap_or_default();
                self.find = Some((q, 0));
                ui.memory_mut(|m| m.request_focus(find_id()));
            }
        }
        // What the rail and the Threads column leave: the Code column never takes the
        // conversation under CONVERSATION_MIN.
        let width = ui.available_rect_before_wrap().width();
        let split = self.split.is_some();
        // The browser and a thread side by side live in the Code column.
        if self.browser_mode || split {
            self.code_open = true;
        }
        if self.code_open {
            let hairline = Stroke::new(1.0, theme::LINE_HAIRLINE());
            egui::Panel::right("agent-code")
                .resizable(true)
                .default_size((width * 0.5).clamp(280.0, (width - CONVERSATION_MIN).max(280.0)))
                .size_range(280.0..=(width - CONVERSATION_MIN).max(280.0))
                .show_separator_line(false)
                .frame(Frame::NONE.fill(theme::BG_CODE()))
                .show(ui, |ui| {
                    self.code_rect = Some(ui.max_rect());
                    if split {
                        self.split_pane(ui, &mut clicks);
                    } else {
                        self.code(ui, editors, &mut clicks, &mut out);
                    }
                    let r = ui.max_rect();
                    ui.painter().vline(r.left() + 0.5, r.y_range(), hairline);
                });
        } else if self.env_open && width >= 300.0 + CONVERSATION_MIN {
            let margin = Margin {
                left: 0,
                right: 12,
                top: 12,
                bottom: 12,
            };
            egui::Panel::right("agent-env")
                .exact_size(300.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(theme::BG_CODE()).inner_margin(margin))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("agent-env")
                        .show(ui, |ui| self.env_card(ui, &mut clicks, &mut out));
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG_CODE()))
            .show(ui, |ui| {
                self.conversation(ui, editors, &mut clicks, &mut out)
            });
        let ctx = ui.ctx().clone();
        for click in clicks {
            self.apply(click, &ctx, editors, &mut out);
        }
        // Not laid out this frame (another page, side by side): the view hides.
        if !self.browser_drawn
            && let Some(b) = &mut self.browser
        {
            b.hide();
        }
        self.note(&out);
        out
    }

    /// The conversation alone, as the tests and the transcript benchmark draw it.
    #[cfg(test)]
    pub fn ui(&mut self, ui: &mut Ui, editors: &mut Editors) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        let mut clicks = Vec::new();
        self.conversation(ui, editors, &mut clicks, &mut out);
        let ctx = ui.ctx().clone();
        for click in clicks {
            self.apply(click, &ctx, editors, &mut out);
        }
        out
    }

    /// The middle column: one thread's header, worktree strip, transcript and composer.
    fn conversation(
        &mut self,
        ui: &mut Ui,
        editors: &Editors,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        let rect = ui.max_rect();
        self.take_drops(ui, rect, out);
        self.tab_strip(ui, clicks);
        egui::Panel::top("agent-header")
            .exact_size(44.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| self.top_bar(ui, clicks));
        self.strips(ui, clicks);
        self.pins_strip(ui, clicks);
        if let Some(work) = self
            .session
            .as_ref()
            .and_then(|s| s.thread.meta.worktree.clone())
        {
            let running = self.running();
            egui::Panel::top("agent-worktree")
                .exact_size(30.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(shell::column_frame(rect.width()))
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        soft::micro_label(ui, "Worktree", theme::TEXT_MUTED())
                            .on_hover_text(work.display().to_string());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let kind = if running {
                                PillKind::Disabled
                            } else {
                                PillKind::Ghost
                            };
                            if soft::pill(ui, "Remove", kind, PillSize::Inline)
                                .on_hover_text(
                                    "Delete the worktree and its files; asks first, saying \
                                     what isn't applied yet",
                                )
                                .clicked()
                                && !running
                            {
                                clicks.push(Click::RemoveWorktree);
                            }
                            if soft::pill(ui, "Apply to folder", kind, PillSize::Inline)
                                .on_hover_text(
                                    "Bring the worktree's changes since the last Apply into this \
                                     folder, all or nothing",
                                )
                                .clicked()
                                && !running
                            {
                                clicks.push(Click::ApplyWorktree);
                            }
                        });
                    });
                });
        }
        // Where checkpoints and worktrees would be: say why they aren't (ADR 0007, amended).
        if !self.trusted && self.folder.is_some() {
            egui::Panel::top("agent-restricted")
                .exact_size(30.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(shell::column_frame(rect.width()))
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        soft::micro_label(ui, "Restricted", theme::WARN());
                        ui.add(
                            Label::new(
                                RichText::new(
                                    "No checkpoints or worktree threads until you trust \
                                     this folder.",
                                )
                                .font(theme::ui_font(theme::SMALL))
                                .color(theme::TEXT_MUTED()),
                            )
                            .truncate(),
                        )
                        .on_hover_text(
                            "Checkpoints and worktrees run git, and git runs programs the \
                             repository's own config names. Trust the folder from the main \
                             window: the Restricted chip in its status bar.",
                        );
                    });
                });
        }
        let margin = Margin {
            left: 0,
            right: 0,
            top: 4,
            bottom: 10,
        };
        egui::Panel::bottom("agent-composer")
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(margin))
            .show(ui, |ui| {
                // The same column as the transcript's.
                let r = ui.max_rect();
                let side = shell::column_side(r.width());
                let column = Rect::from_min_max(
                    pos2(r.left() + side, r.top()),
                    pos2(r.right() - side, r.bottom()),
                );
                ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                    self.composer(ui, editors, clicks, out)
                });
            });
        egui::CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| self.transcript(ui, clicks));
    }

    fn apply(
        &mut self,
        click: Click,
        ctx: &egui::Context,
        editors: &mut Editors,
        out: &mut Vec<PanelEvent>,
    ) {
        match click {
            Click::Answer(index, id) => {
                if let Some(s) = &mut self.session {
                    s.answer(index, &id);
                }
            }
            Click::Toggle(i) => {
                if !self.view.open.remove(&i) {
                    self.view.open.insert(i);
                }
            }
            Click::ShowAll(i) => {
                self.view.show_all.insert(i);
            }
            Click::Jump(path, line) => self.show_file(editors, &path, line, out),
            Click::DeleteThread(path, title) => match self.delete_needs_trust(&path) {
                Some(events) => {
                    self.note(&events);
                    out.extend(events);
                }
                None => out.push(PanelEvent::ConfirmDelete { path, title }),
            },
            Click::OpenInEditor => {
                if let Some((path, _)) = &self.pane {
                    let line = editors
                        .bufs
                        .iter()
                        .find(|b| &b.path == path)
                        .map_or(1, |b| crate::code_view::caret(&b.text).0);
                    out.push(PanelEvent::Jump(path.clone(), line));
                }
            }
            Click::SavePane => {
                if let Some((path, _)) = &self.pane {
                    out.push(PanelEvent::Save(path.clone()));
                }
            }
            Click::Restart => {
                self.not_ready = None;
                self.start(ctx);
            }
            Click::Login(line) => out.push(PanelEvent::RunInTerminal(line)),
            Click::SetMode(id) => {
                self.mode_confirm = None;
                if let Some(s) = &self.session {
                    s.set_mode(&id);
                }
            }
            Click::AskMode(id, name) => self.mode_confirm = Some((id, name)),
            Click::CancelMode => self.mode_confirm = None,
            Click::Send => self.send(ctx, editors, out),
            Click::Stop => self.stop(),
            Click::NewThread(id) => self.new_thread(&id, out),
            Click::Open(path) => self.open_thread(&path, out),
            Click::ToggleFile(i, f) => {
                if !self.view.files_open.remove(&(i, f)) {
                    self.view.files_open.insert((i, f));
                }
            }
            Click::SwitchThread(i) => self.switch_to(i, out),
            Click::SetConfig(id, value) => {
                if let Some(s) = &mut self.session {
                    s.set_config(&id, value);
                }
            }
            Click::NewWorktreeThread(id) => self.new_worktree_thread(&id, out),
            Click::ApplyWorktree => {
                self.apply_worktree(out);
            }
            Click::RemoveWorktree => self.ask_remove_worktree(out),
            Click::RejectHunk(item, file, hunk) => {
                out.push(PanelEvent::RejectHunk { item, file, hunk });
            }
            Click::Page(page) => {
                self.page = page;
                if page == Page::Folders {
                    self.folders = None;
                }
                if page == Page::GitHub && self.gh.is_none() {
                    self.gh_refresh(ctx, out);
                }
                if page != Page::Chat {
                    self.board = self
                        .threads_dir()
                        .map(|d| crate::board::Board::load(&d))
                        .unwrap_or_default();
                }
            }
            Click::Rename(path, title) => self.renaming = Some((path, title)),
            Click::CancelRename => self.renaming = None,
            Click::CommitRename => {
                if let Some((path, name)) = self.renaming.take() {
                    let name: String = name.trim().chars().take(60).collect();
                    if !name.is_empty() {
                        self.edit_thread(&path, |m| m.title = name, out);
                    }
                }
            }
            Click::Pin(path) => self.edit_thread(&path, |m| m.pinned = !m.pinned, out),
            Click::Archive(path) => self.edit_thread(&path, |m| m.archived = !m.archived, out),
            Click::ShowArchived => self.show_archived = !self.show_archived,
            Click::Split(i) => {
                self.split = self.parked.get(i).map(|p| p.session.thread.meta.id.clone());
            }
            Click::Unsplit => self.split = None,
            Click::ToggleTurn(i) => {
                if !self.view.turns_open.remove(&i) {
                    self.view.turns_open.insert(i);
                }
            }
            Click::Copy(i) => {
                let text = self
                    .session
                    .as_ref()
                    .and_then(|s| match s.thread.items.get(i)? {
                        Item::User { text, .. } | Item::Agent { text } | Item::Thought { text } => {
                            Some(text.clone())
                        }
                        other => Some(crate::thread::transcript_text(std::slice::from_ref(other))),
                    });
                if let Some(t) = text {
                    ctx.copy_text(t);
                    out.push(PanelEvent::Status("Copied".into(), false));
                }
            }
            Click::Fork(i) => self.fork(i, false, out),
            Click::SideChat => {
                let n = self.session.as_ref().map_or(0, |s| s.thread.items.len());
                self.fork(n, true, out);
            }
            Click::EditResend(i) => {
                let text = self
                    .session
                    .as_ref()
                    .and_then(|s| match s.thread.items.get(i) {
                        Some(Item::User { text, .. }) => Some(text.clone()),
                        _ => None,
                    });
                if let Some(text) = text {
                    self.fork(i, false, out);
                    self.composer = text;
                }
            }
            Click::RevertTo(i) => {
                let (turns, files) = self.changes_from(i);
                if turns == 0 {
                    out.push(PanelEvent::Status(
                        "No file changed from this message on".into(),
                        false,
                    ));
                } else {
                    out.push(PanelEvent::ConfirmRevert {
                        item: i,
                        turns,
                        files,
                    });
                }
            }
            Click::Export => self.export(out),
            Click::Unqueue(i, edit) => {
                if let Some(text) = self.session.as_mut().and_then(|s| s.unqueue(i))
                    && edit
                {
                    self.composer = text;
                    self.focus = true;
                }
            }
            Click::AttachFiles => self.attach_files(out),
            Click::RemoveFile(i) => {
                if i < self.files.len() {
                    self.files.remove(i);
                }
            }
            Click::ClearComments => self.comments.clear(),
            Click::Reviewed(id) => {
                if let Some(p) = self
                    .parked
                    .iter_mut()
                    .find(|p| p.session.thread.meta.id == id)
                {
                    p.attention = None;
                }
            }
            Click::FoldThreads => self.threads_folded = !self.threads_folded,
            Click::DropComment(i) => {
                if i < self.comments.len() {
                    self.comments.remove(i);
                }
            }
            Click::ToggleFollow => {
                self.follow = !self.follow;
                self.followed = None;
            }
            Click::DiffMode(on) => {
                self.diff_mode = on;
                self.browser_mode = false;
                self.code_open = true;
            }
            Click::DiffAll(on) => self.diff_all = on,
            Click::Comment(path, line) => {
                let had = self
                    .comments
                    .iter()
                    .find(|(p, l, _, _)| *p == path && *l == line)
                    .map(|(_, _, c, _)| c.clone())
                    .unwrap_or_default();
                self.commenting = Some((path, line, had));
            }
            Click::CancelComment => self.commenting = None,
            Click::AddComment => {
                if let Some((path, line, text)) = self.commenting.take()
                    && !text.trim().is_empty()
                {
                    let code = current_text(editors, &path)
                        .and_then(|t| t.lines().nth(line.saturating_sub(1)).map(str::to_owned))
                        .unwrap_or_default();
                    self.comments
                        .retain(|(p, l, _, _)| !(*p == path && *l == line));
                    self.comments.push((
                        path,
                        line,
                        text.trim().to_owned(),
                        code.trim().to_owned(),
                    ));
                }
            }
            Click::CancelCommit => self.commit_msg = None,
            Click::SetGoalBox => {
                self.goal_edit = Some(
                    self.session
                        .as_ref()
                        .and_then(|s| s.thread.meta.goal.clone())
                        .unwrap_or_default(),
                );
            }
            Click::CancelGoal => self.goal_edit = None,
            Click::CloseFind => {
                self.find = None;
                self.focus = true;
            }
            Click::FindStep(back) => self.find_step(Some(back)),
            Click::FindFirst => self.find_step(None),
            Click::CommitBox => {
                if self.commit_msg.is_none() {
                    let title = self
                        .session
                        .as_ref()
                        .map(|s| s.thread.meta.title.clone())
                        .unwrap_or_default();
                    self.commit_msg = Some(title);
                }
            }
            Click::AskGit(ask) => {
                self.git_confirm = Some(ask);
                self.branch_new = None;
            }
            Click::CancelGitAsk => self.git_confirm = None,
            Click::BranchBox => {
                self.branch_new = Some(String::new());
                self.git_confirm = None;
            }
            Click::CancelBranch => self.branch_new = None,
            Click::CommitToggle(path) => {
                if !self.commit_skip.remove(&path) {
                    self.commit_skip.insert(path);
                }
            }
            Click::Git(ask) => {
                match &ask {
                    GitAsk::Commit(m, _) if m.trim().is_empty() => {
                        out.push(PanelEvent::Status(
                            "Write a commit message first".into(),
                            true,
                        ));
                        return;
                    }
                    GitAsk::Commit(_, paths) if paths.is_empty() => {
                        out.push(PanelEvent::Status(
                            "Tick at least one file to commit".into(),
                            true,
                        ));
                        return;
                    }
                    GitAsk::NewBranch(name) if name.trim().is_empty() => {
                        out.push(PanelEvent::Status(
                            "Write the new branch's name".into(),
                            true,
                        ));
                        return;
                    }
                    _ => {}
                }
                self.commit_msg = None;
                self.commit_skip.clear();
                self.git_confirm = None;
                self.branch_new = None;
                if self.trusted {
                    out.push(PanelEvent::Git(ask));
                } else {
                    out.push(PanelEvent::Status(
                        "Trust this folder to use git: it runs programs the repository names."
                            .into(),
                        false,
                    ));
                    out.push(PanelEvent::AskTrust);
                }
            }
            Click::SetGoal(goal) => {
                self.goal_edit = None;
                if let Some(s) = &mut self.session {
                    let goal = goal.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty());
                    let id = s.thread.meta.id.clone();
                    s.thread.edit_meta(|m| {
                        m.keep_going &= goal.is_some();
                        m.goal = goal;
                    });
                    self.continues.remove(&id);
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
            }
            Click::KeepGoing => {
                if let Some(s) = &mut self.session {
                    s.thread
                        .edit_meta(|m| m.keep_going = !m.keep_going && m.goal.is_some());
                    self.continues.remove(&s.thread.meta.id.clone());
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
            }
            Click::Board(b) => self.board_click(b, ctx, editors, out),
            c @ (Click::ToggleTerminal | Click::RestartTerminal | Click::SendTermOutput) => {
                self.term_click(&c, out)
            }
            Click::DropTermOutput => self.term_text = None,
            Click::CloseTab(id) => self.tabs.retain(|t| *t != id),
            Click::ShowThread(id) => self.show_thread(&id, out),
            Click::Snooze(path, minutes) => {
                let (now, tod) = (
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs()),
                    crate::board::local_tod().unwrap_or(0),
                );
                let until = more::snooze_end(minutes, now, tod);
                self.edit_thread(&path, |m| m.snooze_until = Some(until), out);
                out.push(PanelEvent::Status(
                    "Snoozed: it comes back with a reminder".into(),
                    false,
                ));
            }
            Click::PinMessage(i) => {
                if let Some(s) = &mut self.session {
                    s.thread.edit_meta(|m| {
                        if let Some(k) = m.pins.iter().position(|&p| p == i) {
                            m.pins.remove(k);
                        } else {
                            m.pins.push(i);
                            m.pins.sort_unstable();
                        }
                    });
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
            }
            Click::Quote(i) => {
                let text = self
                    .session
                    .as_ref()
                    .and_then(|s| searchable(s.thread.items.get(i)?).map(str::to_owned));
                if let Some(t) = text {
                    let quoted: String = t.lines().map(|l| format!("> {l}\n")).collect();
                    if !self.composer.is_empty() && !self.composer.ends_with('\n') {
                        self.composer.push('\n');
                    }
                    self.composer += &quoted;
                    self.composer.push('\n');
                    self.focus = true;
                }
            }
            Click::GoTo(i) => {
                if let Some(user) = self.session.as_ref().and_then(|s| {
                    s.thread.items[..=i.min(s.thread.items.len().saturating_sub(1))]
                        .iter()
                        .rposition(|x| matches!(x, Item::User { .. }))
                }) {
                    self.view.turns_open.insert(user);
                }
                self.scroll_to = Some(i);
            }
            Click::Resume => self.resume_all(ctx, out),
            Click::DismissResume => self.dismiss_resume(out),
            Click::Continue => {
                self.composer = "Go on where you stopped.".into();
                self.send(ctx, editors, out);
            }
            Click::HandOff(agent) => self.hand_off(&agent, out),
            Click::Pick(i, choice) => {
                if let Some(s) = &mut self.session {
                    s.thread.pick(i, &choice);
                }
                self.composer = choice;
                self.send(ctx, editors, out);
            }
            Click::GhRefresh => self.gh_refresh(ctx, out),
            Click::FoldersRefresh => self.folders = None,
            Click::RemoteToggle => self.remote_toggle(ctx, out),
            Click::CodeOpen => self.code_open = true,
            Click::SideToggle => {
                if self.code_open {
                    self.code_open = false;
                    self.browser_mode = false;
                    self.split = None;
                } else {
                    self.env_open = !self.env_open;
                }
            }
            c @ (Click::BrowserMode | Click::BrowserGo | Click::SendPage) => {
                self.browser_click(c, out)
            }
            Click::DropPage => self.page_text = None,
            Click::ToggleComputer => {
                if let Some(s) = &mut self.session {
                    s.thread.edit_meta(|m| m.computer = !m.computer);
                    let on = s.thread.meta.computer;
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                    out.push(PanelEvent::Status(
                        if on {
                            "Computer use is on for this thread: its agent may see the screen \
                             and use the mouse and keyboard. Each action is logged here."
                        } else {
                            "Computer use is off for this thread"
                        }
                        .into(),
                        on,
                    ));
                }
            }
            Click::Snap(w) => {
                let shot = match &w {
                    Some(w) => crate::screen::window(w),
                    None => crate::screen::screen(),
                };
                match shot.and_then(|s| s.png(1600)) {
                    Ok((png, _)) => {
                        let name = w.map_or_else(
                            || "Screen".to_owned(),
                            |w| w.title.chars().take(30).collect(),
                        );
                        self.images
                            .push((format!("{name}.png"), "image/png".into(), png));
                    }
                    Err(e) => out.push(PanelEvent::Status(e, true)),
                }
            }
            Click::OtherFolder(folder, thread) => {
                out.push(PanelEvent::OpenFolder { folder, thread });
            }
            Click::GhSend(text, send) => {
                let agent = self.current.clone();
                self.page = Page::Chat;
                self.new_thread(&agent, out);
                self.composer = text;
                self.focus = true;
                if send {
                    self.send(ctx, editors, out);
                }
            }
            Click::GhAutofix(n) => {
                if let Some(i) = self.board.autofix.iter().position(|a| a.number == n) {
                    self.board.autofix.remove(i);
                } else {
                    self.board.autofix.push(crate::board::AutoFix {
                        number: n,
                        tried: String::new(),
                    });
                }
                if let Some(dir) = self.threads_dir()
                    && let Err(e) = self.board.save(&dir)
                {
                    out.push(PanelEvent::Status(e, true));
                }
            }
            Click::HubBox => self.hub_box = Some((String::new(), 3)),
            Click::CancelHub => self.hub_box = None,
            Click::StartHub => {
                if self
                    .hub_box
                    .as_ref()
                    .is_some_and(|(g, _)| g.trim().is_empty())
                {
                    out.push(PanelEvent::Status(
                        "Write the goal the workers share first".into(),
                        true,
                    ));
                } else if let Some((goal, n)) = self.hub_box.take() {
                    let agent = self.current.clone();
                    self.new_thread(&agent, out);
                    if let Some(s) = &mut self.session {
                        let title: String =
                            format!("Hub: {}", goal.trim()).chars().take(60).collect();
                        s.thread.edit_meta(|m| {
                            m.hub = Some(n);
                            m.title = title;
                        });
                    }
                    self.composer = tools::hub_prompt(goal.trim(), n);
                    self.send(ctx, editors, out);
                }
            }
            Click::AnswerIn(id, i, option) => {
                let parked = self.parked.iter_mut().map(|p| &mut p.session);
                if let Some(s) = self
                    .session
                    .iter_mut()
                    .chain(parked)
                    .find(|s| s.thread.meta.id == id)
                {
                    s.answer(i, &option);
                }
            }
            Click::Reject(i, ALL_FILES) => {
                let (n, also) = self.files_left(i);
                if n > 0 || !also.is_empty() {
                    out.push(PanelEvent::ConfirmReject {
                        item: i,
                        // None of the thread's own left: the sheet asks about the rest.
                        file: if n == 0 { EVERY_FILE } else { ALL_FILES },
                        name: format!("{n} {}", if n == 1 { "file" } else { "files" }),
                        created: false,
                        attributed: true,
                        also,
                    });
                }
            }
            Click::Reject(i, f) => {
                self.catch_up(editors, i, f);
                let Some(c) = self.change(i, f) else { return };
                // Only a file that still holds what the turn left can be put back.
                if self.untouched(editors, i, &c) {
                    out.push(PanelEvent::ConfirmReject {
                        item: i,
                        file: f,
                        name: file_name(&c.path),
                        created: c.before.is_none(),
                        attributed: c.is_own(),
                        also: Vec::new(),
                    });
                } else {
                    self.view.stale.insert((i, f));
                    out.push(PanelEvent::Status(stale_text(&file_name(&c.path)), true));
                }
            }
        }
    }

    /// File `file` of the Changes item at `item`.
    fn change(&self, item: usize, file: usize) -> Option<FileChange> {
        match self.session.as_ref()?.thread.items.get(item)? {
            Item::Changes { files, .. } => files.get(file).cloned(),
            _ => None,
        }
    }

    /// The Changes item's checkpoints, when it has them.
    fn refs(&self, item: usize) -> Option<TurnRefs> {
        match self.session.as_ref()?.thread.items.get(item)? {
            Item::Changes { checkpoint, .. } => checkpoint.clone(),
            _ => None,
        }
    }

    /// What Restore all can put back of the Changes item at `item`, of the files not
    /// rejected yet: how many are this thread's own ([`FileChange::is_own`]), and the names
    /// of the unclaimed ones ([`FileChange::unclaimed`]) it puts back only when asked.
    fn files_left(&self, item: usize) -> (usize, Vec<String>) {
        match self.session.as_ref().and_then(|s| s.thread.items.get(item)) {
            Some(Item::Changes { files, .. }) => {
                let left = || files.iter().filter(|f| !f.rejected);
                let also = left().filter(|f| f.unclaimed());
                (
                    left().filter(|f| f.is_own()).count(),
                    also.map(|f| file_name(&f.path)).collect(),
                )
            }
            _ => (0, Vec::new()),
        }
    }

    /// Whether the file still holds what the turn left: the agent's text, the turn's bytes
    /// (binary, through its checkpoint), or no file when the turn deleted it.
    /// After a Ctrl+Z of an Undo this part, the file holds an earlier `after`: the card
    /// takes it back, so the file's other undos still work (ADR 0029).
    fn catch_up(&mut self, editors: &Editors, item: usize, file: usize) {
        let Some(c) = self.change(item, file) else {
            return;
        };
        let Some(now) = current_text(editors, &c.path) else {
            return;
        };
        if now == c.after {
            return;
        }
        if let Some(k) = c.earlier.iter().position(|e| *e == now)
            && let Some(s) = &mut self.session
        {
            s.thread.restore_after(item, file, k);
            self.view.stale.remove(&(item, file));
        }
    }

    fn untouched(&self, editors: &Editors, item: usize, c: &FileChange) -> bool {
        if c.binary {
            let (Some(r), Some(s)) = (self.refs(item), &self.session) else {
                return false;
            };
            return crate::checkpoint::file_at(s.thread.meta.work_folder(), &r.after, &c.path).ok()
                == Some(std::fs::read(&c.path).ok());
        }
        if c.deleted {
            return !c.path.exists();
        }
        current_text(editors, &c.path).as_deref() == Some(c.after.as_str())
    }

    /// `Reject file`, confirmed (§4.26 Changes card): the file goes back to how it was
    /// before the turn, into the open buffer as one undo step (then saved) or onto disk. A
    /// file the turn created is deleted; a binary one comes back from the turn's checkpoint.
    /// Nothing happens if it changed since. [`ALL_FILES`] does it for every file of the
    /// thread's own left ("Restore all", ADR 0016), [`EVERY_FILE`] for the unclaimed ones too.
    /// A file the turn created that isn't the thread's own goes to the Recycle Bin.
    pub fn reject(&mut self, item: usize, file: usize, editors: &mut Editors) -> Vec<PanelEvent> {
        if file == ALL_FILES || file == EVERY_FILE {
            let files = match self.session.as_ref().and_then(|s| s.thread.items.get(item)) {
                Some(Item::Changes { files, .. }) => files.clone(),
                _ => Vec::new(),
            };
            let (mut done, mut out) = (0, Vec::new());
            let (mut changed, mut unattributed) = (Vec::new(), Vec::new());
            for (f, c) in files.iter().enumerate().filter(|(_, c)| !c.rejected) {
                // Not this thread's alone: only its own Reject file, which asks, puts it back,
                // unless the user named it on Restore all's sheet.
                if !c.is_own() && !(file == EVERY_FILE && c.unclaimed()) {
                    unattributed.push(file_name(&c.path));
                    continue;
                }
                let ev = self.reject(item, f, editors);
                if ev.iter().any(|e| matches!(e, PanelEvent::Status(_, false))) {
                    done += 1;
                } else {
                    changed.push(file_name(&c.path));
                }
                out.extend(
                    ev.into_iter()
                        .filter(|e| !matches!(e, PanelEvent::Status(..))),
                );
            }
            let skipped = !changed.is_empty() || !unattributed.is_empty();
            out.push(PanelEvent::Status(
                restore_summary(done, &changed, &unattributed),
                skipped,
            ));
            return out;
        }
        let Some(c) = self.change(item, file) else {
            return Vec::new();
        };
        let name = file_name(&c.path);
        if !self.untouched(editors, item, &c) {
            self.view.stale.insert((item, file));
            return vec![PanelEvent::Status(stale_text(&name), true)];
        }
        let refs = self.refs(item);
        let back = if c.is_own() {
            format!("Rejected the agent's changes to {name}")
        } else {
            format!("Put {name} back to before the turn")
        };
        let done = match (&c.before, c.binary) {
            (_, true) => match (&refs, &self.session) {
                (Some(r), Some(s)) => crate::checkpoint::restore_in(
                    s.thread.meta.work_folder(),
                    &r.before,
                    std::slice::from_ref(&c.path),
                )
                .map(|()| back),
                _ => Err(format!("{name} has no checkpoint to restore from")),
            },
            (Some(text), false) => match editors.agent_write(&c.path, text) {
                Some(status) if status.error => Err(status.text),
                Some(_) => Ok(back),
                None => crate::files::write_atomic(&c.path, text.as_bytes())
                    .map(|()| back)
                    .map_err(|e| format!("Couldn't write {name}: {e}")),
            },
            (None, false) if c.is_own() => std::fs::remove_file(&c.path)
                .map(|()| format!("Deleted {name}"))
                .map_err(|e| format!("Couldn't delete {name}: {e}")),
            // Maybe not the thread's: never deleted for good.
            (None, false) => {
                to_bin(&c.path).map(|()| format!("Moved {name} to the {}", crate::app::BIN))
            }
        };
        let mut out = Vec::new();
        match done {
            Ok(msg) => {
                if let Some(s) = &mut self.session {
                    s.thread.reject(item, file);
                    if let Err(e) = s.thread.flush() {
                        out.push(PanelEvent::Log(Level::Error, e));
                    }
                }
                // The user's own change now, for any turn running meanwhile.
                self.tell_others(None, std::slice::from_ref(&c.path));
                out.push(PanelEvent::Status(msg, false));
            }
            Err(e) => out.push(PanelEvent::Status(e, true)),
        }
        out
    }

    /// The agent chip's dot (§4.26): mint running, muted not started, warn not logged in,
    /// error when it can't start or exited.
    fn dot(&self, id: &str) -> Color32 {
        if self.not_ready.is_some() {
            return theme::ERROR();
        }
        if let Some(s) = self.session.as_ref().filter(|s| s.thread.meta.agent == id) {
            match &s.state {
                State::NotLoggedIn => return theme::WARN(),
                State::Failed(_) | State::Exited(_) => return theme::ERROR(),
                _ if s.is_live() => return theme::ACCENT_DOT(),
                _ => {}
            }
        }
        let i = self.agents.list.iter().position(|a| a.id == id);
        match i.and_then(|i| self.ready.get(i)) {
            Some(Err(_)) => theme::ERROR(),
            _ => theme::TEXT_MUTED(),
        }
    }

    /// The header's `Thread` menu (ADR 0025): side chat, goal, export, and git.
    fn thread_menu(&self, anchor: &egui::Response, clicks: &mut Vec<Click>) {
        let has = self
            .session
            .as_ref()
            .is_some_and(|s| !s.thread.items.is_empty());
        let goal = self
            .session
            .as_ref()
            .and_then(|s| s.thread.meta.goal.clone());
        egui::Popup::menu(anchor).show(|ui| {
            if ui
                .add_enabled(has, egui::Button::new("Side chat"))
                .on_hover_text(
                    "A quick question beside this thread, with its conversation; this one is \
                     left as it is",
                )
                .clicked()
            {
                clicks.push(Click::SideChat);
            }
            let label = if goal.is_some() {
                "Change goal…"
            } else {
                "Set goal…"
            };
            if ui
                .add_enabled(self.session.is_some(), egui::Button::new(label))
                .on_hover_text(
                    "What the thread works toward. With Keep going on, each turn starts the \
                     next until the agent says it is met.",
                )
                .clicked()
            {
                clicks.push(Click::SetGoalBox);
            }
            if ui.add_enabled(has, egui::Button::new("Export…")).clicked() {
                clicks.push(Click::Export);
            }
            let computer = self
                .session
                .as_ref()
                .is_some_and(|s| s.thread.meta.computer);
            let label = if computer {
                "Computer use: on"
            } else {
                "Computer use: off"
            };
            if ui
                .add_enabled(self.session.is_some(), egui::Button::new(label))
                .on_hover_text(
                    "On: this thread's agent may look at your screen and use the mouse and \
                     keyboard, through Atoma Code's computer_ tools. Every action is logged in \
                     the thread. Turn it off to stop it.",
                )
                .clicked()
            {
                clicks.push(Click::ToggleComputer);
            }
            ui.separator();
            ui.label(
                RichText::new("Git, in this folder")
                    .font(theme::ui_font(theme::CAPTION))
                    .color(theme::TEXT_MUTED()),
            );
            self.git_menu(ui, clicks);
        });
    }

    /// The strips under the header (ADR 0025): the find bar, the goal, the commit box.
    fn strips(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let width = ui.max_rect().width();
        let strip = |id: &'static str| {
            egui::Panel::top(id)
                .exact_size(32.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(shell::column_frame(width))
        };
        if self.find.is_some() {
            let items: &[Item] = self.session.as_ref().map_or(&[], |s| &s.thread.items);
            let (q, at) = self.find.clone().unwrap_or_default();
            let n = find_matches(items, &q.to_lowercase()).len();
            strip("agent-find").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "Find", theme::TEXT_MUTED());
                    let Some((query, _)) = &mut self.find else {
                        return;
                    };
                    let edit = ui.add(
                        TextEdit::singleline(query)
                            .id(find_id())
                            .hint_text("In this thread")
                            .desired_width((ui.available_width() - 330.0).max(80.0)),
                    );
                    paint::name_input(&edit, "Find in this thread");
                    let count = if q.is_empty() {
                        String::new()
                    } else if n == 0 {
                        "No match".into()
                    } else {
                        format!("{} of {n}", at.min(n - 1) + 1)
                    };
                    ui.label(
                        RichText::new(count)
                            .font(theme::ui_font(theme::SMALL))
                            .color(theme::TEXT_MUTED()),
                    );
                    let (enter, shift, esc) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter),
                            i.modifiers.shift,
                            i.key_pressed(Key::Escape),
                        )
                    });
                    let focused = edit.has_focus() || edit.lost_focus();
                    if soft::pill(ui, "Previous", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::FindStep(true));
                    }
                    if soft::pill(ui, "Next", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::FindStep(false));
                    }
                    if focused && enter {
                        clicks.push(Click::FindStep(shift));
                        edit.request_focus();
                    }
                    if edit.changed() {
                        clicks.push(Click::FindFirst);
                    }
                    if soft::pill(ui, "Close", PillKind::Ghost, PillSize::Inline).clicked()
                        || (focused && esc)
                    {
                        clicks.push(Click::CloseFind);
                    }
                });
            });
        }
        if let Some(goal) = &mut self.goal_edit {
            strip("agent-goal-edit").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "Goal", theme::TEXT_MUTED());
                    let edit = ui.add(
                        TextEdit::singleline(goal)
                            .hint_text("What the thread works toward")
                            .desired_width((ui.available_width() - 140.0).max(80.0)),
                    );
                    paint::name_input(&edit, "The thread's goal");
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if soft::pill(ui, "Set", PillKind::Primary, PillSize::Inline).clicked() || enter
                    {
                        clicks.push(Click::SetGoal(Some(goal.clone())));
                    }
                    if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::CancelGoal);
                    }
                });
            });
        } else if let Some(m) = self.session.as_ref().map(|s| &s.thread.meta)
            && let Some(goal) = &m.goal
        {
            let keep = m.keep_going;
            strip("agent-goal").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "Goal", theme::ACCENT());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft::pill(ui, "Clear", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::SetGoal(None));
                        }
                        let (label, kind) = if keep {
                            ("Keep going: on", PillKind::Outlined)
                        } else {
                            ("Keep going: off", PillKind::Ghost)
                        };
                        if soft::pill(ui, label, kind, PillSize::Inline)
                            .on_hover_text(format!(
                                "On: when a turn ends well, the next starts by itself, until \
                                 the agent says {GOAL_MET} or {MAX_CONTINUES} turns ran. Stop \
                                 ends it."
                            ))
                            .clicked()
                        {
                            clicks.push(Click::KeepGoing);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(goal)
                                        .font(theme::ui_font(theme::SMALL))
                                        .color(theme::TEXT_SECONDARY()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        }
        if let Some((goal, n)) = &mut self.hub_box {
            strip("agent-hub").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "Hub", theme::TEXT_MUTED());
                    let edit = ui.add(
                        TextEdit::singleline(goal)
                            .hint_text("The goal the workers share")
                            .desired_width((ui.available_width() - 330.0).max(80.0)),
                    );
                    paint::name_input(&edit, "The hub's goal");
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.add(egui::Slider::new(n, 1..=8).text("workers"));
                    if soft::pill(ui, "Start", PillKind::Primary, PillSize::Inline).clicked()
                        || enter
                    {
                        clicks.push(Click::StartHub);
                    }
                    if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::CancelHub);
                    }
                });
            });
        }
        if self.commit_msg.is_some() {
            let files = self.commit_files();
            let picked: Vec<String> = files
                .iter()
                .filter(|(p, _)| !self.commit_skip.contains(p))
                .map(|(p, _)| p.clone())
                .collect();
            let rows = files.len().clamp(1, 6) as f32;
            let branch = self.git_branch();
            let msg = self.commit_msg.as_mut().unwrap_or_else(|| unreachable!());
            egui::Panel::top("agent-commit")
                .exact_size(36.0 + rows * 22.0 + 8.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(shell::column_frame(width))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_height(32.0);
                        soft::micro_label(ui, "Commit", theme::TEXT_MUTED());
                        let edit = ui.add(
                            TextEdit::singleline(msg)
                                .hint_text("What these changes do")
                                .desired_width((ui.available_width() - 230.0).max(80.0)),
                        );
                        paint::name_input(&edit, "The commit message");
                        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let n = picked.len();
                        let label = format!(
                            "Commit {n} {} to {branch}",
                            if n == 1 { "file" } else { "files" }
                        );
                        let kind = if n > 0 {
                            PillKind::Primary
                        } else {
                            PillKind::Disabled
                        };
                        if soft::pill(ui, &label, kind, PillSize::Inline)
                            .on_hover_text(
                                "Stage the ticked files and commit them here. Nothing is pushed.",
                            )
                            .clicked()
                            || (enter && n > 0)
                        {
                            clicks.push(Click::Git(GitAsk::Commit(msg.clone(), picked.clone())));
                        }
                        if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::CancelCommit);
                        }
                    });
                    ScrollArea::vertical()
                        .id_salt("agent-commit-files")
                        .max_height(rows * 22.0)
                        .show(ui, |ui| {
                            if files.is_empty() {
                                muted(ui, "Nothing changed in this folder.");
                            }
                            for (path, mine) in &files {
                                let mut on = !self.commit_skip.contains(path);
                                ui.horizontal(|ui| {
                                    if ui.checkbox(&mut on, path.as_str()).changed() {
                                        clicks.push(Click::CommitToggle(path.clone()));
                                    }
                                    if *mine {
                                        muted(ui, "this thread");
                                    }
                                });
                            }
                        });
                });
        }
        // A mode that skips every question asks first (ADR 0029).
        if let Some((id, name)) = self.mode_confirm.clone() {
            strip("agent-mode-ask").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add(
                        Label::new(
                            RichText::new(format!(
                                "{name}: the agent runs commands and changes files without \
                                 asking you anything. Switch?"
                            ))
                            .font(theme::ui_font(theme::SMALL))
                            .color(theme::WARN()),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::CancelMode);
                        }
                        if soft::pill(
                            ui,
                            &format!("Switch to {name}"),
                            PillKind::Outlined,
                            PillSize::Inline,
                        )
                        .clicked()
                        {
                            clicks.push(Click::SetMode(id.clone()));
                        }
                    });
                });
            });
        }
        // Pull or Push asks first, saying where (ADR 0029).
        if let Some(ask) = self.git_confirm.clone() {
            let (branch, upstream) = (self.git_branch(), self.git_upstream());
            let (text, yes) = match &ask {
                GitAsk::Push => (
                    format!("Push {branch} to {upstream}? Your commits go to the remote."),
                    "Push",
                ),
                _ => (
                    format!(
                        "Pull {upstream} into {branch}? New commits come down; git stops \
                         if they clash with your changes."
                    ),
                    "Pull",
                ),
            };
            strip("agent-git-ask").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add(
                        Label::new(
                            RichText::new(text)
                                .font(theme::ui_font(theme::SMALL))
                                .color(theme::TEXT_PRIMARY()),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::CancelGitAsk);
                        }
                        if soft::pill(ui, yes, PillKind::Primary, PillSize::Inline).clicked() {
                            clicks.push(Click::Git(ask.clone()));
                        }
                    });
                });
            });
        }
        if let Some(name) = &mut self.branch_new {
            strip("agent-branch").show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "New branch", theme::TEXT_MUTED());
                    let edit = ui.add(
                        TextEdit::singleline(name)
                            .hint_text("e.g. inventory-save")
                            .desired_width((ui.available_width() - 200.0).max(80.0)),
                    );
                    paint::name_input(&edit, "The new branch's name");
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if soft::pill(ui, "Create and switch", PillKind::Primary, PillSize::Inline)
                        .on_hover_text(
                            "Make the branch here and switch to it. Your changes come with you.",
                        )
                        .clicked()
                        || enter
                    {
                        clicks.push(Click::Git(GitAsk::NewBranch(name.trim().to_owned())));
                    }
                    if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::CancelBranch);
                    }
                });
            });
        }
    }

    /// The Code column's own find (ADR 0029): the file's lines that hold the text; Enter and
    /// the arrows step, and the file goes to the match.
    fn pane_find_strip(
        &mut self,
        ui: &mut Ui,
        editors: &mut Editors,
        path: &Path,
        query: String,
        at: usize,
        out: &mut Vec<PanelEvent>,
    ) {
        let q = query.to_lowercase();
        let hits: Vec<usize> = if q.is_empty() {
            Vec::new()
        } else {
            editors
                .text_of(path)
                .map(|t| {
                    t.lines()
                        .enumerate()
                        .filter(|(_, l)| l.to_lowercase().contains(&q))
                        .map(|(i, _)| i + 1)
                        .collect()
                })
                .unwrap_or_default()
        };
        let mut go: Option<usize> = None;
        let mut close = false;
        egui::Panel::top("agent-pane-find")
            .exact_size(32.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(theme::BG_PANEL())
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    soft::micro_label(ui, "Find in file", theme::TEXT_MUTED());
                    let Some((text, _)) = &mut self.pane_find else {
                        return;
                    };
                    let edit = ui.add(
                        TextEdit::singleline(text)
                            .id(Id::unique("agent-pane-find"))
                            .desired_width((ui.available_width() - 200.0).max(60.0)),
                    );
                    paint::name_input(&edit, "Find in this file");
                    let n = hits.len();
                    let count = match n {
                        _ if q.is_empty() => String::new(),
                        0 => "No match".into(),
                        n => format!("{} of {n}", at.min(n - 1) + 1),
                    };
                    soft::micro_label(ui, &count, theme::TEXT_MUTED());
                    let (enter, shift, esc) = ui.input(|i| {
                        (
                            i.key_pressed(Key::Enter),
                            i.modifiers.shift,
                            i.key_pressed(Key::Escape),
                        )
                    });
                    let focused = edit.has_focus() || edit.lost_focus();
                    if edit.changed() && n > 0 {
                        go = Some(0);
                    }
                    if n > 0 && focused && enter {
                        go = Some(if shift {
                            (at + n - 1) % n
                        } else {
                            (at + 1) % n
                        });
                        edit.request_focus();
                    }
                    if soft::pill(ui, "Next", PillKind::Ghost, PillSize::Inline).clicked() && n > 0
                    {
                        go = Some((at + 1) % n);
                    }
                    if soft::pill(ui, "Close", PillKind::Ghost, PillSize::Inline).clicked()
                        || (focused && esc)
                    {
                        close = true;
                    }
                });
            });
        if close {
            self.pane_find = None;
        } else if let Some(k) = go {
            if let Some((_, a)) = &mut self.pane_find {
                *a = k;
            }
            if let Some(&line) = hits.get(k) {
                self.show_file(editors, path, line, out);
            }
        }
    }

    /// The find bar's Next and Previous: the current match moves, its turn unfolds, and
    /// the transcript scrolls to it.
    fn find_step(&mut self, back: Option<bool>) {
        let Some((q, at)) = &mut self.find else {
            return;
        };
        let items: &[Item] = self.session.as_ref().map_or(&[], |s| &s.thread.items);
        let matches = find_matches(items, &q.to_lowercase());
        if matches.is_empty() {
            return;
        }
        let n = matches.len();
        *at = match back {
            None => 0,
            Some(true) => (*at + n - 1) % n,
            Some(false) => (*at + 1) % n,
        };
        let target = matches[*at];
        if let Some(user) = items[..=target]
            .iter()
            .rposition(|i| matches!(i, Item::User { .. }))
        {
            self.view.turns_open.insert(user);
        }
        self.scroll_to = Some(target);
    }

    fn transcript(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        if self.folder.is_none() {
            centered(ui, "Open a folder to start a thread.", None);
            return;
        }
        if let Some(s) = &self.session {
            self.view.terms = s.term_outputs();
            // A command's output comes on its own threads: look again while one runs.
            if s.term_running() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let id = self.agent_id().to_owned();
        let name = self.name(&id);
        let empty = self
            .session
            .as_ref()
            .is_none_or(|s| s.thread.items.is_empty());
        let card = self.not_ready.is_some()
            || self
                .session
                .as_ref()
                .is_some_and(|s| !matches!(s.state, State::Idle | State::Ready));
        if empty && !card {
            centered(
                ui,
                &format!("New thread with {name}"),
                Some(&format!(
                    "Say what you want done, for example: change the Buy button's text to \
                     Purchase. {name} reads your files, makes the change, and lists every file it \
                     touched for you to keep or undo. It uses your own {name} settings."
                )),
            );
            return;
        }
        let mut view = std::mem::take(&mut self.view);
        let empty: &[Item] = &[];
        let (items, running, live) = match &self.session {
            Some(s) => (&s.thread.items[..], s.thread.is_turn_running(), s.is_live()),
            None => (empty, false, false),
        };
        let find = self.find.as_ref().map(|(q, at)| (q.to_lowercase(), *at));
        // Alt+P pins Find's current match (ADR 0029).
        if let Some((q, at)) = &find
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::ALT, Key::P))
            && let Some(&m) = find_matches(items, q).get(*at)
        {
            clicks.push(Click::PinMessage(m));
        }
        let pins = self
            .session
            .as_ref()
            .map(|s| s.thread.meta.pins.clone())
            .unwrap_or_default();
        let opts = Opts {
            pins: &pins,
            find: find.as_ref().map(|(q, at)| (q.as_str(), *at)),
            scroll_to: self.scroll_to.take(),
            menu: true,
        };
        let mut more = Vec::new();
        items_ui(
            ui,
            &mut view,
            items,
            running,
            live,
            &opts,
            clicks,
            &mut |ui| self.cards(ui, &name, &mut more),
        );
        clicks.extend(more);
        self.view = view;
    }

    /// The background thread shown side by side (ADR 0025): its header, then its
    /// transcript. Its permission questions can be answered here.
    fn split_pane(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let Some(i) = self.split.as_ref().and_then(|id| {
            self.parked
                .iter()
                .position(|p| &p.session.thread.meta.id == id)
        }) else {
            self.split = None;
            return;
        };
        let name = self.name(&self.parked[i].session.thread.meta.agent);
        let p = &mut self.parked[i];
        let (dot, state) = task_state(&p.session, p.attention);
        egui::Panel::top("agent-split-head")
            .exact_size(36.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(theme::BG_PANEL()))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(12.0);
                    let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.0, dot);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(12.0);
                        if soft::pill(ui, "Close", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::Unsplit);
                        }
                        if soft::pill(ui, "Show", PillKind::Outlined, PillSize::Inline)
                            .on_hover_text("Make this the thread you write to")
                            .clicked()
                        {
                            clicks.push(Click::SwitchThread(i));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(
                                Label::new(
                                    RichText::new(format!(
                                        "{} · {name} · {state}",
                                        thread_title(&p.session.thread.meta)
                                    ))
                                    .font(theme::ui_font(theme::BODY))
                                    .color(theme::TEXT_PRIMARY()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });
        let mut own = Vec::new();
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG_PANEL()))
            .show(ui, |ui| {
                let s = &p.session;
                p.view.terms = s.term_outputs();
                let opts = Opts {
                    pins: &[],
                    find: None,
                    scroll_to: None,
                    menu: false,
                };
                items_ui(
                    ui,
                    &mut p.view,
                    &s.thread.items,
                    s.thread.is_turn_running(),
                    s.is_live(),
                    &opts,
                    &mut own,
                    &mut |_| {},
                );
            });
        for c in own {
            match c {
                Click::Answer(index, id) => p.session.answer(index, &id),
                Click::Toggle(i) => {
                    if !p.view.open.remove(&i) {
                        p.view.open.insert(i);
                    }
                }
                Click::ShowAll(i) => {
                    p.view.show_all.insert(i);
                }
                Click::ToggleFile(i, f) => {
                    if !p.view.files_open.remove(&(i, f)) {
                        p.view.files_open.insert((i, f));
                    }
                }
                Click::ToggleTurn(i) => {
                    if !p.view.turns_open.remove(&i) {
                        p.view.turns_open.insert(i);
                    }
                }
                Click::Jump(path, line) => clicks.push(Click::Jump(path, line)),
                _ => {}
            }
        }
    }

    /// The state cards and rows under the transcript (§4.26 States).
    fn cards(&self, ui: &mut Ui, name: &str, clicks: &mut Vec<Click>) {
        let spec = self.spec(self.agent_id());
        if let Some(nr) = &self.not_ready {
            match nr {
                NotReady::NotInstalled => card(
                    ui,
                    false,
                    &format!("{name} isn't installed"),
                    Some("Install it, then send again:"),
                    spec.and_then(|s| s.install.as_deref()),
                ),
                NotReady::NoClaudeCli => card(
                    ui,
                    false,
                    "The Claude CLI isn't installed",
                    Some(
                        "The Claude agent runs on your own claude CLI. Install it, then send again.",
                    ),
                    None,
                ),
                NotReady::NoNode => card(
                    ui,
                    false,
                    &format!(
                        "{name} needs Node.js. Install it from nodejs.org, then reopen Atoma Code."
                    ),
                    None,
                    None,
                ),
                NotReady::Other(m) => error_row(ui, &format!("Couldn't start {name}: {m}")),
            }
            return;
        }
        let Some(s) = &self.session else {
            return;
        };
        match &s.state {
            State::Starting => match self.started {
                Some(t) if t.elapsed() >= STARTING_DELAY => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                        spinner(ui, ui.painter(), r.center());
                        ui.label(
                            RichText::new(format!("Starting {name}…"))
                                .font(theme::ui_font(theme::SMALL))
                                .color(theme::TEXT_SECONDARY()),
                        );
                    });
                }
                Some(t) => ui
                    .ctx()
                    .request_repaint_after(STARTING_DELAY.saturating_sub(t.elapsed())),
                None => {}
            },
            State::NotLoggedIn => {
                let login = spec.and_then(|spec| match s.info.login.first() {
                    Some(args) => {
                        // A program path with spaces needs quotes, and PowerShell's `&`.
                        let program = if spec.program.contains(' ') {
                            let q = format!("\"{}\"", spec.program);
                            if cfg!(windows) { format!("& {q}") } else { q }
                        } else {
                            spec.program.clone()
                        };
                        Some(
                            format!("{program} {}", args.join(" "))
                                .trim_end()
                                .to_owned(),
                        )
                    }
                    None => spec.login.clone(),
                });
                card(
                    ui,
                    true,
                    &format!("Not logged in to {name}"),
                    Some(&format!(
                        "Log in opens a terminal in the main window and runs {name}'s login. \
                         When it's done, send your message again: it's back in the box. Or \
                         run this yourself:"
                    )),
                    login.as_deref(),
                );
                if let Some(l) = login
                    && soft::pill(ui, "Log in", PillKind::Primary, PillSize::Inline)
                        .on_hover_text(format!("Runs in the main window's terminal: {l}"))
                        .clicked()
                {
                    clicks.push(Click::Login(l));
                }
            }
            State::Failed(m) => {
                // The turn's own error line may say it already.
                let said = matches!(s.thread.items.last(), Some(Item::Error { text }) if text == m);
                if !said {
                    error_row(ui, &format!("Couldn't start {name}: {m}"));
                }
                card(
                    ui,
                    false,
                    &format!("{name} didn't start"),
                    Some(&format!(
                        "Check that {name} is installed and logged in, then Restart. Its own \
                         messages are in the main window, Output › {name}."
                    )),
                    None,
                );
                if soft::pill(ui, "Restart", PillKind::Outlined, PillSize::Inline)
                    .on_hover_text("Start the agent again for this thread")
                    .clicked()
                {
                    clicks.push(Click::Restart);
                }
            }
            State::Exited(status) => {
                error_row(
                    ui,
                    &format!("{name} stopped unexpectedly ({status}). See Output › {name}."),
                );
                if soft::pill(ui, "Restart", PillKind::Outlined, PillSize::Inline).clicked() {
                    clicks.push(Click::Restart);
                }
            }
            State::Stopped => {
                ui.horizontal(|ui| {
                    muted(ui, &format!("{name} was stopped."));
                    if soft::pill(ui, "Restart", PillKind::Outlined, PillSize::Inline).clicked() {
                        clicks.push(Click::Restart);
                    }
                });
            }
            State::CantContinue => muted(
                ui,
                &format!("This thread can't be continued: {name} can't reload past sessions."),
            ),
            State::Idle | State::Ready => {}
        }
        // After Stop or an error (ADR 0026): go on, or hand the thread to another agent.
        let stopped = !s.thread.is_turn_running()
            && matches!(
                s.thread.items.last(),
                Some(Item::TurnEnd {
                    stop: Some(StopReason::Cancelled) | None,
                    ..
                })
            )
            && s.state != State::CantContinue;
        if stopped {
            ui.horizontal(|ui| {
                muted(ui, "The turn stopped.");
                if soft::pill(ui, "Continue", PillKind::Outlined, PillSize::Inline)
                    .on_hover_text("Ask the agent to go on where it stopped")
                    .clicked()
                {
                    clicks.push(Click::Continue);
                }
                let others: Vec<(String, String)> = self
                    .agents
                    .list
                    .iter()
                    .filter(|a| a.id != s.thread.meta.agent)
                    .map(|a| (a.id.clone(), a.name.clone()))
                    .collect();
                if !others.is_empty() {
                    ui.menu_button("Continue with…", |ui| {
                        for (id, name) in others {
                            if ui.button(name).clicked() {
                                clicks.push(Click::HandOff(id));
                            }
                        }
                    });
                }
            });
        }
    }

    fn composer(
        &mut self,
        ui: &mut Ui,
        editors: &Editors,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        let agent_id = self.agent_id().to_owned();
        let name = self.name(&agent_id);
        let running = self.running();
        let blocked = self.folder.is_none()
            || self
                .session
                .as_ref()
                .is_some_and(|s| s.state == State::CantContinue);
        let id = composer_id();
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if ui.memory(|m| m.has_focus(id)) {
            // Taken before the field sees them: Enter sends (Shift+Enter adds a line), Esc
            // stops a running turn or goes back to the editor.
            let (enter, esc) =
                ui.input_mut(|i| (take_bare_key(i, Key::Enter), take_bare_key(i, Key::Escape)));
            // While a turn runs, Enter queues the message for after it (M11).
            if enter {
                clicks.push(Click::Send);
            }
            // Tab completes the first matching slash command, else the first `@` mention.
            if let Some(s) = &self.session
                && let Some(c) = command_matches(&s.commands, &self.composer).first()
                && ui.input_mut(|i| take_bare_key(i, Key::Tab))
            {
                self.composer = format!("/{} ", c.name);
            } else if let Some(first) = self.mention_options().first().cloned()
                && ui.input_mut(|i| take_bare_key(i, Key::Tab))
            {
                complete_mention(&mut self.composer, &first);
            }
            // Esc twice within 2 s stops a running turn (ADR 0029): once is too easy to
            // press by accident. Idle, Esc leaves the box as it is.
            if esc && running {
                let again = self.esc_at.is_some_and(|t| t.elapsed() < ESC_AGAIN);
                if again {
                    self.esc_at = None;
                    clicks.push(Click::Stop);
                } else {
                    self.esc_at = Some(Instant::now());
                    out.push(PanelEvent::Status(
                        "Press Esc again to stop the turn".into(),
                        false,
                    ));
                }
            }
            // Ctrl+V with an image on the clipboard (ADR 0025).
            let pasted: Vec<Arc<egui::ColorImage>> = ui.input_mut(|i| {
                let mut got = Vec::new();
                i.events.retain(|e| match e {
                    egui::Event::PasteImage(img) => {
                        got.push(img.clone());
                        false
                    }
                    _ => true,
                });
                got
            });
            for img in pasted {
                self.paste_image(&img, out);
            }
        }
        let hint = if running {
            format!("{name} is working… Enter queues a message for after this turn")
        } else {
            format!("Ask {name}…  / for its commands")
        };
        let any = editors.selection_lines().is_some()
            || !self.images.is_empty()
            || !self.files.is_empty()
            || !self.comments.is_empty()
            || self.page_text.is_some()
            || self.term_text.is_some();
        let card = Frame::NONE
            .fill(theme::BG_PANEL())
            .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
            .corner_radius(14)
            .inner_margin(Margin::symmetric(12, 10));
        card.show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The running turn's latest plan, pinned (M11): it scrolls away in the transcript.
            if running
                && let Some(plan) = self.session.as_ref().and_then(|s| {
                    s.thread.items.iter().rev().find_map(|i| match i {
                        Item::Plan { plan } => Some(plan.clone()),
                        Item::User { .. } => {
                            Some(agent_client_protocol::v1::schema::Plan::new(vec![]))
                        }
                        _ => None,
                    })
                })
                && !plan.entries.is_empty()
            {
                let done = plan
                    .entries
                    .iter()
                    .filter(|e| e.status == PlanEntryStatus::Completed)
                    .count();
                let now = plan
                    .entries
                    .iter()
                    .find(|e| e.status == PlanEntryStatus::InProgress)
                    .map(|e| e.content.clone());
                let list: Vec<String> = plan
                    .entries
                    .iter()
                    .map(|e| {
                        let mark = match e.status {
                            PlanEntryStatus::Completed => "■",
                            PlanEntryStatus::InProgress => "▶",
                            _ => "□",
                        };
                        format!("{mark} {}", e.content)
                    })
                    .collect();
                ui.horizontal(|ui| {
                    soft::micro_label(
                        ui,
                        &format!("Plan · {done} of {}", plan.entries.len()),
                        theme::TEXT_MUTED(),
                    )
                    .on_hover_text(list.join("\n"));
                    if let Some(now) = now {
                        ui.add(
                            Label::new(
                                RichText::new(now)
                                    .font(theme::ui_font(theme::SMALL))
                                    .color(theme::TEXT_SECONDARY()),
                            )
                            .truncate(),
                        );
                    }
                });
                ui.add_space(4.0);
            }
            // Subagents the running turn started (ADR 0025): Claude's Task and Agent tools.
            if running && let Some(s) = &self.session {
                let subs = Self::subagents(s);
                if !subs.is_empty() {
                    ui.horizontal(|ui| {
                        let what = if subs.len() == 1 {
                            "subagent"
                        } else {
                            "subagents"
                        };
                        soft::micro_label(
                            ui,
                            &format!("{} {what} running", subs.len()),
                            theme::TEXT_MUTED(),
                        )
                        .on_hover_text(subs.join("\n"));
                        ui.add(
                            Label::new(
                                RichText::new(&subs[0])
                                    .font(theme::ui_font(theme::SMALL))
                                    .color(theme::TEXT_SECONDARY()),
                            )
                            .truncate(),
                        );
                    });
                    ui.add_space(4.0);
                }
            }
            // Messages queued behind the turn (ADR 0025): each can be taken back to edit.
            let queued = self
                .session
                .as_ref()
                .map(Session::queued_texts)
                .unwrap_or_default();
            for (i, text) in queued.iter().enumerate() {
                ui.horizontal(|ui| {
                    soft::micro_label(ui, &format!("Queued {}", i + 1), theme::TEXT_MUTED());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if soft::pill(ui, "Remove", PillKind::Ghost, PillSize::Inline).clicked() {
                            clicks.push(Click::Unqueue(i, false));
                        }
                        if soft::pill(ui, "Edit", PillKind::Ghost, PillSize::Inline)
                            .on_hover_text("Take it off the queue and into the field")
                            .clicked()
                        {
                            clicks.push(Click::Unqueue(i, true));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let first = text.lines().next().unwrap_or_default();
                            ui.add(
                                Label::new(
                                    RichText::new(first)
                                        .font(theme::ui_font(theme::SMALL))
                                        .color(theme::TEXT_SECONDARY()),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            }
            if !queued.is_empty() {
                ui.add_space(4.0);
            }
            // The agent's slash commands for what is typed (M11).
            let matches: Vec<(String, String)> = self
                .session
                .as_ref()
                .map(|s| {
                    command_matches(&s.commands, &self.composer)
                        .into_iter()
                        .map(|c| (c.name.clone(), c.description.clone()))
                        .collect()
                })
                .unwrap_or_default();
            for (cmd, desc) in &matches {
                let row = ui
                    .horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("/{cmd}"))
                                .font(theme::mono(theme::SMALL))
                                .color(theme::TEXT_PRIMARY()),
                        );
                        ui.add(
                            Label::new(
                                RichText::new(desc)
                                    .font(theme::ui_font(theme::SMALL))
                                    .color(theme::TEXT_MUTED()),
                            )
                            .truncate(),
                        );
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if row.clicked() {
                    self.composer = format!("/{cmd} ");
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
            if !matches.is_empty() {
                ui.add_space(4.0);
            }
            // `@` mentions (M11): problems, the selection, and the folder's files.
            let options = self.mention_options();
            for o in &options {
                let row = ui
                    .label(
                        RichText::new(format!("@{o}"))
                            .font(theme::mono(theme::SMALL))
                            .color(theme::TEXT_PRIMARY()),
                    )
                    .interact(Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand);
                if row.clicked() {
                    complete_mention(&mut self.composer, o);
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
            if !options.is_empty() {
                ui.add_space(4.0);
            }
            // What goes with the next message, over the field.
            if any {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    match editors.selection_lines() {
                        Some((path, a, b)) => {
                            let file = path.file_name().unwrap_or_default().to_string_lossy();
                            let (label, kind) = if self.attach {
                                (format!("{file} {a}–{b}  ×"), PillKind::Outlined)
                            } else {
                                (format!("+ Selection · {file} {a}–{b}"), PillKind::Ghost)
                            };
                            let tip = if self.attach {
                                "Attached to the next message. Click to remove it."
                            } else {
                                "Attach the selection to the next message"
                            };
                            if soft::pill(ui, &label, kind, PillSize::Inline)
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.attach = !self.attach;
                            }
                        }
                        None => self.attach = false,
                    }
                    // Dropped images for the next message; a click takes one off.
                    let mut drop_image = None;
                    for (i, (name, _, _)) in self.images.iter().enumerate() {
                        let style = ChipStyle {
                            fill: theme::BG_RAISED(),
                            border: Color32::TRANSPARENT,
                            text: theme::TEXT_SECONDARY(),
                            hover_fill: Some(theme::BG_PILL()),
                        };
                        if soft::chip(
                            ui,
                            22.0,
                            style,
                            ChipGlyph::Dot(theme::GLYPH_MODULE()),
                            &format!("{name}  ×"),
                            Sense::click(),
                            None,
                        )
                        .on_hover_text("Goes with the next message. Click to remove it.")
                        .clicked()
                        {
                            drop_image = Some(i);
                        }
                    }
                    if let Some(i) = drop_image {
                        self.images.remove(i);
                    }
                    let chip_style = ChipStyle {
                        fill: theme::BG_RAISED(),
                        border: Color32::TRANSPARENT,
                        text: theme::TEXT_SECONDARY(),
                        hover_fill: Some(theme::BG_PILL()),
                    };
                    for (i, f) in self.files.iter().enumerate() {
                        if soft::chip(
                            ui,
                            22.0,
                            chip_style,
                            ChipGlyph::Dot(theme::TEXT_MUTED()),
                            &format!("{}  ×", file_name(f)),
                            Sense::click(),
                            None,
                        )
                        .on_hover_text(format!(
                            "{}\nGoes with the next message. Click to remove it.",
                            f.display()
                        ))
                        .clicked()
                        {
                            clicks.push(Click::RemoveFile(i));
                        }
                    }
                    if !self.comments.is_empty() {
                        let n = self.comments.len();
                        let list: Vec<String> = self
                            .comments
                            .iter()
                            .map(|(p, l, c, _)| format!("{}:{l}: {c}", file_name(p)))
                            .collect();
                        let chip = soft::chip(
                            ui,
                            22.0,
                            chip_style,
                            ChipGlyph::Dot(theme::WARN()),
                            &format!("{n} {}", if n == 1 { "comment" } else { "comments" }),
                            Sense::click(),
                            None,
                        )
                        .on_hover_text("Go with the next message. Click to see or drop them.");
                        egui::Popup::menu(&chip).show(|ui| {
                            for (i, c) in list.iter().enumerate() {
                                if ui
                                    .button(format!("×  {c}"))
                                    .on_hover_text("Drop this comment")
                                    .clicked()
                                {
                                    clicks.push(Click::DropComment(i));
                                }
                            }
                            ui.separator();
                            if ui.button("Drop all").clicked() {
                                clicks.push(Click::ClearComments);
                            }
                        });
                    }
                    if self.page_text.is_some()
                        && soft::chip(
                            ui,
                            22.0,
                            chip_style,
                            ChipGlyph::Dot(theme::ACCENT()),
                            "Page  ×",
                            Sense::click(),
                            None,
                        )
                        .on_hover_text(
                            "The browser's page goes with the next message. Click to drop it.",
                        )
                        .clicked()
                    {
                        clicks.push(Click::DropPage);
                    }
                    if self.term_text.is_some()
                        && soft::chip(
                            ui,
                            22.0,
                            chip_style,
                            ChipGlyph::Dot(theme::ACCENT()),
                            "Terminal output  ×",
                            Sense::click(),
                            None,
                        )
                        .on_hover_text(
                            "The terminal's screen goes with the next message. Click to drop it.",
                        )
                        .clicked()
                    {
                        clicks.push(Click::DropTermOutput);
                    }
                });
                ui.add_space(4.0);
            } else {
                self.attach = false;
            }
            ScrollArea::vertical()
                .id_salt("agent-composer-scroll")
                .max_height(10.0 * 18.0 + 12.0)
                .show(ui, |ui| {
                    let edit = ui.add_enabled(
                        !blocked,
                        TextEdit::multiline(&mut self.composer)
                            .id(id)
                            .hint_text(hint)
                            .font(theme::ui_font(theme::BODY))
                            .frame(Frame::NONE)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    paint::name_input(&edit, "Message to the agent");
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let plus = soft::icon_button(ui, soft::Icon::Plus, "Attach, snap or follow", false);
                egui::Popup::menu(&plus).show(|ui| {
                    if ui
                        .button("Attach files…")
                        .on_hover_text(
                            "You can also paste an image, or drop files on the conversation",
                        )
                        .clicked()
                    {
                        clicks.push(Click::AttachFiles);
                    }
                    ui.menu_button("Snap a picture of", |ui| {
                        if ui.button("The whole screen").clicked() {
                            clicks.push(Click::Snap(None));
                        }
                        ui.separator();
                        for w in crate::screen::windows().into_iter().take(24) {
                            let title: String = w.title.chars().take(50).collect();
                            if ui.button(title).clicked() {
                                clicks.push(Click::Snap(Some(w)));
                            }
                        }
                    });
                    let follow = if self.follow {
                        "Stop following the agent"
                    } else {
                        "Follow the agent in the editor"
                    };
                    if ui
                        .button(follow)
                        .on_hover_text("The editor goes where the agent's tools point")
                        .clicked()
                    {
                        self.follow = !self.follow;
                        self.followed = None;
                    }
                });
                if self.follow {
                    soft::micro_label(ui, "Following", theme::ACCENT())
                        .on_hover_text("The editor follows the agent. Turn it off under +.");
                }
                let (queued, usage) = self.session.as_ref().map_or((0, None), |s| {
                    (s.queued(), s.usage.as_ref().map(usage_text))
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if running {
                        let name = if self.stopping {
                            "Stop the agent"
                        } else {
                            "Stop"
                        };
                        if soft::round_button(ui, soft::Icon::Stop, name, true, self.stopping)
                            .clicked()
                        {
                            clicks.push(Click::Stop);
                        }
                        if !self.composer.trim().is_empty()
                            && soft::pill(ui, "Queue", PillKind::Outlined, PillSize::Inline)
                                .on_hover_text("Send it when this turn ends (Enter)")
                                .clicked()
                        {
                            clicks.push(Click::Send);
                        }
                        if queued > 0 {
                            soft::micro_label(ui, &format!("{queued} queued"), theme::TEXT_MUTED())
                                .on_hover_text("Sent in order as each turn ends. Stop drops them.");
                        }
                        if let Some(t) = self.session.as_ref().and_then(|s| s.thread.turn_began()) {
                            ui.label(
                                RichText::new(format!(
                                    "Working for {}",
                                    took(t.elapsed().as_secs())
                                ))
                                .font(theme::ui_font(theme::CAPTION))
                                .color(theme::TEXT_MUTED()),
                            );
                            ui.ctx().request_repaint_after(Duration::from_secs(1));
                        }
                    } else {
                        let ready = !blocked && !self.composer.trim().is_empty();
                        if soft::round_button(ui, soft::Icon::ArrowUp, "Send", ready, false)
                            .clicked()
                            && ready
                        {
                            clicks.push(Click::Send);
                        }
                    }
                    if let Some(u) = usage {
                        ui.label(
                            RichText::new(u)
                                .font(theme::ui_font(theme::CAPTION))
                                .color(theme::TEXT_MUTED()),
                        )
                        .on_hover_text("Context in use / context window, and the session's cost");
                    }
                });
            });
        });
        // Under the card: the mode and the agent's options, each named, and the agent.
        self.options_row(ui, clicks);
    }
}

/// Replaces the `@` word being typed with `@{with} `.
fn complete_mention(composer: &mut String, with: &str) {
    let cut = composer.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    composer.truncate(cut);
    composer.push_str(&format!("@{with} "));
}

impl AgentPanel {
    /// What the `@` being typed can become: the special words, then matching files.
    fn mention_options(&self) -> Vec<String> {
        let Some(q) = mention_query(&self.composer) else {
            return Vec::new();
        };
        let q = q.to_lowercase();
        // `@agent` first in a message hands it to that agent (ADR 0026).
        let first = !self.composer.trim_start().contains(char::is_whitespace);
        let agents = self
            .agents
            .list
            .iter()
            .filter(|a| first && a.id.starts_with(q.as_str()))
            .map(|a| a.id.clone());
        MENTION_WORDS
            .iter()
            .filter(|w| w.starts_with(&q))
            .map(|w| w.to_string())
            .chain(agents)
            .chain(self.mentions.iter().cloned())
            .take(8)
            .collect()
    }

    /// Images dropped over the panel go with the next message (M11).
    fn take_drops(&mut self, ui: &Ui, rect: Rect, out: &mut Vec<PanelEvent>) {
        let dropped = ui.ctx().input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() || !ui.rect_contains_pointer(rect) {
            return;
        }
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.is_live() && !s.info.image)
        {
            out.push(PanelEvent::Status(
                "This agent doesn't take images".into(),
                true,
            ));
            return;
        }
        for f in dropped {
            let path = f.path().to_path_buf();
            let Some(mime) = image_mime(&path) else {
                continue;
            };
            match std::fs::read(&path) {
                Ok(data) if data.len() <= IMAGE_MAX => self.images.push((
                    path.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                    mime.to_owned(),
                    data,
                )),
                Ok(_) => out.push(PanelEvent::Status(
                    format!("{} is over 8 MB", path.display()),
                    true,
                )),
                Err(e) => out.push(PanelEvent::Status(
                    format!("Couldn't read {}: {e}", path.display()),
                    true,
                )),
            }
        }
    }
}

/// The context window and cost as the composer shows them: `53k / 200k · 0.05 USD`.
fn usage_text(u: &acp_schema::UsageUpdate) -> String {
    let k = |n: u64| {
        if n >= 1000 {
            format!("{}k", (n + 500) / 1000)
        } else {
            n.to_string()
        }
    };
    let mut s = format!("{} / {}", k(u.used), k(u.size));
    if let Some(c) = &u.cost {
        s += &format!(" · {:.2} {}", c.amount, c.currency);
    }
    s
}

/// The agent's slash commands matching what is typed: a `/` then the start of a name, with
/// no space yet (M11). At most 8.
fn command_matches<'a>(
    commands: &'a [acp_schema::AvailableCommand],
    text: &str,
) -> Vec<&'a acp_schema::AvailableCommand> {
    let Some(typed) = text.strip_prefix('/') else {
        return Vec::new();
    };
    if typed.contains(char::is_whitespace) {
        return Vec::new();
    }
    let typed = typed.to_lowercase();
    commands
        .iter()
        .filter(|c| c.name.to_lowercase().starts_with(&typed))
        .take(8)
        .collect()
}

/// Removes a press of `key` with no modifier held and says whether there was one.
/// (`consume_key` would also take Shift+Enter, which must add a line.)
pub(crate) fn take_bare_key(i: &mut egui::InputState, key: Key) -> bool {
    let mut hit = false;
    i.events.retain(|e| match e {
        egui::Event::Key {
            key: k,
            pressed: true,
            modifiers,
            ..
        } if *k == key && modifiers.is_none() => {
            hit = true;
            false
        }
        _ => true,
    });
    hit
}

/// Whether a tool call starts a subagent: Claude's `Task` and `Agent` tools, as
/// claude-agent-acp titles them. shortcut: a title check, not a protocol field (ACP has
/// none for subagents); upgrade when ACP adds one.
fn is_subagent(call: &ToolCall) -> bool {
    let t = call.title.trim_start();
    t.starts_with("Task") || t.starts_with("Agent")
}

/// The find bar's field.
fn find_id() -> Id {
    Id::unique("agent-find")
}

/// The composer's text field.
fn composer_id() -> Id {
    Id::unique("agent-composer")
}

/// One changed file in the Code column's list (§4.35), 26px: its glyph and name, then its
/// folder, or `deleted` for a file the thread removed (which can't be shown).
fn changed_row(
    ui: &mut Ui,
    root: &Path,
    path: &Path,
    deleted: bool,
    picked: bool,
) -> egui::Response {
    let sense = if deleted {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), sense);
    paint::named(&resp, egui::Role::ListItem, &file_name(path), !deleted);
    let p = ui.painter();
    let fill = rect.shrink2(vec2(6.0, 1.0));
    if picked {
        p.rect_filled(fill, soft::R, theme::BG_RAISED());
    } else if resp.hovered() && !deleted {
        p.rect_filled(fill, soft::R, theme::BG_TRACK());
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let mid = rect.center().y;
    paint::file_glyph(
        p,
        pos2(rect.left() + 16.0, mid),
        paint::FileGlyph::for_path(path),
    );
    let colour = if deleted {
        theme::TEXT_DISABLED()
    } else {
        theme::TEXT_PRIMARY()
    };
    let font = theme::ui_font(theme::BODY);
    let name = one_line(ui, &file_name(path), font, colour, rect.width() * 0.6);
    let x = rect.left() + 28.0;
    let after = x + name.size().x + 8.0;
    p.galley(pos2(x, mid - name.size().y / 2.0), name, colour);
    let rest = if deleted {
        "deleted".to_owned()
    } else {
        let folder = path.parent().and_then(|d| d.strip_prefix(root).ok());
        folder.map_or_else(String::new, |d| d.display().to_string())
    };
    if !rest.is_empty() && rect.right() - after > 30.0 {
        let font = theme::ui_font(theme::CAPTION);
        let width = rect.right() - after - 12.0;
        let g = one_line(ui, &rest, font, theme::TEXT_MUTED(), width);
        p.galley(pos2(after, mid - g.size().y / 2.0), g, theme::TEXT_MUTED());
    }
    resp
}

/// The 14px loading orb, turning at 0.5 rev/s while it is drawn (§4.16, §6).
fn spinner(ui: &Ui, p: &Painter, center: Pos2) {
    let t = ui.input(|i| i.time) as f32;
    paint::orb(
        p,
        center,
        14.0,
        24,
        t * PI,
        theme::TEXT_SECONDARY(),
        (0.35, 1.0),
    );
    ui.ctx().request_repaint_after(Duration::from_millis(33));
}

/// One line of text cut with `…` to `width`.
fn one_line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(10.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

fn muted(ui: &mut Ui, text: &str) {
    ui.add(
        Label::new(
            RichText::new(text)
                .font(theme::ui_font(theme::SMALL))
                .color(theme::TEXT_MUTED()),
        )
        .wrap(),
    );
}

/// A centred empty state: 13px text, then a 12px muted line.
fn centered(ui: &mut Ui, title: &str, body: Option<&str>) {
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space((ui.available_height() * 0.38).max(24.0));
        let colour = if body.is_some() {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_SECONDARY()
        };
        ui.label(
            RichText::new(title)
                .font(theme::ui_font(theme::BODY))
                .color(colour),
        );
        if let Some(b) = body {
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.set_max_width(280.0);
                ui.add(
                    Label::new(
                        RichText::new(b)
                            .font(theme::ui_font(theme::SMALL))
                            .color(theme::TEXT_MUTED()),
                    )
                    .wrap(),
                );
            });
        }
    });
}

fn error_row(ui: &mut Ui, text: &str) {
    Frame::NONE
        .fill(theme::ERROR_WASH())
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                paint::error_glyph(ui.painter(), r.center());
                ui.add(
                    Label::new(
                        RichText::new(text)
                            .font(theme::ui_font(theme::BODY))
                            .color(theme::ERROR()),
                    )
                    .wrap(),
                );
            });
        });
}

/// A state card: a dot and a title, a line of guidance, and a command with `Copy`.
fn card(ui: &mut Ui, warn: bool, title: &str, body: Option<&str>, code: Option<&str>) {
    let (border, dot) = if warn {
        (theme::WARN_LINE(), theme::WARN())
    } else {
        (theme::LINE_STRONG(), theme::ERROR())
    };
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, border))
        .corner_radius(10)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.0, dot);
                ui.add(
                    Label::new(
                        RichText::new(title)
                            .font(theme::semibold(theme::BODY))
                            .color(theme::TEXT_PRIMARY()),
                    )
                    .wrap(),
                );
            });
            if let Some(b) = body {
                ui.add_space(4.0);
                ui.add(
                    Label::new(
                        RichText::new(b)
                            .font(theme::ui_font(theme::SMALL))
                            .color(theme::TEXT_SECONDARY()),
                    )
                    .wrap(),
                );
            }
            if let Some(c) = code {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 64.0).max(40.0);
                    Frame::NONE
                        .fill(theme::BG_CODE())
                        .corner_radius(10)
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.set_max_width(w);
                            ui.add(
                                Label::new(
                                    RichText::new(c)
                                        .font(theme::mono(12.0))
                                        .color(theme::TEXT_CODE()),
                                )
                                .wrap(),
                            );
                        });
                    if soft::pill(ui, "Copy", PillKind::Ghost, PillSize::Inline).clicked() {
                        ui.ctx().copy_text(c.to_owned());
                    }
                });
            }
        });
}

#[expect(clippy::too_many_arguments, reason = "one item's drawing inputs")]
fn item_ui(
    ui: &mut Ui,
    view: &mut View,
    items: &[Item],
    i: usize,
    item: &Item,
    streaming: bool,
    live: bool,
    clicks: &mut Vec<Click>,
) {
    match item {
        Item::User { text, selection } => {
            Frame::NONE
                .fill(theme::BG_RAISED())
                .corner_radius(10)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        Label::new(
                            RichText::new(text)
                                .font(theme::ui_font(theme::BODY))
                                .color(theme::TEXT_PRIMARY()),
                        )
                        .wrap(),
                    );
                });
            if let Some(sel) = selection {
                ui.label(
                    RichText::new(sel)
                        .font(theme::ui_font(theme::CAPTION))
                        .color(theme::TEXT_MUTED()),
                );
            }
        }
        Item::Agent { text } => {
            let md = view.md.entry(i).or_default();
            match text.strip_prefix(md.text()) {
                Some(rest) => md.push_str(rest),
                None => *md = Markdown::new(text),
            }
            md.ui(ui);
        }
        Item::Thought { text } => thought(ui, view, i, text, streaming, clicks),
        Item::Tool { call } => tool_card(ui, view, i, call, clicks),
        Item::Plan { plan } => plan_ui(ui, &plan.entries),
        Item::Permission {
            tool_call,
            options,
            answer,
        } => permission(
            ui,
            view,
            items,
            i,
            tool_call,
            options,
            answer.as_ref(),
            live,
            clicks,
        ),
        Item::Error { text } => error_row(ui, text),
        Item::Notice { text } => {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .color(theme::TEXT_MUTED())
                        .size(theme::SMALL),
                )
                .wrap(),
            );
        }
        Item::Changes { files, checkpoint } => {
            changes_card(ui, view, i, files, checkpoint.is_some(), clicks)
        }
        Item::Visual {
            title,
            markdown,
            choices,
            picked,
        } => {
            Frame::NONE
                .fill(theme::BG_SURFACE())
                .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(t) = title {
                        soft::micro_label(ui, t, theme::TEXT_MUTED());
                        ui.add_space(4.0);
                    }
                    let md = view.md.entry(i).or_default();
                    if md.text() != markdown.as_str() {
                        *md = Markdown::new(markdown);
                    }
                    md.ui(ui);
                    if !choices.is_empty() {
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            for c in choices {
                                let kind = match picked {
                                    Some(p) if p == c => PillKind::Primary,
                                    Some(_) => PillKind::Disabled,
                                    None => PillKind::Outlined,
                                };
                                if soft::pill(ui, c, kind, PillSize::Inline).clicked()
                                    && picked.is_none()
                                    && live
                                {
                                    clicks.push(Click::Pick(i, c.clone()));
                                }
                            }
                        });
                    }
                });
        }
        Item::TurnEnd { stop, .. } => {
            if let Some(t) = stop_text(stop.as_ref()) {
                muted(ui, t);
            }
        }
    }
}

/// How a transcript is drawn besides its items.
struct Opts<'a> {
    /// The thread's pinned messages.
    pins: &'a [usize],
    /// Ctrl+F: the lowercase query and the current match's place among the matches.
    find: Option<(&'a str, usize)>,
    /// Scroll to this item.
    scroll_to: Option<usize>,
    /// Messages get a `···` menu (the shown thread only).
    menu: bool,
}

/// What an item is in the folded transcript (ADR 0025): a finished turn keeps its
/// message, its last answer, its errors, its Changes card and open questions; the steps
/// between fold under one `Worked for` row.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fold {
    Show,
    /// The first folded step: draws the turn's `Worked for` row, then itself when open.
    Head {
        user: usize,
        secs: Option<u64>,
        steps: usize,
        open: bool,
    },
    Hidden,
}

/// Whether item `item` folds away in a finished turn whose last answer is item `last`.
fn foldable(item: &Item, i: usize, last: Option<usize>) -> bool {
    match item {
        Item::Thought { .. } | Item::Tool { .. } | Item::Plan { .. } | Item::Notice { .. } => true,
        Item::Permission { answer, .. } => answer.is_some(),
        Item::Agent { .. } => Some(i) != last,
        _ => false,
    }
}

fn folds(items: &[Item], open: &HashSet<usize>) -> Vec<Fold> {
    let mut out = vec![Fold::Show; items.len()];
    let mut i = 0;
    while i < items.len() {
        if !matches!(items[i], Item::User { .. }) {
            i += 1;
            continue;
        }
        let user = i;
        let Some(end) = items[user + 1..]
            .iter()
            .position(|x| matches!(x, Item::User { .. } | Item::TurnEnd { .. }))
            .map(|k| user + 1 + k)
            .filter(|&e| matches!(items[e], Item::TurnEnd { .. }))
        else {
            // Running, or cut short: shown as it is.
            i += 1;
            continue;
        };
        let secs = match &items[end] {
            Item::TurnEnd { secs, .. } => *secs,
            _ => None,
        };
        let last = (user + 1..end)
            .rev()
            .find(|&k| matches!(items[k], Item::Agent { .. }));
        let steps: Vec<usize> = (user + 1..end)
            .filter(|&k| foldable(&items[k], k, last))
            .collect();
        if let Some(&first) = steps.first() {
            let is_open = open.contains(&user);
            out[first] = Fold::Head {
                user,
                secs,
                steps: steps.len(),
                open: is_open,
            };
            if !is_open {
                for &k in &steps[1..] {
                    out[k] = Fold::Hidden;
                }
            }
        }
        i = end + 1;
    }
    out
}

/// `42s`, `3m 05s`, `1h 02m`.
fn took(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m {:02}s", secs / 60, secs % 60),
        _ => format!("{}h {:02}m", secs / 3600, secs / 60 % 60),
    }
}

/// The text Ctrl+F looks in.
fn searchable(item: &Item) -> Option<&str> {
    match item {
        Item::User { text, .. }
        | Item::Agent { text }
        | Item::Thought { text }
        | Item::Error { text }
        | Item::Notice { text } => Some(text),
        Item::Visual { markdown, .. } => Some(markdown),
        Item::Tool { call } => Some(&call.title),
        _ => None,
    }
}

/// The items matching a lowercase query, in order.
fn find_matches(items: &[Item], query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, i)| searchable(i).is_some_and(|t| t.to_lowercase().contains(query)))
        .map(|(k, _)| k)
        .collect()
}

/// A finished turn's `Worked for` row: a click folds or unfolds its steps.
fn worked_row(
    ui: &mut Ui,
    user: usize,
    secs: Option<u64>,
    steps: usize,
    open: bool,
    clicks: &mut Vec<Click>,
) {
    let what = if steps == 1 { "step" } else { "steps" };
    let label = match secs {
        Some(s) => format!(
            "{} Worked for {} · {steps} {what}",
            if open { "▾" } else { "▸" },
            took(s)
        ),
        None => format!("{} {steps} {what}", if open { "▾" } else { "▸" }),
    };
    let r = ui
        .add(
            Label::new(
                RichText::new(label)
                    .font(theme::ui_font(theme::SMALL))
                    .color(theme::TEXT_MUTED()),
            )
            .sense(Sense::click()),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(if open {
            "Fold the steps"
        } else {
            "Show the steps"
        });
    if r.has_focus() {
        paint::focus_ring(ui.painter(), r.rect.expand(2.0), soft::R);
    }
    if r.clicked() {
        clicks.push(Click::ToggleTurn(user));
    }
}

/// A message's `···` menu (ADR 0025): copy, edit and resend, fork, revert to here.
#[expect(clippy::too_many_arguments, reason = "one message's menu inputs")]
fn item_menu(
    ui: &mut Ui,
    rect: Rect,
    i: usize,
    item: &Item,
    running: bool,
    pinned: bool,
    current: bool,
    clicks: &mut Vec<Click>,
) {
    let user = matches!(item, Item::User { .. });
    if !user && !matches!(item, Item::Agent { .. }) {
        return;
    }
    let b = Rect::from_min_size(pos2(rect.right() - 26.0, rect.top()), vec2(24.0, 18.0));
    let id = Id::unique(("agent-item-menu", i));
    let resp = ui
        .interact(b, id, Sense::click())
        .on_hover_text("Copy, quote, pin, fork, edit and resend, revert…");
    paint::named(&resp, egui::Role::Button, "Message menu", true);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if !ui.rect_contains_pointer(rect) && !open && !resp.has_focus() && !current {
        return;
    }
    ui.painter().rect_filled(b, soft::R, theme::BG_PILL());
    if resp.has_focus() {
        paint::focus_ring(ui.painter(), b, soft::R);
    }
    ui.painter().text(
        b.center(),
        egui::Align2::CENTER_CENTER,
        "···",
        theme::ui_font(theme::SMALL),
        theme::TEXT_SECONDARY(),
    );
    egui::Popup::menu(&resp).show(|ui| {
        if ui.button("Copy").clicked() {
            clicks.push(Click::Copy(i));
        }
        if ui.button("Quote in reply").clicked() {
            clicks.push(Click::Quote(i));
        }
        let pin = if pinned { "Unpin message" } else { "Pin message" };
        if ui.button(pin).clicked() {
            clicks.push(Click::PinMessage(i));
        }
        if user {
            let r = ui
                .add_enabled(!running, egui::Button::new("Edit and resend"))
                .on_hover_text("A new thread with the conversation before this message, which you can change and send");
            if r.clicked() {
                clicks.push(Click::EditResend(i));
            }
        }
        let upto = if user { i } else { i + 1 };
        if ui
            .button("Fork from here")
            .on_hover_text("A new thread with the conversation up to here")
            .clicked()
        {
            clicks.push(Click::Fork(upto));
        }
        if user {
            let r = ui
                .add_enabled(!running, egui::Button::new("Undo everything from here…"))
                .on_hover_text("Put back every file this thread changed from this message on");
            if r.clicked() {
                clicks.push(Click::RevertTo(i));
            }
        }
    });
}

/// A transcript (§4.26, ADR 0025): only items inside the viewport are laid out and drawn;
/// the rest count with the height they had when last drawn, or an estimate (as
/// `markdown.rs` does for blocks). `cards` draws the state cards under the items.
#[expect(clippy::too_many_arguments, reason = "one transcript's drawing inputs")]
fn items_ui(
    ui: &mut Ui,
    view: &mut View,
    items: &[Item],
    running: bool,
    live: bool,
    opts: &Opts,
    clicks: &mut Vec<Click>,
    cards: &mut dyn FnMut(&mut Ui),
) {
    let fold = folds(items, &view.turns_open);
    let matches = opts
        .find
        .map(|(q, _)| find_matches(items, q))
        .unwrap_or_default();
    let current = opts.find.and_then(|(_, at)| matches.get(at).copied());
    let n = items.len();
    if view.heights.len() > n {
        view.heights.truncate(n);
    }
    for item in &items[view.heights.len()..] {
        view.heights.push(estimate(item));
    }
    let mut area = ScrollArea::vertical()
        .id_salt(("agent-transcript", view.root.as_os_str().len(), opts.menu))
        .stick_to_bottom(true)
        .auto_shrink([false; 2]);
    if let Some(t) = opts.scroll_to.filter(|&t| t < n) {
        let y: f32 = PAD + view.heights[..t].iter().map(|h| h + gap(*h)).sum::<f32>();
        area = area.vertical_scroll_offset((y - 40.0).max(0.0));
    }
    area.show_viewport(ui, |ui, viewport| {
        let width = ui.available_width();
        let side = shell::column_side(width);
        let inner = (width - 2.0 * side).max(40.0);
        let total =
            PAD + view.heights.iter().map(|h| h + gap(*h)).sum::<f32>() + view.cards_h + PAD;
        let (_, rect) = ui.allocate_space(vec2(width, total.max(viewport.height())));
        let mut moved = false;
        let mut y = PAD;
        for (i, item) in items.iter().enumerate() {
            if fold[i] == Fold::Hidden {
                if view.heights[i] != 0.0 {
                    view.heights[i] = 0.0;
                    moved = true;
                }
                continue;
            }
            let h = view.heights[i];
            if y + h >= viewport.min.y && y <= viewport.max.y {
                let min = rect.min + vec2(side, y);
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_min_size(min, vec2(inner, f32::INFINITY)))
                        .layout(Layout::top_down(Align::Min)),
                );
                child.spacing_mut().item_spacing.y = 4.0;
                let streaming = running && i + 1 == n;
                match fold[i] {
                    Fold::Head {
                        user,
                        secs,
                        steps,
                        open,
                    } => {
                        worked_row(&mut child, user, secs, steps, open, clicks);
                        if open {
                            item_ui(&mut child, view, items, i, item, streaming, live, clicks);
                        }
                    }
                    _ => item_ui(&mut child, view, items, i, item, streaming, live, clicks),
                }
                let drawn = child.min_rect();
                if matches.contains(&i) {
                    let bar = Rect::from_min_max(
                        pos2(drawn.left() - 9.0, drawn.top()),
                        pos2(drawn.left() - 5.0, drawn.bottom()),
                    );
                    if current == Some(i) {
                        ui.painter().rect_stroke(
                            drawn.expand(3.0),
                            soft::R,
                            Stroke::new(1.5, theme::ACCENT()),
                            StrokeKind::Outside,
                        );
                    }
                    let colour = if current == Some(i) {
                        theme::ACCENT()
                    } else {
                        theme::WARN_LINE()
                    };
                    ui.painter().rect_filled(bar, 0.0, colour);
                }
                if opts.menu && !matches!(fold[i], Fold::Head { open: false, .. }) {
                    let pinned = opts.pins.contains(&i);
                    item_menu(
                        ui,
                        drawn,
                        i,
                        item,
                        running,
                        pinned,
                        current == Some(i),
                        clicks,
                    );
                }
                let measured = drawn.height();
                if (measured - h).abs() > 0.5 {
                    view.heights[i] = measured;
                    moved = true;
                }
            }
            y += view.heights[i] + gap(view.heights[i]);
        }
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    rect.min + vec2(side, y),
                    vec2(inner, f32::INFINITY),
                ))
                .layout(Layout::top_down(Align::Min)),
        );
        child.spacing_mut().item_spacing.y = 4.0;
        cards(&mut child);
        let cards_h = child.min_rect().height();
        if (cards_h - view.cards_h).abs() > 0.5 {
            view.cards_h = cards_h;
            moved = true;
        }
        if moved {
            // Measured heights replaced estimates: settle the layout on the next frame.
            ui.ctx().request_repaint();
        }
    });
}

/// Diff lines a Changes card shows per file before pointing to the file.
const CHANGES_LINES: usize = 400;

/// The Changes card (§4.26, ADR 0010 decision 8): one row per file with its counts, `Open`
/// and `Reject file`, expanding to the file's diff.
fn changes_card(
    ui: &mut Ui,
    view: &mut View,
    i: usize,
    files: &[FileChange],
    checkpointed: bool,
    clicks: &mut Vec<Click>,
) {
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
        .corner_radius(10)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let n = files.len();
            let label = format!("Changes · {n} {}", if n == 1 { "file" } else { "files" });
            ui.horizontal(|ui| {
                soft::micro_label(ui, &label, theme::TEXT_MUTED());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // ADR 0016: files only; ACP can't rewind the conversation. Only this
                    // thread's own changes, and unclaimed ones the user names on its sheet
                    // (amended 2026-11-16).
                    if files
                        .iter()
                        .any(|f| !f.rejected && (f.is_own() || f.unclaimed()))
                        && soft::pill(ui, "Undo this turn", PillKind::Ghost, PillSize::Inline)
                            .on_hover_text(
                                "Put this thread's files back as they were before this turn. \
                                 Files not attributed to it are left unless you choose them \
                                 on the next step. The conversation stays.",
                            )
                            .clicked()
                    {
                        clicks.push(Click::Reject(i, ALL_FILES));
                    }
                });
            });
            ui.add_space(4.0);
            // This thread's own files first, then the ones nothing ties to it alone.
            let own = files.iter().enumerate().filter(|(_, f)| f.is_own());
            let rest = files.iter().enumerate().filter(|(_, f)| !f.is_own());
            let mut heading = false;
            for (fi, f) in own.chain(rest) {
                if !f.is_own() && !heading {
                    heading = true;
                    ui.add_space(6.0);
                    soft::micro_label(
                        ui,
                        "Changed during this turn, not attributed",
                        theme::TEXT_MUTED(),
                    )
                    .on_hover_text(
                        "The turn's checkpoints show these changed, but nothing ties them to \
                         this thread alone: a command it ran, another program, another thread \
                         or you. Undo this turn leaves them unless you choose them on its \
                         sheet; Undo file asks first.",
                    );
                    ui.add_space(2.0);
                }
                let open = view.files_open.contains(&(i, fi));
                let stale = view.stale.contains(&(i, fi));
                if f.binary {
                    change_row(ui, view, i, fi, f, &[], open, stale, clicks);
                    if open {
                        muted(ui, "A binary file: no text diff.");
                    }
                    continue;
                }
                let rows = diff_lines(view, i, fi, f.before.as_deref().unwrap_or(""), &f.after);
                change_row(ui, view, i, fi, f, &rows, open, stale, clicks);
                if open {
                    let hunks =
                        (!f.rejected && !f.deleted && !stale && f.before.is_some() && f.is_own())
                            .then_some((i, fi, &mut *clicks));
                    diff_rows(ui, &rows[..rows.len().min(CHANGES_LINES)], hunks);
                    if rows.len() > CHANGES_LINES {
                        muted(
                            ui,
                            &format!(
                                "{} more lines. Open the file to see them.",
                                rows.len() - CHANGES_LINES
                            ),
                        );
                    }
                }
            }
            if !checkpointed && files.iter().any(|f| !f.ours) {
                ui.add_space(4.0);
                muted(ui, "Only changes the agent reported are listed.");
            }
        });
}

#[expect(clippy::too_many_arguments, reason = "one row's drawing inputs")]
fn change_row(
    ui: &mut Ui,
    view: &View,
    i: usize,
    fi: usize,
    f: &FileChange,
    rows: &[(char, String)],
    open: bool,
    stale: bool,
    clicks: &mut Vec<Click>,
) {
    let added = rows.iter().filter(|r| r.0 == '+').count();
    let removed = rows.iter().filter(|r| r.0 == '-').count();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, resp) = ui.allocate_exact_size(vec2(12.0, 24.0), Sense::click());
        paint::named(
            &resp,
            egui::Role::Button,
            if open {
                "Hide the diff"
            } else {
                "Show the diff"
            },
            true,
        );
        paint::chevron(ui.painter(), r.center(), open, theme::TEXT_GUTTER());
        if resp.has_focus() {
            paint::focus_ring(ui.painter(), r.expand(2.0), soft::R);
        }
        if resp.clicked() {
            clicks.push(Click::ToggleFile(i, fi));
        }
        let (g, _) = ui.allocate_exact_size(vec2(14.0, 24.0), Sense::hover());
        paint::file_glyph(
            ui.painter(),
            g.center(),
            paint::FileGlyph::for_path(&f.path),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if f.rejected {
                muted(ui, "Rejected");
            } else {
                if stale {
                    soft::pill(ui, "Undo file", PillKind::Disabled, PillSize::Inline)
                        .on_hover_text(stale_text(&file_name(&f.path)));
                } else if soft::pill(ui, "Undo file", PillKind::Danger, PillSize::Inline)
                    .on_hover_text("Put this file back as it was before this turn (asks first)")
                    .clicked()
                {
                    clicks.push(Click::Reject(i, fi));
                }
                if soft::pill(ui, "Open", PillKind::Ghost, PillSize::Inline).clicked() {
                    let line = crate::diff::hunks(f.before.as_deref().unwrap_or(""), &f.after)
                        .first()
                        .map_or(1, |h| h.after.start + 1);
                    clicks.push(Click::Jump(f.path.clone(), line));
                }
            }
            let count = |n: usize, sign: &str, colour| {
                RichText::new(format!("{sign}{n}"))
                    .font(theme::ui_font(theme::SMALL))
                    .color(colour)
            };
            ui.label(count(removed, "−", theme::ERROR()));
            ui.label(count(added, "+", theme::ACCENT()));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let name = ui
                    .add(
                        Label::new(
                            RichText::new(file_name(&f.path))
                                .font(theme::ui_font(theme::BODY))
                                .color(theme::TEXT_PRIMARY()),
                        )
                        .truncate()
                        .sense(Sense::click()),
                    )
                    .on_hover_text(f.path.display().to_string());
                if name.clicked() {
                    clicks.push(Click::ToggleFile(i, fi));
                }
                let folder = f
                    .path
                    .parent()
                    .and_then(|p| p.strip_prefix(&view.root).ok())
                    .filter(|p| !p.as_os_str().is_empty());
                if let Some(folder) = folder {
                    ui.add(
                        Label::new(
                            RichText::new(folder.display().to_string())
                                .font(theme::ui_font(theme::CAPTION))
                                .color(theme::TEXT_MUTED()),
                        )
                        .truncate(),
                    );
                }
            });
        });
    });
}

/// The row under a turn that did not simply end (§4.26).
fn stop_text(stop: Option<&StopReason>) -> Option<&'static str> {
    match stop? {
        StopReason::Cancelled => Some("Stopped"),
        StopReason::MaxTokens => Some("Stopped: the token limit was reached"),
        StopReason::MaxTurnRequests => Some("Stopped: the request limit was reached"),
        StopReason::Refusal => Some("The agent refused this request"),
        _ => None,
    }
}

fn thought(
    ui: &mut Ui,
    view: &View,
    i: usize,
    text: &str,
    streaming: bool,
    clicks: &mut Vec<Click>,
) {
    let open = view.open.contains(&i);
    let label = ui.fonts_mut(|f| f.layout_job(soft::job("Thought", theme::TEXT_MUTED())));
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
    paint::named(
        &resp,
        egui::Role::Button,
        if open {
            "Hide the thought"
        } else {
            "Show the thought"
        },
        true,
    );
    let p = ui.painter().clone();
    if resp.has_focus() {
        paint::focus_ring(&p, rect, soft::R);
    }
    paint::chevron(
        &p,
        pos2(rect.left() + 4.0, rect.center().y),
        open,
        theme::TEXT_GUTTER(),
    );
    let x = rect.left() + 14.0;
    let label_w = label.size().x;
    p.galley(
        pos2(x, rect.center().y - label.size().y / 2.0),
        label,
        theme::TEXT_MUTED(),
    );
    if streaming {
        let c = pos2(x + label_w + 16.0, rect.center().y);
        spinner(ui, &p, c);
        p.text(
            c + vec2(12.0, 0.0),
            egui::Align2::LEFT_CENTER,
            "Thinking…",
            theme::ui_font(theme::SMALL),
            theme::TEXT_SECONDARY(),
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.clicked() {
        clicks.push(Click::Toggle(i));
    }
    if open {
        ui.add(
            Label::new(
                RichText::new(text)
                    .italics()
                    .font(theme::ui_font(12.5))
                    .color(theme::TEXT_MUTED()),
            )
            .wrap(),
        );
    }
}

/// The unified diff for one diff content, cached until its texts change.
fn diff_lines(view: &mut View, i: usize, content: usize, old: &str, new: &str) -> DiffRows {
    if let Some((a, b, d)) = view.diffs.get(&(i, content))
        && *a == old.len()
        && *b == new.len()
    {
        return d.clone();
    }
    let d = Arc::new(crate::diff::unified(old, new, DIFF_CONTEXT));
    view.diffs
        .insert((i, content), (old.len(), new.len(), d.clone()));
    d
}

/// Diff rows (§4.26): 12px mono, 18px rows, added on mint wash, removed on error wash.
/// `reject`: (item, file, clicks) to put a `Reject hunk` control on each hunk header of a
/// Changes file (ADR 0016); `None` for read-only diffs.
fn diff_rows(
    ui: &mut Ui,
    lines: &[(char, String)],
    mut reject: Option<(usize, usize, &mut Vec<Click>)>,
) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut hunk = 0;
        for (kind, text) in lines {
            let (fill, colour, prefix) = match kind {
                '+' => (theme::ACCENT_WASH(), theme::TEXT_CODE(), "+"),
                '-' => (theme::ERROR_WASH(), theme::TEXT_CODE(), "-"),
                '@' => (Color32::TRANSPARENT, theme::TEXT_MUTED(), ""),
                _ => (Color32::TRANSPARENT, theme::TEXT_SECONDARY(), " "),
            };
            let w = ui.available_width();
            // A hunk's header in words: "Lines 5-8", not "@@ -4,3 +5,4 @@" (ADR 0029).
            let shown = if *kind == '@' {
                hunk_words(text)
            } else {
                format!("{prefix}{text}")
            };
            let g = one_line(ui, &shown, theme::mono(12.0), colour, w - 8.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            if fill != Color32::TRANSPARENT {
                ui.painter().rect_filled(r, 0.0, fill);
            }
            ui.painter().galley(
                pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0),
                g,
                colour,
            );
            if *kind == '@'
                && let Some((item, file, clicks)) = reject.as_mut()
            {
                let job = soft::job("Undo this part", theme::ERROR());
                let label = ui.fonts_mut(|f| f.layout_job(job));
                let b = egui::Rect::from_min_size(
                    pos2(r.right() - label.size().x - 12.0, r.top() + 1.0),
                    vec2(label.size().x + 8.0, 16.0),
                );
                let resp = ui
                    .interact(
                        b,
                        Id::unique(("reject-hunk", *item, *file, hunk)),
                        Sense::click(),
                    )
                    .on_hover_text(
                        "Put these lines back as they were before the turn. Ctrl+Z in the \
                         editor takes it back while the file is open.",
                    );
                if resp.hovered() {
                    ui.painter().rect_filled(b, 0.0, theme::ERROR_WASH());
                }
                ui.painter().galley(
                    pos2(b.left() + 4.0, b.center().y - label.size().y / 2.0),
                    label,
                    theme::ERROR(),
                );
                if resp.clicked() {
                    clicks.push(Click::RejectHunk(*item, *file, hunk));
                }
                hunk += 1;
            }
        }
    });
}

fn tool_card(ui: &mut Ui, view: &mut View, i: usize, call: &ToolCall, clicks: &mut Vec<Click>) {
    let open = view.open.contains(&i);
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
            let p = ui.painter().clone();
            let gc = pos2(rect.left() + 5.0, rect.center().y);
            match call.status {
                ToolCallStatus::Pending => {
                    p.circle_stroke(gc, 3.5, Stroke::new(1.2, theme::TEXT_MUTED()));
                }
                ToolCallStatus::InProgress => spinner(ui, &p, gc),
                ToolCallStatus::Completed => paint::check(&p, gc, theme::ACCENT(), 1.0),
                ToolCallStatus::Failed => {
                    p.circle_filled(gc, 3.5, theme::ERROR());
                }
                _ => {}
            }
            let mut right = rect.right();
            let mut on_location = false;
            if let Some(loc) = call.locations.first() {
                let line = loc.line.map_or(1, |l| l as usize);
                let file = loc.path.file_name().unwrap_or_default().to_string_lossy();
                let g = p.layout_no_wrap(
                    format!("{file}:{line}"),
                    theme::ui_font(theme::SMALL),
                    theme::LINK(),
                );
                let lr = Rect::from_min_size(
                    pos2(
                        rect.right() - g.size().x,
                        rect.center().y - g.size().y / 2.0,
                    ),
                    g.size(),
                );
                let lresp = ui
                    .interact(lr, Id::unique(("agent-tool-location", i)), Sense::click())
                    .on_hover_text(format!("Open {}:{line}", loc.path.display()));
                if lresp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    p.hline(lr.x_range(), lr.bottom(), Stroke::new(1.0, theme::LINK()));
                }
                p.galley(lr.min, g, theme::LINK());
                if lresp.clicked() {
                    on_location = true;
                    clicks.push(Click::Jump(loc.path.clone(), line));
                }
                right = lr.left() - 8.0;
            }
            let x = rect.left() + 16.0;
            let g = one_line(
                ui,
                &call.title,
                theme::ui_font(12.5),
                theme::TEXT_PRIMARY(),
                right - x,
            );
            p.galley(
                pos2(x, rect.center().y - g.size().y / 2.0),
                g,
                theme::TEXT_PRIMARY(),
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if resp.clicked() && !on_location {
                clicks.push(Click::Toggle(i));
            }
            if open {
                tool_content(ui, view, i, &call.content, clicks);
                ui.add_space(8.0);
            }
        });
}

fn tool_content(
    ui: &mut Ui,
    view: &mut View,
    i: usize,
    content: &[ToolCallContent],
    clicks: &mut Vec<Click>,
) {
    let all = view.show_all.contains(&i);
    let mut cut = false;
    for (ci, c) in content.iter().enumerate() {
        match c {
            ToolCallContent::Content(c) => {
                if let ContentBlock::Text(t) = &c.content {
                    let lines: Vec<&str> = t.text.lines().collect();
                    let n = if all {
                        lines.len()
                    } else {
                        lines.len().min(PREVIEW_LINES)
                    };
                    cut |= n < lines.len();
                    ui.add(
                        Label::new(
                            RichText::new(lines[..n].join("\n"))
                                .font(theme::mono(12.0))
                                .color(theme::TEXT_CODE()),
                        )
                        .wrap(),
                    );
                }
            }
            ToolCallContent::Diff(d) => {
                let lines = diff_lines(
                    view,
                    i,
                    ci,
                    d.old_text.as_deref().unwrap_or(""),
                    &d.new_text,
                );
                ui.label(
                    RichText::new(
                        d.path
                            .strip_prefix(&view.root)
                            .unwrap_or(&d.path)
                            .display()
                            .to_string(),
                    )
                    .font(theme::ui_font(theme::CAPTION))
                    .color(theme::TEXT_MUTED()),
                );
                let n = if all {
                    lines.len()
                } else {
                    lines.len().min(PREVIEW_LINES)
                };
                cut |= n < lines.len();
                diff_rows(ui, &lines[..n], None);
            }
            // The command's output as it comes, the last lines unless all are asked for.
            ToolCallContent::Terminal(t) => match view.terms.get(t.terminal_id.0.as_ref()) {
                Some(out) => {
                    let (text, ended) = out
                        .lock()
                        .map(|o| (o.text.clone(), o.ended.clone()))
                        .unwrap_or_default();
                    let lines: Vec<&str> = text.lines().collect();
                    let n = if all {
                        lines.len()
                    } else {
                        lines.len().min(PREVIEW_LINES)
                    };
                    cut |= n < lines.len();
                    if !lines.is_empty() {
                        ui.add(
                            Label::new(
                                RichText::new(lines[lines.len() - n..].join("\n"))
                                    .font(theme::mono(12.0))
                                    .color(theme::TEXT_CODE()),
                            )
                            .wrap(),
                        );
                    }
                    muted(ui, ended.as_deref().unwrap_or("Running…"));
                }
                None => muted(ui, "The command's output is gone."),
            },
            _ => {}
        }
    }
    if cut && soft::pill(ui, "Show all", PillKind::Ghost, PillSize::Inline).clicked() {
        clicks.push(Click::ShowAll(i));
    }
}

fn plan_ui(ui: &mut Ui, entries: &[PlanEntry]) {
    for e in entries {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
            let c = r.center();
            let p = ui.painter();
            let done = e.status == PlanEntryStatus::Completed;
            match e.status {
                PlanEntryStatus::Pending => {
                    p.rect_stroke(
                        Rect::from_center_size(c, vec2(8.0, 8.0)),
                        2.0,
                        Stroke::new(1.2, theme::TEXT_MUTED()),
                        StrokeKind::Inside,
                    );
                }
                PlanEntryStatus::InProgress => {
                    p.circle_stroke(c, 4.0, Stroke::new(1.5, theme::ACCENT()));
                }
                PlanEntryStatus::Completed => paint::check(p, c, theme::ACCENT(), 1.0),
                _ => {}
            }
            let colour = if done {
                theme::TEXT_MUTED()
            } else {
                theme::TEXT_CODE()
            };
            ui.add(
                Label::new(
                    RichText::new(&e.content)
                        .font(theme::ui_font(12.5))
                        .color(colour),
                )
                .wrap(),
            );
        });
    }
}

/// The text a permission card shows for its tool call.
fn permission_title(items: &[Item], tool_call: &ToolCallUpdate) -> String {
    if let Some(t) = &tool_call.fields.title {
        return t.clone();
    }
    items
        .iter()
        .rev()
        .find_map(|it| match it {
            Item::Tool { call } if call.tool_call_id == tool_call.tool_call_id => {
                Some(call.title.clone())
            }
            _ => None,
        })
        .unwrap_or_else(|| "The agent asks to use a tool".into())
}

/// What an answered permission card shrinks to (§4.26).
fn answer_text(options: &[PermissionOption], answer: &Answer) -> &'static str {
    match answer {
        Answer::Cancelled => "Cancelled",
        Answer::Selected(id) => match options
            .iter()
            .find(|o| *o.option_id.0 == **id)
            .map(|o| o.kind)
        {
            Some(PermissionOptionKind::AllowOnce) => "Allowed once",
            Some(PermissionOptionKind::AllowAlways) => "Always allowed",
            Some(PermissionOptionKind::RejectOnce) => "Rejected",
            Some(PermissionOptionKind::RejectAlways) => "Always rejected",
            _ => "Answered",
        },
    }
}

#[expect(clippy::too_many_arguments, reason = "one card's drawing inputs")]
fn permission(
    ui: &mut Ui,
    view: &mut View,
    items: &[Item],
    i: usize,
    tool_call: &ToolCallUpdate,
    options: &[PermissionOption],
    answer: Option<&Answer>,
    live: bool,
    clicks: &mut Vec<Click>,
) {
    let title = permission_title(items, tool_call);
    if let Some(a) = answer {
        muted(ui, &format!("{} · {title}", answer_text(options, a)));
        return;
    }
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::WARN_LINE()))
        .corner_radius(10)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            soft::micro_label(ui, "Permission", theme::WARN());
            ui.add_space(4.0);
            ui.add(
                Label::new(
                    RichText::new(&title)
                        .font(theme::ui_font(theme::BODY))
                        .color(theme::TEXT_PRIMARY()),
                )
                .wrap(),
            );
            for (ci, c) in tool_call.fields.content.iter().flatten().enumerate() {
                if let ToolCallContent::Diff(d) = c {
                    let lines = diff_lines(
                        view,
                        i,
                        ci,
                        d.old_text.as_deref().unwrap_or(""),
                        &d.new_text,
                    );
                    ui.add_space(4.0);
                    let all = view.show_all.contains(&i);
                    let n = if all { CHANGES_LINES } else { PREVIEW_LINES };
                    diff_rows(ui, &lines[..lines.len().min(n)], None);
                    if lines.len() > n {
                        let more = format!("{} more lines", lines.len() - n);
                        if !all
                            && soft::pill(
                                ui,
                                &format!("Show {more}"),
                                PillKind::Ghost,
                                PillSize::Inline,
                            )
                            .clicked()
                        {
                            clicks.push(Click::ShowAll(i));
                        } else if all {
                            muted(ui, &format!("{more}. Open the file to see them."));
                        }
                    }
                }
            }
            ui.add_space(8.0);
            if !live {
                muted(ui, "The agent stopped before this was answered.");
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let mut primary = false;
                for o in options {
                    let kind = match o.kind {
                        PermissionOptionKind::AllowOnce if !primary => {
                            primary = true;
                            PillKind::Primary
                        }
                        _ => PillKind::Outlined,
                    };
                    if soft::pill(ui, &o.name, kind, PillSize::Inline)
                        .on_hover_text(option_hint(&o.kind))
                        .clicked()
                    {
                        clicks.push(Click::Answer(i, o.option_id.0.to_string()));
                    }
                }
            });
        });
}

/// A unified diff's hunk header as words: `@@ -4,3 +5,4 @@` is "Lines 5–8".
fn hunk_words(header: &str) -> String {
    let new = header
        .split_whitespace()
        .find_map(|w| w.strip_prefix('+'))
        .map(|r| {
            let mut it = r.split(',');
            let start: usize = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
            let count: usize = it.next().and_then(|s| s.parse().ok()).unwrap_or(1);
            (start, count)
        });
    match new {
        Some((start, 0)) => format!("Lines removed after line {start}"),
        Some((start, 1)) => format!("Line {start}"),
        Some((start, n)) => format!("Lines {start}–{}", start + n - 1),
        None => header.to_owned(),
    }
}

/// What a reject says of a file changed since the turn, with what still works.
fn stale_text(name: &str) -> String {
    format!(
        "{name} changed since this turn, so it can't be put back from here. Undo in the \
         editor (Ctrl+Z), or use Undo everything from here in the message's ··· menu."
    )
}

/// What a permission choice does, by its kind (ADR 0029).
fn option_hint(kind: &PermissionOptionKind) -> &'static str {
    match kind {
        PermissionOptionKind::AllowOnce => "Just this once: it asks again next time",
        PermissionOptionKind::AllowAlways => {
            "It won't ask again for this kind of action in this thread"
        }
        PermissionOptionKind::RejectOnce => "Not this: the agent is told no and goes on",
        PermissionOptionKind::RejectAlways => "No, and don't ask again for this kind of action",
        _ => "",
    }
}

/// `just now`, `5 min ago`, `3 h ago`, `yesterday`, `4 days ago`.
fn ago(created: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let d = now.saturating_sub(created);
    match d {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", d / 60),
        3_600..86_400 => format!("{} h ago", d / 3_600),
        86_400..172_800 => "yesterday".into(),
        _ => format!("{} days ago", d / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::tests::{Fake, connect, start as start_at, temp_folder};
    use agent_client_protocol::v1::schema::{
        Content, Diff, Plan, PlanEntryPriority, SessionUpdate, TextContent, ToolCallLocation,
    };
    use egui::{Context, Event, Modifiers, RawInput};

    /// Polls the panel until `done`, as the app does once per frame; fails after 10 s.
    fn pump(p: &mut AgentPanel, e: &mut Editors, done: impl Fn(&AgentPanel) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(p) {
            assert!(Instant::now() < until, "timed out");
            p.poll(e);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn panel_with(folder: &Path, s: Session) -> AgentPanel {
        let mut p = AgentPanel::new();
        p.folder = Some(folder.to_path_buf());
        p.session = Some(s);
        p
    }

    fn turn_done(p: &AgentPanel) -> bool {
        p.session
            .as_ref()
            .is_some_and(|s| !s.thread.is_turn_running())
    }

    #[test]
    fn an_agent_write_to_an_open_file_goes_through_its_buffer() {
        let folder = temp_folder("panel-write");
        let file = folder.join("open.luau");
        std::fs::write(&file, "local a = 1\n").unwrap();
        let mut e = Editors::new();
        e.open(&file).unwrap();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        p.session.as_mut().unwrap().prompt("edit open.luau", None);
        pump(&mut p, &mut e, turn_done);
        let new = "local a = 2 -- by the agent\n";
        assert_eq!(e.text_of(&file).as_deref(), Some(new));
        assert_eq!(std::fs::read(&file).unwrap(), new.as_bytes());
        assert!(!e.is_dirty(&file));
        // The editor is told which line changed, for a moment (ADR 0028), and no other file's.
        let ctx = Context::default();
        let bands = p.live_bands(&file, &ctx);
        assert!(bands.len() == 1 && bands[0].0 == (0..1));
        assert!(p.live_bands(&folder.join("other.luau"), &ctx).is_empty());
        p.live[0].at = Instant::now() - LIVE_FOR;
        assert!(p.live_bands(&file, &ctx).is_empty());
        // The agent read back the buffer it wrote.
        let last = p
            .session
            .as_ref()
            .unwrap()
            .thread
            .items
            .iter()
            .rev()
            .find_map(|i| match i {
                Item::Agent { text } => Some(text.clone()),
                _ => None,
            });
        assert_eq!(
            last.as_deref(),
            Some("saw \"local a = 2 -- by the agent\\n\"")
        );
        // One Ctrl+Z undoes the agent's whole edit.
        let _ = e.bufs[0].text.undo();
        assert_eq!(e.text_of(&file).as_deref(), Some("local a = 1\n"));
    }

    /// The index of the thread's last Changes item.
    fn changes_index(p: &AgentPanel) -> usize {
        p.session
            .as_ref()
            .unwrap()
            .thread
            .items
            .iter()
            .rposition(|i| matches!(i, Item::Changes { .. }))
            .expect("a Changes item")
    }

    #[test]
    fn reject_puts_an_open_file_back_in_one_undo_step() {
        let folder = temp_folder("panel-reject");
        let file = folder.join("open.luau");
        std::fs::write(&file, "local a = 1\n").unwrap();
        let mut e = Editors::new();
        e.open(&file).unwrap();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        p.session.as_mut().unwrap().prompt("edit open.luau", None);
        pump(&mut p, &mut e, turn_done);
        let i = changes_index(&p);
        let c = p.change(i, 0).unwrap();
        assert_eq!((c.before.as_deref(), c.ours), (Some("local a = 1\n"), true));
        // Asking first: the file still holds the agent's text.
        let ctx = Context::default();
        let mut out = Vec::new();
        p.apply(Click::Reject(i, 0), &ctx, &mut e, &mut out);
        assert!(matches!(
            out[..],
            [PanelEvent::ConfirmReject { created: false, .. }]
        ));
        let ev = p.reject(i, 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, false)]), "{ev:?}");
        assert_eq!(e.text_of(&file).as_deref(), Some("local a = 1\n"));
        assert_eq!(std::fs::read(&file).unwrap(), b"local a = 1\n");
        assert!(p.change(i, 0).unwrap().rejected);
        // The rejection itself is one undo step: Ctrl+Z gives the agent's text back.
        let _ = e.bufs[0].text.undo();
        assert_eq!(
            e.text_of(&file).as_deref(),
            Some("local a = 2 -- by the agent\n")
        );
    }

    /// M11: `@` mentions name files of the folder (with an optional line), the problems and
    /// the selection; the mention being typed completes in place.
    #[test]
    fn mentions_parse_and_complete() {
        let folder = temp_folder("mentions");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src/a.luau"), "return 1\n").unwrap();
        assert_eq!(mention_query("look at @src/a"), Some("src/a"));
        assert_eq!(mention_query("look at @src/a.luau "), None);
        assert_eq!(mention_query("no mention"), None);
        let (att, sel) = mentioned(
            "fix @src/a.luau:3, see @problems and @selection; @missing.luau @src/a.luau",
            &folder,
            "a.luau:3:1: error x",
        );
        assert!(sel);
        assert_eq!(
            att,
            vec![
                acp::Attachment::File(folder.join("src/a.luau")),
                acp::Attachment::Text {
                    label: "Problems".into(),
                    text: "a.luau:3:1: error x".into()
                },
            ]
        );
        let mut c = "please read @sr".to_owned();
        complete_mention(&mut c, "src/a.luau");
        assert_eq!(c, "please read @src/a.luau ");
        assert_eq!(image_mime(Path::new("shot.PNG")), Some("image/png"));
        assert_eq!(image_mime(Path::new("notes.txt")), None);
    }

    /// M11: with Follow on, a new tool location shows in the Code column and as the
    /// editor's tab, once.
    #[test]
    fn follow_shows_new_tool_locations_once() {
        use acp_schema::{SessionUpdate, ToolCallLocation};
        let folder = temp_folder("follow");
        let file = folder.join("a.luau");
        std::fs::write(&file, "-- line\n".repeat(20)).unwrap();
        let mut e = Editors::new();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        p.follow = true;
        let call = ToolCall::new("t9", "Edit")
            .locations(vec![ToolCallLocation::new(file.clone()).line(12)]);
        p.session
            .as_mut()
            .unwrap()
            .thread
            .apply(SessionUpdate::ToolCall(call));
        p.poll(&mut e);
        assert_eq!(p.pane_path(), Some(file.as_path()));
        assert_eq!(e.active_path(), Some(file.as_path()));
        assert_eq!(crate::code_view::caret(&e.bufs[0].text), (12, 1));
        // The caret moved on: the same location is not followed again.
        use crate::buffer::{Selection, Selections};
        e.bufs[0]
            .text
            .set_selections(Selections::single(Selection::caret(0)));
        p.poll(&mut e);
        assert_eq!(crate::code_view::caret(&e.bufs[0].text), (1, 1));
    }

    /// Draws the whole agent window headlessly.
    fn window(ctx: &Context, p: &mut AgentPanel, e: &mut Editors) -> Vec<PanelEvent> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1180.0, 760.0))),
            focused: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut full = ctx.run_ui(input, |ui| out = p.window(ui, e));
        full.textures_delta.clear(); // no renderer here
        out
    }

    /// ADR 0022: a file the thread changed shows in the Code column as a second view of the
    /// editor's own buffer, with the thread's lines marked.
    #[test]
    fn the_window_shows_a_changed_file_in_a_second_view() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("window");
        let file = folder.join("a.luau");
        let (before, after) = (
            "local a = 1\nprint(a)\n",
            "local a = 1\nlocal b = 2\nprint(a + b)\n",
        );
        std::fs::write(&file, after).unwrap();
        let mut t = Thread::new("claude", &folder, None);
        t.begin_turn("add b", None);
        t.record_write(&file, Some(before.into()), after);
        t.end_turn(Ok(StopReason::EndTurn), None);
        let mut p = panel_with(&folder, Session::new(t));
        let mut e = Editors::new();
        // Before a file is picked: the three columns and the list of what changed.
        window(&ctx, &mut p, &mut e);
        assert_eq!(p.view.changed.1, [(file.clone(), 2, false)]);
        assert!(p.pane.is_none() && e.bufs.is_empty());
        // Picking it opens the editor's tab and the pane, both at the first changed line.
        let mut out = Vec::new();
        p.apply(Click::Jump(file.clone(), 2), &ctx, &mut e, &mut out);
        assert_eq!(e.active_path(), Some(file.as_path()));
        assert_eq!(p.pane_path(), Some(file.as_path()));
        window(&ctx, &mut p, &mut e);
        let marks = &p.pane.as_ref().unwrap().1.decorations.git;
        assert_eq!(marks.len(), 1, "one changed run, lines 2 to 3: {marks:?}");
        // One buffer: text typed through the editor is what `Save` and the pane have.
        e.bufs[0].text.insert("-- ", 0.0);
        window(&ctx, &mut p, &mut e);
        assert_eq!(
            e.text_of(&file).unwrap(),
            after.replacen("local b", "-- local b", 1)
        );
        // The column's buttons ask the app.
        p.apply(Click::OpenInEditor, &ctx, &mut e, &mut out);
        p.apply(Click::SavePane, &ctx, &mut e, &mut out);
        assert_eq!(
            out,
            [
                PanelEvent::Jump(file.clone(), 2),
                PanelEvent::Save(file.clone())
            ]
        );
        // The tab was closed in the main window: the column is empty again.
        e.bufs.clear();
        e.active = None;
        window(&ctx, &mut p, &mut e);
        assert!(p.pane.is_none());
    }

    /// ADR 0022 decision 5: deleting a thread removes its file, and the shown thread goes.
    #[test]
    fn deleting_a_thread_removes_its_file() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("delete");
        let state = folder.join("state");
        let dir = threads_dir(&state, &folder);
        let saved = |title: &str| {
            let mut t = Thread::new("claude", &folder, Some(&dir));
            t.begin_turn(title, None);
            t.end_turn(Ok(StopReason::EndTurn), None);
            t.flush().unwrap();
            t.file().unwrap().to_path_buf()
        };
        let (first, second) = (saved("first task"), saved("second task"));
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state));
        let mut e = Editors::new();
        p.refresh_threads();
        assert_eq!(p.history.len(), 2);
        let _ = p.resume(&first);
        window(&ctx, &mut p, &mut e);
        // The menu asks first; the app's sheet then calls `delete_thread`.
        let mut out = Vec::new();
        let click = Click::DeleteThread(first.clone(), "first task".into());
        p.apply(click, &ctx, &mut e, &mut out);
        assert!(matches!(&out[..], [PanelEvent::ConfirmDelete { path, .. }] if *path == first));
        let out = p.delete_thread(&first);
        assert!(!first.exists() && second.exists());
        assert!(p.session.is_none(), "the shown thread went with its file");
        assert_eq!(p.history.len(), 1);
        assert_eq!(
            out.last(),
            Some(&PanelEvent::Status("Deleted the thread".into(), false))
        );
        // The footer has the message.
        assert!(matches!(&p.notice, Some((t, false, _)) if t == "Deleted the thread"));
        window(&ctx, &mut p, &mut e);
    }

    /// ADR 0007, amended 2026-11-15: in a folder that isn't trusted, a thread with a worktree
    /// or a checkpoint ref stays, and the trust question is asked, since removing them runs
    /// git; once trusted it goes with them. A thread with neither goes either way.
    #[test]
    fn an_untrusted_folder_keeps_a_thread_whose_git_parts_need_git() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("delete-untrusted");
        let git = |args: &[&str]| crate::git::run(&folder, args, None).unwrap();
        git(&["init", "-q"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "t@example.com"]);
        std::fs::write(folder.join("a.luau"), "a\n").unwrap();
        git(&["add", "a.luau"]);
        git(&["commit", "-q", "-m", "one"]);
        let state = std::env::temp_dir().join(format!(
            "atomacode-delete-untrusted-state-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&state);
        let dir = threads_dir(&state, &folder);
        let saved = |worktree: Option<PathBuf>| {
            let mut t = Thread::new("claude", &folder, Some(&dir));
            t.begin_turn("task", None);
            t.end_turn(Ok(StopReason::EndTurn), None);
            t.set_worktree(worktree.map(|w| (w, "base".to_owned())));
            t.flush().unwrap();
            (t.file().unwrap().to_path_buf(), t.meta.id.clone())
        };
        let (in_worktree, _) = saved(Some(state.join("worktrees").join("gone")));
        let (checkpointed, id) = saved(None);
        let reference = crate::checkpoint::reference(&id);
        git(&["update-ref", &reference, "HEAD"]);
        let (plain, _) = saved(None);
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state.clone()));
        let mut e = Editors::new();
        p.refresh_threads();
        crate::git::deny_here(true);
        let asks = |out: &[PanelEvent]| out.contains(&PanelEvent::AskTrust);
        // The menu asks for trust instead of asking to delete.
        let mut out = Vec::new();
        p.apply(
            Click::DeleteThread(checkpointed.clone(), "task".into()),
            &ctx,
            &mut e,
            &mut out,
        );
        assert!(asks(&out), "{out:?}");
        assert!(
            !out.iter()
                .any(|e| matches!(e, PanelEvent::ConfirmDelete { .. }))
        );
        // And `delete_thread` itself keeps both.
        for path in [&in_worktree, &checkpointed] {
            let out = p.delete_thread(path);
            assert!(asks(&out) && path.exists(), "{out:?}");
        }
        assert_eq!(p.history.len(), 3);
        let out = p.delete_thread(&plain);
        assert!(!plain.exists() && !asks(&out), "{out:?}");
        // Trusted, the checkpointed thread goes with its ref.
        crate::git::deny_here(false);
        p.set_trusted(true);
        let out = p.delete_thread(&checkpointed);
        assert!(!checkpointed.exists(), "{out:?}");
        assert!(!crate::checkpoint::ref_on_disk(&folder, &id));
        window(&ctx, &mut p, &mut e);
        let _ = std::fs::remove_dir_all(&state);
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    /// ADR 0016, amended 2026-11-16: Apply to folder moves the worktree's base, which the
    /// thread file keeps, so it works every time; Remove asks first and removes nothing
    /// until answered, `Apply, then remove` applies first; neither runs during a turn or in
    /// a folder that isn't trusted; a worktree deleted by hand is forgotten.
    #[test]
    fn worktree_apply_moves_its_base_and_remove_asks_first() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("wt-strip");
        let git = |args: &[&str]| crate::git::run(&folder, args, None).unwrap();
        git(&["init", "-q"]);
        git(&["config", "core.autocrlf", "false"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "t@example.com"]);
        std::fs::write(folder.join("a.luau"), "a\n").unwrap();
        git(&["add", "a.luau"]);
        git(&["commit", "-q", "-m", "one"]);
        let state =
            std::env::temp_dir().join(format!("atomacode-wt-strip-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        let dir = threads_dir(&state, &folder);
        let made = |p: &mut AgentPanel| {
            let mut t = Thread::new("claude", &folder, Some(&dir));
            // A thread with no items isn't written.
            t.begin_turn("task", None);
            t.end_turn(Ok(StopReason::EndTurn), None);
            let wts = state.join("worktrees");
            let (work, base) = crate::worktree::create(&folder, &wts, &t.meta.id).unwrap();
            t.set_worktree(Some((work.clone(), base)));
            t.flush().unwrap();
            p.session = Some(Session::new(t));
            work
        };
        let status = |text: &str, error: bool| PanelEvent::Status(text.into(), error);
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state.clone()));
        p.set_trusted(true);
        let mut e = Editors::new();
        let mut click = |p: &mut AgentPanel, c: Click| {
            let mut out = Vec::new();
            p.apply(c, &ctx, &mut e, &mut out);
            out
        };

        // Apply, then Apply again after another turn: each sends what is new.
        let work = made(&mut p);
        std::fs::write(work.join("a.luau"), "a\nb\n").unwrap();
        let out = click(&mut p, Click::ApplyWorktree);
        assert_eq!(out, [status("Applied 1 file from the worktree", false)]);
        let file = p
            .session
            .as_ref()
            .unwrap()
            .thread
            .file()
            .unwrap()
            .to_path_buf();
        let (back, _) = Thread::load(&file).unwrap();
        let applied = back
            .meta
            .worktree_applied
            .clone()
            .expect("the new base is saved");
        assert_eq!(back.meta.worktree_from(), Some(applied.as_str()));
        let out = click(&mut p, Click::ApplyWorktree);
        assert_eq!(
            out,
            [status("Nothing new to apply since the last Apply", false)]
        );
        std::fs::write(work.join("a.luau"), "a\nb\nc\n").unwrap();
        let out = click(&mut p, Click::ApplyWorktree);
        assert_eq!(out, [status("Applied 1 file from the worktree", false)]);
        assert_eq!(std::fs::read(folder.join("a.luau")).unwrap(), b"a\nb\nc\n");

        // Remove asks, saying what isn't applied, and removes nothing yet.
        std::fs::write(work.join("new.luau"), "n\n").unwrap();
        let out = click(&mut p, Click::RemoveWorktree);
        let id = p.session.as_ref().unwrap().thread.meta.id.clone();
        assert_eq!(
            out,
            [PanelEvent::ConfirmRemoveWorktree {
                thread: id.clone(),
                unapplied: 1,
                applied_before: true
            }]
        );
        assert!(work.exists());
        // An answer about another thread removes nothing from this one.
        let out = p.remove_worktree_confirmed("another-thread", true);
        assert_eq!(
            out,
            [status(
                "Another thread is shown now, so no worktree was removed",
                true
            )]
        );
        assert!(work.exists() && !folder.join("new.luau").exists());
        assert!(p.session.as_ref().unwrap().thread.meta.worktree.is_some());
        // `Apply, then remove` applies first.
        let out = p.remove_worktree_confirmed(&id, true);
        assert_eq!(out.last(), Some(&status("Removed the worktree", false)));
        assert_eq!(std::fs::read(folder.join("new.luau")).unwrap(), b"n\n");
        assert!(!work.exists());
        assert!(p.session.as_ref().unwrap().thread.meta.worktree.is_none());
        let (back, _) = Thread::load(&file).unwrap();
        assert!(back.meta.worktree.is_none() && back.meta.worktree_from().is_none());

        // `Remove worktree` deletes what wasn't applied.
        let work = made(&mut p);
        std::fs::write(work.join("lost.luau"), "x\n").unwrap();
        let out = click(&mut p, Click::RemoveWorktree);
        let id = p.session.as_ref().unwrap().thread.meta.id.clone();
        assert_eq!(
            out,
            [PanelEvent::ConfirmRemoveWorktree {
                thread: id.clone(),
                unapplied: 1,
                applied_before: false
            }]
        );
        let _ = p.remove_worktree_confirmed(&id, false);
        assert!(!work.exists() && !folder.join("lost.luau").exists());

        // Not during a turn, and not in a folder that isn't trusted.
        let work = made(&mut p);
        let id = p.session.as_ref().unwrap().thread.meta.id.clone();
        std::fs::write(work.join("a.luau"), "turn\n").unwrap();
        p.session.as_mut().unwrap().thread.begin_turn("go", None);
        assert!(click(&mut p, Click::ApplyWorktree).is_empty());
        assert!(click(&mut p, Click::RemoveWorktree).is_empty());
        assert!(p.remove_worktree_confirmed(&id, false).is_empty());
        let s = p.session.as_mut().unwrap();
        s.thread.end_turn(Ok(StopReason::EndTurn), None);
        p.set_trusted(false);
        for c in [Click::ApplyWorktree, Click::RemoveWorktree] {
            assert!(click(&mut p, c).contains(&PanelEvent::AskTrust));
        }
        assert!(
            p.remove_worktree_confirmed(&id, false)
                .contains(&PanelEvent::AskTrust)
        );
        assert!(work.exists());
        assert_eq!(std::fs::read(folder.join("a.luau")).unwrap(), b"a\nb\nc\n");

        // Deleted by hand: Apply says so, and Remove forgets it without asking.
        p.set_trusted(true);
        std::fs::remove_dir_all(&work).unwrap();
        let out = click(&mut p, Click::ApplyWorktree);
        assert_eq!(out, [status(crate::worktree::GONE, true)]);
        let out = click(&mut p, Click::RemoveWorktree);
        assert_eq!(
            out.last(),
            Some(&status(
                "The worktree's folder was already gone; the thread forgets it",
                false
            ))
        );
        let list = git(&["worktree", "list"]);
        assert_eq!(String::from_utf8_lossy(&list).lines().count(), 1);
        window(&ctx, &mut p, &mut e);
        let _ = std::fs::remove_dir_all(&state);
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    /// M11: the thread shown at quit opens again from its file.
    #[test]
    fn resume_reopens_the_thread() {
        let folder = temp_folder("resume");
        let dir = folder.join("threads");
        let mut t = Thread::new("claude", &folder, Some(&dir));
        t.begin_turn("hello", None);
        t.end_turn(Ok(StopReason::EndTurn), None);
        t.flush().unwrap();
        let file = t.file().unwrap().to_path_buf();
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), None);
        let _ = p.resume(&file);
        assert_eq!(p.session.as_ref().unwrap().thread.meta.id, t.meta.id);
        assert_eq!(p.thread_file(), Some(file));
    }

    #[test]
    fn slash_commands_and_usage_text() {
        use acp_schema::{AvailableCommand, Cost, UsageUpdate};
        let cmds = vec![
            AvailableCommand::new("review", "Review"),
            AvailableCommand::new("Release", "Ship"),
            AvailableCommand::new("init", "Start"),
        ];
        let names = |t: &str| -> Vec<String> {
            command_matches(&cmds, t)
                .iter()
                .map(|c| c.name.clone())
                .collect()
        };
        assert_eq!(names("/re"), ["review", "Release"]);
        assert_eq!(names("/"), ["review", "Release", "init"]);
        assert!(names("/review now").is_empty(), "a space ends the name");
        assert!(names("review").is_empty());
        assert_eq!(
            usage_text(&UsageUpdate::new(53_400, 200_000).cost(Cost::new(0.045, "USD"))),
            "53k / 200k · 0.04 USD"
        );
        assert_eq!(usage_text(&UsageUpdate::new(900, 8_000)), "900 / 8k");
    }

    /// A live thread nothing was said in isn't kept in the background; one with a message is.
    #[test]
    fn park_keeps_only_threads_that_were_used() {
        let folder = temp_folder("panel-park");
        let mut e = Editors::new();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        let mut out = Vec::new();
        p.park(&mut out);
        assert!(p.parked.is_empty() && p.session.is_none());
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        p.session = Some(s);
        p.session.as_mut().unwrap().prompt("stream a shown", None);
        pump(&mut p, &mut e, turn_done);
        p.park(&mut out);
        assert_eq!(p.parked.len(), 1);
        // An untrusted folder, or an agent not found ready, starts nothing early.
        let ctx = Context::default();
        p.start_early(&ctx, &mut out);
        assert!(p.session.is_none());
    }

    /// Roadmap M11: four live threads at once, each with its own agent and transcript; the
    /// background ones get a badge when they finish; one agent killed leaves the others
    /// running.
    #[test]
    fn four_parallel_threads_dont_cross_talk() {
        let folder = temp_folder("panel-parallel");
        let mut e = Editors::new();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        for _ in 0..3 {
            let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
            // Put there by hand: `park` doesn't keep a thread nothing was said in.
            let session = p.session.replace(s).unwrap();
            p.parked.push(Parked {
                session,
                view: View::default(),
                attention: None,
            });
        }
        assert_eq!(p.parked.len(), 3);
        let all_done = |p: &AgentPanel| {
            p.session
                .iter()
                .chain(p.parked.iter().map(|x| &x.session))
                .all(|s| !s.thread.is_turn_running())
        };
        let run = |p: &mut AgentPanel, e: &mut Editors, round: &str| {
            p.session
                .as_mut()
                .unwrap()
                .prompt(&format!("stream {round} shown"), None);
            for (i, x) in p.parked.iter_mut().enumerate() {
                if x.session.is_live() {
                    x.session.prompt(&format!("stream {round} {i}"), None);
                }
            }
            let until = Instant::now() + Duration::from_secs(20);
            while !all_done(p) {
                assert!(Instant::now() < until, "the turns didn't end");
                let _ = p.poll(e);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        run(&mut p, &mut e, "a");
        // No cross-talk: each transcript has its own prompt and one reply.
        let check = |s: &Session, want: &str| {
            let users: Vec<&str> = s
                .thread
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::User { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(users.last().copied(), Some(want));
            let replies = s
                .thread
                .items
                .iter()
                .filter(|i| matches!(i, Item::Agent { .. }))
                .count();
            assert_eq!(replies, users.len());
        };
        check(p.session.as_ref().unwrap(), "stream a shown");
        for (i, x) in p.parked.iter().enumerate() {
            check(&x.session, &format!("stream a {i}"));
            assert_eq!(x.attention, Some(Attention::Finished));
        }
        // One agent dies; the other three keep working.
        p.parked[0].session.kill();
        run(&mut p, &mut e, "b");
        assert!(!p.parked[0].session.is_live());
        check(p.session.as_ref().unwrap(), "stream b shown");
        for (i, x) in p.parked.iter().enumerate().skip(1) {
            check(&x.session, &format!("stream b {i}"));
        }
        // Showing a background thread parks the shown one.
        let mut out = Vec::new();
        p.switch_to(1, &mut out);
        assert!(
            p.session
                .as_ref()
                .unwrap()
                .thread
                .items
                .iter()
                .any(|i| matches!(i, Item::User { text, .. } if text == "stream b 1"))
        );
        assert_eq!(p.parked.len(), 3);
        let _ = p.shutdown();
        assert!(p.session.is_none() && p.parked.is_empty());
    }

    /// ADR 0016: one hunk back, through the buffer as one undo step; when it was the last
    /// hunk the file counts as rejected. A file changed since is left alone.
    #[test]
    fn reject_hunk_puts_one_hunk_back() {
        let folder = temp_folder("panel-hunk");
        let file = folder.join("open.luau");
        std::fs::write(&file, "local a = 1\n").unwrap();
        let mut e = Editors::new();
        e.open(&file).unwrap();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        p.session.as_mut().unwrap().prompt("edit open.luau", None);
        pump(&mut p, &mut e, turn_done);
        let i = changes_index(&p);
        let mut out = Vec::new();
        p.apply(
            Click::RejectHunk(i, 0, 0),
            &Context::default(),
            &mut e,
            &mut out,
        );
        assert!(matches!(
            out[..],
            [PanelEvent::RejectHunk {
                file: 0,
                hunk: 0,
                ..
            }]
        ));
        let ev = p.reject_hunk(i, 0, 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, false)]), "{ev:?}");
        assert_eq!(e.text_of(&file).as_deref(), Some("local a = 1\n"));
        assert!(p.change(i, 0).unwrap().rejected);
        let _ = e.bufs[0].text.undo();
        assert_eq!(
            e.text_of(&file).as_deref(),
            Some("local a = 2 -- by the agent\n")
        );
        // The undo brought back the agent's text: the card takes it back (ADR 0029), so the
        // part can be undone again, and the file isn't marked rejected any more.
        let ev = p.reject_hunk(i, 0, 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, false)]), "{ev:?}");
        assert_eq!(e.text_of(&file).as_deref(), Some("local a = 1\n"));
        // Text nobody wrote is still refused.
        let _ = e.bufs[0].text.undo();
        let _ = e.bufs[0].text.insert("-- mine\n", 0.0);
        let ev = p.reject_hunk(i, 0, 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, true)]), "{ev:?}");
    }

    #[test]
    fn reject_deletes_a_created_file_and_refuses_a_changed_one() {
        let folder = temp_folder("panel-reject-new");
        let mut e = Editors::new();
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        // "write it" asks first, then creates sub/out.txt and reads it back.
        p.session.as_mut().unwrap().prompt("write it", None);
        pump(&mut p, &mut e, |p| {
            !p.session
                .as_ref()
                .unwrap()
                .thread
                .items
                .iter()
                .all(|i| !matches!(i, Item::Permission { .. }))
        });
        let pi = p
            .session
            .as_ref()
            .unwrap()
            .thread
            .items
            .iter()
            .position(|i| matches!(i, Item::Permission { .. }))
            .unwrap();
        p.session.as_mut().unwrap().answer(pi, "allow");
        pump(&mut p, &mut e, turn_done);
        let out_txt = folder.join("sub").join("out.txt");
        let i = changes_index(&p);
        assert_eq!(p.change(i, 0).unwrap().before, None);
        // Changed since the agent wrote it: refused, and the button turns off.
        std::fs::write(&out_txt, "edited by hand\n").unwrap();
        let ctx = Context::default();
        let mut out = Vec::new();
        p.apply(Click::Reject(i, 0), &ctx, &mut e, &mut out);
        // Refused, saying why and what still works.
        assert!(matches!(&out[..], [PanelEvent::Status(t, true)] if t.contains("Ctrl+Z")));
        assert!(p.view.stale.contains(&(i, 0)));
        let ev = p.reject(i, 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, true)]));
        assert!(out_txt.exists());
        // Back to the agent's text: rejecting deletes the file it created.
        std::fs::write(&out_txt, "a\r\nb é\n").unwrap();
        let ev = p.reject(i, 0, &mut e);
        assert!(
            matches!(&ev[..], [PanelEvent::Status(m, false)] if m == "Deleted out.txt"),
            "{ev:?}"
        );
        assert!(!out_txt.exists());
    }

    /// ADR 0016, amended 2026-11-16: two threads and the user at work in one folder. Thread
    /// A's card lists what A did, unattributed rows for what nothing ties to A alone, and
    /// nothing only B or the user touched; Restore all puts back only A's own file and says
    /// what it left. B's edit, the user's save and the user's new file stay.
    #[test]
    fn restore_all_takes_back_only_this_threads_changes() {
        use acp_schema::ToolKind;
        let folder = temp_folder("panel-attribution");
        if crate::git::run(&folder, &["init", "-q"], None).is_err() {
            return; // no git here
        }
        let f = |n: &str| folder.join(n);
        let write = |n: &str, t: &str| std::fs::write(folder.join(n), t).unwrap();
        let read = |n: &str| std::fs::read_to_string(folder.join(n)).ok();
        for (n, t) in [
            ("a.luau", "a1\n"),
            ("b.luau", "b1\n"),
            ("c.luau", "c1\n"),
            ("both.luau", "x1\n"),
        ] {
            write(n, t);
        }
        let mut e = Editors::new();
        e.open(&f("c.luau")).unwrap();
        let (mut a, mut b) = (
            Thread::new("claude", &folder, None),
            Thread::new("codex", &folder, None),
        );
        a.begin_turn("task a", None);
        b.begin_turn("task b", None);
        let mut ck = crate::checkpoint::Checkpoints::open(&folder, &a.meta.id).unwrap();
        let before = ck.snapshot("before turn").unwrap();
        let mut p = panel_with(&folder, Session::new(a));
        p.parked.push(Parked {
            session: Session::new(b),
            view: View::default(),
            attention: None,
        });
        // A writes a.luau and both.luau through AtomaCode; a command of its makes build.out.
        let ta = &mut p.session.as_mut().unwrap().thread;
        write("a.luau", "a2\n");
        ta.record_write(&f("a.luau"), Some("a1\n".into()), "a2\n");
        write("both.luau", "x2\n");
        ta.record_write(&f("both.luau"), Some("x1\n".into()), "x2\n");
        write("build.out", "made by a command\n");
        // B edits b.luau and both.luau with its own tool and reports them.
        write("b.luau", "b2\n");
        write("both.luau", "x3\n");
        let mut call = ToolCall::new("b1", "Edit");
        call.kind = ToolKind::Edit;
        call.content = vec![
            ToolCallContent::Diff(Diff::new(f("b.luau"), "b2\n").old_text("b1\n".to_string())),
            ToolCallContent::Diff(Diff::new(f("both.luau"), "x3\n").old_text("x2\n".to_string())),
        ];
        p.parked[0]
            .session
            .thread
            .apply(SessionUpdate::ToolCall(call));
        // The user saves c.luau in AtomaCode, and makes NOTES.md with another program.
        e.replace_text(0, "c2\n");
        assert_eq!(e.save_all(&[]).saved, 1);
        write("NOTES.md", "my notes\n");
        // One frame: each thread hears what the others and the user wrote.
        p.poll(&mut e);
        let turn = ck.finish_turn(before).unwrap();
        let ta = &mut p.session.as_mut().unwrap().thread;
        ta.end_turn(Ok(StopReason::EndTurn), Some(turn));
        let i = changes_index(&p);
        let rows: Vec<(String, bool)> = match &p.session.as_ref().unwrap().thread.items[i] {
            Item::Changes { files, .. } => files
                .iter()
                .map(|c| (file_name(&c.path), c.is_own()))
                .collect(),
            _ => unreachable!(),
        };
        let mut sorted = rows.clone();
        sorted.sort();
        let row = |n: &str, own| (n.to_owned(), own);
        assert_eq!(
            sorted,
            [
                row("NOTES.md", false),
                row("a.luau", true),
                row("both.luau", false),
                row("build.out", false),
            ]
        );
        let at = |n: &str| rows.iter().position(|r| r.0 == n).unwrap();
        // Restore all asks about A's one file, then puts back only that.
        let ctx = Context::default();
        let mut out = Vec::new();
        p.apply(Click::Reject(i, ALL_FILES), &ctx, &mut e, &mut out);
        // The sheet offers the files no one else is known to have touched, by name.
        let mut unclaimed = vec!["NOTES.md".to_owned(), "build.out".to_owned()];
        assert!(
            matches!(&out[..], [PanelEvent::ConfirmReject { name, file: ALL_FILES, also, .. }]
                if name == "1 file" && { let mut a = also.clone(); a.sort(); a == unclaimed }),
            "{out:?}"
        );
        let ev = p.reject(i, ALL_FILES, &mut e);
        let Some(PanelEvent::Status(text, true)) = ev.last() else {
            panic!("{ev:?}")
        };
        assert!(
            text.starts_with("Restored 1 file to before the turn"),
            "{text}"
        );
        for n in ["NOTES.md", "both.luau", "build.out"] {
            assert!(text.contains(n), "{text}");
        }
        assert!(text.contains("not attributed to this thread"), "{text}");
        assert_eq!(read("a.luau").as_deref(), Some("a1\n"));
        assert_eq!(read("b.luau").as_deref(), Some("b2\n"), "B's edit stays");
        assert_eq!(read("both.luau").as_deref(), Some("x3\n"), "B's edit stays");
        assert_eq!(
            read("c.luau").as_deref(),
            Some("c2\n"),
            "the user's save stays"
        );
        assert_eq!(
            read("NOTES.md").as_deref(),
            Some("my notes\n"),
            "never deleted"
        );
        assert!(read("build.out").is_some());
        // An unattributed file asks first, saying so; its hunks can't be rejected.
        let mut out = Vec::new();
        p.apply(Click::Reject(i, at("NOTES.md")), &ctx, &mut e, &mut out);
        assert!(
            matches!(
                &out[..],
                [PanelEvent::ConfirmReject {
                    created: true,
                    attributed: false,
                    ..
                }]
            ),
            "{out:?}"
        );
        let ev = p.reject_hunk(i, at("both.luau"), 0, &mut e);
        assert!(matches!(&ev[..], [PanelEvent::Status(_, true)]), "{ev:?}");
        assert_eq!(read("both.luau").as_deref(), Some("x3\n"));
        // The card draws both groups.
        theme::choose(&ctx, false);
        window(&ctx, &mut p, &mut e);
        // Confirmed, a new file the thread may not have made goes to the bin, not away.
        let ev = p.reject(i, at("NOTES.md"), &mut e);
        assert!(
            matches!(&ev[..], [PanelEvent::Status(t, false)] if t.contains("Moved NOTES.md")),
            "{ev:?}"
        );
        assert!(read("NOTES.md").is_none());
        assert_eq!(read("NOTES.md.in-bin").as_deref(), Some("my notes\n"));
        // None of A's own left: Restore all asks only about the unclaimed rest, by name.
        unclaimed.remove(0);
        let mut out = Vec::new();
        p.apply(Click::Reject(i, ALL_FILES), &ctx, &mut e, &mut out);
        assert!(
            matches!(&out[..], [PanelEvent::ConfirmReject { file: EVERY_FILE, also, .. }]
                if *also == unclaimed),
            "{out:?}"
        );
        let ev = p.reject(i, EVERY_FILE, &mut e);
        let Some(PanelEvent::Status(text, true)) = ev.last() else {
            panic!("{ev:?}")
        };
        assert!(text.starts_with("Restored 1 file"), "{text}");
        assert!(
            text.contains("both.luau") && !text.contains("build.out"),
            "{text}"
        );
        assert!(read("build.out").is_none());
        assert!(read("build.out.in-bin").is_some());
        assert_eq!(read("both.luau").as_deref(), Some("x3\n"), "B's edit stays");
        // Nothing left that Restore all may touch: no sheet.
        let mut out = Vec::new();
        p.apply(Click::Reject(i, ALL_FILES), &ctx, &mut e, &mut out);
        assert!(out.is_empty(), "{out:?}");
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    /// The B6 follow-up race: thread A's turn ends in the same poll in which parked thread
    /// B's report of a file A also edited is heard (B wrote it before A's last checkpoint).
    /// A's row of it becomes shared, so Restore all on A leaves B's edit.
    #[test]
    fn a_report_heard_as_the_turn_ends_still_counts() {
        use acp_schema::ToolKind;
        let folder = temp_folder("panel-late-report");
        if crate::git::run(&folder, &["init", "-q"], None).is_err() {
            return; // no git here
        }
        let f = folder.join("f.luau");
        std::fs::write(&f, "one\ntwo\n").unwrap();
        let (mut a, mut b) = (
            Thread::new("claude", &folder, None),
            Thread::new("codex", &folder, None),
        );
        a.begin_turn("task a", None);
        b.begin_turn("task b", None);
        let mut ck = crate::checkpoint::Checkpoints::open(&folder, &a.meta.id).unwrap();
        let before = ck.snapshot("before turn").unwrap();
        let mut p = panel_with(&folder, Session::new(a));
        p.parked.push(Parked {
            session: Session::new(b),
            view: View::default(),
            attention: None,
        });
        let edit = |id: &'static str, old: &str, new: &str| {
            let mut call = ToolCall::new(id, "Edit");
            call.kind = ToolKind::Edit;
            call.content = vec![ToolCallContent::Diff(
                Diff::new(f.clone(), new).old_text(old.to_string()),
            )];
            SessionUpdate::ToolCall(call)
        };
        // A edits the first line with its own tool, and its report is heard.
        std::fs::write(&f, "ONE\ntwo\n").unwrap();
        let mut e = Editors::new();
        p.session
            .as_mut()
            .unwrap()
            .thread
            .apply(edit("a1", "one", "ONE"));
        p.poll(&mut e);
        // B edits the second line; A's turn ends; B's report comes in the same poll.
        std::fs::write(&f, "ONE\nTWO\n").unwrap();
        let turn = ck.finish_turn(before).unwrap();
        let ta = &mut p.session.as_mut().unwrap().thread;
        ta.end_turn(Ok(StopReason::EndTurn), Some(turn));
        p.parked[0].session.thread.apply(edit("b1", "two", "TWO"));
        p.poll(&mut e);
        let i = changes_index(&p);
        let Item::Changes { files, .. } = &p.session.as_ref().unwrap().thread.items[i] else {
            unreachable!()
        };
        assert!(!files[0].is_own() && files[0].shared, "{files:?}");
        let mut out = Vec::new();
        p.apply(
            Click::Reject(i, ALL_FILES),
            &Context::default(),
            &mut e,
            &mut out,
        );
        assert!(out.is_empty(), "nothing for Restore all: {out:?}");
        let _ = p.reject(i, EVERY_FILE, &mut e);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ONE\nTWO\n");
        let _ = std::fs::remove_dir_all(folder.parent().unwrap());
    }

    #[test]
    fn restore_summary_names_what_it_left() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            restore_summary(2, &[], &[]),
            "Restored 2 files to before the turn"
        );
        assert_eq!(
            restore_summary(1, &names(&["a.luau"]), &names(&["b", "c", "d", "e", "f"])),
            "Restored 1 file to before the turn. Left as they are: a.luau (changed since the \
             turn); b, c, d and 2 more (not attributed to this thread)"
        );
    }

    /// The roadmap M5 gate: a transcript of 2,000 items draws in under 8 ms per frame while
    /// it scrolls, and an idle panel asks for no repaint.
    /// `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_transcript_2k_items() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("panel-bench");
        let mut t = Thread::new("claude", &folder, None);
        // 2,000 items in 250 turns of 8; every text differs, so egui's galley cache can't
        // answer for an item it hasn't seen.
        for n in 0..250 {
            t.begin_turn(
                &format!("Turn {n}: make the door {n} open when a player touches it"),
                None,
            );
            t.apply(SessionUpdate::AgentThoughtChunk(acp_chunk(&format!(
                "Thinking about door {n}"
            ))));
            t.apply(SessionUpdate::AgentMessageChunk(acp_chunk(&format!(
                "I'll edit **Door{n}.luau** and add a `Touched` handler:\n\n- find door {n}\n- tween it {n} studs up\n\n```lua\nlocal door{n} = workspace.Door{n}\n```"
            ))));
            let mut call = ToolCall::new(format!("t{n}"), format!("Edit Door{n}.luau"));
            call.status = ToolCallStatus::Completed;
            call.content = vec![ToolCallContent::Diff(
                Diff::new(
                    folder.join(format!("Door{n}.luau")),
                    format!("local d = {n}\nreturn d\n"),
                )
                .old_text(format!("local d = 0\nreturn d -- {n}\n")),
            )];
            t.apply(SessionUpdate::ToolCall(call));
            t.apply(SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
                format!("Step {n}"),
                PlanEntryPriority::High,
                PlanEntryStatus::Completed,
            )])));
            t.apply(SessionUpdate::AgentMessageChunk(acp_chunk(&format!(
                "Done with door {n}."
            ))));
            t.end_turn(Ok(StopReason::EndTurn), None);
        }
        let items = t.items.len();
        let mut p = AgentPanel::new();
        p.folder = Some(folder.clone());
        p.session = Some(Session::new(t));
        // Every turn unfolded (ADR 0025): the most there is to draw, as before folding.
        p.view.turns_open = (0..items).collect();
        let mut e = Editors::new();
        // One frame at 60 Hz time, so scroll smoothing and animations progress as in the app.
        let mut clock = 0.0;
        let mut run = |p: &mut AgentPanel, events: Vec<Event>| {
            clock += 1.0 / 60.0;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 800.0))),
                time: Some(clock),
                events,
                focused: true,
                ..Default::default()
            };
            let t = Instant::now();
            let mut full = ctx.run_ui(input, |ui| {
                p.ui(ui, &mut e);
            });
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            full.textures_delta.clear(); // no renderer here
            (
                ms,
                full.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
            )
        };
        // The context's first frames build the font atlas, as at startup; the transcript
        // opens at the bottom.
        for _ in 0..5 {
            run(&mut p, vec![]);
        }
        let mut ms = Vec::new();
        for k in 0..240 {
            // Scroll up 300 points every other frame: about 36,000 points, through the
            // whole transcript.
            let events = if k % 2 == 0 {
                vec![
                    Event::PointerMoved(pos2(200.0, 300.0)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(0.0, 300.0),
                        modifiers: Modifiers::NONE,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                    },
                ]
            } else {
                vec![]
            };
            ms.push(run(&mut p, events).0);
        }
        ms.sort_by(f64::total_cmp);
        let (med, p95, max) = (ms[ms.len() / 2], ms[ms.len() * 95 / 100], ms[ms.len() - 1]);
        // Idle: no input and no turn running. Once scrolling and layout settle, the panel
        // asks for no repaint at all.
        let settled = (1..=300).find(|_| run(&mut p, vec![]).1 == Duration::MAX);
        println!(
            "transcript {items} items: median {med:.2} ms, p95 {p95:.2} ms, max {max:.2} ms; \
             idle after {settled:?} frames"
        );
        assert!(settled.is_some(), "an idle panel kept asking for repaints");
        // The scroll reached the top: the first turn's message was drawn.
        assert!(
            p.view.md.contains_key(&2),
            "the transcript was not scrolled through"
        );
        assert!(max < 8.0, "the 8 ms gate");
    }

    fn acp_chunk(t: &str) -> agent_client_protocol::v1::schema::ContentChunk {
        agent_client_protocol::v1::schema::ContentChunk::new(ContentBlock::Text(TextContent::new(
            t,
        )))
    }

    /// Draws the panel headlessly, with `events` as this frame's input.
    fn frame(
        ctx: &Context,
        p: &mut AgentPanel,
        e: &mut Editors,
        events: Vec<Event>,
    ) -> Vec<PanelEvent> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(420.0, 800.0))),
            events,
            focused: true,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut full = ctx.run_ui(input, |ui| out = p.ui(ui, e));
        full.textures_delta.clear(); // no renderer here
        out
    }

    #[test]
    fn every_item_kind_and_state_draws() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let mut e = Editors::new();
        // No folder, then an empty thread.
        let mut p = AgentPanel::new();
        frame(&ctx, &mut p, &mut e, vec![]);
        let folder = temp_folder("panel-draw");
        p.folder = Some(folder.clone());
        frame(&ctx, &mut p, &mut e, vec![]);
        // A streamed turn, a pending permission, a plan, an error and a stop, all opened.
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        p.session = Some(s);
        let mut ed = Editors::new();
        p.session.as_mut().unwrap().prompt("stream please", None);
        pump(&mut p, &mut ed, turn_done);
        p.session.as_mut().unwrap().prompt("write it", None);
        pump(&mut p, &mut ed, |p| {
            p.session
                .as_ref()
                .unwrap()
                .thread
                .items
                .iter()
                .any(|i| matches!(i, Item::Permission { .. }))
        });
        let s = p.session.as_mut().unwrap();
        s.thread.error("Something went wrong".into());
        s.thread.apply(SessionUpdate::Plan(Plan::new(vec![
            PlanEntry::new("first", PlanEntryPriority::High, PlanEntryStatus::Completed),
            PlanEntry::new(
                "second",
                PlanEntryPriority::Low,
                PlanEntryStatus::InProgress,
            ),
            PlanEntry::new("third", PlanEntryPriority::Low, PlanEntryStatus::Pending),
        ])));
        let mut call = ToolCall::new("d1", "Edit a.luau with a title long enough to be cut");
        call.status = ToolCallStatus::InProgress;
        call.content = vec![
            ToolCallContent::Diff(
                Diff::new(folder.join("a.luau"), "new\n").old_text("old\n".to_string()),
            ),
            ToolCallContent::Content(Content::new(ContentBlock::Text(TextContent::new(
                "line\n".repeat(20),
            )))),
        ];
        call.locations = vec![ToolCallLocation::new(folder.join("a.luau")).line(3)];
        s.thread.apply(SessionUpdate::ToolCall(call));
        let n = s.thread.items.len();
        p.view.open.extend(0..n);
        for _ in 0..3 {
            frame(&ctx, &mut p, &mut e, vec![]);
        }
        // Each state card.
        for state in [
            State::Starting,
            State::NotLoggedIn,
            State::Failed("boom".into()),
            State::Exited("exit code: 1".into()),
            State::Stopped,
            State::CantContinue,
        ] {
            p.session.as_mut().unwrap().state = state;
            frame(&ctx, &mut p, &mut e, vec![]);
        }
        for nr in [
            NotReady::NotInstalled,
            NotReady::NoClaudeCli,
            NotReady::NoNode,
            NotReady::Other("x".into()),
        ] {
            p.not_ready = Some(nr);
            frame(&ctx, &mut p, &mut e, vec![]);
        }
    }

    #[test]
    fn enter_in_the_composer_sends_and_shift_enter_does_not() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("panel-enter");
        let (s, _) = connect(Fake::default(), &folder, start_at(&folder), false);
        let mut p = panel_with(&folder, s);
        let mut e = Editors::new();
        pump(&mut p, &mut e, |p| {
            p.session.as_ref().unwrap().state == State::Ready
        });
        p.focus_composer();
        frame(&ctx, &mut p, &mut e, vec![]);
        let key = |key, shift| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: if shift {
                Modifiers::SHIFT
            } else {
                Modifiers::NONE
            },
        };
        frame(
            &ctx,
            &mut p,
            &mut e,
            vec![Event::Text("stream".into()), key(Key::Enter, true)],
        );
        assert_eq!(p.composer, "stream\n", "Shift+Enter adds a line");
        assert!(p.session.as_ref().unwrap().thread.items.is_empty());
        frame(
            &ctx,
            &mut p,
            &mut e,
            vec![key(Key::Backspace, false), key(Key::Enter, false)],
        );
        assert!(p.composer.is_empty(), "sent: {:?}", p.composer);
        pump(&mut p, &mut e, turn_done);
        assert!(matches!(
            &p.session.as_ref().unwrap().thread.items[0],
            Item::User { text, .. } if text == "stream"
        ));
    }

    #[test]
    fn small_texts() {
        assert_eq!(hunk_words("@@ -4,3 +5,4 @@"), "Lines 5–8");
        assert_eq!(hunk_words("@@ -1 +1 @@"), "Line 1");
        assert_eq!(hunk_words("@@ -3,2 +2,0 @@"), "Lines removed after line 2");
        assert_eq!(stop_text(Some(&StopReason::EndTurn)), None);
        assert_eq!(stop_text(Some(&StopReason::Cancelled)), Some("Stopped"));
        assert_eq!(stop_text(None), None);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(ago(now), "just now");
        assert_eq!(ago(now - 300), "5 min ago");
        assert_eq!(ago(now - 90_000), "yesterday");
        let opts = vec![PermissionOption::new(
            "a",
            "Allow",
            PermissionOptionKind::AllowAlways,
        )];
        assert_eq!(
            answer_text(&opts, &Answer::Selected("a".into())),
            "Always allowed"
        );
        assert_eq!(answer_text(&opts, &Answer::Cancelled), "Cancelled");
    }

    // ---------------------------------------------------------------- ADR 0025

    /// A finished turn with a thought, a tool call and two answers.
    fn finished_turn(folder: &Path, dir: Option<&Path>) -> Thread {
        let mut t = Thread::new("claude", folder, dir);
        t.begin_turn("fix the bug", None);
        t.apply(SessionUpdate::AgentThoughtChunk(acp_chunk("thinking")));
        t.apply(SessionUpdate::AgentMessageChunk(acp_chunk(
            "Looking first.",
        )));
        t.apply(SessionUpdate::ToolCall(ToolCall::new("t1", "Read a.luau")));
        t.apply(SessionUpdate::AgentMessageChunk(acp_chunk("Fixed it.")));
        t.end_turn(Ok(StopReason::EndTurn), None);
        t
    }

    #[test]
    fn a_finished_turn_folds_its_steps_under_one_row() {
        let t = finished_turn(Path::new("/p"), None);
        let f = folds(&t.items, &HashSet::new());
        // user, thought (head), agent, tool, last answer, end.
        assert!(matches!(
            f[1],
            Fold::Head {
                user: 0,
                steps: 3,
                open: false,
                ..
            }
        ));
        assert_eq!(f[2], Fold::Hidden);
        assert_eq!(f[3], Fold::Hidden);
        assert_eq!(f[4], Fold::Show, "the last answer stays");
        assert_eq!(f[0], Fold::Show);
        // Unfolded, every step shows under the row.
        let f = folds(&t.items, &HashSet::from([0]));
        assert!(matches!(f[1], Fold::Head { open: true, .. }));
        assert_eq!(f[2], Fold::Show);
        // A running turn isn't folded.
        let mut t = t;
        t.begin_turn("again", None);
        t.items.push(Item::Thought { text: "t".into() });
        let n = t.items.len();
        assert_eq!(folds(&t.items, &HashSet::new())[n - 1], Fold::Show);
        assert_eq!(took(42), "42s");
        assert_eq!(took(185), "3m 05s");
        assert_eq!(took(3720), "1h 02m");
    }

    #[test]
    fn find_matches_messages_and_tool_titles() {
        let t = finished_turn(Path::new("/p"), None);
        assert_eq!(find_matches(&t.items, "fix"), vec![0, 4]);
        assert_eq!(find_matches(&t.items, "a.luau"), vec![3]);
        assert!(find_matches(&t.items, "").is_empty());
    }

    /// Fork, edit and resend, and side chats: a new thread holding the items before the
    /// point, and the conversation as a seed that goes with its first message once.
    #[test]
    fn a_fork_carries_the_conversation_once() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("fork");
        let state = folder.join("state");
        let dir = threads_dir(&state, &folder);
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state));
        let mut e = Editors::new();
        let mut t = finished_turn(&folder, Some(&dir));
        t.flush().unwrap();
        let parent = t.meta.id.clone();
        p.session = Some(Session::new(t));
        let mut out = Vec::new();
        p.apply(Click::EditResend(0), &ctx, &mut e, &mut out);
        let s = p.session.as_ref().unwrap();
        assert_ne!(s.thread.meta.id, parent);
        assert_eq!(s.thread.meta.parent.as_deref(), Some(parent.as_str()));
        assert_eq!(p.composer, "fix the bug", "the message to edit");
        assert!(matches!(s.thread.items[..], [Item::Notice { .. }]));
        assert!(p.extra_attachments().iter().any(|a| matches!(
            a,
            acp::Attachment::Text { text, .. } if text.is_empty()
        )));
        // A side chat of the parent: every item, listed under it.
        let _ = p.resume(&dir.join(format!("{parent}.jsonl")));
        p.apply(Click::SideChat, &ctx, &mut e, &mut out);
        let s = p.session.as_ref().unwrap();
        assert!(s.thread.meta.side);
        assert!(s.thread.meta.seed.as_deref().unwrap().contains("Fixed it."));
        assert_eq!(s.thread.items.len(), 7, "six items and the notice");
        p.sent_extras();
        assert!(p.extra_attachments().is_empty(), "the seed goes once");
        window(&ctx, &mut p, &mut e);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Rename, pin and archive reach a thread's file; pinned list first, archived only
    /// when asked; the draft stays with its thread.
    #[test]
    fn thread_fields_reach_its_file_and_the_list() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("fields");
        let state = folder.join("state");
        let dir = threads_dir(&state, &folder);
        let saved = |title: &str| {
            let mut t = Thread::new("claude", &folder, Some(&dir));
            t.begin_turn(title, None);
            t.end_turn(Ok(StopReason::EndTurn), None);
            t.flush().unwrap();
            t.file().unwrap().to_path_buf()
        };
        let (old, new) = (saved("older"), saved("newer"));
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state));
        let mut e = Editors::new();
        p.refresh_threads();
        let mut out = Vec::new();
        p.apply(
            Click::Rename(old.clone(), "older".into()),
            &ctx,
            &mut e,
            &mut out,
        );
        p.renaming.as_mut().unwrap().1 = "Renamed".into();
        p.apply(Click::CommitRename, &ctx, &mut e, &mut out);
        p.apply(Click::Pin(old.clone()), &ctx, &mut e, &mut out);
        p.apply(Click::Archive(new.clone()), &ctx, &mut e, &mut out);
        let (t, _) = Thread::load(&old).unwrap();
        assert_eq!((t.meta.title.as_str(), t.meta.pinned), ("Renamed", true));
        assert!(Thread::load(&new).unwrap().0.meta.archived);
        let rows = p.task_rows();
        assert_eq!(rows[0].title, "Renamed", "pinned first");
        window(&ctx, &mut p, &mut e);
        // A draft: kept when another thread is shown, and back when this one is.
        let _ = p.resume(&old);
        p.composer = "half a thought".into();
        let _ = p.resume(&new);
        assert!(p.composer.is_empty());
        let _ = p.resume(&old);
        assert_eq!(p.composer, "half a thought");
        assert!(
            out.iter()
                .all(|e| !matches!(e, PanelEvent::Status(_, true)))
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// Board and Automations pages draw, and a to-do is kept in the folder's board.
    #[test]
    fn the_board_keeps_its_to_dos() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("board");
        let state = folder.join("state");
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state.clone()));
        let mut e = Editors::new();
        let mut out = Vec::new();
        p.apply(Click::Page(Page::Board), &ctx, &mut e, &mut out);
        p.todo_text = "write the docs".into();
        p.apply(Click::Board(BoardClick::AddTodo), &ctx, &mut e, &mut out);
        window(&ctx, &mut p, &mut e);
        let board = crate::board::Board::load(&threads_dir(&state, &folder));
        assert_eq!(board.todos.len(), 1);
        assert_eq!(p.column(&board.todos[0]), work::Column::ToDo);
        p.auto_form.name = "check".into();
        p.auto_form.prompt = "look".into();
        p.auto_form.when = "soon".into();
        p.apply(
            Click::Board(BoardClick::AddAutomation),
            &ctx,
            &mut e,
            &mut out,
        );
        assert!(matches!(out.last(), Some(PanelEvent::Status(_, true))));
        p.auto_form.when = "30".into();
        p.apply(
            Click::Board(BoardClick::AddAutomation),
            &ctx,
            &mut e,
            &mut out,
        );
        p.apply(Click::Page(Page::Automations), &ctx, &mut e, &mut out);
        assert_eq!(p.board.automations.len(), 1);
        window(&ctx, &mut p, &mut e);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// ADR 0026: search looks inside threads, a snoozed thread leaves the list, a pin and a
    /// quote reach the thread and the composer, `@agent` names another agent.
    #[test]
    fn search_snooze_pins_and_agent_mentions() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("more");
        let state = folder.join("state");
        let dir = threads_dir(&state, &folder);
        let mut t = finished_turn(&folder, Some(&dir));
        t.flush().unwrap();
        let path = t.file().unwrap().to_path_buf();
        let id = t.meta.id.clone();
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state));
        let mut e = Editors::new();
        p.refresh_threads();
        assert!(
            p.text_matches("fixed it").contains(&id),
            "found by its answer"
        );
        assert!(p.text_matches("no such words").is_empty());
        let mut out = Vec::new();
        p.apply(
            Click::Snooze(path.clone(), Some(30)),
            &ctx,
            &mut e,
            &mut out,
        );
        assert!(Thread::load(&path).unwrap().0.meta.snooze_until.is_some());
        window(&ctx, &mut p, &mut e);
        let _ = p.resume(&path);
        p.apply(Click::PinMessage(4), &ctx, &mut e, &mut out);
        assert_eq!(p.session.as_ref().unwrap().thread.meta.pins, [4]);
        p.apply(Click::Quote(4), &ctx, &mut e, &mut out);
        assert_eq!(
            p.composer,
            "> Fixed it.

"
        );
        window(&ctx, &mut p, &mut e);
        let mut agents = p.agents.clone();
        let mut other = agents.list[0].clone();
        other.id = "gemini".into();
        agents.list.push(other);
        p.set_agents(agents);
        assert_eq!(
            p.agent_mention("@gemini check this"),
            Some(("gemini".into(), "check this".into()))
        );
        assert_eq!(p.agent_mention("@nobody hi"), None);
        p.apply(Click::HandOff("gemini".into()), &ctx, &mut e, &mut out);
        assert_eq!(p.session.as_ref().unwrap().thread.meta.agent, "gemini");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// ADR 0026: the Inbox answers a background thread's question, and Usage draws.
    #[test]
    fn the_inbox_answers_in_place() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("inbox");
        let mut p = AgentPanel::new();
        p.folder = Some(folder.clone());
        let mut e = Editors::new();
        let mut t = finished_turn(&folder, None);
        t.edit_meta(|m| {
            m.cost = Some((1_250_000, "USD".into()));
            m.context = Some((50_000, 200_000));
        });
        p.session = Some(Session::new(t));
        let mut out = Vec::new();
        for page in [Page::Inbox, Page::Usage] {
            p.apply(Click::Page(page), &ctx, &mut e, &mut out);
            window(&ctx, &mut p, &mut e);
        }
        assert_eq!(p.needs_you(), 0);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// ADR 0026: agents start, read and message threads, add to-dos and show cards; a card's
    /// choice answers the agent.
    #[test]
    fn agent_tools_reach_threads_the_board_and_the_transcript() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let folder = temp_folder("tools");
        let state = folder.join("state");
        let dir = threads_dir(&state, &folder);
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state.clone()));
        let mut t = finished_turn(&folder, Some(&dir));
        t.flush().unwrap();
        let id = t.meta.id.clone();
        p.session = Some(Session::new(t));
        p.callers.lock().unwrap().insert("tok".into(), id.clone());
        let call = |p: &mut AgentPanel, tool: &str, args: serde_json::Value| {
            p.mcp_tool(tool, &args, "tok", &ctx)
        };
        let list = call(&mut p, "threads_list", serde_json::json!({})).unwrap();
        assert!(list.contains(&id) && list.contains("fix the bug"), "{list}");
        let read = call(&mut p, "thread_read", serde_json::json!({"id": id})).unwrap();
        assert!(read.contains("Fixed it."));
        assert!(call(&mut p, "thread_read", serde_json::json!({"id": "nope"})).is_err());
        assert!(
            call(
                &mut p,
                "thread_send",
                serde_json::json!({"id": id, "message": "hi"})
            )
            .is_err()
        );
        call(
            &mut p,
            "todo_add",
            serde_json::json!({"text": "from the agent"}),
        )
        .unwrap();
        assert_eq!(
            crate::board::Board::load(&dir).todos[0].text,
            "from the agent"
        );
        call(
            &mut p,
            "show_visual",
            serde_json::json!({"title": "Pick", "markdown": "| a | b |
|---|---|
| 1 | 2 |", "choices": ["A", "B"]}),
        )
        .unwrap();
        let n = p.session.as_ref().unwrap().thread.items.len();
        assert!(
            matches!(&p.session.as_ref().unwrap().thread.items[n - 1], Item::Visual { choices, .. } if choices.len() == 2)
        );
        let mut e = Editors::new();
        window(&ctx, &mut p, &mut e);
        // An unknown token can't start threads.
        assert!(
            p.mcp_tool(
                "thread_create",
                &serde_json::json!({"prompt": "x"}),
                "other",
                &ctx
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// ADR 0026: All folders lists every folder's threads; one of another folder asks the
    /// app to open that folder.
    #[test]
    fn all_folders_lists_each_folders_threads() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let (a, b) = (temp_folder("fold-a"), temp_folder("fold-b"));
        let state = a.join("state");
        for f in [&a, &b] {
            let mut t = finished_turn(f, Some(&threads_dir(&state, f)));
            t.flush().unwrap();
        }
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(a.clone()), Some(state));
        let all = p.all_folders();
        assert_eq!(all.len(), 2);
        let (other, threads) = all.iter().find(|(f, _)| *f == b).unwrap();
        let mut e = Editors::new();
        let mut out = Vec::new();
        p.apply(Click::Page(Page::Folders), &ctx, &mut e, &mut out);
        window(&ctx, &mut p, &mut e);
        p.apply(
            Click::OtherFolder(other.clone(), threads[0].0.clone()),
            &ctx,
            &mut e,
            &mut out,
        );
        assert!(matches!(out.last(), Some(PanelEvent::OpenFolder { folder, .. }) if *folder == b));
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    /// ADR 0026: the computer tools refuse until the user turns computer use on.
    #[test]
    fn computer_use_waits_for_the_user() {
        let ctx = Context::default();
        let folder = temp_folder("computer");
        let state = folder.join("state");
        let mut p = AgentPanel::new();
        let _ = p.set_folder(Some(folder.clone()), Some(state));
        let t = finished_turn(&folder, None);
        let id = t.meta.id.clone();
        p.session = Some(Session::new(t));
        p.callers.lock().unwrap().insert("tok".into(), id);
        let click = serde_json::json!({"x": 1, "y": 1});
        let e = p
            .mcp_tool("computer_click", &click, "tok", &ctx)
            .unwrap_err();
        assert!(e.contains("off for this thread"), "{e}");
        let mut ed = Editors::new();
        let mut out = Vec::new();
        p.apply(Click::ToggleComputer, &ctx, &mut ed, &mut out);
        assert!(p.session.as_ref().unwrap().thread.meta.computer);
        assert!(
            p.mcp_tool(
                "computer_key",
                &serde_json::json!({"keys": "ctrl+nope"}),
                "tok",
                &ctx
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&folder);
    }
}
