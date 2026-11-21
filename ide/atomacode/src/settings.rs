//! Settings (roadmap M3, ADR 0007): TOML files layered defaults < user < workspace, the
//! workspace trust gate for sections that run programs, and the config and state folders.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const SETTINGS_FILE: &str = "settings.toml";
pub const KEYMAP_FILE: &str = "keymap.toml";
const TRUST_FILE: &str = "trusted-folders.toml";

/// Written when the user opens a settings file that does not exist yet.
pub const SETTINGS_TEMPLATE: &str = "\
# Atoma Code settings. User settings apply everywhere; a folder's .atomacode/settings.toml
# overrides them for that folder. Sections that run programs ([lsp], [format], [agents],
# [terminal])
# apply from a folder's file only after \"Trust this folder\". See docs/decisions/0007.

# The Settings window (Ctrl+,) writes this file too, one key at a time.

[editor]
# auto_save = \"off\"          # \"off\", \"after_delay\" or \"focus_change\"
# auto_save_delay_ms = 1000
# hot_exit = true            # keep unsaved edits on quit and restore them next time
# theme = \"system\"           # \"system\" (follows the OS), \"light\" or \"dark\"
# font_size = 14             # the code's size, 8 to 40
# indent = \"tab\"             # for a file with no indentation yet: \"tab\", \"spaces_2\" or \"spaces_4\"
# line_numbers = true
# highlight_line = true      # the band on the caret's line
# auto_close = true          # an opening bracket or quote adds its closer
# wrap = false               # long lines wrap at the window's width
# minimap = false            # the whole file, small, at the right of the code
# word_completion = true     # with no language server completing a file, its words are offered
# trim_trailing_whitespace = false   # Save removes spaces at the ends of lines
# final_newline = false      # Save ends the file with a line break
# font = \"\"                  # the code's font: a font installed on this system, or a file

# [window]
# zoom = 1.0                 # the size of everything, 0.5 to 3.0
# font = \"\"                  # the window's font: a font installed on this system, or a file

# [files]                    # comma-separated globs, written as in .gitignore
# exclude = \"**/.git\"                                # left out of the Files tree, Go to file and Search
# watcher_exclude = \"**/node_modules/**, **/target/**\" # changes there aren't followed

# [format]
# on_save = false            # Ctrl+S formats first: StyLua, the file's formatter, or its language server
# stylua = \"stylua\"          # the StyLua program: a name on PATH or a path

# [discord]                  # your Discord profile shows what you work on (Settings, Discord)
# presence = false           # the card itself; the keys below choose what is on it
# folder = true              # \"In <folder>\"
# file = true                # \"Working on <file>\"
# position = true            # the line and column after the file's name
# language = true            # the language's logo as a badge on Atoma Code's
# repository = true          # the View Repository button
# elapsed = true             # the time since Atoma Code started
";

/// Written when the user opens the keymap file and it does not exist yet.
pub const KEYMAP_TEMPLATE: &str = "\
# Atoma Code keymap. Each [[bind]] adds a shortcut; command = \"-id\" removes a default one.
# Keys: ctrl, shift, alt plus a key name, or a two-step chord such as \"ctrl+k ctrl+c\".
# when (optional): editor, tree, output or find. Command ids are listed in the palette's
# commands (docs/decisions/0007).

# [[bind]]
# key = \"ctrl+shift+k\"
# command = \"close_tab\"
# when = \"editor\"
";

/// The per-user config folder: settings, keymap and the trust list.
/// `ATOMACODE_CONFIG_DIR` overrides it.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = env_dir("ATOMACODE_CONFIG_DIR") {
        return Some(d);
    }
    if cfg!(windows) {
        env_dir("APPDATA").map(|a| a.join("AtomaCode"))
    } else if cfg!(target_os = "macos") {
        env_dir("HOME").map(|h| h.join("Library/Application Support/AtomaCode"))
    } else {
        xdg("XDG_CONFIG_HOME", ".config").map(|d| d.join("atomacode"))
    }
}

/// The per-user state folder: sessions and hot-exit backups.
/// `ATOMACODE_STATE_DIR` overrides it.
pub fn state_dir() -> Option<PathBuf> {
    if let Some(d) = env_dir("ATOMACODE_STATE_DIR") {
        return Some(d);
    }
    if cfg!(windows) {
        env_dir("LOCALAPPDATA").map(|a| a.join("AtomaCode"))
    } else if cfg!(target_os = "macos") {
        env_dir("HOME").map(|h| h.join("Library/Application Support/AtomaCode"))
    } else {
        xdg("XDG_STATE_HOME", ".local/state").map(|d| d.join("atomacode"))
    }
}

fn env_dir(var: &str) -> Option<PathBuf> {
    let v = PathBuf::from(std::env::var_os(var)?);
    v.is_absolute().then_some(v)
}

fn xdg(var: &str, fallback: &str) -> Option<PathBuf> {
    env_dir(var).or_else(|| env_dir("HOME").map(|h| h.join(fallback)))
}

