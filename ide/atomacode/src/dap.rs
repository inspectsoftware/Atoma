//! A Debug Adapter Protocol client (ADR 0021 decision 7, research 0011): one debug session
//! with one adapter, over the adapter's standard input and output.
//!
//! The first cut: launch only (no attach); line breakpoints; continue, step and pause; the
//! call stack, scopes and variables of the stopped thread; the program's output; expressions.
//! The adapter starts the program itself, so the program can't read standard input.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::rpc::Connection;

/// A debug adapter AtomaCode knows how to start, and what to send it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapter {
    /// LLVM's `lldb-dap`: C, C++, Rust, Zig, Swift.
    LldbDap,
    /// `gdb --interpreter=dap` (GDB 14 or newer, built with Python).
    Gdb,
    /// `python -m debugpy.adapter`, in the Python [`crate::tasks::python`] chooses.
    Debugpy,
}

impl Adapter {
    /// The program that is the adapter, and the arguments that make it speak the protocol
    /// on its standard streams.
    pub fn command(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Adapter::LldbDap => ("lldb-dap", &[]),
            Adapter::Gdb => ("gdb", &["--interpreter=dap"]),
            Adapter::Debugpy => (crate::tasks::python(), &["-m", "debugpy.adapter"]),
        }
    }

    /// The `launch` request's arguments: each adapter has its own.
    fn launch(self, t: &Target) -> Value {
        let mut v = json!({
            "program": t.program,
            "args": t.args,
            "cwd": t.cwd,
        });
        match self {
            Adapter::LldbDap => {
                if !t.env.is_empty() {
                    v["env"] = json!(t.env);
                }
            }
            Adapter::Gdb => {
                // gdb sets the program's environment to exactly `env`: the task's own
                // variables go on top of AtomaCode's, as for every other program it starts.
                if !t.env.is_empty() {
                    let mut env: BTreeMap<String, String> = std::env::vars().collect();
                    env.extend(t.env.clone());
                    v["env"] = json!(env);
                }
            }
            Adapter::Debugpy => {
                v["env"] = json!(t.env);
                // No `runInTerminal` here: the output comes as events.
                v["console"] = json!("internalConsole");
                v["redirectOutput"] = json!(true);
                v["justMyCode"] = json!(true);
            }
        }
        v
    }
}

/// What to debug.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Target {
    /// The program to start: an executable, or a Python file when `python`.
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
    pub python: bool,
}

/// The first known adapter for `target` that is on `PATH`, or what to install.
pub fn find_adapter(target: &Target) -> Result<Adapter, String> {
    let on_path = |a: Adapter| crate::proc::find(a.command().0).is_some();
    if target.python {
        return on_path(Adapter::Debugpy)
            .then_some(Adapter::Debugpy)
            .ok_or_else(|| "Python wasn't found on PATH.".to_owned());
    }
    [Adapter::LldbDap, Adapter::Gdb]
        .into_iter()
        .find(|a| on_path(*a))
        .ok_or_else(|| {
            "No debugger was found on PATH. Install lldb-dap (it comes with LLVM) or gdb 14 or newer."
                .to_owned()
        })
}

/// One entry of the call stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    /// The source file, when the adapter knows one.
    pub path: Option<PathBuf>,
    /// 1-based.
    pub line: usize,
    pub column: usize,
}

/// A group of variables of a frame: locals, globals, registers.
#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub name: String,
    pub reference: i64,
    /// Costly to fetch (registers, a big global table): asked for only when opened.
    pub expensive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub kind: String,
    /// Above 0 when it has parts, which [`Session::expand`] fetches.
    pub reference: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Until the adapter has taken the breakpoints.
    Starting,
    Running,
    Stopped {
        thread: i64,
        /// Why, for the Debug tab: `breakpoint`, `step`, `exception: …`.
        reason: String,
    },
    Ended {
        code: Option<i64>,
    },
}

/// What a [`Session::poll`] saw, for the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The program stopped and its call stack is known: show the top frame's place.
    Stopped,
    Resumed,
    /// Text the program or the debugger printed, and whether it is an error.
    Output(String, bool),
    Ended(Option<i64>),
    /// The session could not start, or broke.
    Failed(String),
}

/// What a request was for, to read its answer.
enum Asked {
    Initialize,
    Launch,
    Breakpoints(PathBuf),
    Threads,
    Stack,
    Scopes,
    Variables(i64),
    Evaluate,
    /// A step or a continue on this thread: nothing to read but a failure.
    Run(i64),
    Other,
}

