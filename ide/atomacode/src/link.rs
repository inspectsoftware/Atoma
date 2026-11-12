//! The rustudio link server, protocol v1 (docs/RUSTUDIO_LINK.md).
//!
//! A background thread listens on `127.0.0.1:port` (loopback only), serves one rustudio
//! connection at a time (a new connection replaces the old one), reads newline-delimited
//! JSON, and hands events to the UI over a channel. Untrusted input: lines over 64 KiB are
//! dropped (and the reader resynchronises at the next newline), invalid JSON and unknown
//! message types are skipped, nothing is ever sent back.

use std::io::Read;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

pub const DEFAULT_PORT: u16 = 47801;
/// Longest accepted line, in bytes, excluding the newline.
pub const MAX_LINE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// One decoded protocol message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Hello {
        v: u32,
        project: String,
        name: String,
    },
    Log {
        level: Level,
        at: String,
        text: String,
    },
}

/// Decodes one line (without the newline). `None` for invalid UTF-8, invalid JSON,
/// unknown `t`, missing fields or an unknown level. Unknown extra fields are ignored.
pub fn decode_line(line: &[u8]) -> Option<Message> {
    let v: Value = serde_json::from_slice(line).ok()?;
    let s = |k: &str| v.get(k)?.as_str().map(str::to_owned);
    match v.get("t")?.as_str()? {
        "hello" => Some(Message::Hello {
            v: u32::try_from(v.get("v")?.as_u64()?).ok()?,
            project: s("project")?,
            name: s("name")?,
        }),
        "log" => Some(Message::Log {
            level: match v.get("level")?.as_str()? {
                "info" => Level::Info,
                "warn" => Level::Warn,
                "error" => Level::Error,
                _ => return None,
            },
            at: s("at")?,
            text: s("text")?,
        }),
        _ => None,
    }
}

/// What the link thread reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkEvent {
    /// Listening on the port.
    Listening,
    /// The port could not be bound (another program has it). The text is the OS error.
    BindFailed(String),
    /// A `hello` arrived on a new connection.
    Connected { project: String, name: String },
    /// The connection closed (or was replaced).
    Disconnected,
    /// A `log` line.
    Line {
        level: Level,
        at: String,
        text: String,
    },
}

pub struct Link {
    port: u16,
    tx: Sender<LinkEvent>,
    rx: Receiver<LinkEvent>,
    ctx: egui::Context,
}

impl Link {
    /// Starts the listener thread. Every event batch calls
    /// `ctx.request_repaint_after(50 ms)`, so streaming output repaints at most about 20
    /// times a second (§4.14). Bind failure is reported as `BindFailed`, not a panic.
    pub fn start(port: u16, ctx: egui::Context) -> Self {
        let (tx, rx) = channel();
        let link = Link { port, tx, rx, ctx };
        link.spawn();
        link
    }

