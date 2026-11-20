//! Terminal tabs (ADR 0013, design §4.30): a shell in a pseudo-terminal whose grid
//! `alacritty_terminal` keeps, drawn and fed by AtomaCode. It repaints only when the shell
//! writes something.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use alacritty_terminal::event::{Event as TermEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::{Flags, LineLength};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, Event, EventFilter, FontId, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, Ui, pos2,
    vec2,
};

use crate::theme;

/// Lines kept above the screen.
const SCROLLBACK: usize = 10_000;
/// Space around the grid.
const PAD: f32 = 8.0;

/// The 16 ANSI colours, normal then bright, for the Paper print: dark inks on the light
/// sheet. "White" is a mid grey so it stays readable there.
const ANSI_PAPER: [Color32; 16] = [
    Color32::from_rgb(0x14, 0x14, 0x18),
    Color32::from_rgb(0xB8, 0x3A, 0x24),
    Color32::from_rgb(0x2E, 0x7D, 0x4F),
    Color32::from_rgb(0x8A, 0x62, 0x00),
    Color32::from_rgb(0x3A, 0x40, 0xC4),
    Color32::from_rgb(0x8B, 0x3F, 0xA0),
    Color32::from_rgb(0x1F, 0x6F, 0x80),
    Color32::from_rgb(0x6B, 0x6C, 0x77),
    Color32::from_rgb(0x5E, 0x5F, 0x6A),
    Color32::from_rgb(0xC9, 0x4B, 0x33),
    Color32::from_rgb(0x2F, 0x8C, 0x5A),
    Color32::from_rgb(0x9A, 0x6E, 0x00),
    Color32::from_rgb(0x55, 0x5B, 0xD6),
    Color32::from_rgb(0x9E, 0x50, 0xB4),
    Color32::from_rgb(0x23, 0x80, 0x93),
    Color32::from_rgb(0x3B, 0x3C, 0x45),
];

fn ansi() -> &'static [Color32; 16] {
    if theme::is_dark() {
        &ANSI_NEGATIVE
    } else {
        &ANSI_PAPER
    }
}

/// The 16 ANSI colours, normal then bright, for the Negative print.
const ANSI_NEGATIVE: [Color32; 16] = [
    Color32::from_rgb(0x1B, 0x1A, 0x1F),
    Color32::from_rgb(0xE5, 0x6B, 0x6F),
    Color32::from_rgb(0x7E, 0xD3, 0xA8),
    Color32::from_rgb(0xE8, 0xC1, 0x6E),
    Color32::from_rgb(0x7A, 0xA8, 0xF0),
    Color32::from_rgb(0xC4, 0x92, 0xE8),
    Color32::from_rgb(0x6C, 0xC8, 0xD0),
    Color32::from_rgb(0xC9, 0xC6, 0xC1),
    Color32::from_rgb(0x5A, 0x57, 0x60),
    Color32::from_rgb(0xF2, 0x8A, 0x8D),
    Color32::from_rgb(0x9C, 0xE6, 0xBF),
    Color32::from_rgb(0xF2, 0xD3, 0x8F),
    Color32::from_rgb(0x9C, 0xC2, 0xF7),
    Color32::from_rgb(0xD8, 0xB1, 0xF2),
    Color32::from_rgb(0x8E, 0xDC, 0xE2),
    Color32::from_rgb(0xF3, 0xF1, 0xED),
];

/// The shell a terminal runs.
#[derive(Clone, Debug, PartialEq)]
pub struct ShellSpec {
    pub program: String,
    pub args: Vec<String>,
}

/// The default shell (ADR 0013 decision 2): on Windows `pwsh`, else `powershell`, else
/// `cmd`; elsewhere `$SHELL` as a login shell, else `/bin/sh`.
pub fn default_shell() -> Result<ShellSpec, String> {
    if cfg!(windows) {
        for name in ["pwsh", "powershell", "cmd"] {
            if let Some(p) = crate::proc::find(name) {
                let args = if name == "cmd" {
                    Vec::new()
                } else {
                    vec!["-NoLogo".to_owned()]
                };
                return Ok(ShellSpec {
                    program: p.to_string_lossy().into_owned(),
                    args,
                });
            }
        }
        Err("No shell was found: pwsh, powershell and cmd are all missing from PATH.".into())
    } else {
        let program = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/sh".to_owned());
        Ok(ShellSpec {
            program,
            args: vec!["-l".to_owned()],
        })
    }
}

/// Whether `shell` is cmd given its line as `/s /c "line"` (a task's, `tasks::spec`). cmd
/// reads that line itself: escaped as a C program's argument it would get a `\` before each
/// of its quotes, so it is passed as it is.
#[cfg(windows)]
fn cmd_reads_line(shell: &ShellSpec) -> bool {
    let stem = Path::new(&shell.program).file_stem();
    stem.is_some_and(|s| s.eq_ignore_ascii_case("cmd"))
        && shell
            .args
            .windows(2)
            .any(|w| w[0].eq_ignore_ascii_case("/s") && w[1].eq_ignore_ascii_case("/c"))
}

/// `[terminal] shell` and `args` from the settings (trust-gated, ADR 0007). `None` keeps
/// the default; a bad table is reported.
pub fn from_settings(table: Option<&toml::Table>) -> (Option<ShellSpec>, Vec<String>) {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct T {
        shell: Option<String>,
        #[serde(default)]
        args: Vec<String>,
    }
    let Some(t) = table else {
        return (None, Vec::new());
    };
    match toml::Value::Table(t.clone()).try_into::<T>() {
        Ok(T {
            shell: Some(s),
            args,
        }) if !s.trim().is_empty() => (Some(ShellSpec { program: s, args }), Vec::new()),
        Ok(_) => (None, Vec::new()),
        Err(e) => (None, vec![format!("[terminal]: {}", e.message().trim())]),
    }
}

/// Wakes the UI for everything the terminal's I/O thread reports.
#[derive(Clone)]
struct Listener {
    tx: Sender<TermEvent>,
    ctx: Option<egui::Context>,
}

impl EventListener for Listener {
    fn send_event(&self, e: TermEvent) {
        let _ = self.tx.send(e);
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }
}

/// The grid's size in cells.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Whether the environment variable `key` is `PATH`: in any case on Windows, where `Path`
/// and `PATH` are one variable.
fn is_path_key(key: &str) -> bool {
    if cfg!(windows) {
        key.eq_ignore_ascii_case("PATH")
    } else {
        key == "PATH"
    }
}

fn window_size(s: Size, cell: (f32, f32)) -> WindowSize {
    WindowSize {
        num_lines: s.rows as u16,
        num_cols: s.cols as u16,
        cell_width: cell.0.max(1.0) as u16,
        cell_height: cell.1.max(1.0) as u16,
    }
}