/// A debug session: the adapter's process and what it has said about the program.
pub struct Session {
    conn: Connection,
    adapter: Adapter,
    target: Target,
    seq: i64,
    asked: HashMap<i64, Asked>,
    caps: Value,
    pub state: State,
    pub frames: Vec<Frame>,
    /// The frame whose scopes are shown.
    pub frame: usize,
    pub scopes: Vec<Scope>,
    /// The variables fetched so far, by the reference of their scope or parent.
    pub variables: HashMap<i64, Vec<Variable>>,
    /// The 1-based lines with a breakpoint, by file.
    breakpoints: BTreeMap<PathBuf, Vec<usize>>,
    /// The adapter took the breakpoints: later changes are sent as they happen.
    configured: bool,
    exit: Option<i64>,
    /// The adapter's last error lines, shown when it ends before it starts.
    stderr: Vec<String>,
}

impl Session {
    /// Starts the adapter for `target` and opens the session.
    pub fn start(
        adapter: Adapter,
        target: Target,
        breakpoints: BTreeMap<PathBuf, Vec<usize>>,
        ctx: Option<egui::Context>,
    ) -> Result<Session, String> {
        let (program, args) = adapter.command();
        Session::start_command(program, args, adapter, target, breakpoints, ctx)
    }

    /// [`Session::start`] with the adapter's program named: another Python than the one on
    /// `PATH`, or a debugger outside it.
    pub fn start_command(
        program: &str,
        args: &[&str],
        adapter: Adapter,
        target: Target,
        breakpoints: BTreeMap<PathBuf, Vec<usize>>,
        ctx: Option<egui::Context>,
    ) -> Result<Session, String> {
        let mut cmd = crate::proc::command(program)?;
        cmd.args(args).current_dir(&target.cwd);
        let conn =
            Connection::start(cmd, ctx).map_err(|e| format!("Couldn't start {program}: {e}"))?;
        Ok(Session::over(conn, adapter, target, breakpoints))
    }

    /// A session over an open connection; sends `initialize`.
    pub fn over(
        conn: Connection,
        adapter: Adapter,
        target: Target,
        breakpoints: BTreeMap<PathBuf, Vec<usize>>,
    ) -> Session {
        let mut s = Session {
            conn,
            adapter,
            target,
            seq: 0,
            asked: HashMap::new(),
            caps: Value::Null,
            state: State::Starting,
            frames: Vec::new(),
            frame: 0,
            scopes: Vec::new(),
            variables: HashMap::new(),
            breakpoints,
            configured: false,
            exit: None,
            stderr: Vec::new(),
        };
        let arguments = json!({
            "clientID": "atomacode",
            "clientName": "AtomaCode",
            "adapterID": "atomacode",
            "linesStartAt1": true,
            "columnsStartAt1": true,
            "pathFormat": "path",
            "supportsVariableType": true,
            "supportsRunInTerminalRequest": false,
        });
        s.request("initialize", arguments, Asked::Initialize);
        s
    }

    fn request(&mut self, command: &str, arguments: Value, asked: Asked) {
        self.seq += 1;
        self.asked.insert(self.seq, asked);
        self.conn.send(json!({
            "seq": self.seq,
            "type": "request",
            "command": command,
            "arguments": arguments,
        }));
    }

    pub fn ended(&self) -> bool {
        matches!(self.state, State::Ended { .. })
    }

    /// The thread that is stopped, if the program is.
    fn thread(&self) -> Option<i64> {
        match self.state {
            State::Stopped { thread, .. } => Some(thread),
            _ => None,
        }
    }

    /// The file and 1-based line of the frame that is shown.
    pub fn place(&self) -> Option<(&Path, usize)> {
        let f = self.frames.get(self.frame)?;
        Some((f.path.as_deref()?, f.line))
    }