    fn spawn(&self) {
        let (port, tx, ctx) = (self.port, self.tx.clone(), self.ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("rustudio-link".into())
            .spawn(move || serve(port, tx, ctx));
        if let Err(e) = spawned {
            let _ = self.tx.send(LinkEvent::BindFailed(e.to_string()));
        }
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Retries binding after `BindFailed` (the port-busy chip's Retry).
    pub fn retry(&mut self) {
        self.spawn();
    }

    /// All events since the last call. Never blocks.
    pub fn drain(&mut self) -> Vec<LinkEvent> {
        self.rx.try_iter().collect()
    }
}

fn notify(tx: &Sender<LinkEvent>, ctx: &egui::Context, ev: LinkEvent) {
    let _ = tx.send(ev);
    ctx.request_repaint_after(Duration::from_millis(50));
}

/// Binds, then accepts forever. Each accepted connection replaces the previous one: the
/// old socket is shut down and its reader stops without reporting.
fn serve(port: u16, tx: Sender<LinkEvent>, ctx: egui::Context) {
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => return notify(&tx, &ctx, LinkEvent::BindFailed(e.to_string())),
    };
    notify(&tx, &ctx, LinkEvent::Listening);
    let generation = Arc::new(AtomicU64::new(0));
    let current: Arc<Mutex<Option<TcpStream>>> = Arc::new(Mutex::new(None));
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let my_gen = generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(old) = current.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = old.shutdown(Shutdown::Both);
            notify(&tx, &ctx, LinkEvent::Disconnected);
        }
        if let Ok(clone) = stream.try_clone() {
            *current.lock().unwrap_or_else(|p| p.into_inner()) = Some(clone);
        }
        let (tx, ctx, generation, current) =
            (tx.clone(), ctx.clone(), generation.clone(), current.clone());
        let _ = std::thread::Builder::new()
            .name("rustudio-link-reader".into())
            .spawn(move || {
                let live = || generation.load(Ordering::SeqCst) == my_gen;
                read_lines(
                    stream,
                    |line| {
                        if !live() {
                            return false;
                        }
                        let ev = match decode_line(line) {
                            Some(Message::Hello { project, name, .. }) => {
                                LinkEvent::Connected { project, name }
                            }
                            Some(Message::Log { level, at, text }) => {
                                LinkEvent::Line { level, at, text }
                            }
                            None => return true,
                        };
                        let _ = tx.send(ev);
                        true
                    },
                    || {
                        if live() {
                            ctx.request_repaint_after(Duration::from_millis(50));
                        }
                    },
                );
                // A replaced connection was already reported by the accept loop.
                if live() {
                    current.lock().unwrap_or_else(|p| p.into_inner()).take();
                    notify(&tx, &ctx, LinkEvent::Disconnected);
                }
            });
    }
}