/// One running terminal: the shell, its grid, and the view state.
pub struct Terminal {
    /// The shell's title (OSC 0/2), or the shell's name.
    pub title: String,
    /// `exited with code {n}` once the shell is gone.
    pub exited: Option<String>,
    /// The exit code, once the shell is gone and gave one (tasks, M12).
    pub code: Option<i32>,
    /// The shell is gone and everything it wrote is in the grid. The exit is reported
    /// first, and what was still in the pipe is read after it [measured: a task that ended
    /// within a frame was read with its output missing].
    drained: bool,
    /// Goes up each time [`Terminal::poll`] takes something in: a task's output is read
    /// again for problems when it changed (ADR 0021 decision 4).
    pub changes: u64,
    term: Arc<FairMutex<Term<Listener>>>,
    tx: EventLoopSender,
    rx: Receiver<TermEvent>,
    size: Size,
    cell: (f32, f32),
    id: Id,
    want_focus: bool,
    /// The shell has written something.
    spoke: bool,
    /// Where it started: `path:line` links resolve from here.
    cwd: Option<PathBuf>,
    /// Mouse reporting (ADR 0021 decision 5): the button held down on the terminal, and the
    /// cell last reported, so a move inside one cell is sent once.
    mouse_down: Option<u8>,
    mouse_cell: Option<(usize, usize)>,
    /// The shell's kill-on-close Job Object (ADR 0013 decision 3).
    #[cfg(windows)]
    _job: Option<crate::proc::Adopted>,
}

impl Terminal {
    /// Starts `shell` in `cwd`. `ctx` is woken whenever the shell writes.
    pub fn start(
        shell: &ShellSpec,
        cwd: Option<&Path>,
        ctx: Option<egui::Context>,
        id: Id,
    ) -> Result<Terminal, String> {
        Self::start_env(shell, cwd, &BTreeMap::new(), ctx, id)
    }

