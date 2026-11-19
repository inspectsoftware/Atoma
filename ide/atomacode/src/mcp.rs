//! AtomaCode as an MCP server (ADR 0017): a hand-written subset of MCP, newline-delimited
//! JSON-RPC, with the editor's tools (`get_diagnostics`, `get_open_editors`, `get_selection`,
//! `reveal`) and the agent window's (ADR 0026: threads, to-dos, `show_visual`).
//!
//! The app listens on loopback with a fresh random token per agent session. Each agent gets
//! `atomacode --mcp-stdio` as a stdio MCP server in `session/new`; that bridge process sends
//! the token, then pumps bytes both ways. A tool call reaches the UI thread as a [`Query`] and
//! is answered on the next frame, so nothing is computed per frame. Without a window to reach
//! (no env, or nothing listening), the bridge answers by itself: the handshake and tool list
//! work, and calls say no window is connected (the installer smoke test uses this).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

pub const PORT_ENV: &str = "ATOMACODE_MCP_PORT";
pub const TOKEN_ENV: &str = "ATOMACODE_MCP_TOKEN";
/// MCP protocol versions this server speaks, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// One tool call for the app to answer.
pub struct Query {
    /// The session token the call came with: which agent session asks.
    pub caller: String,
    pub tool: String,
    pub args: Value,
    pub reply: Sender<Result<String, String>>,
}

/// Where tool calls go.
pub trait Source {
    fn call(&self, tool: &str, args: &Value) -> Result<String, String>;
}

/// A tool answer that starts with this is a PNG, base64, then a line break and a caption.
pub const IMAGE_PREFIX: &str = "data:image/png;base64,";

/// The tools, as `tools/list` returns them.
pub fn tools() -> Value {
    let path = json!({"type": "string", "description": "A file path, absolute or relative to the open folder"});
    json!([
        {
            "name": "get_diagnostics",
            "description": "Errors and warnings from Atoma Code's language servers (luau-lsp and others), as path:line:col: severity message. Optionally for one file.",
            "inputSchema": {"type": "object", "properties": {"path": path}}
        },
        {
            "name": "get_open_editors",
            "description": "The files open in Atoma Code's editor tabs: which one is active and which have unsaved changes.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "get_selection",
            "description": "The text selected in Atoma Code's active editor, with its file and 1-based lines.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "threads_list",
            "description": "The agent threads of the folder open in Atoma Code: id, title, agent, state (Working, Needs you, Done, Stopped with an error, Idle, Earlier), and who started each.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "thread_create",
            "description": "Start a new agent thread in Atoma Code with a first message; it runs in the background. Returns its id. In a hub, this gives a worker its part.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "The first message"},
                    "title": {"type": "string"},
                    "agent": {"type": "string", "description": "An agent id from Atoma Code's [agents] settings; the caller's own agent if left out"}
                },
                "required": ["prompt"]
            }
        },
        {
            "name": "thread_read",
            "description": "A thread's conversation as Markdown, newest last (the last 40,000 characters).",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}
        },
        {
            "name": "thread_send",
            "description": "Send a message to a thread; it waits for a running turn to end.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}, "message": {"type": "string"}},
                "required": ["id", "message"]
            }
        },
        {
            "name": "todo_add",
            "description": "Add a to-do to Atoma Code's Board for this folder.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
        },
        {
            "name": "show_visual",
            "description": "Show a card in the user's conversation with you: Markdown (tables, checklists, code) and, optionally, choices the user can click to answer you.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {"type": "string"},
                    "markdown": {"type": "string"},
                    "choices": {"type": "array", "items": {"type": "string"}, "maxItems": 8}
                },
                "required": ["markdown"]
            }
        },
        {
            "name": "browser_open",
            "description": "Open an address in Atoma Code's browser, in the agent window (its own profile: none of the user's logins). For previews: localhost:3000 and the like.",
            "inputSchema": {"type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]}
        },
        {
            "name": "browser_read",
            "description": "The browser's page: address, title and text (up to 40,000 characters), as JSON.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "browser_click",
            "description": "Click the first element of the browser's page a CSS selector matches.",
            "inputSchema": {"type": "object", "properties": {"selector": {"type": "string"}}, "required": ["selector"]}
        },
        {
            "name": "browser_type",
            "description": "Type text into the first field of the browser's page a CSS selector matches.",
            "inputSchema": {
                "type": "object",
                "properties": {"selector": {"type": "string"}, "text": {"type": "string"}},
                "required": ["selector", "text"]
            }
        },
        {
            "name": "browser_run",
            "description": "Run JavaScript in the browser's page and get its value back as text.",
            "inputSchema": {"type": "object", "properties": {"script": {"type": "string"}}, "required": ["script"]}
        },
        {
            "name": "computer_screenshot",
            "description": "A picture of the user's screen (computer use; only when the user turned it on for this thread in Atoma Code). Coordinates for the other computer_ tools are in this picture's pixels.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "computer_click",
            "description": "Click on the user's screen at x, y of the last computer_screenshot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": {"type": "integer"}, "y": {"type": "integer"},
                    "button": {"type": "string", "enum": ["left", "right"]},
                    "double": {"type": "boolean"}
                },
                "required": ["x", "y"]
            }
        },
        {
            "name": "computer_type",
            "description": "Type text where the user's keyboard focus is.",
            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
        },
        {
            "name": "computer_key",
            "description": "Press keys together, such as \"ctrl+s\", \"enter\" or \"alt+tab\".",
            "inputSchema": {"type": "object", "properties": {"keys": {"type": "string"}}, "required": ["keys"]}
        },
        {
            "name": "computer_scroll",
            "description": "Scroll at x, y of the last computer_screenshot: positive amount up, negative down, in wheel notches.",
            "inputSchema": {
                "type": "object",
                "properties": {"x": {"type": "integer"}, "y": {"type": "integer"}, "amount": {"type": "integer"}},
                "required": ["x", "y", "amount"]
            }
        },
        {
            "name": "reveal",
            "description": "Open a file of the folder in Atoma Code's editor, at a 1-based line.",
            "inputSchema": {
                "type": "object",
                "properties": {"path": path, "line": {"type": "integer", "minimum": 1}},
                "required": ["path"]
            }
        }
    ])
}

