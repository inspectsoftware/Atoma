//! The application shell: panels, status bar, link chip, heroes, unsaved-changes sheet,
//! shortcuts, window title and close handling (docs/ATOMACODE_DESIGN.md §2, §4.1–§4.4,
//! §4.17, §4.19, §5–§7).

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText,
    Sense, Stroke, Ui, ViewportCommand, vec2,
};

use crate::agent_ui::{AgentPanel, PanelEvent};
use crate::commands::{Command, Keymap, Mode, Palette, Pick, Sources, When};
use crate::editor::{Editors, Status, TabMenu};
use crate::fileops;
use crate::files::{Class, FileAction, FileTree, Watcher};
use crate::index::FileIndex;
use crate::intel::{Intel, IntelEvent};
use crate::link::{Level, Link, LinkEvent};
use crate::lsp::{Lsp, LspEvent, ServerState};
use crate::output::{self, BottomTabs, LinkStatus, Output, OutputAction, TAB_PROBLEMS, Target};
use crate::paint::ViewGlyph;
use crate::paint::{self, ChipGlyph, ChipStyle, PillKind, PillSize};
use crate::problems::ProblemsView;
use crate::rustudio::{self, InstanceTree, STUDIO_NAME};
use crate::search::{SearchAction, SearchView};
use crate::session::{self, Session};
use crate::settings::{self, AutoSave, Problem, Settings};
use crate::{Args, theme};

/// The open folder and everything derived from it.
struct Folder {
    root: PathBuf,
    name: String,
    files: FileTree,
    instances: InstanceTree,
    /// The folder's git (ADR 0014) and its view.
    git: crate::git::Git,
    scm: crate::scm::ScmView,
    watcher: Option<Watcher>,
    /// `[files] exclude` and `watcher_exclude` as the watcher, the tree, the index and Search
    /// were last set up with; `None` until the first frame after the folder opens.
    excludes: Option<(String, String)>,
    /// The file list for Go to file (§4.24).
    index: FileIndex,
    /// The Search view (§4.23).
    search: SearchView,
}

/// The side views in switch order (§2, Layout v2), as `side_tab` indexes them.
const SIDE_VIEWS: [(ViewGlyph, &str); 5] = [
    (ViewGlyph::Files, "Files (Ctrl+Shift+E)"),
    (ViewGlyph::Instances, "Instances"),
    (ViewGlyph::Search, "Search (Ctrl+Shift+F)"),
    (ViewGlyph::SourceControl, "Source control (Ctrl+Shift+G)"),
    (ViewGlyph::Extensions, "Extensions (Ctrl+Shift+X)"),
];
const SEARCH_VIEW: usize = 2;
const SCM_VIEW: usize = 3;
/// The Extensions view (ADR 0020): the one side view that needs no open folder.
const EXT_VIEW: usize = 4;
/// Recent files kept for Go to file.
const RECENT: usize = 50;

/// The unsaved-changes sheet (§4.19).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sheet {
    CloseTab(usize),
    Quit,
}

/// A Source control question (§4.31, ADR 0014 amended 2026-11-16). Paths are the
/// repository's; `name` is the file's name.
#[derive(Clone, Debug, PartialEq)]
enum GitAsk {
    /// Abort or Skip: neither can be taken back.
    Step(crate::git::Op, crate::git::Step),
    /// Mark resolved, though `blocks` conflict blocks are left.
    Resolve {
        path: String,
        name: String,
        blocks: usize,
    },
    /// One side deleted the file, the other changed it: keep it or delete it.
    KeepOrDelete { path: String, name: String },
    /// A pull can't fast-forward: merge, rebase or neither (ADR 0014 decision 8, amended
    /// 2026-11-16).
    Diverged(crate::git::Diverged),
    /// Set `core.longpaths` so git reads folders past Windows' 260-char limit.
    LongPaths,
}

/// What a save the disk check stopped was for: it goes on once the conflict sheet is
/// answered with Overwrite or Reload and discard (ADR 0007 decision 5, amended 2026-11-16).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Then {
    Save,
    SaveAll,
    Quit,
    /// The unsaved-changes sheet's Save, for the conflict's tab.
    CloseTab,
    /// Run, Build, Debug or a test run, saved first.
    Run(Command),
}

/// The conflict sheet's answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Answer {
    Overwrite,
    Compare,
    Reload,
    /// Save all's: save the files that don't conflict.
    Others,
    Cancel,
}

/// Saves the disk check stopped, being asked about (§4.19).
struct DiskConflict {
    conflicts: Vec<crate::editor::Conflict>,
    then: Then,
    /// Raised from the agent window: drawn there while it is open.
    agent: bool,
    /// Compare's rows, the disk against the buffer, while shown.
    compare: Option<Vec<(char, String)>>,
}

/// What rustudio last said about itself on the link.
struct Hello {
    project: String,
    name: String,
}

/// Test harness state for `--screenshot`.
struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    /// Set by the screenshot callback once the file is written.
    done: Arc<AtomicBool>,
}

/// A gutter being computed: its key and where the marks will arrive.
type GutterJob = (
    (PathBuf, u64, u64),
    std::sync::mpsc::Receiver<Vec<(std::ops::Range<usize>, crate::git::Mark)>>,
);

/// A rename's or code action's edits (see [`IntelEvent::Edit`]).
struct PendingEdit {
    confirm: String,
    done: String,
    files: Vec<crate::intel::FileEdits>,
    then: Option<lsp_types::Command>,
}

/// How long Ctrl+S waits for the language server's formatting before it saves unformatted.
const FORMAT_WAIT: Duration = Duration::from_millis(1500);

/// A Ctrl+S waiting for the file's language server to format it (`[format] on_save`, user
/// study item lang-05): the file, its revision when the server was asked, and the deadline.
struct FormatSave {
    path: PathBuf,
    revision: u64,
    until: Instant,
}

impl FormatSave {
    /// Each frame, after the answers are in: whether to save now. The server answered (its
    /// edits are applied by then), the text changed (typing cancels the format) or the file
    /// was closed, or the wait is over.
    fn due(&self, intel: &Intel, editors: &Editors, now: Instant) -> bool {
        let b = editors.bufs.iter().find(|b| b.path == self.path);
        !intel.format_waiting(&self.path)
            || b.map(|b| b.text.revision()) != Some(self.revision)
            || now >= self.until
    }

    /// Saves the file as Ctrl+S does; a format still asked is cancelled. When the server
    /// hadn't answered and the text was unchanged, a save that worked says so: `Saved
    /// without formatting: {server} didn't answer in time.`, or the save's own note (the disk
    /// couldn't be checked) with that sentence after it. A failed save keeps its error.
    fn save(self, intel: &mut Intel, lsp: &mut Lsp, editors: &mut Editors) -> Saved {
        let b = editors.bufs.iter().find(|b| b.path == self.path);
        let unchanged = b.is_some_and(|b| b.text.revision() == self.revision);
        let server = if intel.format_waiting(&self.path) {
            intel.cancel_format(lsp)
        } else {
            None
        };
        let mut saved = editors.save_path(&self.path);
        if let (Some(server), true, Some(Ok(s))) = (server, unchanged, &mut saved)
            && !s.error
        {
            s.text = if s.text == format!("Saved {}", file_name(&self.path)) {
                format!("Saved without formatting: {server} didn't answer in time.")
            } else {
                format!("{}. Not formatted: {server} didn't answer in time.", s.text)
            };
        }
        saved
    }
}

/// A save's result: `None` when there was nothing to save, else its status or the conflict
/// to ask about.
type Saved = Option<Result<Status, crate::editor::Conflict>>;

/// What [`ctrl_s`] did with the active file, or leaves to the app.
#[derive(Debug)]
enum CtrlS {
    /// No file, or its save already waits for its language server.
    Nothing,
    /// It changed on disk: asked about before anything formats it.
    Conflict(crate::editor::Conflict),
    /// Its own formatter runs (the app's `format_active`), then the save.
    Formatter,
    /// Its language server was asked: the save waits for it ([`FormatSave`]).
    Waits,
    /// Saved now, unformatted.
    Saved(Saved),
}

/// Ctrl+S on the active file (user study item lang-05). A save still waiting for another
/// file's server happens first, unformatted: its result comes back first. With
/// `[format] on_save` on and a format to run (`own`: the file has a formatter of its own;
/// else a ready server that formats it), the disk is checked before the format: a file
/// with nothing to format is read once, by the save.
fn ctrl_s(
    waiting: &mut Option<FormatSave>,
    intel: &mut Intel,
    lsp: &mut Lsp,
    editors: &mut Editors,
    on_save: bool,
    own: bool,
) -> (Option<Saved>, CtrlS) {
    let active = editors.active.and_then(|i| editors.bufs.get(i));
    let Some((path, revision, dirty)) =
        active.map(|b| (b.path.clone(), b.text.revision(), b.dirty))
    else {
        return (None, CtrlS::Nothing);
    };
    let earlier = match waiting.take() {
        // A second Ctrl+S while the server formats this file: its save is coming.
        Some(w) if w.path == path => {
            *waiting = Some(w);
            return (None, CtrlS::Nothing);
        }
        Some(w) => Some(w.save(intel, lsp, editors)),
        None => None,
    };
    let server = !own && Intel::formats(lsp, &path);
    if on_save && dirty && (own || server) {
        if let Some(c) = editors.active_conflict() {
            return (earlier, CtrlS::Conflict(c));
        }
        if own {
            return (earlier, CtrlS::Formatter);
        }
        if intel.format(lsp, editors) {
            *waiting = Some(FormatSave {
                path,
                revision,
                until: Instant::now() + FORMAT_WAIT,
            });
            return (earlier, CtrlS::Waits);
        }
    }
    (earlier, CtrlS::Saved(editors.save_active()))
}

/// The test run whose results are shown (ADR 0021 decision 6).
struct TestRun {
    /// Its task's name, to pick its output out of the runner's readings.
    task: String,
    kind: crate::testrun::Kind,
    /// Where it runs: the paths it prints start here.
    dir: PathBuf,
    /// The latest output read, waiting to be turned into results.
    output: Option<String>,
    /// The summary was shown: the run is over.
    done: bool,
}

/// What `Test: …` runs.
#[derive(Clone, Copy, PartialEq)]
enum TestScope {
    All,
    File,
    Caret,
}

/// A file with more lines gets no test marks in its gutter: its tests are looked for on the
/// UI thread.
const TEST_MARKS_MAX_LINES: usize = 20_000;

/// A chain waiting for the answers to its `${input:Label}` placeholders (ADR 0021
/// decision 4).
struct TaskInput {
    name: String,
    dir: PathBuf,
    steps: Vec<crate::tasks::Task>,
    /// The labels still to ask; the first is in the palette now.
    labels: std::collections::VecDeque<String>,
    answers: Vec<(String, String)>,
}

pub struct App {
    folder: Option<Folder>,
    editors: Editors,
    link: Link,
    port_busy: bool,
    retrying: bool,
    hello: Option<Hello>,
    connected_at: Option<Instant>,
    output: Output,
    /// The `AtomaCode` Output channel: settings problems and AtomaCode's own errors, also
    /// written to the log file (ADR 0009 decision 6).
    app_log: Output,
    /// One Output channel per program AtomaCode runs (agents, language servers), named after
    /// it: its stderr and problems (ADR 0009 decision 6).
    program_logs: Vec<Output>,
    /// The language servers (ADR 0012), the Problems tab (§4.27) and code intelligence
    /// (§4.28).
    lsp: Lsp,
    intel: Intel,
    problems_view: ProblemsView,
    /// The bottom panel's tabs (ADR 0008 decision 3).
    tabs: BottomTabs,
    /// The `[lsp]` and `[format]` settings problems last shown.
    lsp_problems: Vec<String>,
    /// A rename or code action waiting for its confirmation.
    confirm_edit: Option<PendingEdit>,
    /// A Ctrl+S waiting for the language server's formatting.
    format_save: Option<FormatSave>,
    /// The Terminal tab's terminals (ADR 0013).
    terminals: crate::terminal::Terminals,
    /// Whether the window had focus last frame (git refreshes when it comes back).
    was_focused: bool,
    /// A git remote command that wanted credentials: offered to run in a terminal.
    git_auth: Option<String>,
    /// A Source control question waiting (§4.31): abort or skip, a file marked resolved
    /// with markers left, or keep or delete a file one side deleted.
    confirm_git: Option<GitAsk>,
    /// The conflict bands: what they were last found for (path, revision, git generation).
    bands_for: Option<(PathBuf, u64, u64)>,
    /// `Diff against HEAD`: its title and unified rows (§4.31).
    diff_view: Option<(String, Vec<(char, String)>)>,
    /// The gutter: what it was last computed for (path, revision, git generation), when
    /// that key was first seen, and a computation running.
    gutter_for: Option<(PathBuf, u64, u64)>,
    gutter_seen: Option<((PathBuf, u64, u64), std::time::Instant)>,
    gutter_job: Option<GutterJob>,
    format: crate::format::FormatSettings,
    /// A running `Download Roblox type definitions`, reporting when it is done.
    definitions: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// Why the last download failed, kept on the Roblox types chip until it is retried.
    definitions_error: Option<String>,
    /// `Not a Roblox project` on the Roblox types chip: hidden for this folder (session).
    not_roblox: bool,
    /// A `.vsix` being installed on a thread (ADR 0020): its file name and the outcome.
    installing: Option<std::sync::mpsc::Receiver<(String, Result<crate::vsix::Installed, String>)>>,
    /// The installed extensions, as last read.
    extensions: Vec<crate::ext::Extension>,
    /// The programs the user let installed extensions start (`extension-programs.toml`).
    allowed_programs: Vec<String>,
    /// The colour theme in use in the code view (`colour-theme.toml`), while it loads.
    colour_theme: Option<crate::ext::ThemeChoice>,
    /// The Extensions view's search state, and the Open VSX worker it asks.
    ext_view: crate::ext_ui::View,
    registry: crate::openvsx::Registry,
    /// An extension's own page (ADR 0020 decision 13), shown in the place of the code.
    ext_page: Option<crate::ext_page::Page>,
    /// A help page (§4.32), shown in the place of the code; it and `ext_page` take turns.
    help: Option<crate::help::Page>,
    /// The active tab as `central` last saw it: when it changes, either page closes.
    page_tab: Option<usize>,
    /// The Output channel shown: 0 AtomaCode (the default), 1 rustudio, then the agents' channels.
    channel: usize,
    /// The agents (§4.26, §4.35) and their window (ADR 0022): whether it is open, the size
    /// it opens with, and its size now, for the session.
    agent: AgentPanel,
    show_agent: bool,
    /// When the agent window last asked for a git action, whose result it shows too.
    agent_git_at: Option<Instant>,
    /// The git generation the agent window last heard about.
    agent_git_gen: Option<u64>,
    agent_open: [f32; 2],
    agent_size: [f32; 2],
    /// Bring the agent window, or the main one, to the front on the next frame.
    agent_front: bool,
    main_front: bool,
    /// A file the agent window asked to save (its `Save`, or Ctrl+S there).
    agent_save: Option<PathBuf>,
    /// `Delete thread…`'s confirmation while open: the thread's file and title.
    confirm_thread: Option<(PathBuf, String)>,
    /// `Revert files to here` on a user message (ADR 0025): the item, its turns and files.
    confirm_revert: Option<(usize, usize, usize)>,
    /// A background thread wants the user: flash the taskbar and show a notification if no
    /// window has the focus.
    want_attention: Option<String>,
    /// The computer is asked to stay awake (ADR 0026).
    awake: bool,
    /// All folders' click: the folder to open next frame, and the thread to show in it.
    open_thread_in: Option<(PathBuf, PathBuf)>,
    /// The worktree strip's Remove confirmation while open: the thread it asks about, the
    /// files not applied yet, and whether Apply to folder ran before.
    confirm_worktree: Option<(String, usize, bool)>,
    /// The window icon, for the agent window too.
    icon: std::sync::Arc<egui::IconData>,
    /// The `[agents]` settings problems last shown, so a reload adds no repeated rows.
    agent_problems: Vec<String>,
    /// AtomaCode's MCP server for the agents (ADR 0017); `None` if it couldn't listen.
    mcp: Option<crate::mcp::Server>,
    /// The `@` mention last ranked for the composer, and when the problems were last given.
    mention_query: Option<String>,
    problems_at: Option<Instant>,
    /// The task chains running (M12; several at once since ADR 0021 decision 4), and the
    /// tasks the palette lists.
    task_runner: crate::tasks::Runner,
    task_list: Vec<(String, String)>,
    /// The chain whose questions are being asked, and the last answer to each label, which
    /// the next question with that label starts from.
    task_input: Option<TaskInput>,
    task_answers: std::collections::HashMap<String, String>,
    /// The last test run (ADR 0021 decision 6), what it said about each test, and a number
    /// that changes with the results.
    test_run: Option<TestRun>,
    test_results: Vec<crate::testrun::TestResult>,
    test_gen: u64,
    /// The gutter's test marks: what they were made for (file, revision, results), and
    /// since when that has been the state, so marks wait for the text to rest.
    test_marks_for: Option<(PathBuf, u64, u64)>,
    test_marks_seen: Option<((PathBuf, u64, u64), Instant)>,
    /// The debugger (ADR 0021 decision 7): its breakpoints, session and tab.
    debugger: crate::debug::Debugger,
    /// A session that starts when this build chain ends well, and one whose build did.
    debug_after: Option<(String, crate::dap::Adapter, crate::dap::Target)>,
    debug_ready: Option<(crate::dap::Adapter, crate::dap::Target)>,
    side_tab: usize,
    show_side: bool,
    show_output: bool,
    status: Option<(Status, Instant)>,
    caret: Option<(usize, usize)>,
    /// Set by Ctrl+Shift+E; cleared by Esc, opening a file, a jump or a click.
    tree_focus: bool,
    sheet: Option<Sheet>,
    sheet_error: Option<String>,
    /// The conflict sheet (§4.19) while open: saves that would have written over a change
    /// on disk.
    disk_conflict: Option<DiskConflict>,
    /// The command palette (Ctrl+Shift+P, §4.20).
    palette: Palette,
    quit_confirmed: bool,
    title: String,
    /// The Discord card (ADR 0024).
    presence: crate::presence::Presence,
    first_frame: bool,
    shot: Option<Shot>,
    /// Effective settings and keymap (ADR 0007), reloaded when their files change.
    settings: Settings,
    keymap: Keymap,
    /// The per-user config folder (settings, keymap, trust list) and its watcher.
    config: Option<PathBuf>,
    config_watcher: Option<Watcher>,
    /// The open folder is in the trust list.
    trusted: bool,
    /// The problems last shown in Output, so a reload with the same ones adds no rows.
    problems: Vec<Problem>,
    /// The per-user state folder (sessions) and the session writer thread.
    state: Option<PathBuf>,
    session_writer: Option<session::Writer>,
    /// The open folder's session lock (ADR 0007 decision 4, amended 2026-11-16), and whether
    /// another AtomaCode window held it when the folder opened: then this window keeps no
    /// unsaved text and writes no session, and a lock problem is logged once.
    session_lock: Option<session::Lock>,
    session_shared: bool,
    lock_problem_logged: bool,
    /// The fingerprint of the last session sent to the writer, and when.
    session_sent: (u64, Instant),
    /// (active tab, editor had focus) last frame, for auto-save on focus change.
    edit_focus: (Option<usize>, bool),
    /// Files opened in this folder, newest first (Go to file, the session).
    recent: Vec<PathBuf>,
    /// The side panel's width and the bottom panel's height, as last drawn (the session).
    side_w: f32,
    bottom_h: f32,
    /// The Replace all confirmation (§4.23) while open: (matches, files).
    confirm_replace: Option<(usize, usize)>,
    /// `Reject file`'s or Restore all's confirmation (§4.26) while open: (item, file, name,
    /// created, attributed, the unclaimed files Restore all can also put back, whether it
    /// will).
    #[allow(clippy::type_complexity)]
    confirm_reject: Option<(usize, usize, String, bool, bool, Vec<String>, bool)>,
    /// The Delete confirmation (§4.32) while open: what goes to the Recycle Bin.
    confirm_delete: Option<PathBuf>,
    /// The trust question is open (§4.22): after a folder the user was never asked about
    /// opened, or after something that needs trust was tried in an untrusted folder.
    ask_trust: bool,
    /// The known language server whose install is being offered (§4.28), by name; and since
    /// when an install has been running in a terminal, with the last look for its program.
    install_offer: Option<String>,
    install_watch: Option<(Instant, Instant)>,
    /// The install sheet's name, title and words, worked out when it opens and after each
    /// look, not each frame (each needs a few `PATH` scans).
    install_words: Option<(String, String, InstallWords)>,
    /// Python's Scripts folders, watched while a `pip` install runs.
    pip_watch: Option<PipWatch>,
    path_refresh: PathRefresh,
    /// Whether the window had the focus last frame, and when coming back to it last
    /// refreshed `PATH`.
    path_focus: (bool, Option<Instant>),
    /// The Settings panel (ADR 0023, §4.36): whether it is open, and its own state.
    show_settings: bool,
    settings_view: crate::settings_ui::View,
    /// What it shows, gathered when the settings load: the user's and the folder's files as
    /// written, what is wrong with the user's, the language servers, the agents (name,
    /// command line, found on `PATH`) and the trust list.
    user_table: toml::Table,
    folder_table: toml::Table,
    user_problem: Option<String>,
    server_rows: Vec<crate::settings_ui::Server>,
    agent_rows: Vec<(String, String, bool)>,
    trusted_folders: Vec<String>,
    /// The `[window] zoom` last given to egui. Only a change of the setting is applied, so
    /// Ctrl+Plus and Ctrl+Minus keep working in between.
    zoom: f32,
    /// The system's fonts (`fonts.rs`), and the font settings last put to use: the code's
    /// and the window's.
    system_fonts: crate::fonts::SystemFonts,
    fonts_used: Option<(String, String)>,
}

/// The Settings panel's size, made smaller to fit the window (§4.36).
const SETTINGS_PANEL: [f32; 2] = [920.0, 680.0];

/// Where deleted files go, by its name on this OS.
#[cfg(windows)]
pub(crate) const BIN: &str = "Recycle Bin";
#[cfg(not(windows))]
pub(crate) const BIN: &str = "Trash";

const INFO_STATUS: Duration = Duration::from_secs(3);
const ERROR_STATUS: Duration = Duration::from_secs(4);
const BEAM_LAP: f32 = 0.9;
/// Sessions are written at most this often while something changes (ADR 0007).
const SESSION_EVERY: Duration = Duration::from_secs(2);

impl App {
    pub fn new(ctx: &egui::Context, args: Args) -> Self {
        let ctx = ctx.clone();
        let mut app = App {
            folder: None,
            editors: Editors::new(),
            link: Link::start(args.port, ctx.clone()),
            port_busy: false,
            retrying: false,
            hello: None,
            connected_at: None,
            output: Output::new(),
            app_log: Output::channel("Atoma Code", false),
            program_logs: Vec::new(),
            lsp: Lsp::new(Some(ctx.clone())),
            intel: Intel::default(),
            problems_view: ProblemsView::default(),
            tabs: BottomTabs::default(),
            lsp_problems: Vec::new(),
            confirm_edit: None,
            format_save: None,
            terminals: Default::default(),
            was_focused: true,
            git_auth: None,
            confirm_git: None,
            bands_for: None,
            diff_view: None,
            gutter_for: None,
            gutter_seen: None,
            gutter_job: None,
            format: Default::default(),
            definitions: None,
            definitions_error: None,
            not_roblox: false,
            installing: None,
            extensions: Vec::new(),
            allowed_programs: Vec::new(),
            colour_theme: None,
            ext_view: Default::default(),
            registry: crate::openvsx::Registry::new(&ctx),
            ext_page: None,
            help: None,
            page_tab: None,
            channel: 0,
            agent: AgentPanel::new(),
            show_agent: false,
            agent_git_at: None,
            agent_git_gen: None,
            agent_open: AGENT_WINDOW,
            agent_size: AGENT_WINDOW,
            agent_front: false,
            main_front: false,
            agent_save: None,
            confirm_thread: None,
            confirm_revert: None,
            want_attention: None,
            awake: false,
            open_thread_in: None,
            confirm_worktree: None,
            icon: std::sync::Arc::new(
                eframe::icon_data::from_png_bytes(crate::ICON).unwrap_or_default(),
            ),
            agent_problems: Vec::new(),
            mcp: crate::mcp::Server::start(Some(ctx.clone())).ok(),
            mention_query: None,
            problems_at: None,
            task_runner: Default::default(),
            task_list: Vec::new(),
            task_input: None,
            task_answers: Default::default(),
            test_run: None,
            test_results: Vec::new(),
            test_gen: 0,
            test_marks_for: None,
            test_marks_seen: None,
            debugger: Default::default(),
            debug_after: None,
            debug_ready: None,
            side_tab: 0,
            show_side: true,
            show_output: true,
            status: None,
            caret: None,
            tree_focus: false,
            sheet: None,
            sheet_error: None,
            disk_conflict: None,
            palette: Palette::default(),
            quit_confirmed: false,
            title: String::new(),
            presence: Default::default(),
            first_frame: true,
            shot: args.screenshot.map(|path| Shot {
                path,
                frames: 0,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }),
            settings: Settings::default(),
            keymap: Keymap::default(),
            config: settings::config_dir(),
            config_watcher: None,
            trusted: false,
            problems: Vec::new(),
            state: settings::state_dir(),
            session_writer: None,
            session_lock: None,
            session_shared: false,
            lock_problem_logged: false,
            session_sent: (0, Instant::now()),
            edit_focus: (None, false),
            recent: Vec::new(),
            side_w: 248.0,
            bottom_h: 180.0,
            confirm_replace: None,
            confirm_reject: None,
            confirm_delete: None,
            ask_trust: false,
            install_offer: None,
            install_watch: None,
            install_words: None,
            pip_watch: None,
            path_refresh: PathRefresh::default(),
            path_focus: (true, None),
            show_settings: false,
            settings_view: Default::default(),
            user_table: Default::default(),
            folder_table: Default::default(),
            user_problem: None,
            server_rows: Vec::new(),
            agent_rows: Vec::new(),
            trusted_folders: Vec::new(),
            zoom: 1.0,
            system_fonts: Default::default(),
            fonts_used: None,
        };
        if let Some(config) = &app.config {
            // The folder must exist to be watched; edits to its files apply live.
            app.config_watcher = std::fs::create_dir_all(config)
                .ok()
                .and_then(|()| Watcher::start(config, ctx.clone()).ok());
        }
        app.session_writer = app.state.clone().map(session::Writer::start);
        let handle = app.mcp.as_ref().map(|s| s.handle.clone());
        app.agent.set_mcp(handle);
        // Reads the settings too, once the extensions are known.
        app.load_extensions();
        // Without a folder argument, the folder open at the last quit comes back if it still
        // exists.
        let folder = args.folder.or_else(|| {
            let last = app.state.as_deref().and_then(session::last_folder)?;
            last.is_dir().then_some(last)
        });
        if let Some(dir) = folder {
            app.open_folder(dir, &ctx);
        } else if crate::help::first_start(app.config.as_deref(), app.state.as_deref()) {
            // The very first start: Getting started, once (user study item help-01).
            app.show_help(crate::help::Doc::GettingStarted);
        }
        app
    }

    // ------------------------------------------------------------------ settings