    /// Takes in what the adapter sent. Call once per frame.
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok(line) = self.conn.stderr.try_recv() {
            self.stderr.push(line);
            if self.stderr.len() > 5 {
                self.stderr.remove(0);
            }
        }
        while let Some(msg) = self.conn.try_recv() {
            match msg {
                Ok(m) => match m["type"].as_str() {
                    Some("response") => self.response(&m, &mut events),
                    Some("event") => self.event(&m, &mut events),
                    // The adapter asks the client for something (`runInTerminal`): it was
                    // told none of that is supported, and is told again.
                    Some("request") => {
                        self.seq += 1;
                        self.conn.send(json!({
                            "seq": self.seq,
                            "type": "response",
                            "request_seq": m["seq"],
                            "success": false,
                            "command": m["command"],
                            "message": "Atoma Code doesn't support this request.",
                        }));
                    }
                    _ => {}
                },
                Err(e) => events.push(Event::Failed(format!("The debugger sent bad data: {e}"))),
            }
        }
        if self.conn.is_closed() && !self.ended() {
            if self.state == State::Starting {
                let why = self.stderr.last().cloned().unwrap_or_default();
                let (program, _) = self.adapter.command();
                events.push(Event::Failed(
                    format!("{program} ended before the program started. {why}")
                        .trim()
                        .to_owned(),
                ));
            }
            self.end(&mut events);
        }
        events
    }

    fn end(&mut self, events: &mut Vec<Event>) {
        if !self.ended() {
            self.state = State::Ended { code: self.exit };
            self.clear();
            events.push(Event::Ended(self.exit));
        }
    }

    /// Forgets what was known about a stop: it is valid only while stopped.
    fn clear(&mut self) {
        self.frames.clear();
        self.scopes.clear();
        self.variables.clear();
        self.frame = 0;
    }

    fn response(&mut self, m: &Value, events: &mut Vec<Event>) {
        let Some(asked) = m["request_seq"]
            .as_i64()
            .and_then(|s| self.asked.remove(&s))
        else {
            return;
        };
        let body = &m["body"];
        if m["success"].as_bool() != Some(true) {
            // The long text is in `body.error.format`; `message` is a short code.
            let text = body["error"]["format"]
                .as_str()
                .or(m["message"].as_str())
                .unwrap_or("The debugger refused a request.")
                .to_owned();
            match asked {
                Asked::Initialize | Asked::Launch => {
                    events.push(Event::Failed(text));
                    let arguments = json!({"terminateDebuggee": true});
                    self.request("disconnect", arguments, Asked::Other);
                    self.end(events);
                }
                // The program did not move: it is still stopped, and its stack is asked for
                // again, since the request cleared it.
                Asked::Run(thread) => {
                    events.push(Event::Output(format!("{text}\n"), true));
                    if !self.ended() {
                        let reason = "stopped".to_owned();
                        self.state = State::Stopped { thread, reason };
                        self.ask_stack(thread);
                    }
                }
                // Variables of a scope that can't be read stay closed.
                Asked::Variables(_) | Asked::Scopes | Asked::Other => {}
                _ => events.push(Event::Output(format!("{text}\n"), true)),
            }
            return;
        }
        match asked {
            Asked::Initialize => {
                self.caps = body.clone();
                let launch = self.adapter.launch(&self.target);
                self.request("launch", launch, Asked::Launch);
            }
            Asked::Breakpoints(path) => {
                let lines = self.breakpoints.get(&path).cloned().unwrap_or_default();
                let answers = body["breakpoints"].as_array().cloned().unwrap_or_default();
                for (line, b) in lines.iter().zip(&answers) {
                    // One that is only pending (a library not loaded yet) says nothing.
                    if b["verified"].as_bool() == Some(false)
                        && let Some(why) = b["message"].as_str()
                    {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let text = format!("The breakpoint at {name}:{line} was not set: {why}\n");
                        events.push(Event::Output(text, true));
                    }
                }
            }
            Asked::Threads => {
                let first = body["threads"][0]["id"].as_i64();
                if let (Some(thread), State::Stopped { reason, .. }) = (first, &self.state) {
                    self.state = State::Stopped {
                        thread,
                        reason: reason.clone(),
                    };
                    self.ask_stack(thread);
                }
            }
            Asked::Stack => {
                let frames = body["stackFrames"].as_array().cloned().unwrap_or_default();
                let number = |v: &Value| v.as_u64().unwrap_or(1).max(1) as usize;
                self.frames = frames
                    .iter()
                    .map(|f| Frame {
                        id: f["id"].as_i64().unwrap_or(0),
                        name: f["name"].as_str().unwrap_or_default().to_owned(),
                        path: f["source"]["path"].as_str().map(PathBuf::from),
                        line: number(&f["line"]),
                        column: number(&f["column"]),
                    })
                    .collect();
                self.select_frame(0);
                events.push(Event::Stopped);
            }
            Asked::Scopes => {
                let scopes = body["scopes"].as_array().cloned().unwrap_or_default();
                self.scopes = scopes
                    .iter()
                    .map(|s| Scope {
                        name: s["name"].as_str().unwrap_or_default().to_owned(),
                        reference: s["variablesReference"].as_i64().unwrap_or(0),
                        expensive: s["expensive"].as_bool().unwrap_or(false),
                    })
                    .collect();
                let cheap: Vec<i64> = self
                    .scopes
                    .iter()
                    .filter(|s| !s.expensive)
                    .map(|s| s.reference)
                    .collect();
                for reference in cheap {
                    self.expand(reference);
                }
            }
            Asked::Variables(reference) => {
                let list = body["variables"].as_array().cloned().unwrap_or_default();
                let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
                let variables = list
                    .iter()
                    .map(|v| Variable {
                        name: text(&v["name"]),
                        value: text(&v["value"]),
                        kind: text(&v["type"]),
                        reference: v["variablesReference"].as_i64().unwrap_or(0),
                    })
                    .collect();
                self.variables.insert(reference, variables);
            }
            Asked::Evaluate => {
                let result = body["result"].as_str().unwrap_or_default();
                events.push(Event::Output(format!("{result}\n"), false));
            }
            Asked::Launch | Asked::Run(_) | Asked::Other => {}
        }
    }

    fn event(&mut self, m: &Value, events: &mut Vec<Event>) {
        let body = &m["body"];
        match m["event"].as_str().unwrap_or_default() {
            // The adapter can take breakpoints now; after them the program may run.
            "initialized" => {
                let files: Vec<PathBuf> = self.breakpoints.keys().cloned().collect();
                for path in files {
                    self.send_breakpoints(&path);
                }
                if self.caps["supportsConfigurationDoneRequest"].as_bool() == Some(true) {
                    self.request("configurationDone", json!({}), Asked::Other);
                }
                self.configured = true;
                if self.state == State::Starting {
                    self.state = State::Running;
                }
            }
            "stopped" => {
                self.clear();
                let mut reason = body["reason"].as_str().unwrap_or("stopped").to_owned();
                // What an exception said, or the adapter's own words.
                if let Some(more) = body["text"].as_str().or(body["description"].as_str())
                    && !more.is_empty()
                    && more != reason
                {
                    reason = format!("{reason}: {more}");
                }
                match body["threadId"].as_i64() {
                    Some(thread) => {
                        self.state = State::Stopped { thread, reason };
                        self.ask_stack(thread);
                    }
                    None => {
                        self.state = State::Stopped { thread: 0, reason };
                        self.request("threads", json!({}), Asked::Threads);
                    }
                }
            }
            "continued" if !self.ended() && self.state != State::Running => {
                self.state = State::Running;
                self.clear();
                events.push(Event::Resumed);
            }
            "output" => {
                let category = body["category"].as_str().unwrap_or("console");
                let text = body["output"].as_str().unwrap_or_default();
                if category != "telemetry" && !text.is_empty() {
                    events.push(Event::Output(text.to_owned(), category == "stderr"));
                }
            }
            "exited" => self.exit = body["exitCode"].as_i64(),
            "terminated" if !self.ended() => {
                self.request("disconnect", json!({}), Asked::Other);
                self.end(events);
            }
            _ => {}
        }
    }

    fn ask_stack(&mut self, thread: i64) {
        let arguments = json!({"threadId": thread, "startFrame": 0, "levels": 50});
        self.request("stackTrace", arguments, Asked::Stack);
    }

    fn send_breakpoints(&mut self, path: &Path) {
        let lines = self.breakpoints.get(path).cloned().unwrap_or_default();
        let arguments = json!({
            "source": {"path": path},
            "breakpoints": lines.iter().map(|l| json!({"line": l})).collect::<Vec<_>>(),
        });
        self.request(
            "setBreakpoints",
            arguments,
            Asked::Breakpoints(path.to_path_buf()),
        );
    }

    /// The breakpoints of `path` are now on these 1-based lines.
    pub fn set_breakpoints(&mut self, path: &Path, lines: Vec<usize>) {
        self.breakpoints.insert(path.to_path_buf(), lines);
        if self.configured && !self.ended() {
            self.send_breakpoints(path);
        }
    }

    /// Shows frame `i` of the call stack: asks for its scopes.
    pub fn select_frame(&mut self, i: usize) {
        let Some(f) = self.frames.get(i) else {
            return;
        };
        let id = f.id;
        self.frame = i;
        self.scopes.clear();
        self.variables.clear();
        self.request("scopes", json!({"frameId": id}), Asked::Scopes);
    }

    /// Fetches the variables under `reference` (a scope, or a variable with parts), once.
    pub fn expand(&mut self, reference: i64) {
        if reference > 0 && !self.variables.contains_key(&reference) && self.thread().is_some() {
            let arguments = json!({"variablesReference": reference});
            self.request("variables", arguments, Asked::Variables(reference));
        }
    }

    /// `continue`, `next`, `stepIn` or `stepOut` on the stopped thread.
    fn run(&mut self, command: &str) -> Vec<Event> {
        let Some(thread) = self.thread() else {
            return Vec::new();
        };
        self.request(command, json!({"threadId": thread}), Asked::Run(thread));
        self.state = State::Running;
        self.clear();
        vec![Event::Resumed]
    }

    pub fn resume(&mut self) -> Vec<Event> {
        self.run("continue")
    }

    pub fn step_over(&mut self) -> Vec<Event> {
        self.run("next")
    }

    pub fn step_in(&mut self) -> Vec<Event> {
        self.run("stepIn")
    }

    pub fn step_out(&mut self) -> Vec<Event> {
        self.run("stepOut")
    }

    /// Asks the running program to stop where it is.
    pub fn pause(&mut self) {
        if self.state == State::Running {
            // Thread 0 is "any" for the adapters that need a number here.
            self.request("pause", json!({"threadId": 0}), Asked::Other);
        }
    }

    /// Evaluates `expression` in the shown frame; the result arrives as output.
    pub fn evaluate(&mut self, expression: &str) {
        let mut arguments = json!({"expression": expression, "context": "repl"});
        if let Some(f) = self.frames.get(self.frame) {
            arguments["frameId"] = json!(f.id);
        }
        self.request("evaluate", arguments, Asked::Evaluate);
    }

    /// Ends the session and the program.
    pub fn stop(&mut self) {
        if !self.ended() {
            let arguments = json!({"terminateDebuggee": true});
            self.request("disconnect", arguments, Asked::Other);
        }
    }
}

