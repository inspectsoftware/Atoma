//! The LSP client (ADR 0012): one server per language per folder, started when the first
//! file it serves opens. JSON-RPC over `rpc.rs` framing, all on the UI thread, never waiting
//! for the server. Documents sync incrementally in UTF-16 from the edit journal, through a
//! shadow rope of the text the server knows. Diagnostics are pushed.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use globset::{Glob, GlobSet, GlobSetBuilder};
use lsp_types::{
    Diagnostic, InitializeResult, PublishDiagnosticsParams, TextDocumentSyncCapability,
    TextDocumentSyncKind,
};
use ropey::Rope;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::buffer::Document;
use crate::editor::Editors;
use crate::link::Level;
use crate::rpc::Connection;

/// Files over this many lines get no server (ADR 0012 decision 5).
pub const DEFAULT_MAX_LINES: usize = 100_000;
/// The Roblox definitions and docs luau-lsp loads, in `definitions/` in the state folder.
pub const DEFINITIONS: &str = "globalTypes.None.d.luau";
pub const DOCS: &str = "en-us.json";
/// Output › Luau's row, once per folder, when the built-in Luau starts without them.
const NO_DEFINITIONS: &str = "No Roblox type definitions: game and workspace complete \
    nothing. Click \"Roblox types missing · Download\" in the status bar, or run \"Download \
    Roblox type definitions\" from the command palette.";
/// Output › Luau's row naming the fix, once, when a rustudio or Rojo folder has no sourcemap.
const NO_SOURCEMAP: &str = "No sourcemap.json: requires between scripts can't be resolved. \
    rustudio writes sourcemap.json when [sourcemap] is on in rustudio.toml; with Rojo, run \
    rojo sourcemap -o sourcemap.json.";
/// Changes to a document go out at most this often while typing.
const BATCH: Duration = Duration::from_millis(100);
/// A server that crashes this many times within [`CRASH_WINDOW`] stays off.
const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------- settings

/// One language server.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerSpec {
    /// The settings key: `luau`, or `[lsp.<name>]`.
    pub name: String,
    /// Shown in the status bar and as its Output channel's name.
    pub label: String,
    pub command: String,
    pub args: Vec<String>,
    /// File extensions it serves, lower case, without the dot.
    pub extensions: Vec<String>,
    /// The line-comment token of its language (M12), for Ctrl+/.
    pub comment: Option<String>,
    /// What `workspace/configuration` returns for [`ServerSpec::section`].
    pub settings: Value,
    pub section: Option<String>,
    /// `initializationOptions` of its `initialize` request, when not null: the HTML, CSS
    /// and JSON servers format only with `{"provideFormatter": true}` there.
    pub init_options: Value,
    /// The LSP language id of each extension, where it isn't the server's name: an
    /// extension's server (ADR 0020) may serve several languages.
    pub ids: Vec<(String, String)>,
    /// From AtomaCode's list of known servers (ADR 0020 decision 4): when its program isn't
    /// installed, nothing is started and nothing is said.
    pub optional: bool,
    /// It would run the open folder's code and the folder isn't trusted (ADR 0007, amended
    /// 2026-11-15): it isn't started, and the status bar says it waits for trust.
    pub waits: bool,
    /// The built-in Luau without the downloaded Roblox definitions or docs, and no definitions
    /// set by hand (ADR 0012 decision 9, amended 2026-11-16): the status bar offers the download.
    pub definitions_missing: bool,
}

impl ServerSpec {
    /// The spec of a server an extension names (ADR 0020 decisions 3 and 4), for `files`
    /// (each ending with its language id). One that runs the folder's code waits while the
    /// folder isn't `trusted`.
    pub fn of_extension(
        e: &crate::ext::Extension,
        p: &crate::ext::Program,
        files: Vec<(String, String)>,
        trusted: bool,
    ) -> ServerSpec {
        ServerSpec {
            name: p.name.clone(),
            label: p.label.clone(),
            command: p.command.clone(),
            args: p.args.clone(),
            extensions: files.iter().map(|f| f.0.clone()).collect(),
            comment: None,
            settings: p.settings.clone(),
            section: p.section.clone(),
            init_options: p.init_options.clone(),
            ids: files,
            optional: e.builtin,
            waits: p.runs_project_code && !trusted,
            definitions_missing: false,
        }
    }

    /// The `languageId` a file is opened with.
    fn language_id(&self, path: &Path) -> &str {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        let id = ext.and_then(|e| self.ids.iter().find(|(x, _)| *x == e));
        id.map_or(self.name.as_str(), |(_, id)| id.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LspSettings {
    pub servers: Vec<ServerSpec>,
    pub max_lines: usize,
    /// Servers turned off with `[lsp.<name>] enabled = false`: one of AtomaCode's known
    /// servers or an extension's (ADR 0020) with that name is not added.
    pub off: Vec<String>,
}

impl LspSettings {
    /// A server of the settings that takes the place of one that runs the folder's code, by
    /// its name or for one of its file types, waits like it while the folder isn't `trusted`
    /// (ADR 0007, amended 2026-11-15). `runners`: each such server's name and file types.
    pub fn wait_like(&mut self, runners: &[(String, Vec<String>)], trusted: bool) {
        for s in &mut self.servers {
            let replaces = |(name, files): &(String, Vec<String>)| {
                *name == s.name || s.extensions.iter().any(|x| files.contains(x))
            };
            s.waits = !trusted && runners.iter().any(replaces);
        }
    }
}

/// The lines a person counts: a final line break doesn't start another line.
fn line_count(rope: &ropey::Rope) -> usize {
    let n = rope.len_lines();
    if n > 1 && rope.line(n - 1).len_chars() == 0 {
        n - 1
    } else {
        n
    }
}

/// `definitions/` in the state folder.
pub fn definitions_dir(state: &Path) -> PathBuf {
    state.join("definitions")
}

/// Where luau-lsp's own editor extension fetches the Roblox definitions and docs (research
/// 0008 §2.1). The content changes over time; whatever is there is what you get.
const DEFINITION_URLS: [(&str, &str); 2] = [
    (
        DEFINITIONS,
        "https://luau-lsp.pages.dev/type-definitions/globalTypes.None.d.luau",
    ),
    (DOCS, "https://luau-lsp.pages.dev/api-docs/en-us.json"),
];

/// `Download Roblox type definitions` (ADR 0012 decision 9): the system's `curl` fetches
/// both files into `definitions/` in the state folder. Each goes to a temporary name first,
/// so a failed download never leaves half a file. Blocks: run it on a thread.
pub fn download_definitions(state: &Path) -> Result<(), String> {
    let dir = definitions_dir(state);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    for (name, url) in DEFINITION_URLS {
        let part = dir.join(format!("{name}.part"));
        let mut cmd = crate::proc::command("curl").map_err(|_| {
            "curl was not found on PATH, so the definitions can't be downloaded.".to_owned()
        })?;
        // A stalled connection (under 1 KB/s for 30 s) fails instead of waiting forever;
        // a slow one still finishes (the docs file is 7.4 MB).
        cmd.args(["-fsSL", "--retry", "2", "--connect-timeout", "20"])
            .args(["--speed-limit", "1024", "--speed-time", "30", "-o"])
            .arg(&part)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        let mut p = crate::proc::Proc::spawn(cmd).map_err(|e| format!("Couldn't run curl: {e}"))?;
        let mut err = String::new();
        if let Some(mut s) = p.child().stderr.take() {
            use std::io::Read;
            let _ = s.read_to_string(&mut err);
        }
        let ok = p.child().wait().is_ok_and(|s| s.success());
        if !ok {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "Couldn't download {name}: {}",
                first_line(err.trim())
            ));
        }
        std::fs::rename(&part, dir.join(name)).map_err(|e| format!("Couldn't save {name}: {e}"))?;
    }
    Ok(())
}

/// A rustudio or Rojo project: `rustudio.toml` or a `*.project.json` at the folder's root, or
/// the sourcemap luau-lsp reads already there (made by Rojo from a project file in a
/// subfolder, or by another tool).
fn roblox_project(root: &Path) -> bool {
    root.join("rustudio.toml").is_file()
        || crate::rustudio::sourcemap_path(root).is_file()
        || std::fs::read_dir(root).is_ok_and(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().ends_with(".project.json"))
        })
}

/// A program the installers ship with AtomaCode (the bundled luau-lsp, ADR 0012 decision 9):
/// next to its own executable (Windows, and inside the macOS app), or in
/// `../lib/atomacode/` (the Linux package keeps it out of `/usr/bin`).
fn bundled(program: &str) -> Option<PathBuf> {
    bundled_in(std::env::current_exe().ok()?.parent()?, program)
}

fn bundled_in(exe_dir: &Path, program: &str) -> Option<PathBuf> {
    let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    [
        exe_dir.join(&name),
        exe_dir.join("..").join("lib").join("atomacode").join(&name),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: Option<String>,
    enabled: Option<bool>,
    command: Option<String>,
    args: Option<Vec<String>>,
    extensions: Option<Vec<String>>,
    comment: Option<String>,
    settings: Option<toml::Table>,
    settings_section: Option<String>,
    initialization_options: Option<toml::Table>,
    definitions: Option<String>,
    docs: Option<String>,
}

fn to_json(t: Option<toml::Table>) -> Value {
    t.and_then(|t| serde_json::to_value(t).ok())
        .unwrap_or(Value::Null)
}

/// The servers from `[lsp]`: the built-in `luau` (which `[lsp.luau]` adjusts) and any other
/// `[lsp.<name>]`. Problems come back as messages; a bad entry is skipped on its own.
pub fn from_settings(
    table: Option<&toml::Table>,
    state: Option<&Path>,
) -> (LspSettings, Vec<String>) {
    let mut max_lines = DEFAULT_MAX_LINES;
    let mut problems = Vec::new();
    let mut entries = BTreeMap::new();
    for (key, value) in table.into_iter().flatten() {
        if key == "max_lines" {
            match value.as_integer() {
                Some(n) if n > 0 => max_lines = n as usize,
                _ => problems.push("[lsp] max_lines must be a positive number".to_owned()),
            }
            continue;
        }
        match value.clone().try_into::<Entry>() {
            Ok(e) => {
                entries.insert(key.clone(), e);
            }
            Err(e) => problems.push(format!("[lsp.{key}] {}", e.message().trim())),
        }
    }
    let mut servers = Vec::new();
    let mut off = Vec::new();
    let luau_entry = entries.remove("luau").unwrap_or_default();
    if luau_entry.enabled == Some(false) {
        off.push("luau".to_owned());
    } else {
        servers.push(luau(luau_entry, state));
    }
    for (name, e) in entries {
        if e.enabled == Some(false) {
            off.push(name);
            continue;
        }
        let Some(command) = e.command else {
            problems.push(format!("[lsp.{name}] needs command = \"...\""));
            continue;
        };
        let Some(ext) = e.extensions.filter(|x| !x.is_empty()) else {
            problems.push(format!("[lsp.{name}] needs extensions = [\"...\"]"));
            continue;
        };
        servers.push(ServerSpec {
            label: e.name.unwrap_or_else(|| name.clone()),
            name,
            command,
            args: e.args.unwrap_or_default(),
            extensions: ext
                .iter()
                .map(|x| x.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
            comment: e.comment,
            settings: to_json(e.settings),
            section: e.settings_section,
            init_options: to_json(e.initialization_options),
            ids: Vec::new(),
            optional: false,
            waits: false,
            definitions_missing: false,
        });
    }
    let settings = LspSettings {
        servers,
        max_lines,
        off,
    };
    (settings, problems)
}

/// The built-in luau-lsp: the bundled copy, else `luau-lsp` on `PATH`; with the Roblox
/// definitions and docs when they exist (ADR 0012 decisions 8 and 9).
fn luau(e: Entry, state: Option<&Path>) -> ServerSpec {
    let command = e
        .command
        .or_else(|| bundled("luau-lsp").map(|p| p.display().to_string()))
        .unwrap_or_else(|| "luau-lsp".into());
    let mut args = e.args.unwrap_or_else(|| vec!["lsp".into()]);
    let dir = state.map(definitions_dir);
    // Only a download can help: not without a state folder, nor with definitions set by hand
    // (their owner manages the docs too). Either downloaded file counts: a download that saved
    // the definitions and then failed on the docs leaves hover without documentation, and the
    // offer must outlive a restart.
    let by_hand = |set: &Option<String>, flag: &str| {
        set.is_some() || args.iter().any(|a| a.starts_with(flag))
    };
    let absent = |name: &str| dir.as_ref().is_some_and(|d| !d.join(name).is_file());
    let definitions_missing = !by_hand(&e.definitions, "--definitions")
        && (absent(DEFINITIONS) || (!by_hand(&e.docs, "--docs") && absent(DOCS)));
    let file = |set: Option<String>, name: &str| {
        set.map(PathBuf::from)
            .or_else(|| dir.as_ref().map(|d| d.join(name)))
            .filter(|p| p.is_file())
    };
    if let Some(d) = file(e.definitions, DEFINITIONS) {
        args.push(format!("--definitions:@roblox={}", d.display()));
    }
    if let Some(d) = file(e.docs, DOCS) {
        args.push(format!("--docs={}", d.display()));
    }
    ServerSpec {
        name: "luau".into(),
        label: e.name.unwrap_or_else(|| "Luau".into()),
        command,
        args,
        extensions: e
            .extensions
            .unwrap_or_else(|| vec!["luau".into(), "lua".into()]),
        comment: e.comment,
        settings: to_json(e.settings),
        section: Some(e.settings_section.unwrap_or_else(|| "luau-lsp".into())),
        init_options: to_json(e.initialization_options),
        ids: Vec::new(),
        optional: false,
        waits: false,
        definitions_missing,
    }
}

// ---------------------------------------------------------------- URIs and positions

/// A `file://` URI for a path, percent-encoding everything but unreserved characters, `/`
/// and the drive's `:`.
pub fn path_to_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut out = String::from("file://");
    if !s.starts_with('/') {
        out.push('/');
    }
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The path of a `file://` URI, percent-decoded, with the drive letter in upper case on
/// Windows: servers answer `file:///c%3A/...` whatever they were sent (research 0008 §2.9).
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let raw = rest.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = std::str::from_utf8(raw.get(i + 1..i + 3)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    let mut s = String::from_utf8(bytes).ok()?;
    if cfg!(windows) {
        if s.as_bytes().get(2) == Some(&b':') && s.starts_with('/') {
            s.remove(0);
        }
        s = s.replace('/', "\\");
    }
    Some(norm(Path::new(&s)))
}

/// A path as documents and diagnostics are keyed: the drive letter in upper case on
/// Windows.
pub fn norm(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if cfg!(windows) && s.as_bytes().get(1) == Some(&b':') {
        let mut s = s.into_owned();
        s[..1].make_ascii_uppercase();
        PathBuf::from(s)
    } else {
        p.to_path_buf()
    }
}

/// The LSP position of a char index in `rope`: zero-based line, UTF-16 column.
fn utf16_pos(rope: &Rope, c: usize) -> Value {
    let c = c.min(rope.len_chars());
    let line = rope.char_to_line(c);
    let col = rope.char_to_utf16_cu(c) - rope.char_to_utf16_cu(rope.line_to_char(line));
    json!({"line": line, "character": col})
}

/// An edit whose ends fall between the CR and LF of a CRLF can't be addressed in LSP: a
/// position there means the line's end, before the CR. Such an end moves outside the pair,
/// and the replacement text gets back the CR or LF it now covers.
fn outside_crlf(rope: &Rope, e: crate::buffer::Edit) -> (usize, usize, String) {
    let inside = |c: usize| {
        c > 0 && c < rope.len_chars() && rope.char(c - 1) == '\r' && rope.char(c) == '\n'
    };
    let (mut start, mut end, mut text) = (e.start, e.old_end, e.text);
    if inside(start) {
        start -= 1;
        text.insert(0, '\r');
    }
    if inside(end) {
        end += 1;
        text.push('\n');
    }
    (start, end, text)
}

/// Whether `rope` has a CR not followed by LF: luau-lsp and AtomaCode count lines
/// differently there (research 0008 §2.10).
fn has_lone_cr(rope: &Rope) -> bool {
    let mut prev_cr = false;
    for chunk in rope.chunks() {
        for b in chunk.bytes() {
            if prev_cr && b != b'\n' {
                return true;
            }
            prev_cr = b == b'\r';
        }
    }
    prev_cr
}

// ---------------------------------------------------------------- one server

/// Where a server is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerState {
    Starting,
    Ready,
    /// It crashed and is starting again.
    Restarting,
    /// It crashed too often, or its command failed: off until restarted by hand.
    Stopped,
    NotFound,
}

/// What the client tells the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LspEvent {
    /// A row for the server's Output channel, named after it.
    Log {
        server: String,
        level: Level,
        text: String,
    },
    /// A status-bar message; `true` for an error.
    Status(String, bool),
    /// A known server that was installed in name only answered `initialize`: its label.
    Arrived(String),
}

/// Why a known server that exited before it answered `initialize` is left off (user study
/// item lang-10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftOff {
    /// It is there in name only: rustup's proxy said its component is missing. Named as
    /// missing for its files, so the status bar offers its install.
    NotInstalled,
    /// Anything else (a bad config, say): a `couldn't start` chip for its files.
    CouldntStart,
}

/// How many of a server's last stderr lines are kept, to say why it couldn't start.
const STDERR_TAIL: usize = 10;