    /// Loads settings and the keymap from their files, and shows new problems in Output.
    fn reload_settings(&mut self) {
        let root = self.folder.as_ref().map(|f| f.root.clone());
        self.trusted = match (&self.config, &root) {
            (Some(c), Some(r)) => settings::is_trusted(c, r),
            _ => false,
        };
        // No git runs in a folder that isn't trusted, and checkpoints and worktree threads are
        // off; trusting (or no longer trusting) applies at once (ADR 0007, amended 2026-11-15).
        crate::git::set_allowed(self.trusted);
        self.agent.set_trusted(self.trusted);
        if let Some(f) = &mut self.folder {
            f.git.set_trusted(self.trusted);
        }
        let user = self
            .config
            .as_ref()
            .map(|c| c.join(settings::SETTINGS_FILE));
        let ws = root.as_deref().map(settings::workspace_file);
        let (s, mut problems) = settings::load(user.as_deref(), ws.as_deref(), self.trusted);
        // What every code view follows (ADR 0023). The zoom is given to egui in `ui`.
        theme::set_code_size(s.font_size);
        crate::editing::set_default_indent(s.indent.spaces());
        self.editors.options = crate::code_view::ViewOptions {
            line_numbers: s.line_numbers,
            highlight_line: s.highlight_line,
            auto_close: s.auto_close,
            wrap: s.wrap,
            minimap: s.minimap,
        };
        self.editors.tidy = (s.trim_trailing_whitespace, s.final_newline);
        self.intel.set_word_completion(s.word_completion);
        self.settings = s;
        // The files as written, for the Settings window.
        let (table, problem) = user
            .as_deref()
            .map(settings::read_table)
            .unwrap_or_default();
        self.user_table = table;
        self.user_problem = problem.map(|p| format!("Line {}: {}", p.line, p.message));
        self.folder_table = ws
            .as_deref()
            .map(|w| settings::read_table(w).0)
            .unwrap_or_default();
        self.trusted_folders = self
            .config
            .as_deref()
            .map(settings::trusted_folders)
            .unwrap_or_default();
        if let Some(c) = &self.config {
            let file = c.join(settings::KEYMAP_FILE);
            let text = match settings::read_optional(&file) {
                Ok(t) => t.unwrap_or_default(),
                Err(p) => {
                    problems.push(p);
                    String::new()
                }
            };
            let (keymap, p) = Keymap::from_toml(&text, &file);
            self.keymap = keymap;
            problems.extend(p);
        }
        // Only problems not already shown: a reload with the same mistakes adds no rows.
        let new: Vec<output::Line> = problems
            .iter()
            .filter(|p| !self.problems.contains(p))
            .map(|p| self.problem_line(p, root.as_deref()))
            .collect();
        if let Some(first) = new.iter().find(|l| l.level == Level::Error) {
            let file = first.text.split(':').next().unwrap_or_default().to_owned();
            self.set_status(
                format!("{file} has a problem. See Output › Atoma Code."),
                true,
            );
        }
        for line in new {
            self.log(line);
        }
        self.problems = problems;
        // The agents (ADR 0011 decision 8): a bad entry is skipped and reported once.
        let (agents, problems) = crate::agent::from_settings(self.settings.agents.as_ref());
        let line = |program: &str, args: &[String]| {
            std::iter::once(program)
                .chain(args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.agent_rows = agents
            .list
            .iter()
            .map(|a| (a.name.clone(), line(&a.program, &a.args), true))
            .collect();
        self.agent.set_agents(agents);
        let fresh: Vec<String> = problems
            .iter()
            .filter(|p| !self.agent_problems.contains(p))
            .cloned()
            .collect();
        for p in fresh {
            self.log_text(Level::Error, format!("Settings: {p}"));
        }
        self.agent_problems = problems;
        // The language servers and the formatter (ADR 0012): a changed server restarts when
        // next needed.
        let (mut lsp, mut problems) =
            crate::lsp::from_settings(self.settings.lsp.as_ref(), self.state.as_deref());
        // Then the servers extensions name (ADR 0020 decisions 3 and 4). A server from the
        // settings wins, by its name and for each file type it serves.
        self.allowed_programs = self
            .config
            .as_deref()
            .map(crate::ext::allowed)
            .unwrap_or_default();
        // A settings server in the place of one that runs the folder's code waits like it.
        let runners: Vec<(String, Vec<String>)> = self
            .extensions
            .iter()
            .flat_map(|e| &e.programs)
            .filter(|p| p.kind == crate::ext::ProgramKind::Server && p.runs_project_code)
            .map(|p| {
                let files = crate::ext::files_of(p, &self.extensions);
                (p.name.clone(), files.into_iter().map(|f| f.0).collect())
            })
            .collect();
        lsp.wait_like(&runners, self.trusted);
        // The Settings window's list: the settings' own servers, those turned off, then the
        // extensions'.
        let dotted = |endings: &mut dyn Iterator<Item = &String>| {
            endings
                .map(|x| format!(".{x}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let mut rows: Vec<crate::settings_ui::Server> = lsp
            .servers
            .iter()
            .map(|s| crate::settings_ui::Server {
                name: s.name.clone(),
                line: line(&s.command, &s.args),
                files: dotted(&mut s.extensions.iter()),
                on: true,
                found: true,
            })
            .collect();
        rows.extend(lsp.off.iter().map(|name| crate::settings_ui::Server {
            name: name.clone(),
            line: String::new(),
            files: String::new(),
            on: false,
            found: true,
        }));
        for (e, p) in self.startable(crate::ext::ProgramKind::Server) {
            let mut files = crate::ext::files_of(p, &self.extensions);
            // One that the settings turned off is listed with what it would run.
            if let Some(row) = rows
                .iter_mut()
                .find(|r| r.name == p.name && r.line.is_empty())
            {
                row.line = p.line();
                row.files = dotted(&mut files.iter().map(|f| &f.0));
            }
            files.retain(|(x, _)| !lsp.servers.iter().any(|s| s.extensions.contains(x)));
            let named = lsp.off.contains(&p.name) || lsp.servers.iter().any(|s| s.name == p.name);
            if files.is_empty() || named {
                continue;
            }
            rows.push(crate::settings_ui::Server {
                name: p.name.clone(),
                line: p.line(),
                files: dotted(&mut files.iter().map(|f| &f.0)),
                on: true,
                found: true,
            });
            // One that runs the folder's code waits for trust (ADR 0007, amended 2026-11-15).
            let spec = crate::lsp::ServerSpec::of_extension(e, p, files, self.trusted);
            lsp.servers.push(spec);
        }
        // The language registry's comment tokens (M12), by extension.
        let comments = lsp
            .servers
            .iter()
            .filter_map(|s| Some((s, s.comment.clone()?)))
            .flat_map(|(s, c)| s.extensions.iter().map(move |e| (e.clone(), c.clone())))
            .collect();
        self.editors.set_comments(comments);
        self.lsp.set_settings(lsp);
        let (format, more) = crate::format::from_settings(self.settings.format.as_ref());
        self.format = format;
        problems.extend(more);
        let (shell, more) = crate::terminal::from_settings(self.settings.terminal.as_ref());
        self.agent.set_shell(shell.clone());
        self.terminals.shell = shell;
        problems.extend(more);
        let fresh: Vec<String> = problems
            .iter()
            .filter(|p| !self.lsp_problems.contains(p))
            .cloned()
            .collect();
        for p in fresh {
            self.log_text(Level::Error, format!("Settings: {p}"));
        }
        self.lsp_problems = problems;
        self.server_rows = rows;
        if self.show_settings {
            self.find_programs();
        }
    }

    /// Looks on `PATH` for each language server and agent the Settings window lists. Only
    /// while the window is open: it is some two hundred file checks per program.
    fn find_programs(&mut self) {
        let found = |line: &str| {
            let program = line.split_whitespace().next().unwrap_or_default();
            program.is_empty() || crate::proc::find(program).is_some()
        };
        for s in &mut self.server_rows {
            s.found = found(&s.line);
        }
        for a in &mut self.agent_rows {
            a.2 = found(&a.1);
        }
    }

    /// Reads the installed extensions (ADR 0020) and gives their languages to the editors.
    /// A broken extension or grammar is skipped and reported in Output.
    fn load_extensions(&mut self) {
        let dir = self.state.as_deref().map(crate::ext::dir);
        let (mut found, mut problems) = dir.as_deref().map(crate::ext::scan).unwrap_or_default();
        // The built-in ones last: an installed extension for the same language wins.
        found.extend(crate::ext::builtin());
        // The colour theme the user chose (ADR 0020 decision 8), while its extension is
        // installed and its file loads. Otherwise AtomaCode's own colours.
        let choice = self.config.as_deref().and_then(crate::ext::chosen_theme);
        let named = choice
            .as_ref()
            .and_then(|c| crate::ext::find_theme(&found, c));
        let colour = named.and_then(|t| match crate::grammar::load_theme(t) {
            Ok(c) => Some(c),
            Err(e) => {
                problems.push(format!("Colour theme {}: {e}", t.label));
                None
            }
        });
        theme::set_code_colours(colour.as_ref().map_or(&[], |c| &c.code));
        self.colour_theme = choice.filter(|_| colour.is_some());
        let (grammars, more) = crate::grammar::Grammars::new(&found, colour.as_ref());
        problems.extend(more);
        for p in problems {
            self.log_text(Level::Warn, p);
        }
        self.editors.set_grammars(Some(Arc::new(grammars)));
        let (snippets, more) = crate::ext::snippets(&found);
        self.intel.set_snippets(snippets);
        for p in more {
            self.log_text(Level::Warn, p);
        }
        self.extensions = found;
        // The language servers and formatters depend on the extensions too.
        self.reload_settings();
    }

    /// The programs of `kind` that AtomaCode may start (ADR 0020 decision 3): every one of
    /// a built-in extension, and those of an installed one that the user allowed.
    fn startable(
        &self,
        kind: crate::ext::ProgramKind,
    ) -> impl Iterator<Item = (&crate::ext::Extension, &crate::ext::Program)> {
        self.extensions
            .iter()
            .flat_map(|e| e.programs.iter().map(move |p| (e, p)))
            .filter(move |(e, p)| {
                p.kind == kind
                    && (e.builtin || self.allowed_programs.contains(&crate::ext::allow_key(e, p)))
            })
    }

    /// What formats `path`: StyLua for Luau, else a formatter an extension names for its
    /// file type. Its name for messages, its program and its arguments.
    fn formatter_for(&self, path: &Path) -> Option<(String, String, Vec<String>)> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        if ext == "luau" || ext == "lua" {
            let args = crate::format::STYLUA_ARGS.map(str::to_owned);
            return Some(("StyLua".into(), self.format.stylua.clone(), args.into()));
        }
        self.startable(crate::ext::ProgramKind::Formatter)
            .find(|(_, p)| {
                crate::ext::files_of(p, &self.extensions)
                    .iter()
                    .any(|f| f.0 == ext)
            })
            .map(|(_, p)| (p.command.clone(), p.command.clone(), p.args.clone()))
    }

    /// Puts a colour theme to use in the code view, or AtomaCode's own colours for `None`.
    /// The code is recoloured at once, and the rest of the window follows a theme of the
    /// other kind on the next frame (`apply_print`).
    fn use_theme(&mut self, choice: Option<crate::ext::ThemeChoice>) {
        let Some(config) = self.config.clone() else {
            return;
        };
        if let Err(e) = crate::ext::set_chosen_theme(&config, choice.as_ref()) {
            self.set_status(format!("Couldn't save the choice: {e}"), true);
            return;
        }
        self.load_extensions();
        let dark = choice
            .as_ref()
            .and_then(|c| crate::ext::find_theme(&self.extensions, c))
            .map(|t| t.dark);
        let _ = dark;
        let (text, error) = match (&self.colour_theme, choice) {
            (Some(t), _) => (format!("Using {}.", t.label), false),
            (None, Some(c)) => {
                let text = format!("{} couldn't be loaded. See Output › Atoma Code.", c.label);
                (text, true)
            }
            (None, None) => ("Using Atoma Code's own colours.".to_owned(), false),
        };
        self.set_status(text, error);
    }

    /// Allows the programs of the extension `id`, or takes that back, and applies it.
    fn allow_programs(&mut self, id: &str, on: bool) {
        let (Some(config), Some(e)) = (
            self.config.clone(),
            self.extensions.iter().find(|e| e.id == id),
        ) else {
            return;
        };
        match crate::ext::set_allowed(&config, e, on) {
            Ok(()) => self.reload_settings(),
            Err(e) => self.set_status(format!("Couldn't save the choice: {e}"), true),
        }
    }

    /// What follows `Installed {id} {version}.` in the status bar: what the user should
    /// know about the extension that just arrived.
    fn install_note(&self, id: &str) -> &'static str {
        let found = self
            .extensions
            .iter()
            .find(|e| !e.builtin && e.id.eq_ignore_ascii_case(id));
        match found {
            Some(e) if !crate::ext::allow_keys(e).is_empty() => {
                " It names programs to start: allow them in the Extensions view."
            }
            Some(e) if e.has_code => " Atoma Code uses its data; its code doesn't run.",
            _ => "",
        }
    }

    /// Removes an installed extension's folder and reads the extensions again.
    fn uninstall_extension(&mut self, folder: &Path) {
        let Some(dir) = self.state.as_deref().map(crate::ext::dir) else {
            return;
        };
        let name = file_name(folder);
        match crate::vsix::uninstall(&dir, folder) {
            Ok(()) => {
                self.load_extensions();
                self.set_status(format!("Uninstalled {name}."), false);
            }
            Err(e) => self.set_status(format!("Couldn't uninstall {name}: {e}"), true),
        }
    }

    /// `Install extension from VSIX…` (ADR 0020 decision 5): unpacks the chosen file on a
    /// thread, then reads the extensions again, so open files take its grammar at once.
    fn install_vsix(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.state.as_deref().map(crate::ext::dir) else {
            self.set_status("There is no state folder on this system.", true);
            return;
        };
        if self.installing.is_some() {
            return;
        }
        let Some(file) = rfd::FileDialog::new()
            .set_title("Install extension from VSIX")
            .add_filter("VS Code extension", &["vsix"])
            .pick_file()
        else {
            return;
        };
        let name = file_name(&file);
        self.set_status(format!("Installing {name}…"), false);
        let (tx, rx) = std::sync::mpsc::channel();
        self.installing = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send((name, crate::vsix::install(&file, &dir)));
            ctx.request_repaint();
        });
    }

    /// A row on a program's own Output channel, made on its first line.
    fn program_log(&mut self, name: &str, level: Level, text: String) {
        let i = match self.program_logs.iter().position(|o| o.name == name) {
            Some(i) => i,
            None => {
                self.program_logs.push(Output::channel(name, false));
                self.program_logs.len() - 1
            }
        };
        self.program_logs[i].push(output::Line {
            level,
            at: output::local_hms(),
            text,
            span: None,
            target: None,
        });
    }

    fn lsp_events(&mut self, events: Vec<LspEvent>) {
        for e in events {
            match e {
                LspEvent::Log {
                    server,
                    level,
                    text,
                } => self.program_log(&server, level, text),
                LspEvent::Status(text, error) => self.set_status(text, error),
                // A server that was there in name only started after an install: as if a
                // look had found it, so the install watch stops and its sheet closes.
                LspEvent::Arrived(label) => {
                    let offer = self
                        .install_offer
                        .as_deref()
                        .map(|n| self.install_offer_of(n));
                    let next = after_look(offer.as_ref(), &[label], false, None, &|_| true);
                    self.install_watch = None;
                    self.pip_watch = None;
                    self.install_words = None;
                    if next.close_sheet {
                        self.install_offer = None;
                    }
                    if let Some(status) = next.status {
                        self.set_status(status, false);
                    }
                }
            }
        }
    }

    /// The language servers: their messages in, the open buffers' changes out, and the
    /// active buffer's squiggles (§4.28).
    fn tick_lsp(&mut self, ctx: &egui::Context) {
        let mut ev = Vec::new();
        self.lsp.poll(&mut ev);
        if let Some(wait) = self.lsp.sync(&self.editors, &mut ev) {
            ctx.request_repaint_after(wait);
        }
        self.lsp_events(ev);
        if let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        {
            let doc = &b.text;
            let mut squiggles: Vec<(std::ops::Range<usize>, Color32)> = self
                .lsp
                .diagnostics_for(&b.path)
                .map(|d| {
                    let at = |p: lsp_types::Position| {
                        doc.char_at_utf16(p.line as usize, p.character as usize)
                    };
                    let colour = match d.severity {
                        Some(lsp_types::DiagnosticSeverity::WARNING) => theme::WARN(),
                        Some(lsp_types::DiagnosticSeverity::INFORMATION)
                        | Some(lsp_types::DiagnosticSeverity::HINT) => theme::TEXT_MUTED(),
                        _ => theme::ERROR(),
                    };
                    (at(d.range.start)..at(d.range.end), colour)
                })
                .collect();
            squiggles.sort_by_key(|(r, _)| r.start);
            b.view.decorations.squiggles = squiggles;
        }
        self.tabs.errors = crate::problems::counts(&self.lsp).0;
        // A finished definitions download: new settings restart luau-lsp with them.
        if let Some(rx) = &self.definitions
            && let Ok(result) = rx.try_recv()
        {
            self.definitions = None;
            match result {
                Ok(()) => {
                    self.reload_settings();
                    self.set_status("Downloaded Roblox type definitions. Luau restarted.", false);
                }
                Err(e) => {
                    self.definitions_error = Some(e.clone());
                    self.set_status(e, true);
                }
            }
        }
        // Open VSX's answers (ADR 0020): search results go to the view; a finished install
        // reads the extensions again.
        for reply in self.registry.poll() {
            // A page's details go to the page, if it is still the one shown.
            let reply = match reply {
                crate::openvsx::Reply::Page(id, details) => {
                    if let Some(page) = &mut self.ext_page {
                        page.details(&id, details);
                    }
                    continue;
                }
                other => other,
            };
            let installed = match &reply {
                crate::openvsx::Reply::Installed(id, Ok(_)) => Some(id.clone()),
                _ => None,
            };
            if let Some((mut text, error)) = self.ext_view.reply(reply) {
                if let Some(id) = installed {
                    self.load_extensions();
                    text.push_str(self.install_note(&id));
                }
                if error {
                    self.log_text(Level::Error, text.clone());
                }
                self.set_status(text, error);
            }
        }
        if let Some(rx) = &self.installing
            && let Ok((file, result)) = rx.try_recv()
        {
            self.installing = None;
            match result {
                Ok(done) => {
                    self.load_extensions();
                    let note = self.install_note(&done.id);
                    self.set_status(
                        format!("Installed {} {}.{note}", done.id, done.version),
                        false,
                    );
                }
                Err(e) => {
                    let text = format!("Couldn't install {file}: {e}");
                    self.log_text(Level::Error, text.clone());
                    self.set_status(text, true);
                }
            }
        }
    }

    fn intel_events(&mut self, events: impl IntoIterator<Item = IntelEvent>) {
        for e in events {
            match e {
                IntelEvent::Jump(path, line, col) => self.jump(&path, line, col),
                IntelEvent::Status(text, error) => self.set_status(text, error),
                IntelEvent::References(summary, files) => {
                    if let Some(f) = self.folder.as_mut() {
                        f.search.show_references(summary, files);
                        self.show_side = true;
                        self.side_tab = SEARCH_VIEW;
                    }
                }
                IntelEvent::Edit {
                    confirm,
                    done,
                    files,
                    then,
                } => {
                    // One open file applies at once; anything else asks first (§4.28).
                    let edit = PendingEdit {
                        confirm,
                        done,
                        files,
                        then,
                    };
                    if edit.files.len() == 1 && self.editors.is_open(&edit.files[0].path) {
                        self.apply_edit(edit);
                    } else {
                        self.confirm_edit = Some(edit);
                    }
                }
            }
        }
    }

    /// Each frame after the answers are in: a Ctrl+S that waits for the language server's
    /// formatting saves once it is due ([`FormatSave::due`]).
    fn tick_format_save(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.format_save else {
            return;
        };
        let now = Instant::now();
        if w.due(&self.intel, &self.editors, now) {
            self.finish_format_save();
        } else {
            ctx.request_repaint_after(w.until - now);
        }
    }

    /// Saves the file a format on save waits for, now ([`FormatSave::save`]).
    fn finish_format_save(&mut self) {
        let Some(w) = self.format_save.take() else {
            return;
        };
        let saved = w.save(&mut self.intel, &mut self.lsp, &mut self.editors);
        self.report_save(saved);
    }

    /// Ctrl+S's save result: the status, or the conflict sheet.
    fn report_save(&mut self, saved: Saved) {
        match saved {
            Some(Ok(s)) => self.post(s),
            Some(Err(c)) => self.ask_conflict(vec![c], Then::Save),
            None => {}
        }
    }

    /// A rename's or code action's edits (§4.28), confirmed or not needing it.
    fn apply_edit(&mut self, edit: PendingEdit) {
        let errors = crate::intel::apply_edits(&mut self.editors, &edit.files);
        if let Some(e) = errors.first() {
            self.set_status(format!("Couldn't change {e}"), true);
        } else if !edit.done.is_empty() {
            self.set_status(edit.done, false);
        }
        if let Some(c) = edit.then {
            self.intel.execute(&mut self.lsp, &self.editors, c);
        }
    }

    /// The rename and code-action confirmation, in Replace all's sheet (§4.28).
    fn confirm_edit_ui(&mut self, ctx: &egui::Context) {
        let Some(edit) = &self.confirm_edit else {
            return;
        };
        let body = "Files that aren't open are saved directly and can't be undone.";
        let confirm = if edit.done.starts_with("Renamed") {
            "Rename"
        } else {
            "Apply"
        };
        if let Some(yes) = confirm_sheet(
            ctx,
            "edit-sheet",
            "Change files",
            &edit.confirm,
            body,
            confirm,
        ) && let Some(edit) = self.confirm_edit.take()
            && yes
        {
            self.apply_edit(edit);
        }
    }

    /// Each frame: the folder's git results, a status refresh when the window comes back, and
    /// the active buffer's gutter, computed off the UI thread 300 ms after it last changed
    /// (ADR 0014 decision 4).
    fn tick_git(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let Some(folder) = self.folder.as_mut() else {
            return;
        };
        if focused && !std::mem::replace(&mut self.was_focused, focused) {
            folder.git.touch();
        }
        self.was_focused = focused;
        let events = folder.git.poll();
        if let Some(d) = folder.git.due_in() {
            ctx.request_repaint_after(d);
        }
        for e in events {
            match e {
                crate::git::GitEvent::Status(text, error) => {
                    if text == "Committed"
                        && let Some(f) = self.folder.as_mut()
                    {
                        f.scm.committed();
                    }
                    let asked = self
                        .agent_git_at
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(120));
                    if asked && self.show_agent {
                        self.agent.notify(&text, error);
                    }
                    self.set_status(text, error);
                }
                crate::git::GitEvent::Log(text) => {
                    for line in text.lines() {
                        self.program_log("Git", Level::Info, line.to_owned());
                    }
                }
                crate::git::GitEvent::AuthFailed(cmd) => self.git_auth = Some(cmd),
                crate::git::GitEvent::Diverged(d) => {
                    self.set_status(
                        format!("{} and {} have diverged", d.branch, d.upstream),
                        false,
                    );
                    self.confirm_git = Some(GitAsk::Diverged(d));
                }
                crate::git::GitEvent::Head(path, text) => {
                    let Some(b) = self.editors.active.and_then(|i| self.editors.bufs.get(i)) else {
                        continue;
                    };
                    let rows = crate::diff::unified(
                        &text.unwrap_or_default().replace("\r\n", "\n"),
                        &b.text.text().replace("\r\n", "\n"),
                        3,
                    );
                    self.diff_view = Some((format!("{path} against HEAD"), rows));
                }
            }
        }
        // The gutter.
        let Some(folder) = self.folder.as_mut() else {
            return;
        };
        let git = &mut folder.git;
        let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        else {
            // A file reopened later is a new buffer at revision 0: its key could match.
            self.gutter_for = None;
            return;
        };
        if !git.ready() {
            b.view.decorations.git.clear();
            return;
        }
        if let Some((key, rx)) = &self.gutter_job
            && let Ok(marks) = rx.try_recv()
        {
            if key.0 == b.path && key.1 == b.text.revision() {
                b.view.decorations.git = marks;
            }
            self.gutter_for = Some(key.clone());
            self.gutter_job = None;
        }
        let key = (b.path.clone(), b.text.revision(), git.generation);
        if self.gutter_for.as_ref() == Some(&key) || self.gutter_job.is_some() {
            return;
        }
        let now = std::time::Instant::now();
        match &self.gutter_seen {
            Some((k, at)) if *k == key => {
                let wait = std::time::Duration::from_millis(300).saturating_sub(now - *at);
                if !wait.is_zero() {
                    ctx.request_repaint_after(wait);
                    return;
                }
            }
            _ => {
                self.gutter_seen = Some((key, now));
                ctx.request_repaint_after(std::time::Duration::from_millis(300));
                return;
            }
        }
        match git.index_text(&b.path) {
            Some(Some(index)) => {
                let (index, text) = (index.to_owned(), b.text.text());
                let (tx, rx) = std::sync::mpsc::channel();
                let repaint = ctx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(crate::git::gutter(&index, &text));
                    repaint.request_repaint();
                });
                self.gutter_job = Some((key, rx));
            }
            // Untracked or new in the index: no marks.
            Some(None) => {
                b.view.decorations.git.clear();
                self.gutter_for = Some(key);
            }
            None => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
        }
    }

    /// The hunk at the active buffer's caret against git's index: (repository path, index
    /// text, buffer text, hunk). Errors are status messages.
    fn hunk_at_caret(&mut self) -> Result<(String, String, String, crate::diff::Hunk), String> {
        let f = self.folder.as_mut().ok_or("Open a folder first.")?;
        let b = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get(i))
            .ok_or("Open a file first.")?;
        if !f.git.ready() {
            return Err("Git isn't available for this folder.".into());
        }
        let rel = f
            .git
            .rel(&b.path)
            .ok_or("This file is outside the folder.")?;
        if f.git
            .change_at(&b.path)
            .is_some_and(crate::git::Change::conflicted)
        {
            return Err(format!(
                "{} is in conflict: resolve it, then mark it resolved with + in Source control.",
                file_name(&b.path)
            ));
        }
        let index = match f.git.index_text(&b.path) {
            Some(Some(t)) => t.to_owned(),
            Some(None) => {
                return Err("This file isn't in git's index yet: stage the whole file.".into());
            }
            None => return Err("Git is still reading this file; try again.".into()),
        };
        let text = b.text.text();
        let line = b
            .text
            .rope()
            .char_to_line(b.text.selections().primary().head);
        let h = crate::git::hunk_at(&index, &text, line).ok_or("No change at the caret.")?;
        Ok((rel, index, text, h))
    }

    /// Accept current, incoming or both changes, and Next or Previous conflict (§4.31), in
    /// the active file, which git must list as conflicted. An accept is one undo step. The
    /// status message, or why not.
    fn conflict_command(&mut self, command: Command) -> Result<String, String> {
        use crate::git::Take;
        let f = self.folder.as_ref().ok_or("Open a folder first.")?;
        let b = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
            .ok_or("Open a file first.")?;
        if !f.git.ready() {
            return Err("Git isn't available for this folder.".into());
        }
        if !f
            .git
            .change_at(&b.path)
            .is_some_and(crate::git::Change::conflicted)
        {
            return Err("Git lists no conflict in this file.".into());
        }
        let text = b.text.text();
        let blocks = crate::git::conflict_blocks(&text);
        let line = b
            .text
            .rope()
            .char_to_line(b.text.selections().primary().head);
        let take = match command {
            Command::AcceptCurrent => Take::Current,
            Command::AcceptIncoming => Take::Incoming,
            Command::AcceptBoth => Take::Both,
            _ => {
                // Next or previous, round the file.
                let next = command == Command::NextConflict;
                let target = if next {
                    let first = (!blocks.is_empty()).then_some(0);
                    blocks.iter().position(|c| c.start > line).or(first)
                } else {
                    let last = blocks.len().checked_sub(1);
                    blocks.iter().rposition(|c| c.start < line).or(last)
                }
                .ok_or("No complete conflict block in this file.")?;
                b.view.jump(&mut b.text, blocks[target].start + 1, 1);
                return Ok(format!("Conflict {} of {}", target + 1, blocks.len()));
            }
        };
        let c = blocks
            .iter()
            .find(|c| (c.start..=c.end).contains(&line))
            .ok_or("No complete conflict block at the caret.")?;
        let (range, kept) = crate::git::accept(&text, c, take);
        let len = b.text.rope().len_chars();
        if let Some(cs) = crate::buffer::ChangeSet::replace(len, [(range, kept)]) {
            b.text.edit(cs, crate::buffer::EditKind::Other, 0.0);
            b.dirty = true;
        }
        // The sides by the names git wrote on the markers.
        let name = |n: &str, or: &str| if n.is_empty() { or } else { n }.to_owned();
        let (cur, inc) = (
            name(&c.current, "the current side"),
            name(&c.incoming, "the incoming side"),
        );
        let did = match take {
            Take::Current => format!("Accepted the change from {cur}"),
            Take::Incoming => format!("Accepted the change from {inc}"),
            Take::Both => format!("Accepted both changes, {cur} first"),
        };
        Ok(match blocks.len() - 1 {
            0 => format!("{did}. No conflict left: save, then mark the file resolved."),
            1 => format!("{did}. 1 conflict left."),
            n => format!("{did}. {n} conflicts left."),
        })
    }

    /// The active file's conflict bands (§4.31), found again when its text or git's status
    /// changes, and only in a file git lists as conflicted.
    fn update_conflict_bands(&mut self) {
        let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        else {
            // A file reopened later is a new buffer at revision 0: its key could match.
            self.bands_for = None;
            return;
        };
        let git = self.folder.as_ref().map(|f| &f.git);
        let generation = git.map_or(0, |g| g.generation);
        if let Some((p, r, g)) = &self.bands_for
            && *p == b.path
            && *r == b.text.revision()
            && *g == generation
        {
            return;
        }
        let conflicted = git.is_some_and(|g| {
            g.ready()
                && g.change_at(&b.path)
                    .is_some_and(crate::git::Change::conflicted)
        });
        b.view.decorations.bands = if conflicted {
            crate::git::conflict_bands(&crate::git::conflict_blocks(&b.text.text()))
        } else {
            Vec::new()
        };
        self.bands_for = Some((b.path.clone(), b.text.revision(), generation));
    }

    /// A Conflicts row's `+` (§4.31): marks the file resolved, but asks first when it still
    /// has conflict markers (in its open tab, else on disk) or when one side deleted it.
    fn resolve_conflict(&mut self, path: String) {
        let Some(f) = self.folder.as_mut() else {
            return;
        };
        let Some(c) = f.git.status.changes.iter().find(|c| c.path == path) else {
            return;
        };
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        match (c.x, c.y) {
            ('D', 'U') | ('U', 'D') => {
                self.confirm_git = Some(GitAsk::KeepOrDelete { path, name });
                return;
            }
            // Both deleted it: nothing to keep.
            ('D', 'D') => return f.git.resolve(path, true),
            _ => {}
        }
        let git = &f.git;
        let open = self
            .editors
            .bufs
            .iter()
            .find(|b| git.rel(&b.path).as_deref() == Some(path.as_str()));
        let text = match open {
            // `git add` takes the disk's text, not the tab's.
            Some(b) if b.dirty => {
                let why =
                    format!("Save {name} first: git marks the file resolved as it is on disk.");
                return self.set_status(why, true);
            }
            Some(b) => Some(b.text.text()),
            None => {
                let disk = git.root.as_ref().map(|r| r.join(&path));
                // A huge file (most often binary) isn't read just to count markers.
                disk.filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= 64 << 20))
                    .and_then(|p| std::fs::read(p).ok())
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            }
        };
        let blocks = text.map_or(0, |t| crate::git::marker_count(&t));
        if blocks > 0 {
            self.confirm_git = Some(GitAsk::Resolve { path, name, blocks });
        } else if let Some(f) = self.folder.as_mut() {
            f.git.resolve(path, false);
        }
    }

    /// The Source control questions (§4.31): Abort, Skip, Mark resolved with markers left,
    /// Keep or Delete a file one side deleted, Merge or Rebase a diverged pull, and long
    /// paths.
    fn confirm_git_ui(&mut self, ctx: &egui::Context) {
        use crate::git::Step;
        let Some(ask) = self.confirm_git.clone() else {
            return;
        };
        // (repository path, delete) to resolve, or a step to take.
        let mut resolve = None;
        let mut step = None;
        let mut pull = None;
        let mut long_paths = false;
        match &ask {
            GitAsk::Step(op, s) => {
                let (title, body, yes) = if *s == Step::Skip {
                    (
                        "Skip this commit?".to_owned(),
                        "The rebase goes on without it: its changes, and your fixes to its \
                         conflicts, are dropped.",
                        "Skip",
                    )
                } else {
                    (
                        format!("Abort the {}?", op.command()),
                        "The branch and the files go back to how they were before it \
                         started. Your conflict fixes are lost.",
                        "Abort",
                    )
                };
                // Neither can be taken back, so Enter doesn't answer.
                match sheet(
                    ctx,
                    "git-sheet",
                    "Git",
                    &title,
                    body,
                    (yes, "Cancel"),
                    false,
                ) {
                    Some(true) => step = Some((*op, *s)),
                    Some(false) => {}
                    None => return,
                }
            }
            GitAsk::Resolve { path, name, blocks } => {
                let title = match blocks {
                    1 => format!("{name} still has a conflict block. Mark it resolved anyway?"),
                    n => format!("{name} still has {n} conflict blocks. Mark it resolved anyway?"),
                };
                let body = "Git takes the file as it is, markers and all.";
                match confirm_sheet(ctx, "git-sheet", "Git", &title, body, "Mark resolved") {
                    Some(true) => resolve = Some((path.clone(), false)),
                    Some(false) => {}
                    None => return,
                }
            }
            GitAsk::KeepOrDelete { path, name } => {
                let title = format!("{name} was deleted on one side and changed on the other.");
                let body = "Keep file keeps it as it is on disk. Delete file deletes it.";
                let buttons = [
                    ("Keep file", PillKind::Primary),
                    ("Delete file", PillKind::Ghost),
                    ("Cancel", PillKind::Ghost),
                ];
                match choice_sheet(ctx, "git-sheet", "Git", (&title, body), &buttons, |_| {}) {
                    Some(0) => resolve = Some((path.clone(), false)),
                    Some(1) => resolve = Some((path.clone(), true)),
                    Some(_) => {}
                    None => return,
                }
            }
            GitAsk::Diverged(d) => {
                let (title, body) = diverged_words(d);
                let buttons = [
                    ("Merge", PillKind::Primary),
                    ("Rebase", PillKind::Ghost),
                    ("Cancel", PillKind::Ghost),
                ];
                match choice_sheet(ctx, "git-sheet", "Git", (&title, &body), &buttons, |_| {}) {
                    Some(0) => pull = Some(crate::git::Remote::PullMerge),
                    Some(1) => pull = Some(crate::git::Remote::PullRebase),
                    Some(_) => {}
                    None => return,
                }
            }
            GitAsk::LongPaths => {
                let body = "Sets core.longpaths in this repository's own settings, so git \
                            reads paths longer than 260 characters. Other tools may still \
                            fail on those files.";
                match confirm_sheet(
                    ctx,
                    "git-sheet",
                    "Git",
                    "Turn on long paths for this repository?",
                    body,
                    "Turn on",
                ) {
                    Some(yes) => long_paths = yes,
                    None => return,
                }
            }
        }
        self.confirm_git = None;
        let Some(f) = self.folder.as_mut() else {
            return;
        };
        if let Some(kind) = pull {
            f.git.remote(kind);
            self.set_status("Talking to the remote…", false);
            return;
        }
        if long_paths {
            f.git.long_paths();
        }
        if let Some((op, s)) = step {
            f.git.step(op, s);
        }
        if let Some((path, delete)) = resolve {
            f.git.resolve(path, delete);
        }
    }

    /// A git remote command that wanted credentials (ADR 0014 decision 8): offer to run it
    /// in a terminal, where it can ask.
    fn git_auth_ui(&mut self, ctx: &egui::Context) {
        let Some(cmd) = self.git_auth.clone() else {
            return;
        };
        let title = format!("{cmd} needs your credentials");
        let body = "Atoma Code runs git with no prompts. In a terminal, git can ask for them.";
        if let Some(yes) = confirm_sheet(ctx, "git-auth", "Git", &title, body, "Run in terminal") {
            self.git_auth = None;
            if yes {
                self.show_output = true;
                self.tabs.selected = output::TAB_TERMINAL;
                let cwd = self.terminal_dir();
                match self.terminals.run_line(cwd.as_deref(), &cmd) {
                    Ok(()) => self.terminals.focus(),
                    Err(e) => self.set_status(e, true),
                }
            }
        }
    }

    /// `Diff against HEAD` (§4.31): the active file's unified diff in a window.
    fn diff_view_ui(&mut self, ctx: &egui::Context) {
        let Some((title, rows)) = &self.diff_view else {
            return;
        };
        let mut open = true;
        egui::Window::new(title.as_str())
            .id(Id::unique("diff-head"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([760.0, 480.0])
            .show(ctx, |ui| diff_rows(ui, rows, "No changes against HEAD."));
        if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.diff_view = None;
        }
    }

    /// `Format document` (ADR 0012 decision 10, ADR 0020 decision 3): the formatter's output
    /// goes into the active buffer as one undo step. A failure leaves the buffer as it was
    /// and says why.
    fn format_active(&mut self) {
        let Some(b) = self.editors.active.and_then(|i| self.editors.bufs.get(i)) else {
            return;
        };
        let name = b
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let Some((tool, program, args)) = self.formatter_for(&b.path) else {
            // No formatter is named for it: its language server's own (ADR 0021 decision 3).
            if !self.intel.format(&mut self.lsp, &self.editors) {
                self.set_status(format!("There is no formatter for {name}."), true);
            }
            return;
        };
        match crate::format::run(&program, &args, &b.path, &b.text.text()) {
            Ok(text) => {
                if let Some(i) = self.editors.active {
                    self.editors.replace_text(i, &text);
                }
            }
            Err(crate::format::Error::Missing) => self.set_status(
                format!("{tool} isn't installed. Install it, then try again."),
                true,
            ),
            Err(crate::format::Error::Failed(m)) => {
                self.set_status(format!("{tool} couldn't format {name}: {m}"), true)
            }
        }
    }

    /// `Download Roblox type definitions` (ADR 0012 decision 9): the system's curl fetches
    /// both files into `definitions/` in the state folder, on a background thread.
    fn download_definitions(&mut self, ctx: &egui::Context) {
        let Some(state) = self.state.clone() else {
            self.set_status("There is no state folder on this system.", true);
            return;
        };
        if self.definitions.is_some() {
            return;
        }
        // The palette command undoes `Not a Roblox project`: the chip shows the download's
        // progress and, if it fails, its Retry.
        self.not_roblox = false;
        let (tx, rx) = std::sync::mpsc::channel();
        self.definitions = Some(rx);
        self.definitions_error = None;
        self.set_status("Downloading Roblox type definitions…", false);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::lsp::download_definitions(&state));
            ctx.request_repaint();
        });
    }

    /// The Output channel on screen (F8 and Ctrl+Shift+U act on it).
    fn shown_channel(&mut self) -> &mut Output {
        match self.channel {
            1 => &mut self.output,
            n if n >= 2 && n - 2 < self.program_logs.len() => &mut self.program_logs[n - 2],
            _ => &mut self.app_log,
        }
    }

    /// Handles what the agent panel asked for.
    fn panel_events(&mut self, events: Vec<PanelEvent>) {
        for e in events {
            match e {
                PanelEvent::AgentLog { agent, level, text } => {
                    self.program_log(&agent, level, text)
                }
                PanelEvent::Log(level, text) => self.log_text(level, text),
                PanelEvent::Jump(path, line) => {
                    self.jump(&path, line, 1);
                    self.main_front = true;
                }
                PanelEvent::FocusEditor => self.editors.focus_code(),
                PanelEvent::ConfirmReject {
                    item,
                    file,
                    name,
                    created,
                    attributed,
                    also,
                } => {
                    let with_also = file == crate::agent_ui::EVERY_FILE;
                    self.confirm_reject =
                        Some((item, file, name, created, attributed, also, with_also));
                }
                PanelEvent::ConfirmDelete { path, title } => {
                    self.confirm_thread = Some((path, title));
                }
                PanelEvent::ConfirmRevert { item, turns, files } => {
                    self.confirm_revert = Some((item, turns, files));
                }
                PanelEvent::Attention(text) => self.want_attention = Some(text),
                PanelEvent::OpenFolder { folder, thread } => {
                    self.open_thread_in = Some((folder, thread));
                }
                PanelEvent::Git(ask) => self.agent_git(ask),
                PanelEvent::ConfirmRemoveWorktree {
                    thread,
                    unapplied,
                    applied_before,
                } => self.confirm_worktree = Some((thread, unapplied, applied_before)),
                PanelEvent::Save(path) => self.agent_save = Some(path),
                PanelEvent::RejectHunk { item, file, hunk } => {
                    let ev = self.agent.reject_hunk(item, file, hunk, &mut self.editors);
                    self.panel_events(ev);
                }
                PanelEvent::Status(text, error) => {
                    if self.show_agent {
                        self.agent.notify(&text, error);
                    }
                    self.set_status(text, error);
                }
                PanelEvent::AskTrust => {
                    self.ask_trust = true;
                    self.main_front = true;
                }
                PanelEvent::RunInTerminal(line) => {
                    self.show_output = true;
                    self.tabs.selected = output::TAB_TERMINAL;
                    let cwd = self.terminal_dir();
                    match self.terminals.run_line(cwd.as_deref(), &line) {
                        Ok(()) => self.terminals.focus(),
                        Err(e) => self.set_status(e, true),
                    }
                }
            }
        }
    }

    /// Adds a row to the AtomaCode Output channel and the log file.
    fn log(&mut self, line: output::Line) {
        if let Some(state) = &self.state
            && let Err(e) = output::append_log(state, line.level, &line.text)
        {
            eprintln!("atomacode: couldn't write the log: {e}");
        }
        self.app_log.push(line);
    }

    /// Logs a plain message (no location) to the AtomaCode channel.
    fn log_text(&mut self, level: Level, text: String) {
        self.log(output::Line {
            level,
            at: output::local_hms(),
            text,
            span: None,
            target: None,
        });
    }

    /// A settings problem as an Output row that jumps to the file and line. Paths are
    /// shown relative to the open folder or the config folder.
    fn problem_line(&self, p: &Problem, root: Option<&Path>) -> output::Line {
        let shown = [root, self.config.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|base| p.file.strip_prefix(base).ok())
            .unwrap_or(&p.file);
        let location = format!("{}:{}", shown.display(), p.line);
        output::Line {
            level: if p.error { Level::Error } else { Level::Warn },
            at: output::local_hms(),
            span: Some(0..location.len()),
            text: format!("{location}: {}", p.message),
            target: Some(Target::File(p.file.clone(), p.line)),
        }
    }

    /// Opens a settings file, creating it from `template` first if it is missing.
    fn open_config_file(&mut self, path: Option<PathBuf>, template: &str) {
        let Some(path) = path else {
            self.set_status("There is no settings folder on this system.", true);
            return;
        };
        match settings::ensure_file(&path, template) {
            Ok(()) => self.open_file(&path),
            Err(e) => self.set_status(format!("Couldn't create {}: {e}", path.display()), true),
        }
    }

    // ------------------------------------------------------------------ session

    /// Whether quitting keeps unsaved text for next time: hot exit is on, and no other window
    /// owns the folder's session.
    fn hot_exit(&self) -> bool {
        session::hot_exit(self.settings.hot_exit, self.session_shared)
            && self.folder.is_some()
            && self.state.is_some()
    }

    /// The session for the open folder as it is now. Unsaved text is kept only with hot exit.
    /// None while another window owns the folder's session: this one writes none.
    fn session(&self) -> Option<Session> {
        let folder = self.folder.as_ref().filter(|_| !self.session_shared)?;
        let mut tabs = self.editors.snapshot();
        if !self.settings.hot_exit {
            for t in &mut tabs {
                t.unsaved = None;
            }
        }
        let (back, forward) = self.editors.nav_places();
        Some(Session {
            back,
            forward,
            folder: folder.root.clone(),
            tabs,
            active: self.editors.active,
            side_tab: self.side_tab,
            show_side: self.show_side,
            show_output: self.show_output,
            recent: self.recent.clone(),
            side_width: Some(self.side_w),
            bottom_height: Some(self.bottom_h),
            show_agent: self.show_agent,
            agent_width: Some(self.agent_size[0]),
            agent_height: Some(self.agent_size[1]),
            agent_thread: self.agent.thread_file(),
            not_roblox: self.not_roblox,
        })
    }

    fn session_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.editors.fingerprint().hash(&mut h);
        (
            self.side_tab,
            self.show_side,
            self.show_output,
            self.settings.hot_exit,
            &self.recent,
            self.side_w as i32,
            self.bottom_h as i32,
            self.show_agent,
            self.agent_size.map(|v| v as i32),
            self.agent.thread_file(),
            self.not_roblox,
        )
            .hash(&mut h);
        h.finish()
    }

    /// Hands the session to the writer at most every 2 s while it changes.
    fn tick_session(&mut self, ctx: &egui::Context) {
        let Some(writer) = &self.session_writer else {
            return;
        };
        if self.folder.is_none() {
            return;
        }
        let key = self.session_fingerprint();
        let (sent, at) = self.session_sent;
        if key == sent {
            return;
        }
        let since = at.elapsed();
        if since < SESSION_EVERY {
            ctx.request_repaint_after(SESSION_EVERY - since);
            return;
        }
        if let Some(s) = self.session() {
            writer.send(s);
        }
        self.session_sent = (key, Instant::now());
    }

    /// Writes the session now and waits for it (quit, or switching folders).
    fn save_session_now(&mut self) -> std::io::Result<()> {
        let (Some(state), Some(s)) = (self.state.clone(), self.session()) else {
            return Ok(());
        };
        if let Some(w) = self.session_writer.as_mut() {
            w.finish();
        }
        let result = session::save(&state, &s);
        self.session_writer = Some(session::Writer::start(state));
        self.session_sent = (self.session_fingerprint(), Instant::now());
        result
    }

    /// Reopens the folder's saved tabs and panels.
    fn restore_session(&mut self, root: &Path) {
        let Some(mut s) = self.state.as_deref().and_then(|st| session::load(st, root)) else {
            return;
        };
        // The unsaved text is the other window's, still open there: tabs reopen from disk.
        if self.session_shared {
            for t in &mut s.tabs {
                t.unsaved = None;
            }
        }
        for tab in &s.tabs {
            let _ = self.editors.restore(tab);
        }
        if let Some(a) = s.active {
            let i = s
                .tabs
                .get(a)
                .and_then(|t| self.editors.bufs.iter().position(|b| b.path == t.path));
            self.editors.active = i.or(self.editors.active);
        }
        self.side_tab = s.side_tab.min(SIDE_VIEWS.len() - 1);
        self.show_side = s.show_side;
        self.show_output = s.show_output;
        self.recent = s.recent;
        self.editors.set_nav_places(s.back, s.forward);
        // Applies as the panels' first size: at startup, not when switching folders.
        self.side_w = s.side_width.unwrap_or(self.side_w);
        self.bottom_h = s.bottom_height.unwrap_or(self.bottom_h);
        // The agent window stays closed at startup, whatever it was at the last quit (owner,
        // 2026-11-19): `show_agent` is still saved, for older builds that read it.
        self.not_roblox = s.not_roblox;
        // A width from before ADR 0022 is the old panel's: too narrow for the window.
        let saved = [s.agent_width, s.agent_height].map(Option::unwrap_or_default);
        if saved[0] >= AGENT_WINDOW_MIN[0] && saved[1] >= AGENT_WINDOW_MIN[1] {
            self.agent_open = saved;
            self.agent_size = saved;
        }
        self.agent.refresh_threads();
        // M11: the thread shown at the last quit comes back; sending re-attaches it.
        if let Some(t) = &s.agent_thread {
            let ev = self.agent.resume(t);
            self.panel_events(ev);
        }
        self.session_sent = (self.session_fingerprint(), Instant::now());
    }

    /// Moves the active file to the front of the recent list.
    fn track_recent(&mut self) {
        if let Some(p) = self.editors.active_path()
            && self.recent.first().map(PathBuf::as_path) != Some(p)
        {
            let p = p.to_path_buf();
            self.recent.retain(|r| *r != p);
            self.recent.insert(0, p);
            self.recent.truncate(RECENT);
        }
    }

    // ------------------------------------------------------------------ auto-save

    fn auto_save(&mut self, ctx: &egui::Context) {
        let failed = match self.settings.auto_save {
            AutoSave::Off => None,
            AutoSave::AfterDelay => {
                let (failed, next) = self.editors.auto_save(self.settings.auto_save_delay);
                if let Some(wait) = next {
                    ctx.request_repaint_after(wait);
                }
                failed
            }
            AutoSave::FocusChange => {
                let editor = self.editors.active.map(|i| self.editors.bufs[i].view.id());
                let window = ctx.input(|i| i.viewport().focused.unwrap_or(true));
                let now = (
                    self.editors.active,
                    window && editor.is_some_and(|id| ctx.memory(|m| m.has_focus(id))),
                );
                let before = std::mem::replace(&mut self.edit_focus, now);
                (before.1 && before != now)
                    .then(|| self.editors.auto_save(Duration::ZERO).0)
                    .flatten()
            }
        };
        if let Some(s) = failed {
            self.post(s);
        }
    }

    fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = Some((
            Status {
                text: text.into(),
                error,
            },
            Instant::now(),
        ));
    }

    fn post(&mut self, s: Status) {
        self.status = Some((s, Instant::now()));
    }

    fn link_status(&self) -> LinkStatus {
        if self.port_busy {
            return LinkStatus::PortBusy;
        }
        match (&self.hello, &self.folder) {
            (None, _) => LinkStatus::Waiting,
            (Some(h), Some(f)) if !same_folder(&h.project, &f.root) => LinkStatus::Mismatch {
                other: h.name.clone(),
            },
            (Some(h), _) => LinkStatus::Connected {
                name: h.name.clone(),
            },
        }
    }

    // ------------------------------------------------------------------ folder

    fn pick_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Open folder")
            .pick_folder()
        {
            self.open_folder(dir, ctx);
        }
    }

    fn open_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let root = match clean_canonical(&dir) {
            Some(p) if p.is_dir() => p,
            _ => {
                self.set_status(
                    format!("Couldn't open {}: not a folder", dir.display()),
                    true,
                );
                return;
            }
        };
        if self.editors.any_dirty() {
            self.set_status(
                "Save or close your changed files before opening another folder.",
                true,
            );
            return;
        }
        if let Err(e) = self.save_session_now() {
            self.log_text(Level::Error, format!("Couldn't save the session: {e}"));
        }
        while !self.editors.bufs.is_empty() {
            self.editors.close(0);
        }
        // Go back's places are the old folder's; the new one's come with its session.
        self.editors.set_nav_places(Vec::new(), Vec::new());
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        // The old folder's lock goes with its session, written above; then the new folder's.
        self.session_lock = None;
        self.session_shared = false;
        let mut shared_note = None;
        if let Some(state) = self.state.as_deref() {
            match session::lock(state, &root) {
                Ok(lock) => {
                    if let Some(p) = &lock.problem
                        && !std::mem::replace(&mut self.lock_problem_logged, true)
                    {
                        let text = format!(
                            "Couldn't lock the folder's session ({p}). Two Atoma Code windows \
                             on one folder could write over each other's unsaved edits."
                        );
                        self.log_text(Level::Warn, text);
                    }
                    self.session_lock = Some(lock);
                }
                Err(session::Held) => {
                    self.session_shared = true;
                    shared_note = Some(shared_folder_note(&name));
                }
            }
        }
        self.editors.root = Some(root.clone());
        // The folder takes the place a help page or an extension's page had, as a file does.
        self.help = None;
        self.ext_page = None;
        // Questions about the old folder's thread go: their answers would act on the new one.
        self.confirm_worktree = None;
        self.confirm_reject = None;
        self.confirm_git = None;
        let ev = self
            .agent
            .set_folder(Some(root.clone()), self.state.clone());
        self.panel_events(ev);
        self.lsp.set_folder(Some(root.clone()));
        self.folder = Some(Folder {
            files: FileTree::new(root.clone()),
            instances: InstanceTree::new(&root, ctx),
            // Off until `reload_settings` below knows the folder is trusted.
            git: crate::git::Git::open(&root, Some(ctx.clone()), false),
            scm: Default::default(),
            // Started by `poll_watcher` once the folder's settings are read.
            watcher: None,
            excludes: None,
            name,
            index: FileIndex::new(root.clone()),
            search: SearchView::default(),
            root: root.clone(),
        });
        self.recent.clear();
        self.not_roblox = false;
        self.reload_settings();
        self.restore_session(&root);
        if let Some(note) = shared_note {
            self.log_text(Level::Warn, note.clone());
            self.set_status(note, false);
        }
        // The trust question comes with the folder, once per folder (owner, 2026-11-15).
        self.ask_trust = !self.trusted
            && self
                .config
                .as_deref()
                .is_some_and(|c| !settings::trust_was_asked(c, &root));
    }

    fn open_file(&mut self, path: &Path) {
        self.tree_focus = false;
        self.editors.nav_mark();
        // The file takes the place an extension's page or a help page had.
        self.ext_page = None;
        self.help = None;
        if let Err(e) = self.editors.open(path) {
            let error = !e.contains("not UTF-8 text");
            self.set_status(e, error);
        }
    }

    // ------------------------------------------------------------------ background events

    /// Sets up the open folder's watcher, Files tree, Go to file and Search for `[files]
    /// exclude` and `watcher_exclude` (ADR 0007, amended 2026-11-16) when they differ from
    /// what they were set up with: as the folder opens, and when a settings file changes them.
    fn apply_excludes(&mut self, ctx: &egui::Context) {
        let s = &self.settings;
        let Some(f) = self.folder.as_mut().filter(|f| {
            f.excludes
                .as_ref()
                .is_none_or(|(a, b)| *a != s.files_exclude || *b != s.watcher_exclude)
        }) else {
            return;
        };
        let (exclude, unwatched) = (s.files_exclude.clone(), s.watcher_exclude.clone());
        // The old watcher goes first: its events would be sorted by the old rules.
        f.watcher = None;
        let started = crate::files::Rules::new(&f.root, &exclude, &unwatched)
            .and_then(|rules| Watcher::start_folder(&f.root, rules, ctx.clone()));
        let error = match started {
            Ok(w) => {
                f.watcher = Some(w);
                None
            }
            Err(e) => Some(format!(
                "Can't watch {}: {e}. Changes made outside Atoma Code won't show.",
                f.name
            )),
        };
        f.index.set_exclude(&exclude, ctx);
        f.files.set_hidden(
            crate::index::overrides(&f.root, "", &exclude)
                .unwrap_or_else(|_| ignore::overrides::Override::empty()),
        );
        f.search.hidden.clone_from(&exclude);
        f.excludes = Some((exclude, unwatched));
        if let Some(e) = error {
            self.set_status(e, true);
        }
    }

    fn poll_watcher(&mut self, ctx: &egui::Context) {
        // A grammar that failed when a file of its language opened (ADR 0020).
        for p in self.editors.grammar_problems() {
            self.log_text(Level::Warn, p);
        }
        // The config folder: settings, keymap and trust list apply as soon as they change.
        let config_changed = self
            .config_watcher
            .as_ref()
            .map(|w| w.drain(usize::MAX))
            .unwrap_or_default();
        let mut reload = config_changed.iter().any(|c| {
            c.path.file_name().is_some_and(|n| {
                [
                    settings::SETTINGS_FILE,
                    settings::KEYMAP_FILE,
                    "trusted-folders.toml",
                    "extension-programs.toml",
                ]
                .iter()
                .any(|f| n == *f)
            })
        });
        let mut changed: Vec<PathBuf> = config_changed.into_iter().map(|c| c.path).collect();
        self.apply_excludes(ctx);
        if let Some(folder) = self.folder.as_mut()
            && let Some(w) = folder.watcher.as_ref()
        {
            // A burst (a package install, a branch switch) spreads over frames (B5).
            let in_folder = w.drain(crate::files::CHANGES_PER_FRAME);
            if in_folder.len() == crate::files::CHANGES_PER_FRAME {
                ctx.request_repaint();
            }
            if !in_folder.is_empty() {
                folder.index.on_changed(&in_folder, ctx);
                // Above all the sourcemap: luau-lsp never re-reads it otherwise (ADR 0012).
                self.lsp.files_changed(&in_folder);
                if in_folder.iter().any(|c| c.class != Class::Ignored) {
                    folder.git.touch();
                }
                let paths: Vec<PathBuf> = in_folder.into_iter().map(|c| c.path).collect();
                folder.files.on_changed(&paths);
                folder.instances.on_changed(&paths);
                folder.search.on_changed(&paths);
                reload |= paths.contains(&settings::workspace_file(&folder.root));
                changed.extend(paths);
            }
        }
        if let Some(folder) = self.folder.as_mut() {
            folder.index.poll(ctx);
            folder.instances.poll();
        }
        if !changed.is_empty() {
            let msgs = self.editors.on_disk_changed(&changed);
            if let Some(last) = msgs.into_iter().last() {
                self.post(last);
            }
        }
        if reload {
            self.reload_settings();
        }
    }

    /// Where a new terminal starts: the open folder, else the user's home folder. Not the
    /// process's own folder: on Windows that is the program's (`main::leave_start_folder`).
    fn terminal_dir(&self) -> Option<PathBuf> {
        let folder = self.folder.as_ref().map(|f| f.root.clone());
        folder.or_else(std::env::home_dir)
    }

    /// Opens the one file in the folder whose path ends with `tail`, a relative path a tool
    /// printed after the shell changed folder (ADR 0021 decision 5). No such file is quiet,
    /// as a click on any other word is; several say so.
    fn open_path_ending(&mut self, tail: &str, line: usize, col: usize) {
        let found: Vec<PathBuf> = self.folder.as_ref().map_or_else(Vec::new, |f| {
            crate::index::ending_with(f.index.entries(), tail)
                .into_iter()
                .map(|e| e.path.clone())
                .collect()
        });
        match found.as_slice() {
            [] => {}
            [one] => {
                self.open_file(one);
                self.jump(one, line, col);
            }
            many => {
                let text = format!(
                    "{} files in this folder end with {tail}. Open the one you mean with Go to file.",
                    many.len()
                );
                self.set_status(text, false);
            }
        }
    }

    /// The folder's tasks (M12), read fresh. `None`, with a status message, when the folder
    /// isn't trusted or the file has an error; no file is no tasks.
    fn load_tasks(&mut self) -> Option<Vec<crate::tasks::Task>> {
        let root = self.folder.as_ref()?.root.clone();
        if !self.trusted {
            // Tasks run programs: the question, not a dead end.
            self.ask_trust = true;
            return None;
        }
        // The problem matchers extensions give, for `problem_matcher = "$name"`.
        let named: Vec<(String, crate::tasks::Matcher)> = self
            .extensions
            .iter()
            .flat_map(|e| e.matchers.iter().cloned())
            .collect();
        let file = crate::tasks::tasks_file(&root);
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            // No file: the folder has only the tasks extensions offer.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let offered = self.offered_tasks(&root, &[], &named);
                return Some(with_detected(offered, &root));
            }
            Err(e) => {
                self.set_status(format!("Couldn't read {}: {e}", file.display()), true);
                return None;
            }
        };
        match crate::tasks::parse(&text, &named) {
            Ok(mut tasks) => {
                tasks.extend(self.offered_tasks(&root, &tasks, &named));
                Some(with_detected(tasks, &root))
            }
            Err(e) => {
                self.set_status(format!("{}: {e}", file.display()), true);
                None
            }
        }
    }

    /// The tasks extensions offer for this folder (ADR 0020 decision 3), after its own:
    /// those of a built-in extension or one the user allowed, whose `when` file is in the
    /// folder, and whose name the folder doesn't use. One whose matcher or dependency is
    /// missing is left out.
    fn offered_tasks(
        &self,
        root: &Path,
        own: &[crate::tasks::Task],
        named: &[(String, crate::tasks::Matcher)],
    ) -> Vec<crate::tasks::Task> {
        let mut out: Vec<crate::tasks::Task> = Vec::new();
        for e in &self.extensions {
            for offered in &e.tasks {
                let key = format!("{}|{}", e.id, offered.line());
                let here = offered.when.as_ref().is_none_or(|w| root.join(w).exists());
                let mut task = offered.task.clone();
                let known = |n: &String| own.iter().chain(&out).any(|t| &t.name == n);
                if (e.builtin || self.allowed_programs.contains(&key))
                    && here
                    && !known(&task.name)
                    && task.depends_on.iter().all(known)
                    && crate::tasks::resolve(&mut task, named).is_ok()
                {
                    out.push(task);
                }
            }
        }
        out
    }

    /// Runs task `name` after its dependencies, each in its own terminal tab (M12).
    fn run_task(&mut self, name: &str) {
        let Some(tasks) = self.load_tasks() else {
            return;
        };
        let Some(root) = self.folder.as_ref().map(|f| f.root.clone()) else {
            return;
        };
        match crate::tasks::order(&tasks, name) {
            Ok(steps) => self.start_chain(name, steps, root),
            Err(e) => self.set_status(e, true),
        }
    }

    /// Starts a chain of task steps in `dir`: at once, or after its `${input:Label}`
    /// placeholders were answered in the palette. Several chains run side by side (ADR 0021
    /// decision 4), but not one chain twice.
    fn start_chain(&mut self, name: &str, mut steps: Vec<crate::tasks::Task>, dir: PathBuf) {
        if self.task_runner.running(name) {
            self.set_status(format!("Task {name} is already running"), true);
            return;
        }
        let (labels, names_file) = crate::tasks::asks(&steps);
        let file = self.editors.active_path().map(Path::to_path_buf);
        if names_file && file.is_none() {
            let text = format!("Task {name} uses ${{file}}: open a file first.");
            self.set_status(text, true);
            return;
        }
        crate::tasks::fill(&mut steps, &[], file.as_deref());
        if labels.is_empty() {
            return self.launch_chain(name, steps, dir);
        }
        self.task_input = Some(TaskInput {
            name: name.to_owned(),
            dir,
            steps,
            labels: labels.into(),
            answers: Vec::new(),
        });
        self.ask_task_input();
    }

    /// Opens the palette on the waiting chain's next question, with the last answer to it.
    fn ask_task_input(&mut self) {
        if let Some(label) = self.task_input.as_ref().and_then(|i| i.labels.front()) {
            let last = self.task_answers.get(label).cloned().unwrap_or_default();
            self.palette.show_text(Mode::Input, &last);
        }
    }

    /// The answer to the waiting chain's question: the next question, or the chain starts.
    fn task_answer(&mut self, text: String) {
        let Some(mut input) = self.task_input.take() else {
            return;
        };
        if let Some(label) = input.labels.pop_front() {
            self.task_answers.insert(label.clone(), text.clone());
            input.answers.push((label, text));
        }
        if input.labels.is_empty() {
            let mut steps = input.steps;
            crate::tasks::fill(&mut steps, &input.answers, None);
            self.launch_chain(&input.name, steps, input.dir);
        } else {
            self.task_input = Some(input);
            self.ask_task_input();
        }
    }

    /// Shows the terminal and starts the chain's first step.
    fn launch_chain(&mut self, name: &str, steps: Vec<crate::tasks::Task>, dir: PathBuf) {
        self.show_output = true;
        self.tabs.selected = output::TAB_TERMINAL;
        self.task_runner.start(name, steps, dir);
        self.tick_tasks();
    }

    /// `Run` (F5, ADR 0021 decision 2): the folder's run task; without one, the open file
    /// with its interpreter, saved first.
    fn run_default(&mut self) {
        if self.folder.is_some() {
            // Not trusted, or a broken tasks file: `load_tasks` said so.
            let Some(tasks) = self.load_tasks() else {
                return;
            };
            if let Some(name) = tasks.iter().find(|t| t.run).map(|t| t.name.clone()) {
                self.run_task(&name);
                return;
            }
        }
        if let Err(why) = self.run_file(false) {
            self.set_status(why, true);
        }
    }

    /// `Run build task` (Ctrl+Shift+B): the folder's build task; without one, the open
    /// file's compiler; without that, the list of tasks.
    fn build_default(&mut self, ctx: &egui::Context) {
        if self.folder.is_some() {
            let Some(tasks) = self.load_tasks() else {
                return;
            };
            if let Some(name) = tasks.iter().find(|t| t.default).map(|t| t.name.clone()) {
                return self.run_task(&name);
            }
            match self.run_file(true) {
                Ok(()) => {}
                Err(_) if !tasks.is_empty() => self.run(Command::RunTask, ctx),
                Err(why) => self.set_status(why, true),
            }
        } else if let Err(why) = self.run_file(true) {
            self.set_status(why, true);
        }
    }

    /// Runs the open file with its language's tool (`tasks::file_runner`), saved first;
    /// `build_only` stops after its compiler. The error says why nothing was started.
    fn run_file(&mut self, build_only: bool) -> Result<(), String> {
        let path = self
            .editors
            .active_path()
            .map(Path::to_path_buf)
            .ok_or("Nothing to run: open a file, or give a task run = true.")?;
        let (steps, note) = crate::tasks::file_runner(&path, build_only)?;
        let then = if build_only {
            Command::RunBuildTask
        } else {
            Command::Run
        };
        if !self.save_before(&path, then) {
            return Ok(());
        }
        let dir = match &self.folder {
            Some(f) => f.root.clone(),
            None => path.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        // The chain is named after its last step: `Run a.c`, or `Build a.c`.
        let name = steps.last().map(|t| t.name.clone()).unwrap_or_default();
        // A chain already running is not started again, and says so instead.
        let busy = self.task_runner.running(&name);
        self.start_chain(&name, steps, dir);
        // Shown now, and again in the message the chain fails with (`Runner::note`).
        if let Some(note) = note.filter(|_| !busy)
            && self.task_runner.note(&name, note)
        {
            self.set_status(note, false);
        }
        Ok(())
    }

    /// The save before Run, Build, Debug or a test run. `false` when the disk check stopped
    /// it: nothing runs, and the conflict sheet's Overwrite starts `then` again.
    fn save_before(&mut self, path: &Path, then: Command) -> bool {
        match save_first(&mut self.editors, path) {
            Ok(s) => {
                if let Some(s) = s {
                    self.post(s);
                }
                true
            }
            Err(c) => {
                self.ask_conflict(vec![c], Then::Run(then));
                false
            }
        }
    }

    /// Opens the conflict sheet for saves the disk check stopped. While a sheet is already
    /// up (in the agent window, a toolbar button still reaches this), it stays as it is, so
    /// its pending answer is never replaced; the new save was not written either.
    fn ask_conflict(&mut self, conflicts: Vec<crate::editor::Conflict>, then: Then) {
        if let Some(c) = &self.disk_conflict {
            let name = file_name(&c.conflicts[0].path);
            self.set_status(format!("Answer the question about {name} first"), true);
            return;
        }
        self.disk_conflict = Some(DiskConflict {
            conflicts,
            then,
            agent: false,
            compare: None,
        });
    }

    /// Once per frame: moves the running tasks on (`tasks::Runner`), with their problems
    /// going to Problems and a test run's output to the test runner. Returns whether a
    /// task's output waits to be read, so the caller asks for a frame in
    /// `tasks::PROBLEMS_EVERY`.
    fn tick_tasks(&mut self) -> bool {
        let (lsp, test) = (&mut self.lsp, &mut self.test_run);
        let tick = self
            .task_runner
            .tick(&mut self.terminals, &mut |name, output, found| {
                lsp.set_external(name, found);
                if let Some(t) = test.as_mut().filter(|t| t.task == name) {
                    t.output = Some(output.to_owned());
                }
            });
        for (text, error) in tick.status {
            self.set_status(text, error);
        }
        for (name, ok) in tick.finished {
            if self
                .debug_after
                .as_ref()
                .is_some_and(|(n, _, _)| *n == name)
                && let Some((_, adapter, target)) = self.debug_after.take()
            {
                if ok {
                    self.debug_ready = Some((adapter, target));
                } else {
                    self.set_status("The build failed: nothing to debug.", true);
                }
            }
        }
        self.read_test_results();
        tick.waiting
    }

    /// `Debug: Start debugging` (ADR 0021 decision 7): works out what to debug and with
    /// which adapter, builds it first when that is known how, then starts the session.
    fn debug_start(&mut self, ctx: &egui::Context) {
        if self.debugger.running() {
            self.set_status(
                "A program is already being debugged. Stop it first (Shift+F5).",
                true,
            );
            return;
        }
        if self.folder.is_some() && !self.trusted {
            self.ask_trust = true;
            return;
        }
        let root = self.folder.as_ref().map(|f| f.root.clone());
        let active = self.editors.active_path().map(Path::to_path_buf);
        let planned = crate::debug::plan(root.as_deref(), active.as_deref());
        let found = planned.and_then(|(target, build, adapter)| {
            let adapter = match adapter {
                Some(a) => a,
                None => crate::dap::find_adapter(&target)?,
            };
            Ok((target, build, adapter))
        });
        let (target, build, adapter) = match found {
            Ok(f) => f,
            Err(e) => {
                self.set_status(e, true);
                return;
            }
        };
        // What is on screen is what gets debugged.
        if let Some(p) = &active
            && !self.save_before(p, Command::DebugStart)
        {
            return;
        }
        match build {
            Some(task) => {
                if self.task_runner.running(&task) {
                    self.set_status(format!("Task {task} is already running"), true);
                    return;
                }
                self.debug_after = Some((task.clone(), adapter, target));
                self.run_task(&task);
                // No such task, or its file has a mistake: `run_task` said so.
                if !self.task_runner.running(&task) && self.task_input.is_none() {
                    self.debug_after = None;
                }
            }
            None => self.debug_launch(adapter, target, ctx),
        }
    }

    /// Starts the debug session and shows the Debug tab.
    fn debug_launch(
        &mut self,
        adapter: crate::dap::Adapter,
        target: crate::dap::Target,
        ctx: &egui::Context,
    ) {
        if !target.program.is_file() {
            let text = format!(
                "{} doesn't exist. Build it first, or name the program in .atomacode/launch.toml.",
                target.program.display()
            );
            self.set_status(text, true);
            return;
        }
        let name = file_name(&target.program);
        match self.debugger.start(adapter, target, ctx) {
            Ok(()) => {
                self.show_output = true;
                self.tabs.selected = output::TAB_DEBUG;
                self.set_status(format!("Debugging {name}"), false);
            }
            Err(e) => self.set_status(e, true),
        }
    }

    /// Does what the debugger asked: shows a place, or says something.
    fn debug_actions(&mut self, actions: Vec<crate::debug::DebugAction>) {
        for a in actions {
            match a {
                crate::debug::DebugAction::Show(path, line) => {
                    // The adapter may spell an open file's path its own way.
                    let mut open = self.editors.bufs.iter().map(|b| &b.path);
                    let known = open.find(|p| crate::debug::same_file(p, &path)).cloned();
                    let path = known.unwrap_or(path);
                    if path.is_file() {
                        self.open_file(&path);
                        self.jump(&path, line, 1);
                        // A stop is not a jump: stepping would fill Go back (§7).
                        self.editors.nav_cancel();
                    }
                }
                crate::debug::DebugAction::Status(text, error) => self.set_status(text, error),
            }
        }
    }

    /// `Test: …` (ADR 0021 decision 6): runs the tests of `scope` as a task, whose output    /// gives each test's result.
    fn run_tests(&mut self, scope: TestScope) {
        use crate::testrun::Scope;
        if self.folder.is_some() && !self.trusted {
            self.ask_trust = true;
            return;
        }
        let file = self.editors.active_path().map(Path::to_path_buf);
        let root = match (&self.folder, &file) {
            (Some(f), _) => f.root.clone(),
            // A lone file's tests run from its own folder, as Run does.
            (None, Some(p)) if scope != TestScope::All => {
                p.parent().map(Path::to_path_buf).unwrap_or_default()
            }
            _ => {
                self.set_status("Open a folder to run its tests.", true);
                return;
            }
        };
        let name: Option<String>;
        let what = match (scope, &file) {
            (TestScope::All, _) => Scope::All,
            (_, None) => {
                self.set_status("Open a test file first.", true);
                return;
            }
            (TestScope::File, Some(p)) => Scope::File(p),
            (TestScope::Caret, Some(p)) => {
                // The test declared at the caret's line, or the nearest one above it.
                let found = self.editors.active.and_then(|i| {
                    let b = &self.editors.bufs[i];
                    let line = b
                        .text
                        .rope()
                        .char_to_line(b.text.selections().primary().head);
                    let tests = crate::testrun::find(p, &b.text.text());
                    tests.into_iter().rfind(|t| t.line <= line)
                });
                name = found.map(|t| t.name);
                match &name {
                    Some(n) => Scope::One(p, n),
                    None => {
                        self.set_status("Put the caret in a test, or below its first line.", true);
                        return;
                    }
                }
            }
        };
        let Some((kind, task)) = crate::testrun::task(&root, what) else {
            let text = match &file {
                Some(p) if scope != TestScope::All => {
                    format!("Atoma Code knows no test tool for {}.", file_name(p))
                }
                _ => "Atoma Code found no test tool for this folder (Cargo, Go, pytest or Node)."
                    .to_owned(),
            };
            self.set_status(text, true);
            return;
        };
        if self.task_runner.running(&task.name) {
            self.set_status(format!("{} is already running", task.name), true);
            return;
        }
        // The file as it is on screen is what gets tested.
        let then = match scope {
            TestScope::All => Command::TestAll,
            TestScope::File => Command::TestFile,
            TestScope::Caret => Command::TestAtCaret,
        };
        if let Some(p) = &file
            && !self.save_before(p, then)
        {
            return;
        }
        self.test_results.clear();
        self.test_gen += 1;
        self.lsp.set_external("tests", Default::default());
        self.test_run = Some(TestRun {
            task: task.name.clone(),
            kind,
            dir: root.clone(),
            output: None,
            done: false,
        });
        let name = task.name.clone();
        self.start_chain(&name, vec![task], root);
    }

    /// Turns the test run's latest output into results: the gutter marks follow them, each
    /// failure with a place goes to Problems, and the run's end is summed up in the status
    /// bar.
    fn read_test_results(&mut self) {
        let Some(run) = self.test_run.as_mut() else {
            return;
        };
        let over = !self.task_runner.running(&run.task);
        if let Some(output) = run.output.take() {
            let results = crate::testrun::results(run.kind, &output);
            if results != self.test_results {
                let mut found: std::collections::HashMap<PathBuf, Vec<lsp_types::Diagnostic>> =
                    Default::default();
                for r in &results {
                    let Some((printed, line, col)) = &r.at else {
                        continue;
                    };
                    // As printed from the run's folder; else the one file the path ends.
                    let direct = run.dir.join(printed);
                    let path = if direct.is_file() {
                        direct
                    } else {
                        let ends = self.folder.as_ref().map_or_else(Vec::new, |f| {
                            crate::index::ending_with(f.index.entries(), printed)
                        });
                        match ends.as_slice() {
                            [one] => one.path.clone(),
                            _ => continue,
                        }
                    };
                    let message = format!("{}: {}", r.name, r.message);
                    let severity = lsp_types::DiagnosticSeverity::ERROR;
                    let d = crate::tasks::diag(*line, *col, severity, &message, "tests");
                    found.entry(path).or_default().push(d);
                }
                self.lsp.set_external("tests", found);
                self.test_results = results;
                self.test_gen += 1;
            }
        }
        if over && !run.done {
            run.done = true;
            let summary = crate::testrun::summary(&self.test_results);
            let failed = self
                .test_results
                .iter()
                .any(|r| r.outcome == crate::testrun::Outcome::Failed);
            if !summary.is_empty() {
                self.set_status(format!("Tests: {summary}"), failed);
            }
        }
    }

    /// The last test run's outcome beside each test declared in the active file (ADR 0021
    /// decision 6). An edit moves the lines, so the marks go at once and come back when the
    /// text has rested 300 ms, as the git gutter's do.
    fn test_marks(&mut self, ctx: &egui::Context) {
        let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        else {
            return;
        };
        let key = (b.path.clone(), b.text.revision(), self.test_gen);
        if self.test_marks_for.as_ref() == Some(&key) {
            return;
        }
        let none = self.test_results.is_empty()
            || crate::testrun::Kind::of_file(&b.path).is_none()
            || b.text.rope().len_lines() > TEST_MARKS_MAX_LINES;
        if none {
            b.view.decorations.tests.clear();
            self.test_marks_for = Some(key);
            return;
        }
        let rest = Duration::from_millis(300);
        match &self.test_marks_seen {
            Some((k, at)) if *k == key && at.elapsed() >= rest => {}
            Some((k, at)) if *k == key => {
                ctx.request_repaint_after(rest.saturating_sub(at.elapsed()));
                return;
            }
            _ => {
                b.view.decorations.tests.clear();
                self.test_marks_seen = Some((key, Instant::now()));
                ctx.request_repaint_after(rest);
                return;
            }
        }
        let module = self
            .folder
            .as_ref()
            .and_then(|f| crate::testrun::module_of(&f.root, &b.path));
        let results = &self.test_results;
        b.view.decorations.tests = crate::testrun::find(&b.path, &b.text.text())
            .into_iter()
            .filter_map(|t| {
                let outcome = crate::testrun::outcome_of(results, module.as_deref(), &t.name)?;
                Some((t.line, outcome))
            })
            .collect();
        self.test_marks_for = Some(key);
    }
    /// Hands the agent composer what its `@` mentions need (M11): the folder files matching
    /// the mention being typed, ranked when the query changes; and the problems list, at
    /// most twice a second while `@problems` is in the message.
    fn feed_mentions(&mut self) {
        let query = self.agent.mention_query().map(str::to_owned);
        if query != self.mention_query {
            let files = match (&query, self.folder.as_ref()) {
                (Some(q), Some(f)) => {
                    let entries = f.index.entries();
                    crate::index::rank(entries, q, 6)
                        .into_iter()
                        .map(|(i, _)| entries[i].rel.replace('\\', "/"))
                        .collect()
                }
                _ => Vec::new(),
            };
            self.agent.set_mentions(files);
            self.mention_query = query;
        }
        if self.agent.wants_problems()
            && self
                .problems_at
                .is_none_or(|t| t.elapsed() > Duration::from_millis(500))
        {
            let text = self
                .mcp_tool("get_diagnostics", &serde_json::json!({}))
                .unwrap_or_default();
            self.agent.set_problems(text);
            self.problems_at = Some(Instant::now());
        }
    }

    /// Answers the agents' MCP tool calls (ADR 0017), on the frame after they arrive.
    fn answer_mcp(&mut self, ctx: &egui::Context) {
        let Some(server) = &self.mcp else { return };
        let queries: Vec<crate::mcp::Query> = server.queries().collect();
        for q in queries {
            // The browser's tools answer once the page has (ADR 0026).
            if crate::agent_ui::BROWSER_TOOLS.contains(&q.tool.as_str()) {
                if !self.show_agent {
                    self.open_agent_window();
                }
                self.agent.browser_tool(&q.tool, &q.args, q.reply);
                continue;
            }
            // The agent window's tools (ADR 0026) know which thread asks.
            let answer = if crate::agent_ui::AGENT_TOOLS.contains(&q.tool.as_str()) {
                self.agent.mcp_tool(&q.tool, &q.args, &q.caller, ctx)
            } else {
                self.mcp_tool(&q.tool, &q.args)
            };
            let _ = q.reply.send(answer);
        }
    }

    fn mcp_tool(&mut self, tool: &str, args: &serde_json::Value) -> Result<String, String> {
        use lsp_types::DiagnosticSeverity as S;
        let root = self.folder.as_ref().map(|f| f.root.clone());
        // Paths are the folder's only: relative ones from its root, absolute ones confined.
        let resolve = |p: &str| -> Result<PathBuf, String> {
            let root = root.as_deref().ok_or("No folder is open in Atoma Code")?;
            let p = Path::new(p);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                root.join(p)
            };
            crate::acp::confine(root, &abs)
        };
        let key = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
        let show = |p: &Path| match root.as_deref().and_then(|r| p.strip_prefix(r).ok()) {
            Some(rel) => rel.to_string_lossy().replace('\\', "/"),
            None => p.display().to_string(),
        };
        match tool {
            "get_diagnostics" => {
                let only = match args.get("path").and_then(|v| v.as_str()) {
                    Some(p) => Some(key(&resolve(p)?)),
                    None => None,
                };
                let mut out = String::new();
                for (path, diags) in self.lsp.all_diagnostics() {
                    if only.as_ref().is_some_and(|o| *o != key(path)) {
                        continue;
                    }
                    for d in diags {
                        let severity = match d.severity {
                            Some(S::WARNING) => "warning",
                            Some(S::INFORMATION) => "info",
                            Some(S::HINT) => "hint",
                            _ => "error",
                        };
                        let source = d
                            .source
                            .as_ref()
                            .map_or(String::new(), |s| format!(" [{s}]"));
                        out += &format!(
                            "{}:{}:{}: {severity} {}{source}\n",
                            show(path),
                            d.range.start.line + 1,
                            d.range.start.character + 1,
                            d.message.replace('\n', " ")
                        );
                    }
                }
                Ok(if out.is_empty() {
                    "No diagnostics.".into()
                } else {
                    out
                })
            }
            "get_open_editors" => {
                let active = self.editors.active;
                let lines: Vec<String> = self
                    .editors
                    .bufs
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        let mut l = show(&b.path);
                        if active == Some(i) {
                            l += " (active)";
                        }
                        if b.dirty {
                            l += " (unsaved)";
                        }
                        l
                    })
                    .collect();
                Ok(if lines.is_empty() {
                    "No files are open.".into()
                } else {
                    lines.join("\n")
                })
            }
            "get_selection" => Ok(match self.editors.selection_lines() {
                Some((p, a, b)) => format!(
                    "{}:{a}-{b}\n{}",
                    show(p),
                    self.editors.selected_text().unwrap_or_default()
                ),
                None => "No selection.".into(),
            }),
            "reveal" => {
                let p = args["path"].as_str().ok_or("reveal needs a path")?;
                let path = resolve(p)?;
                if !path.is_file() {
                    return Err(format!("{p} isn't a file in the folder"));
                }
                let line = args["line"].as_u64().unwrap_or(1).max(1) as usize;
                self.jump(&path, line, 1);
                Ok(format!("Opened {} at line {line}", show(&path)))
            }
            other => Err(format!("Unknown tool {other}")),
        }
    }

    fn poll_link(&mut self, ctx: &egui::Context) {
        for ev in self.link.drain() {
            match ev {
                LinkEvent::Listening => {
                    self.port_busy = false;
                    self.retrying = false;
                }
                LinkEvent::BindFailed(_) => {
                    if self.retrying {
                        self.set_status(format!("Port {} is still busy.", self.link.port()), true);
                    }
                    self.port_busy = true;
                    self.retrying = false;
                }
                LinkEvent::Connected { project, name } => {
                    self.output
                        .push_separator(Some(&name), &output::local_hms());
                    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
                    self.connected_at = focused.then(Instant::now);
                    self.hello = Some(Hello { project, name });
                }
                LinkEvent::Disconnected => {
                    if self.hello.take().is_some() {
                        self.output.push_separator(None, &output::local_hms());
                    }
                    self.connected_at = None;
                }
                LinkEvent::Line { level, at, text } => {
                    let line = self.output_line(level, at, text);
                    self.output.push(line);
                }
            }
        }
    }

    fn output_line(&self, level: crate::link::Level, at: String, text: String) -> output::Line {
        let Some(loc) = rustudio::parse_location(&text) else {
            return output::Line {
                level,
                at,
                text,
                span: None,
                target: None,
            };
        };
        let file = self
            .folder
            .as_ref()
            .and_then(|f| rustudio::resolve_location(&loc, f.instances.sourcemap(), &f.root));
        let target = match file {
            Some(p) => Target::File(p, loc.line),
            None => Target::NotInFolder(format!("{}:{}", loc.target, loc.line)),
        };
        output::Line {
            level,
            at,
            span: Some(loc.span.clone()),
            text,
            target: Some(target),
        }
    }

    /// A jump (§5): opens the file, puts the caret at line:col with the jump band. Go back
    /// returns to where the caret was (§7).
    fn jump(&mut self, path: &Path, line: usize, col: usize) {
        self.tree_focus = false;
        self.editors.nav_mark();
        match self.editors.jump_to(path, line, col) {
            Ok(Some(s)) => self.post(s),
            Ok(None) => {}
            Err(e) => self.set_status(e, true),
        }
    }

    /// Go back (`back`) or Go forward (§7). An open completion list, rename field or code
    /// actions menu closes first, and that is all the press does.
    fn navigate(&mut self, back: bool) {
        if self.intel.close_popup() {
            return;
        }
        let (moved, status) = self.editors.nav_go(back);
        if moved {
            self.tree_focus = false;
            // The file takes the place a help page or an extension's page had.
            self.ext_page = None;
            self.help = None;
        }
        if let Some(s) = status {
            self.post(s);
        }
    }

    fn act(&mut self, action: OutputAction) {
        match action {
            OutputAction::Jump(path, line) => self.jump(&path, line, 1),
            OutputAction::NotInFolder(loc) => {
                self.set_status(format!("Not in this folder: {loc}"), true)
            }
        }
    }

    // ------------------------------------------------------------------ input

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // The Settings panel (§4.36) is over everything: only its own shortcut closes it, and
        // not while it records a shortcut, which takes that press itself.
        if self.show_settings {
            let key = self.keymap.keys_for(Command::OpenSettings);
            let closed = !self.settings_view.recording()
                && key
                    .and_then(|k| k.first())
                    .is_some_and(|k| ctx.input_mut(|i| i.consume_shortcut(k)));
            if closed {
                self.show_settings = false;
            }
            return;
        }
        if self.sheet.is_some()
            || self.palette.open
            || self.confirm_replace.is_some()
            || self.confirm_reject.is_some()
            || self.confirm_thread.is_some()
            || self.confirm_revert.is_some()
            || self.confirm_worktree.is_some()
            || self.confirm_delete.is_some()
            || self.disk_conflict.is_some()
            || self.confirm_git.is_some()
        {
            return;
        }
        // An open completion list or card takes its keys first (§4.28).
        self.intel.keys(ctx, &mut self.editors, &mut self.lsp);
        // The keymap: user bindings, then the registry defaults (ADR 0007).
        let was_pending = self.keymap.pending().is_some();
        match self.keymap.dispatch(ctx, self.focus_context(ctx)) {
            Ok(Some(command)) => self.run(command, ctx),
            Ok(None) => {
                if let Some(first) = self.keymap.pending().filter(|_| !was_pending) {
                    let k = ctx.format_shortcut(&first);
                    self.set_status(format!("{k} pressed. Waiting for the next key."), false);
                }
            }
            Err(e) => self.set_status(e, true),
        }
        // The mouse's back and forward buttons, anywhere in the window (§7).
        let (back, forward) = ctx.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if back || forward {
            self.navigate(back);
        }
        // Esc with nothing focused returns to the editor (TextEdit itself drops focus on Esc).
        let esc =
            ctx.input(|i| i.key_pressed(Key::Escape)) && ctx.memory(|m| m.focused().is_none());
        if esc && self.editors.active.is_some() {
            self.tree_focus = false;
            self.editors.focus_code();
        }
        // A click anywhere ends "the tree has focus" for the Ctrl+Shift+E toggle.
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.tree_focus = false;
        }
    }

    /// Which part of the window has keyboard focus, for keymap `when` (ADR 0007).
    fn focus_context(&self, ctx: &egui::Context) -> When {
        let Some(f) = ctx.memory(|m| m.focused()) else {
            return When::Always;
        };
        let editor = self.editors.active.map(|i| self.editors.bufs[i].view.id());
        let tree = self
            .folder
            .as_ref()
            .is_some_and(|d| f == d.files.id() || f == d.instances.id());
        if crate::find::has_focus(ctx) {
            When::Find
        } else if editor == Some(f) {
            When::Editor
        } else if f == self.output.id()
            || f == self.app_log.id()
            || f == self.problems_view.id()
            || self.program_logs.iter().any(|o| o.id() == f)
        {
            When::Output
        } else if tree {
            When::Tree
        } else {
            When::Always
        }
    }

    /// Runs a registry command (§7, §4.20), from its shortcut or the command palette.
    fn run(&mut self, command: Command, ctx: &egui::Context) {
        // A git command in a folder that isn't trusted asks the trust question instead, as
        // tasks do (ADR 0007, amended 2026-11-15).
        let needs_git = matches!(
            command,
            Command::StageHunk
                | Command::DiscardHunk
                | Command::GitFetch
                | Command::GitPull
                | Command::GitPush
                | Command::SwitchBranch
                | Command::BlameLine
                | Command::DiffHead
                | Command::AcceptCurrent
                | Command::AcceptIncoming
                | Command::AcceptBoth
                | Command::NextConflict
                | Command::PrevConflict
        );
        if needs_git
            && self
                .folder
                .as_ref()
                .is_some_and(|f| f.git.state == crate::git::GitState::Untrusted)
        {
            self.ask_trust = true;
            return;
        }
        match command {
            Command::Palette => self.palette.show(Mode::Commands),
            Command::GoToFile => {
                if self.folder.is_some() {
                    self.palette.show(Mode::Files);
                }
            }
            Command::GoToLine => {
                if self.editors.active.is_some() {
                    self.palette.show(Mode::Line);
                }
            }
            Command::ShowSearch => {
                if let Some(f) = self.folder.as_mut() {
                    self.show_side = true;
                    self.side_tab = SEARCH_VIEW;
                    self.tree_focus = false;
                    f.search.show(self.editors.selected_text());
                }
            }
            Command::OpenFolder => self.pick_folder(ctx),
            Command::Save => {
                let own =
                    (self.editors.active_path()).is_some_and(|p| self.formatter_for(p).is_some());
                let (earlier, step) = ctrl_s(
                    &mut self.format_save,
                    &mut self.intel,
                    &mut self.lsp,
                    &mut self.editors,
                    self.format.on_save,
                    own,
                );
                if let Some(saved) = earlier {
                    self.report_save(saved);
                }
                match step {
                    CtrlS::Nothing | CtrlS::Waits => {}
                    CtrlS::Conflict(c) => self.ask_conflict(vec![c], Then::Save),
                    CtrlS::Formatter => {
                        // A failed format only reports; the save still happens.
                        self.format_active();
                        let saved = self.editors.save_active();
                        self.report_save(saved);
                    }
                    CtrlS::Saved(saved) => self.report_save(saved),
                }
            }
            Command::SaveAll => {
                let r = self.editors.save_all(&[]);
                if r.conflicts.is_empty() {
                    self.report_save_all(&r);
                } else {
                    self.ask_conflict(r.conflicts, Then::SaveAll);
                }
            }
            Command::CloseTab => {
                if let Some(idx) = self.editors.active
                    && let Some(dirty) = self.editors.request_close(idx)
                {
                    self.sheet = Some(Sheet::CloseTab(dirty));
                }
            }
            Command::NextTab => self.editors.cycle(1),
            Command::PrevTab => self.editors.cycle(-1),
            Command::ShowTerminal | Command::NewTerminal => {
                self.show_output = true;
                self.tabs.selected = output::TAB_TERMINAL;
                if command == Command::NewTerminal || self.terminals.list.is_empty() {
                    let cwd = self.terminal_dir();
                    if let Err(e) = self.terminals.open(cwd.as_deref(), ctx) {
                        self.set_status(e, true);
                    }
                }
                self.terminals.focus();
            }
            Command::KillTerminal => self.terminals.kill_active(),
            Command::ShowSourceControl => {
                self.show_side = true;
                self.side_tab = SCM_VIEW;
            }
            Command::StageHunk | Command::DiscardHunk => match self.hunk_at_caret() {
                Ok((rel, index, text, h)) => {
                    let Some(f) = self.folder.as_mut() else {
                        return;
                    };
                    if command == Command::StageHunk {
                        let patch = crate::git::hunk_patch(&rel, &index, &text, &h);
                        f.git.apply(patch, "Staged hunk");
                    } else if let Some(b) = self
                        .editors
                        .active
                        .and_then(|i| self.editors.bufs.get_mut(i))
                    {
                        // One undo step in the buffer; saving puts it on disk.
                        let (range, old) = crate::git::discard(&index, &text, &h, b.text.newline());
                        let len = b.text.rope().len_chars();
                        if let Some(cs) = crate::buffer::ChangeSet::replace(len, [(range, old)]) {
                            b.text.edit(cs, crate::buffer::EditKind::Other, 0.0);
                            b.dirty = true;
                            self.set_status("Discarded hunk", false);
                        }
                    }
                }
                Err(e) => self.set_status(e, false),
            },
            Command::AcceptCurrent
            | Command::AcceptIncoming
            | Command::AcceptBoth
            | Command::NextConflict
            | Command::PrevConflict => match self.conflict_command(command) {
                Ok(done) | Err(done) => self.set_status(done, false),
            },
            Command::GitFetch | Command::GitPull | Command::GitPush => {
                if let Some(f) = self.folder.as_mut()
                    && f.git.ready()
                {
                    f.git.remote(match command {
                        Command::GitFetch => crate::git::Remote::Fetch,
                        Command::GitPull => crate::git::Remote::Pull,
                        _ => crate::git::Remote::Push,
                    });
                    self.set_status("Talking to the remote…", false);
                }
            }
            Command::SwitchBranch => {
                if let Some(f) = self.folder.as_ref()
                    && f.git.ready()
                {
                    f.git.list_branches();
                    self.palette.show(Mode::Branches);
                }
            }
            Command::AgentSlash => self.palette.show(Mode::AgentCommands),
            Command::RunTask => {
                if let Some(tasks) = self.load_tasks() {
                    self.task_list = tasks
                        .iter()
                        .map(|t| {
                            let what = t.command.clone().unwrap_or_else(|| {
                                format!(
                                    "{} {}",
                                    t.program.as_deref().unwrap_or(""),
                                    t.args.join(" ")
                                )
                            });
                            (t.name.clone(), what)
                        })
                        .collect();
                    self.palette.show(Mode::Tasks);
                }
            }
            // F5 continues a stopped program; else it runs.
            Command::Run if self.debugger.stopped() => {
                let actions = self.debugger.resume();
                self.debug_actions(actions);
            }
            Command::Run => self.run_default(),
            Command::DebugStart => self.debug_start(ctx),
            Command::DebugStop => self.debugger.stop(),
            Command::DebugStepOver => {
                let actions = self.debugger.step_over();
                self.debug_actions(actions);
            }
            Command::DebugStepIn => {
                let actions = self.debugger.step_in();
                self.debug_actions(actions);
            }
            Command::DebugStepOut => {
                let actions = self.debugger.step_out();
                self.debug_actions(actions);
            }
            Command::ToggleBreakpoint => {
                if let Some(b) = self.editors.active.and_then(|i| self.editors.bufs.get(i)) {
                    let caret = b.text.selections().primary().head;
                    let line = b.text.rope().char_to_line(caret);
                    self.debugger.toggle(&b.path, line);
                }
            }
            Command::TestAtCaret => self.run_tests(TestScope::Caret),
            Command::TestFile => self.run_tests(TestScope::File),
            Command::TestAll => self.run_tests(TestScope::All),
            Command::RunBuildTask => self.build_default(ctx),
            Command::BlameLine | Command::DiffHead => {
                let (Some(f), Some(b)) = (
                    self.folder.as_ref(),
                    self.editors.active.and_then(|i| self.editors.bufs.get(i)),
                ) else {
                    return;
                };
                if !f.git.ready() {
                    return;
                }
                if command == Command::BlameLine {
                    let line = b
                        .text
                        .rope()
                        .char_to_line(b.text.selections().primary().head);
                    f.git.blame(&b.path, line + 1);
                } else {
                    f.git.head(&b.path);
                }
            }
            Command::RecentTab => self.editors.mru_switch(false),
            Command::RecentTabBack => self.editors.mru_switch(true),
            Command::NavigateBack | Command::NavigateForward => {
                self.navigate(command == Command::NavigateBack)
            }
            Command::Find => self.editors.open_find(false),
            Command::Replace => self.editors.open_find(true),
            Command::FindNext => self.editors.find_step(true),
            Command::FindPrev => self.editors.find_step(false),
            Command::ToggleSide => self.show_side = !self.show_side,
            Command::ToggleAgentPanel => {
                if self.show_agent {
                    self.close_agent_window();
                } else {
                    self.open_agent_window();
                }
            }
            Command::ToggleOutput => self.show_output = !self.show_output,
            Command::FocusTree => {
                // Pressed again while the tree still has focus: switch Files <-> Instances (§7).
                // From another view it goes to Files.
                if self.side_tab >= SEARCH_VIEW {
                    self.side_tab = 0;
                } else if self.show_side && self.tree_focus {
                    self.side_tab = 1 - self.side_tab;
                }
                self.tree_focus = true;
                self.show_side = true;
                if let Some(f) = self.folder.as_mut() {
                    if self.side_tab == 0 {
                        f.files.request_focus();
                    } else {
                        f.instances.request_focus();
                    }
                }
            }
            Command::ShowFiles | Command::ShowInstances => {
                self.show_side = true;
                self.side_tab = usize::from(command == Command::ShowInstances);
            }
            Command::FocusOutput => {
                self.show_output = true;
                self.shown_channel().request_focus();
            }
            Command::NextLocation | Command::PrevLocation => {
                let dir = if command == Command::NextLocation {
                    1
                } else {
                    -1
                };
                // The shown bottom tab decides: Problems, else Output (ADR 0012 decision 6).
                if self.show_output && self.tabs.selected == TAB_PROBLEMS {
                    if let Some(j) = self.problems_view.step(&self.lsp, dir) {
                        self.jump(&j.path, j.line, j.col);
                    }
                } else if let Some(a) = self.shown_channel().step(dir) {
                    self.act(a);
                }
            }
            Command::ShowProblems => {
                self.show_output = true;
                self.tabs.selected = TAB_PROBLEMS;
                self.problems_view.request_focus();
            }
            Command::RestartLanguageServer => {
                for (name, _) in self.lsp.names() {
                    self.lsp.restart(&name);
                }
                self.set_status("Language servers restarted.", false);
            }
            Command::DownloadDefinitions => self.download_definitions(ctx),
            Command::InstallVsix => self.install_vsix(ctx),
            Command::ShowExtensions => {
                self.show_side = true;
                self.side_tab = EXT_VIEW;
            }
            Command::HelpGettingStarted => self.show_help(crate::help::Doc::GettingStarted),
            Command::HelpUserGuide => self.show_help(crate::help::Doc::UserGuide),
            Command::TriggerSuggest => self.intel.complete(&mut self.lsp, &self.editors),
            Command::ShowHover => self.intel.hover_at_caret(&mut self.lsp, &self.editors),
            Command::GoToDefinition => {
                let ev = self.intel.definition(&mut self.lsp, &self.editors, None);
                self.intel_events(ev);
            }
            Command::FindReferences => {
                let ev = self.intel.references(&mut self.lsp, &self.editors);
                self.intel_events(ev);
            }
            Command::FormatDocument => self.format_active(),
            // F2 renames the file when the Files tree has focus (§4.32), else the symbol.
            Command::Rename if self.side_tab == 0 && self.focus_context(ctx) == When::Tree => {
                if let Some(f) = self.folder.as_mut() {
                    f.files.start_rename();
                }
            }
            Command::Rename => {
                let ev = self.intel.start_rename(ctx, &mut self.lsp, &self.editors);
                self.intel_events(ev);
            }
            Command::NewFile | Command::NewFolder => match self.folder.as_mut() {
                Some(f) => {
                    self.show_side = true;
                    self.side_tab = 0;
                    f.files.start_new(command == Command::NewFolder);
                }
                None => self.set_status("Open a folder first.", true),
            },
            Command::OpenFile => {
                let mut dialog = rfd::FileDialog::new().set_title("Open file");
                if let Some(f) = &self.folder {
                    dialog = dialog.set_directory(&f.root);
                }
                if let Some(p) = dialog.pick_file() {
                    // Files show only with a folder open: open the file's own folder first.
                    if self.folder.is_none()
                        && let Some(dir) = p.parent()
                    {
                        self.open_folder(dir.to_path_buf(), ctx);
                    }
                    self.open_file(&p);
                }
            }
            Command::SaveAs => {
                let Some(cur) = self.editors.active_path().map(Path::to_path_buf) else {
                    return;
                };
                let mut dialog = rfd::FileDialog::new()
                    .set_title("Save as")
                    .set_file_name(file_name(&cur));
                if let Some(dir) = cur.parent() {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(to) = dialog.save_file() {
                    match self.editors.save_as(&to) {
                        Ok(s) => {
                            self.files_changed(std::slice::from_ref(&to), Some(&to));
                            self.post(s);
                        }
                        Err(e) => self.set_status(e, true),
                    }
                }
            }
            Command::CloseOtherTabs => {
                if let Some(keep) = self.editors.active_path().map(Path::to_path_buf) {
                    let kept = self.editors.close_where(|_, b| b.path != keep);
                    self.report_kept(kept);
                }
            }
            Command::CloseAllTabs => {
                let kept = self.editors.close_where(|_, _| true);
                self.report_kept(kept);
            }
            Command::RenameFile => {
                if let Some(p) = self.editors.active_path().map(Path::to_path_buf) {
                    self.reveal_in_files(&p);
                    if let Some(f) = self.folder.as_mut() {
                        f.files.start_rename();
                    }
                }
            }
            Command::RevealInFiles => {
                if let Some(p) = self.editors.active_path().map(Path::to_path_buf) {
                    self.reveal_in_files(&p);
                }
            }
            Command::RevealInOs | Command::CopyPath | Command::CopyRelativePath => {
                if let Some(p) = self.editors.active_path().map(Path::to_path_buf) {
                    let a = match command {
                        Command::RevealInOs => FileAction::Reveal(p),
                        Command::CopyPath => FileAction::CopyPath(p),
                        _ => FileAction::CopyRelativePath(p),
                    };
                    self.file_action(a, ctx);
                }
            }
            Command::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
            Command::CodeActions => {
                let ev = self.intel.code_actions(&mut self.lsp, &self.editors);
                self.intel_events(ev);
            }
            // The code view does these as if their keys were pressed (§4.32). Paste asks the
            // OS for the clipboard: its text comes back as a paste event on the next frame.
            Command::Undo
            | Command::Redo
            | Command::Cut
            | Command::Copy
            | Command::Paste
            | Command::SelectAll
            | Command::ToggleBlockComment => {
                if let Some(b) = self
                    .editors
                    .active
                    .and_then(|i| self.editors.bufs.get_mut(i))
                {
                    let key = |key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::COMMAND,
                    };
                    match command {
                        Command::Paste => {
                            b.view.request_focus();
                            ctx.send_viewport_cmd(ViewportCommand::RequestPaste);
                        }
                        Command::Cut => b.view.queue(egui::Event::Cut),
                        Command::Copy => b.view.queue(egui::Event::Copy),
                        Command::Undo => b.view.queue(key(egui::Key::Z)),
                        Command::Redo => b.view.queue(key(egui::Key::Y)),
                        Command::ToggleBlockComment => b.view.queue_block_comment(),
                        _ => b.view.queue(key(egui::Key::A)),
                    }
                }
            }
            Command::FoldAll | Command::UnfoldAll => {
                if let Some(b) = self
                    .editors
                    .active
                    .and_then(|i| self.editors.bufs.get_mut(i))
                {
                    if command == Command::FoldAll {
                        b.view.fold_all(&mut b.text);
                    } else {
                        b.view.unfold_all(&b.text);
                    }
                }
            }
            Command::GoToSymbol => {
                self.palette.show(Mode::Symbols);
                self.intel.document_symbols(&mut self.lsp, &self.editors);
            }
            Command::GoToWorkspaceSymbol => {
                self.palette.show(Mode::WorkspaceSymbols);
                self.intel.symbols.clear();
                self.intel.symbols_gen += 1;
            }
            Command::TrustFolder => self.trust_folder(),
            Command::OpenSettings => {
                self.show_settings = !self.show_settings;
                if self.show_settings {
                    self.find_programs();
                    self.system_fonts.start(ctx);
                }
            }
            Command::OpenSettingsFile => {
                let p = self
                    .config
                    .as_ref()
                    .map(|c| c.join(settings::SETTINGS_FILE));
                self.open_config_file(p, settings::SETTINGS_TEMPLATE);
            }
            Command::OpenWorkspaceSettings => {
                let Some(root) = self.folder.as_ref().map(|f| f.root.clone()) else {
                    self.set_status("Open a folder first.", true);
                    return;
                };
                self.open_config_file(
                    Some(settings::workspace_file(&root)),
                    settings::SETTINGS_TEMPLATE,
                );
            }
            Command::OpenKeymap => {
                let p = self.config.as_ref().map(|c| c.join(settings::KEYMAP_FILE));
                self.open_config_file(p, settings::KEYMAP_TEMPLATE);
            }
        }
    }

    /// Quitting. With hot exit (the default, ADR 0007) it never asks: the session keeps the
    /// unsaved text for the next start. If that write fails, it asks as without hot exit. A
    /// window whose folder's session another window owns asks as without hot exit too.
    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let hot = self.hot_exit();
        if quit_asks(hot, self.quit_confirmed, self.editors.any_dirty()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask_quit(None);
            return;
        }
        if let Err(e) = self.save_session_now() {
            if hot && !self.quit_confirmed && self.editors.any_dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.ask_quit(Some(format!(
                    "unsaved edits can't be kept for next time ({e})"
                )));
                return;
            }
            self.log_text(Level::Error, format!("Couldn't save the session: {e}"));
        }
        // Quitting for real: the agent stops and its thread is written out whole.
        let ev = self.agent.shutdown();
        self.panel_events(ev);
        self.lsp.shutdown();
    }

    /// The quit sheet, after a cancelled close. Not over the conflict sheet: that one stays
    /// up alone, and the close waits until it is answered.
    fn ask_quit(&mut self, error: Option<String>) {
        if self.disk_conflict.is_some() {
            return;
        }
        self.sheet = Some(Sheet::Quit);
        self.sheet_error = error;
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let mut t = String::new();
        if self.editors.any_dirty() {
            t.push_str("● ");
        }
        if let Some(f) = &self.folder {
            if let Some(p) = self.editors.active_path() {
                t.push_str(&file_name(p));
                t.push_str(" — ");
            }
            t.push_str(&f.name);
            t.push_str(" — ");
        }
        t.push_str("Atoma Code");
        if t != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(t.clone()));
            self.title = t;
        }
    }

    /// The Discord card (ADR 0024): what is open now, while `[discord] presence` is on.
    fn tick_presence(&mut self) {
        let show = self.settings.discord;
        let card = show.presence.then(|| {
            let folder = self.folder.as_ref();
            let file = self.editors.active_path();
            crate::presence::Card {
                show,
                folder: folder.map(|f| f.name.clone()),
                file: file.map(|p| (file_name(p), crate::presence::language(p))),
                caret: self.caret,
                repository: folder.and_then(|f| f.git.remote.clone()),
            }
        });
        self.presence.set(card);
        while let Some(note) = self.presence.note() {
            self.log_text(Level::Info, note);
        }
    }

    // ------------------------------------------------------------------ panels

    fn status_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, theme::LINE_HAIRLINE()),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Folder chip (§4.3).
            let (label, color) = match &self.folder {
                Some(f) => (f.name.clone(), theme::TEXT_SECONDARY()),
                None => ("No folder".to_string(), theme::TEXT_MUTED()),
            };
            let tip = match &self.folder {
                Some(f) => format!("{}\nOpen another folder (Ctrl+O)", f.root.display()),
                None => "Open folder (Ctrl+O)".to_string(),
            };
            let style = ChipStyle {
                fill: Color32::TRANSPARENT,
                border: Color32::TRANSPARENT,
                text: color,
                hover_fill: Some(theme::BG_RAISED()),
            };
            if paint::chip(
                ui,
                20.0,
                style,
                ChipGlyph::Folder,
                &label,
                Sense::click(),
                None,
            )
            .on_hover_text(tip)
            .clicked()
            {
                self.pick_folder(ctx);
            }

            // The Restricted chip (§4.22, ADR 0007 amended 2026-11-15): there for as long as
            // the open folder isn't trusted, so the mode always shows.
            if self.folder.is_some() && !self.trusted {
                let style = ChipStyle {
                    fill: theme::WARN_WASH(),
                    border: theme::WARN_LINE(),
                    text: theme::WARN(),
                    hover_fill: Some(theme::BG_RAISED()),
                };
                let glyph = ChipGlyph::Dot(theme::WARN());
                let tip = "This folder isn't trusted. Until you trust it, Atoma Code runs none of \
                           its programs: no tasks, Run, Build, tests or debugger, no git, no \
                           agent checkpoints or worktrees, no language server that can run its \
                           code, and none of the programs or fonts its own settings file \
                           names.\nClick to decide.";
                if paint::chip(ui, 18.0, style, glyph, "Restricted", Sense::click(), None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.ask_trust = true;
                }
            }

            // Link chip (§4.4).
            let port = self.link.port();
            let status = self.link_status();
            let beam_t = self.connected_at.and_then(|t0| {
                let t = t0.elapsed().as_secs_f32() / BEAM_LAP;
                (t < 1.0).then_some(t)
            });
            if beam_t.is_some() {
                ctx.request_repaint();
            } else {
                self.connected_at = None;
            }
            let (style, glyph, text, tip, sense) =
                link_chip(&status, port, self.folder.as_ref().map(|f| f.name.as_str()));
            let beam = if matches!(status, LinkStatus::Connected { .. }) {
                beam_t
            } else {
                None
            };
            let r = paint::chip(ui, 18.0, style, glyph, &text, sense, beam).on_hover_text(tip);
            if matches!(status, LinkStatus::PortBusy) && r.clicked() {
                self.retrying = true;
                self.link.retry();
            }

            // The branch chip (ADR 0014 decision 7): the branch, how far it is from its
            // upstream, and a click to show Source control.
            if let Some(f) = &self.folder
                && f.git.ready()
                && !f.git.status.branch.is_empty()
            {
                let s = &f.git.status;
                let mut text = s.branch.clone();
                if s.ahead > 0 {
                    text.push_str(&format!(" ↑{}", s.ahead));
                }
                if s.behind > 0 {
                    text.push_str(&format!(" ↓{}", s.behind));
                }
                let style = ChipStyle {
                    fill: theme::BG_RAISED(),
                    border: theme::LINE_STRONG(),
                    text: theme::TEXT_SECONDARY(),
                    hover_fill: Some(theme::BG_PILL()),
                };
                let tip = match &s.upstream {
                    Some(u) => format!(
                        "Branch {} · tracking {u}\nClick to switch branch.",
                        s.branch
                    ),
                    None => format!("Branch {} · no upstream\nClick to switch branch.", s.branch),
                };
                let glyph = ChipGlyph::Dot(theme::TEXT_GUTTER());
                if paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.run(Command::SwitchBranch, ctx);
                }
            }
            // Language server chips (§4.28): a click shows the server's Output channel, or
            // restarts a server that stopped.
            for chip in self.lsp.chips() {
                let failed = matches!(chip.state, ServerState::Stopped | ServerState::NotFound);
                let (text, glyph, style) = if failed {
                    let what = if chip.state == ServerState::NotFound {
                        "not found"
                    } else {
                        "stopped"
                    };
                    (
                        format!("{} {what}", chip.label),
                        ChipGlyph::Dot(theme::ERROR()),
                        ChipStyle {
                            fill: theme::ERROR_WASH(),
                            border: theme::ERROR_LINE(),
                            text: theme::ERROR(),
                            hover_fill: Some(theme::BG_RAISED()),
                        },
                    )
                } else {
                    let busy = chip.progress.is_some()
                        || matches!(chip.state, ServerState::Starting | ServerState::Restarting);
                    (
                        chip.progress.clone().unwrap_or_else(|| chip.label.clone()),
                        if busy {
                            ChipGlyph::DottedRing
                        } else {
                            ChipGlyph::Dot(theme::ACCENT_DOT())
                        },
                        ChipStyle {
                            fill: theme::BG_RAISED(),
                            border: theme::LINE_STRONG(),
                            text: theme::TEXT_SECONDARY(),
                            hover_fill: Some(theme::BG_PILL()),
                        },
                    )
                };
                // A stopped server's reason (or fix) stays here after the status has gone.
                let why = match (&chip.failure, failed) {
                    (Some(f), true) => format!("\n{f}"),
                    _ => String::new(),
                };
                let tip = format!(
                    "{}{}{why}\n{}",
                    chip.command,
                    chip.version.map(|v| format!(" {v}")).unwrap_or_default(),
                    if failed {
                        "Click to restart it."
                    } else {
                        "Click to show its Output."
                    }
                );
                let r = paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip);
                if r.clicked() {
                    if failed {
                        for (name, label) in self.lsp.names() {
                            if label == chip.label {
                                self.lsp.restart(&name);
                            }
                        }
                    } else {
                        self.show_channel(&chip.label);
                    }
                }
            }
            // A known server that exited before it started, not for want of an install (a
            // bad config, say; user study item lang-10): said for the file on screen, with
            // its last words in its Output channel one click away.
            let couldnt = self
                .editors
                .active_path()
                .and_then(|p| self.lsp.couldnt_start(p))
                .map(|(s, last)| (s.label.clone(), last));
            if let Some((label, last)) = couldnt {
                let style = ChipStyle {
                    fill: theme::WARN_WASH(),
                    border: theme::WARN_LINE(),
                    text: theme::WARN(),
                    hover_fill: Some(theme::BG_RAISED()),
                };
                let glyph = ChipGlyph::Dot(theme::WARN());
                let text = format!("{label} couldn't start");
                let tip = match last {
                    Some(l) => format!(
                        "It exited before it started. It said: {l}\nClick to show its Output."
                    ),
                    None => {
                        "It exited before it started, and said nothing.\nClick to show its Output."
                            .to_owned()
                    }
                };
                if paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.show_channel(&label);
                }
            }
            // A known server that is not installed, for the file on screen (ADR 0020
            // decision 4, owner 2026-11-15): said here, with its install one click away.
            let missing = self
                .editors
                .active_path()
                .and_then(|p| self.lsp.missing(p))
                .map(|s| (s.name.clone(), s.label.clone()));
            if let Some((name, label)) = missing {
                let style = ChipStyle {
                    fill: theme::BG_RAISED(),
                    border: theme::LINE_STRONG(),
                    text: theme::TEXT_SECONDARY(),
                    hover_fill: Some(theme::BG_PILL()),
                };
                let glyph = ChipGlyph::Dot(theme::WARN());
                let text = server_chip_text(&label, false);
                let tip = "Tooltips for functions, completion and problems in this file come from \
                           this language server. Click to see how to install it.";
                if paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.install_offer = Some(name);
                }
            }
            // The Roblox definitions the built-in Luau has none of, one click away (ADR 0012
            // decision 9, amended 2026-11-16).
            let missing = self
                .editors
                .active_path()
                .is_some_and(|p| self.lsp.definitions_missing(p));
            let chip = roblox_chip(
                missing,
                self.not_roblox,
                self.definitions.is_some(),
                self.definitions_error.as_deref(),
            );
            if let Some((text, failed, tip)) = chip {
                let (dot, style) = if failed {
                    let style = ChipStyle {
                        fill: theme::ERROR_WASH(),
                        border: theme::ERROR_LINE(),
                        text: theme::ERROR(),
                        hover_fill: Some(theme::BG_RAISED()),
                    };
                    (theme::ERROR(), style)
                } else {
                    let style = ChipStyle {
                        fill: theme::BG_RAISED(),
                        border: theme::LINE_STRONG(),
                        text: theme::TEXT_SECONDARY(),
                        hover_fill: Some(theme::BG_PILL()),
                    };
                    (theme::WARN(), style)
                };
                let busy = self.definitions.is_some();
                let glyph = if busy {
                    ChipGlyph::DottedRing
                } else {
                    ChipGlyph::Dot(dot)
                };
                let r = paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip);
                if r.clicked() && !busy {
                    self.download_definitions(ctx);
                }
                r.context_menu(|ui| {
                    if ui.button("Not a Roblox project").clicked() {
                        self.not_roblox = true;
                    }
                });
            }
            // A known server that would run this folder's code, which isn't trusted (ADR 0007,
            // amended 2026-11-15): said here, with the trust question one click away.
            let waiting = self
                .editors
                .active_path()
                .and_then(|p| self.lsp.waiting(p))
                .map(|s| s.label.clone());
            if let Some(label) = waiting {
                let style = ChipStyle {
                    fill: theme::BG_RAISED(),
                    border: theme::LINE_STRONG(),
                    text: theme::TEXT_SECONDARY(),
                    hover_fill: Some(theme::BG_PILL()),
                };
                let glyph = ChipGlyph::Dot(theme::WARN());
                let text = server_chip_text(&label, true);
                let tip = "This language server can run the folder's own code (build scripts, \
                           its toolchain), so it starts once you trust the folder. Click to \
                           decide.";
                if paint::chip(ui, 18.0, style, glyph, &text, Sense::click(), None)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.ask_trust = true;
                }
            }

            ui.add_space(8.0);
            let caret = self.caret.filter(|_| self.editors.active.is_some());
            // Right to left: the panel toggles (§4.32), then Ln/Col, then the file's
            // indentation, line ending and encoding (§4.29).
            let doc = self
                .editors
                .active
                .and_then(|i| self.editors.bufs.get(i))
                .map(|b| &b.text);
            let facts = doc.map(|d| {
                let indent = match crate::editing::indent_unit(d.rope()) {
                    "\t" => "Tabs".to_owned(),
                    u => format!("Spaces: {}", u.len()),
                };
                let eol = if d.newline() == "\r\n" { "CRLF" } else { "LF" };
                let bom = d.rope().get_char(0) == Some('\u{feff}');
                let enc = if bom { "UTF-8 with BOM" } else { "UTF-8" };
                [enc.to_owned(), eol.to_owned(), indent]
            });
            // Message slot (§4.2). It ends where the right side starts: a long message is cut
            // with `…` (the whole of it on hover), not drawn under Ln/Col.
            if let Some((s, at)) = &self.status {
                let life = if s.error { ERROR_STATUS } else { INFO_STATUS };
                let age = at.elapsed();
                if age < life {
                    let c = if s.error {
                        theme::ERROR()
                    } else {
                        theme::TEXT_MUTED()
                    };
                    let font = theme::ui_font(theme::SMALL);
                    let width = |t: String| {
                        let g = ui.painter().layout_no_wrap(t, font.clone(), c);
                        g.size().x
                    };
                    // The toggles, then Ln/Col and the facts, as laid out below.
                    let mut right = 3.0 * 22.0 + 2.0 * 2.0 + 10.0;
                    if let Some((l, col)) = caret {
                        right += width(format!("Ln {l}, Col {col}")) + 8.0;
                        for f in facts.iter().flatten() {
                            right += width(f.clone()) + 12.0 + 2.0 * 8.0;
                        }
                    }
                    let room = (ui.available_width() - right - 16.0).max(0.0);
                    let text = RichText::new(&s.text).font(font).color(c);
                    ui.allocate_ui_with_layout(
                        vec2(room, ui.available_height()),
                        Layout::left_to_right(Align::Center),
                        |ui| ui.add(egui::Label::new(text).truncate()),
                    );
                    ctx.request_repaint_after(life - age);
                } else {
                    self.status = None;
                }
            }
            let mut toggle = None;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let toggles = [
                    (
                        paint::Icon::AgentPanel,
                        Command::ToggleAgentPanel,
                        self.show_agent,
                    ),
                    (
                        paint::Icon::BottomPanel,
                        Command::ToggleOutput,
                        self.show_output,
                    ),
                    (paint::Icon::SidePanel, Command::ToggleSide, self.show_side),
                ];
                for (glyph, command, on) in toggles {
                    let key = self
                        .keymap
                        .keys_for(command)
                        .map(|k| format!(" ({})", crate::commands::format_keys(ctx, k)))
                        .unwrap_or_default();
                    let tip = format!("{}{key}", crate::commands::entry(command).title);
                    let (id, r) = ui.allocate_space(vec2(22.0, 20.0));
                    if paint::icon_button(ui, r, id, glyph, &tip, on).clicked() {
                        toggle = Some(command);
                    }
                }
                ui.add_space(10.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                let small = |t: String| {
                    RichText::new(t)
                        .font(theme::ui_font(theme::SMALL))
                        .color(theme::TEXT_SECONDARY())
                };
                if let Some((l, c)) = caret {
                    ui.label(small(format!("Ln {l}, Col {c}")));
                    for f in facts.into_iter().flatten().rev() {
                        ui.add_space(12.0);
                        ui.label(small(f));
                    }
                }
            });
            if let Some(c) = toggle {
                self.run(c, ctx);
            }
        });
    }

    /// The side view that `side_tab` names. Its icon switch is in the header band (§4.5),
    /// so the panel starts with the view itself.
    fn side_panel(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.side_tab == EXT_VIEW {
            let busy = self.installing.is_some();
            let theme = self.colour_theme.as_ref();
            let action = self.ext_view.ui(
                ui,
                &self.extensions,
                &self.allowed_programs,
                theme,
                busy,
                &mut self.registry,
            );
            if let Some(action) = action {
                self.ext_action(action, ctx);
            }
            return;
        }
        let Some(folder) = self.folder.as_mut() else {
            let tab = self.side_tab;
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add_space((ui.available_height() * 0.38).max(24.0));
                paint::micro_label(ui, "No folder", theme::TEXT_MUTED());
                ui.add_space(8.0);
                let text = match tab {
                    0 => "Open a folder to browse its files.",
                    1 => "Open a folder to see its instance tree.",
                    _ => "Open a folder to search its files.",
                };
                ui.label(RichText::new(text).color(theme::TEXT_SECONDARY()));
                if tab == 0 {
                    ui.add_space(10.0);
                    if paint::pill(ui, "Open folder", PillKind::Outlined, PillSize::Inline)
                        .clicked()
                    {
                        self.pick_folder(ctx);
                    }
                }
            });
            return;
        };
        let active = self.editors.active_path().map(Path::to_path_buf);
        let editors = &self.editors;
        let mut file_action = None;
        let mut resolve = None;
        let open = match self.side_tab {
            0 => {
                let git = &folder.git;
                let mark = |p: &Path| {
                    git.change_at(p)
                        .map(|c| (c.letter(), crate::git::letter_colour(c.letter())))
                };
                file_action =
                    folder
                        .files
                        .ui(ui, active.as_deref(), &|p| editors.is_dirty(p), &mark);
                None
            }
            1 => folder.instances.ui(ui, active.as_deref()),
            SEARCH_VIEW => {
                let root = folder.root.clone();
                let action = folder.search.ui(ui, &root, &|| editors.dirty_texts());
                self.search_action(action);
                None
            }
            _ => {
                let root = folder
                    .git
                    .root
                    .clone()
                    .unwrap_or_else(|| folder.root.clone());
                match folder.scm.ui(ui, &folder.git, &root) {
                    Some(crate::scm::ScmAction::Open(p)) => Some(p),
                    Some(crate::scm::ScmAction::Stage(paths)) => {
                        folder.git.stage(paths);
                        None
                    }
                    Some(crate::scm::ScmAction::Unstage(paths)) => {
                        folder.git.unstage(paths);
                        None
                    }
                    Some(crate::scm::ScmAction::Commit { message, amend }) => {
                        folder.git.commit(message, amend);
                        None
                    }
                    Some(crate::scm::ScmAction::Trust) => {
                        self.ask_trust = true;
                        None
                    }
                    Some(crate::scm::ScmAction::Step(op, crate::git::Step::Continue)) => {
                        folder.git.step(op, crate::git::Step::Continue);
                        None
                    }
                    Some(crate::scm::ScmAction::Step(op, step)) => {
                        self.confirm_git = Some(GitAsk::Step(op, step));
                        None
                    }
                    Some(crate::scm::ScmAction::Resolve(path)) => {
                        resolve = Some(path);
                        None
                    }
                    Some(crate::scm::ScmAction::LongPaths) => {
                        self.confirm_git = Some(GitAsk::LongPaths);
                        None
                    }
                    None => None,
                }
            }
        };
        if let Some(path) = resolve {
            self.resolve_conflict(path);
        }
        if let Some(p) = open {
            self.open_file(&p);
        }
        if let Some(a) = file_action {
            self.file_action(a, ctx);
        }
    }

    /// Does what the Files tree asked (§4.32), keeps open tabs on their files, and reports
    /// in the status bar.
    fn file_action(&mut self, a: FileAction, ctx: &egui::Context) {
        let name = |p: &Path| file_name(p);
        match a {
            FileAction::Open(p) => self.open_file(&p),
            FileAction::Create { dir, name, folder } => {
                let made = if folder {
                    fileops::create_folder(&dir, &name)
                } else {
                    fileops::create_file(&dir, &name)
                };
                match made {
                    Ok(p) => {
                        self.files_changed(std::slice::from_ref(&p), Some(&p));
                        if !folder {
                            self.open_file(&p);
                            self.editors.focus_code();
                        }
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            FileAction::Rename { from, name: to } => match fileops::rename(&from, &to) {
                Ok(new) => {
                    self.editors.path_moved(&from, &new);
                    self.files_changed(&[from, new.clone()], Some(&new));
                    self.set_status(format!("Renamed to {to}"), false);
                }
                Err(e) => self.set_status(e, true),
            },
            FileAction::Move { from, to } => {
                if from.parent() == Some(to.as_path()) || from == to {
                    return;
                }
                match fileops::move_into(&from, &to) {
                    Ok(new) => {
                        self.editors.path_moved(&from, &new);
                        self.files_changed(&[from.clone(), new.clone()], Some(&new));
                        self.set_status(format!("Moved {} to {}", name(&from), name(&to)), false);
                    }
                    Err(e) => self.set_status(e, true),
                }
            }
            FileAction::Copy { from, to } => match fileops::copy_into(&from, &to) {
                Ok(new) => {
                    self.files_changed(std::slice::from_ref(&new), Some(&new));
                    self.set_status(format!("Copied to {}", name(&new)), false);
                }
                Err(e) => self.set_status(e, true),
            },
            FileAction::Delete(p) => self.confirm_delete = Some(p),
            FileAction::Reveal(p) => {
                if let Err(e) = fileops::reveal(&p) {
                    self.set_status(e, true);
                }
            }
            FileAction::CopyPath(p) => {
                ctx.copy_text(p.display().to_string());
                self.set_status("Copied the path", false);
            }
            FileAction::CopyRelativePath(p) => {
                let root = self.folder.as_ref().map(|f| f.root.clone());
                let rel = root
                    .as_deref()
                    .and_then(|r| p.strip_prefix(r).ok())
                    .unwrap_or(&p);
                ctx.copy_text(rel.display().to_string());
                self.set_status("Copied the relative path", false);
            }
            FileAction::Terminal(dir) => {
                self.show_output = true;
                self.tabs.selected = output::TAB_TERMINAL;
                match self.terminals.open(Some(&dir), ctx) {
                    Ok(()) => self.terminals.focus(),
                    Err(e) => self.set_status(e, true),
                }
            }
        }
    }

    /// The tree reads these paths again now, rather than when the watcher reports them, and
    /// shows `show`. Every caller is a change the user made (the Files tree, Save as), so a
    /// running agent turn doesn't claim these paths (ADR 0016, amended 2026-11-16).
    fn files_changed(&mut self, paths: &[PathBuf], show: Option<&Path>) {
        for p in paths {
            self.editors.user_wrote(p);
        }
        if let Some(f) = self.folder.as_mut() {
            f.files.on_changed(paths);
            if let Some(p) = show {
                f.files.reveal(p);
            }
        }
    }

    /// `Trust this folder` (ADR 0007): adds the open folder to the trust list.
    fn trust_folder(&mut self) {
        let Some(f) = &self.folder else {
            self.set_status("Open a folder first.", true);
            return;
        };
        let (name, root) = (f.name.clone(), f.root.clone());
        match self.config.as_deref().map(|c| settings::trust(c, &root)) {
            Some(Ok(())) => {
                self.reload_settings();
                self.set_status(
                    format!(
                        "Trusted {name}: git and its language servers are on, and its [lsp], \
                         [agents], [terminal] and font settings apply."
                    ),
                    false,
                );
            }
            Some(Err(e)) => self.set_status(format!("Couldn't trust {name}: {e}"), true),
            None => self.set_status("There is no settings folder on this system.", true),
        }
    }

    /// The trust question (§4.22). It opens with a folder the user was never asked about,
    /// and when something that runs the folder's programs is tried before it is trusted.
    /// Enter doesn't answer it: trust is given with a click, or with the button in focus.
    fn trust_sheet_ui(&mut self, ctx: &egui::Context) {
        if !self.ask_trust {
            return;
        }
        let Some(f) = &self.folder else {
            self.ask_trust = false;
            return;
        };
        if self.trusted {
            self.ask_trust = false;
            return;
        }
        let (name, root) = (f.name.clone(), f.root.clone());
        let title = format!("Do you trust {name}?");
        let body = "Until you trust a folder, Atoma Code runs none of its programs: no tasks, \
                    Run, Build, tests or debugger; no git, since a repository's own settings \
                    can name programs git runs; no agent checkpoints or worktree threads; no \
                    language server that can run the folder's code, such as rust-analyzer, \
                    gopls or clangd; none of the language servers, formatter, agents, shell or \
                    fonts its own settings file names. Trust it only if you know where it came \
                    from. You can read and edit its files either way.";
        let answer = sheet(
            ctx,
            "trust-sheet",
            "Trust",
            &title,
            body,
            ("Trust this folder", "Not now"),
            false,
        );
        match answer {
            Some(true) => {
                self.ask_trust = false;
                self.trust_folder();
            }
            Some(false) => {
                self.ask_trust = false;
                // Not asked again when this folder opens; trying to run something asks.
                if let Some(Err(e)) = self
                    .config
                    .as_deref()
                    .map(|c| settings::set_trust_asked(c, &root))
                {
                    self.log_text(Level::Error, format!("Couldn't save the trust list: {e}"));
                }
                self.set_status(
                    format!(
                        "{name} is not trusted: its programs and git don't run. Click Restricted \
                         in the status bar to trust it."
                    ),
                    false,
                );
            }
            None => {}
        }
    }

    /// The offer to install a missing known language server (§4.28): its install command
    /// runs in a terminal tab once the user confirms. AtomaCode itself downloads nothing.
    /// The commands are those of AtomaCode's own list; an installed extension's are not used.
    fn install_sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(name) = self.install_offer.clone() else {
            self.install_words = None;
            return;
        };
        if self.install_words.as_ref().is_none_or(|(n, ..)| *n != name) {
            let offer = self.install_offer_of(&name);
            let words = install_words(&offer, &|t| crate::proc::find(t).is_some(), &|| {
                crate::tasks::python_found()
            });
            let title = format!("Install the {} language server?", offer.label);
            self.install_words = Some((name.clone(), title, words));
        }
        let Some((_, title, words)) = &self.install_words else {
            return;
        };
        let buttons: Vec<(&str, PillKind)> = words
            .buttons
            .iter()
            .enumerate()
            .map(|(i, (b, _))| {
                let kind = if i == 0 && words.buttons.len() > 1 {
                    PillKind::Primary
                } else {
                    PillKind::Ghost
                };
                (b.as_str(), kind)
            })
            .collect();
        let mut picked = choice_sheet(
            ctx,
            "install-sheet",
            "Language server",
            (title, &words.body),
            &buttons,
            |_| {},
        );
        // Enter runs the install when it can run; it opens no page.
        if matches!(words.buttons.first(), Some((_, InstallChoice::Run(_))))
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            picked = picked.or(Some(0));
        }
        let Some(choice) = picked
            .and_then(|i| words.buttons.get(i))
            .map(|(_, c)| c.clone())
        else {
            return;
        };
        let (command, pip) = match choice {
            InstallChoice::Open(url) => {
                ctx.open_url(egui::OpenUrl::new_tab(url));
                return;
            }
            InstallChoice::LookAgain => {
                self.start_path_refresh(ctx, true);
                return;
            }
            InstallChoice::Cancel => {
                self.install_offer = None;
                return;
            }
            InstallChoice::Run(command) => (command, None),
            InstallChoice::Pip(python, command) => (command, Some(python)),
        };
        let offer = self.install_offer_of(&name);
        let label = offer.label.clone();
        self.install_offer = None;
        self.show_output = true;
        self.tabs.selected = output::TAB_TERMINAL;
        let cwd = self.terminal_dir();
        match self.terminals.run_line(cwd.as_deref(), &command) {
            Ok(()) => {
                self.terminals.focus();
                let now = Instant::now();
                self.install_watch = Some((now, now));
                self.pip_watch = pip.map(|python| PipWatch::ask(python, offer.program, ctx));
                self.set_status(
                    format!(
                        "Installing the {label} language server in the terminal. It starts by itself when that is done."
                    ),
                    false,
                );
            }
            Err(e) => self.set_status(e, true),
        }
    }

    /// Shows the Output channel of the program named `label` (a language server's label).
    fn show_channel(&mut self, label: &str) {
        self.show_output = true;
        self.tabs.selected = output::TAB_OUTPUT;
        if let Some(i) = self.program_logs.iter().position(|o| o.name == label) {
            self.channel = i + 2;
        }
    }

    /// What the install sheet needs of the known server `name`: AtomaCode's own entry for it.
    fn install_offer_of(&self, name: &str) -> InstallOffer {
        let known = self.extensions.iter().filter(|e| e.builtin);
        match known.flat_map(|e| &e.programs).find(|p| p.name == name) {
            Some(p) => InstallOffer {
                name: p.name.clone(),
                label: p.label.clone(),
                program: p.command.clone(),
                command: p.install.clone(),
                help: p.install_help.clone(),
            },
            None => InstallOffer {
                name: name.to_owned(),
                label: name.to_owned(),
                program: name.to_owned(),
                command: None,
                help: None,
            },
        }
    }

    /// While an install runs in a terminal, looks for the missing servers' programs every
    /// few seconds ([`App::finish_look`] starts the ones that have arrived), reading `PATH`
    /// again first: each time on Windows (two `reg export` runs), at most every 30 seconds
    /// elsewhere (a login shell each time). Gives up after 20 minutes.
    fn watch_install(&mut self, ctx: &egui::Context) {
        const EVERY: Duration = Duration::from_secs(3);
        const REFRESH_EVERY: Duration = Duration::from_secs(if cfg!(windows) { 3 } else { 30 });
        let Some((since, last)) = self.install_watch else {
            return;
        };
        if since.elapsed() > Duration::from_secs(20 * 60) {
            self.install_watch = None;
            if let Some(pip) = self.pip_watch.take() {
                self.set_status(pip.given_up(), false);
            }
            return;
        }
        ctx.request_repaint_after(EVERY);
        if last.elapsed() < EVERY {
            return;
        }
        self.install_watch = Some((since, Instant::now()));
        if self.path_refresh.recent(REFRESH_EVERY) {
            self.finish_look(false);
        } else {
            self.start_path_refresh(ctx, false);
        }
    }

    /// Reads the user's `PATH` again on its own thread (`proc::refresh_path`), unless a read
    /// is already running; [`App::poll_path_refresh`] takes the result. `by_hand`: Look again
    /// asked for it, so the result is said.
    fn start_path_refresh(&mut self, ctx: &egui::Context, by_hand: bool) {
        let ctx = ctx.clone();
        self.path_refresh.start(by_hand, move || {
            crate::proc::refresh_path_in_background(Some(ctx))
        });
    }

    /// Each frame: when the window gets the focus back (from an installer, say), reads
    /// `PATH` again, at most every 30 seconds; and takes in a finished read: the missing
    /// servers found now start, and a Look again on the install sheet says what it found.
    fn poll_path_refresh(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let (was, last) = self.path_focus;
        let due = last.is_none_or(|t| t.elapsed() > Duration::from_secs(30));
        if focused && !was && due {
            self.path_focus.1 = Some(Instant::now());
            self.start_path_refresh(ctx, false);
        }
        self.path_focus.0 = focused;
        if let Some(by_hand) = self.path_refresh.finished() {
            self.finish_look(by_hand);
        }
    }

    /// Looks for the missing servers' programs (after a `PATH` refresh or not): the ones
    /// found start, the install sheet closes when its server is one, and its words are
    /// worked out again. A pip install's Scripts folder goes on `PATH` first once the
    /// server is in it.
    fn finish_look(&mut self, by_hand: bool) {
        self.install_words = None;
        let outside = self.pip_watch.as_mut().and_then(|w| w.look());
        let found = self.lsp.look_again();
        let offer = self
            .install_offer
            .as_deref()
            .map(|n| self.install_offer_of(n));
        let next = after_look(offer.as_ref(), &found, by_hand, outside.as_deref(), &|t| {
            crate::proc::find(t).is_some()
        });
        if !found.is_empty() {
            self.install_watch = None;
            self.pip_watch = None;
        }
        if next.close_sheet {
            self.install_offer = None;
        }
        if let Some(status) = next.status {
            self.set_status(status, false);
        }
    }

    /// The Delete confirmation (§4.32): the file or folder goes to the Recycle Bin. Clean
    /// tabs of it close; unsaved ones stay open with DELETED ON DISK.
    fn confirm_delete_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.confirm_delete.clone() else {
            return;
        };
        let what = if p.is_dir() { "folder" } else { "file" };
        let title = format!("Delete {}?", file_name(&p));
        let body = format!("The {what} goes to the {BIN}, where you can restore it.");
        if let Some(yes) = confirm_sheet(
            ctx,
            "delete-sheet",
            "Delete",
            &title,
            &body,
            &format!("Move to {BIN}"),
        ) {
            self.confirm_delete = None;
            if !yes {
                return;
            }
            match fileops::trash(std::slice::from_ref(&p)) {
                Ok(()) => {
                    self.editors.close_where(|_, b| b.path.starts_with(&p));
                    self.files_changed(std::slice::from_ref(&p), None);
                    self.set_status(format!("Moved {} to the {BIN}", file_name(&p)), false);
                }
                Err(e) => self.set_status(e, true),
            }
        }
    }

    /// What a tab's right-click menu asked for (§4.32).
    fn tab_menu(&mut self, i: usize, m: TabMenu, ctx: &egui::Context) {
        let Some(path) = self.editors.bufs.get(i).map(|b| b.path.clone()) else {
            return;
        };
        let kept = match m {
            TabMenu::Close => return,
            TabMenu::CloseOthers => self.editors.close_where(|_, b| b.path != path),
            TabMenu::CloseRight => self.editors.close_where(|j, _| j > i),
            TabMenu::CloseAll => self.editors.close_where(|_, _| true),
            TabMenu::CopyPath => return self.file_action(FileAction::CopyPath(path), ctx),
            TabMenu::CopyRelativePath => {
                return self.file_action(FileAction::CopyRelativePath(path), ctx);
            }
            TabMenu::RevealInTree => return self.reveal_in_files(&path),
            TabMenu::Reveal => return self.file_action(FileAction::Reveal(path), ctx),
        };
        self.report_kept(kept);
    }

    fn report_kept(&mut self, kept: usize) {
        match kept {
            0 => {}
            1 => self.set_status("1 tab with unsaved changes stayed open.", false),
            n => self.set_status(format!("{n} tabs with unsaved changes stayed open."), false),
        }
    }

    /// Shows `path` in the Files tree.
    fn reveal_in_files(&mut self, path: &Path) {
        if let Some(f) = self.folder.as_mut() {
            self.show_side = true;
            self.side_tab = 0;
            f.files.reveal(path);
        }
    }

    fn search_action(&mut self, action: Option<SearchAction>) {
        match action {
            Some(SearchAction::Open {
                path,
                line,
                col,
                len,
            }) => {
                self.editors.nav_mark();
                if let Err(e) = self.editors.select_at(&path, line, col, len) {
                    self.set_status(e, true);
                }
            }
            Some(SearchAction::ReplaceAll) => {
                let Some(f) = &self.folder else { return };
                let (m, files, matches, capped) = f.search.replace_plan();
                if m.is_none() || matches == 0 {
                    self.set_status("Nothing to replace", false);
                } else if capped {
                    self.set_status(
                        "Too many results to replace at once. Narrow the search.",
                        true,
                    );
                } else {
                    self.confirm_replace = Some((matches, files.len()));
                }
            }
            None => {}
        }
    }

    /// Replace all, confirmed (§4.23).
    fn replace_all(&mut self) {
        let Some(f) = self.folder.as_mut() else {
            return;
        };
        let (Some(m), files, _, _) = f.search.replace_plan() else {
            return;
        };
        let with = f.search.replacement.clone();
        let (n, changed, errors) =
            crate::search::replace_in_files(&mut self.editors, &files, &m, &with);
        if let Some(f) = self.folder.as_mut() {
            f.search.refresh();
        }
        match errors.first() {
            Some(e) => self.set_status(format!("Couldn't replace in {e}"), true),
            None => self.set_status(
                format!(
                    "Replaced {n} {} in {changed} {}",
                    if n == 1 { "match" } else { "matches" },
                    if changed == 1 { "file" } else { "files" }
                ),
                false,
            ),
        }
    }

    /// Does what the Extensions view or an extension's page asked for.
    fn ext_action(&mut self, action: crate::ext_ui::Action, ctx: &egui::Context) {
        use crate::ext_page::{Page, Source};
        use crate::ext_ui::Action;
        match action {
            Action::Allow(id, on) => self.allow_programs(&id, on),
            Action::UseTheme(choice) => self.use_theme(choice),
            Action::InstallVsix => self.install_vsix(ctx),
            Action::Uninstall(folder) => {
                // Its page goes with it, when the page was read from that folder.
                let shown = self.extensions.iter().find(|e| e.dir == folder);
                let shown = shown
                    .zip(self.ext_page.as_ref())
                    .is_some_and(|(e, p)| p.id() == e.id);
                self.uninstall_extension(&folder);
                if shown {
                    self.ext_page = None;
                }
            }
            Action::Search(query) => self.registry.search(&query),
            Action::Install(found) => match self.state.as_deref().map(crate::ext::dir) {
                Some(dir) => {
                    self.registry.install(&found, &dir);
                    self.ext_view.start_install(found.id());
                    self.set_status(format!("Installing {}…", found.id()), false);
                }
                None => self.set_status("There is no state folder on this system.", true),
            },
            Action::Show(Source::Installed(e)) => {
                self.help = None;
                self.ext_page = Some(Page::installed(&e));
            }
            Action::Show(Source::Found(found)) => {
                self.registry.page(&found);
                self.help = None;
                self.ext_page = Some(Page::found(found));
            }
            Action::ClosePage => self.ext_page = None,
        }
    }

    /// Shows a help page (§4.32) in the place of the code, instead of an extension's page.
    fn show_help(&mut self, doc: crate::help::Doc) {
        self.ext_page = None;
        if self.help.as_ref().is_none_or(|p| p.doc() != doc) {
            self.help = Some(crate::help::Page::new(doc));
        }
    }

    fn central(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // Another tab made the active one (Ctrl+Tab, a new file, a tab closed) closes a page
        // over the code, which would hide it.
        let tab = self.editors.active;
        if std::mem::replace(&mut self.page_tab, tab) != tab {
            self.help = None;
            self.ext_page = None;
        }
        // A help page (§4.32) takes the place of the code, with or without a folder.
        if let Some(page) = &mut self.help {
            self.caret = None;
            if page.ui(ui) {
                self.help = None;
            }
            return;
        }
        // An extension's page (§4.33) takes the place of the code, with or without a folder.
        if let Some(page) = &mut self.ext_page {
            self.caret = None;
            let action = page.ui(
                ui,
                &self.extensions,
                &self.allowed_programs,
                self.colour_theme.as_ref(),
                self.ext_view.installing(),
                &mut self.registry,
            );
            if let Some(action) = action {
                self.ext_action(action, ctx);
            }
            return;
        }
        if self.folder.is_none() {
            self.hero(ui, ctx, true);
            return;
        }
        if let Some(idx) = self.editors.tab_strip_ui(ui) {
            self.sheet = Some(Sheet::CloseTab(idx));
            self.sheet_error = None;
        }
        if let Some((i, m)) = self.editors.tab_menu.take() {
            self.tab_menu(i, m, ctx);
        }
        if let Some(s) = self.editors.banner_ui(ui) {
            self.post(s);
        }
        if let Some(s) = self.editors.find_ui(ui) {
            self.post(s);
        }
        if self.editors.active.is_some() {
            self.caret = self.editors.code_ui(ui);
        } else {
            self.caret = None;
            self.hero(ui, ctx, false);
        }
    }

    /// The header band (ADR 0015): the mark and wordmark over the side panel's width, the
    /// frame's top edge stepping down in the poster's folder-tab notch, and the command
    /// field, which opens the palette.
    fn header(&mut self, ui: &mut Ui) {
        use egui::{Rect, Shape, StrokeKind, pos2};
        const NOTCH: f32 = 14.0;
        let rect = ui.max_rect();
        let x0 = rect.left() + if self.show_side { self.side_w } else { 220.0 };
        let p = ui.painter().clone();
        // Outside the sheet: the strip above the frame line, right of the notch.
        p.add(Shape::convex_polygon(
            vec![
                pos2(x0, rect.top()),
                pos2(rect.right(), rect.top()),
                pos2(rect.right(), rect.top() + NOTCH),
                pos2(x0 + NOTCH, rect.top() + NOTCH),
            ],
            theme::BG_TRACK(),
            Stroke::NONE,
        ));
        p.add(Shape::line(
            vec![
                pos2(rect.left(), rect.top() + 0.5),
                pos2(x0, rect.top() + 0.5),
                pos2(x0 + NOTCH, rect.top() + NOTCH + 0.5),
                pos2(rect.right(), rect.top() + NOTCH + 0.5),
            ],
            Stroke::new(1.0, theme::LINE_HANDLE()),
        ));
        p.hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, theme::LINE_STRONG()),
        );

        let m = 26.0;
        let mark = Rect::from_min_size(
            pos2(rect.left() + 12.0, rect.center().y - m / 2.0),
            vec2(m, m),
        );
        paint::paint_mark(ui, mark);
        // The side views' icon switch (§4.5), where the wordmark was (owner, 2026-11-14): it
        // is in reach with the side panel hidden too.
        let track = Rect::from_min_max(
            pos2(mark.right() + 12.0, rect.center().y - 13.0),
            pos2(x0 - 10.0, rect.center().y + 13.0),
        );
        let before = self.side_tab;
        let switch = ui
            .scope_builder(egui::UiBuilder::new().max_rect(track), |ui| {
                paint::segmented(
                    ui,
                    Id::unique("side-switch"),
                    &SIDE_VIEWS,
                    &mut self.side_tab,
                    self.show_side,
                )
            })
            .inner;
        if switch.clicked() {
            // The icon of the view on screen hides the panel; any other click shows it.
            self.show_side = !(self.show_side && self.side_tab == before);
        } else if switch.changed() {
            self.show_side = true;
        }

        let band = Rect::from_min_max(
            pos2(x0 + NOTCH + 12.0, rect.top() + NOTCH + 1.0),
            pos2(rect.right() - 12.0, rect.bottom() - 1.0),
        );
        // The Agent button (§4.32), at the right end: opens and closes the agent panel.
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(band)
                .layout(Layout::right_to_left(Align::Center)),
        );
        // Settings (ADR 0023), at the far right: opens and closes the Settings window, lit
        // while it is open.
        let kind = if self.show_settings {
            PillKind::Primary
        } else {
            PillKind::Outlined
        };
        let key = self
            .keymap
            .keys_for(Command::OpenSettings)
            .map(|k| format!(" ({})", crate::commands::format_keys(ui.ctx(), k)))
            .unwrap_or_default();
        let settings = paint::pill(&mut right, "Settings", kind, PillSize::Inline)
            .on_hover_text(format!("Every setting, in a window of its own{key}"));
        if settings.clicked() {
            self.run(Command::OpenSettings, &ui.ctx().clone());
        }
        let kind = if self.show_agent {
            PillKind::Primary
        } else {
            PillKind::Outlined
        };
        let key = self
            .keymap
            .keys_for(Command::ToggleAgentPanel)
            .map(|k| format!(" ({})", crate::commands::format_keys(ui.ctx(), k)))
            .unwrap_or_default();
        let agent = paint::pill(&mut right, "Agent", kind, PillSize::Inline)
            .on_hover_text(format!("Talk to an agent: Claude, Codex, Gemini{key}"));
        if agent.clicked() {
            self.run(Command::ToggleAgentPanel, &ui.ctx().clone());
        }
        // Run and Build (ADR 0021 decision 2), left of it: one click, no task file needed.
        let mut left = agent.rect.left();
        for (label, command, hint) in [
            ("Run", Command::Run, "Run the project, or the open file"),
            ("Build", Command::RunBuildTask, "Run the build task"),
        ] {
            let key = self
                .keymap
                .keys_for(command)
                .map(|k| format!(" ({})", crate::commands::format_keys(ui.ctx(), k)))
                .unwrap_or_default();
            let pill = paint::pill(&mut right, label, PillKind::Outlined, PillSize::Inline)
                .on_hover_text(format!("{hint}{key}"));
            left = pill.rect.left();
            if pill.clicked() {
                self.run(command, &ui.ctx().clone());
            }
        }
        // The menu bar (§4.32), right of the notch.
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(band.min, pos2(left - 16.0, band.max.y)))
                .layout(Layout::left_to_right(Align::Center)),
        );
        let mut picked = None;
        // The bar's own rect spans the row: the last title's right edge is where it ends.
        let mut menus_right = band.left();
        egui::MenuBar::new().ui(&mut bar, |ui| {
            for (title, items) in crate::commands::MENUS {
                let r = ui.menu_button(*title, |ui| {
                    for item in *items {
                        let Some(c) = item else {
                            ui.separator();
                            continue;
                        };
                        let mut b = egui::Button::new(crate::commands::entry(*c).title);
                        if let Some(k) = self.keymap.keys_for(*c) {
                            b = b.shortcut_text(crate::commands::format_keys(ui.ctx(), k));
                        }
                        if ui.add(b).clicked() {
                            picked = Some(*c);
                        }
                    }
                });
                menus_right = r.response.rect.right();
            }
        });
        if let Some(c) = picked {
            self.run(c, &ui.ctx().clone());
        }
        // The command field, after the menus.
        let start = menus_right + 16.0;
        let w = (left - 16.0 - start).clamp(0.0, 460.0);
        let field = Rect::from_min_size(
            pos2(
                start,
                rect.top() + NOTCH + (rect.height() - NOTCH - 24.0) / 2.0,
            ),
            vec2(w, 24.0),
        );
        if w < 140.0 {
            // A narrow window: the menus (View > Show all commands) still reach the palette.
            return;
        }
        let resp = ui
            .interact(field, Id::unique("head-command"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let border = if resp.hovered() {
            theme::LINE_HANDLE()
        } else {
            theme::LINE_STRONG()
        };
        p.rect_filled(field, 0.0, theme::BG_SURFACE());
        p.rect_stroke(field, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
        paint::view_glyph(
            &p,
            pos2(field.left() + 14.0, field.center().y),
            ViewGlyph::Search,
            theme::TEXT_MUTED(),
        );
        p.text(
            pos2(field.left() + 28.0, field.center().y),
            Align2::LEFT_CENTER,
            "Search commands",
            theme::ui_font(theme::SMALL),
            theme::TEXT_MUTED(),
        );
        let keys = ui.fonts_mut(|f| {
            f.layout_job(paint::micro_job(
                "Ctrl Shift P",
                theme::TEXT_MUTED(),
                theme::MICRO_TRACKING,
            ))
        });
        p.galley(
            pos2(
                field.right() - 9.0 - keys.size().x,
                field.center().y - keys.size().y / 2.0,
            ),
            keys,
            theme::TEXT_MUTED(),
        );
        if resp.clicked() {
            self.palette.show(Mode::Commands);
        }
    }

    /// The empty-state heroes (§4.17, ADR 0015): the chrome mark over the text; `big` (no
    /// folder) adds the wordmark and the Open folder button.
    fn hero(&mut self, ui: &mut Ui, ctx: &egui::Context, big: bool) {
        let avail = ui.available_rect_before_wrap();
        let (mark, content_h) = if big { (96.0, 362.0) } else { (64.0, 242.0) };
        let top = avail.top() + ((avail.height() - content_h) * 0.5).max(16.0);
        let mark_rect = egui::Rect::from_center_size(
            egui::pos2(avail.center().x, top + mark / 2.0),
            egui::vec2(mark, mark),
        );
        paint::paint_mark(ui, mark_rect);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(avail.left(), mark_rect.bottom() + 16.0),
                    avail.max,
                ))
                .layout(Layout::top_down(Align::Center)),
        );
        let ui = &mut child;
        let (title, body) = match (&self.folder, big) {
            (Some(f), false) => {
                paint::micro_label(ui, &f.name, theme::TEXT_MUTED());
                ui.add_space(10.0);
                (
                    "Nothing open",
                    "Open a file from Files or a script from Instances.",
                )
            }
            _ => {
                ui.label(
                    RichText::new("Atoma Code")
                        .font(theme::display(34.0))
                        .color(theme::TEXT_PRIMARY()),
                );
                ui.add_space(10.0);
                (
                    "Open a folder to start",
                    "Edit the Luau files in a project folder and watch rustudio's Output live.",
                )
            }
        };
        ui.label(
            RichText::new(title)
                .font(theme::semibold(20.0))
                .color(theme::TEXT_PRIMARY()),
        );
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.set_max_width(360.0);
            ui.add(egui::Label::new(RichText::new(body).color(theme::TEXT_SECONDARY())).wrap());
        });
        if !big {
            // §4.32: the first things to do in a folder, as buttons.
            ui.add_space(16.0);
            let mut picked = None;
            let buttons = [
                ("New file", Command::NewFile),
                ("Open file", Command::OpenFile),
                ("Go to file", Command::GoToFile),
            ];
            // Centred: measure the row, then lay it out from its left edge.
            let w: f32 = buttons
                .iter()
                .map(|(l, _)| {
                    let g = ui.fonts_mut(|f| {
                        f.layout_job(paint::micro_job(
                            l,
                            Color32::PLACEHOLDER,
                            theme::MICRO_TRACKING,
                        ))
                    });
                    g.size().x + 22.0
                })
                .sum::<f32>()
                + 8.0 * (buttons.len() - 1) as f32;
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - w) / 2.0).max(0.0));
                ui.spacing_mut().item_spacing.x = 8.0;
                for (label, command) in buttons {
                    let key = self
                        .keymap
                        .keys_for(command)
                        .map(|k| crate::commands::format_keys(ctx, k));
                    let r = paint::pill(ui, label, PillKind::Outlined, PillSize::Inline);
                    let r = match key {
                        Some(k) => r.on_hover_text(k),
                        None => r,
                    };
                    if r.clicked() {
                        picked = Some(command);
                    }
                }
            });
            if let Some(c) = picked {
                self.run(c, ctx);
            }
        }
        if big {
            ui.add_space(20.0);
            if paint::hero_pill(ui, Id::unique("hero-open"), "Open folder").clicked() {
                self.pick_folder(ctx);
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("Ctrl+O")
                    .font(theme::ui_font(theme::CAPTION))
                    .color(theme::TEXT_MUTED()),
            );
        }
        // Help for someone new (user study item help-01), in both heroes.
        ui.add_space(16.0);
        let link = ui
            .link(RichText::new("Getting started").color(theme::LINK()))
            .on_hover_text("How to open a folder, run your code and get help");
        if link.clicked() {
            self.run(Command::HelpGettingStarted, ctx);
        }
    }

    // ------------------------------------------------------------------ sheet

    /// The Replace all confirmation (§4.23), in the unsaved-changes sheet's frame. Enter
    /// replaces, Esc cancels.
    fn confirm_replace_ui(&mut self, ctx: &egui::Context) {
        let Some((matches, files)) = self.confirm_replace else {
            return;
        };
        let plural =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let title = format!(
            "Replace {} in {}?",
            plural(matches, "match", "matches"),
            plural(files, "file", "files")
        );
        let body = "Files that aren't open are saved directly and can't be undone.";
        if let Some(replace) =
            confirm_sheet(ctx, "replace-sheet", "Replace", &title, body, "Replace all")
        {
            self.confirm_replace = None;
            if replace {
                self.replace_all();
            }
        }
    }

    /// Opens the agent window (ADR 0022) with the folder's threads read again, in front,
    /// its composer focused.
    fn open_agent_window(&mut self) {
        self.show_agent = true;
        self.agent_open = self.agent_size;
        self.agent_front = true;
        self.agent.refresh_threads();
        self.agent.focus_composer();
    }

    /// Closes the agent window. Its agents keep running; a question it was asking goes.
    fn close_agent_window(&mut self) {
        self.show_agent = false;
        // The browser's view lives in that window.
        self.agent.drop_browser();
        self.confirm_reject = None;
        self.confirm_thread = None;
        self.confirm_revert = None;
        self.confirm_worktree = None;
    }

    /// The agent window (§4.35, ADR 0022): a second OS window drawn from this frame, or a
    /// floating one inside the main window where there can't be a second.
    fn agent_window(&mut self, ctx: &egui::Context) {
        let id = egui::ViewportId::from_hash_of("agents");
        let builder = egui::ViewportBuilder::default()
            .with_title(crate::agent_ui::AGENT_WINDOW_TITLE)
            .with_inner_size(self.agent_open)
            .with_min_inner_size(AGENT_WINDOW_MIN)
            .with_icon(self.icon.clone());
        if std::mem::take(&mut self.agent_front) {
            ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        }
        let close = ctx.show_viewport_immediate(id, builder, |ui, _class| {
            let ctx = ui.ctx().clone();
            // The window's own keys: save the Code column's file, and close the window.
            let key = |c| self.keymap.keys_for(c).and_then(|k| k.first().copied());
            let (save, toggle) = (key(Command::Save), key(Command::ToggleAgentPanel));
            let pressed = |k: Option<egui::KeyboardShortcut>| {
                k.is_some_and(|k| ctx.input_mut(|i| i.consume_shortcut(&k)))
            };
            if pressed(save) {
                self.agent_save = self.agent.pane_path().map(Path::to_path_buf);
            }
            let toggled = pressed(toggle);
            // What git knows, for the window's git controls (ADR 0029), when it changed.
            if let Some(f) = &self.folder
                && self.agent_git_gen != Some(f.git.generation)
            {
                self.agent_git_gen = Some(f.git.generation);
                self.agent.set_git(crate::agent_ui::GitView {
                    root: f.git.root.clone(),
                    branch: f.git.status.branch.clone(),
                    upstream: f.git.status.upstream.clone(),
                    changes: f
                        .git
                        .status
                        .changes
                        .iter()
                        .map(|c| c.path.clone())
                        .collect(),
                });
            }
            let events = self.agent.window(ui, &mut self.editors);
            self.panel_events(events);
            self.confirm_reject_ui(&ctx);
            self.confirm_thread_ui(&ctx);
            self.confirm_revert_ui(&ctx);
            self.confirm_worktree_ui(&ctx);
            self.disk_conflict_ui(&ctx, true);
            if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                self.agent_size = [r.width(), r.height()];
            }
            toggled || ctx.input(|i| i.viewport().close_requested())
        });
        if close {
            self.close_agent_window();
        }
        // eframe runs this frame, and so the agent window, only while the main window or a
        // window drawn from it counts as shown, and it reads whether a drawn window is
        // minimized only when it draws it. So with both minimized (Win+D) and only the
        // agent window brought back, nothing ran again: the window stayed as it was and
        // couldn't be closed. A window that is never shown or minimized keeps the frame
        // running; it is 1 by 1, not in the taskbar, and there only with the agent window.
        let keep = egui::ViewportId::from_hash_of("agents-keep-running");
        let hidden = egui::ViewportBuilder::default()
            .with_title("Atoma Code")
            .with_visible(false)
            .with_taskbar(false)
            .with_decorations(false)
            .with_active(false)
            .with_inner_size([1.0, 1.0]);
        ctx.show_viewport_immediate(keep, hidden, |_, _| {});
    }

    /// The Settings panel (§4.36, ADR 0023, amended 2026-11-15): over the main window, the
    /// window behind it darkened. Esc, its ×, a click on the dark, or its shortcut close it;
    /// not while it records a shortcut.
    fn settings_window(&mut self, ctx: &egui::Context) {
        use crate::settings_ui::{Action, Data, File};
        let screen = ctx.content_rect().size();
        let size = vec2(
            SETTINGS_PANEL[0].min(screen.x - 48.0),
            SETTINGS_PANEL[1].min(screen.y - 48.0),
        );
        let frame = Frame::NONE
            .fill(theme::BG_SURFACE())
            .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
            .shadow(ctx.global_style().visuals.window_shadow);
        let id = Id::unique("settings-panel");
        let area = egui::Modal::default_area(id).default_size(size);
        let recording = self.settings_view.recording();
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(140))
            .show(ctx, |ui| {
                ui.set_min_size(size);
                ui.set_max_size(size);
                // Its title row: the name, and × at the right.
                let mut close = false;
                ui.horizontal(|ui| {
                    ui.set_height(36.0);
                    ui.add_space(16.0);
                    paint::micro_label(ui, "Settings", theme::TEXT_MUTED());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_space(8.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(28.0, 28.0), egui::Sense::click());
                        paint::named(&resp, egui::Role::Button, "Close settings", true);
                        let colour = if resp.hovered() {
                            theme::TEXT_PRIMARY()
                        } else {
                            theme::TEXT_MUTED()
                        };
                        paint::close_x(ui.painter(), rect.center(), colour);
                        close = resp.on_hover_text("Close (Esc)").clicked();
                    });
                });
                let line = ui.available_rect_before_wrap();
                ui.painter().hline(
                    line.x_range(),
                    line.top(),
                    Stroke::new(1.0, theme::LINE_HAIRLINE()),
                );
                let data = Data {
                    user: &self.user_table,
                    folder: &self.folder_table,
                    problem: self.user_problem.as_deref(),
                    keymap: &self.keymap,
                    extensions: &self.extensions,
                    colour_theme: self.colour_theme.as_ref(),
                    servers: &self.server_rows,
                    agents: &self.agent_rows,
                    trusted: &self.trusted_folders,
                    open: self
                        .folder
                        .as_ref()
                        .map(|f| (f.name.as_str(), self.trusted)),
                    folders: [self.config.as_ref(), self.state.as_ref()],
                    fonts: self.system_fonts.families(),
                };
                (close, self.settings_view.ui(ui, &data))
            });
        // Esc while a shortcut is recorded is the recording's own answer.
        let dismissed = !recording && modal.should_close();
        let (closed, actions) = modal.inner;
        if closed || dismissed {
            self.show_settings = false;
        }
        for action in actions {
            // What the change said, for the window's own footer.
            let said = match action {
                Action::Set(key, value) => self
                    .write_setting(&key, value.as_ref())
                    .err()
                    .map(|e| (e, true)),
                Action::Bind(id, keys) => self.rebind(id, keys.as_ref()).err().map(|e| (e, true)),
                Action::UseTheme(choice) => {
                    self.use_theme(choice);
                    self.status.as_ref().map(|(s, _)| (s.text.clone(), s.error))
                }
                Action::Trust => {
                    self.trust_folder();
                    self.status.as_ref().map(|(s, _)| (s.text.clone(), s.error))
                }
                Action::Untrust(folder) => {
                    let done = self
                        .config
                        .as_deref()
                        .map(|c| settings::untrust(c, &folder));
                    self.reload_settings();
                    match done {
                        Some(Err(e)) => {
                            Some((format!("Couldn't change the trust list: {e}"), true))
                        }
                        _ => Some((format!("{folder} is no longer trusted."), false)),
                    }
                }
                Action::Open(file) => {
                    self.run(
                        match file {
                            File::Settings => Command::OpenSettingsFile,
                            File::FolderSettings => Command::OpenWorkspaceSettings,
                            File::Keymap => Command::OpenKeymap,
                        },
                        ctx,
                    );
                    self.main_front = true;
                    None
                }
            };
            self.settings_view.message = said;
        }
    }

    /// Light or dark (ADR 0015, amended 2026-11-15): a colour theme in use decides, then
    /// `[editor] theme`, where `system` follows the OS while AtomaCode runs. A change applies
    /// at once: the style and fonts again, and the caches with colours lay out again
    /// (`theme::generation`).
    fn apply_print(&mut self, ctx: &egui::Context) {
        let themed = self
            .colour_theme
            .as_ref()
            .and_then(|c| crate::ext::find_theme(&self.extensions, c))
            .map(|t| t.dark);
        let dark = themed.unwrap_or_else(|| match self.settings.theme {
            settings::ThemeSetting::Light => false,
            settings::ThemeSetting::Dark => true,
            settings::ThemeSetting::System => ctx.system_theme() == Some(egui::Theme::Dark),
        });
        if dark == theme::is_dark() {
            return;
        }
        theme::choose(ctx, dark);
        // A colour theme's colours with alpha were laid on the old background.
        if themed.is_some() {
            self.load_extensions();
        }
        ctx.request_repaint();
    }

    /// The fonts of `[editor] font` and `[window] font` (ADR 0023), when they change or when
    /// the system's list arrives. A font is put to use once the list is ready and its files
    /// are read (on a thread, `fonts.rs`); one that can't be used is said once, and
    /// AtomaCode's own font stands in for it.
    fn apply_fonts(&mut self, ctx: &egui::Context) {
        let arrived = self.system_fonts.poll();
        let want = (
            self.settings.code_font.clone(),
            self.settings.ui_font.clone(),
        );
        if !arrived && self.fonts_used.as_ref() == Some(&want) {
            return;
        }
        use crate::fonts::Chosen;
        let code = self.system_fonts.resolve(&want.0, ctx);
        let ui = self.system_fonts.resolve(&want.1, ctx);
        if [&code, &ui].contains(&&Chosen::Waiting) {
            return;
        }
        let mut chosen = theme::UserFonts::default();
        let mut failed = Vec::new();
        for (what, c) in [("code", code), ("window", ui)] {
            match c {
                Chosen::Font(regular, _) if what == "code" => chosen.code = Some(regular),
                Chosen::Font(regular, bold) => chosen.ui = Some((regular, bold)),
                Chosen::Failed(why) => {
                    failed.push(format!("The {what} font: {why}. Atoma Code's own is used."))
                }
                Chosen::Own | Chosen::Waiting => {}
            }
        }
        let changed = self.fonts_used.as_ref() != Some(&want);
        self.fonts_used = Some(want);
        theme::set_user_fonts(ctx, chosen);
        self.system_fonts.forget();
        if changed {
            for text in failed {
                self.log_text(Level::Warn, text.clone());
                self.set_status(text, true);
            }
        }
    }

    /// Writes one key of the user's `settings.toml` (ADR 0023) and applies it at once.
    fn write_setting(&mut self, key: &str, value: Option<&settings::Value>) -> Result<(), String> {
        let config = self
            .config
            .as_ref()
            .ok_or("There is no settings folder on this system.")?;
        settings::write_key(&config.join(settings::SETTINGS_FILE), key, value)?;
        self.reload_settings();
        Ok(())
    }

    /// Gives the command `id` these keys in the user's `keymap.toml`, or its default keys
    /// back for `None`, and applies it at once.
    fn rebind(&mut self, id: &str, keys: Option<&egui::KeyboardShortcut>) -> Result<(), String> {
        let config = self
            .config
            .as_ref()
            .ok_or("There is no settings folder on this system.")?;
        let file = config.join(settings::KEYMAP_FILE);
        let name = file.display();
        let text = settings::read_optional(&file)
            .map_err(|p| format!("{name}: {}", p.message))?
            .unwrap_or_else(|| settings::KEYMAP_TEMPLATE.to_owned());
        let text = crate::commands::rebind(&text, id, keys).map_err(|e| format!("{name}: {e}"))?;
        std::fs::create_dir_all(config)
            .map_err(|e| format!("Couldn't create {}: {e}", config.display()))?;
        crate::files::write_atomic(&file, text.as_bytes())
            .map_err(|e| format!("Couldn't write {name}: {e}"))?;
        self.reload_settings();
        Ok(())
    }

    /// `Delete thread…`'s confirmation (§4.35), in the agent window.
    /// `Revert files to here`'s confirmation (ADR 0025), in the agent window.
    fn confirm_revert_ui(&mut self, ctx: &egui::Context) {
        let Some((item, turns, files)) = self.confirm_revert else {
            return;
        };
        let n =
            |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        let title = format!(
            "Put back {} that {} changed?",
            n(files, "file", "files"),
            n(turns, "turn", "turns")
        );
        let body = "Each file goes back to how it was before the first of these turns, as \
                    Undo this turn does on each Changes card. A file changed since, or not this \
                    thread's alone, is left as it is. The conversation stays.";
        if let Some(yes) = confirm_sheet(ctx, "revert-sheet", "Revert", &title, body, "Revert") {
            self.confirm_revert = None;
            if yes {
                let ev = self.agent.revert_to(item, &mut self.editors);
                self.panel_events(ev);
            }
        }
    }

    /// The agent window's Git menu (ADR 0025), on the folder's git.
    /// A status for something the agent window asked for: there and in the status bar.
    fn agent_status(&mut self, text: &str, error: bool) {
        if self.show_agent {
            self.agent.notify(text, error);
        }
        self.set_status(text.to_owned(), error);
    }

    fn agent_git(&mut self, ask: crate::agent_ui::GitAsk) {
        // Git answers later: its result goes to the agent window too, for a while.
        self.agent_git_at = Some(Instant::now());
        use crate::agent_ui::GitAsk;
        use crate::git::Remote;
        if ask == GitAsk::PullRequest {
            self.panel_events(vec![PanelEvent::RunInTerminal(
                "gh pr create --fill".into(),
            )]);
            return;
        }
        let Some(f) = self.folder.as_mut() else {
            return;
        };
        if f.git.root.is_none() {
            self.agent_status("This folder isn't in a git repository", true);
            return;
        }
        match ask {
            GitAsk::NewBranch(name) => {
                f.git.switch(name.clone(), true);
                self.agent_status(&format!("Creating {name}…"), false);
            }
            GitAsk::Commit(message, paths) => {
                if paths.is_empty() {
                    self.agent_status("Nothing to commit", false);
                    return;
                }
                f.git.stage(paths);
                f.git.commit(message, false);
                self.agent_status("Committing…", false);
            }
            GitAsk::Push => {
                f.git.remote(Remote::Push);
                self.agent_status("Pushing…", false);
            }
            GitAsk::Pull => {
                f.git.remote(Remote::Pull);
                self.agent_status("Pulling…", false);
            }
            GitAsk::PullRequest => {}
        }
    }

    fn confirm_thread_ui(&mut self, ctx: &egui::Context) {
        let Some((path, title)) = self.confirm_thread.clone() else {
            return;
        };
        let title = format!("Delete the thread “{title}”?");
        let body = "Its conversation, its checkpoints and its worktree go. \
                    The files it changed in this folder stay as they are.";
        if let Some(delete) = confirm_sheet(ctx, "thread-sheet", "Delete", &title, body, "Delete") {
            self.confirm_thread = None;
            if delete {
                let ev = self.agent.delete_thread(&path);
                self.panel_events(ev);
            }
        }
    }

    /// The worktree strip's Remove confirmation (§4.35, ADR 0016 amended 2026-11-16), in
    /// the agent window.
    fn confirm_worktree_ui(&mut self, ctx: &egui::Context) {
        let Some((thread, unapplied, applied_before)) = self.confirm_worktree.clone() else {
            return;
        };
        if let Some(answer) = remove_worktree_sheet(ctx, unapplied, applied_before) {
            self.confirm_worktree = None;
            if let Some(apply_first) = answer {
                let ev = self.agent.remove_worktree_confirmed(&thread, apply_first);
                self.panel_events(ev);
            }
        }
    }

    /// `Reject file`'s and Restore all's confirmation (§4.26 Changes card), in the agent
    /// window.
    fn confirm_reject_ui(&mut self, ctx: &egui::Context) {
        use crate::agent_ui::{ALL_FILES, EVERY_FILE};
        let Some((item, file, name, created, attributed, also, mut with_also)) =
            self.confirm_reject.clone()
        else {
            return;
        };
        let restore = file == ALL_FILES || file == EVERY_FILE;
        let count = |n: usize| format!("{n} {}", if n == 1 { "file" } else { "files" });
        // ADR 0016, amended 2026-11-16: a file nothing ties to this thread alone says so,
        // and one it may not have made goes to the bin, never away for good.
        let unclaimed = format!(
            "No other thread and no edit of yours in Atoma Code touched them during the turn: \
             most likely a command this thread ran changed them, but another program may have. \
             New ones go to the {BIN}."
        );
        let (title, body, verb) = if file == EVERY_FILE {
            (
                format!(
                    "Put back {} not attributed to this thread?",
                    count(also.len())
                ),
                format!(
                    "{unclaimed} Files changed since the turn are left as they are. The \
                     conversation stays."
                ),
                "Put back".to_owned(),
            )
        } else if restore {
            (
                format!("Restore this thread's {name} to before this turn?"),
                "Files changed since the turn, and files not attributed to this thread, are \
                 left as they are. The conversation stays."
                    .to_owned(),
                "Restore".to_owned(),
            )
        } else if created && !attributed {
            (
                format!("Move {name} to the {BIN}?"),
                format!(
                    "It appeared during this turn, but Atoma Code can't tell that this thread \
                     created it: a command it ran, another program, another thread or you may \
                     have. It goes to the {BIN}, where you can restore it."
                ),
                format!("Move to {BIN}"),
            )
        } else if !attributed {
            (
                format!("Put {name} back to before this turn?"),
                "It changed during this turn, but Atoma Code can't tell that this thread \
                 changed it, or only this thread: a command it ran, another program, another \
                 thread or you may have. Every change made to it during the turn goes."
                    .to_owned(),
                "Undo".to_owned(),
            )
        } else if created {
            (
                format!("Delete {name}?"),
                "The agent created it in this turn.".to_owned(),
                "Undo".to_owned(),
            )
        } else {
            (
                format!("Undo the agent's changes to {name}?"),
                "It goes back to how it was before this turn.".to_owned(),
                "Undo".to_owned(),
            )
        };
        let label = if restore {
            "Undo this turn"
        } else {
            "Undo file"
        };
        // Enter doesn't put back files that may not be the thread's.
        let enter = !with_also;
        let names = |ui: &mut Ui| {
            for n in also.iter().take(6) {
                ui.label(RichText::new(n).color(theme::TEXT_CODE()));
            }
            if also.len() > 6 {
                ui.label(
                    RichText::new(format!("and {} more", also.len() - 6)).color(theme::TEXT_CODE()),
                );
            }
        };
        let extra = |ui: &mut Ui| {
            if file == EVERY_FILE {
                ui.add_space(6.0);
                names(ui);
            } else if restore && !also.is_empty() {
                // The explicit second choice: never put back silently.
                ui.add_space(10.0);
                ui.checkbox(
                    &mut with_also,
                    format!(
                        "Also put back {} not attributed to this thread:",
                        count(also.len())
                    ),
                );
                names(ui);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&unclaimed)
                        .font(theme::ui_font(12.0))
                        .color(theme::TEXT_MUTED()),
                );
            }
        };
        let answer = sheet_with(
            ctx,
            "reject-sheet",
            label,
            (&title, &body),
            (&verb, "Cancel"),
            enter,
            extra,
        );
        match answer {
            None => {
                if let Some(s) = &mut self.confirm_reject {
                    s.6 = with_also;
                }
            }
            Some(yes) => {
                self.confirm_reject = None;
                if yes {
                    let file = match restore {
                        true if with_also => EVERY_FILE,
                        true => ALL_FILES,
                        false => file,
                    };
                    let ev = self.agent.reject(item, file, &mut self.editors);
                    self.panel_events(ev);
                }
            }
        }
    }

    fn sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.sheet else { return };
        let id = Id::unique("unsaved-sheet");
        let t = ctx.animate_bool_with_time_and_easing(id, true, 0.18, emath_cubic_out);
        let names: Vec<String> = match sheet {
            Sheet::CloseTab(i) => self
                .editors
                .bufs
                .get(i)
                .map(|b| file_name(&b.path))
                .into_iter()
                .collect(),
            Sheet::Quit => self.editors.dirty_names(),
        };
        if names.is_empty() {
            self.sheet = None;
            return;
        }
        let frame = Frame::NONE
            .fill(theme::BG_SURFACE())
            .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
            .corner_radius(0)
            .inner_margin(Margin::same(20))
            .shadow(ctx.global_style().visuals.window_shadow);
        let area = egui::Modal::default_area(id)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -96.0 + 16.0 * (1.0 - t)));
        let mut choice: Option<u8> = None; // 0 cancel, 1 don't save, 2 save
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha((140.0 * t) as u8))
            .show(ctx, |ui| {
                ui.multiply_opacity(t);
                ui.set_width(380.0);
                let top = ui.max_rect().top();
                let cx = ui.max_rect().center().x;
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(egui::pos2(cx, top - 12.0 + 2.0), vec2(36.0, 4.0)),
                    2.0,
                    theme::LINE_HANDLE(),
                );
                paint::micro_label(ui, "Unsaved", theme::WARN());
                ui.add_space(8.0);
                let (title, body) = match sheet {
                    Sheet::CloseTab(_) => (
                        format!("Save changes to {}?", names[0]),
                        "Your edits will be lost if you don't save.".to_string(),
                    ),
                    Sheet::Quit => (
                        format!("Save changes to {} files?", names.len()),
                        "Your edits will be lost if you don't save.".to_string(),
                    ),
                };
                let title = if matches!(sheet, Sheet::Quit) && names.len() == 1 {
                    format!("Save changes to {}?", names[0])
                } else {
                    title
                };
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold(15.0))
                        .color(theme::TEXT_PRIMARY()),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(body).color(theme::TEXT_SECONDARY()));
                if matches!(sheet, Sheet::Quit) && names.len() > 1 {
                    ui.add_space(6.0);
                    for n in names.iter().take(6) {
                        ui.label(RichText::new(n).color(theme::TEXT_CODE()));
                    }
                    if names.len() > 6 {
                        ui.label(
                            RichText::new(format!("and {} more", names.len() - 6))
                                .color(theme::TEXT_CODE()),
                        );
                    }
                }
                if let Some(e) = &self.sheet_error {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("Couldn't save: {e}"))
                            .font(theme::ui_font(12.0))
                            .color(theme::ERROR()),
                    );
                }
                ui.add_space(20.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let save = if matches!(sheet, Sheet::Quit) && names.len() > 1 {
                        "Save all"
                    } else {
                        "Save"
                    };
                    if paint::pill(ui, save, PillKind::Primary, PillSize::Inline).clicked() {
                        choice = Some(2);
                    }
                    if paint::pill(ui, "Don't save", PillKind::Outlined, PillSize::Inline).clicked()
                    {
                        choice = Some(1);
                    }
                    if paint::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                        choice = Some(0);
                    }
                });
            });
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (enter, alt_n) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_shortcut(&KeyboardShortcut::new(Modifiers::ALT, Key::N)),
            )
        });
        if modal.should_close() {
            choice = choice.or(Some(0));
        }
        if enter {
            choice = choice.or(Some(2));
        }
        if alt_n {
            choice = choice.or(Some(1));
        }
        match choice {
            Some(0) => {
                self.sheet = None;
                self.sheet_error = None;
            }
            Some(1) => match sheet {
                Sheet::CloseTab(i) => {
                    self.editors.close(i);
                    self.sheet = None;
                }
                Sheet::Quit => {
                    self.quit_confirmed = true;
                    self.sheet = None;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            },
            Some(_) => match sheet {
                Sheet::CloseTab(i) => self.close_saving(i),
                Sheet::Quit => self.quit_saving(ctx),
            },
            None => {}
        }
        if self.sheet.is_none() {
            ctx.animate_bool_with_time(id, false, 0.0);
        }
    }

    /// The unsaved-changes sheet's Save for tab `i`: saves it, then closes it. A failure
    /// shows in the sheet; a change on disk opens the conflict sheet instead.
    fn close_saving(&mut self, i: usize) {
        if i >= self.editors.bufs.len() {
            return;
        }
        self.editors.active = Some(i);
        match self.editors.save_active() {
            Some(Err(c)) => {
                self.sheet = None;
                self.sheet_error = None;
                self.ask_conflict(vec![c], Then::CloseTab);
            }
            Some(Ok(s)) if s.error => {
                self.sheet = Some(Sheet::CloseTab(i));
                self.sheet_error = Some(strip_couldnt(&s.text));
            }
            Some(Ok(s)) => {
                self.editors.close(i);
                self.sheet = None;
                self.sheet_error = None;
                self.post(s);
            }
            None => {
                self.editors.close(i);
                self.sheet = None;
            }
        }
    }

    /// The quit sheet's Save: saves every file, then quits. Failures show in the sheet; a
    /// change on disk opens the conflict sheet instead.
    fn quit_saving(&mut self, ctx: &egui::Context) {
        let r = self.editors.save_all(&[]);
        if !r.conflicts.is_empty() {
            self.sheet = None;
            self.sheet_error = None;
            self.ask_conflict(r.conflicts, Then::Quit);
        } else if r.failed.is_empty() {
            self.quit_confirmed = true;
            self.sheet = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            let list: Vec<String> = r.failed.iter().map(|(n, e)| format!("{n}: {e}")).collect();
            self.sheet = Some(Sheet::Quit);
            self.sheet_error = Some(list.join("; "));
        }
    }

    /// Save all's status bar message.
    fn report_save_all(&mut self, r: &crate::editor::SaveAll) {
        if let Some((name, e)) = r.failed.first() {
            return self.set_status(format!("Couldn't save {name}: {e}"), true);
        }
        let files = match r.saved {
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        match r.unchecked.first() {
            Some(name) => self.set_status(
                format!("Saved {files}, but couldn't check {name} against the disk first"),
                false,
            ),
            None if r.saved > 0 => self.set_status(format!("Saved {files}"), false),
            None => {}
        }
    }

    /// The conflict sheet (§4.19, ADR 0007 decision 5 amended 2026-11-16), or its Compare
    /// window, in the window it was raised from (`in_agent`: the agent window). Enter never
    /// answers it.
    fn disk_conflict_ui(&mut self, ctx: &egui::Context, in_agent: bool) {
        let Some(c) = &self.disk_conflict else {
            return;
        };
        if (c.agent && self.show_agent) != in_agent {
            return;
        }
        let list = matches!(c.then, Then::SaveAll | Then::Quit);
        let answer = match &c.compare {
            Some(rows) => compare_window(ctx, &c.conflicts[0].path, rows),
            None => {
                let others = self.editors.dirty_names().len();
                let others = others.saturating_sub(c.conflicts.len());
                conflict_sheet(ctx, &c.conflicts, list, others)
            }
        };
        let Some(answer) = answer else {
            return;
        };
        let Some(mut c) = self.disk_conflict.take() else {
            return;
        };
        let (path, agent) = (c.conflicts[0].path.clone(), c.agent);
        match answer {
            Answer::Compare => {
                if let Some((disk, text)) = self.editors.disk_and_text(&path) {
                    let rows = crate::diff::unified(
                        &disk.replace("\r\n", "\n"),
                        &text.replace("\r\n", "\n"),
                        3,
                    );
                    c.compare = Some(rows);
                    self.disk_conflict = Some(c);
                }
            }
            Answer::Cancel => {
                if let Then::Run(_) = c.then {
                    let what = if c.conflicts[0].deleted {
                        "was deleted on disk"
                    } else {
                        "changed on disk"
                    };
                    self.set_status(format!("Not run: {} {what}", file_name(&path)), true);
                }
            }
            Answer::Others => {
                let skip: Vec<PathBuf> = c.conflicts.iter().map(|x| x.path.clone()).collect();
                let r = self.editors.save_all(&skip);
                if r.conflicts.is_empty() {
                    self.report_save_all(&r);
                } else {
                    self.ask_conflict(r.conflicts, Then::SaveAll);
                }
            }
            Answer::Overwrite | Answer::Reload => {
                for x in &c.conflicts {
                    if answer == Answer::Overwrite {
                        self.editors.resolve(&x.path);
                    } else if let Some(s) = self.editors.reload_path(&x.path) {
                        self.post(s);
                    }
                }
                match c.then {
                    Then::Save | Then::Run(_) if self.editors.open(&path).is_err() => {}
                    Then::Save => self.run(Command::Save, ctx),
                    Then::Run(command) => self.run(command, ctx),
                    Then::SaveAll => self.run(Command::SaveAll, ctx),
                    Then::Quit => self.quit_saving(ctx),
                    Then::CloseTab => {
                        if let Some(i) = self.editors.bufs.iter().position(|b| b.path == path) {
                            self.close_saving(i);
                        }
                    }
                }
            }
        }
        // A newer conflict the answer met is asked where this one was.
        if let Some(n) = self.disk_conflict.as_mut() {
            n.agent = agent;
        }
    }

    // ------------------------------------------------------------------ test harness

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else {
            return;
        };
        if shot.done.load(Ordering::SeqCst) {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        shot.frames += 1;
        if !shot.requested && shot.frames >= 90 {
            shot.requested = true;
            // egui 0.37 hands the image to a callback (on the render thread), not an event.
            let (path, done, repaint) = (shot.path.clone(), shot.done.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                let [w, h] = image.size;
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in &image.pixels {
                    ppm.extend_from_slice(&[p.r(), p.g(), p.b()]);
                }
                match std::fs::write(&path, ppm) {
                    Ok(()) => eprintln!("atomacode: screenshot written to {}", path.display()),
                    Err(e) => eprintln!("atomacode: screenshot {}: {e}", path.display()),
                }
                done.store(true, Ordering::SeqCst);
                repaint.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG_CODE().to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            let small = ctx
                .input(|i| i.viewport().monitor_size)
                .is_some_and(|s| s.x < 1480.0 || s.y < 980.0);
            if small && self.shot.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        self.handle_close_request(&ctx);
        self.poll_watcher(&ctx);
        self.poll_link(&ctx);
        self.answer_mcp(&ctx);
        self.feed_mentions();
        self.terminals.poll(&ctx);
        if self.tick_tasks() {
            ctx.request_repaint_after(crate::tasks::PROBLEMS_EVERY);
        }
        if let Some((adapter, target)) = self.debug_ready.take() {
            self.debug_launch(adapter, target, &ctx);
        }
        let actions = self.debugger.poll();
        self.debug_actions(actions);
        self.tick_git(&ctx);
        self.tick_lsp(&ctx);
        // The agent runs whether or not its panel is shown.
        let ev = self.agent.poll(&mut self.editors);
        // An agent's write shows in the editor as it lands (ADR 0028).
        if let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        {
            b.view.decorations.live = self.agent.live_bands(&b.path, &ctx);
        }
        self.panel_events(ev);
        let ev = self.agent.tick(&ctx);
        self.panel_events(ev);
        let awake = self.agent.keep_awake() && self.agent.any_running();
        if awake != self.awake {
            self.awake = awake;
            crate::awake::set(awake);
        }
        if let Some((folder, thread)) = self.open_thread_in.take() {
            let want = clean_canonical(&folder);
            self.open_folder(folder, &ctx);
            // Only once that folder is open: open_folder refuses with unsaved files.
            if want.is_some() && self.folder.as_ref().map(|f| f.root.clone()) == want {
                self.agent.refresh_threads();
                let ev = self.agent.resume(&thread);
                self.panel_events(ev);
            }
        }
        if let Some(text) = self.want_attention.take() {
            let agents = egui::ViewportId::from_hash_of("agents");
            let focused = ctx.input(|i| i.viewport().focused == Some(true))
                || (self.show_agent
                    && ctx.input_for(agents, |i| i.viewport().focused == Some(true)));
            if !focused {
                ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(
                    egui::UserAttentionType::Informational,
                ));
                if self.agent.notifications() {
                    crate::toast::show("Atoma Code", &text);
                }
            }
        }
        self.shortcuts(&ctx);
        self.auto_save(&ctx);

        // First, so it spans the whole width (ADR 0015).
        egui::Panel::top("head")
            .exact_size(46.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(theme::BG_PANEL()))
            .show(ui, |ui| self.header(ui));

        egui::Panel::bottom("status")
            .exact_size(24.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(theme::BG_PANEL())
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| self.status_bar(ui, &ctx));

        if self.show_side {
            // The default size applies only before egui has a size for the panel: the
            // session's width at startup.
            let r = egui::Panel::left("side")
                .resizable(true)
                .default_size(self.side_w)
                .size_range(180.0..=420.0)
                .frame(Frame::NONE.fill(theme::BG_PANEL()))
                .show(ui, |ui| self.side_panel(ui, &ctx));
            self.side_w = r.response.rect.width();
        }

        if self.show_agent {
            self.agent_window(&ctx);
        }
        self.apply_print(&ctx);
        self.apply_fonts(&ctx);
        if self.zoom != self.settings.zoom {
            self.zoom = self.settings.zoom;
            ctx.set_zoom_factor(self.zoom);
        }
        if self.show_settings {
            self.settings_window(&ctx);
        }
        if let Some(path) = self.agent_save.take()
            && self.editors.open(&path).is_ok()
        {
            let had = self.disk_conflict.is_some();
            self.run(Command::Save, &ctx);
            // The conflict sheet this save raised is drawn in the agent window (§4.35). Not
            // matched by path: the pane may spell the file's path another way than its tab.
            if let Some(c) = self.disk_conflict.as_mut().filter(|_| !had) {
                c.agent = true;
            }
        }
        if std::mem::take(&mut self.main_front) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, ViewportCommand::Focus);
        }

        if self.show_output {
            let max = (ctx.content_rect().height() * 0.6).max(120.0);
            let r = bottom_panel(self.bottom_h, max).show(ui, |ui| {
                fill_panel(ui);
                if self.tabs.selected == output::TAB_TERMINAL {
                    let cwd = self.terminal_dir();
                    match self.terminals.ui(ui, &mut self.tabs, cwd.as_deref()) {
                        Some(crate::terminal::TermAction::Status(t, e)) => self.set_status(t, e),
                        Some(crate::terminal::TermAction::Open(path, line, col)) => {
                            self.open_file(&path);
                            self.jump(&path, line, col);
                        }
                        Some(crate::terminal::TermAction::Find(tail, line, col)) => {
                            self.open_path_ending(&tail, line, col);
                        }
                        None => {}
                    }
                    return;
                }
                if self.tabs.selected == output::TAB_DEBUG {
                    let actions = self.debugger.ui(ui, &mut self.tabs);
                    self.debug_actions(actions);
                    return;
                }
                if self.tabs.selected == TAB_PROBLEMS {
                    let root = self.folder.as_ref().map(|f| f.root.clone());
                    let jump =
                        self.problems_view
                            .ui(ui, &self.lsp, root.as_deref(), &mut self.tabs);
                    if let Some(j) = jump {
                        self.jump(&j.path, j.line, j.col);
                    }
                    return;
                }
                let status = self.link_status();
                let port = self.link.port();
                let mut names = vec![self.app_log.name.clone(), self.output.name.clone()];
                names.extend(self.program_logs.iter().map(|o| o.name.clone()));
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut channel = self.channel.min(names.len() - 1);
                let shown = match channel {
                    0 => &mut self.app_log,
                    1 => &mut self.output,
                    n => &mut self.program_logs[n - 2],
                };
                let action = shown.ui(ui, &status, port, &names, &mut channel, &mut self.tabs);
                self.channel = channel;
                if let Some(a) = action {
                    self.act(a);
                }
            });
            self.bottom_h = r.response.rect.height();
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG_CODE()))
            .show(ui, |ui| self.central(ui, &ctx));

        // Code intelligence, after the code view: Ctrl+Click, typing, answers, popups.
        let ctrl_click = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
            .and_then(|b| b.view.ctrl_click.take());
        if let Some(at) = ctrl_click {
            let ev = self
                .intel
                .definition(&mut self.lsp, &self.editors, Some(at));
            self.intel_events(ev);
        }
        let ev = self.intel.frame(&ctx, &mut self.lsp, &mut self.editors);
        self.intel_events(ev);
        self.tick_format_save(&ctx);
        if let Some(b) = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
        {
            let bulb = self.intel.bulb.as_ref().filter(|(p, _)| *p == b.path);
            b.view.decorations.bulb = bulb.map(|(_, line)| *line);
            // A click in the strip left of the numbers sets or clears a breakpoint.
            if let Some(line) = b.view.gutter_click.take() {
                self.debugger.toggle(&b.path, line);
            }
            b.view.decorations.breakpoints = self.debugger.lines(&b.path);
            b.view.decorations.stopped = self.debugger.stopped_at(&b.path);
        }
        self.update_conflict_bands();
        // A refused Ctrl+/ or Shift+Alt+A says why (§4.29).
        let note = self
            .editors
            .active
            .and_then(|i| self.editors.bufs.get_mut(i))
            .and_then(|b| b.view.note.take());
        if let Some(note) = note {
            self.set_status(note, false);
        }
        self.test_marks(&ctx);

        self.sheet_ui(&ctx);
        self.disk_conflict_ui(&ctx, false);
        self.confirm_replace_ui(&ctx);
        self.confirm_delete_ui(&ctx);
        self.trust_sheet_ui(&ctx);
        self.install_sheet_ui(&ctx);
        self.watch_install(&ctx);
        self.poll_path_refresh(&ctx);
        self.confirm_edit_ui(&ctx);
        self.git_auth_ui(&ctx);
        self.confirm_git_ui(&ctx);
        self.diff_view_ui(&ctx);
        let folder_query = (self.palette.open && self.palette.mode() == Mode::WorkspaceSymbols)
            .then(|| self.palette.query().to_owned());
        self.intel
            .workspace_symbols(&ctx, &mut self.lsp, &self.editors, folder_query.as_deref());
        let lines = self.editors.active_lines();
        let agent_commands = if self.palette.open && self.palette.mode() == Mode::AgentCommands {
            self.agent.slash_commands()
        } else {
            Vec::new()
        };
        let task_list = std::mem::take(&mut self.task_list);
        let asked = self
            .task_input
            .as_ref()
            .and_then(|i| i.labels.front().cloned())
            .unwrap_or_default();
        let src = Sources {
            tasks: &task_list,
            input: &asked,
            agent_commands: &agent_commands,
            keymap: &self.keymap,
            index: self.folder.as_ref().map(|f| &f.index),
            recent: &self.recent,
            root: self.folder.as_ref().map(|f| f.root.as_path()),
            lines,
            symbols: &self.intel.symbols,
            symbols_gen: self.intel.symbols_gen,
            branches: self
                .folder
                .as_ref()
                .map_or(&[][..], |f| f.git.branches.as_slice()),
            branch: self
                .folder
                .as_ref()
                .map_or("", |f| f.git.status.branch.as_str()),
        };
        match self.palette.ui(&ctx, &src) {
            Some(Pick::Command(command)) => self.run(command, &ctx),
            Some(Pick::File(path, line)) => {
                self.open_file(&path);
                if let Some(l) = line {
                    self.jump(&path, l, 1);
                }
            }
            Some(Pick::Line(l, c)) => {
                if let Some(p) = self.editors.active_path().map(Path::to_path_buf) {
                    self.jump(&p, l, c);
                }
            }
            Some(Pick::Symbol(path, l, c)) => {
                self.open_file(&path);
                self.jump(&path, l, c);
            }
            Some(Pick::Branch(name, create)) => {
                if let Some(f) = self.folder.as_mut() {
                    f.git.switch(name, create);
                }
            }
            Some(Pick::AgentCommand(name)) => {
                if !self.show_agent {
                    self.open_agent_window();
                }
                self.agent_front = true;
                self.agent.use_command(&name);
            }
            Some(Pick::Task(name)) => self.run_task(&name),
            Some(Pick::Input(text)) => self.task_answer(text),
            None => {}
        }
        // The question was closed without an answer: its chain doesn't start.
        if !(self.palette.open && self.palette.mode() == Mode::Input) {
            self.task_input = None;
        }
        if self.palette.open && self.palette.mode() == Mode::Tasks {
            self.task_list = task_list;
        }
        self.track_recent();
        let ctrl = ctx.input(|i| i.modifiers.command);
        self.editors.track_mru(ctrl);
        self.editors.nav_settle();
        self.update_title(&ctx);
        self.tick_presence();
        self.tick_session(&ctx);
        self.screenshot(&ctx);
    }
}