/// A folder's workspace settings file.
pub fn workspace_file(root: &Path) -> PathBuf {
    root.join(".atomacode").join(SETTINGS_FILE)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoSave {
    #[default]
    Off,
    AfterDelay,
    FocusChange,
}

/// `[editor] theme`: the print, read once at startup (ADR 0015).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    /// The OS's light or dark mode; Paper when the OS doesn't say.
    #[default]
    System,
    Light,
    Dark,
}

/// `[editor] indent`: the indentation of a file that has none yet. An indented file keeps
/// its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum IndentSetting {
    #[default]
    #[serde(rename = "tab")]
    Tab,
    #[serde(rename = "spaces_2")]
    Spaces2,
    #[serde(rename = "spaces_4")]
    Spaces4,
}

impl IndentSetting {
    /// As a number of spaces; 0 is a tab.
    pub fn spaces(self) -> u8 {
        match self {
            IndentSetting::Tab => 0,
            IndentSetting::Spaces2 => 2,
            IndentSetting::Spaces4 => 4,
        }
    }
}

/// `[files] exclude` by default: the repository's own folder.
pub const FILES_EXCLUDE: &str = "**/.git";
/// `[files] watcher_exclude` by default: what package managers and builds write by the
/// thousand and nobody edits by hand. A tab open on a file in them doesn't reload by itself.
pub const WATCHER_EXCLUDE: &str = "**/node_modules/**, **/target/**";

/// What `[window] zoom` may be.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.5..=3.0;

/// The user file's theme, before the app exists. A broken file reads as `System`; the app
/// reports its problems once it starts.
pub fn user_theme() -> ThemeSetting {
    let user = config_dir().map(|c| c.join(SETTINGS_FILE));
    load(user.as_deref(), None, false).0.theme
}

/// `[discord]`: the Rich Presence card, and what is on it (ADR 0024).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Discord {
    pub presence: bool,
    pub folder: bool,
    pub file: bool,
    pub position: bool,
    pub language: bool,
    pub repository: bool,
    pub elapsed: bool,
}

impl Default for Discord {
    /// No card; with one, everything on it.
    fn default() -> Self {
        Discord {
            presence: false,
            folder: true,
            file: true,
            position: true,
            language: true,
            repository: true,
            elapsed: true,
        }
    }
}

/// The effective settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub auto_save: AutoSave,
    pub auto_save_delay: Duration,
    pub hot_exit: bool,
    pub theme: ThemeSetting,
    /// The code's size (`[editor] font_size`) and the whole window's (`[window] zoom`).
    pub font_size: f32,
    pub zoom: f32,
    pub indent: IndentSetting,
    pub line_numbers: bool,
    pub highlight_line: bool,
    pub auto_close: bool,
    pub wrap: bool,
    pub minimap: bool,
    /// Word completion where no language server completes (§4.28).
    pub word_completion: bool,
    /// What Save (not auto-save) tidies first.
    pub trim_trailing_whitespace: bool,
    pub final_newline: bool,
    /// The code's font and the window's (`fonts.rs`): a family or a file; empty is
    /// AtomaCode's own.
    pub code_font: String,
    pub ui_font: String,
    /// `[files] exclude`: comma-separated globs in `.gitignore` syntax that the Files tree, Go
    /// to file and Search leave out. `watcher_exclude`: globs whose changes on disk are not
    /// followed (ADR 0007, amended 2026-11-16).
    pub files_exclude: String,
    pub watcher_exclude: String,
    pub discord: Discord,
    /// Sections that run programs, reserved for the LSP client (M6), agents (M5) and the
    /// terminal (M8). From a workspace file only once the folder is trusted.
    pub lsp: Option<toml::Table>,
    /// `[format]`: StyLua (ADR 0012 decision 10).
    pub format: Option<toml::Table>,
    pub agents: Option<toml::Table>,
    pub terminal: Option<toml::Table>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_save: AutoSave::Off,
            auto_save_delay: Duration::from_millis(1000),
            hot_exit: true,
            theme: ThemeSetting::System,
            font_size: crate::theme::CODE_SIZE_DEFAULT,
            zoom: 1.0,
            indent: IndentSetting::Tab,
            line_numbers: true,
            highlight_line: true,
            auto_close: true,
            wrap: false,
            minimap: false,
            word_completion: true,
            trim_trailing_whitespace: false,
            final_newline: false,
            code_font: String::new(),
            ui_font: String::new(),
            files_exclude: FILES_EXCLUDE.to_owned(),
            watcher_exclude: WATCHER_EXCLUDE.to_owned(),
            discord: Discord::default(),
            lsp: None,
            format: None,
            agents: None,
            terminal: None,
        }
    }
}