    /// [`Terminal::start`] with `extra` environment variables (a task's `env`).
    pub fn start_env(
        shell: &ShellSpec,
        cwd: Option<&Path>,
        extra: &BTreeMap<String, String>,
        ctx: Option<egui::Context>,
        id: Id,
    ) -> Result<Terminal, String> {
        let size = Size { cols: 80, rows: 24 };
        let cell = (8.0, 18.0);
        let (etx, rx) = channel();
        let listener = Listener { tx: etx, ctx };
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        // Not `tty::setup_env`: that sets TERM in AtomaCode's own environment, which agents
        // and language servers would inherit.
        let mut env = HashMap::from([
            ("TERM".to_owned(), "xterm-256color".to_owned()),
            ("COLORTERM".to_owned(), "truecolor".to_owned()),
        ]);
        // The folders an install put on PATH since Atoma Code started (`proc::refresh_path`),
        // unless the task sets PATH itself (as `Path` too, on Windows: two spellings would
        // both reach the shell, and which one wins would depend on the map's order).
        if let Some(path) = crate::proc::refreshed_path()
            && !extra.keys().any(|k| is_path_key(k))
        {
            env.insert("PATH".to_owned(), path.to_string_lossy().into_owned());
        }
        env.extend(extra.iter().map(|(k, v)| (k.clone(), v.clone())));
        let options = tty::Options {
            shell: Some(tty::Shell::new(shell.program.clone(), shell.args.clone())),
            working_directory: cwd.map(Path::to_path_buf),
            drain_on_exit: true,
            env,
            #[cfg(windows)]
            escape_args: !cmd_reads_line(shell),
        };
        let name = Path::new(&shell.program).file_stem().map_or_else(
            || shell.program.clone(),
            |s| s.to_string_lossy().into_owned(),
        );
        let pty = tty::new(&options, window_size(size, cell), 0)
            .map_err(|e| format!("Couldn't start {name}: {e}"))?;
        #[cfg(windows)]
        let job = crate::proc::Adopted::new(pty.child_watcher().raw_handle()).ok();
        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)
            .map_err(|e| format!("Couldn't start {name}: {e}"))?;
        let tx = event_loop.channel();
        event_loop.spawn();
        Ok(Terminal {
            title: name,
            exited: None,
            code: None,
            drained: false,
            changes: 0,
            term,
            tx,
            rx,
            size,
            cell,
            id,
            want_focus: true,
            spoke: false,
            cwd: cwd.map(Path::to_path_buf),
            mouse_down: None,
            mouse_cell: None,
            #[cfg(windows)]
            _job: job,
        })
    }

    /// The shell is gone and all its output is in the grid: a task's output can be read.
    pub fn ended(&self) -> bool {
        self.exited.is_some() && self.drained
    }

    /// Sends bytes to the shell, as typed.
    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let _ = self.tx.send(Msg::Input(bytes.into()));
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// Takes in what the I/O thread reported. Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(e) = self.rx.try_recv() {
            changed = true;
            // A resize sent before the shell attached can be lost (Windows PowerShell kept
            // wrapping at 80 columns): the shell's first output sends the size again.
            if !std::mem::replace(&mut self.spoke, true) {
                let _ = self.tx.send(Msg::Resize(window_size(self.size, self.cell)));
            }
            match e {
                // Replies the terminal owes the shell (device status, sizes, colours).
                TermEvent::PtyWrite(s) => self.write(s.into_bytes()),
                TermEvent::TextAreaSizeRequest(f) => {
                    self.write(f(window_size(self.size, self.cell)).into_bytes());
                }
                TermEvent::ColorRequest(i, f) => {
                    let c = colour_of(Color::Indexed(i.min(255) as u8), None, true);
                    let rgb = Rgb {
                        r: c.r(),
                        g: c.g(),
                        b: c.b(),
                    };
                    self.write(f(rgb).into_bytes());
                }
                // A title that is the shell's own path shows as its name.
                TermEvent::Title(t) if t.to_ascii_lowercase().ends_with(".exe") => {
                    if let Some(stem) = Path::new(&t).file_stem() {
                        self.title = stem.to_string_lossy().into_owned();
                    }
                }
                TermEvent::Title(t) => self.title = t,
                TermEvent::ChildExit(status) => {
                    self.code = status.code();
                    self.exited = Some(match status.code() {
                        Some(n) => format!("exited with code {n}"),
                        None => "exited".to_owned(),
                    });
                }
                // The I/O thread is done: the pipe was read to its end.
                TermEvent::Exit => {
                    self.drained = true;
                    if self.exited.is_none() {
                        self.exited = Some("exited".to_owned());
                    }
                }
                _ => {}
            }
        }
        self.changes += u64::from(changed);
        changed
    }

    /// Fits the grid to `cols` x `rows`, telling the shell.
    fn resize(&mut self, cols: usize, rows: usize, cell: (f32, f32)) {
        let size = Size {
            cols: cols.max(2),
            rows: rows.max(1),
        };
        if size == self.size && cell == self.cell {
            return;
        }
        self.size = size;
        self.cell = cell;
        self.term.lock().resize(size);
        let _ = self.tx.send(Msg::Resize(window_size(size, cell)));
    }

    /// The screen's text, one line per row, trailing spaces trimmed.
    #[cfg(test)]
    pub fn screen_text(&self) -> String {
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let mut rows = vec![String::new(); self.size.rows];
        for cell in content.display_iter {
            let r = (cell.point.line.0 + offset) as usize;
            if let Some(row) = rows.get_mut(r)
                && !cell.flags.contains(Flags::WIDE_CHAR_SPACER)
            {
                row.push(cell.c);
            }
        }
        rows.iter()
            .map(|r| r.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Every line written, scrollback included: wrapped rows joined, trailing spaces trimmed
    /// (a task's output for its problem matcher, M12).
    pub fn all_text(&self) -> String {
        grid_text(&self.term.lock(), cfg!(windows) && !bundled_console())
    }
    /// The grid position under `p`, for selection.
    fn point_at(&self, p: Pos2, origin: Pos2, display_offset: usize) -> (Point, Side) {
        let x = (p.x - origin.x) / self.cell.0;
        let col = (x.floor().max(0.0) as usize).min(self.size.cols - 1);
        let side = if x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        let row = ((p.y - origin.y) / self.cell.1).floor().max(0.0) as i32;
        let row = row.min(self.size.rows as i32 - 1);
        (
            Point::new(Line(row - display_offset as i32), Column(col)),
            side,
        )
    }

    /// The text of screen row `row` as shown (scrollback included).
    fn row_text(&self, row: usize) -> String {
        let term = self.term.lock();
        let offset = term.grid().display_offset() as i32;
        let line = Line(row as i32 - offset);
        if line.0 >= term.grid().screen_lines() as i32
            || -line.0 > term.grid().history_size() as i32
        {
            return String::new();
        }
        let r = &term.grid()[line];
        (0..self.size.cols)
            .map(|c| r[Column(c)].c)
            .collect::<String>()
    }

    /// Ctrl+Click on a `path:line`: the file and its 1-based line and column, when it exists
    /// from where the terminal started. Otherwise a relative path is handed to the app to
    /// look for in the folder (ADR 0021 decision 5): the shell may have changed folder.
    fn link(&self, p: Pos2, origin: Pos2) -> Option<TermAction> {
        let col = ((p.x - origin.x) / self.cell.0).floor().max(0.0) as usize;
        let row = ((p.y - origin.y) / self.cell.1).floor().max(0.0) as usize;
        let (text, line, c) = link_at(&self.row_text(row), col)?;
        let (line, c) = (line.unwrap_or(1), c.unwrap_or(1));
        let path = PathBuf::from(&text);
        let full = match &self.cwd {
            Some(cwd) if path.is_relative() => cwd.join(&path),
            _ => path.clone(),
        };
        if full.is_file() {
            Some(TermAction::Open(full, line, c))
        } else if path.is_relative() && text.contains(['/', '\\', '.']) {
            // Only what looks like a path: a click on a plain word stays quiet.
            Some(TermAction::Find(text, line, c))
        } else {
            None
        }
    }

    /// Draws the terminal in `rect` and handles its input. A Ctrl+Click on a `path:line`
    /// comes back as the place to open.
    pub fn ui(&mut self, ui: &mut Ui, rect: Rect) -> Option<TermAction> {
        let font = theme::mono(theme::code_size() - 1.0);
        let cell = (
            ui.fonts_mut(|f| f.glyph_width(&font, '0')),
            theme::code_line() - 2.0,
        );
        let cols = ((rect.width() - 2.0 * PAD) / cell.0).floor().max(2.0) as usize;
        let rows = ((rect.height() - 2.0 * PAD) / cell.1).floor().max(1.0) as usize;
        self.resize(cols, rows, cell);
        let origin = rect.min + vec2(PAD, PAD);

        let resp = ui.interact(rect, self.id, Sense::click_and_drag());
        if std::mem::take(&mut self.want_focus) || resp.clicked() || resp.drag_started() {
            resp.request_focus();
        }
        let focused = resp.has_focus();
        let mode = *self.term.lock().mode();
        // A program that asked for the mouse gets it (ADR 0021 decision 5). Shift keeps the
        // terminal's own selection and links, as in xterm.
        let reports = mode.intersects(TermMode::MOUSE_MODE) && !ui.input(|i| i.modifiers.shift);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(if reports {
                egui::CursorIcon::Default
            } else {
                egui::CursorIcon::Text
            });
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            let lines = (dy / cell.1).round() as i32;
            if lines != 0 {
                self.wheel(ui, lines, origin, mode, reports);
            }
        }
        let ctrl = ui.input(|i| i.modifiers.command);
        let link = (!reports && resp.clicked() && ctrl)
            .then(|| {
                resp.interact_pointer_pos()
                    .and_then(|p| self.link(p, origin))
            })
            .flatten();
        if reports {
            self.report_mouse(ui, &resp, origin, mode);
        } else if link.is_none() {
            self.mouse(ui, &resp, origin);
        }
        if focused {
            let filter = EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(self.id, filter));
            self.keyboard(ui);
        }
        self.paint(ui, rect, origin, &font, focused);
        link
    }

    /// The wheel moved `lines` (up is positive): to the program when it asked for the mouse;
    /// as arrow keys on the alternate screen, where there is no scrollback (a pager, an
    /// editor); else through the scrollback.
    fn wheel(&mut self, ui: &Ui, lines: i32, origin: Pos2, mode: TermMode, reports: bool) {
        // One frame's worth: a flick must not flood the program.
        let n = lines.unsigned_abs().min(20) as usize;
        if reports {
            let Some(p) = ui.input(|i| i.pointer.hover_pos()) else {
                return;
            };
            let (col, row) = self.cell_at(p, origin);
            let code = if lines > 0 { 64 } else { 65 };
            let sgr = mode.contains(TermMode::SGR_MOUSE);
            if let Some(one) = mouse_report(code, col, row, true, sgr) {
                self.write(one.repeat(n));
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            let key = if lines > 0 {
                Key::ArrowUp
            } else {
                Key::ArrowDown
            };
            let app = mode.contains(TermMode::APP_CURSOR);
            if let Some(one) = key_bytes(key, Modifiers::NONE, app) {
                self.write(one.repeat(n));
            }
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
    }

    /// The grid cell under `p`, inside the grid.
    fn cell_at(&self, p: Pos2, origin: Pos2) -> (usize, usize) {
        let col = ((p.x - origin.x) / self.cell.0).floor().max(0.0) as usize;
        let row = ((p.y - origin.y) / self.cell.1).floor().max(0.0) as usize;
        (col.min(self.size.cols - 1), row.min(self.size.rows - 1))
    }

    /// Sends the pointer's presses, releases, drags and moves to the program, as far as it
    /// asked for them (xterm's mouse protocol).
    fn report_mouse(&mut self, ui: &Ui, resp: &egui::Response, origin: Pos2, mode: TermMode) {
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let mods =
            |m: Modifiers| 4 * u8::from(m.shift) + 8 * u8::from(m.alt) + 16 * u8::from(m.ctrl);
        let mut out: Vec<u8> = Vec::new();
        for ev in ui.input(|i| i.events.clone()) {
            match ev {
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    let code = match button {
                        egui::PointerButton::Primary => 0,
                        egui::PointerButton::Middle => 1,
                        egui::PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    // A press counts on the terminal; a release, when its press did.
                    if pressed && !resp.contains_pointer() {
                        continue;
                    }
                    if !pressed && self.mouse_down != Some(code) {
                        continue;
                    }
                    self.mouse_down = pressed.then_some(code);
                    let (col, row) = self.cell_at(pos, origin);
                    self.mouse_cell = Some((col, row));
                    let code = code + mods(modifiers);
                    out.extend(mouse_report(code, col, row, pressed, sgr).unwrap_or_default());
                }
                Event::PointerMoved(pos) => {
                    let drags = mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION);
                    let code = match self.mouse_down {
                        Some(b) if drags => b + 32,
                        // No button: 3, with the move bit.
                        None if mode.contains(TermMode::MOUSE_MOTION)
                            && resp.contains_pointer() =>
                        {
                            35
                        }
                        _ => continue,
                    };
                    let at = self.cell_at(pos, origin);
                    if self.mouse_cell.replace(at) != Some(at) {
                        out.extend(mouse_report(code, at.0, at.1, true, sgr).unwrap_or_default());
                    }
                }
                _ => {}
            }
        }
        if !out.is_empty() {
            self.write(out);
        }
    }

    fn mouse(&mut self, ui: &Ui, resp: &egui::Response, origin: Pos2) {
        let Some(p) = resp.interact_pointer_pos() else {
            return;
        };
        let offset = self.term.lock().grid().display_offset();
        let (point, side) = self.point_at(p, origin, offset);
        let mut term = self.term.lock();
        if resp.double_clicked() {
            term.selection = Some(Selection::new(SelectionType::Semantic, point, side));
        } else if resp.drag_started() {
            term.selection = Some(Selection::new(SelectionType::Simple, point, side));
        } else if resp.dragged() {
            if let Some(s) = &mut term.selection {
                s.update(point, side);
            }
        } else if resp.clicked() && !ui.input(|i| i.modifiers.shift) {
            term.selection = None;
        }
    }

    fn keyboard(&mut self, ui: &Ui) {
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        let events = ui.input(|i| i.filtered_events(&filter));
        let mode = *self.term.lock().mode();
        for ev in events {
            let bytes: Option<Vec<u8>> = match ev {
                Event::Text(t) => Some(t.into_bytes()),
                // Ctrl+C copies a selection, else interrupts; Ctrl+X likewise.
                Event::Copy | Event::Cut => {
                    let text = self.term.lock().selection_to_string();
                    match text.filter(|t| !t.is_empty()) {
                        Some(t) => {
                            ui.ctx().copy_text(t);
                            self.term.lock().selection = None;
                            None
                        }
                        None if matches!(ev, Event::Copy) => Some(vec![0x03]),
                        None => Some(vec![0x18]),
                    }
                }
                Event::Paste(t) => Some(paste_bytes(&t, mode.contains(TermMode::BRACKETED_PASTE))),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => key_bytes(key, modifiers, mode.contains(TermMode::APP_CURSOR)),
                _ => None,
            };
            if let Some(b) = bytes {
                let mut term = self.term.lock();
                term.scroll_display(Scroll::Bottom);
                term.selection = None;
                drop(term);
                self.write(b);
            }
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, origin: Pos2, font: &FontId, focused: bool) {
        let painter = ui.painter_at(rect);
        let term = self.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset as i32;
        let colors = content.colors;
        let selection = content.selection;
        let cursor = content.cursor;
        let show_cursor = offset == 0 && content.mode.contains(TermMode::SHOW_CURSOR);
        // Runs of cells with one look, per row: (row, first column, text, fg, bg, flags).
        let mut runs: Vec<(usize, usize, String, Color32, Option<Color32>, Flags)> = Vec::new();
        for cell in content.display_iter {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let row = (cell.point.line.0 + offset) as usize;
            let col = cell.point.column.0;
            let mut fg = colour_of(cell.fg, Some(colors), true);
            let mut bg = match cell.bg {
                Color::Named(NamedColor::Background) => None,
                c => Some(colour_of(c, Some(colors), false)),
            };
            if cell.flags.contains(Flags::INVERSE) {
                let back = bg.unwrap_or(theme::BG_CODE());
                bg = Some(fg);
                fg = back;
            }
            if cell.flags.contains(Flags::DIM) {
                fg = fg.gamma_multiply(0.66);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg.unwrap_or(theme::BG_CODE());
            }
            if selection.is_some_and(|s| s.contains(cell.point)) {
                bg = Some(theme::CODE_SELECTION());
            }
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let look = cell.flags & (Flags::ITALIC | Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
            match runs.last_mut() {
                Some((r, c0, text, f, b, fl))
                    if *r == row
                        && !wide
                        && *f == fg
                        && *b == bg
                        && *fl == look
                        && *c0 + text.chars().count() == col =>
                {
                    text.push(cell.c);
                }
                _ => runs.push((row, col, cell.c.to_string(), fg, bg, look)),
            }
            if wide {
                // A wide char sits alone, so the next run starts at its own column.
                runs.push((row, col + 2, String::new(), fg, bg, look));
            }
        }
        let (cw, ch) = self.cell;
        for (row, col, text, fg, bg, flags) in runs {
            if text.is_empty() {
                continue;
            }
            let at = origin + vec2(col as f32 * cw, row as f32 * ch);
            let n = text.chars().count();
            if let Some(bg) = bg {
                painter.rect_filled(Rect::from_min_size(at, vec2(n as f32 * cw, ch)), 0.0, bg);
            }
            if text.trim().is_empty() {
                continue;
            }
            let mut job = LayoutJob::default();
            let mut format = TextFormat::simple(font.clone(), fg);
            format.italics = flags.contains(Flags::ITALIC);
            if flags.intersects(Flags::ALL_UNDERLINES) {
                format.underline = Stroke::new(1.0, fg);
            }
            if flags.contains(Flags::STRIKEOUT) {
                format.strikethrough = Stroke::new(1.0, fg);
            }
            job.append(&text, 0.0, format);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(pos2(at.x, at.y + (ch - g.size().y) / 2.0), g, fg);
        }
        if show_cursor {
            let row = (cursor.point.line.0 + offset) as usize;
            let at = origin + vec2(cursor.point.column.0 as f32 * cw, row as f32 * ch);
            let r = Rect::from_min_size(at, vec2(cw, ch));
            // Unfocused: a hollow block. Focused: the shell's shape, in mint.
            let shape = match (focused, cursor.shape) {
                (_, CursorShape::Hidden) => None,
                (true, CursorShape::Beam) => Some(Rect::from_min_size(at, vec2(2.0, ch))),
                (true, CursorShape::Underline) => {
                    Some(Rect::from_min_size(at + vec2(0.0, ch - 2.0), vec2(cw, 2.0)))
                }
                (true, _) => Some(r),
                (false, _) => {
                    painter.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, theme::ACCENT()),
                        egui::StrokeKind::Inside,
                    );
                    None
                }
            };
            if let Some(s) = shape {
                let block = s.width() > 2.0 && s.height() > 2.0;
                let colour = if block {
                    theme::ACCENT().gamma_multiply(0.6)
                } else {
                    theme::ACCENT()
                };
                painter.rect_filled(s, 0.0, colour);
            }
        }
    }
}