/// The agent window's first size and its smallest (§4.35): room for its three columns.
const AGENT_WINDOW: [f32; 2] = [1280.0, 780.0];
const AGENT_WINDOW_MIN: [f32; 2] = [820.0, 480.0];

/// The bottom panel (§4.13): `height` tall until the user drags its top edge, between 96px
/// and `max`.
fn bottom_panel(height: f32, max: f32) -> egui::Panel {
    egui::Panel::bottom("output")
        .resizable(true)
        .default_size(height)
        .size_range(96.0..=max)
        .show_separator_line(false)
        .frame(Frame::NONE.fill(theme::BG_CODE()))
}

/// Makes a panel as large as the rect it was given. egui keeps a resizable panel at the size
/// its content took, and the bottom panel's tabs paint into the rect without taking layout
/// space: without this the panel fell back to its smallest size when a drag ended, and
/// never had its saved height (owner, 2026-11-15).
fn fill_panel(ui: &mut Ui) {
    ui.expand_to_include_rect(ui.max_rect());
}

/// A confirmation in the unsaved-changes sheet's frame (§4.19): a warn micro label, a title,
/// one line, then `Cancel` and the primary `confirm`. Enter confirms, Esc or a click
/// outside cancels. `Some(true)` confirmed, `Some(false)` cancelled, `None` still open.
fn confirm_sheet(
    ctx: &egui::Context,
    id: &str,
    label: &str,
    title: &str,
    body: &str,
    confirm: &str,
) -> Option<bool> {
    sheet(ctx, id, label, title, body, (confirm, "Cancel"), true)
}

