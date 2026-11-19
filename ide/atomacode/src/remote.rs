//! Remote access (ADR 0026; the owner approved a network server on 2026-11-19): while the
//! user has it on, another device on the same network opens a page that lists the open
//! folder's threads, answers their questions and sends them messages.
//!
//! Off by default. It listens on every interface at a port the system picks, and every
//! request must carry a fresh 256-bit token (in the page's address, then as a header). The
//! page and its API are plain HTTP: anyone who can read the network can read the token, so
//! it is for a network the user trusts. A request reaches the UI thread as a [`Request`]
//! and is answered on the next frame, as MCP's tool calls are.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::Value;

/// The biggest request body taken.
const BODY_MAX: usize = 64 * 1024;

/// One API call for the UI thread: `state`, `answer` or `send`, with its JSON body.
pub struct Request {
    pub what: String,
    pub body: Value,
    pub reply: Sender<Result<Value, String>>,
}

pub struct Server {
    pub port: u16,
    pub token: String,
    requests: Receiver<Request>,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the accept loop so it sees the stop.
        let _ = TcpStream::connect_timeout(
            &([127, 0, 0, 1], self.port).into(),
            Duration::from_millis(200),
        );
    }
}

/// This computer's address on the network, as other devices reach it: the one a route to
/// the internet would leave from (no packet is sent).
pub fn lan_ip() -> Option<std::net::IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip())
}

/// Bytes compared in a time that doesn't depend on where they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

impl Server {
    pub fn start(ctx: Option<egui::Context>) -> std::io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", 0))?;
        let port = listener.local_addr()?.port();
        let token = crate::mcp::new_token();
        let (tx, requests) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (t, s) = (token.clone(), stop.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                if s.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (tx, ctx, t) = (tx.clone(), ctx.clone(), t.clone());
                std::thread::spawn(move || {
                    let _ = serve(conn, &t, &tx, ctx.as_ref());
                });
            }
        });
        Ok(Server {
            port,
            token,
            requests,
            stop,
        })
    }

    /// The address to open on the other device.
    pub fn url(&self) -> String {
        let host = lan_ip().map_or_else(|| "this-computer".to_owned(), |ip| ip.to_string());
        format!("http://{host}:{}/#{}", self.port, self.token)
    }

    pub fn requests(&self) -> impl Iterator<Item = Request> + '_ {
        self.requests.try_iter()
    }
}

fn respond(mut conn: &TcpStream, status: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    write!(
        conn,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'self' 'unsafe-inline'\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    conn.write_all(body)
}

/// One HTTP request: the page needs no token (it holds none; the address's `#` part, which
/// browsers never send, does), the API does.
fn serve(
    conn: TcpStream,
    token: &str,
    tx: &Sender<Request>,
    ctx: Option<&egui::Context>,
) -> std::io::Result<()> {
    conn.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(conn.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (mut len, mut auth) = (0usize, String::new());
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        let (k, v) = h.split_once(':').unwrap_or((&h, ""));
        match k.trim().to_ascii_lowercase().as_str() {
            "content-length" => len = v.trim().parse().unwrap_or(0),
            "authorization" => auth = v.trim().trim_start_matches("Bearer ").to_owned(),
            _ => {}
        }
    }
    if method == "GET" && (path == "/" || path == "/index.html") {
        return respond(&conn, "200 OK", "text/html; charset=utf-8", PAGE.as_bytes());
    }
    let Some(what) = path.strip_prefix("/api/") else {
        return respond(&conn, "404 Not Found", "text/plain", b"Not found");
    };
    if !same(auth.as_bytes(), token.as_bytes()) {
        return respond(
            &conn,
            "401 Unauthorized",
            "text/plain",
            b"Wrong or missing token",
        );
    }
    if len > BODY_MAX {
        return respond(&conn, "413 Payload Too Large", "text/plain", b"Too big");
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let body: Value = if body.is_empty() {
        Value::Null
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(_) => return respond(&conn, "400 Bad Request", "text/plain", b"Not JSON"),
        }
    };
    let (reply, answer) = channel();
    let what = what.to_owned();
    if tx.send(Request { what, body, reply }).is_err() {
        return respond(&conn, "503 Service Unavailable", "text/plain", b"Closing");
    }
    if let Some(c) = ctx {
        c.request_repaint();
    }
    match answer.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(v)) => respond(
            &conn,
            "200 OK",
            "application/json",
            v.to_string().as_bytes(),
        ),
        Ok(Err(e)) => respond(&conn, "400 Bad Request", "text/plain", e.as_bytes()),
        Err(_) => respond(&conn, "504 Gateway Timeout", "text/plain", b"No answer"),
    }
}