/// Whether a line a known server wrote on stderr is rustup's proxy saying the program's
/// component is not installed for the toolchain. rustup 1.29.3 says `error: Unknown binary
/// 'rust-analyzer.exe' in official toolchain 'stable-x86_64-pc-windows-msvc'.` (measured
/// here); older versions said `'rust-analyzer' is not installed for the toolchain '...'.`
/// and `To install, run \`rustup component add rust-analyzer\`` (rustup's test suite).
fn rustup_says_not_installed(line: &str) -> bool {
    line.contains("rustup component add")
        || line.contains("Unknown binary")
        || line.contains("is not installed for the toolchain")
}

/// An open document as the server knows it.
struct Doc {
    version: i32,
    /// The editor's document revision the server has.
    revision: u64,
    /// The text the server has, to address each change against.
    shadow: Rope,
    sent: Instant,
    /// The buffer had unsaved edits, so becoming clean means a save (`didSave`).
    dirty: bool,
}

/// How a server's connection is made: the real process, or a fake in tests.
type Connect = Box<dyn FnMut(&ServerSpec, &Path) -> Result<Connection, String>>;

struct Server {
    spec: ServerSpec,
    root: PathBuf,
    conn: Option<Connection>,
    state: ServerState,
    next_id: i64,
    /// Requests sent and not answered, by id: their method.
    pending: HashMap<i64, &'static str>,
    initialized: bool,
    sync: TextDocumentSyncKind,
    version: Option<String>,
    caps: Option<lsp_types::ServerCapabilities>,
    /// Answers to feature requests (completion, hover...), by id, until collected.
    answers: HashMap<i64, Result<Value, String>>,
    docs: HashMap<PathBuf, Doc>,
    /// File watchers the server registered, by registration id.
    watchers: Vec<(String, GlobSet)>,
    /// Work in progress, by token: its title and latest message.
    progress: BTreeMap<String, String>,
    crashes: Vec<Instant>,
    /// This server's diagnostics, by path.
    diagnostics: BTreeMap<PathBuf, Vec<Diagnostic>>,
    said_sourcemap: bool,
    /// It answered `initialize` at least once.
    ever_ready: bool,
    /// A known server that exited before it answered `initialize`: left off, with no
    /// restarts and no server chip, until a look tries it again ([`Lsp::look_again`]). It
    /// stays set while that try starts, and goes once `initialize` is answered.
    left_off: Option<LeftOff>,
    /// A look asked for it to be tried again: [`Lsp::poll`] starts it.
    retry: bool,
    /// The last lines it wrote on stderr since it was started (at most [`STDERR_TAIL`]),
    /// without empty ones: why it couldn't start.
    stderr_tail: VecDeque<String>,
    /// Why it stopped (its fix when one is known), for its chip's tooltip.
    last_failure: Option<String>,
}

impl Server {
    fn new(spec: ServerSpec, root: PathBuf) -> Server {
        Server {
            spec,
            root,
            conn: None,
            state: ServerState::Starting,
            next_id: 1,
            pending: HashMap::new(),
            initialized: false,
            sync: TextDocumentSyncKind::NONE,
            version: None,
            caps: None,
            answers: HashMap::new(),
            docs: HashMap::new(),
            watchers: Vec::new(),
            progress: BTreeMap::new(),
            crashes: Vec::new(),
            diagnostics: BTreeMap::new(),
            said_sourcemap: false,
            ever_ready: false,
            left_off: None,
            retry: false,
            stderr_tail: VecDeque::new(),
            last_failure: None,
        }
    }

    /// Says in the status bar and in its channel why it couldn't start: `reason` is the
    /// server's own words. With a known fix, the status bar gives only the fix, first: at
    /// the default window size anything before it pushed its command past the cut, and
    /// the chip already names the server. Its channel gets the fix and the words.
    fn failed_to_start(&mut self, reason: &str, out: &mut Vec<LspEvent>) {
        let label = &self.spec.label;
        let (log, status, failure) = match start_fix(&self.spec.name, reason) {
            Some(fix) => (
                format!("{label} couldn't start. {fix}. It said: {reason}"),
                format!("{fix}."),
                fix.to_owned(),
            ),
            None => {
                let text = format!("{label} couldn't start: {reason}");
                (text.clone(), text, reason.to_owned())
            }
        };
        out.push(self.log(Level::Error, log));
        out.push(LspEvent::Status(status, true));
        self.last_failure = Some(failure);
    }

    /// The last line it wrote on stderr since it was started.
    fn last_stderr(&self) -> Option<String> {
        self.stderr_tail.back().cloned()
    }

    fn log(&self, level: Level, text: impl Into<String>) -> LspEvent {
        LspEvent::Log {
            server: self.spec.label.clone(),
            level,
            text: text.into(),
        }
    }

    fn send(&self, msg: Value) {
        if let Some(c) = &self.conn {
            c.send(msg);
        }
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn request(&mut self, method: &'static str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, method);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    fn respond(&self, id: &Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// Starts the process and sends `initialize`.
    fn start(&mut self, connect: &mut Connect, out: &mut Vec<LspEvent>) {
        self.initialized = false;
        self.pending.clear();
        self.docs.clear();
        self.watchers.clear();
        self.progress.clear();
        self.stderr_tail.clear();
        self.last_failure = None;
        match connect(&self.spec, &self.root) {
            Ok(c) => self.conn = Some(c),
            Err(e) => {
                self.state = ServerState::NotFound;
                out.push(self.log(
                    Level::Error,
                    format!("{e}. Set [lsp.{}] command, or install it.", self.spec.name),
                ));
                return;
            }
        }
        let root = path_to_uri(&self.root);
        let name = self
            .root
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut params = json!({
            "processId": std::process::id(),
            "clientInfo": {"name": "AtomaCode", "version": env!("CARGO_PKG_VERSION")},
            "rootUri": root,
            "workspaceFolders": [{"uri": root, "name": name}],
            "capabilities": {
                "general": {"positionEncodings": ["utf-16"]},
                "workspace": {
                    "configuration": true,
                    "workspaceFolders": true,
                    "didChangeConfiguration": {"dynamicRegistration": true},
                    "didChangeWatchedFiles": {"dynamicRegistration": true},
                    "symbol": {},
                    // No `applyEdit`: edits arrive in the rename or code action itself.
                    "workspaceEdit": {"documentChanges": true},
                    "executeCommand": {}
                },
                "window": {"workDoneProgress": true},
                "textDocument": {
                    "synchronization": {"didSave": true},
                    "publishDiagnostics": {"versionSupport": true},
                    "completion": {
                        "completionItem": {
                            "snippetSupport": true,
                            "labelDetailsSupport": true,
                            "documentationFormat": ["markdown", "plaintext"],
                            "insertReplaceSupport": true
                        },
                        "contextSupport": true
                    },
                    "hover": {"contentFormat": ["markdown", "plaintext"]},
                    "signatureHelp": {
                        "signatureInformation": {
                            "documentationFormat": ["markdown", "plaintext"],
                            "parameterInformation": {"labelOffsetSupport": true},
                            "activeParameterSupport": true
                        }
                    },
                    "definition": {"linkSupport": true},
                    "references": {},
                    "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                    "foldingRange": {"lineFoldingOnly": true},
                    // M12: whole-document tokens only, relative format.
                    "semanticTokens": {
                        "requests": {"full": true},
                        "tokenTypes": [
                            "namespace", "type", "class", "enum", "interface", "struct",
                            "typeParameter", "parameter", "variable", "property", "enumMember",
                            "event", "function", "method", "macro", "keyword", "modifier",
                            "comment", "string", "number", "regexp", "operator"
                        ],
                        "tokenModifiers": [
                            "declaration", "definition", "readonly", "static", "deprecated",
                            "abstract", "async", "modification", "documentation", "defaultLibrary"
                        ],
                        "formats": ["relative"],
                        "overlappingTokenSupport": false,
                        "multilineTokenSupport": false
                    },
                    "rename": {},
                    "formatting": {},
                    "codeAction": {
                        "codeActionLiteralSupport": {"codeActionKind": {"valueSet": [
                            "", "quickfix", "refactor", "refactor.extract", "refactor.inline",
                            "refactor.rewrite", "source", "source.organizeImports"
                        ]}},
                        "isPreferredSupport": true,
                        "dataSupport": true,
                        "resolveSupport": {"properties": ["edit"]}
                    }
                }
            }
        });
        if !self.spec.init_options.is_null() {
            params["initializationOptions"] = self.spec.init_options.clone();
        }
        self.request("initialize", params);
    }

    /// What `workspace/configuration` returns for `section`.
    fn configuration(&self, section: Option<&str>) -> Value {
        if section.is_some() && section != self.spec.section.as_deref() {
            return Value::Null;
        }
        let mut settings = self.spec.settings.clone();
        // luau-lsp: rustudio's sourcemap path when it isn't the default (ADR 0012 decision 8).
        if self.spec.name == "luau" {
            let map = crate::rustudio::sourcemap_path(&self.root);
            if map != self.root.join("sourcemap.json")
                && let Ok(rel) = map.strip_prefix(&self.root)
            {
                if !settings.is_object() {
                    settings = json!({});
                }
                let sm = settings.as_object_mut().and_then(|o| {
                    o.entry("sourcemap")
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                });
                if let Some(sm) = sm {
                    sm.entry("sourcemapFile")
                        .or_insert_with(|| Value::from(rel.to_string_lossy().replace('\\', "/")));
                }
            }
        }
        settings
    }

    /// Handles one message from the server.
    fn handle(&mut self, msg: Value, out: &mut Vec<LspEvent>) {
        let method = msg.get("method").and_then(Value::as_str).map(str::to_owned);
        let id = msg.get("id").cloned();
        match (method, id) {
            // A response to one of our requests.
            (None, Some(id)) => {
                let Some(n) = id.as_i64() else { return };
                let Some(method) = self.pending.remove(&n) else {
                    return;
                };
                if !matches!(method, "initialize" | "shutdown") {
                    // A feature request: kept until its asker collects it.
                    let answer = match msg.get("error") {
                        Some(err) => Err(err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("error")
                            .to_owned()),
                        None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
                    };
                    self.answers.insert(n, answer);
                    return;
                }
                if let Some(err) = msg.get("error") {
                    let text = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("error");
                    if method == "initialize" {
                        // It refused to start (typescript-language-server with no usable
                        // TypeScript stays running after this): said, and stopped.
                        self.failed_to_start(text, out);
                        self.state = ServerState::Stopped;
                        if let Some(c) = self.conn.take() {
                            std::thread::spawn(move || c.stop(Duration::from_secs(1)));
                        }
                    } else {
                        out.push(self.log(Level::Error, format!("{method} failed: {text}")));
                    }
                    return;
                }
                if method == "initialize" {
                    let result: Option<InitializeResult> =
                        serde_json::from_value(msg["result"].clone()).ok();
                    self.sync = match result
                        .as_ref()
                        .and_then(|r| r.capabilities.text_document_sync.clone())
                    {
                        Some(TextDocumentSyncCapability::Kind(k)) => k,
                        Some(TextDocumentSyncCapability::Options(o)) => {
                            o.change.unwrap_or(TextDocumentSyncKind::NONE)
                        }
                        None => TextDocumentSyncKind::NONE,
                    };
                    self.caps = result.as_ref().map(|r| r.capabilities.clone());
                    self.version = result.and_then(|r| r.server_info).and_then(|i| i.version);
                    self.notify("initialized", json!({}));
                    self.initialized = true;
                    self.ever_ready = true;
                    self.state = ServerState::Ready;
                    // Tried again after an install, and there now.
                    if self.left_off.take() == Some(LeftOff::NotInstalled) {
                        out.push(LspEvent::Arrived(self.spec.label.clone()));
                    }
                }
            }
            // A request from the server: always answered in this frame.
            (Some(method), Some(id)) => {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                match method.as_str() {
                    "workspace/configuration" => {
                        let items = params["items"].as_array().cloned().unwrap_or_default();
                        let answer: Vec<Value> = items
                            .iter()
                            .map(|i| self.configuration(i["section"].as_str()))
                            .collect();
                        self.respond(&id, Value::from(answer));
                    }
                    "client/registerCapability" => {
                        for r in params["registrations"].as_array().into_iter().flatten() {
                            if r["method"] == "workspace/didChangeWatchedFiles" {
                                self.register_watchers(r);
                            }
                        }
                        self.respond(&id, Value::Null);
                    }
                    "client/unregisterCapability" => {
                        // Servers unregister ids they never registered (research 0008 §2.5).
                        let gone: HashSet<&str> = params["unregisterations"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|u| u["id"].as_str())
                            .collect();
                        self.watchers.retain(|(id, _)| !gone.contains(id.as_str()));
                        self.respond(&id, Value::Null);
                    }
                    "workspace/workspaceFolders" => {
                        let root = path_to_uri(&self.root);
                        let name = self
                            .root
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        self.respond(&id, json!([{"uri": root, "name": name}]));
                    }
                    "window/workDoneProgress/create" | "window/showMessageRequest" => {
                        self.respond(&id, Value::Null);
                    }
                    _ => self.send(json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": format!("{method} is not supported")}
                    })),
                }
            }
            // A notification.
            (Some(method), None) => {
                let params = msg.get("params").cloned().unwrap_or(Value::Null);
                match method.as_str() {
                    "textDocument/publishDiagnostics" => self.diagnostics_in(params),
                    "window/logMessage" | "window/showMessage" => {
                        let kind = params["type"].as_i64().unwrap_or(4);
                        let text = params["message"].as_str().unwrap_or_default().to_owned();
                        let mut level = match kind {
                            1 => Level::Error,
                            2 => Level::Warn,
                            _ => Level::Info,
                        };
                        // luau-lsp's missing sourcemap: a fix to name in a rustudio or Rojo
                        // folder, and nothing wrong in a folder of plain Luau files.
                        let sourcemap =
                            self.spec.name == "luau" && text.contains("sourcemap") && kind <= 2;
                        let roblox = sourcemap && roblox_project(&self.root);
                        if sourcemap && !roblox {
                            level = Level::Info;
                        } else if method == "window/showMessage" && kind == 1 {
                            out.push(LspEvent::Status(
                                format!("{}: {}", self.spec.label, first_line(&text)),
                                true,
                            ));
                        }
                        out.push(self.log(level, text));
                        // Not when the file is there and luau-lsp couldn't read it: its own
                        // message says so, and "No sourcemap.json" would be wrong.
                        if roblox
                            && !self.said_sourcemap
                            && !crate::rustudio::sourcemap_path(&self.root).is_file()
                        {
                            self.said_sourcemap = true;
                            out.push(self.log(Level::Warn, NO_SOURCEMAP));
                        }
                    }
                    "$/progress" => self.progress_in(&params),
                    _ => {}
                }
            }
            (None, None) => {}
        }
    }

    fn register_watchers(&mut self, registration: &Value) {
        let id = registration["id"].as_str().unwrap_or_default().to_owned();
        let mut set = GlobSetBuilder::new();
        for w in registration["registerOptions"]["watchers"]
            .as_array()
            .into_iter()
            .flatten()
        {
            // A string pattern, or a relative pattern {baseUri, pattern} (taken as relative
            // to the folder).
            let pattern = w["globPattern"]
                .as_str()
                .or_else(|| w["globPattern"]["pattern"].as_str());
            if let Some(g) = pattern.and_then(|p| Glob::new(p).ok()) {
                set.add(g);
            }
        }
        if let Ok(set) = set.build() {
            self.watchers.retain(|(i, _)| *i != id);
            self.watchers.push((id, set));
        }
    }

    fn diagnostics_in(&mut self, params: Value) {
        let Ok(p) = serde_json::from_value::<PublishDiagnosticsParams>(params) else {
            return;
        };
        let Some(path) = uri_to_path(p.uri.as_str()) else {
            return;
        };
        // The definitions file and anything else outside the folder are dropped.
        if !path.starts_with(norm(&self.root)) {
            return;
        }
        if p.diagnostics.is_empty() {
            self.diagnostics.remove(&path);
        } else {
            self.diagnostics.insert(path, p.diagnostics);
        }
    }

