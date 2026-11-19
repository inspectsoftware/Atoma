//! The ACP client (ADR 0010): one agent process per thread, started through `proc.rs`, with
//! our own line transport and one connection thread running a `futures` executor (no async
//! runtime). Handlers never wait: every request from the agent goes to the UI as an event
//! carrying its responder, and the UI answers on a later frame.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::Responder;
use agent_client_protocol::v1::schema::{
    AuthCapabilities, AuthMethod, CancelNotification, ClientCapabilities, ContentBlock,
    EmbeddedResource, EmbeddedResourceResource, FileSystemCapabilities, Implementation,
    InitializeRequest, LoadSessionRequest, NewSessionRequest, PermissionOption, PromptRequest,
    ReadTextFileRequest, ReadTextFileResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse, SelectedPermissionOutcome, SessionModeState, SessionNotification,
    SessionUpdate, SetSessionModeRequest, StopReason, TextContent, TextResourceContents,
    ToolCallUpdate, WriteTextFileRequest, WriteTextFileResponse,
};
use agent_client_protocol::v1::schema::{
    CreateTerminalRequest, CreateTerminalResponse, KillTerminalRequest, KillTerminalResponse,
    ReleaseTerminalRequest, ReleaseTerminalResponse, TerminalExitStatus, TerminalId,
    TerminalOutputRequest, TerminalOutputResponse, WaitForTerminalExitRequest,
    WaitForTerminalExitResponse,
};
use agent_client_protocol::{self as acp, Agent, Client, ConnectTo, ErrorCode};
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use futures::future::{Either, select};
use futures::{SinkExt, StreamExt};

use crate::proc::{self, Proc};
use crate::thread::{Answer, Thread};

// ---------------------------------------------------------------- transport

/// The opt-in wire log (ADR 0010 decision 10): one JSON line per message in either direction.
#[derive(Clone)]
struct Wire(Arc<Mutex<std::fs::File>>);

impl Wire {
    fn open(path: &Path) -> io::Result<Wire> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        Ok(Wire(Arc::new(Mutex::new(f))))
    }

    fn log(&self, dir: &str, line: &str) {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        // A line that isn't JSON is kept as a string, so the log stays valid JSONL.
        let msg = if serde_json::from_str::<serde_json::Value>(line).is_ok() {
            line.to_owned()
        } else {
            serde_json::Value::from(line).to_string()
        };
        if let Ok(mut f) = self.0.lock() {
            let _ = writeln!(f, r#"{{"t":{ms},"dir":"{dir}","msg":{msg}}}"#);
        }
    }
}

/// ACP's stdio transport, newline-delimited JSON, over any reader and writer: a reader
/// thread and a writer thread around the crate's `Lines`. Dropping the transport closes
/// `write`, so a child agent sees EOF on its stdin.
fn lines_transport(
    read: impl Read + Send + 'static,
    write: impl Write + Send + 'static,
    wire: Option<Wire>,
) -> io::Result<
    acp::Lines<
        impl futures::Sink<String, Error = io::Error> + Send + 'static,
        impl futures::Stream<Item = io::Result<String>> + Send + 'static,
    >,
> {
    let (in_tx, in_rx) = unbounded::<io::Result<String>>();
    let read_wire = wire.clone();
    std::thread::Builder::new()
        .name("acp-read".into())
        .spawn(move || {
            let mut r = BufReader::new(read);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf);
                        let line = line.trim_end_matches(['\n', '\r']);
                        if line.is_empty() {
                            continue;
                        }
                        if let Some(w) = &read_wire {
                            w.log("in", line);
                        }
                        if in_tx.unbounded_send(Ok(line.to_owned())).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = in_tx.unbounded_send(Err(e));
                        break;
                    }
                }
            }
        })?;
    let (out_tx, out_rx) = unbounded::<String>();
    std::thread::Builder::new()
        .name("acp-write".into())
        .spawn(move || {
            let mut write = write;
            for line in futures::executor::block_on_stream(out_rx) {
                if let Some(w) = &wire {
                    w.log("out", &line);
                }
                // ACP frames end with `\n`, never CRLF.
                let sent = write
                    .write_all(line.as_bytes())
                    .and_then(|()| write.write_all(b"\n"))
                    .and_then(|()| write.flush());
                if sent.is_err() {
                    break;
                }
            }
        })?;
    Ok(acp::Lines::new(
        out_tx.sink_map_err(io::Error::other),
        in_rx,
    ))
}

// ---------------------------------------------------------------- connection

/// How a thread's session starts.
#[derive(Clone, Debug)]
pub struct Start {
    /// The thread's folder: the agent's working folder and the session's `cwd`.
    pub folder: PathBuf,
    /// A past session to re-attach with `session/load`. An agent without `loadSession`
    /// can't continue it (`State::CantContinue`).
    pub load: Option<String>,
    /// The mode to switch to right after the session starts: the ask mode for a new thread
    /// on Windows (ADR 0011 decision 7), or the thread's last mode when it is reloaded.
    pub mode: Option<String>,
    /// The thread id to keep per-turn checkpoints under (ADR 0016); `None` for none.
    pub checkpoint: Option<String>,
    /// AtomaCode's MCP server for this session (ADR 0017), passed in `mcpServers`.
    pub mcp: Option<crate::mcp::Link>,
}

/// `mcpServers` for `session/new` and `session/load`: AtomaCode's bridge, when there is one.
fn mcp_servers(link: Option<&crate::mcp::Link>) -> Vec<acp::v1::schema::McpServer> {
    use acp::v1::schema::{EnvVariable, McpServer, McpServerStdio};
    link.map(|l| {
        McpServer::Stdio(
            McpServerStdio::new("atomacode", l.command.clone())
                .args(vec!["--mcp-stdio".to_owned()])
                .env(vec![
                    EnvVariable::new(crate::mcp::PORT_ENV, l.port.to_string()),
                    EnvVariable::new(crate::mcp::TOKEN_ENV, l.token.clone()),
                ]),
        )
    })
    .into_iter()
    .collect()
}

/// What the agent said about itself in `initialize`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info {
    pub name: Option<String>,
    pub version: Option<String>,
    pub load_session: bool,
    pub embedded_context: bool,
    /// The agent takes images in prompts (promptCapabilities.image).
    pub image: bool,
    /// The args of each terminal login method, appended to the agent's own command.
    pub login: Vec<Vec<String>>,
}

enum Cmd {
    Prompt(Vec<ContentBlock>),
    Cancel,
    SetMode(String),
    SetConfig(String, acp::v1::schema::SessionConfigOptionValue),
}

/// What the connection thread tells the UI.
enum Event {
    Ready {
        info: Info,
        session_id: String,
        modes: Option<SessionModeState>,
        config: Vec<acp::v1::schema::SessionConfigOption>,
    },
    /// `session/set_config_option` answered with every option's new value.
    ConfigSet(Result<Vec<acp::v1::schema::SessionConfigOption>, acp::Error>),
    /// `session/new` (or `session/load`) failed with `-32000`.
    NotLoggedIn(Info),
    /// A past session was to be reloaded, but the agent has no `session/load`.
    CantLoad(Info),
    Update(SessionUpdate),
    Permission {
        tool_call: ToolCallUpdate,
        options: Vec<PermissionOption>,
        responder: Responder<RequestPermissionResponse>,
    },
    Read {
        path: PathBuf,
        line: Option<u32>,
        limit: Option<u32>,
        responder: Responder<ReadTextFileResponse>,
    },
    Write {
        path: PathBuf,
        content: String,
        responder: Responder<WriteTextFileResponse>,
    },
    /// ACP `terminal/*` (ADR 0013 decision 6).
    TermCreate(CreateTerminalRequest, Responder<CreateTerminalResponse>),
    TermOutput(String, Responder<TerminalOutputResponse>),
    TermWait(String, Responder<WaitForTerminalExitResponse>),
    TermKill(String, Responder<KillTerminalResponse>),
    TermRelease(String, Responder<ReleaseTerminalResponse>),
    /// The prompt's answer, and the turn's checkpoints when the folder is in a repository.
    TurnEnded(
        Result<StopReason, acp::Error>,
        Option<crate::checkpoint::Turn>,
    ),
    ModeSet(Result<String, acp::Error>),
    /// The connection ended; with the reason when it failed.
    Closed(Option<String>),
    /// The agent process is gone (`None` without a process or status).
    Exited(Option<ExitStatus>),
}

#[derive(Clone)]
struct Events {
    tx: Sender<Event>,
    ctx: Option<egui::Context>,
}