/// [`confirm_sheet`] with both buttons named (`confirm`, then `cancel`), and with Enter
/// confirming or not. A question whose yes can't be taken back by Cancel, such as trust,
/// is not answered by a stray Enter.
fn sheet(
    ctx: &egui::Context,
    id: &str,
    label: &str,
    title: &str,
    body: &str,
    (confirm, cancel): (&str, &str),
    enter_confirms: bool,
) -> Option<bool> {
    sheet_with(
        ctx,
        id,
        label,
        (title, body),
        (confirm, cancel),
        enter_confirms,
        |_| {},
    )
}

/// [`sheet`] with `extra` drawn under the body (a list of files, a checkbox).
fn sheet_with(
    ctx: &egui::Context,
    id: &str,
    label: &str,
    (title, body): (&str, &str),
    (confirm, cancel): (&str, &str),
    enter_confirms: bool,
    extra: impl FnOnce(&mut Ui),
) -> Option<bool> {
    let buttons = [(confirm, PillKind::Primary), (cancel, PillKind::Ghost)];
    let mut choice = choice_sheet(ctx, id, label, (title, body), &buttons, extra).map(|i| i == 0);
    if enter_confirms && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        choice = choice.or(Some(true));
    }
    choice
}

/// [`sheet_with`] with any buttons, drawn from the right in the order given; the last one is
/// the cancel that Esc or a click outside gives. Enter answers nothing. The index of the
/// button chosen.
fn choice_sheet(
    ctx: &egui::Context,
    id: &str,
    label: &str,
    (title, body): (&str, &str),
    buttons: &[(&str, PillKind)],
    extra: impl FnOnce(&mut Ui),
) -> Option<usize> {
    let id = Id::unique(id);
    let frame = Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_STRONG()))
        .corner_radius(0)
        .inner_margin(Margin::same(20))
        .shadow(ctx.global_style().visuals.window_shadow);
    let area = egui::Modal::default_area(id).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -96.0));
    let mut choice = None;
    let modal = egui::Modal::new(id)
        .area(area)
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(140))
        .show(ctx, |ui| {
            ui.set_width(380.0);
            paint::micro_label(ui, label, theme::WARN());
            ui.add_space(8.0);
            ui.label(
                RichText::new(title)
                    .font(theme::semibold(15.0))
                    .color(theme::TEXT_PRIMARY()),
            );
            ui.add_space(8.0);
            ui.label(RichText::new(body).color(theme::TEXT_SECONDARY()));
            extra(ui);
            ui.add_space(20.0);
            // Buttons that don't fit on one row (the install sheet's four) wrap onto another.
            let row = Layout::right_to_left(Align::Min).with_main_wrap(true);
            ui.with_layout(row, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (i, (name, kind)) in buttons.iter().enumerate() {
                    if paint::pill(ui, name, *kind, PillSize::Inline).clicked() {
                        choice = Some(i);
                    }
                }
            });
        });
    if modal.should_close() {
        choice = choice.or(Some(buttons.len() - 1));
    }
    choice
}