    fn progress_in(&mut self, params: &Value) {
        let token = match &params["token"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let v = &params["value"];
        match v["kind"].as_str() {
            Some("begin") => {
                let title = v["title"].as_str().unwrap_or_default();
                let text = match v["message"].as_str() {
                    Some(m) => format!("{title} {m}"),
                    None => title.to_owned(),
                };
                self.progress.insert(token, text);
            }
            Some("report") => {
                if let (Some(entry), Some(m)) =
                    (self.progress.get_mut(&token), v["message"].as_str())
                {
                    let title = entry.split(' ').next().unwrap_or_default().to_owned();
                    *entry = format!("{title} {m}");
                }
            }
            Some("end") => {
                self.progress.remove(&token);
            }
            _ => {}
        }
    }

    /// Opens `path` with the server, or sends its changes, at most once per `batch`, and
    /// `didSave` when it became clean. Returns how long until a held change is due.
    fn sync_doc(
        &mut self,
        path: &Path,
        doc: &Document,
        dirty: bool,
        now: Instant,
        batch: Duration,
    ) -> Option<Duration> {
        if !self.initialized || self.sync == TextDocumentSyncKind::NONE {
            return None;
        }
        let uri = path_to_uri(path);
        let key = norm(path);
        if !self.docs.contains_key(&key) {
            self.notify(
                "textDocument/didOpen",
                json!({"textDocument": {
                    "uri": uri, "languageId": self.spec.language_id(path), "version": 1, "text": doc.text()
                }}),
            );
            self.docs.insert(
                key,
                Doc {
                    version: 1,
                    revision: doc.revision(),
                    shadow: doc.rope().clone(),
                    sent: now,
                    dirty,
                },
            );
            return None;
        }
        let d = self.docs.get_mut(&key)?;
        let mut wait = None;
        if d.revision != doc.revision() {
            let since = now.duration_since(d.sent);
            if since < batch {
                wait = Some(batch - since);
            } else {
                let changes = if self.sync == TextDocumentSyncKind::FULL {
                    d.shadow = doc.rope().clone();
                    vec![json!({"text": doc.text()})]
                } else {
                    match doc.changes_since(d.revision) {
                        Some(sets) => {
                            let mut v = Vec::new();
                            for cs in sets {
                                // Last first, in the coordinates before the change: each one
                                // is addressed against the shadow, then applied to it.
                                for e in cs.edits() {
                                    let (start, end, text) = outside_crlf(&d.shadow, e);
                                    let range = json!({
                                        "start": utf16_pos(&d.shadow, start),
                                        "end": utf16_pos(&d.shadow, end),
                                    });
                                    d.shadow.remove(start..end);
                                    d.shadow.insert(start, &text);
                                    v.push(json!({"range": range, "text": text}));
                                }
                            }
                            v
                        }
                        // The journal moved on: resync with the whole text.
                        None => {
                            d.shadow = doc.rope().clone();
                            vec![json!({"text": doc.text()})]
                        }
                    }
                };
                debug_assert!(d.shadow == *doc.rope(), "the shadow follows the buffer");
                d.version += 1;
                d.revision = doc.revision();
                d.sent = now;
                let version = d.version;
                self.notify(
                    "textDocument/didChange",
                    json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": changes}),
                );
            }
        }
        let Some(d) = self.docs.get_mut(&key) else {
            return wait;
        };
        let saved = d.dirty && !dirty && d.revision == doc.revision();
        d.dirty = dirty;
        if saved {
            self.notify(
                "textDocument/didSave",
                json!({"textDocument": {"uri": uri}}),
            );
        }
        wait
    }

    fn close_doc(&mut self, key: &Path) {
        if self.docs.remove(key).is_some() {
            self.notify(
                "textDocument/didClose",
                json!({"textDocument": {"uri": path_to_uri(key)}}),
            );
        }
    }

    /// Takes in what the server sent; restarts it after a crash (ADR 0012 decision 3).
    fn poll(&mut self, connect: &mut Connect, out: &mut Vec<LspEvent>) {
        let Some(conn) = &mut self.conn else {
            return;
        };
        let mut stderr: Vec<String> = conn.stderr.try_iter().collect();
        let mut msgs = Vec::new();
        while let Some(m) = conn.try_recv() {
            msgs.push(m);
        }
        let closed = conn.is_closed();
        if closed {
            // Its last words may still be on their way from the stderr thread.
            let until = Instant::now() + Duration::from_millis(200);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match conn.stderr.recv_timeout(left) {
                    Ok(line) => stderr.push(line),
                    Err(_) => break,
                }
            }
        }
        for line in stderr {
            if !line.trim().is_empty() {
                if self.stderr_tail.len() == STDERR_TAIL {
                    self.stderr_tail.pop_front();
                }
                self.stderr_tail.push_back(line.trim().to_owned());
            }
            out.push(self.log(Level::Info, line));
        }
        for m in msgs {
            match m {
                Ok(v) => self.handle(v, out),
                Err(e) => out.push(self.log(Level::Error, format!("Bad message: {e}"))),
            }
        }
        // Closed already, by a refused `initialize`.
        if !closed || self.conn.is_none() {
            return;
        }
        let status = self
            .conn
            .as_mut()
            .and_then(Connection::exit_status)
            .map_or_else(|| "no exit status".to_owned(), |s| s.to_string());
        if let Some(c) = self.conn.take() {
            std::thread::spawn(move || c.stop(Duration::from_secs(1)));
        }
        self.diagnostics.clear();
        // A known server (ADR 0020 decision 4, amended 2026-11-20) that never answered
        // `initialize` is left off, with no restarts and no server chip, until a look tries
        // it again. rustup's proxy saying its component is missing makes it not installed:
        // named as missing, so the status bar offers its install. Anything else gets a
        // `couldn't start` chip, its last stderr lines kept in its channel at Warn, and its
        // last line in the status bar. A try that fails the same way says it only at Info.
        if self.spec.optional && !self.ever_ready {
            self.state = ServerState::Stopped;
            let kind = if self
                .stderr_tail
                .iter()
                .any(|l| rustup_says_not_installed(l))
            {
                LeftOff::NotInstalled
            } else {
                LeftOff::CouldntStart
            };
            let again = self.left_off.replace(kind) == Some(kind);
            let label = self.spec.label.clone();
            if again {
                out.push(self.log(
                    Level::Info,
                    format!("{label} exited before it started again ({status})."),
                ));
                return;
            }
            let why = match kind {
                LeftOff::NotInstalled => "it is not installed",
                LeftOff::CouldntStart => "so it is left off",
            };
            let said = if self.stderr_tail.is_empty() {
                ""
            } else {
                " It said:"
            };
            out.push(self.log(
                Level::Warn,
                format!("{label} exited before it started ({status}): {why}.{said}"),
            ));
            for line in &self.stderr_tail {
                out.push(self.log(Level::Warn, line.clone()));
            }
            if kind == LeftOff::CouldntStart
                && let Some(line) = self.last_stderr()
            {
                self.failed_to_start(&line, out);
            }
            return;
        }
        let now = Instant::now();
        self.crashes
            .retain(|t| now.duration_since(*t) < CRASH_WINDOW);
        self.crashes.push(now);
        let label = self.spec.label.clone();
        if self.crashes.len() >= MAX_CRASHES {
            self.state = ServerState::Stopped;
            out.push(self.log(
                Level::Error,
                format!("{label} language server exited ({status}). It stays off after {MAX_CRASHES} crashes in a minute."),
            ));
            let said = self
                .last_stderr()
                .map_or_else(String::new, |l| format!(" It said: {l}"));
            self.last_failure = self.last_stderr();
            out.push(LspEvent::Status(
                format!("{label} language server stopped. See Output › {label}.{said}"),
                true,
            ));
        } else {
            out.push(self.log(
                Level::Warn,
                format!("{label} language server exited ({status}). Restarting."),
            ));
            self.state = ServerState::Restarting;
            self.start(connect, out);
        }
    }

    /// Asks the server to shut down and stops it in the background.
    fn shutdown(&mut self) {
        if self.conn.is_some() && self.initialized {
            self.request("shutdown", Value::Null);
            self.notify("exit", Value::Null);
        }
        if let Some(c) = self.conn.take() {
            std::thread::spawn(move || c.stop(Duration::from_secs(1)));
        }
        self.initialized = false;
        self.docs.clear();
        self.diagnostics.clear();
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or_default()
}

/// The fix for a known server's reason not to start, keyed on its `[lsp.<name>]` name.
/// The command comes first, so a cut status still shows it.
fn start_fix(name: &str, reason: &str) -> Option<&'static str> {
    // typescript-language-server's words when no TypeScript it can use is found: none at
    // all, a TypeScript 7 beside it, or a workspace's TypeScript 7 (named as providing no
    // tsserver.js), which has no tsserver (its lib/cli.mjs, 6.1.0).
    if name != "typescript" || !reason.contains("valid TypeScript installation") {
        return None;
    }
    Some(if reason.contains("provides no tsserver") {
        "Run npm install -g typescript@6: TypeScript 7 has no tsserver yet"
    } else {
        "Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet)"
    })
}

// ---------------------------------------------------------------- the client

/// A request in flight: the server's settings name and its id there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReqId(String, i64);

impl ReqId {
    /// The settings name of the server it was sent to.
    pub fn server(&self) -> &str {
        &self.0
    }
}

/// A server as the status bar shows it (design §4.28).
pub struct Chip {
    pub label: String,
    pub state: ServerState,
    /// Work in progress, for example `Luau: Indexing`.
    pub progress: Option<String>,
    pub command: String,
    pub version: Option<String>,
    /// Why it stopped, when it said: its fix when one is known.
    pub failure: Option<String>,
}

/// Every language server of the open folder.
pub struct Lsp {
    settings: LspSettings,
    root: Option<PathBuf>,
    servers: Vec<Server>,
    /// Paths already checked against the limits, and those that failed them.
    checked: HashSet<PathBuf>,
    skipped: HashSet<PathBuf>,
    /// Optional servers whose program was looked for and not found, by name.
    absent: HashSet<String>,
    connect: Connect,
    /// Changes to a document go out at most this often while typing ([`BATCH`]).
    batch: Duration,
    /// Problems from task matchers (M12), by task name, then by normalised path.
    external: HashMap<String, BTreeMap<PathBuf, Vec<Diagnostic>>>,
    /// The missing Roblox definitions were said in Output, for this folder.
    said_definitions: bool,
}

impl Lsp {
    pub fn new(ctx: Option<egui::Context>) -> Lsp {
        let connect: Connect = Box::new(move |spec, root| {
            let mut cmd = crate::proc::command(&spec.command)?;
            cmd.args(&spec.args).current_dir(root);
            Connection::start(cmd, ctx.clone())
                .map_err(|e| format!("Couldn't start {}: {e}", spec.command))
        });
        Lsp {
            settings: LspSettings {
                servers: Vec::new(),
                max_lines: DEFAULT_MAX_LINES,
                off: Vec::new(),
            },
            root: None,
            servers: Vec::new(),
            checked: HashSet::new(),
            skipped: HashSet::new(),
            absent: HashSet::new(),
            connect,
            batch: BATCH,
            external: HashMap::new(),
            said_definitions: false,
        }
    }

    /// New settings: servers whose spec changed are stopped, and start again when needed.
    pub fn set_settings(&mut self, settings: LspSettings) {
        if settings == self.settings {
            return;
        }
        self.servers.retain_mut(|s| {
            let keep = settings.servers.contains(&s.spec);
            if !keep {
                s.shutdown();
            }
            keep
        });
        self.settings = settings;
        self.checked.clear();
        self.skipped.clear();
        self.absent.clear();
    }

    /// Another folder (or none): every server stops.
    pub fn set_folder(&mut self, root: Option<PathBuf>) {
        self.shutdown();
        self.external.clear();
        self.root = root;
        self.said_definitions = false;
        self.checked.clear();
        self.skipped.clear();
        self.absent.clear();
    }

    pub fn shutdown(&mut self) {
        for s in &mut self.servers {
            s.shutdown();
        }
        self.servers.clear();
    }

    /// Stops and starts a server again (the chip's `Restart language server`, a new
    /// definitions download).
    pub fn restart(&mut self, name: &str) {
        self.servers.retain_mut(|s| {
            let keep = s.spec.name != name;
            if !keep {
                s.shutdown();
            }
            keep
        });
        self.checked.clear();
        self.skipped.clear();
        self.absent.clear();
    }

    fn spec_for(&self, path: &Path) -> Option<usize> {
        let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
        self.settings
            .servers
            .iter()
            .position(|s| s.extensions.contains(&ext))
    }

    /// The running server for spec `i`, started if needed.
    fn server(&mut self, i: usize, out: &mut Vec<LspEvent>) -> Option<&mut Server> {
        let root = self.root.clone()?;
        let spec = &self.settings.servers[i];
        let at = match self.servers.iter().position(|s| s.spec.name == spec.name) {
            Some(at) => at,
            None if spec.waits => return None,
            // A known server that isn't installed: looked for once, then left alone.
            None if spec.optional && self.absent.contains(&spec.name) => return None,
            None if spec.optional && crate::proc::find(&spec.command).is_none() => {
                self.absent.insert(spec.name.clone());
                return None;
            }
            None => {
                if spec.definitions_missing && !self.said_definitions {
                    self.said_definitions = true;
                    out.push(LspEvent::Log {
                        server: spec.label.clone(),
                        level: Level::Info,
                        text: NO_DEFINITIONS.into(),
                    });
                }
                let mut s = Server::new(spec.clone(), root);
                s.start(&mut self.connect, out);
                self.servers.push(s);
                self.servers.len() - 1
            }
        };
        Some(&mut self.servers[at])
    }

    /// Brings every server in line with the open buffers: opens new ones, sends their
    /// changes, closes the ones whose tabs closed. Returns how long until a held change is
    /// due, for a repaint.
    pub fn sync(&mut self, editors: &Editors, out: &mut Vec<LspEvent>) -> Option<Duration> {
        self.root.as_ref()?;
        let now = Instant::now();
        let batch = self.batch;
        let mut open: HashMap<String, HashSet<PathBuf>> = HashMap::new();
        let mut wait: Option<Duration> = None;
        for b in &editors.bufs {
            let Some(i) = self.spec_for(&b.path) else {
                continue;
            };
            let key = norm(&b.path);
            if self.skipped.contains(&key) {
                continue;
            }
            if self.checked.insert(key.clone()) {
                let rope = b.text.rope();
                let name = b.path.file_name().unwrap_or_default().to_string_lossy();
                let reason = if line_count(rope) > self.settings.max_lines {
                    Some(format!(
                        "{name} is over {} lines: language features are off for it.",
                        self.settings.max_lines
                    ))
                } else if has_lone_cr(rope) {
                    Some(format!(
                        "{name} has old Mac line endings (CR): language features are off for it."
                    ))
                } else {
                    None
                };
                if let Some(r) = reason {
                    out.push(LspEvent::Status(r, false));
                    self.skipped.insert(key);
                    continue;
                }
            }
            let name = self.settings.servers[i].name.clone();
            let Some(server) = self.server(i, out) else {
                continue;
            };
            if server.conn.is_none() {
                continue;
            }
            open.entry(name).or_default().insert(key);
            if let Some(w) = server.sync_doc(&b.path, &b.text, b.dirty, now, batch) {
                wait = Some(wait.map_or(w, |x| x.min(w)));
            }
        }
        for s in &mut self.servers {
            let keep = open.get(&s.spec.name);
            let gone: Vec<PathBuf> = s
                .docs
                .keys()
                .filter(|k| keep.is_none_or(|o| !o.contains(*k)))
                .cloned()
                .collect();
            for k in gone {
                s.close_doc(&k);
            }
        }
        // Closed tabs are checked again when they open again.
        let open_keys: HashSet<PathBuf> = editors.bufs.iter().map(|b| norm(&b.path)).collect();
        self.checked.retain(|k| open_keys.contains(k));
        self.skipped.retain(|k| open_keys.contains(k));
        wait
    }

    /// Files changed on disk: sent to every server that watches them
    /// (`workspace/didChangeWatchedFiles`, ADR 0012 decision 8).
    /// The repository's own files (`Class::Git`) are not sent; ignored files are, since a
    /// sourcemap is often in `.gitignore`.
    pub fn files_changed(&mut self, changed: &[crate::files::Change]) {
        let Some(root) = self.root.clone() else {
            return;
        };
        for s in &mut self.servers {
            if !s.initialized || s.watchers.is_empty() {
                continue;
            }
            let changes: Vec<Value> = changed
                .iter()
                .filter(|c| {
                    let rel = c.path.strip_prefix(&root).unwrap_or(&c.path);
                    c.class != crate::files::Class::Git
                        && s.watchers.iter().any(|(_, set)| set.is_match(rel))
                })
                .map(|c| {
                    // 2 Changed, 3 Deleted: a watcher event doesn't say "created".
                    let kind = if c.kind == crate::files::Kind::Gone {
                        3
                    } else {
                        2
                    };
                    json!({"uri": path_to_uri(&c.path), "type": kind})
                })
                .collect();
            if !changes.is_empty() {
                s.notify(
                    "workspace/didChangeWatchedFiles",
                    json!({"changes": changes}),
                );
            }
        }
    }

    /// Takes in what every server sent.
    pub fn poll(&mut self, out: &mut Vec<LspEvent>) {
        for s in &mut self.servers {
            // A left-off server a look asked to try again.
            if std::mem::take(&mut s.retry) && s.conn.is_none() {
                s.state = ServerState::Starting;
                s.start(&mut self.connect, out);
            }
            s.poll(&mut self.connect, out);
        }
    }

    /// Every diagnostic for `path`, from every server and every task.
    pub fn diagnostics_for(&self, path: &Path) -> impl Iterator<Item = &Diagnostic> {
        let key = norm(path);
        let k2 = key.clone();
        self.servers
            .iter()
            .filter_map(move |s| s.diagnostics.get(&key))
            .chain(self.external.values().filter_map(move |m| m.get(&k2)))
            .flatten()
    }

    /// Every file's diagnostics, merged across servers and tasks, sorted by path.
    pub fn all_diagnostics(&self) -> BTreeMap<&Path, Vec<&Diagnostic>> {
        let mut all: BTreeMap<&Path, Vec<&Diagnostic>> = BTreeMap::new();
        let maps = self
            .servers
            .iter()
            .map(|s| &s.diagnostics)
            .chain(self.external.values());
        for m in maps {
            for (p, d) in m {
                all.entry(p.as_path()).or_default().extend(d);
            }
        }
        all
    }

    /// Replaces the problems a task's matcher found (M12); an empty map clears them.
    pub fn set_external(&mut self, source: &str, diags: HashMap<PathBuf, Vec<Diagnostic>>) {
        let diags: BTreeMap<PathBuf, Vec<Diagnostic>> =
            diags.into_iter().map(|(p, d)| (norm(&p), d)).collect();
        if diags.is_empty() {
            self.external.remove(source);
        } else {
            self.external.insert(source.to_owned(), diags);
        }
    }

