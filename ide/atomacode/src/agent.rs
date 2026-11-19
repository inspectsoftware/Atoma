//! The agents AtomaCode can drive (ADR 0011): the Claude, Codex and Gemini presets, custom
//! ACP commands from settings, whether each one is installed, and the command that starts it.
//! AtomaCode bundles no agent and never handles credentials.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

use crate::proc;

/// One agent: a preset or a custom command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentSpec {
    /// Stable id: `claude`, `codex`, `gemini`, or the settings key of a custom agent.
    pub id: String,
    /// The only name the UI shows for it (ADR 0011 decision 1).
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// The mode a new thread is put in on Windows (ADR 0011 decision 7). `None` keeps the
    /// agent's own default.
    pub ask_mode: Option<String>,
    /// The command that installs it, shown when it is missing. `None` for custom agents.
    pub install: Option<String>,
    /// The command that logs in, shown when the agent says it is not logged in and lists no
    /// terminal login method of its own.
    pub login: Option<String>,
}

/// Variables a host agent session sets, removed from every agent's environment so a host
/// session never reaches an agent (ADR 0011 decision 6; measured 2026-11-13).
pub const HOST_SESSION_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_PID",
    "CLAUDE_AGENT_SDK_VERSION",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
];

/// The presets, in menu order (ADR 0011 decision 1).
pub fn presets() -> Vec<AgentSpec> {
    let preset =
        |id: &str, name: &str, program: &str, args: &[&str], ask: Option<&str>| AgentSpec {
            id: id.into(),
            name: name.into(),
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
            ask_mode: ask.map(Into::into),
            install: None,
            login: None,
        };
    let mut claude = preset("claude", "Claude", "claude-agent-acp", &[], Some("default"));
    claude.install = Some("npm install -g @agentclientprotocol/claude-agent-acp".into());
    claude.login = Some("claude".into());
    // Codex and Gemini's ask modes are unknown until a logged-in run (research 0007 §6).
    let mut codex = preset("codex", "Codex", "codex-acp", &[], None);
    codex.install = Some("npm install -g @agentclientprotocol/codex-acp".into());
    codex.login = Some("codex login".into());
    let mut gemini = preset("gemini", "Gemini", "gemini", &["--acp"], None);
    gemini.install = Some("npm install -g @google/gemini-cli".into());
    gemini.login = Some("gemini".into());
    vec![claude, codex, gemini]
}

/// One `[agents.<id>]` table.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: Option<String>,
    command: Option<String>,
    args: Option<Vec<String>>,
    env: Option<BTreeMap<String, String>>,
    ask_mode: Option<String>,
}

/// The effective `[agents]` settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Agents {
    pub list: Vec<AgentSpec>,
    /// `agents.wire_log`: log every ACP line (ADR 0010 decision 10).
    pub wire_log: bool,
    /// `agents.keep_awake`: the computer doesn't sleep while a turn runs (ADR 0026).
    pub keep_awake: bool,
    /// `agents.notifications`: a Windows notification when a thread needs you (ADR 0026).
    pub notifications: bool,
}

