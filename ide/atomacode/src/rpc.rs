//! `Content-Length` framed JSON messages over a child's stdio (ADR 0009 decision 5): the
//! transport the LSP client (M6) and DAP (M12) share. The JSON-RPC envelope belongs to the
//! LSP client; DAP's differs.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the LSP client (roadmap M6) and DAP (M12)")
)]

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::Value;

use crate::proc::{self, Proc};

/// The largest message accepted (a bad header must not allocate gigabytes).
pub const MAX_MESSAGE: usize = 64 << 20;

fn invalid(e: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

/// Writes one framed message and flushes.
pub fn write_message(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

/// Reads one framed message: headers up to an empty line (only `Content-Length` is used,
/// any case), then exactly that many bytes of JSON. `Ok(None)` at a clean end of input.
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut len = None;
    let mut line = String::new();
    let mut started = false;
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return if started {
                Err(io::ErrorKind::UnexpectedEof.into())
            } else {
                Ok(None)
            };
        }
        started = true;
        let header = line.trim_end_matches(['\r', '\n']);
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            len = Some(value.trim().parse::<usize>().map_err(invalid)?);
        }
    }
    let len = len.ok_or_else(|| invalid("a message without Content-Length"))?;
    if len > MAX_MESSAGE {
        return Err(invalid(format!("a {len}-byte message is over the limit")));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    serde_json::from_slice(&body).map(Some).map_err(invalid)
}

/// A child process spoken to in framed messages. Reading and writing each have their own
/// thread; incoming messages wait in a channel, and each one wakes the UI.
pub struct Connection {
    /// `None` for a connection over plain streams (tests).
    proc: Option<Proc>,
    out: Option<Sender<Value>>,
    writer: Option<JoinHandle<()>>,
    inbox: Receiver<Result<Value, String>>,
    /// Set by the reader thread when the other side's output ends.
    closed: Arc<AtomicBool>,
    /// The child's stderr, line by line (for its Output channel).
    pub stderr: Receiver<String>,
}

impl Connection {
    /// Starts `cmd` (from [`proc::command`]) with piped stdio.
    pub fn start(mut cmd: Command, ctx: Option<egui::Context>) -> io::Result<Connection> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut proc = Proc::spawn(cmd)?;
        let child = proc.child();
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(io::Error::other("the child's pipes are missing"));
        };
        let mut c = Connection::over(stdout, stdin, ctx.clone());
        c.stderr = proc::lines(stderr, ctx);
        c.proc = Some(proc);
        Ok(c)
    }

    /// A connection over any reader and writer, with no process and no stderr.
    pub fn over(
        read: impl Read + Send + 'static,
        mut write: impl Write + Send + 'static,
        ctx: Option<egui::Context>,
    ) -> Connection {
        let (out, outgoing) = channel::<Value>();
        let writer = std::thread::spawn(move || {
            for msg in outgoing {
                if write_message(&mut write, &msg).is_err() {
                    break;
                }
            }
            // Dropping the writer here closes it: a child sees EOF.
        });
        let (tx, inbox) = channel();
        let closed = Arc::new(AtomicBool::new(false));
        let reader_closed = closed.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(read);
            loop {
                let msg = match read_message(&mut r) {
                    Ok(Some(v)) => Ok(v),
                    Ok(None) => break,
                    Err(e) => Err(e.to_string()),
                };
                let stop = msg.is_err();
                if tx.send(msg).is_err() || stop {
                    break;
                }
                if let Some(ctx) = &ctx {
                    ctx.request_repaint();
                }
            }
            reader_closed.store(true, Ordering::SeqCst);
            if let Some(ctx) = &ctx {
                ctx.request_repaint();
            }
        });
        let (_, stderr) = channel();
        Connection {
            proc: None,
            out: Some(out),
            writer: Some(writer),
            inbox,
            closed,
            stderr,
        }
    }

    /// The other side's output has ended (it exited or closed it), and every message it
    /// sent has been read.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// The child's exit status, if it has exited.
    pub fn exit_status(&mut self) -> Option<std::process::ExitStatus> {
        self.proc.as_mut()?.child().try_wait().ok().flatten()
    }

    /// Queues a message for the child. `false` once the child's stdin is gone.
    pub fn send(&self, msg: Value) -> bool {
        self.out.as_ref().is_some_and(|o| o.send(msg).is_ok())
    }

    /// The next message from the child, if one arrived; `Some(Err)` for a framing error,
    /// after which nothing more comes.
    pub fn try_recv(&self) -> Option<Result<Value, String>> {
        self.inbox.try_recv().ok()
    }

    /// Waits up to `timeout` for the next message. `None` on timeout or end of output.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Result<Value, String>> {
        self.inbox.recv_timeout(timeout).ok()
    }

    /// Closes the child's stdin after the queued messages are written, gives it `grace` to
    /// exit, then kills its tree.
    pub fn stop(mut self, grace: Duration) {
        self.out = None;
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        if let Some(p) = self.proc.take() {
            p.stop(grace);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn frames_round_trip_and_bad_frames_are_errors() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"id": 1, "text": "é😀"})).unwrap();
        write_message(&mut buf, &json!([1, 2])).unwrap();
        let mut r = Cursor::new(buf);
        assert_eq!(
            read_message(&mut r).unwrap(),
            Some(json!({"id": 1, "text": "é😀"}))
        );
        assert_eq!(read_message(&mut r).unwrap(), Some(json!([1, 2])));
        assert_eq!(read_message(&mut r).unwrap(), None, "clean end");

        let other = b"content-length: 2\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}";
        assert_eq!(
            read_message(&mut Cursor::new(&other[..])).unwrap(),
            Some(json!({})),
            "any case, extra headers"
        );
        let bad = |s: &[u8]| read_message(&mut Cursor::new(s.to_vec())).is_err();
        assert!(bad(b"Content-Type: x\r\n\r\n{}"), "no length");
        assert!(bad(b"Content-Length: 10\r\n\r\n{}"), "cut short");
        assert!(bad(b"Content-Length: 2\r\n"), "headers cut short");
        assert!(bad(b"Content-Length: x\r\n\r\n"));
        assert!(bad(
            format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE + 1).as_bytes()
        ));
        assert!(bad(b"Content-Length: 2\r\n\r\n{]"), "not JSON");
    }

    /// End to end through a real child that copies stdin to stdout.
    #[test]
    fn a_child_echoes_framed_messages() {
        let mut cmd = if cfg!(windows) {
            let mut c = proc::command("powershell").unwrap();
            c.args([
                "-NoProfile",
                "-Command",
                "[Console]::OpenStandardInput().CopyTo([Console]::OpenStandardOutput())",
            ]);
            c
        } else {
            proc::command("cat").unwrap()
        };
        cmd.env("ATOMACODE_TEST", "1");
        let c = Connection::start(cmd, None).unwrap();
        for i in 0..3 {
            assert!(c.send(json!({"jsonrpc": "2.0", "id": i, "method": "ping"})));
        }
        // The first by polling, as the UI does each frame; the rest by waiting.
        let t = std::time::Instant::now();
        let first = loop {
            if let Some(m) = c.try_recv() {
                break m.unwrap();
            }
            assert!(t.elapsed() < Duration::from_secs(20), "no reply");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(first["id"], 0);
        for i in 1..3 {
            let msg = c.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
            assert_eq!(msg["id"], i);
        }
        assert!(c.stderr.try_recv().is_err(), "nothing on stderr");
        c.stop(Duration::from_secs(5));
    }
}