/// What the Terminal tab asks of the app.
pub enum TermAction {
    Status(String, bool),
    /// Ctrl+Click on a `path:line`: open it at that 1-based line and column.
    Open(PathBuf, usize, usize),
    /// Ctrl+Click on a relative `path:line` that isn't a file from where the terminal
    /// started: the app looks in the folder for a file the path ends (ADR 0021 decision 5).
    Find(String, usize, usize),
}

/// The Terminal tab's terminals (§4.30).
#[derive(Default)]
pub struct Terminals {
    pub list: Vec<Terminal>,
    pub active: usize,
    /// `[terminal] shell` from the settings; `None` uses [`default_shell`].
    pub shell: Option<ShellSpec>,
    next_id: u64,
    /// The last start failure, shown in the empty tab.
    failed: Option<String>,
    /// The UI's context, kept from `poll`, for terminals started outside a frame's UI.
    ctx: Option<egui::Context>,
}

/// `line` with a leading `npm` or `npx` as `npm.cmd` or `npx.cmd`. Node installs both a
/// `.cmd` and a `.ps1` of each, and PowerShell picks the `.ps1`, which Windows' default
/// script policy refuses ("running scripts is disabled on this system"). The `.cmd` runs in
/// PowerShell, cmd and Git Bash alike.
fn npm_cmd(line: &str) -> String {
    for tool in ["npm", "npx"] {
        if let Some(rest) = line.strip_prefix(tool)
            && rest.starts_with(' ')
        {
            return format!("{tool}.cmd{rest}");
        }
    }
    line.to_owned()
}