    /// The known server for `path` that was looked for and is not installed (ADR 0020
    /// decision 4): the status bar says so by its label and offers its install. That is
    /// one whose program is not on `PATH`, or one there in name only (a rustup proxy
    /// without its component), until it answers `initialize`.
    pub fn missing(&self, path: &Path) -> Option<&ServerSpec> {
        let spec = &self.settings.servers[self.spec_for(path)?];
        let in_name_only = || {
            self.servers
                .iter()
                .any(|s| s.spec.name == spec.name && s.left_off == Some(LeftOff::NotInstalled))
        };
        (spec.optional && (self.absent.contains(&spec.name) || in_name_only())).then_some(spec)
    }

    /// The known server for `path` that exited before it answered `initialize` for another
    /// reason than not being installed, and the last line it wrote on stderr: the status
    /// bar says it couldn't start, and a click shows its Output channel.
    pub fn couldnt_start(&self, path: &Path) -> Option<(&ServerSpec, Option<String>)> {
        let spec = &self.settings.servers[self.spec_for(path)?];
        let s = self
            .servers
            .iter()
            .find(|s| s.spec.name == spec.name && s.left_off == Some(LeftOff::CouldntStart))?;
        Some((spec, s.last_stderr()))
    }

    /// The server for `path` that waits for the folder to be trusted (ADR 0007, amended
    /// 2026-11-15): the status bar says so by its label and asks the trust question.
    pub fn waiting(&self, path: &Path) -> Option<&ServerSpec> {
        let spec = &self.settings.servers[self.spec_for(path)?];
        spec.waits.then_some(spec)
    }

    /// `path` is served by the built-in Luau without the Roblox definitions (ADR 0012
    /// decision 9, amended 2026-11-16): the status bar offers the download.
    pub fn definitions_missing(&self, path: &Path) -> bool {
        self.spec_for(path)
            .is_some_and(|i| self.settings.servers[i].definitions_missing)
    }

    /// Looks again for the known servers that were missing, after an install. Returns the
    /// labels of those found now; their files get their server at the next sync. The ones
    /// left off after they exited before `initialize` are tried again at the next poll
    /// (and are not in the list: [`LspEvent::Arrived`] says when one starts).
    pub fn look_again(&mut self) -> Vec<String> {
        for s in &mut self.servers {
            if s.left_off.is_some() && s.conn.is_none() {
                s.retry = true;
            }
        }
        let found: Vec<&ServerSpec> = self
            .settings
            .servers
            .iter()
            .filter(|s| self.absent.contains(&s.name) && crate::proc::find(&s.command).is_some())
            .collect();
        let labels = found.iter().map(|s| s.label.clone()).collect();
        if !found.is_empty() {
            let names: Vec<String> = found.iter().map(|s| s.name.clone()).collect();
            self.absent.retain(|n| !names.contains(n));
            self.checked.clear();
        }
        labels
    }

    /// The servers for the status bar.
    pub fn chips(&self) -> Vec<Chip> {
        self.servers
            .iter()
            .filter(|s| s.left_off.is_none())
            .map(|s| Chip {
                label: s.spec.label.clone(),
                state: s.state.clone(),
                progress: s
                    .progress
                    .values()
                    .next()
                    .map(|p| format!("{}: {p}", s.spec.label)),
                command: s.spec.command.clone(),
                version: s.version.clone(),
                failure: s.last_failure.clone(),
            })
            .collect()
    }

    /// Whether any server is running (for the Problems tab's empty state).
    pub fn any_running(&self) -> bool {
        self.servers.iter().any(|s| s.state == ServerState::Ready)
    }

    /// The ready server for `path`, if any.
    fn ready_for(&self, path: &Path) -> Option<usize> {
        let i = self.spec_for(path)?;
        let name = &self.settings.servers[i].name;
        self.servers
            .iter()
            .position(|s| s.spec.name == *name && s.initialized && s.conn.is_some())
    }

    /// The capabilities of the ready server for `path` (ADR 0012 decision 7: each feature
    /// only when the server offers it).
    pub fn capabilities(&self, path: &Path) -> Option<&lsp_types::ServerCapabilities> {
        self.servers[self.ready_for(path)?].caps.as_ref()
    }

    /// Sends a request about `buf` to its server, after flushing the buffer's held changes,
    /// so the server answers about the text on screen. `None` without a ready server.
    pub fn request(
        &mut self,
        buf: &crate::editor::Buffer,
        method: &'static str,
        params: Value,
    ) -> Option<ReqId> {
        let i = self.ready_for(&buf.path)?;
        let s = &mut self.servers[i];
        s.sync_doc(
            &buf.path,
            &buf.text,
            buf.dirty,
            Instant::now(),
            Duration::ZERO,
        );
        let id = s.request(method, params);
        Some(ReqId(s.spec.name.clone(), id))
    }

    /// The answer to `id`, once it came: `Ok(result)` or `Err(message)`.
    pub fn answer(&mut self, id: &ReqId) -> Option<Result<Value, String>> {
        self.servers
            .iter_mut()
            .find(|s| s.spec.name == id.0)?
            .answers
            .remove(&id.1)
    }

    /// Tells the server an answer is no longer wanted (`$/cancelRequest`).
    pub fn cancel(&mut self, id: &ReqId) {
        if let Some(s) = self.servers.iter_mut().find(|s| s.spec.name == id.0) {
            s.pending.remove(&id.1);
            s.notify("$/cancelRequest", json!({"id": id.1}));
        }
    }

    /// The settings names of the servers, for `Restart language server`.
    pub fn names(&self) -> Vec<(String, String)> {
        self.servers
            .iter()
            .map(|s| (s.spec.name.clone(), s.spec.label.clone()))
            .collect()
    }
}

