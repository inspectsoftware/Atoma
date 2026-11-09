//! The rustudio link server, protocol v1 (docs/RUSTUDIO_LINK.md).
//!
//! A background thread listens on `127.0.0.1:port` (loopback only), serves one rustudio
//! connection at a time (a new connection replaces the old one), reads newline-delimited
//! JSON, and hands events to the UI over a channel. Untrusted input: lines over 64 KiB are
//! dropped (and the reader resynchronises at the next newline), invalid JSON and unknown
//! message types are skipped, nothing is ever sent back.

use std::sync::mpsc::Receiver;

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
    Hello { v: u32, project: String, name: String },
    Log { level: Level, at: String, text: String },
}

/// Decodes one line (without the newline). `None` for invalid UTF-8, invalid JSON,
/// unknown `t`, missing fields or an unknown level. Unknown extra fields are ignored.
pub fn decode_line(line: &[u8]) -> Option<Message> {
    let _ = line;
    todo!()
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
    Line { level: Level, at: String, text: String },
}

pub struct Link {
    _private: (),
    #[allow(dead_code)]
    rx: Option<Receiver<LinkEvent>>,
}

impl Link {
    /// Starts the listener thread. Every event batch calls
    /// `ctx.request_repaint_after(50 ms)`, so streaming output repaints at most about 20
    /// times a second (§4.14). Bind failure is reported as `BindFailed`, not a panic.
    pub fn start(port: u16, ctx: egui::Context) -> Self {
        let _ = (port, ctx);
        todo!()
    }

    pub fn port(&self) -> u16 {
        todo!()
    }

    /// Retries binding after `BindFailed` (the port-busy chip's Retry).
    pub fn retry(&mut self) {
        todo!()
    }

    /// All events since the last call. Never blocks.
    pub fn drain(&mut self) -> Vec<LinkEvent> {
        todo!()
    }
}