/// A known language server's entry, as the install sheet (§4.28) reads it.
struct InstallOffer {
    name: String,
    label: String,
    program: String,
    command: Option<String>,
    help: Option<String>,
}

impl InstallOffer {
    /// The tool its install command starts with (npm, cargo, go, rustup, dotnet).
    fn tool(&self) -> Option<&str> {
        self.command.as_deref()?.split_whitespace().next()
    }

    /// The name people know it by: the label's part in brackets (`pyright` in
    /// `Python (pyright)`), else its program.
    fn short(&self) -> &str {
        self.label
            .rsplit_once('(')
            .and_then(|(_, r)| r.strip_suffix(')'))
            .unwrap_or(&self.program)
    }
}

/// A button of the install sheet.
#[derive(Clone, Debug, PartialEq)]
enum InstallChoice {
    /// Types the command into a new terminal tab and watches for the server.
    Run(String),
    /// [`InstallChoice::Run`] for a `pip` command with this Python, whose Scripts folders are
    /// watched too ([`PipWatch`]).
    Pip(&'static str, String),
    /// Opens the page in the browser; the sheet stays open.
    Open(String),
    /// Reads `PATH` again; the sheet stays open and shows what it finds.
    LookAgain,
    Cancel,
}

/// What the install sheet says, and its buttons: the first is the primary one, the last
/// is Cancel.
#[derive(Debug)]
struct InstallWords {
    body: String,
    buttons: Vec<(String, InstallChoice)>,
}

/// Where to get a missing install tool, in plain words, and that page (user study item
/// lang-28). `short` is the server's own name.
fn missing_tool_words(tool: &str, short: &str) -> (String, Option<&'static str>) {
    match tool {
        "npm" => (
            format!(
                "{short} runs on Node.js. Install Node.js (the LTS version) from \
                 https://nodejs.org, then click Look again."
            ),
            Some("https://nodejs.org"),
        ),
        "rustup" | "cargo" => (
            format!(
                "{short} is installed with {tool}, which comes with Rust. Install Rust from \
                 https://rustup.rs, then click Look again."
            ),
            Some("https://rustup.rs"),
        ),
        "go" => (
            format!(
                "{short} is installed with Go. Install Go from https://go.dev/dl, then click \
                 Look again."
            ),
            Some("https://go.dev/dl"),
        ),
        "dotnet" => (
            format!(
                "{short} is installed with the .NET SDK. Install it from \
                 https://dotnet.microsoft.com/download, then click Look again."
            ),
            Some("https://dotnet.microsoft.com/download"),
        ),
        _ => (
            format!("{tool} is not on your PATH. Install it, then click Look again."),
            None,
        ),
    }
}

/// The install sheet's words and buttons for `o`. `on_path` tells whether a tool is found;
/// `python` is the Python a pip command would use, when one is found.
fn install_words(
    o: &InstallOffer,
    on_path: &dyn Fn(&str) -> bool,
    python: &dyn Fn() -> Option<&'static str>,
) -> InstallWords {
    let about = format!(
        "The {} language server, {}, explains functions in this file when you hover them, \
         completes names and reports problems.",
        o.label, o.program
    );
    let open = |url: &str| {
        let host = url.trim_start_matches("https://");
        let host = host.split('/').next().unwrap_or(host);
        (format!("Open {host}"), InstallChoice::Open(url.to_owned()))
    };
    let look = ("Look again".to_owned(), InstallChoice::LookAgain);
    let cancel = ("Cancel".to_owned(), InstallChoice::Cancel);
    match (&o.command, o.tool()) {
        (Some(c), Some(tool)) if on_path(tool) => InstallWords {
            body: format!("{about}\n\nAtoma Code types this into a terminal tab:\n\n{c}"),
            buttons: vec![
                ("Run in terminal".to_owned(), InstallChoice::Run(c.clone())),
                cancel,
            ],
        },
        (Some(c), Some(tool)) => {
            let (get, url) = missing_tool_words(tool, o.short());
            let mut body = format!(
                "{about}\n\n{get}\n\nAfter that, Atoma Code types this into a terminal tab:\n\n{c}"
            );
            let mut buttons: Vec<(String, InstallChoice)> = url.map(open).into_iter().collect();
            if o.name == "pyright" && tool == "npm" {
                // The PyPI wrapper fetches Node.js itself; `[nodejs]` is the way its README
                // recommends (RobertCraigie/pyright-python).
                let py = python();
                let pip = format!(
                    "{} -m pip install \"pyright[nodejs]\"",
                    py.unwrap_or("python")
                );
                // Install with pip asks that Python where pip puts programs, so the server
                // is found when that folder is not on PATH ([`PipWatch`]).
                let folder = if py.is_some() {
                    "Install with pip runs it in a terminal tab. Atoma Code then finds \
                     pyright-langserver in Python's Scripts folder, on your PATH or not."
                } else {
                    "pip puts pyright-langserver in Python's Scripts folder, which must be on \
                     your PATH."
                };
                body.push_str(&format!(
                    "\n\nOr, without Node.js, with Python's pip (it fetches Node.js for \
                     pyright):\n\n{pip}\n\n{folder}"
                ));
                if let Some(py) = py {
                    buttons.push(("Install with pip".to_owned(), InstallChoice::Pip(py, pip)));
                }
            }
            buttons.extend([look, cancel]);
            InstallWords { body, buttons }
        }
        _ => {
            let body = o.help.clone().unwrap_or_else(|| {
                format!("{about}\n\nInstall it, put it on your PATH, then click Look again.")
            });
            let url = body.find("https://").map(|i| {
                let rest = &body[i..];
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                rest[..end].trim_end_matches(['.', ',', ')', ':'])
            });
            let mut buttons: Vec<(String, InstallChoice)> = url.map(open).into_iter().collect();
            buttons.extend([look, cancel]);
            InstallWords { body, buttons }
        }
    }
}

/// The status after Look again on the install sheet found no server: what is still missing,
/// or that the install can run now.
fn looked_again_words(o: &InstallOffer, on_path: &dyn Fn(&str) -> bool) -> String {
    match o.tool() {
        Some(tool) if on_path(tool) => format!(
            "Found {tool}: Run in terminal installs the {} language server.",
            o.label
        ),
        Some(tool) => format!("Looked again: {tool} is still not on your PATH."),
        None => format!("Looked again: {} is still not on your PATH.", o.program),
    }
}

/// What a finished look ([`App::finish_look`]) does to the install sheet.
#[derive(Debug, PartialEq)]
struct AfterLook {
    /// The sheet's own server was found.
    close_sheet: bool,
    status: Option<String>,
}

/// What a look that found the servers labelled `found` means, with the install sheet open
/// for `offer` or not: servers found are said (with `outside`, a folder they were found in
/// that is not on the user's PATH); else only a Look again (`by_hand`) says what is still
/// missing, or that the install can run now.
fn after_look(
    offer: Option<&InstallOffer>,
    found: &[String],
    by_hand: bool,
    outside: Option<&Path>,
    on_path: &dyn Fn(&str) -> bool,
) -> AfterLook {
    if !found.is_empty() {
        let mut status = format!("{} is installed: starting it.", found.join(", "));
        if let Some(folder) = outside {
            status.push_str(&format!(
                " Its folder, {}, is not on your PATH: add it there, or Atoma Code won't find \
                 it next time.",
                folder.display()
            ));
        }
        return AfterLook {
            close_sheet: offer.is_some_and(|o| found.contains(&o.label)),
            status: Some(status),
        };
    }
    AfterLook {
        close_sheet: false,
        status: offer
            .filter(|_| by_hand)
            .map(|o| looked_again_words(o, on_path)),
    }
}

/// A `PATH` refresh on its own thread (`proc::refresh_path`): the read running, whether
/// Look again asked for it (so its result is said), and when the last one started.
#[derive(Default)]
struct PathRefresh {
    running: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    by_hand: bool,
    started: Option<Instant>,
}

impl PathRefresh {
    /// Starts a read with `read`, unless one is running; `by_hand` marks it, or the running
    /// one, as asked for by Look again.
    fn start(
        &mut self,
        by_hand: bool,
        read: impl FnOnce() -> std::sync::mpsc::Receiver<Vec<PathBuf>>,
    ) {
        self.by_hand |= by_hand;
        if self.running.is_none() {
            self.running = Some(read());
            self.started = Some(Instant::now());
        }
    }