/// Answers one JSON-RPC message; `None` for a notification.
pub fn handle(msg: &Value, source: &dyn Source) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let want = params["protocolVersion"].as_str().unwrap_or("");
            let version = VERSIONS
                .iter()
                .find(|v| **v == want)
                .unwrap_or(&VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "atomacode", "version": env!("CARGO_PKG_VERSION")}
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (text, is_error) = match source.call(name, &args) {
                Ok(t) => (t, false),
                Err(e) => (e, true),
            };
            // A picture (computer use, ADR 0026) goes as MCP image content.
            if let Some(rest) = text.strip_prefix(IMAGE_PREFIX).filter(|_| !is_error) {
                let (data, caption) = rest.split_once('\n').unwrap_or((rest, ""));
                return Some(json!({"jsonrpc": "2.0", "id": id?, "result": {"content": [
                    {"type": "image", "data": data, "mimeType": "image/png"},
                    {"type": "text", "text": caption}
                ], "isError": false}}));
            }
            Ok(json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
        }
        _ if id.is_none() => return None,
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    let id = id?;
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

/// Serves MCP over newline-delimited JSON until the input ends.
pub fn serve(read: impl Read, mut write: impl Write, source: &dyn Source) {
    for line in BufReader::new(read).lines() {
        let Ok(line) = line else { break };
        // Some writers (.NET's process stdin) start the stream with a UTF-8 BOM.
        let line = line.trim_start_matches('\u{feff}');
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(msg) => handle(&msg, source),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": format!("Parse error: {e}")}
            })),
        };
        if let Some(r) = reply
            && writeln!(write, "{r}").and_then(|()| write.flush()).is_err()
        {
            break;
        }
    }
}

/// A random 256-bit token, hex, for other servers of the app (remote access, ADR 0026).
pub fn new_token() -> String {
    token()
}

/// A random 256-bit token, hex.
fn token() -> String {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).expect("the OS random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What an agent session needs to reach the server: the bridge command and its env.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub command: PathBuf,
    pub port: u16,
    pub token: String,
}

/// The app's listener, shared with the agent panel to mint session tokens.
#[derive(Clone)]
pub struct Handle {
    port: u16,
    tokens: Arc<Mutex<Vec<String>>>,
}

impl Handle {
    /// A fresh token for one agent session, and the bridge to run.
    pub fn link(&self) -> Option<Link> {
        let command = std::env::current_exe().ok()?;
        let t = token();
        self.tokens.lock().ok()?.push(t.clone());
        Some(Link {
            command,
            port: self.port,
            token: t,
        })
    }
}

/// The in-app server: accepts bridges that present a known token.
pub struct Server {
    pub handle: Handle,
    queries: Receiver<Query>,
}

impl Server {
    pub fn start(ctx: Option<egui::Context>) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let (tx, queries) = channel();
        let known = tokens.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming().flatten() {
                let (known, tx, ctx) = (known.clone(), tx.clone(), ctx.clone());
                std::thread::spawn(move || connection(conn, &known, tx, ctx));
            }
        });
        Ok(Server {
            handle: Handle { port, tokens },
            queries,
        })
    }

    /// Tool calls waiting for an answer.
    pub fn queries(&self) -> impl Iterator<Item = Query> + '_ {
        self.queries.try_iter()
    }
}

