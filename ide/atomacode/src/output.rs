//! The Output panel (docs/ATOMACODE_DESIGN.md §4.13–§4.16 and the Output states of §5).

use std::path::PathBuf;

use egui::Ui;

use crate::link::Level;

/// The link as the Output panel and the link chip show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Waiting,
    Connected { name: String },
    /// rustudio has another project open.
    Mismatch { other: String },
    PortBusy,
}

/// Where a row's location points, resolved by the app when the line arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A file inside the open folder, and a 1-based line.
    File(PathBuf, usize),
    /// The location text could not be resolved to a file in this folder.
    NotInFolder(String),
}

/// One Output line as the app hands it over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub level: Level,
    /// rustudio's timestamp `HH:MM:SS.mmm`; shown as `HH:MM:SS`.
    pub at: String,
    pub text: String,
    /// Byte range of the location inside `text`, styled as a link.
    pub span: Option<std::ops::Range<usize>>,
    pub target: Option<Target>,
}

/// What a click (or F8) in Output asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputAction {
    Jump(PathBuf, usize),
    /// Status: `Not in this folder: {location}` (error, 4 s).
    NotInFolder(String),
}

/// Keeps the last 10,000 rows (the cap row appears once lines are dropped), the warning and
/// error counts (integers kept up to date on push and drop), the follow-bottom state and
/// the "new lines" counter. Each row's `LayoutJob` is built once on push.
pub struct Output {
    _private: (),
}

impl Output {
    pub fn new() -> Self {
        todo!()
    }

    pub fn push(&mut self, line: Line) {
        let _ = line;
        todo!()
    }

    /// A separator row: `RUSTUDIO CONNECTED · {PROJECT} · {hh:mm:ss}` (mint) when
    /// `connected` is `Some(project)`, else `RUSTUDIO DISCONNECTED · {hh:mm:ss}` (muted).
    /// `at` is local `hh:mm:ss`.
    pub fn push_separator(&mut self, connected: Option<&str>, at: &str) {
        let _ = (connected, at);
        todo!()
    }

    pub fn is_empty(&self) -> bool {
        todo!()
    }

    pub fn request_focus(&mut self) {
        todo!()
    }

    /// F8 (`dir` = 1) / Shift+F8 (`dir` = -1): the next/previous row with a target, as an
    /// action; marks that row as the last-jumped row (mint bar).
    pub fn step(&mut self, dir: i32) -> Option<OutputAction> {
        let _ = dir;
        todo!()
    }

    /// Draws the whole panel body: the sheet with 16px top corners, the 28px header (micro
    /// label, state tag, subtitle, counts), the static live edge while connected, rows, the
    /// empty states (with the waiting orb, which turns once over 1600 ms then holds), and
    /// the "new lines" chip. `status` and `port` drive the header and empty states.
    pub fn ui(&mut self, ui: &mut Ui, status: &LinkStatus, port: u16) -> Option<OutputAction> {
        let _ = (ui, status, port);
        todo!()
    }
}