/// A problem in a settings or keymap file, shown in Output with a link to its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub file: PathBuf,
    /// 1-based.
    pub line: usize,
    pub message: String,
    /// Errors make the file (or entry) ignored; warnings only inform.
    pub error: bool,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Layer {
    #[serde(default)]
    editor: EditorLayer,
    #[serde(default)]
    window: WindowLayer,
    #[serde(default)]
    files: FilesLayer,
    discord: Option<DiscordLayer>,
    lsp: Option<toml::Table>,
    format: Option<toml::Table>,
    agents: Option<toml::Table>,
    terminal: Option<toml::Table>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct EditorLayer {
    auto_save: Option<AutoSave>,
    auto_save_delay_ms: Option<u64>,
    hot_exit: Option<bool>,
    theme: Option<ThemeSetting>,
    font_size: Option<f32>,
    indent: Option<IndentSetting>,
    line_numbers: Option<bool>,
    highlight_line: Option<bool>,
    auto_close: Option<bool>,
    wrap: Option<bool>,
    minimap: Option<bool>,
    word_completion: Option<bool>,
    trim_trailing_whitespace: Option<bool>,
    final_newline: Option<bool>,
    font: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct WindowLayer {
    zoom: Option<f32>,
    font: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct FilesLayer {
    exclude: Option<String>,
    watcher_exclude: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DiscordLayer {
    presence: Option<bool>,
    folder: Option<bool>,
    file: Option<bool>,
    position: Option<bool>,
    language: Option<bool>,
    repository: Option<bool>,
    elapsed: Option<bool>,
}

/// The 1-based line holding byte `offset` of `text`.
pub fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()[..offset.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// A TOML parse or schema error as a [`Problem`] at its line.
pub fn toml_problem(text: &str, file: &Path, e: &toml::de::Error) -> Problem {
    Problem {
        file: file.to_path_buf(),
        line: e.span().map_or(1, |s| line_of(text, s.start)),
        message: e.message().trim().to_owned(),
        error: true,
    }
}

/// Reads a file that may be missing: `Ok(None)` when it is.
pub fn read_optional(path: &Path) -> Result<Option<String>, Problem> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Problem {
            file: path.to_path_buf(),
            line: 1,
            message: format!("can't read it: {e}"),
            error: true,
        }),
    }
}

/// The effective settings from the user and workspace files (either may be missing or
/// absent). A file with an error is ignored as a whole and reported.
pub fn load(
    user: Option<&Path>,
    workspace: Option<&Path>,
    trusted: bool,
) -> (Settings, Vec<Problem>) {
    let mut s = Settings::default();
    let mut problems = Vec::new();
    for (path, is_workspace) in [(user, false), (workspace, true)] {
        let Some(path) = path else { continue };
        let text = match read_optional(path) {
            Ok(Some(t)) => t,
            Ok(None) => continue,
            Err(p) => {
                problems.push(p);
                continue;
            }
        };
        let layer: Layer = match toml::from_str(&text) {
            Ok(l) => l,
            Err(e) => {
                problems.push(toml_problem(&text, path, &e));
                continue;
            }
        };
        let e = layer.editor;
        if let Some(v) = e.auto_save {
            s.auto_save = v;
        }
        if let Some(ms) = e.auto_save_delay_ms {
            s.auto_save_delay = Duration::from_millis(ms.max(100));
        }
        if let Some(v) = e.hot_exit {
            s.hot_exit = v;
        }
        if let Some(v) = e.theme {
            s.theme = v;
        }
        if let Some(v) = e.font_size {
            let range = crate::theme::CODE_SIZE_RANGE;
            s.font_size = v.clamp(*range.start(), *range.end());
        }
        if let Some(v) = layer.window.zoom {
            s.zoom = v.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end());
        }
        s.indent = e.indent.unwrap_or(s.indent);
        s.line_numbers = e.line_numbers.unwrap_or(s.line_numbers);
        s.highlight_line = e.highlight_line.unwrap_or(s.highlight_line);
        s.auto_close = e.auto_close.unwrap_or(s.auto_close);
        s.wrap = e.wrap.unwrap_or(s.wrap);
        s.minimap = e.minimap.unwrap_or(s.minimap);
        s.word_completion = e.word_completion.unwrap_or(s.word_completion);
        s.trim_trailing_whitespace = e
            .trim_trailing_whitespace
            .unwrap_or(s.trim_trailing_whitespace);
        s.final_newline = e.final_newline.unwrap_or(s.final_newline);
        // Globs, not programs: a folder's own apply untrusted. A bad one keeps the value before.
        for (key, value, slot) in [
            ("exclude", layer.files.exclude, &mut s.files_exclude),
            (
                "watcher_exclude",
                layer.files.watcher_exclude,
                &mut s.watcher_exclude,
            ),
        ] {
            let Some(v) = value else { continue };
            match crate::index::overrides(Path::new(""), "", &v) {
                Ok(_) => *slot = v,
                Err(e) => problems.push(Problem {
                    file: path.to_path_buf(),
                    line: line_of(&text, text.find("[files]").unwrap_or(0)),
                    message: format!("[files] {key}: {e}"),
                    error: true,
                }),
            }
        }
        // A font may be a file's path, and opening a path can reach another computer: a
        // folder's own fonts wait for trust (owner, 2026-11-15).
        for (table, font, slot) in [
            ("editor", e.font, &mut s.code_font),
            ("window", layer.window.font, &mut s.ui_font),
        ] {
            let Some(v) = font else { continue };
            if is_workspace && !trusted {
                let at = text.find(&format!("[{table}]")).unwrap_or(0);
                problems.push(Problem {
                    file: path.to_path_buf(),
                    line: line_of(&text, at),
                    message: format!(
                        "[{table}] font is ignored until you trust this folder (command \
                         palette: Trust this folder)"
                    ),
                    error: false,
                });
                continue;
            }
            *slot = v;
        }
        // The card tells other people which folder and file are open: a folder's own
        // [discord] waits for trust, so a clone can't switch the card on (ADR 0024).
        if let Some(d) = layer.discord {
            if is_workspace && !trusted {
                problems.push(Problem {
                    file: path.to_path_buf(),
                    line: line_of(&text, text.find("[discord]").unwrap_or(0)),
                    message: "[discord] is ignored until you trust this folder (command \
                              palette: Trust this folder)"
                        .to_owned(),
                    error: false,
                });
            } else {
                let to = &mut s.discord;
                for (value, slot) in [
                    (d.presence, &mut to.presence),
                    (d.folder, &mut to.folder),
                    (d.file, &mut to.file),
                    (d.position, &mut to.position),
                    (d.language, &mut to.language),
                    (d.repository, &mut to.repository),
                    (d.elapsed, &mut to.elapsed),
                ] {
                    *slot = value.unwrap_or(*slot);
                }
            }
        }
        for (name, table) in [
            ("lsp", layer.lsp),
            ("format", layer.format),
            ("agents", layer.agents),
            ("terminal", layer.terminal),
        ] {
            let Some(table) = table else { continue };
            if is_workspace && !trusted {
                let at = text.find(&format!("[{name}")).unwrap_or(0);
                problems.push(Problem {
                    file: path.to_path_buf(),
                    line: line_of(&text, at),
                    message: format!(
                        "[{name}] runs programs, so it is ignored until you trust this folder \
                         (command palette: Trust this folder)"
                    ),
                    error: false,
                });
                continue;
            }
            match name {
                "lsp" => s.lsp = Some(table),
                "format" => s.format = Some(table),
                "agents" => s.agents = Some(table),
                _ => s.terminal = Some(table),
            }
        }
    }
    (s, problems)
}

/// Whether [`load`] ignores a folder's own file at `key` (dotted, as `editor.font`) until
/// the folder is trusted: the fonts, the sections that run programs, and `[discord]`.
pub fn needs_trust(key: &str) -> bool {
    let table = key.split('.').next().unwrap_or(key);
    matches!(key, "editor.font" | "window.font")
        || ["lsp", "format", "agents", "terminal", "discord"].contains(&table)
}

/// A settings file as it is written, for the Settings window to show (ADR 0023): its
/// table, empty when the file is missing, and what is wrong with it when it can't be read.
pub fn read_table(path: &Path) -> (toml::Table, Option<Problem>) {
    let text = match read_optional(path) {
        Ok(t) => t.unwrap_or_default(),
        Err(p) => return (toml::Table::new(), Some(p)),
    };
    match toml::from_str(&text) {
        Ok(t) => (t, None),
        Err(e) => (toml::Table::new(), Some(toml_problem(&text, path, &e))),
    }
}

/// A value the Settings window writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
}