/// The fake adapter is shared with the Debug tab's test.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rpc::{read_message, write_message};
    use std::io::{BufReader, PipeReader, PipeWriter};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// A fake debug adapter over OS pipes. It records what it is sent, stops the program at
    /// a breakpoint once it is configured, and ends it with code 3 on `continue`.
    fn fake_adapter(read: PipeReader, mut write: PipeWriter, seen: Arc<Mutex<Vec<Value>>>) {
        let mut r = BufReader::new(read);
        let mut seq = 1000;
        let mut launch_seq = Value::Null;
        let mut send = |write: &mut PipeWriter, mut v: Value| {
            seq += 1;
            v["seq"] = json!(seq);
            write_message(write, &v).unwrap();
        };
        let event = |name: &str, body: Value| json!({"type": "event", "event": name, "body": body});
        while let Ok(Some(msg)) = read_message(&mut r) {
            seen.lock().unwrap().push(msg.clone());
            if msg["type"] != "request" {
                continue;
            }
            let command = msg["command"].as_str().unwrap_or_default().to_owned();
            let args = &msg["arguments"];
            let answer = |body: Value| {
                json!({"type": "response", "request_seq": msg["seq"], "success": true,
                    "command": command, "body": body})
            };
            let main = "/work/main.py";
            match command.as_str() {
                "initialize" => {
                    send(
                        &mut write,
                        answer(json!({"supportsConfigurationDoneRequest": true})),
                    );
                    send(&mut write, event("initialized", json!({})));
                }
                // Answered after `configurationDone`, as the protocol allows.
                "launch" => launch_seq = msg["seq"].clone(),
                "setBreakpoints" => {
                    let asked = args["breakpoints"].as_array().cloned().unwrap_or_default();
                    let set: Vec<Value> = asked
                        .iter()
                        .map(|b| match b["line"].as_u64() {
                            Some(99) => json!({"verified": false, "message": "no code there"}),
                            line => json!({"verified": true, "line": line}),
                        })
                        .collect();
                    send(&mut write, answer(json!({"breakpoints": set})));
                }
                "configurationDone" => {
                    send(&mut write, answer(json!({})));
                    let launched = json!({"type": "response", "request_seq": launch_seq,
                        "success": true, "command": "launch"});
                    send(&mut write, launched);
                    // A request to the client, which it must refuse.
                    let ask = json!({"type": "request", "command": "runInTerminal",
                        "arguments": {"args": ["x"]}});
                    send(&mut write, ask);
                    let hello = json!({"category": "stdout", "output": "hello\n"});
                    send(&mut write, event("output", hello));
                    let noise = json!({"category": "telemetry", "output": "noise"});
                    send(&mut write, event("output", noise));
                    let stop = json!({"reason": "breakpoint", "threadId": 7});
                    send(&mut write, event("stopped", stop));
                }
                "stackTrace" => {
                    let frames = json!([
                        {"id": 1, "name": "inner", "source": {"path": main}, "line": 3, "column": 5},
                        {"id": 2, "name": "<module>", "source": {"path": main}, "line": 9, "column": 1},
                        {"id": 3, "name": "native", "line": 0, "column": 0}
                    ]);
                    send(
                        &mut write,
                        answer(json!({"stackFrames": frames, "totalFrames": 3})),
                    );
                }
                "scopes" => {
                    let frame = args["frameId"].as_i64().unwrap();
                    let scopes = json!([
                        {"name": "Locals", "variablesReference": 100 + frame, "expensive": false},
                        {"name": "Globals", "variablesReference": 200, "expensive": true}
                    ]);
                    send(&mut write, answer(json!({"scopes": scopes})));
                }
                "variables" => {
                    let variables = match args["variablesReference"].as_i64().unwrap() {
                        101 => json!([
                            {"name": "x", "value": "1", "type": "int", "variablesReference": 0},
                            {"name": "items", "value": "['a']", "type": "list", "variablesReference": 300}
                        ]),
                        102 => json!([{"name": "y", "value": "2", "variablesReference": 0}]),
                        300 => {
                            json!([{"name": "0", "value": "'a'", "type": "str", "variablesReference": 0}])
                        }
                        _ => json!([{"name": "g", "value": "0", "variablesReference": 0}]),
                    };
                    send(&mut write, answer(json!({"variables": variables})));
                }
                "next" => {
                    send(&mut write, answer(json!({})));
                    send(
                        &mut write,
                        event("stopped", json!({"reason": "step", "threadId": 7})),
                    );
                }
                "evaluate" => {
                    let result = format!("= {}", args["expression"].as_str().unwrap());
                    send(
                        &mut write,
                        answer(json!({"result": result, "variablesReference": 0})),
                    );
                }
                "stepIn" => {
                    let refused = json!({"type": "response", "request_seq": msg["seq"],
                        "success": false, "command": command, "message": "notStopped",
                        "body": {"error": {"id": 1, "format": "Nothing to step into."}}});
                    send(&mut write, refused);
                }
                "continue" => {
                    send(&mut write, answer(json!({"allThreadsContinued": true})));
                    send(&mut write, event("exited", json!({"exitCode": 3})));
                    send(&mut write, event("terminated", json!({})));
                }
                "disconnect" => {
                    send(&mut write, answer(json!({})));
                    break;
                }
                _ => send(&mut write, answer(json!({}))),
            }
        }
    }

    pub(crate) type Seen = Arc<Mutex<Vec<Value>>>;

    pub(crate) fn fake_session(breakpoints: BTreeMap<PathBuf, Vec<usize>>) -> (Session, Seen) {
        let (to_adapter_r, to_adapter_w) = std::io::pipe().unwrap();
        let (from_adapter_r, from_adapter_w) = std::io::pipe().unwrap();
        let seen: Seen = Arc::default();
        let theirs = seen.clone();
        std::thread::spawn(move || fake_adapter(to_adapter_r, from_adapter_w, theirs));
        let conn = Connection::over(from_adapter_r, to_adapter_w, None);
        let target = Target {
            program: "/work/main.py".into(),
            args: vec!["--fast".into()],
            cwd: "/work".into(),
            python: true,
            ..Default::default()
        };
        (
            Session::over(conn, Adapter::Debugpy, target, breakpoints),
            seen,
        )
    }

    /// Polls until `done`; fails after 10 s. Returns the events seen.
    fn until(s: &mut Session, done: impl FnMut(&Session, &[Event]) -> bool) -> Vec<Event> {
        until_for(s, 10, done)
    }

    fn until_for(
        s: &mut Session,
        seconds: u64,
        mut done: impl FnMut(&Session, &[Event]) -> bool,
    ) -> Vec<Event> {
        let end = Instant::now() + Duration::from_secs(seconds);
        let mut events = Vec::new();
        loop {
            events.extend(s.poll());
            if done(s, &events) {
                return events;
            }
            assert!(Instant::now() < end, "timed out: {events:?} {:?}", s.state);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_session_starts_stops_steps_and_ends() {
        let main = PathBuf::from("/work/main.py");
        let (mut s, seen) = fake_session(BTreeMap::from([(main.clone(), vec![3, 99])]));
        assert_eq!(s.state, State::Starting);
        // The stop arrives with its call stack and the top frame's cheap scopes filled in.
        let events = until(&mut s, |s, _| s.variables.contains_key(&101));
        assert_eq!(
            events,
            [
                Event::Output(
                    "The breakpoint at main.py:99 was not set: no code there\n".into(),
                    true
                ),
                Event::Output("hello\n".into(), false),
                Event::Stopped,
            ]
        );
        assert_eq!(
            s.state,
            State::Stopped {
                thread: 7,
                reason: "breakpoint".into()
            }
        );
        assert_eq!(s.place(), Some((main.as_path(), 3)));
        assert_eq!(s.frames.len(), 3);
        assert_eq!((s.frames[2].path.clone(), s.frames[2].line), (None, 1));
        let names: Vec<&str> = s.scopes.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Locals", "Globals"]);
        assert_eq!(s.variables[&101][1].kind, "list");
        assert!(!s.variables.contains_key(&200), "an expensive scope waits");

        // What was sent, in the protocol's order.
        let sent = |seen: &Seen| -> Vec<String> {
            let seen = seen.lock().unwrap();
            seen.iter()
                .map(|m| match m["type"].as_str() {
                    Some("request") => m["command"].as_str().unwrap().to_owned(),
                    _ => format!("answer to {}: {}", m["command"], m["success"]),
                })
                .collect()
        };
        assert_eq!(
            sent(&seen)[..8],
            [
                "initialize",
                "launch",
                "setBreakpoints",
                "configurationDone",
                "answer to \"runInTerminal\": false",
                "stackTrace",
                "scopes",
                "variables"
            ]
        );
        {
            let seen = seen.lock().unwrap();
            let launch = &seen[1]["arguments"];
            assert_eq!(launch["program"], "/work/main.py");
            assert_eq!(launch["args"], json!(["--fast"]));
            assert_eq!(launch["console"], "internalConsole");
            let lines = &seen[2]["arguments"];
            assert_eq!(lines["source"]["path"], "/work/main.py");
            assert_eq!(lines["breakpoints"], json!([{"line": 3}, {"line": 99}]));
        }

        // A variable with parts, and an expensive scope, are fetched when opened.
        s.expand(300);
        s.expand(200);
        until(&mut s, |s, _| s.variables.len() == 3);
        assert_eq!(s.variables[&300][0].value, "'a'");
        // Another frame has its own scopes.
        s.select_frame(1);
        until(&mut s, |s, _| s.variables.contains_key(&102));
        assert_eq!(s.place(), Some((main.as_path(), 9)));
        assert!(!s.variables.contains_key(&101));

        // An expression's value comes back as output.
        s.evaluate("x + 1");
        let events = until(&mut s, |_, e| !e.is_empty());
        assert_eq!(events, [Event::Output("= x + 1\n".into(), false)]);

        // A step: running, then stopped again with a fresh stack.
        assert_eq!(s.step_over(), [Event::Resumed]);
        assert_eq!(s.state, State::Running);
        assert!(s.frames.is_empty());
        let events = until(&mut s, |_, e| e.contains(&Event::Stopped));
        assert_eq!(events, [Event::Stopped]);
        assert!(matches!(&s.state, State::Stopped { reason, .. } if reason == "step"));
        // A refused step says why, and the program is still stopped where it was.
        assert_eq!(s.step_in(), [Event::Resumed]);
        let events = until(&mut s, |_, e| e.contains(&Event::Stopped));
        assert_eq!(
            events,
            [
                Event::Output("Nothing to step into.\n".into(), true),
                Event::Stopped
            ]
        );
        assert!(matches!(&s.state, State::Stopped { thread: 7, .. }));

        // A breakpoint changed while the session runs is sent at once.
        s.set_breakpoints(&main, vec![5]);
        until(&mut s, |_, _| {
            let seen = seen.lock().unwrap();
            let last = seen.iter().rfind(|m| m["command"] == "setBreakpoints");
            last.is_some_and(|m| m["arguments"]["breakpoints"] == json!([{"line": 5}]))
        });

        // `continue`: the program runs to its end, and its exit code is kept.
        assert_eq!(s.resume(), [Event::Resumed]);
        let events = until(&mut s, |s, _| s.ended());
        assert_eq!(events, [Event::Ended(Some(3))]);
        assert_eq!(s.state, State::Ended { code: Some(3) }); // Nothing more is sent to an ended session.
        assert!(s.resume().is_empty());
    }

    #[test]
    fn an_adapter_that_ends_at_once_fails_the_session() {
        let (to_adapter_r, to_adapter_w) = std::io::pipe().unwrap();
        let (from_adapter_r, from_adapter_w) = std::io::pipe().unwrap();
        drop((to_adapter_r, from_adapter_w));
        let conn = Connection::over(from_adapter_r, to_adapter_w, None);
        let mut s = Session::over(conn, Adapter::Gdb, Target::default(), BTreeMap::new());
        let events = until(&mut s, |s, _| s.ended());
        assert_eq!(
            events,
            [
                Event::Failed("gdb ended before the program started.".into()),
                Event::Ended(None)
            ]
        );
    }

    #[test]
    fn each_adapter_gets_its_own_launch_arguments() {
        let t = Target {
            program: "/p/app".into(),
            args: vec!["a".into()],
            cwd: "/p".into(),
            env: BTreeMap::from([("K".to_owned(), "v".to_owned())]),
            python: false,
        };
        let lldb = Adapter::LldbDap.launch(&t);
        assert_eq!(lldb["env"], json!({"K": "v"}));
        assert!(lldb.get("console").is_none());
        // gdb replaces the whole environment: AtomaCode's own goes along.
        let gdb = Adapter::Gdb.launch(&t);
        assert_eq!(gdb["env"]["K"], "v");
        assert!(gdb["env"].as_object().unwrap().len() > 1);
        let bare = Target {
            env: BTreeMap::new(),
            ..t.clone()
        };
        assert!(Adapter::Gdb.launch(&bare).get("env").is_none());
        let py = Adapter::Debugpy.launch(&t);
        assert_eq!(py["redirectOutput"], true);
        assert_eq!(Adapter::Gdb.command(), ("gdb", &["--interpreter=dap"][..]));
        // debugpy runs in the Python F5 and Test choose, `py` among them.
        let debugpy = Adapter::Debugpy.command();
        assert_eq!(
            debugpy,
            (crate::tasks::python(), &["-m", "debugpy.adapter"][..])
        );
    }

    /// A real session with debugpy, the Python debug adapter: a breakpoint, the call stack,
    /// variables, a step, an expression, and the program's end with its exit code.
    #[test]
    #[ignore = "needs a Python with debugpy: set ATOMACODE_TEST_DEBUGPY to that python"]
    fn debugs_a_real_python_script() {
        let python = std::env::var("ATOMACODE_TEST_DEBUGPY").expect("ATOMACODE_TEST_DEBUGPY");
        let dir = std::env::temp_dir().join(format!("atomacode-dap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let main = dir.join("main.py");
        let script = "def inner(n):\n    total = n * 2\n    return total\n\nitems = ['a', 'b']\nprint('before')\nvalue = inner(21)\nprint('value', value)\nraise SystemExit(3)\n";
        std::fs::write(&main, script).unwrap();
        let target = Target {
            program: main.clone(),
            cwd: dir.clone(),
            python: true,
            ..Default::default()
        };
        let breakpoints = BTreeMap::from([(main.clone(), vec![2])]);
        let args = ["-m", "debugpy.adapter"];
        let mut s =
            Session::start_command(&python, &args, Adapter::Debugpy, target, breakpoints, None)
                .unwrap();
        let mut output = String::new();
        let mut note = |events: Vec<Event>| {
            for e in events {
                match e {
                    Event::Output(t, _) => output.push_str(&t),
                    Event::Failed(why) => panic!("failed: {why}"),
                    _ => {}
                }
            }
        };
        // The local variables of the shown frame, by name.
        let local = |s: &Session, name: &str| -> Option<Variable> {
            let scope = s.scopes.iter().find(|sc| !sc.expensive)?;
            let list = s.variables.get(&scope.reference)?;
            list.iter().find(|v| v.name == name).cloned()
        };
        // It stops at the breakpoint in `inner`, called from the module.
        note(until_for(&mut s, 60, |s, _| local(s, "n").is_some()));
        let same = |a: &Path, b: &Path| {
            a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        };
        let (path, line) = s.place().expect("a place");
        assert!(same(path, &main), "{path:?}");
        assert_eq!(line, 2);
        println!(
            "stopped: {:?}\nframes: {:?}\nscopes: {:?}",
            s.state, s.frames, s.scopes
        );
        assert_eq!(s.frames[0].name, "inner");
        assert!(s.frames.len() >= 2);
        assert_eq!(local(&s, "n").unwrap().value, "21");
        assert!(
            matches!(&s.state, State::Stopped { reason, .. } if reason.starts_with("breakpoint"))
        );

        // A step over the assignment: line 3, and `total` exists.
        assert_eq!(s.step_over(), [Event::Resumed]);
        note(until_for(&mut s, 30, |s, _| local(s, "total").is_some()));
        assert_eq!(s.place().unwrap().1, 3);
        assert_eq!(local(&s, "total").unwrap().value, "42");

        // An expression in that frame.
        s.evaluate("n + total");
        note(until_for(&mut s, 30, |_, e| {
            e.iter()
                .any(|e| matches!(e, Event::Output(t, _) if t.trim() == "63"))
        }));

        // The caller's frame has the module's variables; a list opens to its items.
        s.select_frame(1);
        note(until_for(&mut s, 30, |s, _| local(s, "items").is_some()));
        let items = local(&s, "items").unwrap();
        assert!(items.reference > 0, "{items:?}");
        s.expand(items.reference);
        note(until_for(&mut s, 30, |s, _| {
            s.variables.contains_key(&items.reference)
        }));
        let parts = &s.variables[&items.reference];
        assert!(parts.iter().any(|v| v.value == "'a'"), "{parts:?}");

        // Run on: the program prints, and ends with its exit code.
        assert_eq!(s.resume(), [Event::Resumed]);
        let events = until_for(&mut s, 30, |s, _| s.ended());
        let code = events.iter().find_map(|e| match e {
            Event::Ended(c) => Some(*c),
            _ => None,
        });
        note(events);
        println!("output: {output:?}");
        assert!(output.contains("before"), "{output:?}");
        assert!(output.contains("value 42"), "{output:?}");
        assert_eq!(code, Some(Some(3)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