    /// Whether a read started less than `every` ago.
    fn recent(&self, every: Duration) -> bool {
        self.started.is_some_and(|t| t.elapsed() < every)
    }

    /// Once the running read has finished (or its thread died): whether Look again asked
    /// for it. `None` while it runs, or when none does.
    fn finished(&mut self) -> Option<bool> {
        let rx = self.running.as_ref()?;
        if let Err(std::sync::mpsc::TryRecvError::Empty) = rx.try_recv() {
            return None;
        }
        self.running = None;
        Some(std::mem::take(&mut self.by_hand))
    }
}

/// A `pip` install from the install sheet: the server's program, and the folders that
/// Python's pip puts programs in ([`crate::tasks::python_scripts`], asked on a thread). A
/// user install's folder is never on PATH by itself, and python.org's installer leaves
/// both off PATH when "Add python.exe to PATH" is not ticked (the `py` launcher still
/// runs it).
struct PipWatch {
    program: String,
    asking: Option<std::sync::mpsc::Receiver<Vec<PathBuf>>>,
    folders: Vec<PathBuf>,
    /// The folder the program arrived in, once it was put on `PATH` for it.
    added: Option<PathBuf>,
}

impl PipWatch {
    /// Asks `python` for its Scripts folders on a thread; `ctx` repaints when it answers.
    fn ask(python: &'static str, program: String, ctx: &egui::Context) -> PipWatch {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::tasks::python_scripts(python));
            ctx.request_repaint();
        });
        PipWatch {
            program,
            asking: Some(rx),
            folders: Vec::new(),
            added: None,
        }
    }

    /// Takes in Python's answer, and puts on `PATH` the first of its folders the program
    /// is in, unless it is there already. Returns the folder so added, now or before.
    fn look(&mut self) -> Option<PathBuf> {
        if let Some(rx) = &self.asking {
            match rx.try_recv() {
                Ok(folders) => {
                    self.folders = folders;
                    self.asking = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.asking = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.added.is_none() {
            let pathext = std::env::var_os("PATHEXT");
            let home = self.folders.iter().find(|f| {
                std::env::join_paths([f]).is_ok_and(|one| {
                    crate::proc::find_program(&self.program, Some(&one), pathext.as_deref())
                        .is_some()
                })
            });
            if let Some(f) = home
                && !crate::proc::add_to_path(vec![f.clone()]).is_empty()
            {
                self.added = Some(f.clone());
            }
        }
        self.added.clone()
    }

    /// The status when the install watch gives up with the program still missing.
    fn given_up(&self) -> String {
        let folders: Vec<String> = self
            .folders
            .iter()
            .map(|f| f.display().to_string())
            .collect();
        if folders.is_empty() {
            format!(
                "Stopped looking for {}: it is not on your PATH.",
                self.program
            )
        } else {
            format!(
                "Stopped looking for {}: it is not on your PATH or in {}. The terminal tab \
                 shows what pip said.",
                self.program,
                folders.join(" or ")
            )
        }
    }
}

/// Whether a close request stops to ask about changed files (the quit sheet): when nothing
/// keeps their text for next time and the user hasn't already answered.
fn quit_asks(hot_exit: bool, confirmed: bool, any_dirty: bool) -> bool {
    !confirmed && !hot_exit && any_dirty
}

/// The diverged-pull sheet's title and body (§4.31).
fn diverged_words(d: &crate::git::Diverged) -> (String, String) {
    let (b, u) = (&d.branch, &d.upstream);
    let counts = if d.ahead == 1 && d.behind == 1 {
        "1 commit each".to_owned()
    } else {
        format!("{} and {} commits", d.ahead, d.behind)
    };
    let mine = match d.ahead {
        1 => "its 1 commit".to_owned(),
        n => format!("its {n} commits"),
    };
    (
        format!("{b} and {u} have diverged ({counts})."),
        format!(
            "Merge joins them in a merge commit. Rebase puts {mine} on top of {u}. A conflict \
             stops either one for you to resolve."
        ),
    )
}

/// What a window is told, once, when another window owns its folder's session.
fn shared_folder_note(folder: &str) -> String {
    format!(
        "{folder} is open in another Atoma Code window, so this one won't keep unsaved edits \
         for next time."
    )
}

/// The Remove question's body (§4.35), and whether it offers `Apply, then remove`: only
/// when something in the worktree isn't in the folder yet.
fn remove_worktree_words(unapplied: usize, applied_before: bool) -> (String, bool) {
    let since = if applied_before {
        "since the last Apply to folder"
    } else {
        "and never applied to the folder"
    };
    let body = match unapplied {
        0 if applied_before => "Everything in it has been applied. The conversation stays.".into(),
        0 => "It holds no changes. The conversation stays.".into(),
        1 => {
            format!("1 file changed there {since} will be deleted with it. The conversation stays.")
        }
        n => format!(
            "{n} files changed there {since} will be deleted with it. The conversation stays."
        ),
    };
    (body, unapplied > 0)
}

/// The worktree strip's Remove question (§4.35): `Remove worktree` (danger), `Apply, then
/// remove` while something isn't applied, and `Cancel`. Enter answers nothing.
/// `Some(Some(apply_first))` to remove, `Some(None)` cancelled, `None` still open.
fn remove_worktree_sheet(
    ctx: &egui::Context,
    unapplied: usize,
    applied_before: bool,
) -> Option<Option<bool>> {
    let (body, offer_apply) = remove_worktree_words(unapplied, applied_before);
    let mut buttons = vec![("Remove worktree", PillKind::Danger)];
    if offer_apply {
        buttons.push(("Apply, then remove", PillKind::Outlined));
    }
    buttons.push(("Cancel", PillKind::Ghost));
    let title = "Remove the worktree?";
    let chosen = choice_sheet(
        ctx,
        "worktree-sheet",
        "Remove",
        (title, &body),
        &buttons,
        |_| {},
    )?;
    Some(match buttons[chosen].0 {
        "Remove worktree" => Some(false),
        "Apply, then remove" => Some(true),
        _ => None,
    })
}

/// The save before a run (`path` is the active file): a change on disk comes back
/// unwritten, and then nothing may run.
fn save_first(
    editors: &mut Editors,
    path: &Path,
) -> Result<Option<Status>, crate::editor::Conflict> {
    if !editors.is_dirty(path) {
        return Ok(None);
    }
    editors.save_active().transpose()
}

/// The conflict sheet's question (§4.19): one file (`list` false) or Save all's files.
/// `others` is how many dirty files don't conflict. Enter answers nothing, so a stray one
/// never overwrites.
fn conflict_sheet(
    ctx: &egui::Context,
    conflicts: &[crate::editor::Conflict],
    list: bool,
    others: usize,
) -> Option<Answer> {
    let mut buttons: Vec<(&str, PillKind, Answer)> = Vec::new();
    let (title, label) = conflict_title(conflicts);
    let body = if list {
        buttons.push(("Overwrite all", PillKind::Danger, Answer::Overwrite));
        if others > 0 {
            buttons.push(("Save the others", PillKind::Outlined, Answer::Others));
        }
        "Nothing was saved. Overwrite all writes your versions over the disk's."
    } else if conflicts[0].deleted {
        buttons.push(("Overwrite", PillKind::Danger, Answer::Overwrite));
        "Overwrite recreates it with your version."
    } else {
        buttons.push(("Overwrite", PillKind::Danger, Answer::Overwrite));
        buttons.push(("Reload and discard", PillKind::Outlined, Answer::Reload));
        buttons.push(("Compare", PillKind::Outlined, Answer::Compare));
        "Nothing was saved. Overwrite writes your version over the disk's; Reload and \
         discard takes the disk's and drops your edits."
    };
    buttons.push(("Cancel", PillKind::Ghost, Answer::Cancel));
    let names = |ui: &mut Ui| {
        if !list || conflicts.len() < 2 {
            return;
        }
        ui.add_space(6.0);
        for c in conflicts.iter().take(6) {
            let gone = if c.deleted { " (deleted)" } else { "" };
            let text = format!("{}{gone}", file_name(&c.path));
            ui.label(RichText::new(text).color(theme::TEXT_CODE()));
        }
        if conflicts.len() > 6 {
            let more = format!("and {} more", conflicts.len() - 6);
            ui.label(RichText::new(more).color(theme::TEXT_CODE()));
        }
    };
    let pills: Vec<(&str, PillKind)> = buttons.iter().map(|b| (b.0, b.1)).collect();
    let choice = choice_sheet(ctx, "conflict-sheet", label, (&title, body), &pills, names);
    // Swallowed, so it reaches neither a button nor the code behind the sheet.
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    choice.map(|i| buttons[i].2)
}

/// The conflict sheet's title and tag. One file reads the same in the one-file and the
/// list form, so a lone deleted file from Save all still says it was deleted.
fn conflict_title(conflicts: &[crate::editor::Conflict]) -> (String, &'static str) {
    let name = file_name(&conflicts[0].path);
    let title = match conflicts.len() {
        1 if conflicts[0].deleted => format!("{name} was deleted on disk."),
        1 => format!("{name} changed on disk since you started editing it."),
        n => format!("{n} files changed on disk since you started editing them."),
    };
    let tag = if conflicts.iter().all(|c| c.deleted) {
        "Deleted on disk"
    } else {
        "Changed on disk"
    };
    (title, tag)
}

/// Compare from the conflict sheet: the file on disk against the buffer, in the window
/// `Diff against HEAD` uses, with the sheet's answers under it. Esc or × cancels.
fn compare_window(ctx: &egui::Context, path: &Path, rows: &[(char, String)]) -> Option<Answer> {
    let mut open = true;
    let mut answer = None;
    let title = format!("{}: on disk against your edits", file_name(path));
    egui::Window::new(title)
        .id(Id::unique("conflict-compare"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([760.0, 480.0])
        .show(ctx, |ui| {
            // The answers first, so a long diff never hides them.
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 30.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (name, kind, a) in [
                        ("Overwrite", PillKind::Danger, Answer::Overwrite),
                        ("Reload and discard", PillKind::Outlined, Answer::Reload),
                        ("Cancel", PillKind::Ghost, Answer::Cancel),
                    ] {
                        if paint::pill(ui, name, kind, PillSize::Inline).clicked() {
                            answer = Some(a);
                        }
                    }
                },
            );
            ui.add_space(6.0);
            diff_rows(ui, rows, "The file on disk holds your text.");
        });
    if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
        answer = answer.or(Some(Answer::Cancel));
    }
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    answer
}

/// A unified diff's rows (§4.31), `empty` when there are none.
fn diff_rows(ui: &mut Ui, rows: &[(char, String)], empty: &str) {
    if rows.is_empty() {
        ui.label(RichText::new(empty).color(theme::TEXT_MUTED()));
        return;
    }
    egui::ScrollArea::both().auto_shrink([false; 2]).show_rows(
        ui,
        18.0,
        rows.len(),
        |ui, range| {
            for (kind, text) in &rows[range] {
                let colour = match kind {
                    '+' => theme::ACCENT(),
                    '-' => theme::ERROR(),
                    '@' => theme::TEXT_MUTED(),
                    _ => theme::TEXT_CODE(),
                };
                ui.label(
                    RichText::new(format!("{kind}{}", text.trim_end_matches(['\n', '\r'])))
                        .font(theme::mono(12.0))
                        .color(colour),
                );
            }
        },
    );
}

fn emath_cubic_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The status-bar chip of the file's known language server when it isn't running (§4.28):
/// not installed, or waiting for trust. By its label, not its `[lsp.<name>]` key.
fn server_chip_text(label: &str, waits: bool) -> String {
    if waits {
        format!("{label} server waits for trust")
    } else {
        format!("{label} server not installed")
    }
}

/// The Roblox types chip (§4.28, ADR 0012 decision 9 amended 2026-11-16), for a file the
/// built-in Luau serves without the definitions: its text, whether it is in error colours,
/// and its tooltip. None while it is hidden for the folder, or not needed.
fn roblox_chip(
    missing: bool,
    not_roblox: bool,
    downloading: bool,
    error: Option<&str>,
) -> Option<(String, bool, String)> {
    const HIDE: &str = "Right-click if this isn't a Roblox project.";
    if !missing || not_roblox {
        return None;
    }
    Some(match (downloading, error) {
        (true, _) => (
            "Downloading Roblox types…".into(),
            false,
            "Downloading globalTypes.None.d.luau and en-us.json from luau-lsp's site.".into(),
        ),
        (false, Some(e)) => (
            "Roblox types download failed · Retry".into(),
            true,
            format!("{e}\nClick to try again. {HIDE}"),
        ),
        (false, None) => (
            "Roblox types missing · Download".into(),
            false,
            format!(
                "Without luau-lsp's Roblox type definitions, game, workspace and the Roblox \
                 classes complete nothing. Click to download them (about 8 MB). It needs curl, \
                 which Windows 10 1803+, macOS and most Linux have. {HIDE}"
            ),
        ),
    })
}

/// The link chip's look and text for each state (§4.4).
fn link_chip(
    status: &LinkStatus,
    port: u16,
    folder: Option<&str>,
) -> (ChipStyle, ChipGlyph, String, String, Sense) {
    match status {
        LinkStatus::Waiting => (
            ChipStyle {
                fill: theme::BG_RAISED(),
                border: theme::LINE_STRONG(),
                text: theme::TEXT_SECONDARY(),
                hover_fill: None,
            },
            ChipGlyph::DottedRing,
            format!("Waiting for {STUDIO_NAME}"),
            format!("Listening on 127.0.0.1:{port}. Start {STUDIO_NAME} and open this project."),
            Sense::hover(),
        ),
        LinkStatus::Connected { name } => (
            ChipStyle {
                fill: theme::ACCENT_WASH(),
                border: theme::ACCENT().gamma_multiply(0.35),
                text: theme::TEXT_PRIMARY(),
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::ACCENT_DOT()),
            format!("{STUDIO_NAME} · {name}"),
            format!("Connected to {STUDIO_NAME}. Project: {name}."),
            Sense::hover(),
        ),
        LinkStatus::Mismatch { other } => (
            ChipStyle {
                fill: theme::WARN_WASH(),
                border: theme::WARN_LINE(),
                text: theme::WARN(),
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::WARN()),
            format!("Project mismatch · {other}"),
            format!(
                "{STUDIO_NAME} has \"{other}\" open, but this folder is \"{}\". Open the matching folder (Ctrl+O) or switch projects in {STUDIO_NAME}.",
                folder.unwrap_or("none")
            ),
            Sense::hover(),
        ),
        LinkStatus::PortBusy => (
            ChipStyle {
                fill: theme::ERROR_WASH(),
                border: theme::ERROR_LINE(),
                text: theme::ERROR(),
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::ERROR()),
            format!("Port {port} busy · Retry"),
            format!(
                "Another program is using port {port}, so {STUDIO_NAME} can't connect. Close that program, then click to retry."
            ),
            Sense::click(),
        ),
    }
}

/// `tasks` followed by the tasks the folder's own build files imply (ADR 0021 decision 1).
/// A detected task whose name is taken is left out, and it is the default or the run task
/// only when no task before it is.
fn with_detected(mut tasks: Vec<crate::tasks::Task>, root: &Path) -> Vec<crate::tasks::Task> {
    for mut t in crate::tasks::detect(root) {
        if tasks.iter().any(|x| x.name == t.name) {
            continue;
        }
        t.default &= !tasks.iter().any(|x| x.default);
        t.run &= !tasks.iter().any(|x| x.run);
        tasks.push(t);
    }
    tasks
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `Couldn't save {name}: {err}` becomes `{err}` for the sheet's inline error.
fn strip_couldnt(text: &str) -> String {
    text.split_once(": ")
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| text.to_string())
}

/// Canonical path without Windows' `\\?\` prefix (kept for UNC paths).
fn clean_canonical(p: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    let s = c.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => Some(PathBuf::from(rest)),
        _ => Some(c),
    }
}