/// `text`, a settings file, with `key` set to `value`, or taken out for `None` (back to its
/// default). `key` is a dotted path such as `editor.font_size` or `lsp.pyright.enabled`: its
/// tables are made when missing. Comments and every other key stay as they are.
pub fn with_key(text: &str, key: &str, value: Option<&Value>) -> Result<String, String> {
    use toml_edit::{Item, TableLike};
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| {
        format!("the file has a mistake: {}", e.message().trim())
    })?;
    let path: Vec<&str> = key.split('.').collect();
    let Some((last, tables)) = path.split_last() else {
        return Ok(text.to_owned());
    };
    /// Takes `path` out of `table`. A table below the top that it leaves empty goes too: an
    /// empty `[lsp.name]` would read as a server with no command.
    fn remove(table: &mut dyn TableLike, path: &[&str], top: bool) {
        match path {
            [] => {}
            [key] => {
                table.remove(key);
            }
            [first, rest @ ..] => {
                let Some(child) = table.get_mut(first).and_then(Item::as_table_like_mut) else {
                    return;
                };
                remove(child, rest, false);
                if child.is_empty() && !top {
                    table.remove(first);
                }
            }
        }
    }
    let Some(value) = value else {
        remove(doc.as_table_mut(), &path, true);
        return Ok(doc.to_string());
    };
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    for (i, name) in tables.iter().enumerate() {
        let item = table.entry(name).or_insert_with(|| {
            let mut made = toml_edit::Table::new();
            // `[lsp.pyright]` alone, with no empty `[lsp]` above it.
            made.set_implicit(i + 1 < tables.len());
            Item::Table(made)
        });
        table = item
            .as_table_like_mut()
            .ok_or_else(|| format!("{name} is a value in the file, not a table"))?;
    }
    let mut new = match value {
        Value::Bool(b) => toml_edit::Value::from(*b),
        Value::Int(n) => toml_edit::Value::from(*n),
        Value::Float(f) => toml_edit::Value::from(*f),
        Value::Text(s) => toml_edit::Value::from(s.as_str()),
    };
    match table.get_mut(last).and_then(Item::as_value_mut) {
        // The key's own comment stays on its line.
        Some(old) => {
            *new.decor_mut() = old.decor().clone();
            *old = new;
        }
        None => {
            table.insert(last, Item::Value(new));
        }
    }
    Ok(doc.to_string())
}