/// The presets with the `[agents]` table applied: `[agents.claude]` and the other preset ids
/// override a preset's command, args and env; any other id adds a custom agent. Problems are
/// returned as messages; a bad entry is skipped on its own.
pub fn from_settings(table: Option<&toml::Table>) -> (Agents, Vec<String>) {
    let mut agents = Agents {
        list: presets(),
        wire_log: false,
        keep_awake: true,
        notifications: true,
    };
    let mut problems = Vec::new();
    let Some(table) = table else {
        return (agents, problems);
    };
    for (key, value) in table {
        if key == "notifications" {
            match value.as_bool() {
                Some(b) => agents.notifications = b,
                None => problems.push("[agents] notifications must be true or false".to_owned()),
            }
            continue;
        }
        if key == "keep_awake" {
            match value.as_bool() {
                Some(b) => agents.keep_awake = b,
                None => problems.push("[agents] keep_awake must be true or false".to_owned()),
            }
            continue;
        }
        if key == "wire_log" {
            match value.as_bool() {
                Some(b) => agents.wire_log = b,
                None => problems.push("[agents] wire_log must be true or false".to_owned()),
            }
            continue;
        }
        let entry: Entry = match value.clone().try_into() {
            Ok(e) => e,
            Err(e) => {
                problems.push(format!("[agents.{key}] {}", e.message().trim()));
                continue;
            }
        };
        let env: Vec<(String, String)> = entry.env.unwrap_or_default().into_iter().collect();
        if let Some(spec) = agents.list.iter_mut().find(|a| a.id == *key) {
            if let Some(c) = entry.command {
                spec.program = c;
            }
            if let Some(a) = entry.args {
                spec.args = a;
            }
            if let Some(n) = entry.name {
                spec.name = n;
            }
            if entry.ask_mode.is_some() {
                spec.ask_mode = entry.ask_mode;
            }
            spec.env = env;
            continue;
        }
        let Some(program) = entry.command else {
            problems.push(format!("[agents.{key}] needs command = \"...\""));
            continue;
        };
        agents.list.push(AgentSpec {
            id: key.clone(),
            name: entry.name.unwrap_or_else(|| key.clone()),
            program,
            args: entry.args.unwrap_or_default(),
            env,
            ask_mode: entry.ask_mode,
            install: None,
            login: None,
        });
    }
    (agents, problems)
}

/// Why an agent can't be started (design §4.26 states).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotReady {
    /// Its program is not on `PATH`.
    NotInstalled,
    /// The Claude preset runs on the user's own `claude` CLI, which is not on `PATH`.
    NoClaudeCli,
    /// Its npm shim needs `node`, which is not on `PATH`.
    NoNode,
    /// Anything else, as a readable message (for example a batch file that is not an npm shim).
    Other(String),
}

/// What an npm `.cmd` shim at `found` runs (the program, or the script node runs), else
/// `found`. The Claude adapter starts `CLAUDE_CODE_EXECUTABLE` without a shell, and Node on
/// Windows refuses to start a `.cmd` that way (`spawn EINVAL`).
fn past_shim(found: PathBuf) -> PathBuf {
    let is_shim = found
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if !is_shim {
        return found;
    }
    let shim = std::fs::read_to_string(&found)
        .ok()
        .zip(found.parent())
        .and_then(|(text, dir)| proc::parse_npm_shim(&text, dir));
    shim.map_or(found, |s| s.script)
}