#[cfg(test)]
#[test]
fn npm_runs_as_its_cmd_file() {
    assert_eq!(npm_cmd("npm install -g x"), "npm.cmd install -g x");
    assert_eq!(npm_cmd("npx tsc"), "npx.cmd tsc");
    assert_eq!(npm_cmd("npmx install"), "npmx install");
    assert_eq!(npm_cmd("claude login"), "claude login");
}

impl Terminals {
    /// Starts a terminal in `cwd` and makes it the active one.
    pub fn open(&mut self, cwd: Option<&Path>, ctx: &egui::Context) -> Result<(), String> {
        let shell = match &self.shell {
            Some(s) => s.clone(),
            None => default_shell()?,
        };
        self.next_id += 1;
        let t = Terminal::start(
            &shell,
            cwd,
            Some(ctx.clone()),
            Id::unique(("terminal", self.next_id)),
        )
        .inspect_err(|e| self.failed = Some(e.clone()))?;
        self.failed = None;
        self.list.push(t);
        self.active = self.list.len() - 1;
        Ok(())
    }

    /// A task's terminal (M12): runs `spec` itself (no interactive shell) in `cwd` with
    /// the task's `env`, named after the task, and becomes the active tab. Returns its id to
    /// follow it.
    pub fn start_task(
        &mut self,
        title: &str,
        spec: &ShellSpec,
        cwd: Option<&Path>,
        env: &BTreeMap<String, String>,
    ) -> Result<Id, String> {
        let ctx = self.ctx.clone().ok_or("The terminal isn't ready yet.")?;
        self.next_id += 1;
        let id = Id::unique(("task-terminal", self.next_id));
        let mut t = Terminal::start_env(spec, cwd, env, Some(ctx), id)?;
        t.title = format!("task: {title}");
        self.list.push(t);
        self.active = self.list.len() - 1;
        Ok(id)
    }

    /// The terminal with `id`, if it is still open.
    pub fn by_id(&self, id: Id) -> Option<&Terminal> {
        self.list.iter().find(|t| t.id == id)
    }

    /// `Log in` (§4.26): a new terminal in `cwd` with `line` typed into it and run.
    pub fn run_line(&mut self, cwd: Option<&Path>, line: &str) -> Result<(), String> {
        let ctx = self.ctx.clone().ok_or("The terminal isn't ready yet.")?;
        self.open(cwd, &ctx)?;
        if let Some(t) = self.list.last() {
            let line = if cfg!(windows) {
                npm_cmd(line)
            } else {
                line.to_owned()
            };
            t.write(format!("{line}\r").into_bytes());
        }
        Ok(())
    }

    /// `Kill terminal`: the active one, and its processes with it.
    pub fn kill_active(&mut self) {
        if self.active < self.list.len() {
            self.list.remove(self.active);
            self.active = self.active.min(self.list.len().saturating_sub(1));
        }
    }

    /// Focuses the active terminal on the next frame.
    pub fn focus(&mut self) {
        if let Some(t) = self.list.get_mut(self.active) {
            t.request_focus();
        }
    }

    /// Takes in every terminal's output. Returns whether any changed.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.ctx = Some(ctx.clone());
        self.list.iter_mut().fold(false, |any, t| t.poll() | any)
    }

    /// The tab: its header (the bottom tabs, then a chip per terminal, `+` and `×`) and the
    /// active terminal. With none, it starts one in `cwd`.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        tabs: &mut crate::output::BottomTabs,
        cwd: Option<&Path>,
    ) -> Option<TermAction> {
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        crate::output::sheet(&painter, rect);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), crate::output::HEADER_H));
        let mut x = crate::output::bottom_tabs(ui, header, tabs) + 8.0;
        let mut action = None;
        if self.list.is_empty()
            && self.failed.is_none()
            && let Err(e) = self.open(cwd, ui.ctx())
        {
            action = Some(TermAction::Status(e, true));
        }
        let small = theme::ui_font(theme::SMALL);
        let cy = header.center().y;
        let chip = |ui: &mut Ui, x: &mut f32, text: String, on: bool, key: (&str, usize)| {
            let colour = if on {
                theme::TEXT_PRIMARY()
            } else {
                theme::TEXT_MUTED()
            };
            let g = ui.fonts_mut(|f| f.layout_no_wrap(text, small.clone(), colour));
            let r = Rect::from_min_size(
                pos2(*x, header.top()),
                vec2(g.size().x + 12.0, header.height()),
            );
            let resp = ui.interact(r, Id::unique(key), Sense::click());
            if on || resp.hovered() {
                ui.painter()
                    .rect_filled(r.shrink2(vec2(0.0, 5.0)), 4.0, theme::BG_RAISED());
            }
            ui.painter()
                .galley(pos2(*x + 6.0, cy - g.size().y / 2.0), g, colour);
            *x = r.right() + 4.0;
            resp.clicked()
        };
        let mut pick = None;
        for (i, t) in self.list.iter().enumerate() {
            let mut label: String = t.title.chars().take(28).collect();
            if t.exited.is_some() {
                label.push_str(" · exited");
            }
            if chip(
                ui,
                &mut x,
                format!("{} {label}", i + 1),
                i == self.active,
                ("term-chip", i),
            ) {
                pick = Some(i);
            }
        }
        if chip(ui, &mut x, "+".into(), false, ("term-new", 0))
            && let Err(e) = self.open(cwd, ui.ctx())
        {
            action = Some(TermAction::Status(e, true));
        }
        if !self.list.is_empty() && chip(ui, &mut x, "×".into(), false, ("term-kill", 0)) {
            self.kill_active();
        }
        if let Some(i) = pick {
            self.active = i;
            self.focus();
        }

        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        match self.list.get_mut(self.active) {
            Some(t) => {
                if let Some(a) = t.ui(ui, body) {
                    action = Some(a);
                }
                if let Some(e) = &t.exited {
                    painter.text(
                        pos2(body.right() - 12.0, body.top() + 10.0),
                        egui::Align2::RIGHT_TOP,
                        format!("{} {e}", t.title),
                        theme::ui_font(theme::SMALL),
                        theme::TEXT_MUTED(),
                    );
                }
            }
            None => {
                let text = self
                    .failed
                    .clone()
                    .unwrap_or_else(|| "Starting a terminal…".to_owned());
                painter.text(
                    body.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    theme::ui_font(theme::BODY),
                    theme::TEXT_SECONDARY(),
                );
            }
        }
        action
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
    }
}