/// Compares the project path rustudio sent with the open folder: canonical when possible,
/// separators normalised, case-insensitive on Windows.
fn same_folder(project: &str, root: &Path) -> bool {
    let norm = |p: &Path| {
        let p = clean_canonical(p).unwrap_or_else(|| p.to_path_buf());
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(Path::new(project)) == norm(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The folder's own tasks win over the detected ones: by name, and for the default and
    /// run roles (ADR 0021 decision 1).
    #[test]
    fn detected_tasks_come_after_the_folders_own() {
        let dir = std::env::temp_dir().join(format!("atomacode-detected-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = 'a'\n").unwrap();
        let own = "[[task]]\nname = 'cargo run'\ncommand = 'cargo run --release'\n\
                   [[task]]\nname = 'all'\ncommand = 'just all'\ndefault = true\n";
        let own = crate::tasks::parse(own, &[]).unwrap();
        let tasks = with_detected(own, &dir);
        let _ = std::fs::remove_dir_all(&dir);
        let names: Vec<&str> = tasks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "cargo run",
                "all",
                "cargo build",
                "cargo test",
                "cargo check",
                "cargo clippy"
            ]
        );
        // The folder's own `cargo run` stays as written; its default stays the only one.
        assert_eq!(tasks[0].command.as_deref(), Some("cargo run --release"));
        let defaults: Vec<&str> = tasks
            .iter()
            .filter(|t| t.default)
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(defaults, ["all"]);
        // The detected run task was the one left out, so nothing is the run task.
        assert!(tasks.iter().all(|t| !t.run));
    }

    /// The bottom panel keeps the height it is dragged to, and starts at the height it is
    /// given (owner, 2026-11-15). The control shows what happened before: a panel whose
    /// content takes no layout space falls to its smallest size.
    #[test]
    fn the_bottom_panel_keeps_the_height_it_is_dragged_to() {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 800.0));
        let run = |fill: bool| {
            let ctx = egui::Context::default();
            theme::choose(&ctx, false);
            move |events: Vec<egui::Event>| -> f32 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                };
                let mut height = 0.0;
                let mut out = ctx.run_ui(input, |ui| {
                    let r = bottom_panel(180.0, 480.0).show(ui, |ui| {
                        // A tab: it paints, and takes no space.
                        if fill {
                            fill_panel(ui);
                        }
                        ui.painter()
                            .rect_filled(ui.max_rect(), 0.0, theme::BG_PANEL());
                    });
                    height = r.response.rect.height();
                });
                out.textures_delta.clear();
                height
            }
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        // Drags the panel's top edge 120px up, and gives the height three frames later.
        let drag = |frame: &dyn Fn(Vec<egui::Event>) -> f32, from: f32| {
            let edge = egui::pos2(500.0, 800.0 - from);
            let up = edge - vec2(0.0, 120.0);
            frame(vec![egui::Event::PointerMoved(edge)]);
            frame(vec![button(edge, true)]);
            frame(vec![egui::Event::PointerMoved(edge - vec2(0.0, 60.0))]);
            frame(vec![egui::Event::PointerMoved(up)]);
            frame(vec![button(up, false)]);
            frame(vec![]);
            frame(vec![]);
            frame(vec![])
        };
        let frame = run(true);
        assert_eq!(frame(vec![]), 180.0, "the height it is given");
        assert_eq!(frame(vec![]), 180.0);
        let dragged = drag(&frame, 180.0);
        assert!(
            (dragged - 300.0).abs() <= 1.0,
            "it stays where it was dragged: {dragged}"
        );
        // And down again, freely.
        let edge = egui::pos2(500.0, 800.0 - dragged);
        frame(vec![egui::Event::PointerMoved(edge)]);
        frame(vec![button(edge, true)]);
        let down = edge + vec2(0.0, 80.0);
        frame(vec![egui::Event::PointerMoved(down)]);
        frame(vec![button(down, false)]);
        let lower = frame(vec![]);
        assert!((lower - (dragged - 80.0)).abs() <= 1.0, "{lower}");
        // The control: the same panel without the fill.
        let frame = run(false);
        frame(vec![]);
        assert_eq!(frame(vec![]), 96.0, "it never had its height");
        assert_eq!(drag(&frame, 96.0), 96.0, "and it snapped back after a drag");
    }

    /// Two windows on one folder (ADR 0007 decision 4, amended 2026-11-16): the one that
    /// finds the lock held asks before quitting with a changed file, as with hot exit off;
    /// the one holding it doesn't.
    #[test]
    fn quitting_dirty_asks_where_another_window_owns_the_session() {
        let state = std::env::temp_dir().join(format!("atomacode-quitlock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        let folder = Path::new("C:/game");
        let first = session::lock(&state, folder).expect("free");
        let held = session::lock(&state, folder).is_err();
        assert!(held);
        let (owner, second) = (
            session::hot_exit(true, false),
            session::hot_exit(true, held),
        );
        assert!(!quit_asks(owner, false, true), "the owner keeps the edits");
        assert!(quit_asks(second, false, true), "the second window asks");
        assert!(!quit_asks(second, true, true), "once answered, it quits");
        assert!(!quit_asks(second, false, false), "nothing to lose");
        assert!(quit_asks(session::hot_exit(false, false), false, true));
        assert_eq!(
            shared_folder_note("game"),
            "game is open in another Atoma Code window, so this one won't keep unsaved edits \
             for next time."
        );
        drop(first);
        let _ = std::fs::remove_dir_all(&state);
    }

    /// The install sheet in plain words (§4.28, user study item lang-28): a missing tool says
    /// where to get it, with its page and Look again; pyright also offers pip, as a button
    /// only when a Python is found.
    #[test]
    fn the_install_sheet_says_where_to_get_a_missing_tool() {
        let offer = |name: &str, label: &str, program: &str, command: Option<&str>| InstallOffer {
            name: name.into(),
            label: label.into(),
            program: program.into(),
            command: command.map(String::from),
            help: None,
        };
        let pyright = offer(
            "pyright",
            "Python (pyright)",
            "pyright-langserver",
            Some("npm install -g pyright"),
        );
        let (none, all) = (|_: &str| false, |_: &str| true);
        let (no_python, python) = (|| None, || Some("py"));
        let names = |w: &InstallWords| -> Vec<String> {
            w.buttons.iter().map(|(b, _)| b.clone()).collect()
        };
        // npm is there: the command runs in a terminal.
        let w = install_words(&pyright, &all, &no_python);
        assert_eq!(names(&w), ["Run in terminal", "Cancel"]);
        assert_eq!(
            w.buttons[0].1,
            InstallChoice::Run("npm install -g pyright".into())
        );
        assert!(
            w.body
                .ends_with("Atoma Code types this into a terminal tab:\n\nnpm install -g pyright")
        );
        // npm is missing: Node.js and where to get it; pip as text only, with no Python.
        let w = install_words(&pyright, &none, &no_python);
        assert_eq!(names(&w), ["Open nodejs.org", "Look again", "Cancel"]);
        assert_eq!(
            w.buttons[0].1,
            InstallChoice::Open("https://nodejs.org".into())
        );
        assert_eq!(w.buttons[1].1, InstallChoice::LookAgain);
        for words in [
            "pyright runs on Node.js. Install Node.js (the LTS version) from https://nodejs.org, \
             then click Look again.",
            "After that, Atoma Code types this into a terminal tab:\n\nnpm install -g pyright",
            "Or, without Node.js, with Python's pip",
            "python -m pip install \"pyright[nodejs]\"",
            "pip puts pyright-langserver in Python's Scripts folder, which must be on your PATH.",
        ] {
            assert!(w.body.contains(words), "{words}: {}", w.body);
        }
        assert!(!w.body.contains("start Atoma Code again"));
        // With a Python, pip is a button too, with that Python.
        let w = install_words(&pyright, &none, &python);
        assert_eq!(
            names(&w),
            [
                "Open nodejs.org",
                "Install with pip",
                "Look again",
                "Cancel"
            ]
        );
        assert_eq!(
            w.buttons[1].1,
            InstallChoice::Pip("py", "py -m pip install \"pyright[nodejs]\"".into())
        );
        assert!(
            w.body.ends_with(
                "Install with pip runs it in a terminal tab. Atoma Code then finds \
                 pyright-langserver in Python's Scripts folder, on your PATH or not."
            ),
            "{}",
            w.body
        );
        // The other tools, each with its page; only pyright has pip.
        for (name, label, program, command, page, button, words) in [
            (
                "typescript",
                "JavaScript and TypeScript",
                "typescript-language-server",
                "npm install -g typescript-language-server typescript@6",
                "https://nodejs.org",
                "Open nodejs.org",
                "typescript-language-server runs on Node.js.",
            ),
            (
                "rust-analyzer",
                "Rust (rust-analyzer)",
                "rust-analyzer",
                "rustup component add rust-analyzer",
                "https://rustup.rs",
                "Open rustup.rs",
                "rust-analyzer is installed with rustup, which comes with Rust. Install Rust \
                 from https://rustup.rs, then click Look again.",
            ),
            (
                "taplo",
                "TOML (taplo)",
                "taplo",
                "cargo install --features lsp --locked taplo-cli",
                "https://rustup.rs",
                "Open rustup.rs",
                "taplo is installed with cargo, which comes with Rust.",
            ),
            (
                "gopls",
                "Go (gopls)",
                "gopls",
                "go install golang.org/x/tools/gopls@latest",
                "https://go.dev/dl",
                "Open go.dev",
                "gopls is installed with Go. Install Go from https://go.dev/dl, then click Look \
                 again.",
            ),
            (
                "csharp",
                "C# (csharp-ls)",
                "csharp-ls",
                "dotnet tool install --global csharp-ls",
                "https://dotnet.microsoft.com/download",
                "Open dotnet.microsoft.com",
                "csharp-ls is installed with the .NET SDK. Install it from \
                 https://dotnet.microsoft.com/download, then click Look again.",
            ),
        ] {
            let w = install_words(&offer(name, label, program, Some(command)), &none, &python);
            assert_eq!(names(&w), [button, "Look again", "Cancel"], "{name}");
            assert_eq!(w.buttons[0].1, InstallChoice::Open(page.into()), "{name}");
            assert!(w.body.contains(words), "{name}: {}", w.body);
            assert!(!w.body.contains("pip"), "{name}");
        }
        // A tool with no known page: Look again only.
        let w = install_words(
            &offer("x", "X", "x-ls", Some("brew install x-ls")),
            &none,
            &python,
        );
        assert_eq!(names(&w), ["Look again", "Cancel"]);
        assert!(
            w.body
                .contains("brew is not on your PATH. Install it, then click Look again.")
        );
        // Every known server's sheet, with nothing on PATH: its page and Look again, never a
        // restart; a server with no one-line install keeps its own sentence.
        let all_known = crate::ext::builtin();
        let known = all_known
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        for p in &known.programs {
            let o = InstallOffer {
                name: p.name.clone(),
                label: p.label.clone(),
                program: p.command.clone(),
                command: p.install.clone(),
                help: p.install_help.clone(),
            };
            let w = install_words(&o, &none, &no_python);
            let b = names(&w);
            assert!(b[0].starts_with("Open "), "{}: {b:?}", p.name);
            assert_eq!(b[b.len() - 2..], ["Look again", "Cancel"], "{}", p.name);
            assert!(!w.body.to_lowercase().contains("start atoma"), "{}", w.body);
            if let Some(help) = &p.install_help {
                assert_eq!(&w.body, help);
            }
        }
        let zls = known.programs.iter().find(|p| p.name == "zls").unwrap();
        let w = install_words(
            &InstallOffer {
                name: "zls".into(),
                label: zls.label.clone(),
                program: zls.command.clone(),
                command: None,
                help: zls.install_help.clone(),
            },
            &none,
            &no_python,
        );
        assert_eq!(
            w.buttons[0],
            (
                "Open zigtools.org".into(),
                InstallChoice::Open("https://zigtools.org/zls/install/".into())
            )
        );
        // What Look again says when the server is still missing.
        assert_eq!(
            looked_again_words(&pyright, &none),
            "Looked again: npm is still not on your PATH."
        );
        assert_eq!(
            looked_again_words(&pyright, &all),
            "Found npm: Run in terminal installs the Python (pyright) language server."
        );
    }

    /// Look again and the install watch (§4.28, user study item lang-28): a finished `PATH`
    /// read is taken once; the sheet says what is missing only when Look again asked,
    /// switches to Run in terminal once the tool is found, and closes when its own server is
    /// found, in a pip Scripts folder that is not on PATH too.
    #[test]
    fn look_again_closes_the_sheet_only_when_its_server_is_found() {
        use std::sync::mpsc::channel;
        // The refresh: nothing running, running, finished (once), its thread gone.
        let mut refresh = PathRefresh::default();
        assert_eq!(refresh.finished(), None);
        assert!(!refresh.recent(Duration::from_secs(30)));
        let (tx, rx) = channel();
        refresh.start(false, || rx);
        refresh.start(true, || panic!("one read at a time"));
        assert!(refresh.recent(Duration::from_secs(30)));
        assert_eq!(refresh.finished(), None, "still running");
        tx.send(Vec::new()).unwrap();
        assert_eq!(refresh.finished(), Some(true), "Look again asked meanwhile");
        assert_eq!(refresh.finished(), None, "taken once");
        let (tx, rx) = channel::<Vec<PathBuf>>();
        refresh.start(false, || rx);
        drop(tx);
        assert_eq!(refresh.finished(), Some(false));

        // A made-up tool and server, in folders that are not on PATH yet.
        let root = std::env::temp_dir().join(format!("atomacode-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let exe = |dir: &Path, name: &str| {
            std::fs::create_dir_all(dir).unwrap();
            let file = dir.join(if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_owned()
            });
            std::fs::write(&file, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        };
        let id = std::process::id();
        let (tool, server) = (
            format!("atomacode-look-tool-{id}"),
            format!("atomacode-look-ls-{id}"),
        );
        let offer = InstallOffer {
            name: "fake".into(),
            label: "Fake (fake-ls)".into(),
            program: server.clone(),
            command: Some(format!("{tool} install fake-ls")),
            help: None,
        };
        let on_path = |t: &str| crate::proc::find(t).is_some();
        let look = |found: &[String], by_hand, outside: Option<&Path>| {
            after_look(Some(&offer), found, by_hand, outside, &on_path)
        };
        // Nothing yet: Look again says the tool is missing; the watch and the focus don't.
        assert_eq!(
            look(&[], true, None),
            AfterLook {
                close_sheet: false,
                status: Some(format!("Looked again: {tool} is still not on your PATH.")),
            }
        );
        assert_eq!(look(&[], false, None).status, None);
        assert_eq!(
            after_look(None, &[], true, None, &on_path),
            AfterLook {
                close_sheet: false,
                status: None
            }
        );
        // The tool arrives: the sheet offers to run the install.
        let tool_dir = root.join("tool");
        exe(&tool_dir, &tool);
        assert!(!crate::proc::add_to_path(vec![tool_dir]).is_empty());
        assert_eq!(
            look(&[], true, None).status,
            Some(format!(
                "Found {tool}: Run in terminal installs the Fake (fake-ls) language server."
            ))
        );
        let words = install_words(&offer, &on_path, &|| None);
        assert_eq!(words.buttons[0].0, "Run in terminal");
        // The server arrives in a pip Scripts folder that is not on PATH: it goes on PATH,
        // the sheet closes and the status says to add the folder.
        let (none, scripts) = (root.join("Scripts"), root.join("user").join("Scripts"));
        let (tx, rx) = channel();
        let mut pip = PipWatch {
            program: server.clone(),
            asking: Some(rx),
            folders: Vec::new(),
            added: None,
        };
        assert_eq!(pip.look(), None, "Python hasn't answered");
        tx.send(vec![none, scripts.clone()]).unwrap();
        assert_eq!(pip.look(), None, "not installed yet");
        assert!(pip.given_up().contains(&scripts.display().to_string()));
        exe(&scripts, &server);
        assert!(!on_path(&server));
        assert_eq!(pip.look().as_deref(), Some(scripts.as_path()));
        assert!(on_path(&server), "found by every look from now on");
        assert_eq!(pip.look().as_deref(), Some(scripts.as_path()), "kept");
        let found = ["Fake (fake-ls)".to_owned()];
        assert_eq!(
            look(&found, false, Some(&scripts)),
            AfterLook {
                close_sheet: true,
                status: Some(format!(
                    "Fake (fake-ls) is installed: starting it. Its folder, {}, is not on your \
                     PATH: add it there, or Atoma Code won't find it next time.",
                    scripts.display()
                )),
            }
        );
        // Another server found: said, and this sheet stays open.
        assert_eq!(
            look(&["Other".to_owned()], true, None),
            AfterLook {
                close_sheet: false,
                status: Some("Other is installed: starting it.".into()),
            }
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The worktree's Remove question (§4.35): it counts what isn't applied, offers Apply
    /// first only then, and Enter doesn't remove anything.
    #[test]
    fn the_remove_worktree_question_counts_and_ignores_enter() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let frame = |key: Option<Key>| {
            let events = key.map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900.0, 600.0),
                )),
                events: events.into_iter().collect(),
                ..Default::default()
            };
            let mut answer = None;
            let mut out = ctx.run_ui(input, |ui| {
                answer = remove_worktree_sheet(ui.ctx(), 3, true);
            });
            out.textures_delta.clear();
            answer
        };
        assert_eq!(frame(None), None);
        assert_eq!(frame(Some(Key::Enter)), None, "Enter removes nothing");
        assert_eq!(frame(Some(Key::Escape)), Some(None), "Esc cancels");
        assert_eq!(
            remove_worktree_words(3, true),
            (
                "3 files changed there since the last Apply to folder will be deleted with it. \
                 The conversation stays."
                    .into(),
                true
            )
        );
        assert_eq!(
            remove_worktree_words(1, false).0,
            "1 file changed there and never applied to the folder will be deleted with it. \
             The conversation stays."
        );
        assert_eq!(
            remove_worktree_words(0, true),
            (
                "Everything in it has been applied. The conversation stays.".into(),
                false
            )
        );
    }

    /// The diverged-pull sheet names both sides and their commits (§4.31).
    #[test]
    fn the_diverged_pull_sheet_words() {
        let d = |ahead, behind| crate::git::Diverged {
            branch: "main".into(),
            upstream: "origin/main".into(),
            ahead,
            behind,
        };
        let (title, body) = diverged_words(&d(2, 3));
        assert_eq!(
            title,
            "main and origin/main have diverged (2 and 3 commits)."
        );
        assert!(
            body.contains("puts its 2 commits on top of origin/main"),
            "{body}"
        );
        let (title, body) = diverged_words(&d(1, 1));
        assert_eq!(title, "main and origin/main have diverged (1 commit each).");
        assert!(body.contains("its 1 commit on top"), "{body}");
    }

    /// The trust question is not answered by Enter; other confirmations are (§4.22).
    #[test]
    fn enter_confirms_a_sheet_only_when_it_may() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let frame = |key: Option<Key>, enter_confirms: bool| {
            let events = key.map(|key| egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900.0, 600.0),
                )),
                events: events.into_iter().collect(),
                ..Default::default()
            };
            let mut answer = None;
            let mut out = ctx.run_ui(input, |ui| {
                let names = ("Trust this folder", "Not now");
                answer = sheet(
                    ui.ctx(),
                    "t",
                    "Trust",
                    "Do you trust x?",
                    "Body.",
                    names,
                    enter_confirms,
                );
            });
            out.textures_delta.clear();
            answer
        };
        assert_eq!(frame(None, false), None);
        assert_eq!(frame(Some(Key::Enter), false), None, "Enter is not a yes");
        assert_eq!(frame(Some(Key::Escape), false), Some(false));
        assert_eq!(frame(None, true), None);
        assert_eq!(frame(Some(Key::Enter), true), Some(true));
        // Restore all's sheet draws its file list and checkbox under the body.
        let mut drawn = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let extra = |ui: &mut Ui| drawn = ui.checkbox(&mut true, "Also").rect.height() > 0.0;
            let _ = sheet_with(
                ui.ctx(),
                "r",
                "Restore",
                ("T", "B"),
                ("Restore", "Cancel"),
                false,
                extra,
            );
        });
        out.textures_delta.clear();
        assert!(drawn);
    }

    /// The conflict sheet and its Compare window: Enter never overwrites; Esc cancels.
    #[test]
    fn enter_never_overwrites_a_file_that_changed_on_disk() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let key = |key: Key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let conflicts = [crate::editor::Conflict {
            path: PathBuf::from("a.luau"),
            deleted: false,
        }];
        let rows = crate::diff::unified("theirs\n", "mine\n", 3);
        let frame = |events: Vec<egui::Event>, list: bool, compare: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut answer = None;
            let mut out = ctx.run_ui(input, |ui| {
                answer = if compare {
                    compare_window(ui.ctx(), &conflicts[0].path, &rows)
                } else {
                    conflict_sheet(ui.ctx(), &conflicts, list, 1)
                };
            });
            out.textures_delta.clear();
            answer
        };
        for (list, compare) in [(false, false), (true, false), (false, true)] {
            assert_eq!(frame(vec![], list, compare), None);
            assert_eq!(
                frame(vec![key(Key::Enter)], list, compare),
                None,
                "{list} {compare}"
            );
            assert_eq!(
                frame(vec![key(Key::Escape)], list, compare),
                Some(Answer::Cancel)
            );
        }
    }

    /// A lone deleted file says it was deleted, from Save all's list too; the tag follows.
    #[test]
    fn the_conflict_sheet_names_a_deleted_file_as_deleted() {
        let c = |name: &str, deleted| crate::editor::Conflict {
            path: PathBuf::from(name),
            deleted,
        };
        let one = conflict_title(&[c("a.luau", true)]);
        assert_eq!(
            one,
            ("a.luau was deleted on disk.".into(), "Deleted on disk")
        );
        let changed = conflict_title(&[c("a.luau", false)]);
        assert_eq!(
            changed,
            (
                "a.luau changed on disk since you started editing it.".into(),
                "Changed on disk"
            )
        );
        let (title, tag) = conflict_title(&[c("a.luau", true), c("b.luau", false)]);
        assert_eq!(
            title,
            "2 files changed on disk since you started editing them."
        );
        assert_eq!(tag, "Changed on disk");
        assert_eq!(
            conflict_title(&[c("a", true), c("b", true)]).1,
            "Deleted on disk"
        );
    }

    /// The save before Run, Debug or a test run writes nothing over a change on disk, and
    /// says so, so the caller doesn't start the run.
    #[test]
    fn the_save_before_a_run_stops_on_a_change_on_disk() {
        let dir = std::env::temp_dir().join(format!("atomacode-run-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("main.py");
        std::fs::write(&p, "print(1)\n").unwrap();
        let mut e = Editors::new();
        e.open(&p).unwrap();
        assert_eq!(save_first(&mut e, &p), Ok(None), "clean: nothing to save");
        let b = &mut e.bufs[0];
        b.text.insert("# mine\n", 0.0);
        b.dirty = true;
        std::fs::write(&p, "print(2)\n").unwrap();
        let r = save_first(&mut e, &p);
        let disk = std::fs::read_to_string(&p).unwrap();
        e.resolve(&p);
        let after = save_first(&mut e, &p);
        let written = std::fs::read_to_string(&p).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.is_err(), "{r:?}");
        assert_eq!(disk, "print(2)\n", "the other writer's bytes stay");
        // Overwrite resolved it: the run's save then writes.
        assert!(matches!(after, Ok(Some(s)) if !s.error));
        assert_eq!(written, "# mine\nprint(1)\n");
    }

    /// Format on save through the file's language server (user study item lang-05): Ctrl+S
    /// saves once the server's edits are in; a server that doesn't answer in time, or typing
    /// during the wait, saves what is on screen and cancels the format.
    #[test]
    fn format_on_save_waits_for_the_language_server() {
        use crate::lsp::tests::{fake_lsp, open, temp_folder};
        let ctx = egui::Context::default();
        let root = temp_folder("format-save");
        let (mut e, p) = open(&root, "F.luau", "local  x = 1\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        // One frame as the app runs it: answers, then the edits applied.
        let frame = |intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors| {
            let mut ev = Vec::new();
            lsp.poll(&mut ev);
            lsp.sync(e, &mut ev);
            let mut out = Vec::new();
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = intel.frame(ui.ctx(), lsp, e)
            });
            full.textures_delta.clear();
            for ev in out {
                if let IntelEvent::Edit { files, .. } = ev {
                    assert!(crate::intel::apply_edits(e, &files).is_empty());
                }
            }
        };
        let end = Instant::now() + Duration::from_secs(10);
        while seen.lock().unwrap().texts.is_empty() {
            frame(&mut intel, &mut lsp, &mut e);
            assert!(Instant::now() < end, "the server didn't start");
            std::thread::sleep(Duration::from_millis(5));
        }
        let ask = |intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors, wait: Duration| {
            e.bufs[0].dirty = true;
            assert!(intel.format(lsp, e));
            FormatSave {
                path: p.clone(),
                revision: e.bufs[0].text.revision(),
                until: Instant::now() + wait,
            }
        };
        let disk = || std::fs::read_to_string(&p).unwrap();
        let ok = |saved: &Saved| match saved {
            Some(Ok(s)) if !s.error => s.text.clone(),
            other => panic!("{other:?}"),
        };

        // The server answers: its edits are applied, then saved.
        let w = ask(&mut intel, &mut lsp, &mut e, Duration::from_secs(10));
        assert!(!w.due(&intel, &e, Instant::now()), "it waits");
        while !w.due(&intel, &e, Instant::now()) {
            frame(&mut intel, &mut lsp, &mut e);
            std::thread::sleep(Duration::from_millis(5));
        }
        let saved = w.save(&mut intel, &mut lsp, &mut e);
        assert_eq!(ok(&saved), "Saved F.luau");
        assert_eq!(disk(), "-- 4 false\nlocal x = 1\n");

        // No answer in time (a wait of zero, asked before the answer is read): saved as it
        // is, the format cancelled, and the status bar names the server.
        e.replace_text(0, "local  y = 2\n");
        let w = ask(&mut intel, &mut lsp, &mut e, Duration::ZERO);
        assert!(w.due(&intel, &e, Instant::now()));
        let saved = w.save(&mut intel, &mut lsp, &mut e);
        assert_eq!(
            ok(&saved),
            "Saved without formatting: Fake didn't answer in time."
        );
        assert_eq!(disk(), "local  y = 2\n");
        assert!(!intel.format_waiting(&p), "cancelled");
        // Its late answer changes nothing.
        for _ in 0..20 {
            frame(&mut intel, &mut lsp, &mut e);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(e.bufs[0].text.text(), "local  y = 2\n");

        // No answer in time and the write fails (a read-only file): the error stays, not a
        // word that it was saved.
        e.replace_text(0, "local  y = 4\n");
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms.clone()).unwrap();
        let w = ask(&mut intel, &mut lsp, &mut e, Duration::ZERO);
        let saved = w.save(&mut intel, &mut lsp, &mut e);
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&p, perms).unwrap();
        assert!(
            matches!(&saved, Some(Ok(s)) if s.error
                && s.text.starts_with("Couldn't save F.luau: ")
                && !s.text.contains("answer")),
            "{saved:?}"
        );
        assert_eq!(disk(), "local  y = 2\n");
        assert!(e.bufs[0].dirty);
        e.bufs[0].save_error = None;

        // Typing during the wait: what is on screen is saved, unformatted, with no note.
        let w = ask(&mut intel, &mut lsp, &mut e, Duration::from_secs(10));
        e.replace_text(0, "local  y = 3\n");
        assert!(w.due(&intel, &e, Instant::now()));
        let saved = w.save(&mut intel, &mut lsp, &mut e);
        assert_eq!(ok(&saved), "Saved F.luau");
        assert_eq!(disk(), "local  y = 3\n");
        assert!(!intel.format_waiting(&p));
        lsp.shutdown();
    }

    /// Ctrl+S's steps with format on save (user study item lang-05, [`ctrl_s`]): a server
    /// not ready yet saves at once; the disk check comes before the server is asked; a
    /// second Ctrl+S on the waiting file does nothing; Ctrl+S on another file saves the
    /// waiting one first; a `null` answer saves the text as it is; with format on save off,
    /// or nothing to format it with, the file is saved at once.
    #[test]
    fn ctrl_s_with_format_on_save() {
        use crate::lsp::tests::{fake_lsp, open, temp_folder};
        let ctx = egui::Context::default();
        let root = temp_folder("ctrl-s");
        let (mut e, p) = open(&root, "F.luau", "local  x = 1\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut intel = Intel::default();
        let mut waiting = None;
        let frame = |intel: &mut Intel, lsp: &mut Lsp, e: &mut Editors| {
            let mut ev = Vec::new();
            lsp.poll(&mut ev);
            lsp.sync(e, &mut ev);
            let mut out = Vec::new();
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = intel.frame(ui.ctx(), lsp, e)
            });
            full.textures_delta.clear();
            for ev in out {
                if let IntelEvent::Edit { files, .. } = ev {
                    assert!(crate::intel::apply_edits(e, &files).is_empty());
                }
            }
        };
        let disk = |p: &Path| std::fs::read_to_string(p).unwrap();
        let saved_ok = |r: &(Option<Saved>, CtrlS), earlier: bool| {
            assert_eq!(r.0.is_some(), earlier, "{r:?}");
            matches!(&r.1, CtrlS::Saved(Some(Ok(s))) if !s.error)
        };

        // The server isn't ready yet: saved at once, unformatted.
        e.replace_text(0, "local  x = 2\n");
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(saved_ok(&r, false), "{r:?}");
        assert_eq!(disk(&p), "local  x = 2\n");
        let end = Instant::now() + Duration::from_secs(10);
        while seen.lock().unwrap().texts.is_empty() {
            frame(&mut intel, &mut lsp, &mut e);
            assert!(Instant::now() < end, "the server didn't start");
            std::thread::sleep(Duration::from_millis(5));
        }

        // Format on save off: saved at once, nothing asked.
        e.replace_text(0, "local  x = 3\n");
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, false, false);
        assert!(saved_ok(&r, false), "{r:?}");
        assert!(!intel.format_waiting(&p));

        // Changed on disk: the conflict comes back before the server is asked.
        e.replace_text(0, "local  x = 4\n");
        std::fs::write(&p, "other\n").unwrap();
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(matches!(r, (None, CtrlS::Conflict(_))), "{r:?}");
        assert!(!intel.format_waiting(&p) && waiting.is_none());
        assert_eq!(disk(&p), "other\n");
        e.resolve(&p);

        // Asked: the save waits; a second Ctrl+S on it does nothing.
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(matches!(r, (None, CtrlS::Waits)), "{r:?}");
        assert!(intel.format_waiting(&p));
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(matches!(r, (None, CtrlS::Nothing)), "{r:?}");
        assert!(waiting.as_ref().is_some_and(|w| w.path == p));
        assert_eq!(disk(&p), "other\n", "nothing written yet");

        // Ctrl+S on another file (a .txt nothing formats) while F waits: F is saved first,
        // unformatted, with the server's note, then the other file at once.
        let q = root.join("notes.txt");
        std::fs::write(&q, "a\n").unwrap();
        e.open(&q).unwrap();
        let qi = e.bufs.iter().position(|b| b.path == q).unwrap();
        e.replace_text(qi, "b\n");
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(saved_ok(&r, true), "{r:?}");
        assert!(
            matches!(&r.0, Some(Some(Ok(s))) if s.text == "Saved without formatting: Fake didn't answer in time."),
            "{r:?}"
        );
        assert!(waiting.is_none() && !intel.format_waiting(&p));
        assert_eq!(disk(&p), "local  x = 4\n");
        assert_eq!(disk(&q), "b\n");

        // A `null` answer: no edit, saved as it is.
        e.open(&p).unwrap();
        e.replace_text(0, "local  x = 5 -- as is\n");
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, false);
        assert!(matches!(r, (None, CtrlS::Waits)), "{r:?}");
        let end = Instant::now() + Duration::from_secs(10);
        while !waiting.as_ref().unwrap().due(&intel, &e, Instant::now()) {
            frame(&mut intel, &mut lsp, &mut e);
            assert!(Instant::now() < end, "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
        let saved = waiting.take().unwrap().save(&mut intel, &mut lsp, &mut e);
        assert!(
            matches!(&saved, Some(Ok(s)) if s.text == "Saved F.luau"),
            "{saved:?}"
        );
        assert_eq!(disk(&p), "local  x = 5 -- as is\n");

        // Its own formatter: left to the app, after the disk check.
        e.replace_text(0, "local  x = 6\n");
        let r = ctrl_s(&mut waiting, &mut intel, &mut lsp, &mut e, true, true);
        assert!(matches!(r, (None, CtrlS::Formatter)), "{r:?}");
        assert!(!intel.format_waiting(&p));
        lsp.shutdown();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn same_folder_normalises() {
        let dir = std::env::temp_dir();
        let s = dir.to_string_lossy().to_string();
        assert!(same_folder(&s, &dir));
        assert!(same_folder(&format!("{}/", s.replace('\\', "/")), &dir));
        if cfg!(windows) {
            assert!(same_folder(&s.to_uppercase(), &dir));
        }
        assert!(!same_folder("/definitely/not/here", &dir));
    }

    #[test]
    fn strip_couldnt_keeps_error() {
        assert_eq!(
            strip_couldnt("Couldn't save a.luau: Access is denied."),
            "Access is denied."
        );
        assert_eq!(strip_couldnt("weird"), "weird");
    }

    #[test]
    fn link_chip_texts() {
        let (_, _, t, _, _) = link_chip(&LinkStatus::Waiting, 47801, None);
        assert_eq!(t, format!("Waiting for {STUDIO_NAME}"));
        let (_, _, t, _, s) = link_chip(&LinkStatus::PortBusy, 5, None);
        assert_eq!(t, "Port 5 busy · Retry");
        assert_eq!(s, Sense::click());
    }

    /// A known server's chip names it by its label: a `.js` file without its server says
    /// `JavaScript and TypeScript`, not `typescript` (user study item lang-03).
    #[test]
    fn a_missing_server_chip_names_it_by_its_label() {
        let builtin = crate::ext::builtin();
        let label = |name: &str| {
            let mut programs = builtin.iter().flat_map(|e| &e.programs);
            programs.find(|p| p.name == name).unwrap().label.clone()
        };
        assert_eq!(
            server_chip_text(&label("typescript"), false),
            "JavaScript and TypeScript server not installed"
        );
        assert_eq!(
            server_chip_text(&label("rust-analyzer"), true),
            "Rust (rust-analyzer) server waits for trust"
        );
    }

    /// The Roblox types chip: shown while the definitions are missing and the folder isn't
    /// marked `Not a Roblox project`; a failed download stays in error colours with curl's
    /// message until it is retried.
    #[test]
    fn the_roblox_types_chip_shows_only_while_it_helps() {
        assert_eq!(
            roblox_chip(false, false, false, None),
            None,
            "they are there"
        );
        assert_eq!(
            roblox_chip(true, true, false, None),
            None,
            "not a Roblox project"
        );
        let (text, failed, tip) = roblox_chip(true, false, false, None).unwrap();
        assert_eq!(text, "Roblox types missing · Download");
        assert!(!failed && tip.contains("curl"));
        let (text, failed, _) = roblox_chip(true, false, true, Some("old")).unwrap();
        assert_eq!(
            (text.as_str(), failed),
            ("Downloading Roblox types…", false)
        );
        let e = "Couldn't download globalTypes.None.d.luau: curl: (6) Could not resolve host";
        let (text, failed, tip) = roblox_chip(true, false, false, Some(e)).unwrap();
        assert_eq!(text, "Roblox types download failed · Retry");
        assert!(failed && tip.starts_with(e));
    }
}
