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
# AtomaCode settings. User settings apply everywhere; a folder's .atomacode/settings.toml
# overrides them for that folder. Sections that run programs ([lsp], [format], [agents],
# [terminal])
# apply from a folder's file only after \"Trust this folder\". See docs/decisions/0007.

[editor]
# auto_save = \"off\"          # \"off\", \"after_delay\" or \"focus_change\"
# auto_save_delay_ms = 1000
# hot_exit = true            # keep unsaved edits on quit and restore them next time

# [format]
# on_save = false            # StyLua before each Ctrl+S on .lua and .luau files
# stylua = \"stylua\"          # the StyLua program: a name on PATH or a path
";

/// Written when the user opens the keymap file and it does not exist yet.
pub const KEYMAP_TEMPLATE: &str = "\
# AtomaCode keymap. Each [[bind]] adds a shortcut; command = \"-id\" removes a default one.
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

/// The user file's theme, before the app exists. A broken file reads as `System`; the app
/// reports its problems once it starts.
pub fn user_theme() -> ThemeSetting {
    let user = config_dir().map(|c| c.join(SETTINGS_FILE));
    load(user.as_deref(), None, false).0.theme
}

/// The effective settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub auto_save: AutoSave,
    pub auto_save_delay: Duration,
    pub hot_exit: bool,
    pub theme: ThemeSetting,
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