/// The fake server and its helpers are shared with the code-intelligence tests.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::buffer::{ChangeSet, EditKind};
    use crate::rpc::{read_message, write_message};
    use std::io::{BufReader, PipeReader, PipeWriter};
    use std::sync::{Arc, Mutex};

    /// What the fake server saw.
    #[derive(Default)]
    pub(crate) struct Seen {
        /// Each open document's text, as the server rebuilt it from the changes.
        pub(crate) texts: HashMap<String, String>,
        /// The `languageId` of each `didOpen`.
        pub(crate) language_ids: Vec<String>,
        pub(crate) methods: Vec<String>,
        /// Answers to the server's own requests, by method.
        answers: HashMap<String, Value>,
        watched: Vec<Value>,
        /// The `initializationOptions` of the last `initialize`.
        pub(crate) init_options: Option<Value>,
    }

    /// Applies one LSP content change to `text`: lines end at LF, CRLF or CR (LSP 3.17), and
    /// columns count UTF-16 code units.
    fn apply_change(text: &mut String, change: &Value) {
        let new = change["text"].as_str().unwrap();
        let Some(range) = change.get("range") else {
            *text = new.to_owned();
            return;
        };
        let offset = |pos: &Value| -> usize {
            let (line, col) = (
                pos["line"].as_u64().unwrap() as usize,
                pos["character"].as_u64().unwrap() as usize,
            );
            // Byte offset of the line's start.
            let mut l = 0;
            let mut i = 0;
            let b = text.as_bytes();
            while l < line && i < b.len() {
                if b[i] == b'\r' {
                    i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                    l += 1;
                } else if b[i] == b'\n' {
                    i += 1;
                    l += 1;
                } else {
                    i += 1;
                }
            }
            let mut units = 0;
            for (j, c) in text[i..].char_indices() {
                if units >= col || c == '\n' || c == '\r' {
                    return i + j;
                }
                units += c.len_utf16();
            }
            text.len()
        };
        let (s, e) = (offset(&range["start"]), offset(&range["end"]));
        text.replace_range(s..e, new);
    }

    /// A fake language server over OS pipes. `crash` makes it exit right after answering
    /// `initialize`.
    fn fake_server(
        read: PipeReader,
        mut write: PipeWriter,
        seen: Arc<Mutex<Seen>>,
        crash: bool,
        sync: u8,
    ) {
        std::thread::spawn(move || {
            let mut r = BufReader::new(read);
            let mut next = 100;
            let out = |w: &mut PipeWriter, v: Value| {
                let _ = write_message(w, &v);
            };
            while let Ok(Some(msg)) = read_message(&mut r) {
                let method = msg["method"].as_str().unwrap_or_default().to_owned();
                let mut s = seen.lock().unwrap();
                if !method.is_empty() {
                    s.methods.push(method.clone());
                }
                match method.as_str() {
                    "initialize" => {
                        s.init_options = msg["params"].get("initializationOptions").cloned();
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": {
                                "capabilities": {
                                    "textDocumentSync": sync,
                                    "completionProvider": {"triggerCharacters": [".", ":"]},
                                    "signatureHelpProvider": {"triggerCharacters": ["(", ","]},
                                    "hoverProvider": true,
                                    "definitionProvider": true,
                                    "referencesProvider": true,
                                    "documentSymbolProvider": true,
                                    "workspaceSymbolProvider": true,
                                    "renameProvider": true,
                                    "documentFormattingProvider": true,
                                    "foldingRangeProvider": true,
                                    "semanticTokensProvider": {
                                        "legend": {
                                            "tokenTypes": ["function", "variable", "type"],
                                            "tokenModifiers": ["defaultLibrary"]
                                        },
                                        "full": true
                                    },
                                    "codeActionProvider": {"resolveProvider": true},
                                    "executeCommandProvider": {"commands": ["fake.cmd"]}
                                },
                                "serverInfo": {"name": "fake", "version": "9.9"}
                            }}),
                        );
                        if crash {
                            return;
                        }
                    }
                    "initialized" => {
                        for (method, params) in [
                            (
                                "workspace/configuration",
                                json!({"items": [{"section": "fake"}, {"section": "other"}]}),
                            ),
                            (
                                "client/unregisterCapability",
                                json!({"unregisterations": [{"id": "never", "method": "x"}]}),
                            ),
                            (
                                "client/registerCapability",
                                json!({"registrations": [{
                                    "id": "w", "method": "workspace/didChangeWatchedFiles",
                                    "registerOptions": {"watchers": [{"globPattern": "**/sourcemap.json"}]}
                                }]}),
                            ),
                            ("window/workDoneProgress/create", json!({"token": "idx"})),
                            ("workspace/workspaceFolders", Value::Null),
                        ] {
                            next += 1;
                            out(
                                &mut write,
                                json!({"jsonrpc": "2.0", "id": next, "method": method, "params": params}),
                            );
                        }
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "method": "$/progress", "params": {"token": "idx", "value": {"kind": "begin", "title": "Indexing"}}}),
                        );
                    }
                    "textDocument/didOpen" => {
                        let doc = &msg["params"]["textDocument"];
                        s.language_ids
                            .push(doc["languageId"].as_str().unwrap().to_owned());
                        s.texts.insert(
                            doc["uri"].as_str().unwrap().to_owned(),
                            doc["text"].as_str().unwrap().to_owned(),
                        );
                    }
                    "textDocument/didChange" => {
                        let uri = msg["params"]["textDocument"]["uri"]
                            .as_str()
                            .unwrap()
                            .to_owned();
                        let text = s.texts.get_mut(&uri).unwrap();
                        for c in msg["params"]["contentChanges"].as_array().unwrap() {
                            apply_change(text, c);
                        }
                    }
                    "textDocument/didClose" => {
                        s.texts
                            .remove(msg["params"]["textDocument"]["uri"].as_str().unwrap());
                    }
                    "workspace/didChangeWatchedFiles" => s.watched.push(msg["params"].clone()),
                    // Feature requests: fixed answers.
                    "textDocument/completion" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {
                            "isIncomplete": false,
                            "items": [
                                {"label": "add", "kind": 3, "insertText": "add(${1:a}, ${2:b})$0", "insertTextFormat": 2, "detail": "(a, b) -> number"},
                                {"label": "greeting", "kind": 5}
                            ]
                        }}),
                    ),
                    // A file that names `Other.luau` has its definition there, at line 2.
                    "textDocument/definition"
                        if s.texts
                            .get(msg["params"]["textDocument"]["uri"].as_str().unwrap_or(""))
                            .is_some_and(|t| t.contains("Other.luau")) =>
                    {
                        let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap();
                        let other = format!("{}/Other.luau", &uri[..uri.rfind('/').unwrap()]);
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                                {"uri": other, "range": {"start": {"line": 1, "character": 6}, "end": {"line": 1, "character": 9}}}
                            ]}),
                        );
                    }
                    "textDocument/definition" => {
                        let uri = msg["params"]["textDocument"]["uri"].clone();
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                                {"uri": uri, "range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 10}}},
                                {"uri": uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}}
                            ]}),
                        );
                    }
                    // The word at line 0, 6..10 renamed, plus a line in `Other.luau` beside it.
                    "textDocument/rename" => {
                        let uri = msg["params"]["textDocument"]["uri"].as_str().unwrap();
                        let other = format!("{}/Other.luau", &uri[..uri.rfind('/').unwrap()]);
                        let name = &msg["params"]["newName"];
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"changes": {
                                uri: [{"range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 10}}, "newText": name}],
                                other: [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 4}}, "newText": name}]
                            }}}),
                        );
                    }
                    // A file that says `as is` needs no change: `null`, as some servers answer.
                    "textDocument/formatting"
                        if s.texts
                            .get(msg["params"]["textDocument"]["uri"].as_str().unwrap_or(""))
                            .is_some_and(|t| t.contains("as is")) =>
                    {
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": null}),
                        );
                    }
                    // A first line naming the options it was given, and line 0's chars 5..7
                    // made one space.
                    "textDocument/formatting" => {
                        let o = &msg["params"]["options"];
                        let note = format!("-- {} {}\n", o["tabSize"], o["insertSpaces"]);
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                                {"range": {"start": {"line": 0, "character": 5}, "end": {"line": 0, "character": 7}}, "newText": " "},
                                {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": note}
                            ]}),
                        );
                    }
                    // A quick fix with an edit, and a preferred command-only action.
                    "textDocument/codeAction" => {
                        let uri = msg["params"]["textDocument"]["uri"].clone();
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                                {"title": "Add a comment", "kind": "quickfix", "edit": {"documentChanges": [{
                                    "textDocument": {"uri": uri, "version": null},
                                    "edits": [{"range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 0}}, "newText": "-- fixed\n"}]
                                }]}},
                                {"title": "Run it", "isPreferred": true, "command": {"title": "Run it", "command": "fake.cmd", "arguments": [1]}},
                                {"title": "Extract", "kind": "refactor.extract", "data": {"uri": uri}}
                            ]}),
                        );
                    }
                    // The edit an unresolved action left out.
                    "codeAction/resolve" => {
                        let mut a = msg["params"].clone();
                        let uri = a["data"]["uri"].as_str().unwrap().to_owned();
                        a["edit"] = json!({"changes": {uri: [
                            {"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}, "newText": "--x\n"}
                        ]}});
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": a}),
                        );
                    }
                    "textDocument/foldingRange" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                            {"startLine": 0, "endLine": 1}, {"startLine": 2, "endLine": 2}
                        ]}),
                    ),
                    // Line 0 col 6, 3 long: a function; line 1 col 0, 4 long: a default
                    // library variable (`game`).
                    "textDocument/semanticTokens/full" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {
                            "data": [0, 6, 3, 0, 0, 1, 0, 4, 1, 1]
                        }}),
                    ),
                    "workspace/executeCommand" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": null}),
                    ),
                    // Nested symbols, with a column after an astral char on its line.
                    "textDocument/documentSymbol" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": [{
                            "name": "Util", "kind": 13,
                            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 1, "character": 0}},
                            "selectionRange": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 10}},
                            "children": [{
                                "name": "add", "kind": 12,
                                "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 9}},
                                "selectionRange": {"start": {"line": 1, "character": 3}, "end": {"line": 1, "character": 6}}
                            }]
                        }]}),
                    ),
                    // Flat symbols in every open file whose name holds the query.
                    "workspace/symbol" => {
                        let q = msg["params"]["query"].as_str().unwrap_or_default();
                        let found: Vec<Value> = s
                            .texts
                            .keys()
                            .filter(|_| "greeting".contains(q))
                            .map(|uri| json!({
                                "name": "greeting", "kind": 12, "containerName": "Util",
                                "location": {"uri": uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 5}}}
                            }))
                            .collect();
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": found}),
                        );
                    }
                    "textDocument/references" => {
                        let uri = msg["params"]["textDocument"]["uri"].clone();
                        out(
                            &mut write,
                            json!({"jsonrpc": "2.0", "id": msg["id"], "result": [
                                {"uri": uri, "range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 10}}},
                                {"uri": uri, "range": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 4}}}
                            ]}),
                        );
                    }
                    "textDocument/hover" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {
                            "contents": {"kind": "markdown", "value": "```luau\nlocal Util: {}\n```"}
                        }}),
                    ),
                    "textDocument/signatureHelp" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": {
                            "signatures": [{"label": "add(a: number, b: number): number", "parameters": [{"label": "a: number"}, {"label": "b: number"}]}],
                            "activeSignature": 0, "activeParameter": 0
                        }}),
                    ),
                    "shutdown" => out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "id": msg["id"], "result": null}),
                    ),
                    "exit" => return,
                    _ => {}
                }
                // An answer to one of the server's requests.
                if method.is_empty() && msg.get("result").is_some() {
                    let n = msg["id"].as_i64().unwrap_or(0);
                    let which = [
                        "",
                        "workspace/configuration",
                        "client/unregisterCapability",
                        "client/registerCapability",
                        "window/workDoneProgress/create",
                        "workspace/workspaceFolders",
                    ];
                    if let Some(m) = which.get((n - 100) as usize) {
                        s.answers.insert((*m).to_owned(), msg["result"].clone());
                    }
                }
                // Diagnostics after every open or change: one per line holding "bad".
                if matches!(
                    method.as_str(),
                    "textDocument/didOpen" | "textDocument/didChange"
                ) {
                    let uri = msg["params"]["textDocument"]["uri"]
                        .as_str()
                        .unwrap()
                        .to_owned();
                    let text = s.texts[&uri].clone();
                    let diags: Vec<Value> = text.lines().enumerate().filter_map(|(i, l)| {
                        l.find("bad").map(|c| json!({
                            "range": {"start": {"line": i, "character": c}, "end": {"line": i, "character": c + 3}},
                            "severity": 1, "message": "bad thing", "source": "fake"
                        }))
                    }).collect();
                    // Answer in luau-lsp's URI form: a lower-case drive and an encoded colon.
                    let theirs = match uri.as_bytes().get(9) {
                        Some(b':') => {
                            format!("file:///{}%3A{}", uri[8..9].to_lowercase(), &uri[10..])
                        }
                        _ => uri.clone(),
                    };
                    out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": theirs, "diagnostics": diags}}),
                    );
                    // And one for a file outside the folder, which must be dropped.
                    out(
                        &mut write,
                        json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": {"uri": "file:///elsewhere/defs.d.luau", "diagnostics": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "message": "x"}]}}),
                    );
                }
            }
        });
    }

    pub(crate) fn temp_folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("atomacode-lsp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        norm(&std::fs::canonicalize(&d).unwrap_or(d))
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .into()
    }

    /// A client whose servers are fake ones; returns what they saw and how many started.
    pub(crate) fn fake_lsp(
        root: &Path,
        crash: bool,
        sync: u8,
    ) -> (Lsp, Arc<Mutex<Seen>>, Arc<Mutex<usize>>) {
        let seen: Arc<Mutex<Seen>> = Arc::default();
        let starts: Arc<Mutex<usize>> = Arc::default();
        let (s2, n2) = (seen.clone(), starts.clone());
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(move |_, _| {
            *n2.lock().unwrap() += 1;
            let (server_r, client_w) = std::io::pipe().unwrap();
            let (client_r, server_w) = std::io::pipe().unwrap();
            fake_server(server_r, server_w, s2.clone(), crash, sync);
            Ok(Connection::over(client_r, client_w, None))
        });
        lsp.set_settings(LspSettings {
            servers: vec![ServerSpec {
                name: "fake".into(),
                label: "Fake".into(),
                command: "fake".into(),
                args: vec![],
                extensions: vec!["luau".into()],
                comment: None,
                settings: json!({"answer": 42}),
                section: Some("fake".into()),
                ids: vec![("luau".into(), "luau-id".into())],
                optional: false,
                waits: false,
                definitions_missing: false,
                init_options: Value::Null,
            }],
            max_lines: 1_000,
            off: Vec::new(),
        });
        lsp.set_folder(Some(root.to_path_buf()));
        (lsp, seen, starts)
    }

    /// The fake server with the default line limit, for the benchmark's big files.
    pub(crate) fn fake_lsp_unlimited(root: &Path) -> Lsp {
        let (mut lsp, _, _) = fake_lsp(root, false, 2);
        lsp.settings.max_lines = DEFAULT_MAX_LINES;
        lsp
    }

    /// Polls and syncs until `done`, as the app does each frame; fails after 10 s.
    pub(crate) fn pump(lsp: &mut Lsp, e: &Editors, done: impl Fn(&Lsp) -> bool) -> Vec<LspEvent> {
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            lsp.poll(&mut out);
            lsp.sync(e, &mut out);
            if done(lsp) {
                return out;
            }
            assert!(Instant::now() < until, "timed out: {out:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(crate) fn open(root: &Path, name: &str, text: &str) -> (Editors, PathBuf) {
        let p = root.join(name);
        std::fs::write(&p, text).unwrap();
        let mut e = Editors::new();
        e.open(&p).unwrap();
        (e, p)
    }

    #[test]
    fn the_bundled_server_is_found_where_the_installers_put_it() {
        let name = format!("luau-lsp{}", std::env::consts::EXE_SUFFIX);
        // Windows and macOS: next to the executable.
        let flat = temp_folder("bundled-flat");
        assert_eq!(bundled_in(&flat, "luau-lsp"), None);
        std::fs::write(flat.join(&name), "").unwrap();
        assert_eq!(bundled_in(&flat, "luau-lsp"), Some(flat.join(&name)));
        // The Linux package: /usr/bin/atomacode and /usr/lib/atomacode/luau-lsp.
        let usr = temp_folder("bundled-usr");
        let bin = usr.join("bin");
        let lib = usr.join("lib").join("atomacode");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join(&name), "").unwrap();
        let found = bundled_in(&bin, "luau-lsp").unwrap();
        assert_eq!(
            std::fs::canonicalize(found).unwrap(),
            std::fs::canonicalize(lib.join(&name)).unwrap()
        );
    }

    #[test]
    fn uris_round_trip_in_the_server_form() {
        let p = if cfg!(windows) {
            PathBuf::from(r"C:\proj é x\Main.luau")
        } else {
            PathBuf::from("/proj é x/Main.luau")
        };
        let uri = path_to_uri(&p);
        assert!(uri.starts_with("file:///"), "{uri}");
        assert!(uri.contains("%20%C3%A9%20"), "{uri}");
        assert_eq!(uri_to_path(&uri).unwrap(), p);
        if cfg!(windows) {
            // luau-lsp's form: lower-case drive, encoded colon.
            assert_eq!(
                uri_to_path("file:///c%3A/proj%20%C3%A9%20x/Main.luau").unwrap(),
                p
            );
        }
        assert!(uri_to_path("https://x").is_none());
    }

    #[test]
    fn lifecycle_sync_diagnostics_and_server_requests() {
        let root = temp_folder("life");
        let (mut e, p) = open(&root, "Main.luau", "local ok = 1\nlocal bad = 2\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        pump(&mut lsp, &e, |l| l.diagnostics_for(&p).count() == 1);
        let d = lsp.diagnostics_for(&p).next().unwrap();
        assert_eq!((d.range.start.line, d.range.start.character), (1, 6));
        // Outside the folder: dropped.
        assert_eq!(lsp.all_diagnostics().len(), 1);
        // The server reads our answers to its requests on its own time.
        // Configuration, unregister, register, progress/create and workspace folders.
        pump(&mut lsp, &e, |_| seen.lock().unwrap().answers.len() == 5);
        {
            let s = seen.lock().unwrap();
            // The folder by its own name, as in `initialize`, not the server's label.
            let name = root.file_name().unwrap().to_string_lossy();
            assert_eq!(
                s.answers["workspace/workspaceFolders"],
                json!([{"uri": path_to_uri(&root), "name": name}])
            );
            assert_eq!(
                s.answers["workspace/configuration"],
                json!([{"answer": 42}, null])
            );
            assert_eq!(s.answers["client/unregisterCapability"], Value::Null);
            assert_eq!(s.answers["client/registerCapability"], Value::Null);
        }
        assert_eq!(lsp.chips()[0].progress.as_deref(), Some("Fake: Indexing"));
        assert_eq!(lsp.chips()[0].version.as_deref(), Some("9.9"));
        // An edit that removes the bad line clears the diagnostic.
        let b = &mut e.bufs[0];
        let len = b.text.rope().len_chars();
        b.text.edit(
            ChangeSet::replace(len, [(13..len, "local fine = 2\n")]).unwrap(),
            EditKind::Other,
            0.0,
        );
        pump(&mut lsp, &e, |l| l.diagnostics_for(&p).count() == 0);
        assert_eq!(
            seen.lock().unwrap().texts.values().next().unwrap(),
            "local ok = 1\nlocal fine = 2\n"
        );
        // The file was opened with its extension's language id, not the server's name.
        assert_eq!(seen.lock().unwrap().language_ids, ["luau-id"]);
        // Watched files.
        let change = |name: &str, kind| crate::files::Change {
            path: root.join(name),
            kind,
            class: crate::files::Class::Ignored,
        };
        lsp.files_changed(&[
            change("sourcemap.json", crate::files::Kind::Gone),
            change("other.txt", crate::files::Kind::File),
        ]);
        pump(&mut lsp, &e, |_| !seen.lock().unwrap().watched.is_empty());
        let w = seen.lock().unwrap().watched[0].clone();
        assert_eq!(w["changes"].as_array().unwrap().len(), 1);
        assert_eq!(w["changes"][0]["type"], 3, "a missing file is deleted");
        // Closing the tab closes the document.
        e.close(0);
        pump(&mut lsp, &e, |_| seen.lock().unwrap().texts.is_empty());
        lsp.shutdown();
        let until = Instant::now() + Duration::from_secs(5);
        while !seen.lock().unwrap().methods.iter().any(|m| m == "exit") {
            assert!(Instant::now() < until, "no exit");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn full_sync_sends_the_whole_text() {
        let root = temp_folder("full");
        let (mut e, _) = open(&root, "A.luau", "a\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 1);
        pump(&mut lsp, &e, |_| !seen.lock().unwrap().texts.is_empty());
        e.bufs[0].text.insert("xyz", 0.0);
        pump(&mut lsp, &e, |_| {
            seen.lock()
                .unwrap()
                .texts
                .values()
                .next()
                .is_some_and(|t| t == "xyza\n")
        });
    }

    /// The roadmap M6 property: after random edits, the text the server rebuilds from the
    /// sent changes equals the buffer, byte for byte.
    #[test]
    fn random_edits_reach_the_server_exactly() {
        let root = temp_folder("prop");
        let (mut e, _) = open(
            &root,
            "P.luau",
            "local a = 1\r\nlocal b = \"é😀\"\n\nreturn a\n",
        );
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        // No batching: each round's changes go out at once.
        lsp.batch = Duration::ZERO;
        pump(&mut lsp, &e, |_| !seen.lock().unwrap().texts.is_empty());
        let pieces = ["", "x", "é", "😀", "\n", "\r\n", "ab cd", "\t"];
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1)) as usize
        };
        for round in 0..300 {
            // Several edits per round, so batches of changes go out together.
            for _ in 0..1 + next(4) {
                let doc = &mut e.bufs[0].text;
                let len = doc.rope().len_chars();
                let a = next(len as u64 + 1);
                let b = (a + next(4)).min(len);
                let text = pieces[next(pieces.len() as u64)];
                if let Some(cs) = ChangeSet::replace(len, [(a..b, text)]) {
                    doc.edit(cs, EditKind::Other, round as f64);
                }
            }
            if round % 3 == 0 {
                // Undo too: it goes through the journal like any edit.
                let _ = e.bufs[0].text.undo();
            }
            let want = e.bufs[0].text.text();
            let until = Instant::now() + Duration::from_secs(5);
            let mut out = Vec::new();
            loop {
                lsp.poll(&mut out);
                lsp.sync(&e, &mut out);
                let got = seen
                    .lock()
                    .unwrap()
                    .texts
                    .values()
                    .next()
                    .cloned()
                    .unwrap_or_default();
                if got == want {
                    break;
                }
                if Instant::now() > until {
                    assert_eq!(got, want, "round {round}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn a_crashing_server_restarts_then_stays_off() {
        let root = temp_folder("crash");
        let (e, _) = open(&root, "C.luau", "x\n");
        let (mut lsp, _, starts) = fake_lsp(&root, true, 2);
        let out = pump(&mut lsp, &e, |l| {
            l.chips()
                .first()
                .is_some_and(|c| c.state == ServerState::Stopped)
        });
        assert_eq!(*starts.lock().unwrap(), MAX_CRASHES);
        assert!(
            out.iter()
                .any(|ev| matches!(ev, LspEvent::Status(t, true) if t.contains("stopped")))
        );
        assert!(
            out.iter()
                .any(|ev| matches!(ev, LspEvent::Log { text, .. } if text.contains("Restarting")))
        );
    }

    #[test]
    fn a_server_is_turned_off_by_name() {
        let t: toml::Table = toml::from_str(
            "[luau]\nenabled = false\n[rust-analyzer]\nenabled = false\n\
             [json]\ncommand = 'x'\nextensions = ['json']\nenabled = true\n",
        )
        .unwrap();
        let (s, problems) = from_settings(Some(&t), None);
        assert!(problems.is_empty(), "{problems:?}");
        // An entry that only turns a server off needs no command.
        assert_eq!(s.off, ["luau", "rust-analyzer"]);
        let names: Vec<&str> = s.servers.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["json"]);
    }

    /// The HTML, CSS and JSON servers offer formatting only when `initialize` asks for it
    /// with `provideFormatter` (user study item lang-05; Helix's languages.toml sets the
    /// same): Atoma Code's list says so and the server is told; `[lsp.<name>]
    /// initialization_options` does the same for the user's own; a server with none gets none.
    #[test]
    fn a_server_gets_its_initialization_options() {
        let all = crate::ext::builtin();
        let list = all
            .iter()
            .find(|e| e.id == "atomacode.language-servers")
            .unwrap();
        let program = |name: &str| list.programs.iter().find(|p| p.name == name).unwrap();
        for name in ["html", "css", "json"] {
            let want = json!({"provideFormatter": true});
            assert_eq!(program(name).init_options, want, "{name}");
        }
        assert!(program("yaml").init_options.is_null());
        let t: toml::Table = toml::from_str(
            "[mine]\ncommand = 'x'\nextensions = ['x']\n\
             [mine.initialization_options]\nprovideFormatter = true\n",
        )
        .unwrap();
        let (s, problems) = from_settings(Some(&t), None);
        assert!(problems.is_empty(), "{problems:?}");
        let mine = s.servers.iter().find(|x| x.name == "mine").unwrap();
        assert_eq!(mine.init_options, json!({"provideFormatter": true}));
        assert!(s.servers[0].init_options.is_null(), "luau has none");

        let root = temp_folder("init-options");
        let (e, _) = open(&root, "index.html", "<p>hi</p>\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        let mut html = ServerSpec::of_extension(
            list,
            program("html"),
            vec![("html".into(), "html".into())],
            true,
        );
        // Started even though vscode-html-language-server isn't installed: the fake answers.
        html.optional = false;
        lsp.set_settings(LspSettings {
            servers: vec![html],
            max_lines: 1_000,
            off: Vec::new(),
        });
        pump(&mut lsp, &e, |_| !seen.lock().unwrap().texts.is_empty());
        let sent = seen.lock().unwrap().init_options.clone();
        assert_eq!(sent, Some(json!({"provideFormatter": true})));
        lsp.shutdown();
        // The fake's own spec has none: no key at all.
        let (e, _) = open(&root, "A.luau", "x\n");
        let (mut lsp, seen, _) = fake_lsp(&root, false, 2);
        pump(&mut lsp, &e, |_| !seen.lock().unwrap().texts.is_empty());
        assert_eq!(seen.lock().unwrap().init_options, None);
        lsp.shutdown();
    }

    /// A known server (ADR 0020 decision 4) is left alone when it isn't installed, and
    /// left off with no server chip when it exits before it starts.
    #[test]
    fn a_known_server_that_is_missing_or_exits_at_once_gets_no_server_chip() {
        let root = temp_folder("optional");
        let (e, _) = open(&root, "C.luau", "x\n");
        let starts: Arc<Mutex<usize>> = Arc::default();
        let n = starts.clone();
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(move |_, _| {
            *n.lock().unwrap() += 1;
            // A server that exits at once: its ends of both pipes are closed.
            let (_, client_w) = std::io::pipe().unwrap();
            let (client_r, _) = std::io::pipe().unwrap();
            Ok(Connection::over(client_r, client_w, None))
        });
        let known = |command: &str| LspSettings {
            servers: vec![ServerSpec {
                name: "known".into(),
                label: "Known".into(),
                command: command.into(),
                args: vec![],
                extensions: vec!["luau".into()],
                comment: None,
                settings: Value::Null,
                section: None,
                ids: vec![],
                optional: true,
                waits: false,
                definitions_missing: false,
                init_options: Value::Null,
            }],
            max_lines: 1_000,
            off: Vec::new(),
        };
        // Not installed: nothing starts, and nothing is said.
        lsp.set_settings(known("no-such-server-here"));
        lsp.set_folder(Some(root.to_path_buf()));
        let mut out = Vec::new();
        for _ in 0..3 {
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
        }
        assert!(out.is_empty() && lsp.chips().is_empty(), "{out:?}");
        assert_eq!(*starts.lock().unwrap(), 0);
        // It is named as missing for its files, so the status bar can offer its install; a
        // look that still doesn't find it changes nothing.
        let file = root.join("C.luau");
        assert_eq!(lsp.missing(&file).map(|s| s.name.as_str()), Some("known"));
        assert_eq!(lsp.missing(&root.join("notes.txt")), None);
        assert!(lsp.look_again().is_empty());
        assert_eq!(lsp.missing(&file).map(|s| s.name.as_str()), Some("known"));
        // On PATH (`cargo` is, here), but it exits at once and says nothing: it starts once,
        // says so in its channel, gets no server chip, no error and no restart, and is
        // named as one that couldn't start, for its files.
        lsp.set_settings(known("cargo"));
        let out = pump(&mut lsp, &e, |l| {
            l.servers.iter().any(|s| s.left_off.is_some())
        });
        assert!(lsp.chips().is_empty());
        assert!(out.iter().any(|ev| matches!(
            ev,
            LspEvent::Log { level: Level::Warn, text, .. } if text.contains("left off")
        )));
        assert!(!out.iter().any(|ev| matches!(ev, LspEvent::Status(_, true))));
        let more = pump(&mut lsp, &e, |_| true);
        assert!(more.is_empty(), "{more:?}");
        assert_eq!(*starts.lock().unwrap(), 1);
        let (spec, last) = lsp.couldnt_start(&file).expect("couldn't start");
        assert_eq!((spec.name.as_str(), last), ("known", None));
        assert_eq!(lsp.couldnt_start(&root.join("notes.txt")), None);
        // After an install the program is there: a look finds it, and it is missing no more.
        // (`cargo` stands in for a server that has just been installed.)
        assert_eq!(
            lsp.missing(&file),
            None,
            "a program that is found is not missing"
        );
        lsp.absent.insert("known".into());
        assert_eq!(lsp.missing(&file).map(|s| s.name.as_str()), Some("known"));
        assert_eq!(lsp.look_again(), ["Known"], "by its label");
        assert_eq!(lsp.missing(&file), None);
        assert!(lsp.look_again().is_empty());
    }

    /// rustup's proxy for rust-analyzer with its component missing (user study item
    /// lang-10): the server is named as not installed, so the status bar offers its
    /// install, and a look tries it again until it starts. Another reason to exit is a
    /// `couldn't start`; a server that is turned off gets neither.
    #[test]
    fn a_rustup_proxy_without_its_component_is_not_installed() {
        use std::sync::atomic::{AtomicBool, Ordering};
        /// What rustup 1.29.3's proxy wrote here for `rust-analyzer --version`, with the
        /// component missing (measured, 2026-11-20).
        const RUSTUP_1_29: &str = "error: Unknown binary 'rust-analyzer.exe' in official toolchain 'stable-x86_64-pc-windows-msvc'.";
        let root = temp_folder("rustup-proxy");
        let (e, file) = open(&root, "main.rs", "fn main() {}\n");
        let spec = ServerSpec {
            name: "rust-analyzer".into(),
            label: "Rust (rust-analyzer)".into(),
            // On PATH here, standing in for the proxy.
            command: "cargo".into(),
            args: vec![],
            extensions: vec!["rs".into()],
            comment: None,
            settings: Value::Null,
            section: None,
            ids: vec![],
            optional: true,
            waits: false,
            definitions_missing: false,
            init_options: Value::Null,
        };
        let settings = LspSettings {
            servers: vec![spec],
            max_lines: 1_000,
            off: Vec::new(),
        };
        // Older rustups' words, the default toolchain's and a nightly's, as rustup's test
        // suite has them (tests/suite/cli_misc.rs, `run_rls_when_not_installed*`, with
        // rust-analyzer for rls; not run here); then each line alone.
        let variants: [&[&str]; 5] = [
            &[RUSTUP_1_29],
            &[
                "error: 'rust-analyzer.exe' is not installed for the toolchain 'stable-x86_64-pc-windows-msvc'.",
                "To install, run `rustup component add rust-analyzer`",
            ],
            &[
                "error: 'rust-analyzer.exe' is not installed for the toolchain 'nightly-x86_64-pc-windows-msvc'.",
                "To install, run `rustup component add --toolchain nightly-x86_64-pc-windows-msvc rust-analyzer`",
            ],
            &["error: 'rust-analyzer' is not installed for the toolchain 'stable'."],
            &[
                "info: syncing",
                "To install, run `rustup component add rust-analyzer`",
            ],
        ];
        for lines in variants {
            let words: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
            let starts: Arc<Mutex<usize>> = Arc::default();
            let installed = Arc::new(AtomicBool::new(false));
            let (n, there) = (starts.clone(), installed.clone());
            let mut lsp = Lsp::new(None);
            lsp.connect = Box::new(move |_, _| {
                *n.lock().unwrap() += 1;
                if there.load(Ordering::SeqCst) {
                    let (server_r, client_w) = std::io::pipe().unwrap();
                    let (client_r, server_w) = std::io::pipe().unwrap();
                    fake_server(server_r, server_w, Arc::default(), false, 2);
                    return Ok(Connection::over(client_r, client_w, None));
                }
                // Writes rustup's words on stderr and exits.
                let (_, client_w) = std::io::pipe().unwrap();
                let (client_r, _) = std::io::pipe().unwrap();
                let mut c = Connection::over(client_r, client_w, None);
                let (tx, rx) = std::sync::mpsc::channel();
                for l in &words {
                    tx.send(l.clone()).unwrap();
                }
                c.stderr = rx;
                Ok(c)
            });
            lsp.set_settings(settings.clone());
            lsp.set_folder(Some(root.clone()));
            let out = pump(&mut lsp, &e, |l| {
                l.servers.iter().any(|s| s.left_off.is_some())
            });
            let missing = lsp.missing(&file).map(|s| s.name.as_str());
            assert_eq!(missing, Some("rust-analyzer"), "{lines:?}");
            assert!(lsp.couldnt_start(&file).is_none(), "{lines:?}");
            assert!(lsp.chips().is_empty(), "no server chip");
            // Said in its channel, its words kept at Warn; no error in the status bar.
            assert!(out.iter().any(|ev| matches!(
                ev,
                LspEvent::Log { level: Level::Warn, text, .. } if text.contains("it is not installed")
            )));
            let last = *lines.last().unwrap();
            assert!(out.iter().any(|ev| matches!(
                ev,
                LspEvent::Log { level: Level::Warn, text, .. } if text == last
            )));
            assert!(
                !out.iter().any(|ev| matches!(ev, LspEvent::Status(..))),
                "{out:?}"
            );
            // No restarts by itself.
            assert!(pump(&mut lsp, &e, |_| true).is_empty());
            assert_eq!(*starts.lock().unwrap(), 1);
            // A look tries it again (not as found: it hasn't started yet); still not
            // installed, it says so once more at Info only, and stays missing.
            assert!(lsp.look_again().is_empty());
            let out = pump(&mut lsp, &e, |_| *starts.lock().unwrap() == 2);
            let out2 = pump(&mut lsp, &e, |l| {
                l.servers.iter().all(|s| s.conn.is_none() && !s.retry)
            });
            let out: Vec<LspEvent> = out.into_iter().chain(out2).collect();
            assert!(
                !out.iter().any(|ev| matches!(
                    ev,
                    LspEvent::Log {
                        level: Level::Warn,
                        ..
                    } | LspEvent::Status(..)
                )),
                "{out:?}"
            );
            assert!(out.iter().any(|ev| matches!(
                ev,
                LspEvent::Log { level: Level::Info, text, .. } if text.contains("again")
            )));
            assert_eq!(
                lsp.missing(&file).map(|s| s.name.as_str()),
                Some("rust-analyzer")
            );
            // Installed now: the next look starts it, it is missing no more, it has its
            // chip, and the app is told it arrived.
            installed.store(true, Ordering::SeqCst);
            lsp.look_again();
            let out = pump(&mut lsp, &e, |l| {
                l.chips()
                    .first()
                    .is_some_and(|c| c.state == ServerState::Ready)
            });
            assert!(
                out.iter()
                    .any(|ev| *ev == LspEvent::Arrived("Rust (rust-analyzer)".into())),
                "{out:?}"
            );
            assert_eq!(lsp.missing(&file), None);
            assert!(lsp.couldnt_start(&file).is_none());
            assert_eq!(*starts.lock().unwrap(), 3);
            lsp.shutdown();
        }

        // Other words on stderr (a bad config, say): couldn't start, with its last line in
        // the status bar and its lines kept at Warn; never offered as an install.
        let mut lsp = Lsp::new(None);
        let starts: Arc<Mutex<usize>> = Arc::default();
        let n = starts.clone();
        lsp.connect = Box::new(move |_, _| {
            *n.lock().unwrap() += 1;
            let (_, client_w) = std::io::pipe().unwrap();
            let (client_r, _) = std::io::pipe().unwrap();
            let mut c = Connection::over(client_r, client_w, None);
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send("Failed to load workspaces".to_owned()).unwrap();
            tx.send("error: invalid config: unknown field `cargo.foo`".to_owned())
                .unwrap();
            c.stderr = rx;
            Ok(c)
        });
        lsp.set_settings(settings.clone());
        lsp.set_folder(Some(root.clone()));
        let out = pump(&mut lsp, &e, |l| {
            l.servers.iter().any(|s| s.left_off.is_some())
        });
        assert_eq!(lsp.missing(&file), None, "no install offer");
        let (spec, last) = lsp.couldnt_start(&file).expect("couldn't start");
        assert_eq!(spec.label, "Rust (rust-analyzer)");
        assert_eq!(
            last.as_deref(),
            Some("error: invalid config: unknown field `cargo.foo`")
        );
        assert!(lsp.chips().is_empty());
        for want in [
            "Failed to load workspaces",
            "error: invalid config: unknown field `cargo.foo`",
        ] {
            assert!(out.iter().any(|ev| matches!(
                ev,
                LspEvent::Log { level: Level::Warn, text, .. } if text == want
            )));
        }
        assert!(out.iter().any(|ev| matches!(
            ev,
            LspEvent::Status(t, true) if t.ends_with("unknown field `cargo.foo`")
        )));
        // A look tries it again too.
        lsp.look_again();
        pump(&mut lsp, &e, |_| *starts.lock().unwrap() == 2);
        lsp.shutdown();

        // Turned off (`enabled = false` leaves it out of the servers): nothing at all.
        lsp.set_settings(LspSettings {
            servers: Vec::new(),
            max_lines: 1_000,
            off: vec!["rust-analyzer".into()],
        });
        let out = pump(&mut lsp, &e, |_| true);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(lsp.missing(&file), None);
        assert!(lsp.couldnt_start(&file).is_none());
        assert!(lsp.chips().is_empty());
        assert!(!rustup_says_not_installed("error: invalid config"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A server installed into a folder that went on `PATH` after Atoma Code started is
    /// found by a look once that folder is added (`proc::refresh_path`'s setter; user study
    /// item lang-28).
    #[test]
    fn a_look_after_a_path_refresh_finds_a_server_in_a_new_folder() {
        let root = temp_folder("path-refresh");
        let bin = root.join("new-bin");
        std::fs::create_dir_all(&bin).unwrap();
        let name = format!("atomacode-fake-server-{}", std::process::id());
        let program = bin.join(if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.clone()
        });
        std::fs::write(&program, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let mut lsp = Lsp::new(None);
        lsp.set_settings(LspSettings {
            servers: vec![ServerSpec {
                name: "fake".into(),
                label: "Fake".into(),
                command: name.clone(),
                args: vec![],
                extensions: vec!["fake".into()],
                comment: None,
                settings: Value::Null,
                section: None,
                ids: vec![],
                optional: true,
                waits: false,
                definitions_missing: false,
                init_options: Value::Null,
            }],
            max_lines: 1_000,
            off: Vec::new(),
        });
        lsp.absent.insert("fake".into());
        assert!(lsp.look_again().is_empty(), "not on PATH yet");
        let added = crate::proc::add_to_path(vec![bin.clone()]);
        assert_eq!(added, std::slice::from_ref(&bin));
        assert_eq!(crate::proc::find(&name), Some(program));
        assert_eq!(lsp.look_again(), ["Fake"]);
        assert!(crate::proc::add_to_path(vec![bin]).is_empty(), "added once");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// typescript-language-server's words when it finds no TypeScript it can use (its
    /// lib/cli.mjs, 6.1.0), as it puts them in its answer to `initialize`.
    const NO_TYPESCRIPT: &str = "Request initialize failed with message: Could not find a valid TypeScript installation. Please ensure that the \"typescript\" dependency is installed in the workspace or that a valid `tsserver.path` is specified. Exiting.";
    const TS_FIX: &str =
        "Run npm install -g typescript@6: no usable TypeScript (TypeScript 7 has no tsserver yet)";

    /// The known JavaScript and TypeScript server, as the app makes it from the built-in
    /// list, in a trusted folder, with `command`.
    fn typescript_spec(command: &str) -> ServerSpec {
        let builtin = crate::ext::builtin();
        let mut programs = builtin
            .iter()
            .flat_map(|e| e.programs.iter().map(move |p| (e, p)));
        let (ext, p) = programs.find(|(_, p)| p.name == "typescript").unwrap();
        let files = crate::ext::files_of(p, &builtin);
        ServerSpec {
            command: command.into(),
            ..ServerSpec::of_extension(ext, p, files, true)
        }
    }

    /// A known server that can't start says why, in the status bar and its channel: the
    /// last line it wrote on stderr when it exits before `initialize`, or its refusal of
    /// `initialize`. typescript's missing TypeScript gets the fix. The chips name it by its
    /// label.
    #[test]
    fn a_known_server_that_cannot_start_says_why() {
        let root = temp_folder("cannot-start");
        let (e, js) = open(&root, "app.js", "let x = 1;\n");
        let settings = |command: &str| LspSettings {
            servers: vec![typescript_spec(command)],
            max_lines: 1_000,
            off: Vec::new(),
        };
        // Not installed: the status bar names it by its label.
        let mut lsp = Lsp::new(None);
        lsp.set_settings(settings("no-such-typescript-language-server"));
        lsp.set_folder(Some(root.clone()));
        let mut out = Vec::new();
        lsp.sync(&e, &mut out);
        let missing = lsp.missing(&js).expect("missing");
        assert_eq!(
            (missing.name.as_str(), missing.label.as_str()),
            ("typescript", "JavaScript and TypeScript")
        );
        // It writes why on stderr, then exits before `initialize` (`cargo` stands in for a
        // program that is on PATH).
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(|_, _| {
            let (_, client_w) = std::io::pipe().unwrap();
            let (client_r, _) = std::io::pipe().unwrap();
            let mut c = Connection::over(client_r, client_w, None);
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send("Starting".to_owned()).unwrap();
            tx.send(NO_TYPESCRIPT.to_owned()).unwrap();
            tx.send("   ".to_owned()).unwrap();
            c.stderr = rx;
            Ok(c)
        });
        lsp.set_settings(settings("cargo"));
        lsp.set_folder(Some(root.clone()));
        let out = pump(&mut lsp, &e, |l| {
            l.servers.iter().any(|s| s.left_off.is_some())
        });
        // The status bar gives only the fix, its command first, so a status cut at the
        // default window size (about 65 characters) still shows the command; the channel
        // gives the server's words too.
        let want = format!("{TS_FIX}.");
        assert!(want.starts_with("Run npm install -g typescript@6"));
        let said =
            format!("JavaScript and TypeScript couldn't start. {TS_FIX}. It said: {NO_TYPESCRIPT}");
        assert!(
            out.iter()
                .any(|ev| matches!(ev, LspEvent::Status(t, true) if *t == want)),
            "{out:?}"
        );
        assert!(out.iter().any(|ev| matches!(
            ev,
            LspEvent::Log { server, level: Level::Error, text } if *text == said && server == "JavaScript and TypeScript"
        )));
        // Without a known fix the status bar gives the server's words.
        let mut other = Vec::new();
        lsp.servers[0].failed_to_start("error: no such component", &mut other);
        assert!(matches!(
            &other[1],
            LspEvent::Status(t, true) if t == "JavaScript and TypeScript couldn't start: error: no such component"
        ));
        assert!(lsp.chips().is_empty(), "still no chip");
        // It refuses `initialize` and keeps running, as typescript-language-server does.
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(|_, _| {
            let (server_r, client_w) = std::io::pipe().unwrap();
            let (client_r, mut server_w) = std::io::pipe().unwrap();
            std::thread::spawn(move || {
                let mut r = BufReader::new(server_r);
                while let Ok(Some(msg)) = read_message(&mut r) {
                    if msg["method"] == "initialize" {
                        let error = json!({"code": -32603, "message": NO_TYPESCRIPT});
                        let answer = json!({"jsonrpc": "2.0", "id": msg["id"], "error": error});
                        let _ = write_message(&mut server_w, &answer);
                    }
                }
            });
            Ok(Connection::over(client_r, client_w, None))
        });
        lsp.set_settings(settings("cargo"));
        lsp.set_folder(Some(root.clone()));
        let out = pump(&mut lsp, &e, |l| {
            l.chips()
                .first()
                .is_some_and(|c| c.state == ServerState::Stopped)
        });
        assert!(
            out.iter()
                .any(|ev| matches!(ev, LspEvent::Status(t, true) if *t == want)),
            "{out:?}"
        );
        assert_eq!(lsp.chips()[0].label, "JavaScript and TypeScript");
        // The stopped chip keeps the fix after the status has gone.
        assert_eq!(lsp.chips()[0].failure.as_deref(), Some(TS_FIX));
        assert!(lsp.servers[0].conn.is_none(), "it is stopped");
        // A restart forgets it.
        lsp.restart("typescript");
        lsp.sync(&e, &mut Vec::new());
        assert_eq!(lsp.chips()[0].failure, None);
        lsp.shutdown();
        // Another server's refusal is said as it is, with no fix.
        let other = start_fix("pyright", NO_TYPESCRIPT);
        assert_eq!(other, None);
        assert_eq!(
            start_fix(
                "typescript",
                "The TypeScript of the workspace (TypeScript 7.0.2 at \"x\") provides no tsserver.js. No other valid TypeScript installation was found. Exiting."
            ),
            Some("Run npm install -g typescript@6: TypeScript 7 has no tsserver yet"),
            "a workspace's TypeScript 7"
        );
    }

    /// In a folder that isn't trusted, a known server that runs the folder's code is not
    /// started and is said to wait; one that doesn't, and luau-lsp, start. Trusting the
    /// folder starts it (ADR 0007, amended 2026-11-15).
    #[test]
    fn a_server_that_runs_the_folders_code_waits_for_trust() {
        let root = temp_folder("trust-wait");
        let (mut e, luau) = open(&root, "C.luau", "x\n");
        let rs = root.join("main.rs");
        std::fs::write(&rs, "fn main() {}\n").unwrap();
        e.open(&rs).unwrap();
        let json = root.join("a.json");
        std::fs::write(&json, "{}\n").unwrap();
        e.open(&json).unwrap();
        let started: Arc<Mutex<Vec<String>>> = Arc::default();
        let s2 = started.clone();
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(move |spec, _| {
            s2.lock().unwrap().push(spec.name.clone());
            let (server_r, client_w) = std::io::pipe().unwrap();
            let (client_r, server_w) = std::io::pipe().unwrap();
            fake_server(server_r, server_w, Arc::default(), false, 2);
            Ok(Connection::over(client_r, client_w, None))
        });
        let builtin = crate::ext::builtin();
        let settings = |trusted: bool| {
            let (mut s, _) = from_settings(None, None);
            let known = builtin
                .iter()
                .flat_map(|e| e.programs.iter().map(move |p| (e, p)));
            for (ext, p) in known.filter(|(_, p)| ["rust-analyzer", "json"].contains(&&*p.name)) {
                let files = crate::ext::files_of(p, &builtin);
                let spec = ServerSpec::of_extension(ext, p, files, trusted);
                // `cargo` is on PATH here: it stands in for an installed server.
                s.servers.push(ServerSpec {
                    command: "cargo".into(),
                    ..spec
                });
            }
            s
        };
        let names = |s: &Arc<Mutex<Vec<String>>>| {
            let mut n = s.lock().unwrap().clone();
            n.sort();
            n
        };
        lsp.set_settings(settings(false));
        lsp.set_folder(Some(root.clone()));
        pump(&mut lsp, &e, |_| started.lock().unwrap().len() >= 2);
        for _ in 0..5 {
            pump(&mut lsp, &e, |_| true);
        }
        assert_eq!(names(&started), ["json", "luau"]);
        assert_eq!(
            lsp.waiting(&rs).map(|s| s.name.as_str()),
            Some("rust-analyzer")
        );
        assert_eq!((lsp.waiting(&luau), lsp.waiting(&json)), (None, None));
        assert_eq!(lsp.missing(&rs), None, "waiting is not missing");
        // Trusted: it starts at the next sync, and the others keep running.
        lsp.set_settings(settings(true));
        pump(&mut lsp, &e, |_| started.lock().unwrap().len() >= 3);
        assert_eq!(names(&started), ["json", "luau", "rust-analyzer"]);
        assert_eq!(lsp.waiting(&rs), None);
        // No longer trusted: it stops, and waits again.
        lsp.set_settings(settings(false));
        assert!(lsp.servers.iter().all(|s| s.spec.name != "rust-analyzer"));
        assert_eq!(
            lsp.waiting(&rs).map(|s| s.name.as_str()),
            Some("rust-analyzer")
        );
        lsp.shutdown();
    }

    /// A user's `[lsp.<name>]` that takes the place of a known server that runs the folder's
    /// code, by its name or for its file types, waits for trust like it; one for other
    /// files doesn't (ADR 0007, amended 2026-11-15).
    #[test]
    fn a_settings_server_in_a_code_runners_place_waits_too() {
        let table: toml::Table = toml::from_str(
            "[rust-analyzer]\ncommand = 'cargo'\nextensions = ['rs']\nargs = ['x']\n\
             [mine]\ncommand = 'cargo'\nextensions = ['go']\n\
             [notes]\ncommand = 'cargo'\nextensions = ['notes']\n",
        )
        .unwrap();
        let builtin = crate::ext::builtin();
        let runners: Vec<(String, Vec<String>)> = builtin
            .iter()
            .flat_map(|e| &e.programs)
            .filter(|p| p.runs_project_code)
            .map(|p| {
                let files = crate::ext::files_of(p, &builtin);
                (p.name.clone(), files.into_iter().map(|f| f.0).collect())
            })
            .collect();
        let settings = |trusted: bool| {
            let (mut s, problems) = from_settings(Some(&table), None);
            assert!(problems.is_empty(), "{problems:?}");
            s.wait_like(&runners, trusted);
            s
        };
        let waiting = |s: LspSettings| {
            let mut w: Vec<String> = s
                .servers
                .into_iter()
                .filter(|s| s.waits)
                .map(|s| s.name)
                .collect();
            w.sort();
            w
        };
        assert_eq!(waiting(settings(false)), ["mine", "rust-analyzer"]);
        assert!(waiting(settings(true)).is_empty());
        // Not started while it waits, and the status bar names it.
        let root = temp_folder("trust-settings");
        let (e, rs) = open(&root, "main.rs", "fn main() {}\n");
        let starts: Arc<Mutex<usize>> = Arc::default();
        let n = starts.clone();
        let mut lsp = Lsp::new(None);
        lsp.connect = Box::new(move |_, _| {
            *n.lock().unwrap() += 1;
            let (_, client_w) = std::io::pipe().unwrap();
            let (client_r, _) = std::io::pipe().unwrap();
            Ok(Connection::over(client_r, client_w, None))
        });
        lsp.set_settings(settings(false));
        lsp.set_folder(Some(root));
        let mut out = Vec::new();
        for _ in 0..3 {
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
        }
        assert_eq!(*starts.lock().unwrap(), 0, "{out:?}");
        assert_eq!(
            lsp.waiting(&rs).map(|s| s.name.as_str()),
            Some("rust-analyzer")
        );
        lsp.shutdown();
    }

    #[test]
    fn big_files_and_lone_crs_get_no_server() {
        let root = temp_folder("limits");
        let big = "x\n".repeat(1_001);
        let (mut e, _) = open(&root, "Big.luau", &big);
        let cr = root.join("Cr.luau");
        std::fs::write(&cr, "a\rb\n").unwrap();
        e.open(&cr).unwrap();
        let (mut lsp, seen, starts) = fake_lsp(&root, false, 2);
        let mut out = Vec::new();
        lsp.sync(&e, &mut out);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(matches!(&out[0], LspEvent::Status(t, false) if t.contains("over 1000 lines")));
        assert!(matches!(&out[1], LspEvent::Status(t, false) if t.contains("(CR)")));
        assert_eq!(
            *starts.lock().unwrap(),
            0,
            "no server for files it can't take"
        );
        // Reported once, not every frame.
        let mut again = Vec::new();
        lsp.sync(&e, &mut again);
        assert!(again.is_empty());
        assert!(seen.lock().unwrap().methods.is_empty());
        // Exactly at the limit is not over it: the final line break starts no line.
        assert_eq!(
            line_count(&ropey::Rope::from_str(&"x\n".repeat(1_000))),
            1_000
        );
        assert_eq!(line_count(&ropey::Rope::from_str("x\ny")), 2);
        assert_eq!(line_count(&ropey::Rope::from_str("")), 1);
    }

    #[test]
    fn settings_build_servers() {
        let t: toml::Table = "max_lines = 5000\n\
             [luau]\ncommand = 'C:/x/luau-lsp.exe'\nsettings = { platform = { type = 'standard' } }\n\
             [rust]\nname = 'Rust'\ncommand = 'rust-analyzer'\nextensions = ['.rs']\n\
             [broken]\ncommand = 'x'\n"
            .parse()
            .unwrap();
        let (s, problems) = from_settings(Some(&t), None);
        assert_eq!(s.max_lines, 5000);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(s.servers[0].command, "C:/x/luau-lsp.exe");
        assert_eq!(
            s.servers[0].args,
            ["lsp"],
            "no definitions without the files"
        );
        assert_eq!(
            s.servers[0].settings,
            json!({"platform": {"type": "standard"}})
        );
        assert_eq!(s.servers[0].section.as_deref(), Some("luau-lsp"));
        let rust = &s.servers[1];
        assert_eq!(
            (rust.label.as_str(), rust.extensions.as_slice()),
            ("Rust", &["rs".to_string()][..])
        );
        // With downloaded definitions, luau-lsp gets them on its command line.
        let state = temp_folder("defs");
        std::fs::create_dir_all(definitions_dir(&state)).unwrap();
        std::fs::write(definitions_dir(&state).join(DEFINITIONS), "").unwrap();
        let (s, _) = from_settings(None, Some(&state));
        assert!(s.servers[0].args[1].starts_with("--definitions:@roblox="));
        assert_eq!(s.servers[0].args.len(), 2, "no docs file: no --docs");
    }

    /// Against the real luau-lsp on the S2 fixture (research 0008): a cross-file type error
    /// through the sourcemap, then an incremental edit that fixes it. Needs the server:
    /// Downloads the Roblox definitions (network, curl), then `game:` completes `GetService`
    /// (roadmap M6's CI gate). `ATOMACODE_LUAU_STATE` names a state folder that already has
    /// them, to skip the download.
    #[test]
    #[ignore]
    fn real_luau_lsp_completes_game_with_the_roblox_definitions() {
        let exe = std::env::var("ATOMACODE_LUAU_LSP").expect("ATOMACODE_LUAU_LSP");
        let root = temp_folder("real-game");
        let state = match std::env::var_os("ATOMACODE_LUAU_STATE") {
            Some(s) => PathBuf::from(s),
            None => {
                let s = root.join("state");
                download_definitions(&s).unwrap();
                s
            }
        };
        let main = root.join("Main.server.luau");
        std::fs::write(&main, "local x = game:").unwrap();
        let mut e = Editors::new();
        e.open(&main).unwrap();
        let mut lsp = Lsp::new(None);
        let (mut s, _) = from_settings(None, Some(&state));
        s.servers[0].command = exe;
        lsp.set_settings(s);
        lsp.set_folder(Some(root.clone()));
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(60);
        let mut asked = None;
        let labels = loop {
            assert!(Instant::now() < until, "no completion: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            if asked.is_none() && lsp.capabilities(&main).is_some() {
                let params = json!({"textDocument": {"uri": path_to_uri(&main)},
                    "position": {"line": 0, "character": 15},
                    "context": {"triggerKind": 2, "triggerCharacter": ":"}});
                asked = lsp.request(&e.bufs[0], "textDocument/completion", params);
            }
            if let Some(a) = asked.as_ref().and_then(|id| lsp.answer(id)) {
                break a.unwrap().to_string();
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(labels.contains("\"GetService\""), "{labels:.400}");
        lsp.shutdown();
    }

    /// The known server for Python (ADR 0020 decision 4), run for real through the entry of
    /// the built-in list: what a hover says about a method, a parameter, a module's function,
    /// a keyword and a string; completion; a diagnostic. Set `ATOMACODE_TEST_PYRIGHT` to
    /// `pyright-langserver` (on Windows, npm's `pyright-langserver.cmd`).
    #[test]
    #[ignore = "needs pyright: set ATOMACODE_TEST_PYRIGHT to pyright-langserver"]
    fn real_pyright_hovers_completes_and_reports() {
        let exe = std::env::var("ATOMACODE_TEST_PYRIGHT").expect("ATOMACODE_TEST_PYRIGHT");
        let root = temp_folder("real-pyright");
        let main = root.join("bot.py");
        let text = "\"\"\"Entry point.\"\"\"\nimport json\n\n\nclass Bot:\n    \"\"\"A small bot.\"\"\"\n\n    async def setup_hook(self, name: str) -> None:\n        \"\"\"Loads the cogs before the bot connects.\"\"\"\n        await self.load_extension(\"cogs.tracker\")\n        print(json.dumps({\"name\": name}))\n\n    async def load_extension(self, name: str) -> None:\n        \"\"\"Loads one extension by its dotted name.\"\"\"\n        undefined_name\n";
        std::fs::write(&main, text).unwrap();
        let mut e = Editors::new();
        e.open(&main).unwrap();
        // The spec as the app makes it from the built-in list, with the program's own path.
        let builtin = crate::ext::builtin();
        let mut programs = builtin
            .iter()
            .flat_map(|e| e.programs.iter().map(move |p| (e, p)));
        let (ext, p) = programs
            .find(|(_, p)| p.name == "pyright")
            .expect("in the list");
        let files = crate::ext::files_of(p, &builtin);
        let (mut s, _) = from_settings(None, None);
        // In a trusted folder.
        let spec = ServerSpec::of_extension(ext, p, files, true);
        s.servers.push(ServerSpec {
            command: exe,
            ..spec
        });
        let mut lsp = Lsp::new(None);
        lsp.set_settings(s);
        lsp.set_folder(Some(root.clone()));
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(90);
        // The name that is not defined is reported.
        while !lsp
            .diagnostics_for(&main)
            .any(|d| d.message.contains("undefined_name"))
        {
            assert!(Instant::now() < until, "no diagnostic: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            std::thread::sleep(Duration::from_millis(10));
        }
        let ask = |lsp: &mut Lsp, method, params: Value, out: &mut Vec<LspEvent>| {
            let id = lsp
                .request(&e.bufs[0], method, params)
                .expect("a ready server");
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                lsp.poll(out);
                if let Some(a) = lsp.answer(&id) {
                    return a.expect("an answer");
                }
                assert!(Instant::now() < until, "no answer to {method}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // The position `skip` chars into the first `find` in the text.
        let at = |find: &str, skip: usize| {
            let chars = text[..text.find(find).unwrap()].chars().count() + skip;
            let (line, character) = e.bufs[0].text.position_utf16(chars);
            json!({"textDocument": {"uri": path_to_uri(&main)},
                "position": {"line": line, "character": character}})
        };
        let mut hover = |what: &str, find: &str, skip: usize| -> String {
            let v = ask(&mut lsp, "textDocument/hover", at(find, skip), &mut out);
            let text = v["contents"]["value"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            println!(
                "--- hover on {what}:\n{}",
                if v.is_null() { "(nothing)" } else { &text }
            );
            text
        };
        let method = hover("the method setup_hook", "setup_hook", 2);
        assert!(method.contains("setup_hook"), "{method}");
        assert!(
            method.contains("Loads the cogs before the bot connects"),
            "{method}"
        );
        let param = hover("the parameter self", "self, name", 1);
        assert!(param.contains("self"), "{param}");
        let call = hover("the call load_extension", "load_extension(\"cogs", 3);
        assert!(
            call.contains("Loads one extension by its dotted name"),
            "{call}"
        );
        let dumps = hover("json.dumps", "dumps", 2);
        assert!(dumps.contains("dumps"), "{dumps}");
        // What it says, or doesn't, about a keyword and a string: printed, not required.
        hover("the keyword await", "await self", 2);
        hover("the keyword async", "async def setup_hook", 2);
        hover("the string \"cogs.tracker\"", "cogs.tracker", 3);
        // Completion after `json.`.
        let mut params = at("json.dumps", 5);
        params["context"] = json!({"triggerKind": 2, "triggerCharacter": "."});
        let items = ask(&mut lsp, "textDocument/completion", params, &mut out);
        let labels: Vec<&str> = items["items"]
            .as_array()
            .or(items.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(
            labels.contains(&"dumps") && labels.contains(&"loads"),
            "{labels:?}"
        );
        lsp.shutdown();
    }

    /// The known server for JavaScript and TypeScript, run for real through the entry of the
    /// built-in list on a two-file project: hover, completion, a diagnostic, go to definition
    /// across the files, and a rename that reaches both. Set `ATOMACODE_TEST_TSLS` to
    /// `typescript-language-server` (on Windows, npm's `typescript-language-server.cmd`),
    /// installed beside `typescript@6`.
    #[test]
    #[ignore = "needs typescript-language-server: set ATOMACODE_TEST_TSLS to it"]
    fn real_typescript_language_server_hovers_completes_reports_and_renames() {
        let exe = std::env::var("ATOMACODE_TEST_TSLS").expect("ATOMACODE_TEST_TSLS");
        let root = temp_folder("real-tsls");
        std::fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions": {"strict": true, "target": "es2020", "module": "commonjs"}, "include": ["*.ts"]}"#,
        )
        .unwrap();
        let lib = root.join("greet.ts");
        let lib_text = "/** Says hello to someone. */\nexport function greet(name: string): string {\n    return \"Hello, \" + name;\n}\n";
        std::fs::write(&lib, lib_text).unwrap();
        let main = root.join("main.ts");
        let text = "import { greet } from \"./greet\";\n\nconst message = greet(\"Ada\");\nconst count: number = \"three\";\nconsole.log(message.toUpperCase(), count);\nmessage.\n";
        std::fs::write(&main, text).unwrap();
        let mut e = Editors::new();
        e.open(&main).unwrap();
        e.open(&lib).unwrap();
        let (mut s, _) = from_settings(None, None);
        s.servers.push(typescript_spec(&exe));
        let mut lsp = Lsp::new(None);
        lsp.set_settings(s);
        lsp.set_folder(Some(root.clone()));
        let mut out = Vec::new();
        let until = Instant::now() + Duration::from_secs(90);
        // The string given to a number is reported.
        while !lsp
            .diagnostics_for(&main)
            .any(|d| d.message.contains("not assignable to type 'number'"))
        {
            assert!(Instant::now() < until, "no diagnostic: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            std::thread::sleep(Duration::from_millis(10));
        }
        // The TypeScript it uses, from its log.
        for ev in &out {
            if let LspEvent::Log { text, .. } = ev
                && text.contains("Typescript version")
            {
                println!("--- {text}");
            }
        }
        // Each request is made for the buffer the position is in: 0 is main.ts, 1 greet.ts.
        let ask = |lsp: &mut Lsp, buf: usize, method, params: Value, out: &mut Vec<LspEvent>| {
            let id = lsp
                .request(&e.bufs[buf], method, params)
                .expect("a ready server");
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                lsp.poll(out);
                if let Some(a) = lsp.answer(&id) {
                    return a.expect("an answer");
                }
                assert!(Instant::now() < until, "no answer to {method}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let at_in = |buf: usize, file: &Path, text: &str, find: &str, skip: usize| {
            let chars = text[..text.find(find).unwrap()].chars().count() + skip;
            let (line, character) = e.bufs[buf].text.position_utf16(chars);
            json!({"textDocument": {"uri": path_to_uri(file)},
                "position": {"line": line, "character": character}})
        };
        let at = |find: &str, skip: usize| at_in(0, &main, text, find, skip);
        // Hover on the call: the signature and its doc comment, from the other file.
        let params = at("greet(\"Ada", 2);
        let hover = ask(&mut lsp, 0, "textDocument/hover", params, &mut out);
        let hover = hover["contents"].to_string();
        println!("--- hover on greet:\n{hover}");
        assert!(hover.contains("greet(name: string): string"), "{hover}");
        assert!(hover.contains("Says hello to someone"), "{hover}");
        // Completion after `message.`: a string's methods.
        let mut params = at("message.\n", 8);
        params["context"] = json!({"triggerKind": 2, "triggerCharacter": "."});
        let items = ask(&mut lsp, 0, "textDocument/completion", params, &mut out);
        let labels: Vec<&str> = items["items"]
            .as_array()
            .or(items.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(
            labels.contains(&"toUpperCase") && labels.contains(&"slice"),
            "{labels:?}"
        );
        // Go to definition: in greet.ts.
        let params = at("greet(\"Ada", 2);
        let def = ask(&mut lsp, 0, "textDocument/definition", params, &mut out);
        println!("--- definition: {def}");
        // Its URIs (`file:///c%3A/...`) come back to the file's own path.
        let target = def[0]["targetUri"].as_str().or(def[0]["uri"].as_str());
        assert_eq!(target.and_then(uri_to_path), Some(norm(&lib)), "{def}");
        // Rename `greet` where it is defined: both files change. (At the call, TypeScript
        // renames only the import there, to `greet as welcome`, as measured.)
        let mut params = at_in(1, &lib, lib_text, "greet(name", 2);
        params["newName"] = json!("welcome");
        let edit = ask(&mut lsp, 1, "textDocument/rename", params, &mut out).to_string();
        println!("--- rename: {edit}");
        assert!(
            edit.contains("greet.ts") && edit.contains("main.ts"),
            "{edit}"
        );
        assert!(edit.contains("welcome") && !edit.contains(" as "), "{edit}");
        lsp.shutdown();
    }

    /// typescript-language-server beside TypeScript 7, which has no tsserver.js: it refuses
    /// `initialize`, and the status bar gives the fix. Set `ATOMACODE_TEST_TSLS7` to a
    /// `typescript-language-server` installed beside `typescript@7`.
    #[test]
    #[ignore = "needs typescript-language-server beside TypeScript 7: set ATOMACODE_TEST_TSLS7"]
    fn real_typescript_7_is_refused_with_the_fix() {
        let exe = std::env::var("ATOMACODE_TEST_TSLS7").expect("ATOMACODE_TEST_TSLS7");
        let root = temp_folder("real-tsls7");
        let (e, _) = open(&root, "app.js", "let x = 1;\n");
        let mut lsp = Lsp::new(None);
        lsp.set_settings(LspSettings {
            servers: vec![typescript_spec(&exe)],
            max_lines: 1_000,
            off: Vec::new(),
        });
        lsp.set_folder(Some(root.clone()));
        let until = Instant::now() + Duration::from_secs(60);
        let mut out = Vec::new();
        while !lsp
            .chips()
            .first()
            .is_some_and(|c| c.state == ServerState::Stopped)
        {
            assert!(Instant::now() < until, "it didn't stop: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            std::thread::sleep(Duration::from_millis(10));
        }
        let status = out.iter().find_map(|ev| match ev {
            LspEvent::Status(t, true) => Some(t.clone()),
            _ => None,
        });
        println!("--- status: {status:?}");
        assert!(
            status.is_some_and(|s| s.starts_with("Run npm install -g typescript@6")),
            "{out:?}"
        );
        assert!(lsp.servers[0].conn.is_none(), "it is stopped");
    }

    /// `ATOMACODE_LUAU_LSP=path\to\luau-lsp.exe cargo test -p atomacode real_luau -- --ignored`
    #[test]
    #[ignore]
    fn real_luau_lsp_reports_and_clears_a_cross_file_error() {
        let exe = std::env::var("ATOMACODE_LUAU_LSP").expect("ATOMACODE_LUAU_LSP");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/luau-project");
        let root = temp_folder("real");
        for f in [
            "default.project.json",
            "rustudio.toml",
            "sourcemap.json",
            "src/server/Main.server.luau",
            "src/shared/Util.luau",
            "src/client/Hello.client.luau",
        ] {
            let to = root.join(f);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(fixture.join(f), &to).unwrap();
        }
        let main = root.join("src").join("server").join("Main.server.luau");
        let mut e = Editors::new();
        e.open(&main).unwrap();
        let mut lsp = Lsp::new(None);
        let (mut s, _) = from_settings(None, None);
        s.servers[0].command = exe;
        lsp.set_settings(s);
        lsp.set_folder(Some(root.clone()));
        let wrong = |l: &Lsp| {
            l.diagnostics_for(&main)
                .any(|d| d.message.contains("Expected this to be 'number'"))
        };
        let until = Instant::now() + Duration::from_secs(30);
        let mut out = Vec::new();
        while !wrong(&lsp) {
            assert!(Instant::now() < until, "no type error: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            std::thread::sleep(Duration::from_millis(10));
        }
        // Completion after `Util.` and the definition of `add`, as S2 found (research 0008
        // §2.5, §2.8).
        let text = e.bufs[0].text.text();
        let dot = text.find("Util.add(1, 2)").unwrap() + "Util.".len();
        let at = text[..dot].chars().count();
        let (line, character) = e.bufs[0].text.position_utf16(at);
        let pos = json!({"textDocument": {"uri": path_to_uri(&main)}, "position": {"line": line, "character": character}});
        let ask = |lsp: &mut Lsp, e: &Editors, method, params: Value, out: &mut Vec<LspEvent>| {
            let id = lsp
                .request(&e.bufs[0], method, params)
                .expect("a ready server");
            let until = Instant::now() + Duration::from_secs(30);
            loop {
                lsp.poll(out);
                if let Some(a) = lsp.answer(&id) {
                    return a.expect("an answer");
                }
                assert!(Instant::now() < until, "no answer to {method}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let mut params = pos.clone();
        params["context"] = json!({"triggerKind": 1});
        let items = ask(&mut lsp, &e, "textDocument/completion", params, &mut out);
        let labels: Vec<&str> = items["items"]
            .as_array()
            .or(items.as_array())
            .into_iter()
            .flatten()
            .filter_map(|i| i["label"].as_str())
            .collect();
        assert!(
            labels.contains(&"add") && labels.contains(&"greeting"),
            "{labels:?}"
        );
        // Signature help inside `Util.add(1, 2)`, after the `(`.
        let paren = text.find("Util.add(1, 2)").unwrap() + "Util.add(".len();
        let (line, character) = e.bufs[0].text.position_utf16(text[..paren].chars().count());
        let help = ask(
            &mut lsp,
            &e,
            "textDocument/signatureHelp",
            json!({"textDocument": {"uri": path_to_uri(&main)}, "position": {"line": line, "character": character}}),
            &mut out,
        );
        assert!(
            help["signatures"].as_array().is_some_and(|s| !s.is_empty()),
            "{help}"
        );
        let def = ask(
            &mut lsp,
            &e,
            "textDocument/definition",
            pos.clone(),
            &mut out,
        );
        let first = def
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .unwrap_or(def);
        let uri = first["uri"]
            .as_str()
            .or(first["targetUri"].as_str())
            .unwrap_or_default();
        assert!(uri.ends_with("Util.luau"), "{first}");
        // M6c: the file's symbols, the folder's, renaming a local, and an Extract action that
        // has its edit only once resolved.
        let file = json!({"textDocument": {"uri": path_to_uri(&main)}});
        let folds = ask(
            &mut lsp,
            &e,
            "textDocument/foldingRange",
            file.clone(),
            &mut out,
        );
        assert!(
            serde_json::from_value::<Vec<lsp_types::FoldingRange>>(folds.clone())
                .is_ok_and(|f| !f.is_empty()),
            "{folds}"
        );
        let syms = ask(
            &mut lsp,
            &e,
            "textDocument/documentSymbol",
            file.clone(),
            &mut out,
        );
        assert!(syms.to_string().contains("\"name\":\"Util\""), "{syms}");
        let ws = ask(
            &mut lsp,
            &e,
            "workspace/symbol",
            json!({"query": "add"}),
            &mut out,
        );
        assert!(
            ws.to_string().contains("Util.add") && ws.to_string().contains("Util.luau"),
            "{ws}"
        );
        let mut rn = file.clone();
        rn["position"] = json!({"line": 1, "character": 7});
        rn["newName"] = json!("plus");
        let renamed = ask(&mut lsp, &e, "textDocument/rename", rn, &mut out);
        let edits: lsp_types::WorkspaceEdit = serde_json::from_value(renamed).unwrap();
        let n: usize = edits
            .changes
            .unwrap_or_default()
            .values()
            .map(Vec::len)
            .sum();
        assert_eq!(n, 3, "the local and its two uses");
        let mut ca = file;
        ca["range"] =
            json!({"start": {"line": 4, "character": 10}, "end": {"line": 4, "character": 24}});
        ca["context"] = json!({"diagnostics": [], "triggerKind": 1});
        let actions = ask(&mut lsp, &e, "textDocument/codeAction", ca, &mut out);
        let extract = actions
            .as_array()
            .and_then(|a| a.iter().find(|a| a["title"] == "Extract to local variable"))
            .cloned()
            .unwrap_or_else(|| panic!("{actions}"));
        assert!(extract.get("edit").is_none(), "{extract}");
        let resolved = ask(&mut lsp, &e, "codeAction/resolve", extract, &mut out);
        assert!(
            resolved["edit"].to_string().contains("newText"),
            "{resolved}"
        );
        // `Util2.add(1, "two")` becomes `Util2.add(1, 2)`.
        let doc = &mut e.bufs[0].text;
        let text = doc.text();
        let at = text.find("\"two\"").unwrap();
        let (a, b) = (text[..at].chars().count(), text[..at + 5].chars().count());
        let len = doc.rope().len_chars();
        doc.edit(
            ChangeSet::replace(len, [(a..b, "2")]).unwrap(),
            EditKind::Other,
            0.0,
        );
        let until = Instant::now() + Duration::from_secs(30);
        while wrong(&lsp) {
            assert!(Instant::now() < until, "the error stayed: {out:?}");
            lsp.poll(&mut out);
            lsp.sync(&e, &mut out);
            std::thread::sleep(Duration::from_millis(10));
        }
        lsp.shutdown();
    }

    #[test]
    fn luau_gets_rustudios_sourcemap_path() {
        let root = temp_folder("sourcemap");
        std::fs::write(
            root.join("rustudio.toml"),
            "[sourcemap]\nenabled = true\npath = \"out/map.json\"\n",
        )
        .unwrap();
        let (s, _) = from_settings(None, None);
        let server = Server::new(s.servers[0].clone(), root);
        assert_eq!(
            server.configuration(Some("luau-lsp")),
            json!({"sourcemap": {"sourcemapFile": "out/map.json"}})
        );
        assert_eq!(server.configuration(Some("other")), Value::Null);
    }

    /// The download is offered only when it would help: a state folder without either file
    /// (the docs alone count, after a download that failed on them), and no definitions set
    /// by hand.
    #[test]
    fn definitions_are_missing_only_when_a_download_would_help() {
        let state = temp_folder("defs-missing");
        let missing = |t: &str, state: Option<&Path>| {
            let t: toml::Table = t.parse().unwrap();
            from_settings(Some(&t), state).0.servers[0].definitions_missing
        };
        assert!(missing("", Some(&state)));
        assert!(
            !missing("", None),
            "no state folder: nowhere to download to"
        );
        assert!(!missing(
            "[luau]\ndefinitions = 'C:/mine.d.luau'\n",
            Some(&state)
        ));
        assert!(!missing(
            "[luau]\nargs = ['lsp', '--definitions:@roblox=C:/mine.d.luau']\n",
            Some(&state)
        ));
        std::fs::create_dir_all(definitions_dir(&state)).unwrap();
        std::fs::write(definitions_dir(&state).join(DEFINITIONS), "").unwrap();
        assert!(
            missing("", Some(&state)),
            "the docs failed after the definitions: hover has no documentation"
        );
        assert!(!missing("[luau]\ndocs = 'C:/mine.json'\n", Some(&state)));
        assert!(!missing(
            "[luau]\nargs = ['lsp', '--docs=C:/mine.json']\n",
            Some(&state)
        ));
        std::fs::write(definitions_dir(&state).join(DOCS), "").unwrap();
        assert!(!missing("", Some(&state)));
        std::fs::remove_file(definitions_dir(&state).join(DEFINITIONS)).unwrap();
        assert!(
            missing("", Some(&state)),
            "the docs without the definitions"
        );
        assert!(missing("[luau]\ndocs = 'C:/mine.json'\n", Some(&state)));
    }

    /// Output › Luau's row about the missing definitions is written once per folder, when
    /// the server starts for the first file; not when they are there.
    #[test]
    fn missing_definitions_are_said_once_per_folder() {
        let said = |ev: &[LspEvent]| {
            ev.iter()
                .filter(|e| {
                    matches!(e, LspEvent::Log { level: Level::Info, text, .. } if text == NO_DEFINITIONS)
                })
                .count()
        };
        let root = temp_folder("defs-said");
        let (e, _) = open(&root, "init.luau", "local x = 1\n");
        let (mut lsp, _, starts) = fake_lsp(&root, false, 2);
        let ev = pump(&mut lsp, &e, |l| l.any_running());
        assert_eq!(said(&ev), 0, "the definitions are there");
        lsp.settings.servers[0].definitions_missing = true;
        lsp.restart("fake");
        let ev = pump(&mut lsp, &e, |_| *starts.lock().unwrap() >= 2);
        assert_eq!(said(&ev), 1);
        assert!(lsp.definitions_missing(&root.join("init.luau")));
        assert!(!lsp.definitions_missing(&root.join("x.json")));
        lsp.restart("fake");
        let ev = pump(&mut lsp, &e, |_| *starts.lock().unwrap() >= 3);
        assert_eq!(said(&ev), 0, "once per folder");
        lsp.set_folder(Some(root.clone()));
        let ev = pump(&mut lsp, &e, |_| *starts.lock().unwrap() >= 4);
        assert_eq!(said(&ev), 1, "again for the next folder");
        lsp.shutdown();
    }

    /// luau-lsp's missing sourcemap in a folder of plain Luau files is an Info row only; in a
    /// Rojo (or rustudio) folder it stays an error, with a row naming the fix.
    #[test]
    fn a_missing_sourcemap_matters_only_in_a_roblox_project() {
        let msg = json!({"jsonrpc": "2.0", "method": "window/showMessage", "params": {
            "type": 1,
            "message": "Failed to load sourcemap.json for workspace 'x'. You can use the Studio Plugin for DataModel info instead"
        }});
        let (s, _) = from_settings(None, None);
        let root = temp_folder("plain-luau");
        let mut server = Server::new(s.servers[0].clone(), root.clone());
        let mut out = Vec::new();
        server.handle(msg.clone(), &mut out);
        assert!(
            !out.iter().any(|e| matches!(e, LspEvent::Status(..))),
            "{out:?}"
        );
        assert!(matches!(
            &out[..],
            [LspEvent::Log { level: Level::Info, text, .. }] if text.starts_with("Failed to load sourcemap")
        ));

        std::fs::write(root.join("default.project.json"), "{}").unwrap();
        let mut server = Server::new(s.servers[0].clone(), root);
        let mut out = Vec::new();
        server.handle(msg.clone(), &mut out);
        server.handle(msg, &mut out);
        assert!(matches!(&out[0], LspEvent::Status(_, true)));
        let fixes = out
            .iter()
            .filter(|e| matches!(e, LspEvent::Log { level: Level::Warn, text, .. } if text == NO_SOURCEMAP))
            .count();
        assert_eq!(fixes, 1, "the fix once: {out:?}");

        // A sourcemap.json at the root, from Rojo with its project file in a subfolder or
        // from another tool: luau-lsp's parse error stays an error, with no "No sourcemap" row.
        let parse = json!({"jsonrpc": "2.0", "method": "window/showMessage", "params": {
            "type": 1, "message": "Failed to parse sourcemap.json: unexpected end of input"
        }});
        let root = temp_folder("other-sourcemap");
        std::fs::write(root.join("sourcemap.json"), "{").unwrap();
        let mut server = Server::new(s.servers[0].clone(), root);
        let mut out = Vec::new();
        server.handle(parse, &mut out);
        assert!(
            matches!(
                &out[..],
                [
                    LspEvent::Status(_, true),
                    LspEvent::Log {
                        level: Level::Error,
                        ..
                    }
                ]
            ),
            "{out:?}"
        );
    }
}