/// A cell colour: the theme's defaults, the 16 ANSI colours (or the shell's own, OSC 4),
/// the 256-colour cube and greys, or true colour.
fn colour_of(
    c: Color,
    colors: Option<&alacritty_terminal::term::color::Colors>,
    fg: bool,
) -> Color32 {
    let rgb = |r: Rgb| Color32::from_rgb(r.r, r.g, r.b);
    let indexed = |i: usize| -> Color32 {
        if let Some(r) = colors.and_then(|cs| cs[i]) {
            return rgb(r);
        }
        match i {
            0..16 => ansi()[i],
            16..232 => {
                let n = i - 16;
                let level = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
                Color32::from_rgb(level(n / 36), level((n / 6) % 6), level(n % 6))
            }
            232..256 => {
                let v = (8 + (i - 232) * 10) as u8;
                Color32::from_rgb(v, v, v)
            }
            _ => theme::TEXT_CODE(),
        }
    };
    match c {
        Color::Spec(r) => rgb(r),
        Color::Indexed(i) => indexed(i as usize),
        Color::Named(n) => match n {
            NamedColor::Foreground | NamedColor::BrightForeground => colors
                .and_then(|cs| cs[n as usize])
                .map_or(theme::TEXT_CODE(), rgb),
            NamedColor::DimForeground => theme::TEXT_CODE().gamma_multiply(0.66),
            NamedColor::Background => theme::BG_CODE(),
            NamedColor::Cursor => theme::ACCENT(),
            n if (n as usize) < 16 => indexed(n as usize),
            // The dim colours follow the normal ones.
            n => {
                let i = (n as usize).saturating_sub(NamedColor::DimBlack as usize);
                if i < 8 {
                    indexed(i).gamma_multiply(0.66)
                } else if fg {
                    theme::TEXT_CODE()
                } else {
                    theme::BG_CODE()
                }
            }
        },
    }
}

/// The `path`, `path:line` or `path:line:col` under char `col` of a terminal row, as
/// (path text, line, col): the run of non-space chars around it, without wrapping quotes,
/// brackets or trailing punctuation. A Windows drive's colon is part of the path.
pub fn link_at(row: &str, col: usize) -> Option<(String, Option<usize>, Option<usize>)> {
    let chars: Vec<char> = row.chars().collect();
    if col >= chars.len() || chars[col].is_whitespace() {
        return None;
    }
    let mut a = col;
    while a > 0 && !chars[a - 1].is_whitespace() {
        a -= 1;
    }
    let mut b = col + 1;
    while b < chars.len() && !chars[b].is_whitespace() {
        b += 1;
    }
    let token: String = chars[a..b].iter().collect();
    let token = token
        .trim_start_matches(['"', '\'', '(', '[', '<'])
        .trim_end_matches(['"', '\'', ')', ']', '>', ',', '.', ';', ':']);
    let mut parts: Vec<&str> = token.split(':').collect();
    let num = |s: &str| s.parse::<usize>().ok().filter(|n| *n > 0);
    let mut nums = Vec::new();
    while parts.len() > 1 && nums.len() < 2 {
        match parts.last().and_then(|p| num(p)) {
            Some(n) => {
                nums.insert(0, n);
                parts.pop();
            }
            None => break,
        }
    }
    let path = parts.join(":");
    (!path.is_empty()).then(|| (path, nums.first().copied(), nums.get(1).copied()))
}

/// One mouse report for the program in the terminal (xterm's protocol). `code` is the button
/// (0 left, 1 middle, 2 right, 64 and 65 the wheel up and down), plus 32 for a move, plus the
/// modifier bits (4 Shift, 8 Alt, 16 Ctrl). `col` and `row` are 0-based. The old encoding
/// has one byte per coordinate: `None` past column or row 222.
pub fn mouse_report(code: u8, col: usize, row: usize, pressed: bool, sgr: bool) -> Option<Vec<u8>> {
    if sgr {
        let end = if pressed { 'M' } else { 'm' };
        return Some(format!("\x1b[<{code};{};{}{end}", col + 1, row + 1).into_bytes());
    }
    // A release in the old encoding doesn't say which button.
    let code = if pressed { code } else { code | 3 };
    let at = |n: usize| u8::try_from(n + 33).ok();
    Some(vec![0x1b, b'[', b'M', 32 + code, at(col)?, at(row)?])
}

/// Whether Microsoft's newer console host sits beside the program, as the Windows installer
/// puts it (ADR 0013, amended 2026-11-15). `alacritty_terminal` then loads it in place of
/// the one in Windows: a program's request for the mouse and for the alternate screen comes
/// through, and a long line's wraps come marked.
fn bundled_console() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        let dir = std::env::current_exe().ok();
        let dir = dir.as_deref().and_then(Path::parent);
        dir.is_some_and(|d| d.join("conpty.dll").is_file() && d.join("OpenConsole.exe").is_file())
    })
}

/// Every line of `term`, scrollback included: wrapped rows joined, trailing spaces trimmed.
///
/// `unmarked_wraps`: the terminal sits behind Windows' own ConPTY, which wraps a long line
/// itself and doesn't mark the wrap [measured on Windows 10 19044: a 90-character line came
/// as two rows with no wrap flag]. Then a row filled to its last cell, or to one short of
/// it, is taken to go on in the next row. One short, because ConPTY drops a space that
/// ends a row. This joins two lines wrongly when the first is exactly that long: rare, and
/// better than every long line cut in two. The console host the installer bundles marks
/// its wraps [measured, `a_long_output_line_comes_marked`], so there nothing is guessed.
fn grid_text(term: &Term<Listener>, unmarked_wraps: bool) -> String {
    let grid = term.grid();
    let cols = grid.columns();
    let mut out = String::new();
    for l in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        let row = &grid[Line(l)];
        let mut s = String::new();
        // Up to the last cell in use: a task's output is read often (ADR 0021 decision 4),
        // and most rows are far shorter than the grid is wide.
        let used = row.line_length().0;
        for c in 0..used {
            let cell = &row[Column(c)];
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                s.push(cell.c);
            }
        }
        if row[Column(cols - 1)].flags.contains(Flags::WRAPLINE) {
            out += &s;
        } else if unmarked_wraps && used + 1 >= cols {
            out += &s;
            // The cells it left empty were the line's own spaces.
            out.extend(std::iter::repeat_n(' ', cols - used));
        } else {
            out += s.trim_end();
            out.push('\n');
        }
    }
    out.trim_end().to_owned()
}