/// The command that starts `spec`, without a working folder or pipes (the ACP connection adds
/// those). Claude gets `CLAUDE_CODE_EXECUTABLE` set to the user's own `claude` (ADR 0011
/// decision 3); every agent loses the host-session variables (decision 6).
pub fn command(spec: &AgentSpec) -> Result<Command, NotReady> {
    if proc::find(&spec.program).is_none() {
        return Err(NotReady::NotInstalled);
    }
    let claude_cli: Option<PathBuf> = if spec.id == "claude" {
        Some(past_shim(
            proc::find("claude").ok_or(NotReady::NoClaudeCli)?,
        ))
    } else {
        None
    };
    let mut cmd = proc::command(&spec.program).map_err(|e| {
        if e == proc::NODE_MISSING {
            NotReady::NoNode
        } else {
            NotReady::Other(e)
        }
    })?;
    cmd.args(&spec.args);
    for var in HOST_SESSION_VARS {
        cmd.env_remove(var);
    }
    if let Some(cli) = claude_cli {
        cmd.env("CLAUDE_CODE_EXECUTABLE", cli);
    }
    cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_claude_shim_is_looked_through() {
        let dir = std::env::temp_dir().join(format!("atomacode-shim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("claude.exe");
        assert_eq!(past_shim(exe.clone()), exe);
        // npm's shim for a package whose bin is a program, as @anthropic-ai/claude-code's is.
        let cmd = dir.join("claude.cmd");
        std::fs::write(
            &cmd,
            "@ECHO off\r\nSETLOCAL\r\nCALL :find_dp0\r\n\"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
        )
        .unwrap();
        let want = dir
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("bin")
            .join("claude.exe");
        assert_eq!(past_shim(cmd.clone()), want);
        // Not a shim it can read: left as found.
        std::fs::write(&cmd, "echo hi\r\n").unwrap();
        assert_eq!(past_shim(cmd.clone()), cmd);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn table(text: &str) -> toml::Table {
        text.parse().unwrap()
    }

    #[test]
    fn presets_are_named_and_ordered() {
        let p = presets();
        let names: Vec<_> = p.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Claude", "Codex", "Gemini"]);
        assert_eq!(p[0].ask_mode.as_deref(), Some("default"));
        assert_eq!(p[2].args, ["--acp"]);
        assert!(p.iter().all(|a| a.install.is_some() && a.login.is_some()));
    }

    #[test]
    fn settings_override_presets_and_add_custom_agents() {
        let t = table(
            "wire_log = true\n\
             [claude]\ncommand = 'C:/tools/claude-agent-acp.exe'\n\
             [mine]\nname = 'My agent'\ncommand = 'my-agent'\nargs = ['--acp']\n\
             env = { A = '1' }\nask_mode = 'ask'\n",
        );
        let (a, problems) = from_settings(Some(&t));
        assert!(problems.is_empty(), "{problems:?}");
        assert!(a.wire_log);
        assert_eq!(a.list[0].program, "C:/tools/claude-agent-acp.exe");
        assert_eq!(a.list[0].name, "Claude");
        let mine = a.list.iter().find(|s| s.id == "mine").unwrap();
        assert_eq!(mine.name, "My agent");
        assert_eq!(mine.args, ["--acp"]);
        assert_eq!(mine.env, [("A".to_owned(), "1".to_owned())]);
        assert_eq!(mine.ask_mode.as_deref(), Some("ask"));
        assert_eq!(mine.install, None);
    }

    #[test]
    fn bad_entries_are_reported_and_skipped() {
        let t = table(
            "wire_log = 'yes'\n[nocmd]\nname = 'x'\n[typo]\ncommand = 'a'\ncomand = 'b'\n\
             [ok]\ncommand = 'ok'\n",
        );
        let (a, problems) = from_settings(Some(&t));
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(
            problems
                .iter()
                .any(|p| p.contains("nocmd") && p.contains("command"))
        );
        assert!(problems.iter().any(|p| p.contains("typo")));
        assert!(a.list.iter().any(|s| s.id == "ok"));
        assert!(!a.list.iter().any(|s| s.id == "nocmd" || s.id == "typo"));
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let mut spec = presets().remove(1);
        spec.program = "atomacode-no-such-agent-xyz".into();
        assert_eq!(command(&spec).unwrap_err(), NotReady::NotInstalled);
    }

    #[test]
    fn commands_drop_host_session_variables() {
        // Any program that exists: the test binary itself.
        let exe = std::env::current_exe().unwrap();
        let spec = AgentSpec {
            id: "x".into(),
            name: "X".into(),
            program: exe.to_string_lossy().into_owned(),
            args: vec!["--acp".into()],
            env: vec![("MY_VAR".into(), "1".into())],
            ask_mode: None,
            install: None,
            login: None,
        };
        let cmd = command(&spec).unwrap();
        let envs: Vec<_> = cmd.get_envs().collect();
        for var in HOST_SESSION_VARS {
            assert!(
                envs.iter().any(|(k, v)| k == var && v.is_none()),
                "{var} not removed"
            );
        }
        assert!(
            envs.iter()
                .any(|(k, v)| *k == "MY_VAR" && *v == Some("1".as_ref()))
        );
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--acp"]);
    }
}