/// Writes one key of the settings file `file` ([`with_key`]). A missing file starts from
/// the template, so its notes on each key are there.
pub fn write_key(file: &Path, key: &str, value: Option<&Value>) -> Result<(), String> {
    let name = file.display();
    let text = read_optional(file)
        .map_err(|p| format!("{name}: {}", p.message))?
        .unwrap_or_else(|| SETTINGS_TEMPLATE.to_owned());
    let text = with_key(&text, key, value).map_err(|e| format!("{name}: {e}"))?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    }
    crate::files::write_atomic(file, text.as_bytes())
        .map_err(|e| format!("Couldn't write {name}: {e}"))
}

#[derive(Serialize, Deserialize, Default)]
struct TrustFile {
    #[serde(default)]
    trusted: Vec<String>,
    /// Folders the user was asked about and did not trust: the question that comes with
    /// opening a folder is asked once per folder.
    #[serde(default)]
    asked: Vec<String>,
}

/// How a folder is compared in the trust list: canonical, `/`-separated, case-folded on
/// Windows.
fn trust_key(root: &Path) -> String {
    let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let s = canonical.to_string_lossy().replace('\\', "/");
    let s = s
        .strip_prefix("//?/")
        .unwrap_or(&s)
        .trim_end_matches('/')
        .to_owned();
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn trust_list(config: &Path) -> TrustFile {
    std::fs::read_to_string(config.join(TRUST_FILE))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

/// Whether the user trusted `root` (Trust this folder).
pub fn is_trusted(config: &Path, root: &Path) -> bool {
    trust_list(config).trusted.contains(&trust_key(root))
}

/// Adds `root` to the trust list.
pub fn trust(config: &Path, root: &Path) -> std::io::Result<()> {
    let mut list = trust_list(config);
    let key = trust_key(root);
    if !list.trusted.contains(&key) {
        list.trusted.push(key);
    }
    write_trust_list(config, &list)
}

fn write_trust_list(config: &Path, list: &TrustFile) -> std::io::Result<()> {
    std::fs::create_dir_all(config)?;
    let text = toml::to_string(list).map_err(std::io::Error::other)?;
    crate::files::write_atomic(&config.join(TRUST_FILE), text.as_bytes())
}

/// The trusted folders, as the list keeps them, for the Settings window.
pub fn trusted_folders(config: &Path) -> Vec<String> {
    trust_list(config).trusted
}

/// Takes a folder, as [`trusted_folders`] gives it, out of the trust list. It stays among
/// the folders already asked about, so opening it doesn't ask again.
pub fn untrust(config: &Path, folder: &str) -> std::io::Result<()> {
    let mut list = trust_list(config);
    list.trusted.retain(|t| t != folder);
    if !list.asked.iter().any(|a| a == folder) {
        list.asked.push(folder.to_owned());
    }
    write_trust_list(config, &list)
}

/// Whether the user already answered the trust question for `root`, either way.
pub fn trust_was_asked(config: &Path, root: &Path) -> bool {
    let (list, key) = (trust_list(config), trust_key(root));
    list.trusted.contains(&key) || list.asked.contains(&key)
}

/// Records that the user was asked about `root` and did not trust it.
pub fn set_trust_asked(config: &Path, root: &Path) -> std::io::Result<()> {
    let mut list = trust_list(config);
    let key = trust_key(root);
    if !list.asked.contains(&key) {
        list.asked.push(key);
    }
    write_trust_list(config, &list)
}

/// Creates `path` with `template` if it does not exist yet.
pub fn ensure_file(path: &Path, template: &str) -> std::io::Result<()> {
    if path.exists() {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::files::write_atomic(path, template.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d =
            std::env::temp_dir().join(format!("atomacode-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    #[test]
    fn layers_override_in_order() {
        let d = temp("layers");
        let user = d.0.join("user.toml");
        let ws = d.0.join("ws.toml");
        fs::write(
            &user,
            "[editor]\nauto_save = \"after_delay\"\nauto_save_delay_ms = 500\n",
        )
        .unwrap();
        fs::write(
            &ws,
            "[editor]\nauto_save = \"focus_change\"\nhot_exit = false\n",
        )
        .unwrap();
        let (s, p) = load(Some(&user), Some(&ws), false);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(s.auto_save, AutoSave::FocusChange, "the workspace wins");
        assert_eq!(
            s.auto_save_delay,
            Duration::from_millis(500),
            "the user value stays"
        );
        assert!(!s.hot_exit);
        let (s, _) = load(None, Some(&d.0.join("missing.toml")), false);
        assert_eq!(s, Settings::default(), "missing files are fine");
        assert!(s.hot_exit, "hot exit is on by default");
    }

    /// `[files]` applies from an untrusted folder's file; a bad glob is reported and the
    /// value before it stays (user study item B5).
    #[test]
    fn file_excludes_load_and_a_bad_glob_is_reported() {
        let d = temp("files");
        let (user, ws) = (d.0.join("user.toml"), d.0.join("ws.toml"));
        fs::write(&user, "[files]\nexclude = \"**/.git, dist\"\n").unwrap();
        fs::write(&ws, "# x\n[files]\nwatcher_exclude = \"out/**\"\n").unwrap();
        let (s, p) = load(Some(&user), Some(&ws), false);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(
            (s.files_exclude.as_str(), s.watcher_exclude.as_str()),
            ("**/.git, dist", "out/**")
        );
        fs::write(&ws, "# x\n[files]\nexclude = \"[\"\n").unwrap();
        let (s, p) = load(Some(&user), Some(&ws), false);
        assert_eq!(s.files_exclude, "**/.git, dist", "the user's value stays");
        assert_eq!(s.watcher_exclude, WATCHER_EXCLUDE);
        assert_eq!((p.len(), p[0].line, p[0].error), (1, 2, true), "{p:?}");
        assert!(p[0].message.starts_with("[files] exclude:"), "{p:?}");
    }

    #[test]
    fn errors_point_at_the_line_and_skip_the_file() {
        let d = temp("errors");
        let user = d.0.join("user.toml");
        fs::write(&user, "[editor]\nauto_save = \"after_delay\"\n").unwrap();
        let ws = d.0.join("ws.toml");
        fs::write(&ws, "# comment\n[editor]\nhot_exit = \"yes\"\n").unwrap();
        let (s, p) = load(Some(&user), Some(&ws), false);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].line, p[0].error), (3, true), "{p:?}");
        assert_eq!(
            s.auto_save,
            AutoSave::AfterDelay,
            "the broken workspace file is skipped"
        );
        fs::write(&ws, "[editor]\nauto_sav = \"off\"\n").unwrap();
        let (_, p) = load(None, Some(&ws), false);
        assert_eq!(p[0].line, 2, "unknown keys are reported: {p:?}");
        fs::write(&ws, "[editor\n").unwrap();
        assert_eq!(load(None, Some(&ws), false).1.len(), 1, "syntax errors too");
    }

    #[test]
    fn program_sections_need_trust_in_workspace_files() {
        let d = temp("trust");
        let ws = d.0.join("ws.toml");
        fs::write(
            &ws,
            "[editor]\n\n[lsp]\nluau = { command = \"luau-lsp\" }\n",
        )
        .unwrap();
        let (s, p) = load(None, Some(&ws), false);
        assert!(s.lsp.is_none());
        assert_eq!((p.len(), p[0].line, p[0].error), (1, 3, false), "{p:?}");
        let (s, p) = load(None, Some(&ws), true);
        assert!(s.lsp.is_some() && p.is_empty());
        // User settings are always trusted.
        let (s, _) = load(Some(&ws), None, false);
        assert!(s.lsp.is_some());
    }

    /// A folder's own fonts wait for trust, since a font may be a path to another computer;
    /// the user's always apply (owner, 2026-11-15).
    #[test]
    fn workspace_fonts_need_trust() {
        let d = temp("fonts");
        let user = d.0.join("user.toml");
        fs::write(
            &user,
            "[editor]\nfont = 'Consolas'\n[window]\nfont = 'Segoe UI'\n",
        )
        .unwrap();
        let ws = d.0.join("ws.toml");
        fs::write(
            &ws,
            "[editor]\nfont_size = 16\nfont = '\\\\host\\s\\x.ttf'\n\n[window]\nfont = 'Arial'\n",
        )
        .unwrap();
        let (s, p) = load(Some(&user), Some(&ws), false);
        assert_eq!(
            (s.code_font.as_str(), s.ui_font.as_str()),
            ("Consolas", "Segoe UI")
        );
        assert_eq!(s.font_size, 16.0, "the folder's other settings apply");
        let lines: Vec<(usize, bool)> = p.iter().map(|p| (p.line, p.error)).collect();
        assert_eq!(lines, [(1, false), (5, false)], "{p:?}");
        assert!(
            p[0].message.starts_with("[editor] font is ignored"),
            "{p:?}"
        );
        let (s, p) = load(Some(&user), Some(&ws), true);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(
            (s.code_font.as_str(), s.ui_font.as_str()),
            (r"\\host\s\x.ttf", "Arial")
        );
        // The user's own file is always applied.
        let (s, p) = load(Some(&ws), None, false);
        assert!(p.is_empty() && s.ui_font == "Arial");
        // The Settings window asks the same question of each key.
        for key in [
            "editor.font",
            "window.font",
            "lsp.max_lines",
            "terminal.shell",
            "discord.presence",
        ] {
            assert!(needs_trust(key), "{key}");
        }
        for key in ["editor.font_size", "window.zoom", "editor.fonts"] {
            assert!(!needs_trust(key), "{key}");
        }
    }

    /// A clone can't put its folder and files on the user's Discord profile: a folder's own
    /// `[discord]` waits for trust (ADR 0024).
    #[test]
    fn workspace_discord_needs_trust() {
        let d = temp("discord");
        let user = d.0.join("user.toml");
        fs::write(&user, "[discord]\npresence = true\nposition = false\n").unwrap();
        let (s, p) = load(Some(&user), None, false);
        assert!(p.is_empty(), "{p:?}");
        let on = Discord {
            presence: true,
            position: false,
            ..Discord::default()
        };
        assert_eq!(s.discord, on);
        assert!(!Settings::default().discord.presence);

        let ws = d.0.join("ws.toml");
        fs::write(&ws, "[editor]\n\n[discord]\npresence = true\n").unwrap();
        let (s, p) = load(None, Some(&ws), false);
        assert!(!s.discord.presence);
        assert_eq!((p.len(), p[0].line, p[0].error), (1, 3, false), "{p:?}");
        // Trusted, a folder's file can keep its project off the card.
        fs::write(&ws, "[discord]\npresence = false\n").unwrap();
        let (s, p) = load(Some(&user), Some(&ws), true);
        assert!(p.is_empty() && !s.discord.presence && !s.discord.position);
        // A key that doesn't exist is an error, as everywhere.
        fs::write(&user, "[discord]\nshow = true\n").unwrap();
        let (s, p) = load(Some(&user), None, false);
        assert!(p[0].error && s.discord == Discord::default(), "{p:?}");
    }

    #[test]
    fn trust_list_round_trips() {
        let d = temp("trustlist");
        let config = d.0.join("config");
        let folder = d.0.join("project");
        fs::create_dir_all(&folder).unwrap();
        assert!(!is_trusted(&config, &folder));
        trust(&config, &folder).unwrap();
        trust(&config, &folder).unwrap();
        assert!(is_trusted(&config, &folder));
        assert!(!is_trusted(&config, &d.0));
        let text = fs::read_to_string(config.join(TRUST_FILE)).unwrap();
        assert_eq!(text.matches("project").count(), 1, "no duplicates: {text}");
        // The question at opening is asked once: after "not now", and after trusting.
        let other = d.0.join("other");
        fs::create_dir_all(&other).unwrap();
        assert!(trust_was_asked(&config, &folder) && !trust_was_asked(&config, &other));
        set_trust_asked(&config, &other).unwrap();
        set_trust_asked(&config, &other).unwrap();
        assert!(trust_was_asked(&config, &other) && !is_trusted(&config, &other));
        // Saying "not now" takes no trust away, and trusting later still works.
        assert!(is_trusted(&config, &folder));
        trust(&config, &other).unwrap();
        assert!(is_trusted(&config, &other));
        // A list written before the question existed has no `asked`.
        fs::write(config.join(TRUST_FILE), "trusted = []\n").unwrap();
        assert!(!trust_was_asked(&config, &folder));
    }

    #[test]
    fn the_look_keys_load_and_stay_in_range() {
        let d = temp("look");
        let user = d.0.join("user.toml");
        fs::write(
            &user,
            "[editor]\nfont_size = 99\nindent = \"spaces_2\"\nline_numbers = false\n\
             auto_close = false\ntrim_trailing_whitespace = true\nword_completion = false\n\n\
             [window]\nzoom = 0.1\n",
        )
        .unwrap();
        assert!(Settings::default().word_completion);
        let (s, p) = load(Some(&user), None, false);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!((s.font_size, s.zoom), (40.0, 0.5), "kept in range");
        assert_eq!(s.indent.spaces(), 2);
        assert!(!s.line_numbers && !s.auto_close && s.trim_trailing_whitespace);
        assert!(!s.word_completion);
        assert!(
            s.highlight_line && !s.final_newline,
            "the rest keep defaults"
        );
        // A size written with a fraction, and a folder's own value over the user's.
        let ws = d.0.join("ws.toml");
        fs::write(&ws, "[editor]\nfont_size = 12.5\n").unwrap();
        assert_eq!(load(Some(&user), Some(&ws), false).0.font_size, 12.5);
    }

    #[test]
    fn one_key_is_written_and_the_rest_of_the_file_stays() {
        let set = |text: &str, key: &str, v: Value| with_key(text, key, Some(&v)).unwrap();
        let text =
            "# mine\n[editor]\nhot_exit = false # why\n\n[lsp.luau]\ncommand = \"luau-lsp\"\n";
        // A new key joins its table; a changed one keeps its comment.
        let out = set(text, "editor.font_size", Value::Int(16));
        assert_eq!(
            out,
            "# mine\n[editor]\nhot_exit = false # why\nfont_size = 16\n\n[lsp.luau]\ncommand = \"luau-lsp\"\n"
        );
        let out = set(&out, "editor.hot_exit", Value::Bool(true));
        assert!(out.contains("hot_exit = true # why"), "{out}");
        // A table that isn't there is made: a section, and a server's table alone.
        assert_eq!(
            set("", "window.zoom", Value::Float(1.5)),
            "[window]\nzoom = 1.5\n"
        );
        let server = set("", "lsp.pyright.enabled", Value::Bool(false));
        assert_eq!(server, "[lsp.pyright]\nenabled = false\n");
        // Taking a key out: an emptied server table goes with it, a section stays.
        assert_eq!(with_key(&server, "lsp.pyright.enabled", None).unwrap(), "");
        let out = with_key(&out, "editor.hot_exit", None).unwrap();
        assert!(out.contains("[editor]\nfont_size = 16\n"), "{out}");
        assert_eq!(
            with_key("[editor]\na = 1\n", "editor.a", None).unwrap(),
            "[editor]\n"
        );
        assert_eq!(
            with_key("", "editor.a", None).unwrap(),
            "",
            "nothing to take out"
        );
        // A table written on one line takes the key too.
        let inline = set(
            "[lsp]\nluau = { command = \"x\" }\n",
            "lsp.luau.enabled",
            Value::Bool(false),
        );
        let read: toml::Table = toml::from_str(&inline).unwrap();
        assert_eq!(
            read["lsp"]["luau"]["enabled"].as_bool(),
            Some(false),
            "{inline}"
        );
        assert_eq!(read["lsp"]["luau"]["command"].as_str(), Some("x"));
        // Text is quoted as TOML wants it.
        let shell = set(
            "",
            "terminal.shell",
            Value::Text(r#"C:\a "b"\pwsh.exe"#.into()),
        );
        let read: toml::Table = toml::from_str(&shell).unwrap();
        assert_eq!(
            read["terminal"]["shell"].as_str(),
            Some(r#"C:\a "b"\pwsh.exe"#)
        );
        // A file with a mistake is left alone, and a key in the place of a table is refused.
        assert!(with_key("[editor\n", "editor.a", Some(&Value::Int(1))).is_err());
        assert!(with_key("editor = 1\n", "editor.a", Some(&Value::Int(1))).is_err());
    }

    #[test]
    fn a_key_is_written_to_a_file_and_read_back() {
        let d = temp("write");
        let file = d.0.join("sub").join(SETTINGS_FILE);
        // The first write starts from the template, and what it writes loads.
        write_key(&file, "editor.font_size", Some(&Value::Int(18))).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.starts_with("# Atoma Code settings."), "{text}");
        assert_eq!(load(Some(&file), None, false).0.font_size, 18.0);
        let (table, problem) = read_table(&file);
        assert_eq!(table["editor"]["font_size"].as_integer(), Some(18));
        assert!(problem.is_none());
        // A file that can't be read as TOML reports its line and is not written over.
        fs::write(&file, "[editor]\nfont_size = \n").unwrap();
        let (table, problem) = read_table(&file);
        assert!(table.is_empty());
        assert_eq!(problem.map(|p| p.line), Some(2));
        assert!(write_key(&file, "editor.font_size", None).is_err());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "[editor]\nfont_size = \n"
        );
        // A missing file is an empty table.
        assert!(read_table(&d.0.join("none.toml")).0.is_empty());
    }

    #[test]
    fn a_folder_is_taken_out_of_the_trust_list() {
        let d = temp("untrust");
        let config = d.0.join("config");
        let folder = d.0.join("project");
        fs::create_dir_all(&folder).unwrap();
        trust(&config, &folder).unwrap();
        let listed = trusted_folders(&config);
        assert_eq!(listed.len(), 1);
        untrust(&config, &listed[0]).unwrap();
        assert!(!is_trusted(&config, &folder) && trusted_folders(&config).is_empty());
        assert!(
            trust_was_asked(&config, &folder),
            "opening it doesn't ask again"
        );
    }

    #[test]
    fn templates_parse_and_are_created_once() {
        let d = temp("templates");
        let p = d.0.join("sub").join(SETTINGS_FILE);
        ensure_file(&p, SETTINGS_TEMPLATE).unwrap();
        fs::write(&p, "[editor]\nhot_exit = false\n").unwrap();
        ensure_file(&p, SETTINGS_TEMPLATE).unwrap();
        assert!(
            fs::read_to_string(&p).unwrap().contains("false"),
            "not overwritten"
        );
        let (_, problems) = load(Some(&d.0.join("t.toml")), None, false);
        assert!(problems.is_empty());
        fs::write(d.0.join("t.toml"), SETTINGS_TEMPLATE).unwrap();
        assert!(
            load(Some(&d.0.join("t.toml")), None, false).1.is_empty(),
            "the template is valid"
        );
    }
}