/// The page another device opens: the threads, their questions, a message field.
const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Atoma Code</title><style>
body{font:15px system-ui,sans-serif;margin:0;background:#141416;color:#e8e6e3}
header{padding:14px 16px;font-weight:600;border-bottom:1px solid #2a2a2e}
.t{padding:12px 16px;border-bottom:1px solid #222}
.s{color:#9a9a9f;font-size:13px}.a{color:#c8c6c3;margin:6px 0}
button{font:inherit;background:#26262b;color:#e8e6e3;border:1px solid #3a3a40;padding:6px 10px;margin:4px 4px 0 0}
button.p{background:#e8e6e3;color:#141416}input{font:inherit;width:70%;background:#0e0e10;color:#e8e6e3;border:1px solid #3a3a40;padding:6px}
.q{border-left:3px solid #d9a441;padding-left:8px;margin-top:8px}.err{color:#e5695e;padding:16px}
</style></head><body><header>Atoma Code</header><div id="list"></div><script>
const token=location.hash.slice(1);
async function api(w,b){const r=await fetch('/api/'+w,{method:'POST',headers:{'Authorization':'Bearer '+token,'Content-Type':'application/json'},body:JSON.stringify(b||{})});if(!r.ok)throw new Error(await r.text());return r.json();}
function el(t,c,x){const e=document.createElement(t);if(c)e.className=c;if(x!=null)e.textContent=x;return e;}
async function load(){let s;try{s=await api('state');}catch(e){document.getElementById('list').replaceChildren(el('div','err',e.message));return;}
const l=document.getElementById('list');const kids=[];
if(!s.threads.length)kids.push(el('div','t','No threads in '+(s.folder||'this folder')+'.'));
for(const t of s.threads){const d=el('div','t');d.append(el('div',null,t.title),el('div','s',t.agent+' · '+t.state));
if(t.answer)d.append(el('div','a',t.answer));
if(t.question){const q=el('div','q');q.append(el('div',null,t.question.title));for(const o of t.question.options){const b=el('button','p',o.name);b.onclick=async()=>{await api('answer',{thread:t.id,item:t.question.item,option:o.id});load();};q.append(b);}d.append(q);}
if(t.live){const f=el('div');const i=el('input');i.placeholder='Message';const b=el('button',null,'Send');b.onclick=async()=>{if(!i.value)return;await api('send',{thread:t.id,message:i.value});i.value='';load();};f.append(i,b);d.append(f);}
kids.push(d);}
if(document.activeElement.tagName!=='INPUT')l.replaceChildren(...kids);}
load();setInterval(load,3000);
</script></body></html>"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn get(port: u16, req: &str) -> String {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    }

    #[test]
    fn the_api_needs_the_token() {
        let s = Server::start(None).unwrap();
        assert!(get(s.port, "GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200"));
        let no = get(
            s.port,
            "POST /api/state HTTP/1.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(no.starts_with("HTTP/1.1 401"), "{no}");
        let bad = get(
            s.port,
            "POST /api/state HTTP/1.1\r\nAuthorization: Bearer nope\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(bad.starts_with("HTTP/1.1 401"));
        // With the token it reaches the UI thread, which answers here.
        let port = s.port;
        let req = format!(
            "POST /api/state HTTP/1.1\r\nAuthorization: Bearer {}\r\nContent-Length: 0\r\n\r\n",
            s.token
        );
        let client = std::thread::spawn(move || get(port, &req));
        let r = loop {
            if let Some(r) = s.requests().next() {
                break r;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(r.what, "state");
        let _ = r.reply.send(Ok(serde_json::json!({"threads": []})));
        let ok = client.join().unwrap();
        assert!(
            ok.starts_with("HTTP/1.1 200") && ok.ends_with(r#"{"threads":[]}"#),
            "{ok}"
        );
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"ab", b"abc"));
    }
}