/// Reads `\n`-terminated lines from `r` until EOF, an error, or `on_line` returning false.
/// Lines longer than [`MAX_LINE`] are skipped up to their newline. `on_batch` runs after
/// each read that produced lines. A trailing `\r` is left for the JSON parser, which
/// treats it as whitespace.
fn read_lines(
    mut r: impl Read,
    mut on_line: impl FnMut(&[u8]) -> bool,
    mut on_batch: impl FnMut(),
) {
    let mut buf: Vec<u8> = Vec::with_capacity(4096);
    let mut chunk = [0u8; 8192];
    let mut skipping = false;
    loop {
        let n = match r.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        let mut produced = false;
        let mut rest = &chunk[..n];
        while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            let (head, tail) = (&rest[..nl], &rest[nl + 1..]);
            if !skipping && buf.len() + head.len() <= MAX_LINE {
                buf.extend_from_slice(head);
                produced = true;
                if !on_line(&buf) {
                    return;
                }
            }
            buf.clear();
            skipping = false;
            rest = tail;
        }
        if !skipping {
            if buf.len() + rest.len() > MAX_LINE {
                buf.clear();
                skipping = true;
            } else {
                buf.extend_from_slice(rest);
            }
        }
        if produced {
            on_batch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Instant;

    #[test]
    fn decodes_messages_and_rejects_the_rest() {
        assert_eq!(
            decode_line(br#"{"t":"hello","v":1,"project":"C:/G","name":"G","extra":3}"#),
            Some(Message::Hello {
                v: 1,
                project: "C:/G".into(),
                name: "G".into()
            })
        );
        assert_eq!(
            decode_line(br#"{"t":"log","level":"warn","at":"14:03:22.118","text":"hi"}"#),
            Some(Message::Log {
                level: Level::Warn,
                at: "14:03:22.118".into(),
                text: "hi".into()
            })
        );
        for bad in [
            &br#"{"t":"log","level":"loud","at":"","text":""}"#[..],
            br#"{"t":"log","level":"info","at":""}"#,
            br#"{"t":"bye"}"#,
            br#"{"t":"hello","v":-1,"project":"","name":""}"#,
            b"not json",
            b"\xff\xfe",
            b"[1,2]",
        ] {
            assert_eq!(decode_line(bad), None, "{:?}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn reader_splits_skips_long_lines_and_resyncs() {
        let mut input = b"one\ntw".to_vec();
        input.extend(std::iter::repeat_n(b'x', MAX_LINE + 10));
        input.extend_from_slice(b"\nthree\r\nfour"); // "four" has no newline: dropped
        let mut lines = Vec::new();
        read_lines(
            &input[..],
            |l| {
                lines.push(String::from_utf8_lossy(l).into_owned());
                true
            },
            || {},
        );
        assert_eq!(lines, ["one", "three\r"]);
        // A line of exactly MAX_LINE bytes is kept.
        let mut exact = vec![b'y'; MAX_LINE];
        exact.push(b'\n');
        let mut n = 0;
        read_lines(
            &exact[..],
            |l| {
                n = l.len();
                true
            },
            || {},
        );
        assert_eq!(n, MAX_LINE);
    }

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// Waits up to 2 s for the link to report events until `done` says so.
    fn wait(link: &mut Link, mut done: impl FnMut(&[LinkEvent]) -> bool) -> Vec<LinkEvent> {
        let start = Instant::now();
        let mut all = Vec::new();
        while start.elapsed() < Duration::from_secs(2) {
            all.extend(link.drain());
            if done(&all) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    #[test]
    fn serves_one_connection_at_a_time() {
        let port = free_port();
        let mut link = Link::start(port, egui::Context::default());
        let ev = wait(&mut link, |e| e.contains(&LinkEvent::Listening));
        assert_eq!(ev, [LinkEvent::Listening]);

        let mut a = TcpStream::connect(("127.0.0.1", port)).unwrap();
        a.write_all(b"{\"t\":\"hello\",\"v\":1,\"project\":\"P\",\"name\":\"A\"}\nnot json\n")
            .unwrap();
        a.write_all(b"{\"t\":\"log\",\"level\":\"error\",\"at\":\"1\",\"text\":\"boom\"}\n")
            .unwrap();
        let ev = wait(&mut link, |e| e.len() >= 2);
        assert_eq!(
            ev,
            [
                LinkEvent::Connected {
                    project: "P".into(),
                    name: "A".into()
                },
                LinkEvent::Line {
                    level: Level::Error,
                    at: "1".into(),
                    text: "boom".into()
                }
            ]
        );

        // A second connection replaces the first.
        let mut b = TcpStream::connect(("127.0.0.1", port)).unwrap();
        b.write_all(b"{\"t\":\"hello\",\"v\":1,\"project\":\"P\",\"name\":\"B\"}\n")
            .unwrap();
        let ev = wait(&mut link, |e| e.len() >= 2);
        assert_eq!(ev[0], LinkEvent::Disconnected);
        assert!(matches!(&ev[1], LinkEvent::Connected { name, .. } if name == "B"));
        // The replaced connection is ignored from now on.
        let _ = a.write_all(b"{\"t\":\"log\",\"level\":\"info\",\"at\":\"\",\"text\":\"old\"}\n");
        drop(b);
        let ev = wait(&mut link, |e| e.contains(&LinkEvent::Disconnected));
        assert_eq!(ev, [LinkEvent::Disconnected]);
    }

    #[test]
    fn busy_port_reports_bind_failed() {
        let held = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = held.local_addr().unwrap().port();
        let mut link = Link::start(port, egui::Context::default());
        let ev = wait(&mut link, |e| !e.is_empty());
        assert!(
            matches!(ev.as_slice(), [LinkEvent::BindFailed(_)]),
            "{ev:?}"
        );
        drop(held);
        link.retry();
        let ev = wait(&mut link, |e| !e.is_empty());
        assert_eq!(ev, [LinkEvent::Listening]);
    }
}