fn connection(
    conn: TcpStream,
    known: &Mutex<Vec<String>>,
    tx: Sender<Query>,
    ctx: Option<egui::Context>,
) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(read) = conn.try_clone() else { return };
    let mut read = BufReader::new(read);
    let mut first = String::new();
    if read.read_line(&mut first).is_err() {
        return;
    }
    let ok = known
        .lock()
        .is_ok_and(|k| k.iter().any(|t| t.as_str() == first.trim()));
    if !ok {
        return;
    }
    let _ = conn.set_read_timeout(None);
    let caller = first.trim().to_owned();
    serve(read, conn, &App { tx, ctx, caller });
}

/// Tool calls answered by the UI thread.
struct App {
    tx: Sender<Query>,
    ctx: Option<egui::Context>,
    caller: String,
}

impl Source for App {
    fn call(&self, tool: &str, args: &Value) -> Result<String, String> {
        let (reply, answer) = channel();
        self.tx
            .send(Query {
                caller: self.caller.clone(),
                tool: tool.to_owned(),
                args: args.clone(),
                reply,
            })
            .map_err(|_| "Atoma Code is closing".to_owned())?;
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
        answer
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| "Atoma Code didn't answer in time".to_owned())?
    }
}

/// No window to ask.
struct Offline;

impl Source for Offline {
    fn call(&self, _: &str, _: &Value) -> Result<String, String> {
        Err("No Atoma Code window is connected to this MCP server.".into())
    }
}

/// `atomacode --mcp-stdio`: the bridge an agent runs as its MCP server.
pub fn bridge() {
    let port = std::env::var(PORT_ENV)
        .ok()
        .and_then(|p| p.parse::<u16>().ok());
    let token = std::env::var(TOKEN_ENV).ok();
    let conn = port.zip(token).and_then(|(port, token)| {
        let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
        writeln!(s, "{token}").ok()?;
        Some(s)
    });
    let Some(conn) = conn else {
        serve(std::io::stdin().lock(), std::io::stdout().lock(), &Offline);
        return;
    };
    let Ok(mut back) = conn.try_clone() else {
        return;
    };
    let out = std::thread::spawn(move || {
        let _ = std::io::copy(&mut back, &mut std::io::stdout());
    });
    let mut to = conn;
    let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to);
    let _ = to.shutdown(std::net::Shutdown::Write);
    let _ = out.join();
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;
    impl Source for Echo {
        fn call(&self, tool: &str, args: &Value) -> Result<String, String> {
            match tool {
                "get_diagnostics" => Ok(format!("diags {args}")),
                _ => Err(format!("no {tool}")),
            }
        }
    }

    #[test]
    fn handshake_list_and_calls() {
        let input = [
            // A BOM before the first message is tolerated.
            "\u{feff}{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-03-26\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"1\"}}}",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_diagnostics","arguments":{"path":"a.luau"}}}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope"}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"resources/list"}"#,
            "not json",
        ]
        .join("\n");
        let mut out = Vec::new();
        serve(input.as_bytes(), &mut out, &Echo);
        let replies: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 6, "the notification gets no reply");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "atomacode");
        let names: Vec<&str> = replies[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "get_diagnostics",
                "get_open_editors",
                "get_selection",
                "threads_list",
                "thread_create",
                "thread_read",
                "thread_send",
                "todo_add",
                "show_visual",
                "browser_open",
                "browser_read",
                "browser_click",
                "browser_type",
                "browser_run",
                "computer_screenshot",
                "computer_click",
                "computer_type",
                "computer_key",
                "computer_scroll",
                "reveal"
            ]
        );
        assert_eq!(replies[2]["result"]["isError"], false);
        assert_eq!(
            replies[2]["result"]["content"][0]["text"],
            r#"diags {"path":"a.luau"}"#
        );
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[4]["error"]["code"], -32601);
        assert_eq!(replies[5]["error"]["code"], -32700);
    }

    /// A bridge with the right token reaches the app's answers; a wrong token is dropped.
    #[test]
    fn the_server_needs_the_session_token() {
        let server = Server::start(None).unwrap();
        let link = server.handle.link().unwrap();
        let ask = |token: &str| -> Option<String> {
            let mut s = TcpStream::connect(("127.0.0.1", link.port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            writeln!(s, "{token}").unwrap();
            writeln!(
                s,
                r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"get_open_editors"}}}}"#
            )
            .unwrap();
            let mut line = String::new();
            BufReader::new(s).read_line(&mut line).ok()?;
            (!line.is_empty()).then_some(line)
        };
        // Answer the one query the right token makes, from "the UI thread".
        let answerer = std::thread::spawn(move || {
            for _ in 0..200 {
                if let Some(q) = server.queries().next() {
                    assert_eq!(q.tool, "get_open_editors");
                    q.reply.send(Ok("a.luau (active)".into())).unwrap();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("no query arrived");
        });
        assert!(ask("wrong").is_none());
        let reply: Value = serde_json::from_str(&ask(&link.token).unwrap()).unwrap();
        assert_eq!(reply["result"]["content"][0]["text"], "a.luau (active)");
        answerer.join().unwrap();
        assert_eq!(link.token.len(), 64);
    }
}