impl Events {
    fn send(&self, e: Event) {
        let _ = self.tx.send(e);
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

/// A running agent: its process and the thread that speaks ACP to it. Dropping it ends the
/// connection; the agent then sees EOF and is stopped after 1 s (ADR 0009).
pub struct Connection {
    cmds: UnboundedSender<Cmd>,
    events: Receiver<Event>,
    stderr: Option<Receiver<String>>,
    proc: Arc<Mutex<Option<Proc>>>,
}

impl Connection {
    /// Starts `cmd` (from `agent::command`) in `start.folder` and connects to it.
    pub fn spawn(
        mut cmd: Command,
        start: Start,
        wire_log: Option<&Path>,
        ctx: Option<egui::Context>,
    ) -> io::Result<Connection> {
        cmd.current_dir(&start.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut proc = Proc::spawn(cmd)?;
        let child = proc.child();
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(io::Error::other("the agent's pipes are missing"));
        };
        // A wire log that can't be opened only loses the log.
        let wire = wire_log.and_then(|p| Wire::open(p).ok());
        let transport = lines_transport(stdout, stdin, wire)?;
        let stderr = proc::lines(stderr, ctx.clone());
        Connection::start(transport, start, Some(proc), Some(stderr), ctx)
    }

    fn start(
        transport: impl ConnectTo<Client> + 'static,
        start: Start,
        proc: Option<Proc>,
        stderr: Option<Receiver<String>>,
        ctx: Option<egui::Context>,
    ) -> io::Result<Connection> {
        let (cmds, cmd_rx) = unbounded();
        let (tx, events) = channel();
        let ev = Events { tx, ctx };
        let proc = Arc::new(Mutex::new(proc));
        let thread_proc = proc.clone();
        std::thread::Builder::new()
            .name("acp".into())
            .spawn(move || {
                let r = futures::executor::block_on(client(transport, start, cmd_rx, ev.clone()));
                ev.send(Event::Closed(r.err().map(|e| e.message)));
                let p = thread_proc.lock().ok().and_then(|mut p| p.take());
                ev.send(Event::Exited(
                    p.and_then(|p| p.stop(Duration::from_secs(1))),
                ));
            })?;
        Ok(Connection {
            cmds,
            events,
            stderr,
            proc,
        })
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.cmds.unbounded_send(cmd);
    }

    /// Kills the agent and everything it started, now.
    pub fn kill(&self) {
        if let Ok(mut p) = self.proc.lock()
            && let Some(p) = p.as_mut()
        {
            let _ = p.kill();
        }
    }
}

/// The client side of one connection: handlers that hand everything to the UI, then the
/// session setup and the command loop.
async fn client(
    transport: impl ConnectTo<Client> + 'static,
    start: Start,
    cmds: UnboundedReceiver<Cmd>,
    ev: Events,
) -> acp::Result<()> {
    let (e1, e2, e3, e4) = (ev.clone(), ev.clone(), ev.clone(), ev.clone());
    Client
        .v1()
        .name("atomacode")
        .on_receive_notification(
            async move |n: SessionNotification, _cx| {
                e1.send(Event::Update(n.update));
                Ok(())
            },
            acp::on_receive_notification!(),
        )
        .on_receive_request(
            async move |r: RequestPermissionRequest,
                        responder: Responder<RequestPermissionResponse>,
                        _cx| {
                e2.send(Event::Permission {
                    tool_call: r.tool_call,
                    options: r.options,
                    responder,
                });
                Ok(())
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            async move |r: ReadTextFileRequest, responder: Responder<ReadTextFileResponse>, _cx| {
                e3.send(Event::Read {
                    path: r.path,
                    line: r.line,
                    limit: r.limit,
                    responder,
                });
                Ok(())
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            async move |r: WriteTextFileRequest,
                        responder: Responder<WriteTextFileResponse>,
                        _cx| {
                e4.send(Event::Write {
                    path: r.path,
                    content: r.content,
                    responder,
                });
                Ok(())
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            {
                let e = ev.clone();
                async move |r: CreateTerminalRequest,
                            responder: Responder<CreateTerminalResponse>,
                            _cx| {
                    e.send(Event::TermCreate(r, responder));
                    Ok(())
                }
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            {
                let e = ev.clone();
                async move |r: TerminalOutputRequest,
                            responder: Responder<TerminalOutputResponse>,
                            _cx| {
                    e.send(Event::TermOutput(r.terminal_id.0.to_string(), responder));
                    Ok(())
                }
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            {
                let e = ev.clone();
                async move |r: WaitForTerminalExitRequest,
                            responder: Responder<WaitForTerminalExitResponse>,
                            _cx| {
                    e.send(Event::TermWait(r.terminal_id.0.to_string(), responder));
                    Ok(())
                }
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            {
                let e = ev.clone();
                async move |r: KillTerminalRequest,
                            responder: Responder<KillTerminalResponse>,
                            _cx| {
                    e.send(Event::TermKill(r.terminal_id.0.to_string(), responder));
                    Ok(())
                }
            },
            acp::on_receive_request!(),
        )
        .on_receive_request(
            {
                let e = ev.clone();
                async move |r: ReleaseTerminalRequest,
                            responder: Responder<ReleaseTerminalResponse>,
                            _cx| {
                    e.send(Event::TermRelease(r.terminal_id.0.to_string(), responder));
                    Ok(())
                }
            },
            acp::on_receive_request!(),
        )
        .connect_with(transport, async move |cx: acp::v1::ConnectionTo<Agent>| {
            session(cx, start, cmds, ev).await
        })
        .await
}

/// The output of a command an agent runs, as it comes; the oldest part goes once it passes
/// the agent's byte limit.
#[derive(Default)]
pub struct TermOut {
    pub text: String,
    pub truncated: bool,
    /// `exited with code {n}`, or `killed`, once it ended.
    pub ended: Option<String>,
    limit: Option<usize>,
}

impl TermOut {
    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        if let Some(limit) = self.limit
            && self.text.len() > limit
        {
            let mut cut = self.text.len() - limit;
            while !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
            self.truncated = true;
        }
    }
}

/// A command an agent runs (ADR 0013 decision 6): through `proc.rs` with pipes, so it stays
/// in AtomaCode's Job Objects.
struct AgentTerm {
    proc: Option<Proc>,
    out: Arc<Mutex<TermOut>>,
    exit: Option<TerminalExitStatus>,
}

/// Starts an agent's command in `cwd`. A command with no args and a space in it is a
/// command line, so it goes to the platform's shell (`sh -c`, or PowerShell or `cmd /C`).
fn start_term(r: &CreateTerminalRequest, cwd: &Path) -> Result<AgentTerm, String> {
    let shell_line = r.args.is_empty() && r.command.contains(' ');
    let mut cmd = if shell_line {
        let (program, flag) = if cfg!(windows) {
            match ["pwsh", "powershell"]
                .into_iter()
                .find(|p| crate::proc::find(p).is_some())
            {
                Some(p) => (p, "-Command"),
                None => ("cmd", "/C"),
            }
        } else {
            ("sh", "-c")
        };
        let mut c = crate::proc::command(program)?;
        if program != "cmd" && program != "sh" {
            c.arg("-NoProfile");
        }
        c.arg(flag).arg(&r.command);
        c
    } else {
        let mut c = crate::proc::command(&r.command)?;
        c.args(&r.args);
        c
    };
    cmd.current_dir(cwd)
        .envs(r.env.iter().map(|e| (&e.name, &e.value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = Proc::spawn(cmd).map_err(|e| format!("Couldn't run {}: {e}", r.command))?;
    let out = Arc::new(Mutex::new(TermOut {
        limit: r.output_byte_limit.map(|l| l as usize),
        ..Default::default()
    }));
    let readers: Vec<Box<dyn std::io::Read + Send>> = [
        p.child()
            .stdout
            .take()
            .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        p.child()
            .stderr
            .take()
            .map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    for mut r in readers {
        let out = out.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = r.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if let Ok(mut o) = out.lock() {
                    o.push(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        });
    }
    Ok(AgentTerm {
        proc: Some(p),
        out,
        exit: None,
    })
}

async fn session(
    cx: acp::v1::ConnectionTo<Agent>,
    start: Start,
    mut cmds: UnboundedReceiver<Cmd>,
    ev: Events,
) -> acp::Result<()> {
    let caps = ClientCapabilities::new()
        .fs(FileSystemCapabilities::new()
            .read_text_file(true)
            .write_text_file(true))
        .terminal(true)
        // Claude lists its login methods only when this is set (research 0007 §3.2).
        .auth(AuthCapabilities::new().terminal(true));
    let init = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1)
                .client_capabilities(caps)
                .client_info(Implementation::new("atomacode", env!("CARGO_PKG_VERSION"))),
        )
        .block_task()
        .await?;
    let info = Info {
        name: init.agent_info.as_ref().map(|i| i.name.clone()),
        version: init.agent_info.as_ref().map(|i| i.version.clone()),
        load_session: init.agent_capabilities.load_session,
        embedded_context: init.agent_capabilities.prompt_capabilities.embedded_context,
        image: init.agent_capabilities.prompt_capabilities.image,
        login: init
            .auth_methods
            .iter()
            .filter_map(|m| match m {
                AuthMethod::Terminal(t) => Some(t.args.clone()),
                _ => None,
            })
            .collect(),
    };
    if start.load.is_some() && !info.load_session {
        ev.send(Event::CantLoad(info));
        return Ok(());
    }
    let servers = mcp_servers(start.mcp.as_ref());
    let opened = match start.load.clone() {
        Some(id) => cx
            .send_request(
                LoadSessionRequest::new(id.clone(), start.folder.clone()).mcp_servers(servers),
            )
            .block_task()
            .await
            .map(|r| (id, r.modes, r.config_options.unwrap_or_default())),
        None => cx
            .send_request(NewSessionRequest::new(start.folder.clone()).mcp_servers(servers))
            .block_task()
            .await
            .map(|r| {
                (
                    r.session_id.0.to_string(),
                    r.modes,
                    r.config_options.unwrap_or_default(),
                )
            }),
    };
    let (sid, mut modes, config) = match opened {
        Ok(o) => o,
        Err(e) if e.code == ErrorCode::AUTH_REQUIRED => {
            ev.send(Event::NotLoggedIn(info));
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if let (Some(want), Some(m)) = (&start.mode, modes.as_mut())
        && *m.current_mode_id.0 != **want
        && m.available_modes.iter().any(|x| *x.id.0 == **want)
        && cx
            .send_request(SetSessionModeRequest::new(sid.clone(), want.clone()))
            .block_task()
            .await
            .is_ok()
    {
        m.current_mode_id = want.clone().into();
    }
    ev.send(Event::Ready {
        info,
        session_id: sid.clone(),
        modes,
        config,
    });
    // Checkpoints run on this thread, before the prompt goes out and after it ends, so the
    // agent is idle and the UI never waits (ADR 0016).
    let checkpoints =
        Arc::new(std::sync::Mutex::new(start.checkpoint.as_deref().and_then(
            |id| crate::checkpoint::Checkpoints::open(&start.folder, id),
        )));
    loop {
        let ended = Box::pin(select(
            Box::pin(cx.incoming_closed()),
            Box::pin(cx.terminated()),
        ));
        let cmd = match select(cmds.next(), ended).await {
            Either::Left((Some(cmd), _)) => cmd,
            _ => break,
        };
        match cmd {
            Cmd::Prompt(blocks) => {
                let (cx2, ev2, sid2) = (cx.clone(), ev.clone(), sid.clone());
                let ck = checkpoints.clone();
                cx.spawn(async move {
                    // A failed snapshot only means this turn has no checkpoint.
                    let before = ck
                        .lock()
                        .ok()
                        .and_then(|mut c| c.as_mut()?.snapshot("before turn").ok());
                    let r = cx2
                        .send_request(PromptRequest::new(sid2, blocks))
                        .block_task()
                        .await;
                    let turn = before.and_then(|b| {
                        ck.lock()
                            .ok()
                            .and_then(|mut c| c.as_mut()?.finish_turn(b).ok())
                    });
                    ev2.send(Event::TurnEnded(r.map(|r| r.stop_reason), turn));
                    Ok(())
                })?;
            }
            Cmd::Cancel => cx.send_notification(CancelNotification::new(sid.clone()))?,
            Cmd::SetMode(id) => {
                let (cx2, ev2, sid2) = (cx.clone(), ev.clone(), sid.clone());
                cx.spawn(async move {
                    let r = cx2
                        .send_request(SetSessionModeRequest::new(sid2, id.clone()))
                        .block_task()
                        .await;
                    ev2.send(Event::ModeSet(r.map(|_| id)));
                    Ok(())
                })?;
            }
            Cmd::SetConfig(id, value) => {
                let (cx2, ev2, sid2) = (cx.clone(), ev.clone(), sid.clone());
                cx.spawn(async move {
                    let r = cx2
                        .send_request(acp::v1::schema::SetSessionConfigOptionRequest::new(
                            sid2, id, value,
                        ))
                        .block_task()
                        .await;
                    ev2.send(Event::ConfigSet(r.map(|r| r.config_options)));
                    Ok(())
                })?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- files

/// `path` if it is absolute and inside `folder` once `..` and symlinks are resolved
/// (ADR 0010 decision 7). The deepest part of `path` that exists is canonicalised; the rest
/// must be plain names.
pub fn confine(folder: &Path, path: &Path) -> Result<PathBuf, String> {
    let refuse = || format!("Refused {}: outside {}", path.display(), folder.display());
    if !path.is_absolute() {
        return Err(format!("Refused {}: not an absolute path", path.display()));
    }
    let root = std::fs::canonicalize(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut existing = path;
    let mut rest = Vec::new();
    while std::fs::symlink_metadata(existing).is_err() {
        // `file_name` is `None` for a path ending in `..`: refuse what can't be resolved.
        rest.push(existing.file_name().ok_or_else(refuse)?);
        existing = existing.parent().ok_or_else(refuse)?;
    }
    let mut real = std::fs::canonicalize(existing).map_err(|_| refuse())?;
    real.extend(rest.iter().rev());
    if real.starts_with(&root) {
        Ok(path.to_path_buf())
    } else {
        Err(refuse())
    }
}

/// `text` from 1-based `line`, at most `limit` lines (`fs/read_text_file`).
fn slice_lines(text: &str, line: Option<u32>, limit: Option<u32>) -> String {
    if line.is_none() && limit.is_none() {
        return text.to_owned();
    }
    let skip = line.unwrap_or(1).max(1) as usize - 1;
    let take = limit.map_or(usize::MAX, |l| l as usize);
    text.split_inclusive('\n').skip(skip).take(take).collect()
}

/// An agent's `fs/read_text_file`, inside the folder. The UI answers with the open buffer's
/// text when the file is open, else from disk.
pub struct ReadRequest {
    pub path: PathBuf,
    line: Option<u32>,
    limit: Option<u32>,
    responder: Responder<ReadTextFileResponse>,
}

impl ReadRequest {
    /// Answers with the file's whole text; `line` and `limit` are applied here.
    pub fn respond(self, text: &str) {
        let part = slice_lines(text, self.line, self.limit);
        let _ = self.responder.respond(ReadTextFileResponse::new(part));
    }

    pub fn respond_from_disk(self) {
        match std::fs::read_to_string(&self.path) {
            Ok(t) => self.respond(&t),
            Err(e) => {
                let msg = format!("Couldn't read {}: {e}", self.path.display());
                self.fail(&msg);
            }
        }
    }

    pub fn fail(self, msg: &str) {
        let _ = self
            .responder
            .respond_with_error(acp::Error::new(ErrorCode::INTERNAL_ERROR, msg));
    }
}

/// An agent's `fs/write_text_file`, inside the folder. The UI puts the text into the open
/// buffer as one undo step and saves it, or writes it to disk when the file isn't open.
pub struct WriteRequest {
    pub path: PathBuf,
    pub content: String,
    responder: Responder<WriteTextFileResponse>,
}

impl WriteRequest {
    pub fn done(self) {
        let _ = self.responder.respond(WriteTextFileResponse::new());
    }

    /// Writes exactly the agent's bytes with the crash-safe save, creating folders as needed.
    /// `true` when it was written.
    pub fn write_to_disk(self) -> bool {
        let r = self
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| crate::files::write_atomic(&self.path, self.content.as_bytes()));
        match r {
            Ok(()) => {
                self.done();
                true
            }
            Err(e) => {
                let msg = format!("Couldn't write {}: {e}", self.path.display());
                self.fail(&msg);
                false
            }
        }
    }

    pub fn fail(self, msg: &str) {
        let _ = self
            .responder
            .respond_with_error(acp::Error::new(ErrorCode::INTERNAL_ERROR, msg));
    }
}

// ---------------------------------------------------------------- session

/// Where a thread's agent is (design §4.26 states).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// No agent process: it starts with the first message.
    Idle,
    Starting,
    Ready,
    /// The agent needs a login; `Info::login` holds its terminal login methods, if any.
    NotLoggedIn,
    /// It couldn't start, or exited before it was ready.
    Failed(String),
    /// It exited while running.
    Exited(String),
    /// The user stopped it.
    Stopped,
    /// A past thread whose agent can't reload sessions: it stays read-only.
    CantContinue,
}

/// An editor selection attached to a prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub path: PathBuf,
    /// 1-based, inclusive.
    pub first: usize,
    pub last: usize,
    pub text: String,
}

impl Selection {
    /// `Main.server.luau 12–18` (design §4.26).
    fn label(&self) -> String {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        format!("{name} {}–{}", self.first, self.last)
    }
}

/// A `file://` URI for a local path.
fn file_uri(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.strip_prefix("//?/").unwrap_or(&s);
    let mut out = String::from(if s.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for c in s.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// The prompt's content blocks: the text, then the selection as an embedded resource when
/// the agent takes them, else as a fenced block in the text.
fn prompt_blocks(text: &str, sel: Option<&Selection>, embedded: bool) -> Vec<ContentBlock> {
    let mut blocks = vec![ContentBlock::Text(TextContent::new(text))];
    if let Some(s) = sel {
        if embedded {
            // The `#L` fragment is a common convention for a line range, not part of ACP.
            let uri = format!("{}#L{}-{}", file_uri(&s.path), s.first, s.last);
            blocks.push(ContentBlock::Resource(EmbeddedResource::new(
                EmbeddedResourceResource::TextResourceContents(TextResourceContents::new(
                    s.text.clone(),
                    uri,
                )),
            )));
        } else {
            blocks.push(ContentBlock::Text(TextContent::new(format!(
                "\n\n{}:{}-{}\n```\n{}\n```",
                s.path.display(),
                s.first,
                s.last,
                s.text
            ))));
        }
    }
    blocks
}

/// Something a message brings besides its text (M11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attachment {
    /// A file of the folder, `@path` in the message.
    File(PathBuf),
    /// Labelled text, such as the problems list (`@problems`).
    Text { label: String, text: String },
    /// An image file the user dropped on the panel.
    Image {
        name: String,
        mime: String,
        data: Vec<u8>,
    },
}

/// Files up to this size go embedded when the agent takes embedded context; bigger ones,
/// and any non-text file, go as a link the agent reads itself.
const EMBED_MAX: u64 = 256 * 1024;

/// The content blocks for a message's attachments.
fn attachment_blocks(attachments: &[Attachment], embedded: bool, image: bool) -> Vec<ContentBlock> {
    use acp::v1::schema::{ImageContent, ResourceLink};
    use base64::Engine as _;
    let mut out = Vec::new();
    for a in attachments {
        match a {
            Attachment::File(path) => {
                let uri = file_uri(path);
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                let text = (embedded
                    && std::fs::metadata(path).is_ok_and(|m| m.len() <= EMBED_MAX))
                .then(|| std::fs::read_to_string(path).ok())
                .flatten();
                out.push(match text {
                    Some(t) => ContentBlock::Resource(EmbeddedResource::new(
                        EmbeddedResourceResource::TextResourceContents(TextResourceContents::new(
                            t, uri,
                        )),
                    )),
                    None => ContentBlock::ResourceLink(ResourceLink::new(name, uri)),
                });
            }
            Attachment::Text { label, text } => out.push(ContentBlock::Text(TextContent::new(
                format!("\n\n{label}:\n```\n{text}\n```"),
            ))),
            Attachment::Image { mime, data, .. } if image => {
                let b64 = base64::engine::general_purpose::STANDARD.encode(data);
                out.push(ContentBlock::Image(ImageContent::new(b64, mime.clone())));
            }
            // The UI only takes images for agents that accept them.
            Attachment::Image { .. } => {}
        }
    }
    out
}

/// Answers a terminal request whose id the session doesn't know.
fn unknown_term<T: acp::JsonRpcResponse>(responder: Responder<T>, id: &str) {
    let msg = format!("No terminal {id}");
    let _ = responder.respond_with_error(acp::Error::new(ErrorCode::INVALID_PARAMS, &msg));
}

/// What a poll hands to the UI.
pub enum Note {
    Read(ReadRequest),
    Write(WriteRequest),
    /// A line from the agent's stderr, for its Output channel.
    Stderr(String),
    /// A path outside the folder was refused; the message is for the agent's Output channel.
    Refused(String),
    /// A problem for the AtomaCode channel, such as a thread file that can't be written.
    Log(String),
}

/// One thread with its agent: the model, the connection and the answers still owed to the
/// agent. The UI calls [`Session::poll`] once per frame.
pub struct Session {
    /// The message a "not logged in" stopped, for the composer to take back (ADR 0029).
    pub unsent: Option<String>,
    pub thread: Thread,
    pub state: State,
    pub info: Info,
    pub modes: Option<SessionModeState>,
    /// The agent's slash commands (`available_commands_update`, M11).
    pub commands: Vec<acp::v1::schema::AvailableCommand>,
    /// The context window and cost, as the agent last reported them (`usage_update`).
    pub usage: Option<acp::v1::schema::UsageUpdate>,
    /// The agent's session options, such as the model (`config_option_update`).
    pub config: Vec<acp::v1::schema::SessionConfigOption>,
    /// Messages sent while a turn ran, sent in order as each turn ends (M11).
    later: std::collections::VecDeque<(String, Option<Selection>, Vec<Attachment>)>,
    conn: Option<Connection>,
    /// Permission requests not answered yet, by item index.
    pending: Vec<(usize, Responder<RequestPermissionResponse>)>,
    /// A prompt sent before the session was ready.
    queued: Option<(String, Option<Selection>, Vec<Attachment>)>,
    /// `session/load` is replaying history the thread already has.
    loading: bool,
    /// The agent's commands (ACP `terminal/*`), by terminal id.
    terms: HashMap<String, AgentTerm>,
    /// `terminal/wait_for_exit` calls not answered yet.
    waits: Vec<(String, Responder<WaitForTerminalExitResponse>)>,
    next_term: u32,
}

impl Session {
    pub fn new(thread: Thread) -> Session {
        Session {
            thread,
            state: State::Idle,
            info: Info::default(),
            modes: None,
            commands: Vec::new(),
            usage: None,
            config: Vec::new(),
            later: std::collections::VecDeque::new(),
            conn: None,
            pending: Vec::new(),
            queued: None,
            unsent: None,
            loading: false,
            terms: HashMap::new(),
            waits: Vec::new(),
            next_term: 0,
        }
    }

    /// The output of each command the agent runs, by terminal id, for the tool cards.
    pub fn term_outputs(&self) -> HashMap<String, Arc<Mutex<TermOut>>> {
        self.terms
            .iter()
            .map(|(id, t)| (id.clone(), t.out.clone()))
            .collect()
    }

    /// Whether a command the agent started is still running.
    pub fn term_running(&self) -> bool {
        self.terms.values().any(|t| t.exit.is_none())
    }

    /// Notes exits, and answers the `wait_for_exit` calls they end.
    fn check_terms(&mut self) {
        for t in self.terms.values_mut() {
            if t.exit.is_none()
                && let Some(p) = &mut t.proc
                && let Ok(Some(status)) = p.child().try_wait()
            {
                let code = status.code();
                t.exit = Some(TerminalExitStatus::new().exit_code(code.map(|c| c as u32)));
                if let Ok(mut o) = t.out.lock()
                    && o.ended.is_none()
                {
                    o.ended = Some(match code {
                        Some(c) => format!("exited with code {c}"),
                        None => "exited".to_owned(),
                    });
                }
            }
        }
        let (done, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waits)
            .into_iter()
            .partition(|(id, _)| self.terms.get(id).is_none_or(|t| t.exit.is_some()));
        self.waits = waiting;
        for (id, responder) in done {
            let status = self
                .terms
                .get(&id)
                .and_then(|t| t.exit.clone())
                .unwrap_or_else(|| TerminalExitStatus::new().signal("released".to_owned()));
            let _ = responder.respond(WaitForTerminalExitResponse::new(status));
        }
    }

    /// Uses `conn` for this thread. `loading` when it re-attaches with `session/load`, whose
    /// replay the thread's file already holds.
    pub fn attach(&mut self, conn: Connection, loading: bool) {
        self.conn = Some(conn);
        self.state = State::Starting;
        self.loading = loading;
    }

    pub fn is_live(&self) -> bool {
        self.conn.is_some()
    }

    /// Sends a message, or queues it until the session is ready, or until the running turn
    /// ends (M11). `false` with no agent attached.
    #[cfg(test)]
    pub fn prompt(&mut self, text: &str, selection: Option<Selection>) -> bool {
        self.prompt_with(text, selection, Vec::new())
    }

    /// [`Session::prompt`] with mentioned files, text and images (M11).
    pub fn prompt_with(
        &mut self,
        text: &str,
        selection: Option<Selection>,
        attachments: Vec<Attachment>,
    ) -> bool {
        if self.conn.is_none() {
            return false;
        }
        if self.thread.is_turn_running() {
            self.later
                .push_back((text.to_owned(), selection, attachments));
            return true;
        }
        self.thread
            .begin_turn(text, selection.as_ref().map(Selection::label));
        // A live agent that said "not logged in" at a prompt (Claude) may be logged in now.
        if matches!(self.state, State::Ready | State::NotLoggedIn) {
            self.state = State::Ready;
            self.send_prompt(text, selection.as_ref(), &attachments);
        } else {
            self.queued = Some((text.to_owned(), selection, attachments));
        }
        true
    }

    /// How many messages wait for the running turn to end.
    pub fn queued(&self) -> usize {
        self.later.len()
    }

    /// The texts of the messages waiting, in the order they go.
    pub fn queued_texts(&self) -> Vec<String> {
        self.later.iter().map(|(t, _, _)| t.clone()).collect()
    }

    /// Takes waiting message `i` off the queue and gives back its text (ADR 0025).
    pub fn unqueue(&mut self, i: usize) -> Option<String> {
        self.later.remove(i).map(|(t, _, _)| t)
    }

    /// Sets one of the agent's session options (`session/set_config_option`).
    pub fn set_config(&mut self, id: &str, value: acp::v1::schema::SessionConfigOptionValue) {
        if let Some(c) = &self.conn {
            c.send(Cmd::SetConfig(id.to_owned(), value));
        }
    }

    fn send_prompt(&self, text: &str, selection: Option<&Selection>, attachments: &[Attachment]) {
        if let Some(c) = &self.conn {
            let mut blocks = prompt_blocks(text, selection, self.info.embedded_context);
            blocks.extend(attachment_blocks(
                attachments,
                self.info.embedded_context,
                self.info.image,
            ));
            c.send(Cmd::Prompt(blocks));
        }
    }

    /// Stops the running turn: `session/cancel`, and every pending permission request is
    /// answered `cancelled`, as ACP requires.
    pub fn cancel(&mut self) {
        // Stopping drops what was queued behind the turn too.
        self.later.clear();
        if self.queued.take().is_some() {
            self.finish(Ok(StopReason::Cancelled));
            return;
        }
        if let Some(c) = &self.conn {
            c.send(Cmd::Cancel);
        }
        self.cancel_pending();
    }

    fn cancel_pending(&mut self) {
        for (index, responder) in self.pending.drain(..) {
            let _ = responder.respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Cancelled,
            ));
            self.thread.answer(index, Answer::Cancelled);
        }
    }

    /// Answers the permission request at item `index` with the option `option_id`.
    pub fn answer(&mut self, index: usize, option_id: &str) {
        if let Some(at) = self.pending.iter().position(|(i, _)| *i == index) {
            let (_, responder) = self.pending.remove(at);
            let _ = responder.respond(RequestPermissionResponse::new(
                RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                    option_id.to_owned(),
                )),
            ));
            self.thread
                .answer(index, Answer::Selected(option_id.to_owned()));
        }
    }

    pub fn set_mode(&self, id: &str) {
        if let Some(c) = &self.conn {
            c.send(Cmd::SetMode(id.to_owned()));
        }
    }

    /// Ends the connection; the agent is stopped in the background.
    pub fn stop(&mut self) {
        // Unanswered requests are recorded as cancelled before the connection goes.
        self.cancel_pending();
        self.conn = None;
        self.queued = None;
        self.finish(Ok(StopReason::Cancelled));
        self.state = State::Stopped;
    }

    /// Kills the agent now (`Stop agent`, design §4.26).
    pub fn kill(&mut self) {
        if let Some(c) = &self.conn {
            c.kill();
        }
        self.stop();
    }

    /// Ends the running turn, once.
    fn finish(&mut self, result: Result<StopReason, String>) {
        self.finish_with(result, None);
    }

    /// [`Session::finish`] with the turn's checkpoints (ADR 0016).
    fn finish_with(
        &mut self,
        result: Result<StopReason, String>,
        turn: Option<crate::checkpoint::Turn>,
    ) {
        if self.thread.is_turn_running() {
            let ok = result.is_ok();
            self.thread.end_turn(result, turn);
            // The next queued message goes once this turn has ended well (M11).
            if ok
                && self.is_live()
                && let Some((text, selection, attachments)) = self.later.pop_front()
            {
                self.prompt_with(&text, selection, attachments);
            } else if !ok {
                self.later.clear();
            }
        }
    }

    /// Takes in everything the agent sent since the last call. File requests and log lines
    /// come back for the UI to handle.
    pub fn poll(&mut self) -> Vec<Note> {
        let mut notes = Vec::new();
        let Some(conn) = &self.conn else {
            return notes;
        };
        let events: Vec<Event> = conn.events.try_iter().collect();
        let mut exited = false;
        for e in events {
            exited |= self.handle(e, &mut notes);
        }
        // After the events, so the last lines before an exit are not lost with the connection.
        if let Some(stderr) = self.conn.as_ref().and_then(|c| c.stderr.as_ref()) {
            notes.extend(stderr.try_iter().map(Note::Stderr));
        }
        self.check_terms();
        if exited {
            self.conn = None;
            // The agent is gone: so are the commands it started.
            self.terms.clear();
        }
        if let Err(e) = self.thread.flush() {
            notes.push(Note::Log(e));
        }
        notes
    }

    /// Applies one event; `true` when the agent process is gone.
    fn handle(&mut self, e: Event, notes: &mut Vec<Note>) -> bool {
        match e {
            Event::Ready {
                info,
                session_id,
                modes,
                config,
            } => {
                let mode = modes.as_ref().map(|m| m.current_mode_id.0.to_string());
                self.thread.set_session(&session_id, mode);
                self.info = info;
                self.modes = modes;
                self.config = config;
                self.state = State::Ready;
                self.loading = false;
                if let Some((text, sel, attachments)) = self.queued.take() {
                    self.send_prompt(&text, sel.as_ref(), &attachments);
                }
            }
            Event::NotLoggedIn(info) => {
                self.info = info;
                self.state = State::NotLoggedIn;
                self.unsent = self.queued.take().map(|(text, _, _)| text);
                self.finish(Err("Not logged in".into()));
            }
            Event::CantLoad(info) => {
                self.info = info;
                self.state = State::CantContinue;
                self.queued = None;
                self.finish(Err("This thread can't be continued.".into()));
            }
            Event::Update(u) => {
                match &u {
                    SessionUpdate::CurrentModeUpdate(m) => {
                        if let Some(modes) = &mut self.modes {
                            modes.current_mode_id = m.current_mode_id.clone();
                        }
                    }
                    SessionUpdate::AvailableCommandsUpdate(c) => {
                        self.commands = c.available_commands.clone();
                    }
                    SessionUpdate::UsageUpdate(usage) => self.usage = Some(usage.clone()),
                    SessionUpdate::ConfigOptionUpdate(c) => {
                        self.config = c.config_options.clone();
                    }
                    _ => {}
                }
                if !self.loading {
                    self.thread.apply(u);
                }
            }
            Event::Permission {
                tool_call,
                options,
                responder,
            } => {
                let index = self.thread.ask(tool_call, options);
                self.pending.push((index, responder));
            }
            Event::Read {
                path,
                line,
                limit,
                responder,
            } => match confine(self.thread.meta.work_folder(), &path) {
                Ok(path) => notes.push(Note::Read(ReadRequest {
                    path,
                    line,
                    limit,
                    responder,
                })),
                Err(msg) => {
                    let _ = responder
                        .respond_with_error(acp::Error::new(ErrorCode::INVALID_PARAMS, &msg));
                    notes.push(Note::Refused(msg));
                }
            },
            Event::Write {
                path,
                content,
                responder,
            } => match confine(self.thread.meta.work_folder(), &path) {
                Ok(path) => notes.push(Note::Write(WriteRequest {
                    path,
                    content,
                    responder,
                })),
                Err(msg) => {
                    let _ = responder
                        .respond_with_error(acp::Error::new(ErrorCode::INVALID_PARAMS, &msg));
                    notes.push(Note::Refused(msg));
                }
            },
            Event::TermCreate(r, responder) => {
                let folder = self.thread.meta.work_folder().to_path_buf();
                let cwd = r.cwd.clone().unwrap_or_else(|| folder.clone());
                let started = confine(&folder, &cwd).and_then(|cwd| start_term(&r, &cwd));
                match started {
                    Ok(t) => {
                        self.next_term += 1;
                        let id = format!("t{}", self.next_term);
                        self.terms.insert(id.clone(), t);
                        let _ = responder.respond(CreateTerminalResponse::new(TerminalId::new(id)));
                    }
                    Err(msg) => {
                        let _ = responder
                            .respond_with_error(acp::Error::new(ErrorCode::INVALID_PARAMS, &msg));
                        notes.push(Note::Refused(msg));
                    }
                }
            }
            Event::TermOutput(id, responder) => match self.terms.get(&id) {
                Some(t) => {
                    let (text, truncated) = t
                        .out
                        .lock()
                        .map(|o| (o.text.clone(), o.truncated))
                        .unwrap_or_default();
                    let _ = responder.respond(
                        TerminalOutputResponse::new(text, truncated).exit_status(t.exit.clone()),
                    );
                }
                None => unknown_term(responder, &id),
            },
            Event::TermWait(id, responder) => {
                if self.terms.contains_key(&id) {
                    self.waits.push((id, responder));
                    self.check_terms();
                } else {
                    unknown_term(responder, &id);
                }
            }
            Event::TermKill(id, responder) => match self.terms.get_mut(&id) {
                Some(t) => {
                    if let Some(p) = &mut t.proc {
                        let _ = p.kill();
                    }
                    if let Ok(mut o) = t.out.lock()
                        && o.ended.is_none()
                    {
                        o.ended = Some("killed".to_owned());
                    }
                    let _ = responder.respond(KillTerminalResponse::new());
                }
                None => unknown_term(responder, &id),
            },
            Event::TermRelease(id, responder) => {
                // Dropping the command's `Proc` kills whatever still runs.
                self.terms.remove(&id);
                self.check_terms();
                let _ = responder.respond(ReleaseTerminalResponse::new());
            }
            Event::TurnEnded(r, turn) => {
                // Anything still pending can no longer be answered usefully.
                self.cancel_pending();
                match r {
                    Ok(stop) => self.finish_with(Ok(stop), turn),
                    Err(e) if e.code == ErrorCode::AUTH_REQUIRED => {
                        self.state = State::NotLoggedIn;
                        self.finish_with(Err("Not logged in".into()), turn);
                    }
                    Err(e) => self.finish_with(Err(e.message), turn),
                }
            }
            Event::ModeSet(Ok(id)) => {
                if let Some(m) = &mut self.modes {
                    m.current_mode_id = id.clone().into();
                }
                self.thread.set_mode(&id);
            }
            Event::ModeSet(Err(e)) => {
                self.thread
                    .error(format!("Couldn't change the mode: {}", e.message));
            }
            Event::ConfigSet(Ok(config)) => self.config = config,
            Event::ConfigSet(Err(e)) => {
                self.thread
                    .error(format!("Couldn't change the setting: {}", e.message));
            }
            Event::Closed(reason) => {
                self.cancel_pending();
                self.queued = None;
                let why = reason
                    .clone()
                    .unwrap_or_else(|| "The agent closed the connection.".into());
                self.finish(Err(why));
                if let (Some(r), State::Starting) = (reason, &self.state) {
                    self.state = State::Failed(r);
                }
            }
            Event::Exited(status) => {
                let status = status.map_or_else(|| "no exit status".into(), |s| s.to_string());
                self.state = match &self.state {
                    State::Starting => {
                        State::Failed(format!("it exited during startup ({status})"))
                    }
                    State::Ready => State::Exited(status),
                    other => other.clone(),
                };
                return true;
            }
        }
        false
    }
}

/// The fake agent and its helpers are shared with the agent panel's tests.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::thread::Item;
    use agent_client_protocol::v1::schema::{
        AgentCapabilities, AuthMethodTerminal, ContentChunk, InitializeResponse,
        LoadSessionResponse, NewSessionResponse, PermissionOptionKind, PromptCapabilities,
        PromptResponse, SessionMode, SetSessionModeResponse, Terminal, ToolCall, ToolCallContent,
        ToolCallStatus, ToolCallUpdateFields,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    #[derive(Clone, Copy, Default)]
    pub(crate) struct Fake {
        auth_at_new: bool,
        load_session: bool,
    }

    pub(crate) type Log = Arc<Mutex<Vec<String>>>;

    /// A fake ACP agent on the crate's agent side, over OS pipes (ADR 0010, Verification).
    /// What each prompt does depends on its first word.
    fn fake_agent(cfg: Fake, read: io::PipeReader, write: io::PipeWriter) -> Log {
        let log: Log = Arc::default();
        let cwd: Arc<Mutex<PathBuf>> = Arc::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        let (l1, l2, l3, l4) = (log.clone(), log.clone(), log.clone(), log.clone());
        let (cwd1, cwd2, cwd3) = (cwd.clone(), cwd.clone(), cwd);
        let (c1, c2) = (cancelled.clone(), cancelled);
        let modes = || {
            SessionModeState::new(
                "code",
                vec![
                    SessionMode::new("ask", "Ask"),
                    SessionMode::new("code", "Code"),
                ],
            )
        };
        std::thread::spawn(move || {
            let transport = lines_transport(read, write, None).unwrap();
            let r = futures::executor::block_on(
                Agent
                    .v1()
                    .name("fake")
                    .on_receive_request(
                        async move |r: InitializeRequest,
                                    responder: Responder<acp::v1::schema::InitializeResponse>,
                                    _cx| {
                            let caps = AgentCapabilities::new()
                                .load_session(cfg.load_session)
                                .prompt_capabilities(
                                    PromptCapabilities::new().embedded_context(true),
                                );
                            let login = AuthMethodTerminal::new("login", "Log in")
                                .args(vec!["--login".to_owned()]);
                            responder.respond(
                                InitializeResponse::new(r.protocol_version)
                                    .agent_capabilities(caps)
                                    .auth_methods(vec![AuthMethod::Terminal(login)])
                                    .agent_info(Implementation::new("fake", "1.0")),
                            )
                        },
                        acp::on_receive_request!(),
                    )
                    .on_receive_request(
                        async move |r: NewSessionRequest,
                                    responder: Responder<NewSessionResponse>,
                                    _cx| {
                            if cfg.auth_at_new {
                                return responder.respond_with_error(acp::Error::auth_required());
                            }
                            *cwd1.lock().unwrap() = r.cwd;
                            responder.respond(NewSessionResponse::new("s1").modes(modes()))
                        },
                        acp::on_receive_request!(),
                    )
                    .on_receive_request(
                        async move |r: LoadSessionRequest,
                                    responder: Responder<LoadSessionResponse>,
                                    cx: acp::v1::ConnectionTo<Client>| {
                            l1.lock().unwrap().push(format!("load {}", r.session_id.0));
                            *cwd2.lock().unwrap() = r.cwd;
                            for u in [
                                SessionUpdate::UserMessageChunk(ContentChunk::new(text("earlier"))),
                                SessionUpdate::AgentMessageChunk(ContentChunk::new(text("reply"))),
                            ] {
                                cx.send_notification(SessionNotification::new(
                                    r.session_id.clone(),
                                    u,
                                ))?;
                            }
                            responder.respond(LoadSessionResponse::new().modes(modes()))
                        },
                        acp::on_receive_request!(),
                    )
                    .on_receive_request(
                        async move |r: SetSessionModeRequest,
                                    responder: Responder<
                            acp::v1::schema::SetSessionModeResponse,
                        >,
                                    _cx| {
                            l2.lock().unwrap().push(format!("mode {}", r.mode_id.0));
                            responder.respond(SetSessionModeResponse::new())
                        },
                        acp::on_receive_request!(),
                    )
                    .on_receive_request(
                        async move |r: acp::v1::schema::SetSessionConfigOptionRequest,
                                    responder: Responder<
                            acp::v1::schema::SetSessionConfigOptionResponse,
                        >,
                                    _cx| {
                            let value = match r.value {
                                acp::v1::schema::SessionConfigOptionValue::ValueId { value } => {
                                    value.0.to_string()
                                }
                                _ => "?".to_owned(),
                            };
                            responder.respond(acp::v1::schema::SetSessionConfigOptionResponse::new(
                                vec![model_option(&value)],
                            ))
                        },
                        acp::on_receive_request!(),
                    )
                    .on_receive_notification(
                        async move |_n: CancelNotification, _cx| {
                            c1.store(true, Ordering::SeqCst);
                            l3.lock().unwrap().push("cancel".into());
                            Ok(())
                        },
                        acp::on_receive_notification!(),
                    )
                    .on_receive_request(
                        async move |r: PromptRequest,
                                    responder: Responder<PromptResponse>,
                                    cx: acp::v1::ConnectionTo<Client>| {
                            c2.store(false, Ordering::SeqCst);
                            let (cx2, cwd, cancelled, log) = (
                                cx.clone(),
                                cwd3.lock().unwrap().clone(),
                                c2.clone(),
                                l4.clone(),
                            );
                            // Never block the dispatch loop: the turn runs as its own task.
                            cx.spawn(async move {
                                match prompt_work(cx2, r, cwd, cancelled, log).await {
                                    Ok(stop) => responder.respond(PromptResponse::new(stop)),
                                    Err(e) => responder.respond_with_error(e),
                                }
                            })
                        },
                        acp::on_receive_request!(),
                    )
                    .connect_to(transport),
            );
            if let Err(e) = r {
                eprintln!("fake agent: {e:?}");
            }
        });
        log
    }

    fn text(t: &str) -> ContentBlock {
        ContentBlock::Text(TextContent::new(t))
    }

    async fn prompt_work(
        cx: acp::v1::ConnectionTo<Client>,
        r: PromptRequest,
        cwd: PathBuf,
        cancelled: Arc<AtomicBool>,
        log: Log,
    ) -> acp::Result<StopReason> {
        let sid = r.session_id.clone();
        let say = |t: String| {
            cx.send_notification(SessionNotification::new(
                sid.clone(),
                SessionUpdate::AgentMessageChunk(ContentChunk::new(text(&t))),
            ))
        };
        let ask = || {
            cx.send_request(RequestPermissionRequest::new(
                sid.clone(),
                ToolCallUpdate::new("t1", ToolCallUpdateFields::new().title("Write".to_owned())),
                vec![
                    PermissionOption::new("allow", "Allow", PermissionOptionKind::AllowOnce),
                    PermissionOption::new("reject", "Reject", PermissionOptionKind::RejectOnce),
                ],
            ))
            .block_task()
        };
        let first = match r.prompt.first() {
            Some(ContentBlock::Text(t)) => t.text.clone(),
            _ => String::new(),
        };
        log.lock().unwrap().push(format!("prompt {first}"));
        match first.split_whitespace().next().unwrap_or("") {
            "stream" => {
                cx.send_notification(SessionNotification::new(
                    sid.clone(),
                    SessionUpdate::AgentThoughtChunk(ContentChunk::new(text("hm"))),
                ))?;
                say("Hel".into())?;
                say("lo".into())?;
                cx.send_notification(SessionNotification::new(
                    sid.clone(),
                    SessionUpdate::ToolCall(ToolCall::new("t9", "Read file")),
                ))?;
                cx.send_notification(SessionNotification::new(
                    sid.clone(),
                    SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
                        "t9",
                        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
                    )),
                ))?;
                Ok(StopReason::EndTurn)
            }
            "write" => match ask().await?.outcome {
                RequestPermissionOutcome::Selected(s) if &*s.option_id.0 == "allow" => {
                    let path = cwd.join("sub").join("out.txt");
                    cx.send_request(WriteTextFileRequest::new(
                        sid.clone(),
                        path.clone(),
                        "a\r\nb é\n",
                    ))
                    .block_task()
                    .await?;
                    let back = cx
                        .send_request(ReadTextFileRequest::new(sid.clone(), path).line(2).limit(1))
                        .block_task()
                        .await?;
                    say(format!("read back {:?}", back.content))?;
                    Ok(StopReason::EndTurn)
                }
                RequestPermissionOutcome::Selected(_) => {
                    say("rejected".into())?;
                    Ok(StopReason::EndTurn)
                }
                _ => Ok(StopReason::Cancelled),
            },
            "unsaved" => {
                let back = cx
                    .send_request(ReadTextFileRequest::new(sid.clone(), cwd.join("open.luau")))
                    .block_task()
                    .await?;
                say(format!("saw {:?}", back.content))?;
                Ok(StopReason::EndTurn)
            }
            "edit" => {
                let path = cwd.join("open.luau");
                cx.send_request(WriteTextFileRequest::new(
                    sid.clone(),
                    path.clone(),
                    "local a = 2 -- by the agent\n",
                ))
                .block_task()
                .await?;
                let back = cx
                    .send_request(ReadTextFileRequest::new(sid.clone(), path))
                    .block_task()
                    .await?;
                say(format!("saw {:?}", back.content))?;
                Ok(StopReason::EndTurn)
            }
            "escape" => {
                let outside = cwd.join("..").join("atomacode-outside.txt");
                let r = cx
                    .send_request(WriteTextFileRequest::new(sid.clone(), outside, "x"))
                    .block_task()
                    .await;
                say(if r.is_err() { "refused" } else { "wrote" }.into())?;
                Ok(StopReason::EndTurn)
            }
            "wait" => {
                let outcome = ask().await?.outcome;
                if matches!(outcome, RequestPermissionOutcome::Cancelled)
                    || cancelled.load(Ordering::SeqCst)
                {
                    Ok(StopReason::Cancelled)
                } else {
                    Ok(StopReason::EndTurn)
                }
            }
            "auth" => Err(acp::Error::auth_required()),
            // ACP terminal/*: a command line through the client, shown in a tool card,
            // waited for, read back with a byte limit, then released.
            "term" => {
                let created = cx
                    .send_request(
                        CreateTerminalRequest::new(sid.clone(), "echo agent-term-ok")
                            .output_byte_limit(12u64),
                    )
                    .block_task()
                    .await?;
                let id = created.terminal_id.clone();
                cx.send_notification(SessionNotification::new(
                    sid.clone(),
                    SessionUpdate::ToolCall(
                        ToolCall::new("t7", "Run")
                            .content(vec![ToolCallContent::Terminal(Terminal::new(id.clone()))]),
                    ),
                ))?;
                let exit = cx
                    .send_request(WaitForTerminalExitRequest::new(sid.clone(), id.clone()))
                    .block_task()
                    .await?;
                let out = cx
                    .send_request(TerminalOutputRequest::new(sid.clone(), id.clone()))
                    .block_task()
                    .await?;
                say(format!(
                    "exit {:?} out {:?} truncated {}",
                    exit.exit_status.exit_code,
                    out.output.trim_end(),
                    out.truncated
                ))?;
                let outside = cx
                    .send_request(
                        CreateTerminalRequest::new(sid.clone(), "echo x")
                            .cwd(cwd.join("..").join("..")),
                    )
                    .block_task()
                    .await;
                cx.send_request(ReleaseTerminalRequest::new(sid.clone(), id))
                    .block_task()
                    .await?;
                say(format!(" outside refused {}", outside.is_err()))?;
                Ok(StopReason::EndTurn)
            }
            "blocks" => {
                let resource = matches!(r.prompt.get(1), Some(ContentBlock::Resource(_)));
                say(format!("blocks={} resource={resource}", r.prompt.len()))?;
                Ok(StopReason::EndTurn)
            }
            // Session extras (M11): slash commands, usage and a model option.
            "extras" => {
                use acp::v1::schema::{
                    AvailableCommand, AvailableCommandsUpdate, ConfigOptionUpdate, Cost,
                    UsageUpdate,
                };
                for u in [
                    SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(vec![
                        AvailableCommand::new("review", "Review the changes"),
                        AvailableCommand::new("init", "Write a CLAUDE.md"),
                    ])),
                    SessionUpdate::UsageUpdate(
                        UsageUpdate::new(53_000, 200_000).cost(Cost::new(0.045, "USD")),
                    ),
                    SessionUpdate::ConfigOptionUpdate(ConfigOptionUpdate::new(vec![model_option(
                        "small",
                    )])),
                ] {
                    cx.send_notification(SessionNotification::new(sid.clone(), u))?;
                }
                Ok(StopReason::EndTurn)
            }
            // Writes straight to disk, as a shell would: no `fs/write_text_file`.
            "disk" => {
                std::fs::write(cwd.join("by-shell.luau"), "written by a shell\r\n").unwrap();
                Ok(StopReason::EndTurn)
            }
            other => Err(acp::Error::new(
                ErrorCode::INVALID_PARAMS,
                format!("unknown {other}"),
            )),
        }
    }

    /// The fake agent's one session option: a model picker set to `current`.
    fn model_option(current: &str) -> acp::v1::schema::SessionConfigOption {
        use acp::v1::schema::{
            SessionConfigKind, SessionConfigOption, SessionConfigSelect, SessionConfigSelectOption,
        };
        SessionConfigOption::new(
            "model",
            "Model",
            SessionConfigKind::Select(SessionConfigSelect::new(
                current.to_owned(),
                vec![
                    SessionConfigSelectOption::new("small", "Small"),
                    SessionConfigSelectOption::new("large", "Large"),
                ],
            )),
        )
    }

    pub(crate) fn temp_folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir()
            .join(format!("atomacode-acp-{name}-{}", std::process::id()))
            .join("project");
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A session connected to the fake agent.
    pub(crate) fn connect(cfg: Fake, folder: &Path, start: Start, loading: bool) -> (Session, Log) {
        let (agent_r, client_w) = io::pipe().unwrap();
        let (client_r, agent_w) = io::pipe().unwrap();
        let log = fake_agent(cfg, agent_r, agent_w);
        let transport = lines_transport(client_r, client_w, None).unwrap();
        let conn = Connection::start(transport, start, None, None, None).unwrap();
        let mut s = Session::new(Thread::new("fake", folder, None));
        s.attach(conn, loading);
        (s, log)
    }

    pub(crate) fn start(folder: &Path) -> Start {
        Start {
            folder: folder.to_path_buf(),
            load: None,
            mode: None,
            checkpoint: None,
            mcp: None,
        }
    }

    /// Polls until `done`, handing notes to `on_note`; fails after 10 s.
    fn pump(s: &mut Session, done: impl Fn(&Session) -> bool, mut on_note: impl FnMut(Note)) {
        let until = Instant::now() + Duration::from_secs(10);
        while !done(s) {
            assert!(Instant::now() < until, "timed out in state {:?}", s.state);
            for n in s.poll() {
                on_note(n);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn turn_done(s: &Session) -> bool {
        !s.thread.is_turn_running()
    }

    fn last_agent_text(s: &Session) -> String {
        s.thread
            .items
            .iter()
            .rev()
            .find_map(|i| match i {
                Item::Agent { text } => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn streams_a_turn() {
        let folder = temp_folder("stream");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        assert!(s.prompt("stream please", None));
        pump(&mut s, turn_done, |_| {});
        assert_eq!(s.state, State::Ready);
        assert_eq!(s.info.name.as_deref(), Some("fake"));
        assert_eq!(s.thread.meta.session_id.as_deref(), Some("s1"));
        let items = &s.thread.items;
        assert!(matches!(&items[0], Item::User { text, .. } if text == "stream please"));
        assert_eq!(items[1], Item::Thought { text: "hm".into() });
        assert_eq!(
            items[2],
            Item::Agent {
                text: "Hello".into()
            }
        );
        assert!(
            matches!(&items[3], Item::Tool { call } if call.status == ToolCallStatus::Completed)
        );
        assert!(matches!(
            items[4],
            Item::TurnEnd {
                stop: Some(StopReason::EndTurn),
                ..
            }
        ));
    }

    /// M11: mentioned files go embedded when the agent takes embedded context, else as
    /// links; images only to agents that take them.
    #[test]
    fn attachments_become_blocks() {
        let folder = temp_folder("attach");
        let f = folder.join("a.luau");
        std::fs::write(&f, "return 1\n").unwrap();
        let atts = vec![
            Attachment::File(f.clone()),
            Attachment::Text {
                label: "Problems".into(),
                text: "none".into(),
            },
            Attachment::Image {
                name: "x.png".into(),
                mime: "image/png".into(),
                data: vec![1, 2, 3],
            },
        ];
        let kinds = |b: &[ContentBlock]| -> Vec<&'static str> {
            b.iter()
                .map(|b| match b {
                    ContentBlock::Resource(_) => "resource",
                    ContentBlock::ResourceLink(_) => "link",
                    ContentBlock::Text(_) => "text",
                    ContentBlock::Image(_) => "image",
                    _ => "other",
                })
                .collect()
        };
        assert_eq!(
            kinds(&attachment_blocks(&atts, true, true)),
            ["resource", "text", "image"]
        );
        assert_eq!(
            kinds(&attachment_blocks(&atts, false, false)),
            ["link", "text"]
        );
        let json = serde_json::to_string(&attachment_blocks(&atts[2..], false, true)).unwrap();
        assert!(json.contains("AQID"), "base64 of 1 2 3: {json}");
    }

    /// M11: a message sent while a turn runs waits, then goes as the next turn.
    #[test]
    fn messages_queue_behind_a_running_turn() {
        let folder = temp_folder("queue");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        assert!(s.prompt("stream first", None));
        assert!(s.prompt("stream second", None));
        assert_eq!(s.queued(), 1);
        pump(&mut s, |s| turn_done(s) && s.queued() == 0, |_| {});
        let users: Vec<&str> = s
            .thread
            .items
            .iter()
            .filter_map(|i| match i {
                Item::User { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(users, ["stream first", "stream second"]);
        assert_eq!(
            s.thread
                .items
                .iter()
                .filter(|i| matches!(i, Item::TurnEnd { .. }))
                .count(),
            2
        );
    }

    /// M11: the agent's slash commands, usage and session options reach the session, and
    /// setting an option comes back with the agent's new values.
    #[test]
    fn commands_usage_and_config_options() {
        let folder = temp_folder("extras");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        assert!(s.prompt("extras", None));
        pump(&mut s, turn_done, |_| {});
        let names: Vec<&str> = s.commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["review", "init"]);
        let u = s.usage.as_ref().unwrap();
        assert_eq!((u.used, u.size), (53_000, 200_000));
        assert_eq!(s.config.len(), 1);
        s.set_config("model", "large".into());
        pump(
            &mut s,
            |s| {
                matches!(&s.config[0].kind,
                    acp::v1::schema::SessionConfigKind::Select(sel) if &*sel.current_value.0 == "large")
            },
            |_| {},
        );
    }

    /// ADR 0017: the session offers AtomaCode's bridge as a stdio MCP server, with its
    /// port and token in the environment; no link, no servers.
    #[test]
    fn the_mcp_bridge_goes_in_mcp_servers() {
        let link = crate::mcp::Link {
            command: "C:/apps/atomacode.exe".into(),
            port: 4242,
            token: "tok".into(),
        };
        let json = serde_json::to_string(&mcp_servers(Some(&link))).unwrap();
        for want in [
            r#""name":"atomacode""#,
            r#""args":["--mcp-stdio"]"#,
            r#""name":"ATOMACODE_MCP_PORT","value":"4242""#,
            r#""name":"ATOMACODE_MCP_TOKEN","value":"tok""#,
        ] {
            assert!(json.contains(want), "{want} in {json}");
        }
        assert!(mcp_servers(None).is_empty());
    }

    /// Roadmap M10: an agent writing straight to disk still gets a Changes card, from the
    /// turn's checkpoints, and the one-time notice explains the refs.
    #[test]
    fn disk_writes_show_through_checkpoints() {
        let folder = temp_folder("checkpoint");
        if crate::git::run_env(&folder, &["init", "-q"], None, &[]).is_err() {
            return; // no git here; checkpoint.rs's own tests cover the rest
        }
        let mut st = start(&folder);
        st.checkpoint = Some("t1".into());
        let (mut s, _) = connect(Fake::default(), &folder, st, false);
        assert!(s.prompt("disk", None));
        pump(&mut s, turn_done, |_| {});
        let (files, refs) = s
            .thread
            .items
            .iter()
            .find_map(|i| match i {
                Item::Changes { files, checkpoint } => Some((files.clone(), checkpoint.clone())),
                _ => None,
            })
            .expect("a Changes item");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path.file_name().unwrap(), "by-shell.luau");
        assert_eq!(files[0].after, "written by a shell\r\n");
        assert!(files[0].before.is_none() && !files[0].ours);
        // Nothing the agent reported names it: unattributed (ADR 0016, amended 2026-11-16).
        assert!(!files[0].is_own());
        assert!(refs.is_some());
        assert!(
            s.thread
                .items
                .iter()
                .any(|i| matches!(i, Item::Notice { .. }))
        );
    }

    #[test]
    fn allowed_write_is_exact_bytes_and_reads_back() {
        let folder = temp_folder("write");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("write it", None);
        pump(
            &mut s,
            |s| {
                s.thread
                    .items
                    .iter()
                    .any(|i| matches!(i, Item::Permission { .. }))
            },
            |_| {},
        );
        let index = s
            .thread
            .items
            .iter()
            .position(|i| matches!(i, Item::Permission { .. }))
            .unwrap();
        s.answer(index, "allow");
        pump(&mut s, turn_done, |n| match n {
            Note::Write(w) => {
                w.write_to_disk();
            }
            Note::Read(r) => r.respond_from_disk(),
            _ => {}
        });
        let bytes = std::fs::read(folder.join("sub").join("out.txt")).unwrap();
        assert_eq!(bytes, "a\r\nb é\n".as_bytes());
        assert_eq!(last_agent_text(&s), "read back \"b é\\n\"");
        assert!(matches!(
            &s.thread.items[index],
            Item::Permission { answer: Some(Answer::Selected(id)), .. } if id == "allow"
        ));
    }

    #[test]
    fn rejected_write_writes_nothing() {
        let folder = temp_folder("reject");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("write it", None);
        pump(&mut s, |s| !s.pending.is_empty(), |_| {});
        let index = s.pending[0].0;
        s.answer(index, "reject");
        pump(&mut s, turn_done, |n| {
            assert!(!matches!(n, Note::Write(_)), "no write after a reject");
        });
        assert_eq!(last_agent_text(&s), "rejected");
        assert!(!folder.join("sub").exists());
    }

    #[test]
    fn reads_get_the_unsaved_buffer() {
        let folder = temp_folder("unsaved");
        std::fs::write(folder.join("open.luau"), "on disk").unwrap();
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("unsaved", None);
        pump(&mut s, turn_done, |n| {
            if let Note::Read(r) = n {
                // The editor's buffer, with edits not saved yet.
                r.respond("local x = 1 -- unsaved");
            }
        });
        assert_eq!(last_agent_text(&s), "saw \"local x = 1 -- unsaved\"");
    }

    #[test]
    fn writes_outside_the_folder_are_refused() {
        let folder = temp_folder("escape");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("escape", None);
        let mut refused = Vec::new();
        pump(&mut s, turn_done, |n| match n {
            Note::Refused(msg) => refused.push(msg),
            Note::Write(w) => {
                w.write_to_disk();
            }
            _ => {}
        });
        assert_eq!(refused.len(), 1);
        assert!(refused[0].starts_with("Refused "), "{}", refused[0]);
        assert_eq!(last_agent_text(&s), "refused");
        assert!(
            !folder
                .parent()
                .unwrap()
                .join("atomacode-outside.txt")
                .exists()
        );
    }

    /// ACP terminal/* (ADR 0013 decision 6): a command line run through the platform shell
    /// with pipes, waited for, its output cut to the agent's byte limit from the front, the
    /// tool card's terminal visible, a cwd outside the folder refused.
    #[test]
    fn agent_terminals_run_wait_and_release() {
        let folder = temp_folder("term");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("term", None);
        let mut seen = false;
        let mut refused = 0;
        pump(&mut s, turn_done, |n| {
            if let Note::Refused(_) = n {
                refused += 1;
            }
        });
        // The card's terminal had output before release took it away.
        for item in &s.thread.items {
            if let Item::Tool { call } = item
                && call
                    .content
                    .iter()
                    .any(|c| matches!(c, ToolCallContent::Terminal(_)))
            {
                seen = true;
            }
        }
        assert!(seen, "the tool card holds the terminal");
        let text = last_agent_text(&s);
        // The last 12 bytes: the line break is CRLF on Windows, LF elsewhere.
        let out = text
            .strip_prefix("exit Some(0) out \"")
            .and_then(|t| t.split('"').next())
            .unwrap_or_else(|| panic!("{text}"));
        assert!("agent-term-ok".ends_with(out) && out.len() >= 10, "{text}");
        assert!(text.contains("truncated true"), "12-byte limit: {text}");
        assert!(text.ends_with("outside refused true"), "{text}");
        assert_eq!(refused, 1);
        assert!(s.terms.is_empty(), "released");
    }

    #[test]
    fn cancel_answers_pending_permissions() {
        let folder = temp_folder("cancel");
        let (mut s, log) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("wait", None);
        pump(&mut s, |s| !s.pending.is_empty(), |_| {});
        let index = s.pending[0].0;
        s.cancel();
        pump(&mut s, turn_done, |_| {});
        assert!(matches!(
            &s.thread.items[index],
            Item::Permission {
                answer: Some(Answer::Cancelled),
                ..
            }
        ));
        assert!(matches!(
            s.thread.items.last(),
            Some(Item::TurnEnd {
                stop: Some(StopReason::Cancelled),
                ..
            })
        ));
        assert!(log.lock().unwrap().iter().any(|l| l == "cancel"));
    }

    #[test]
    fn not_logged_in_at_session_new() {
        let folder = temp_folder("auth-new");
        let cfg = Fake {
            auth_at_new: true,
            ..Fake::default()
        };
        let (mut s, _) = connect(cfg, &folder, start(&folder), false);
        s.prompt("hi", None);
        pump(&mut s, |s| s.state == State::NotLoggedIn, |_| {});
        assert_eq!(s.info.login, [vec!["--login".to_owned()]]);
        assert!(turn_done(&s));
        assert!(matches!(&s.thread.items[1], Item::Error { text } if text == "Not logged in"));
    }

    #[test]
    fn not_logged_in_at_prompt() {
        let folder = temp_folder("auth-prompt");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.prompt("auth", None);
        pump(&mut s, turn_done, |_| {});
        assert_eq!(s.state, State::NotLoggedIn);
        assert_eq!(s.info.login, [vec!["--login".to_owned()]]);
    }

    #[test]
    fn switches_to_the_ask_mode() {
        let folder = temp_folder("mode");
        let st = Start {
            mode: Some("ask".into()),
            ..start(&folder)
        };
        let (mut s, log) = connect(Fake::default(), &folder, st, false);
        pump(&mut s, |s| s.state == State::Ready, |_| {});
        assert_eq!(
            s.modes.as_ref().map(|m| m.current_mode_id.0.to_string()),
            Some("ask".into())
        );
        assert_eq!(s.thread.meta.mode.as_deref(), Some("ask"));
        assert!(log.lock().unwrap().iter().any(|l| l == "mode ask"));
        // And back, from the mode chip.
        s.set_mode("code");
        pump(
            &mut s,
            |s| s.thread.meta.mode.as_deref() == Some("code"),
            |_| {},
        );
    }

    #[test]
    fn load_reattaches_without_duplicating_history() {
        let folder = temp_folder("load");
        let cfg = Fake {
            load_session: true,
            ..Fake::default()
        };
        let st = Start {
            load: Some("old-1".into()),
            ..start(&folder)
        };
        let (mut s, log) = connect(cfg, &folder, st, true);
        pump(&mut s, |s| s.state == State::Ready, |_| {});
        assert_eq!(s.thread.meta.session_id.as_deref(), Some("old-1"));
        assert!(
            s.thread.items.is_empty(),
            "the replay is already in the file"
        );
        assert!(log.lock().unwrap().iter().any(|l| l == "load old-1"));
    }

    #[test]
    fn a_past_thread_without_load_cant_continue() {
        let folder = temp_folder("noload");
        let st = Start {
            load: Some("old-1".into()),
            ..start(&folder)
        };
        let (mut s, log) = connect(Fake::default(), &folder, st, true);
        s.prompt("hi", None);
        pump(&mut s, |s| s.state == State::CantContinue, |_| {});
        assert!(turn_done(&s));
        assert!(!log.lock().unwrap().iter().any(|l| l.starts_with("load")));
    }

    #[test]
    fn a_selection_goes_as_an_embedded_resource() {
        let folder = temp_folder("blocks");
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        let sel = Selection {
            path: folder.join("Main.luau"),
            first: 3,
            last: 4,
            text: "local a\nlocal b".into(),
        };
        s.prompt("blocks", Some(sel));
        pump(&mut s, turn_done, |_| {});
        assert_eq!(last_agent_text(&s), "blocks=2 resource=true");
        assert!(matches!(
            &s.thread.items[0],
            Item::User { selection: Some(l), .. } if l == "Main.luau 3–4"
        ));
    }

    #[test]
    fn a_process_that_is_not_an_agent_fails_cleanly() {
        let folder = temp_folder("notagent");
        // The test binary itself with a bad flag: it writes an error to stderr and exits.
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.arg("--atomacode-bogus-flag");
        let conn = Connection::spawn(cmd, start(&folder), None, None).unwrap();
        let mut s = Session::new(Thread::new("x", &folder, None));
        s.attach(conn, false);
        s.prompt("hi", None);
        let mut stderr = Vec::new();
        pump(
            &mut s,
            |s| !s.is_live(),
            |n| {
                if let Note::Stderr(l) = n {
                    stderr.push(l);
                }
            },
        );
        assert!(matches!(s.state, State::Failed(_)), "{:?}", s.state);
        assert!(turn_done(&s));
        assert!(
            stderr.iter().any(|l| l.contains("atomacode-bogus-flag")),
            "{stderr:?}"
        );
    }

    #[test]
    fn kill_stops_a_hung_agent_now() {
        let folder = temp_folder("kill");
        // A program that never answers and would run for a minute.
        #[cfg(windows)]
        let cmd = {
            let mut c = Command::new("ping");
            c.args(["-n", "60", "127.0.0.1"]);
            c
        };
        #[cfg(unix)]
        let cmd = {
            let mut c = Command::new("sleep");
            c.arg("60");
            c
        };
        let conn = Connection::spawn(cmd, start(&folder), None, None).unwrap();
        let begun = Instant::now();
        conn.kill();
        let exited = loop {
            match conn.events.recv_timeout(Duration::from_secs(10)) {
                Ok(Event::Exited(status)) => break status,
                Ok(_) => {}
                Err(e) => panic!("no exit: {e}"),
            }
        };
        assert!(exited.is_some_and(|s| !s.success()));
        assert!(begun.elapsed() < Duration::from_secs(10));
        // The session side: `Stop agent` leaves it stopped and not live.
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        pump(&mut s, |s| s.state == State::Ready, |_| {});
        s.prompt("wait", None);
        pump(&mut s, |s| !s.pending.is_empty(), |_| {});
        let index = s.pending[0].0;
        s.kill();
        assert_eq!(s.state, State::Stopped);
        assert!(!s.is_live() && turn_done(&s));
        // The unanswered permission is recorded as cancelled.
        assert!(matches!(
            &s.thread.items[index],
            Item::Permission {
                answer: Some(Answer::Cancelled),
                ..
            }
        ));
    }

    #[test]
    fn a_thread_file_problem_is_reported() {
        let folder = temp_folder("log");
        // A file where the threads folder should be, so it can't be created.
        let blocker = folder.join("blocker");
        std::fs::write(&blocker, "").unwrap();
        let (mut s, _) = connect(Fake::default(), &folder, start(&folder), false);
        s.thread = Thread::new("fake", &folder, Some(&blocker.join("threads")));
        s.prompt("stream", None);
        let mut logs = Vec::new();
        pump(&mut s, turn_done, |n| {
            if let Note::Log(l) = n {
                logs.push(l);
            }
        });
        assert!(!logs.is_empty());
    }

    #[test]
    fn confine_checks_the_real_path() {
        let folder = temp_folder("confine");
        std::fs::create_dir_all(folder.join("a")).unwrap();
        assert!(confine(&folder, &folder.join("a").join("new.txt")).is_ok());
        assert!(confine(&folder, &folder.join("new").join("deeper.txt")).is_ok());
        assert!(confine(&folder, &folder.join("a").join("..").join("x")).is_ok());
        assert!(confine(&folder, &folder.join("..").join("x")).is_err());
        assert!(
            confine(
                &folder,
                &folder.join("nope").join("..").join("..").join("x")
            )
            .is_err()
        );
        assert!(confine(&folder, Path::new("relative.txt")).is_err());
        // A link inside the folder to a place outside it. Creating one needs a privilege on
        // Windows, so this part runs only where it is allowed.
        let outside = folder.parent().unwrap().join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(&outside, folder.join("link")).is_ok();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(&outside, folder.join("link")).is_ok();
        if linked {
            assert!(confine(&folder, &folder.join("link").join("x.txt")).is_err());
        }
    }

    #[test]
    fn slices_lines_like_the_spec() {
        let t = "1\n2\r\n3\n4";
        assert_eq!(slice_lines(t, None, None), t);
        assert_eq!(slice_lines(t, Some(2), Some(2)), "2\r\n3\n");
        assert_eq!(slice_lines(t, Some(4), None), "4");
        assert_eq!(slice_lines(t, Some(9), None), "");
        assert_eq!(slice_lines(t, None, Some(1)), "1\n");
    }

    #[test]
    fn file_uris() {
        assert_eq!(
            file_uri(Path::new("C:\\a b\\c#1.luau")),
            "file:///C:/a%20b/c%231.luau"
        );
        assert_eq!(file_uri(Path::new("/home/x.luau")), "file:///home/x.luau");
    }
}