/// Pasted text: line breaks as the shell expects (CR), inside bracketed-paste markers when
/// the shell asked for them.
fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let t = text.replace("\r\n", "\r").replace('\n', "\r");
    if bracketed {
        // A paste must not end the bracketing early.
        let t = t.replace("\x1b[201~", "");
        format!("\x1b[200~{t}\x1b[201~").into_bytes()
    } else {
        t.into_bytes()
    }
}

/// The bytes a key sends: xterm's sequences, with the modifier parameter for arrows and
/// the like, `ESC O` arrows in application-cursor mode, Ctrl+letter as a control char and
/// Alt+letter as ESC then the letter.
pub fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let modp = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
    let cursor = |l: char| -> Vec<u8> {
        if modp > 1 {
            format!("\x1b[1;{modp}{l}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{l}").into_bytes()
        } else {
            format!("\x1b[{l}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modp > 1 {
            format!("\x1b[{n};{modp}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let letter = key.name().chars().next().filter(|_| key.name().len() == 1);
    Some(match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace if m.ctrl => vec![0x08],
        Key::Backspace => vec![0x7f],
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => vec![0x1b],
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => b"\x1bOP".to_vec(),
        Key::F2 => b"\x1bOQ".to_vec(),
        Key::F3 => b"\x1bOR".to_vec(),
        Key::F4 => b"\x1bOS".to_vec(),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        Key::Space if m.ctrl => vec![0],
        _ => match letter {
            Some(c) if c.is_ascii_alphabetic() && m.ctrl && !m.alt => {
                vec![(c.to_ascii_lowercase() as u8) & 0x1f]
            }
            Some(c) if c.is_ascii_alphanumeric() && m.alt && !m.ctrl => {
                let c = if m.shift {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
                vec![0x1b, c as u8]
            }
            _ => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::Processor;

    /// A task's own `Path` keeps the refreshed `PATH` out of its terminal (one spelling only).
    #[test]
    fn a_tasks_own_path_is_the_one_kept() {
        assert!(is_path_key("PATH"));
        assert_eq!(is_path_key("Path"), cfg!(windows));
        assert_eq!(is_path_key("path"), cfg!(windows));
        assert!(!is_path_key("PATHEXT"));
    }

    /// A terminal grid with no shell, fed bytes directly.
    fn grid(cols: usize, rows: usize, bytes: &[u8]) -> Term<Listener> {
        let (tx, _rx) = channel();
        let mut term = Term::new(
            Config::default(),
            &Size { cols, rows },
            Listener { tx, ctx: None },
        );
        let mut p: Processor = Processor::new();
        p.advance(&mut term, bytes);
        term
    }

    fn text(term: &Term<Listener>) -> String {
        let content = term.renderable_content();
        let mut rows: Vec<String> = Vec::new();
        for cell in content.display_iter {
            let r = cell.point.line.0 as usize;
            if rows.len() <= r {
                rows.resize(r + 1, String::new());
            }
            if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                rows[r].push(cell.c);
            }
        }
        rows.iter()
            .map(|r| r.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_owned()
    }

    #[test]
    fn vt_bytes_become_the_grid() {
        // Text, CR LF, a cursor move and an erase.
        let t = grid(20, 4, b"hello\r\nworld\x1b[1;3HX\x1b[2;1H\x1b[K");
        assert_eq!(text(&t), "heXlo");
        // Colours: red foreground, then a 256-colour background, then reset.
        let t = grid(20, 2, b"\x1b[31mR\x1b[48;5;21mB\x1b[0mN");
        let row = &t.grid()[Line(0)];
        assert_eq!(row[Column(0)].fg, Color::Named(NamedColor::Red));
        assert_eq!(row[Column(1)].bg, Color::Indexed(21));
        assert_eq!(row[Column(2)].fg, Color::Named(NamedColor::Foreground));
        assert_eq!(
            colour_of(Color::Indexed(21), None, false),
            Color32::from_rgb(0, 0, 255)
        );
        assert_eq!(
            colour_of(Color::Indexed(232), None, false),
            Color32::from_rgb(8, 8, 8)
        );
        // A wide char takes two cells.
        let t = grid(10, 1, "日x".as_bytes());
        assert!(
            t.grid()[Line(0)][Column(0)]
                .flags
                .contains(Flags::WIDE_CHAR)
        );
        assert_eq!(t.grid()[Line(0)][Column(2)].c, 'x');
        // Scrollback keeps what scrolled off.
        let many: String = (0..30).map(|i| format!("line {i}\r\n")).collect();
        let t = grid(10, 5, many.as_bytes());
        assert!(t.grid().history_size() >= 25);
    }

    /// A task's output as its matcher reads it: a marked wrap is one line everywhere; behind
    /// ConPTY a row filled to its end, or one short of it, goes on in the next row.
    #[test]
    fn a_long_line_is_read_as_one_line() {
        // The terminal wraps it itself: the wrap is marked.
        let t = grid(10, 4, b"0123456789abc\r\nnext");
        assert_eq!(grid_text(&t, false), "0123456789abc\nnext");
        assert_eq!(grid_text(&t, true), "0123456789abc\nnext");
        // ConPTY wrapped it: full rows, each ended with CR LF and no mark.
        let t = grid(
            10,
            5,
            b"0123456789\r\nabc\r\nnine char \r\nmore\r\nshort\r\nlast",
        );
        assert_eq!(
            grid_text(&t, false),
            "0123456789\nabc\nnine char\nmore\nshort\nlast"
        );
        // The space that ended the second line's first row is put back.
        assert_eq!(
            grid_text(&t, true),
            "0123456789abc\nnine char more\nshort\nlast"
        );
    }

    /// xterm's mouse reports, in both encodings (ADR 0021 decision 5).
    #[test]
    fn mouse_reports_in_both_encodings() {
        let s = |v: Option<Vec<u8>>| String::from_utf8(v.unwrap()).unwrap();
        // SGR: 1-based column and row; `M` a press, `m` a release.
        assert_eq!(s(mouse_report(0, 0, 0, true, true)), "\x1b[<0;1;1M");
        assert_eq!(s(mouse_report(2, 9, 4, false, true)), "\x1b[<2;10;5m");
        // A drag with the left button and Ctrl; the wheel; far to the right.
        assert_eq!(s(mouse_report(32 + 16, 3, 3, true, true)), "\x1b[<48;4;4M");
        assert_eq!(s(mouse_report(65, 0, 0, true, true)), "\x1b[<65;1;1M");
        assert_eq!(s(mouse_report(0, 300, 0, true, true)), "\x1b[<0;301;1M");
        // The old encoding: each number plus 32 in one byte; a release is button 3.
        assert_eq!(
            mouse_report(0, 0, 0, true, false).unwrap(),
            [0x1b, b'[', b'M', 32, 33, 33]
        );
        assert_eq!(
            mouse_report(1, 9, 4, false, false).unwrap(),
            [0x1b, b'[', b'M', 35, 42, 37]
        );
        assert_eq!(
            mouse_report(0, 222, 222, true, false).unwrap()[4..],
            [255, 255]
        );
        assert!(mouse_report(0, 223, 0, true, false).is_none());
    }

    #[test]
    fn keys_paste_and_settings() {
        let none = Modifiers::NONE;
        assert_eq!(
            key_bytes(Key::ArrowUp, none, false),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            key_bytes(Key::ArrowUp, none, true),
            Some(b"\x1bOA".to_vec())
        );
        assert_eq!(
            key_bytes(Key::ArrowLeft, Modifiers::CTRL, false),
            Some(b"\x1b[1;5D".to_vec())
        );
        assert_eq!(
            key_bytes(Key::Delete, none, false),
            Some(b"\x1b[3~".to_vec())
        );
        assert_eq!(key_bytes(Key::D, Modifiers::CTRL, false), Some(vec![4]));
        assert_eq!(
            key_bytes(Key::B, Modifiers::ALT, false),
            Some(b"\x1bb".to_vec())
        );
        assert_eq!(key_bytes(Key::Enter, none, false), Some(b"\r".to_vec()));
        assert_eq!(
            key_bytes(Key::A, none, false),
            None,
            "plain letters come as text"
        );
        assert_eq!(
            link_at("error: src/a.luau:12:5: bad", 9),
            Some(("src/a.luau".into(), Some(12), Some(5)))
        );
        assert_eq!(
            link_at("  at C:\\x\\b.luau:3,", 6),
            Some(("C:\\x\\b.luau".into(), Some(3), None))
        );
        assert_eq!(
            link_at("(lib/c.rs)", 3),
            Some(("lib/c.rs".into(), None, None))
        );
        assert_eq!(link_at("a b", 1), None, "a space");
        assert_eq!(paste_bytes("a\nb", false), b"a\rb");
        assert_eq!(paste_bytes("a\r\nb", true), b"\x1b[200~a\rb\x1b[201~");
        let t: toml::Table = toml::from_str("shell = 'bash'\nargs = ['-i']").unwrap();
        let (s, p) = from_settings(Some(&t));
        assert_eq!(
            s,
            Some(ShellSpec {
                program: "bash".into(),
                args: vec!["-i".into()]
            })
        );
        assert!(p.is_empty());
        let t: toml::Table = toml::from_str("shel = 'bash'").unwrap();
        assert!(from_settings(Some(&t)).1[0].starts_with("[terminal]: unknown field"));
    }

    /// The default shell round trip (roadmap M8: CI on each OS): start it, type `echo`, read
    /// the answer back from the grid.
    #[test]
    fn the_default_shell_echoes() {
        let shell = default_shell().expect("a shell");
        let dir = std::env::temp_dir();
        let mut t = Terminal::start(&shell, Some(&dir), None, Id::unique("t")).expect("started");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        // pwsh, Windows PowerShell, bash, zsh and sh all evaluate this; only the output
        // line, not the typed one, reads exactly `atoma-42-ok`.
        t.write(b"echo atoma-$((6*7))-ok\r".to_vec());
        let wait = |t: &mut Terminal, what: &dyn Fn(&str) -> bool| loop {
            t.poll();
            if what(&t.screen_text()) {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "not seen:\n{}",
                t.screen_text()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        wait(&mut t, &|s| s.lines().any(|l| l.trim() == "atoma-42-ok"));
        // Wider than the 80 columns it started with: a 120-char line stays on one row.
        t.resize(150, 30, (8.0, 18.0));
        let long = "y".repeat(120);
        t.write(format!("echo {long}\r").into_bytes());
        wait(&mut t, &|s| s.lines().any(|l| l.trim() == long));
        drop(t);
    }

    /// A program's request for the mouse reaches the terminal through the real shell:
    /// without it no report would be sent (ADR 0021 decision 5).
    ///
    /// Measured on Windows 10 19044: the ConPTY that ships with Windows keeps the request to
    /// itself, and the alternate-screen one too, so this fails there. With the console host
    /// the installer bundles it passes (ADR 0013, amended): `alacritty_terminal` loads a
    /// `conpty.dll` from beside the program or from `PATH`. To run it, put the folder the
    /// installer build made (`target\installer\conpty-<version>\bin`) first on `PATH`.
    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows 10's own ConPTY keeps the request; run it with the bundled console host on PATH"
    )]
    fn a_program_can_ask_for_the_mouse() {
        let shell = default_shell().expect("a shell");
        if shell.program.to_lowercase().contains("cmd") {
            return;
        }
        let dir = std::env::temp_dir();
        let mut t =
            Terminal::start(&shell, Some(&dir), None, Id::unique("mouse")).expect("started");
        assert!(!t.term.lock().mode().intersects(TermMode::MOUSE_MODE));
        // The typed line holds no ESC, so only running it sets the mode: click reports
        // (1000) in the SGR encoding (1006).
        let ask = if cfg!(windows) {
            "[Console]::Write(\"$([char]27)[?1000h$([char]27)[?1006h\")\r"
        } else {
            "printf '\\033[?1000h\\033[?1006h'\r"
        };
        t.write(ask.as_bytes().to_vec());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            t.poll();
            let mode = *t.term.lock().mode();
            if mode.contains(TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE) {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "the mouse mode never arrived: {mode:?}\n{}",
                t.screen_text()
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// A line longer than the grid is wide comes from the real shell with its wraps marked,
    /// so a task's output needs no guess about them. Windows 10's own ConPTY does not mark
    /// them [measured on 19044]; the console host the installer bundles does. Run it as the
    /// mouse test above.
    #[test]
    #[cfg_attr(
        windows,
        ignore = "Windows 10's own ConPTY doesn't mark wraps; run it with the bundled console host on PATH"
    )]
    fn a_long_output_line_comes_marked() {
        let shell = default_shell().expect("a shell");
        if shell.program.to_lowercase().contains("cmd") {
            return;
        }
        let dir = std::env::temp_dir();
        let mut t = Terminal::start(&shell, Some(&dir), None, Id::unique("wrap")).expect("started");
        // 200 chars made by the shell, so the typed line stays short: three rows of 80.
        let ask = if cfg!(windows) {
            "echo ('q' * 200)\r"
        } else {
            "printf '%200s\\n' '' | tr ' ' q\r"
        };
        t.write(ask.as_bytes().to_vec());
        let long = "q".repeat(200);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            t.poll();
            let text = grid_text(&t.term.lock(), false);
            if text.lines().any(|l| l == long) {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "the line never came as one:\n{text}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
