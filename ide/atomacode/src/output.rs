//! The Output panel (docs/ATOMACODE_DESIGN.md §4.13–§4.16 and the Output states of §5). Each
//! [`Output`] is one channel (ADR 0009 decision 6): `rustudio`, `AtomaCode`, and later one per
//! language server or agent. The header's channel chip switches between them.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;

use egui::epaint::CornerRadius;
use egui::text::{CCursor, LayoutJob, TextFormat};
use egui::{
    Align2, Color32, CursorIcon, EventFilter, Galley, Id, Key, Mesh, Modifiers, Pos2, Rect,
    ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::link::Level;
use crate::paint::{self, ChipGlyph, ChipStyle};
use crate::rustudio::STUDIO_NAME;
use crate::theme;

/// The link as the Output panel and the link chip show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Waiting,
    Connected {
        name: String,
    },
    /// rustudio has another project open.
    Mismatch {
        other: String,
    },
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

/// Rows kept before the oldest are dropped.
const CAP: usize = 10_000;

/// The log file moves to `atomacode.1.log` past this size (ADR 0009 decision 6).
const LOG_MAX: u64 = 5 << 20;

/// Appends one line to `logs/atomacode.log` in the state folder: a UTC time, the level and
/// the text. A file over 5 MB first moves to `atomacode.1.log`, replacing the one there.
pub fn append_log(state: &std::path::Path, level: Level, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let dir = state.join("logs");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("atomacode.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = std::fs::rename(&path, dir.join("atomacode.1.log"));
    }
    let level = match level {
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(f, "{} {level} {text}", utc(now))
}

/// The local wall-clock time as `hh:mm:ss`, for Output rows; empty if the OS can't say.
/// std has no time zones, so this asks the OS (owner-approved `unsafe`, M13).
pub fn local_hms() -> String {
    #[cfg(windows)]
    let hms = {
        let mut t = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        // SAFETY: GetLocalTime only writes the SYSTEMTIME behind the valid pointer it gets.
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        Some((t.wHour, t.wMinute, t.wSecond))
    };
    #[cfg(unix)]
    let hms = {
        // SAFETY: `tm` is plain data (a null `tm_zone` is valid); time() and localtime_r()
        // write only through the valid pointers they get, and localtime_r is thread-safe.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let now = unsafe { libc::time(std::ptr::null_mut()) };
        let ok = !unsafe { libc::localtime_r(&now, &mut tm) }.is_null();
        ok.then_some((tm.tm_hour, tm.tm_min, tm.tm_sec))
    };
    #[cfg(not(any(windows, unix)))]
    let hms: Option<(u8, u8, u8)> = None;
    hms.map_or_else(String::new, |(h, m, s)| format!("{h:02}:{m:02}:{s:02}"))
}

/// `YYYY-MM-DDTHH:MM:SSZ` for seconds since 1970 (std has no calendar; the date is Howard
/// Hinnant's days-to-civil algorithm).
fn utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}
const ROW_H: f32 = theme::OUTPUT_ROW;
pub const HEADER_H: f32 = 28.0;

/// The bottom panel's tabs (ADR 0008 decision 3, §4.13): `OUTPUT`, then `PROBLEMS` (§4.27).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BottomTabs {
    /// 0 Output, 1 Problems.
    pub selected: usize,
    /// Shown after `PROBLEMS` in error colour when above zero.
    pub errors: usize,
}

pub const TAB_OUTPUT: usize = 0;
pub const TAB_PROBLEMS: usize = 1;
pub const TAB_TERMINAL: usize = 2;
/// The debugger (ADR 0021 decision 7).
pub const TAB_DEBUG: usize = 3;

/// The bottom panel's sheet (§4.13): the code-coloured backdrop, then bg.panel with 16px top
/// corners and a hairline top edge.
pub fn sheet(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, 0.0, theme::BG_CODE());
    let corners = CornerRadius {
        nw: 16,
        ne: 16,
        sw: 0,
        se: 0,
    };
    painter.rect_filled(rect, corners, theme::BG_PANEL());
    painter.add(Shape::line(
        top_edge(rect),
        Stroke::new(1.0, theme::LINE_HAIRLINE()),
    ));
}

/// The tab labels at the left of the 28px header, 16px apart from x = 16 (ADR 0008 decision
/// 3). The selected one is text.primary with a 2px mint underline; a click selects one.
/// Returns where the selected tab's own header starts.
pub fn bottom_tabs(ui: &mut Ui, header: Rect, tabs: &mut BottomTabs) -> f32 {
    let p = ui.painter().clone();
    let cy = header.center().y;
    let mut x = header.left() + 16.0;
    for (i, name) in ["Output", "Problems", "Terminal", "Debug"]
        .into_iter()
        .enumerate()
    {
        let selected = tabs.selected == i;
        let mut job = paint::micro_job(name, theme::TEXT_MUTED(), theme::MICRO_TRACKING);
        if i == TAB_PROBLEMS && tabs.errors > 0 {
            job.append(
                &tabs.errors.to_string(),
                6.0,
                TextFormat {
                    font_id: theme::semibold(theme::MICRO),
                    color: theme::ERROR(),
                    ..Default::default()
                },
            );
        }
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let r = Rect::from_min_size(pos2(x, header.top()), vec2(g.size().x, HEADER_H));
        let resp = ui.interact(r, Id::unique(("bottom-tab", i)), Sense::click());
        let colour = if selected {
            theme::TEXT_PRIMARY()
        } else if resp.hovered() {
            theme::TEXT_SECONDARY()
        } else {
            theme::TEXT_MUTED()
        };
        p.galley(pos2(x, cy - g.size().y / 2.0), g.clone(), colour);
        if selected {
            p.rect_filled(
                Rect::from_center_size(pos2(r.center().x, header.bottom() - 1.0), vec2(12.0, 2.0)),
                1.0,
                theme::ACCENT(),
            );
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            tabs.selected = i;
        }
        x += g.size().x + 16.0;
    }
    x
}

enum RowKind {
    Line {
        line: Line,
        /// The message with its location span in link colour, built once on push.
        job: LayoutJob,
    },
    Separator {
        text: String,
        connected: bool,
    },
}

struct Row {
    id: u64,
    kind: RowKind,
}

/// Keeps the last 10,000 rows (the cap row appears once lines are dropped), the warning and
/// error counts (integers kept up to date on push and drop), the follow-bottom state and
/// the "new lines" counter. Each row's `LayoutJob` is built once on push.
pub struct Output {
    rows: VecDeque<Row>,
    next_id: u64,
    dropped: bool,
    warnings: usize,
    errors: usize,
    /// The view is at the bottom and follows new lines.
    follow: bool,
    new_lines: usize,
    last_jumped: Option<u64>,
    /// Scroll the row with this id into the middle of the view on the next frame.
    reveal: Option<u64>,
    /// Scroll to this offset on the next frame (keyboard, the "new lines" chip).
    scroll_to: Option<f32>,
    want_focus: bool,
    /// When "waiting, no lines" began, for the orb's single turn (§6).
    waiting_since: Option<f64>,
    id: Id,
    /// The channel's name, shown on the header chip.
    pub name: String,
    /// The rustudio channel: the header and empty states follow the link.
    studio: bool,
    /// The print the rows' colours are from (`theme::generation`), once drawn.
    generation: Option<u64>,
}

impl Output {
    /// The rustudio channel.
    pub fn new() -> Self {
        Output::channel(STUDIO_NAME, true)
    }

    /// A channel that is not rustudio's: AtomaCode's own messages, or a program's stderr.
    pub fn channel(name: &str, studio: bool) -> Self {
        Output {
            name: name.to_owned(),
            studio,
            rows: VecDeque::new(),
            next_id: 0,
            dropped: false,
            warnings: 0,
            errors: 0,
            follow: true,
            new_lines: 0,
            last_jumped: None,
            reveal: None,
            scroll_to: None,
            want_focus: false,
            waiting_since: None,
            id: Id::unique(("output", name)),
            generation: None,
        }
    }

    fn add(&mut self, kind: RowKind) {
        self.next_id += 1;
        self.rows.push_back(Row {
            id: self.next_id,
            kind,
        });
        if !self.follow {
            self.new_lines += 1;
        }
        while self.rows.len() > CAP {
            if let Some(Row {
                kind: RowKind::Line { line, .. },
                ..
            }) = self.rows.pop_front()
            {
                self.count(line.level, false);
            }
            self.dropped = true;
        }
    }

    fn count(&mut self, level: Level, add: bool) {
        let n = match level {
            Level::Warn => &mut self.warnings,
            Level::Error => &mut self.errors,
            Level::Info => return,
        };
        *n = if add { *n + 1 } else { n.saturating_sub(1) };
    }

    pub fn push(&mut self, line: Line) {
        self.count(line.level, true);
        let job = message_job(&line);
        self.add(RowKind::Line { line, job });
    }

    /// A separator row: `RUSTUDIO CONNECTED · {PROJECT} · {hh:mm:ss}` (mint) when
    /// `connected` is `Some(project)`, else `RUSTUDIO DISCONNECTED · {hh:mm:ss}` (muted).
    /// `at` is local `hh:mm:ss`; an empty `at` leaves the time part out.
    pub fn push_separator(&mut self, connected: Option<&str>, at: &str) {
        let mut text = match connected {
            Some(p) => format!("{} connected · {p}", STUDIO_NAME),
            None => format!("{} disconnected", STUDIO_NAME),
        };
        if !at.is_empty() {
            text = format!("{text} · {at}");
        }
        self.add(RowKind::Separator {
            text,
            connected: connected.is_some(),
        });
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// The id that has keyboard focus while the panel does.
    pub fn id(&self) -> Id {
        self.id
    }

    /// F8 (`dir` = 1) / Shift+F8 (`dir` = -1): the next/previous row with a resolvable
    /// location (§5, §7), wrapping, as an action; marks that row as the last-jumped row
    /// (mint bar) and scrolls it into view.
    pub fn step(&mut self, dir: i32) -> Option<OutputAction> {
        let targets: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                matches!(
                    &self.rows[i].kind,
                    RowKind::Line {
                        line: Line {
                            target: Some(Target::File(..)),
                            ..
                        },
                        ..
                    }
                )
            })
            .collect();
        if targets.is_empty() {
            return None;
        }
        let current = self
            .last_jumped
            .and_then(|id| self.rows.iter().position(|r| r.id == id));
        let pick = match (current, dir > 0) {
            (None, true) => targets[0],
            (None, false) => *targets.last()?,
            (Some(c), true) => *targets.iter().find(|&&i| i > c).unwrap_or(&targets[0]),
            (Some(c), false) => *targets
                .iter()
                .rev()
                .find(|&&i| i < c)
                .unwrap_or(targets.last()?),
        };
        let row = &self.rows[pick];
        self.last_jumped = Some(row.id);
        self.reveal = Some(row.id);
        self.follow = false;
        match &row.kind {
            RowKind::Line {
                line:
                    Line {
                        target: Some(Target::File(p, l)),
                        ..
                    },
                ..
            } => Some(OutputAction::Jump(p.clone(), *l)),
            _ => None,
        }
    }

    /// Draws the whole panel body: the sheet with 16px top corners, the 28px header (micro
    /// label, channel chip, state tag, subtitle, counts), the static live edge while
    /// connected, rows, the empty states (with the waiting orb, which turns once over
    /// 1600 ms then holds), and the "new lines" chip. `status` and `port` drive the rustudio
    /// channel's header and empty states. `channels` are every channel's name; picking one
    /// in the chip's menu sets `selected`.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        status: &LinkStatus,
        port: u16,
        channels: &[&str],
        selected: &mut usize,
        tabs: &mut BottomTabs,
    ) -> Option<OutputAction> {
        let status = if self.studio {
            status
        } else {
            // Other channels have no link state: no live edge, tag or link empty states.
            &LinkStatus::Waiting
        };
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        sheet(&painter, rect);
        if matches!(status, LinkStatus::Connected { .. }) {
            live_edge(&painter, rect);
        }
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        self.header(ui, header, status, channels, selected, tabs);

        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let focus = ui.interact(body, self.id, Sense::focusable_noninteractive());
        if std::mem::take(&mut self.want_focus) {
            focus.request_focus();
        }
        if self.rows.is_empty() {
            if self.studio {
                self.empty_state(ui, body, status, port);
            } else {
                let p = ui.painter();
                let c = body.center();
                p.text(
                    c - vec2(0.0, 10.0),
                    Align2::CENTER_CENTER,
                    format!("Nothing from {} yet", self.name),
                    theme::ui_font(theme::BODY),
                    theme::TEXT_PRIMARY(),
                );
                p.text(
                    c + vec2(0.0, 10.0),
                    Align2::CENTER_CENTER,
                    "Settings problems and messages from the programs Atoma Code runs show here.",
                    theme::ui_font(theme::SMALL),
                    theme::TEXT_MUTED(),
                );
            }
            return None;
        }
        self.waiting_since = None;
        if focus.has_focus() {
            let filter = EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(self.id, filter));
            self.keys(ui, body.height());
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body));
        let action = self.rows_ui(&mut child, body);
        if !self.follow && self.new_lines > 0 {
            self.new_lines_chip(ui, body);
        }
        action
    }

    /// The channel chip: the channel's name and a down chevron; a click opens a menu of
    /// channels. Returns its width.
    fn channel_chip(
        &self,
        ui: &mut Ui,
        x: f32,
        header: Rect,
        channels: &[&str],
        selected: &mut usize,
    ) -> f32 {
        let mut chip_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    pos2(x, header.top()),
                    pos2(header.right() - 160.0, header.bottom()),
                ))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        let style = ChipStyle {
            fill: theme::BG_RAISED(),
            border: theme::LINE_STRONG(),
            text: theme::TEXT_SECONDARY(),
            hover_fill: Some(theme::BG_PILL()),
        };
        let resp = paint::chip(
            &mut chip_ui,
            18.0,
            style,
            ChipGlyph::Chevron,
            &self.name,
            Sense::click(),
            None,
        )
        .on_hover_text("Switch channel");
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        egui::Popup::menu(&resp).show(|ui| {
            for (i, name) in channels.iter().enumerate() {
                if ui.selectable_label(i == *selected, *name).clicked() {
                    *selected = i;
                }
            }
        });
        resp.rect.width()
    }

    fn header(
        &self,
        ui: &mut Ui,
        header: Rect,
        status: &LinkStatus,
        channels: &[&str],
        selected: &mut usize,
        tabs: &mut BottomTabs,
    ) {
        let p = &ui.painter().clone();
        let cy = header.center().y;
        let micro = |p: &egui::Painter, x: f32, text: &str, c: Color32| {
            let g = p.layout_job(paint::micro_job(text, c, theme::MICRO_TRACKING));
            let w = g.size().x;
            p.galley(pos2(x, cy - g.size().y / 2.0), g, c);
            w
        };
        let mut x = bottom_tabs(ui, header, tabs);
        x += self.channel_chip(ui, x, header, channels, selected) + 8.0;
        let small = theme::ui_font(theme::SMALL);
        let (tag, tag_c, sub, sub_c) = match status {
            _ if !self.studio => ("", theme::TEXT_MUTED(), String::new(), theme::TEXT_MUTED()),
            LinkStatus::Connected { name } => (
                "Live",
                theme::ACCENT(),
                name.clone(),
                theme::TEXT_SECONDARY(),
            ),
            LinkStatus::Waiting => (
                "Offline",
                theme::TEXT_MUTED(),
                format!("{STUDIO_NAME} not connected"),
                theme::TEXT_MUTED(),
            ),
            LinkStatus::PortBusy => (
                "Offline",
                theme::TEXT_MUTED(),
                "port busy".to_owned(),
                theme::ERROR(),
            ),
            LinkStatus::Mismatch { other } => {
                // The amber link chip of §4.4 in place of the tag and subtitle.
                let mut chip_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(Rect::from_min_max(
                            pos2(x, header.top()),
                            pos2(header.right() - 160.0, header.bottom()),
                        ))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                paint::chip(
                    &mut chip_ui,
                    18.0,
                    ChipStyle {
                        fill: theme::WARN_WASH(),
                        border: theme::WARN_LINE(),
                        text: theme::WARN(),
                        hover_fill: None,
                    },
                    ChipGlyph::Dot(theme::WARN()),
                    &format!("Project mismatch · {other}"),
                    Sense::hover(),
                    None,
                );
                ("", theme::TEXT_MUTED(), String::new(), theme::TEXT_MUTED())
            }
        };
        if !tag.is_empty() {
            x += micro(p, x, tag, tag_c) + 8.0;
            p.text(pos2(x, cy), Align2::LEFT_CENTER, sub, small.clone(), sub_c);
        }
        // Counts, right-aligned.
        let part = |n: usize, one: &str, many: &str, c: Color32| {
            let colour = if n == 0 { theme::TEXT_MUTED() } else { c };
            (format!("{n} {}", if n == 1 { one } else { many }), colour)
        };
        let (w, wc) = part(self.warnings, "warning", "warnings", theme::WARN());
        let (e, ec) = part(self.errors, "error", "errors", theme::ERROR());
        let mut job = LayoutJob::default();
        job.append(&w, 0.0, TextFormat::simple(small.clone(), wc));
        job.append(
            " · ",
            0.0,
            TextFormat::simple(small.clone(), theme::TEXT_MUTED()),
        );
        job.append(&e, 0.0, TextFormat::simple(small, ec));
        let g = p.layout_job(job);
        p.galley(
            pos2(header.right() - 12.0 - g.size().x, cy - g.size().y / 2.0),
            g,
            theme::TEXT_MUTED(),
        );
    }

    fn empty_state(&mut self, ui: &mut Ui, body: Rect, status: &LinkStatus, port: u16) {
        let p = ui.painter();
        let c = body.center();
        let small = theme::ui_font(theme::SMALL);
        let (dot, title, caption) = match status {
            LinkStatus::Waiting => {
                let now = ui.input(|i| i.time);
                let start = *self.waiting_since.get_or_insert(now);
                let t = ((now - start) / 1.6).min(1.0) as f32;
                if t < 1.0 {
                    ui.ctx().request_repaint();
                }
                let angle = TAU * egui::emath::easing::cubic_out(t);
                let label = format!("Waiting for {STUDIO_NAME}");
                let font = theme::semibold(theme::BODY);
                let g = p.layout_no_wrap(label, font, theme::TEXT_PRIMARY());
                let pill = Rect::from_center_size(
                    c - vec2(0.0, 10.0),
                    vec2(8.0 + 28.0 + 10.0 + g.size().x + 18.0, 44.0),
                );
                p.rect_filled(pill, 0.0, theme::BG_SURFACE());
                p.rect_stroke(
                    pill,
                    0.0,
                    Stroke::new(1.0, theme::LINE_HAIRLINE()),
                    StrokeKind::Inside,
                );
                let orb_c = pos2(pill.left() + 8.0 + 14.0, pill.center().y);
                paint::orb(p, orb_c, 28.0, 90, angle, theme::TEXT_CODE(), (0.25, 0.85));
                p.galley(
                    pos2(orb_c.x + 14.0 + 10.0, pill.center().y - g.size().y / 2.0),
                    g,
                    theme::TEXT_PRIMARY(),
                );
                p.text(
                    pos2(c.x, pill.bottom() + 14.0),
                    Align2::CENTER_CENTER,
                    format!("Output streams here once {STUDIO_NAME} connects."),
                    small,
                    theme::TEXT_MUTED(),
                );
                return;
            }
            LinkStatus::Connected { name } => (
                theme::ACCENT(),
                format!("Connected to {name}"),
                "Output appears here when scripts run.".to_owned(),
            ),
            LinkStatus::PortBusy => (
                theme::ERROR(),
                format!("{STUDIO_NAME} can't connect"),
                format!("Port {port} is already in use by another program."),
            ),
            LinkStatus::Mismatch { other } => (
                theme::WARN(),
                format!("{STUDIO_NAME} has {other} open"),
                "Lines from it still show here. Links open only files in this folder.".to_owned(),
            ),
        };
        self.waiting_since = None;
        let g = p.layout_no_wrap(title, theme::ui_font(theme::BODY), theme::TEXT_PRIMARY());
        let w = 6.0 + 8.0 + g.size().x;
        let left = c.x - w / 2.0;
        p.circle_filled(pos2(left + 3.0, c.y - 10.0), 3.0, dot);
        p.galley(
            pos2(left + 14.0, c.y - 10.0 - g.size().y / 2.0),
            g,
            theme::TEXT_PRIMARY(),
        );
        p.text(
            pos2(c.x, c.y + 10.0),
            Align2::CENTER_CENTER,
            caption,
            small,
            theme::TEXT_MUTED(),
        );
    }

    /// Up/Down/PageUp/PageDown/Home scroll; End scrolls to the bottom and follows (§7).
    fn keys(&mut self, ui: &Ui, view_h: f32) {
        let state =
            egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id(self.id.with("rows")));
        let y = state.map_or(0.0, |s| s.clamped_offset().y);
        let pressed = |k: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        let page = (view_h - ROW_H).max(ROW_H);
        let total = self.display_rows() as f32 * ROW_H;
        if pressed(Key::End) {
            self.scroll_to = Some(total);
            self.follow = true;
            self.new_lines = 0;
        } else if pressed(Key::Home) {
            self.scroll_to = Some(0.0);
        } else if pressed(Key::ArrowUp) {
            self.scroll_to = Some((y - ROW_H).max(0.0));
        } else if pressed(Key::ArrowDown) {
            self.scroll_to = Some(y + ROW_H);
        } else if pressed(Key::PageUp) {
            self.scroll_to = Some((y - page).max(0.0));
        } else if pressed(Key::PageDown) {
            self.scroll_to = Some(y + page);
        }
    }

    fn display_rows(&self) -> usize {
        self.rows.len() + usize::from(self.dropped)
    }

    fn rows_ui(&mut self, ui: &mut Ui, body: Rect) -> Option<OutputAction> {
        let now = theme::generation(ui.ctx());
        if self.generation.replace(now).is_some_and(|g| g != now) {
            // The print changed: each message again, in its colours.
            for row in &mut self.rows {
                if let RowKind::Line { line, job } = &mut row.kind {
                    *job = message_job(line);
                }
            }
        }
        let mut area = ScrollArea::both()
            .id_salt(self.id.with("rows"))
            .auto_shrink([false; 2])
            .stick_to_bottom(true);
        let cap_row = usize::from(self.dropped);
        if let Some(id) = self.reveal.take()
            && let Some(i) = self.rows.iter().position(|r| r.id == id)
        {
            let y = (i + cap_row) as f32 * ROW_H - (body.height() - ROW_H) / 2.0;
            area = area.vertical_scroll_offset(y.max(0.0));
        }
        if let Some(y) = self.scroll_to.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut action = None;
        let n = self.display_rows();
        let out = area.show_rows(ui, ROW_H, n, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for i in range {
                let width = ui.available_width().max(body.width());
                let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::click());
                if cap_row == 1 && i == 0 {
                    separator(
                        ui,
                        rect,
                        "Older lines removed · keeps the last 10,000",
                        theme::TEXT_MUTED(),
                    );
                    continue;
                }
                let row = &self.rows[i - cap_row];
                match &row.kind {
                    RowKind::Separator { text, connected } => {
                        let c = if *connected {
                            theme::ACCENT()
                        } else {
                            theme::TEXT_MUTED()
                        };
                        separator(ui, rect, text, c);
                    }
                    RowKind::Line { line, job } => {
                        let galley = ui.fonts_mut(|f| f.layout_job(job.clone()));
                        let jumped = self.last_jumped == Some(row.id);
                        if let Some(a) = line_row(ui, rect, &resp, line, galley, jumped) {
                            if matches!(a, OutputAction::Jump(..)) {
                                self.last_jumped = Some(row.id);
                            }
                            action = Some(a);
                        }
                    }
                }
            }
        });
        let at_bottom =
            out.state.clamped_offset().y + out.inner_rect.height() >= out.content_size.y - 1.0;
        self.follow = at_bottom;
        if at_bottom {
            self.new_lines = 0;
        }
        action
    }

    fn new_lines_chip(&mut self, ui: &mut Ui, body: Rect) {
        let label = format!("{} new lines", self.new_lines);
        let g =
            ui.painter()
                .layout_no_wrap(label, theme::ui_font(theme::SMALL), theme::TEXT_PRIMARY());
        let size = vec2(10.0 + g.size().x + 6.0 + 8.0 + 10.0, 22.0);
        let rect = Rect::from_min_size(body.max - size - vec2(8.0, 8.0), size);
        let resp = ui.interact(rect, self.id.with("new-lines"), Sense::click());
        let p = ui.painter();
        p.rect_filled(rect, 0.0, theme::BG_PILL());
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(1.0, theme::LINE_STRONG()),
            StrokeKind::Inside,
        );
        let gw = g.size().x;
        p.galley(
            pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0),
            g,
            theme::TEXT_PRIMARY(),
        );
        paint::down_chevron(
            p,
            pos2(rect.left() + 10.0 + gw + 6.0 + 4.0, rect.center().y),
            theme::TEXT_SECONDARY(),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() {
            self.scroll_to = Some(self.display_rows() as f32 * ROW_H);
            self.follow = true;
            self.new_lines = 0;
        }
    }
}

/// The message part of a row: level colour, with the location span in link colour when it
/// resolves to a file (§4.14: rows with no resolvable location get no link styling).
fn message_job(line: &Line) -> LayoutJob {
    let font = theme::mono(theme::OUTPUT_SIZE);
    let colour = match line.level {
        Level::Info => theme::TEXT_CODE(),
        Level::Warn => theme::WARN(),
        Level::Error => theme::ERROR(),
    };
    let mut job = LayoutJob::default();
    let text = &line.text;
    let resolvable = matches!(line.target, Some(Target::File(..)));
    let span = line.span.clone().filter(|s| {
        resolvable
            && s.end <= text.len()
            && text.is_char_boundary(s.start)
            && text.is_char_boundary(s.end)
    });
    let fmt = |c| TextFormat {
        line_height: Some(ROW_H),
        ..TextFormat::simple(font.clone(), c)
    };
    match span {
        Some(s) => {
            job.append(&text[..s.start], 0.0, fmt(colour));
            job.append(&text[s.clone()], 0.0, fmt(theme::LINK()));
            job.append(&text[s.end..], 0.0, fmt(colour));
        }
        None => job.append(text, 0.0, fmt(colour)),
    }
    job
}

/// One Output line row (§4.14). Returns the action a click asked for.
fn line_row(
    ui: &Ui,
    rect: Rect,
    resp: &egui::Response,
    line: &Line,
    galley: Arc<Galley>,
    jumped: bool,
) -> Option<OutputAction> {
    let p = ui.painter();
    match line.level {
        Level::Warn => {
            p.rect_filled(rect, 0.0, theme::WARN_WASH());
        }
        Level::Error => {
            p.rect_filled(rect, 0.0, theme::ERROR_WASH());
        }
        Level::Info => {}
    }
    if jumped {
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(2.0, ROW_H)),
            0.0,
            theme::ACCENT(),
        );
    }
    let cy = rect.center().y;
    let time = line.at.get(..8).unwrap_or(&line.at);
    p.text(
        pos2(rect.left() + 8.0, cy),
        Align2::LEFT_CENTER,
        time,
        theme::mono(theme::OUTPUT_SIZE),
        theme::TEXT_MUTED(),
    );
    let glyph = pos2(rect.left() + 8.0 + 64.0 + 7.0, cy);
    match line.level {
        Level::Warn => paint::warn_glyph(p, glyph),
        Level::Error => paint::error_glyph(p, glyph),
        Level::Info => {}
    }
    let origin = pos2(rect.left() + 8.0 + 64.0 + 14.0, cy - galley.size().y / 2.0);
    let span_x = line.span.as_ref().map(|s| {
        let chars = |b: usize| line.text.get(..b).map_or(0, |t| t.chars().count());
        let x = |b| galley.pos_from_cursor(CCursor::new(chars(b))).min.x;
        (x(s.start), x(s.end))
    });
    p.galley(origin, galley, theme::TEXT_CODE());

    let target = line.target.as_ref()?;
    match target {
        Target::File(path, l) => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if let Some((a, b)) = span_x {
                    let y = origin.y + ROW_H - 3.0;
                    p.hline(
                        origin.x + a..=origin.x + b,
                        y,
                        Stroke::new(1.0, theme::LINK()),
                    );
                }
            }
            let tip = format!("Open {}:{l}", path.display());
            if resp.clone().on_hover_text(tip).clicked() {
                return Some(OutputAction::Jump(path.clone(), *l));
            }
        }
        Target::NotInFolder(loc) => {
            let tip = format!("Not in this folder: {loc}");
            if resp.clone().on_hover_text(tip).clicked() {
                return Some(OutputAction::NotInFolder(loc.clone()));
            }
        }
    }
    None
}

/// A centred micro label between 1px rules (§4.14 separator and cap rows).
fn separator(ui: &Ui, rect: Rect, text: &str, colour: Color32) {
    let p = ui.painter();
    let g = p.layout_job(paint::micro_job(text, colour, theme::MICRO_TRACKING));
    let w = g.size().x;
    let c = rect.center();
    p.galley(pos2(c.x - w / 2.0, c.y - g.size().y / 2.0), g, colour);
    let s = Stroke::new(1.0, theme::LINE_HAIRLINE());
    p.hline(rect.left() + 16.0..=c.x - w / 2.0 - 12.0, c.y, s);
    p.hline(c.x + w / 2.0 + 12.0..=rect.right() - 16.0, c.y, s);
}

/// The sheet's top edge: corner arc, straight line, corner arc (§4.13).
fn top_edge(rect: Rect) -> Vec<Pos2> {
    let r = 0.0; // square since ADR 0015
    let arc = |cx: f32, from: f32, to: f32| {
        (0..=8).map(move |i| {
            let a = from + (to - from) * i as f32 / 8.0;
            pos2(cx + r * a.cos(), rect.top() + r + r * a.sin())
        })
    };
    let pi = std::f32::consts::PI;
    let y = rect.top() + 0.5;
    let mut pts: Vec<Pos2> = arc(rect.left() + r, pi, 1.5 * pi).collect();
    pts.push(pos2(rect.left() + r, y));
    pts.push(pos2(rect.right() - r, y));
    pts.extend(arc(rect.right() - r, 1.5 * pi, 2.0 * pi));
    pts
}

/// The static live edge while connected: a 1px mint line on the straight top segment,
/// alpha 0 at the ends and 0.5 in the middle, over a 10px mint spill from 6% to 0.
fn live_edge(p: &egui::Painter, rect: Rect) {
    let (l, r, y) = (rect.left() + 16.0, rect.right() - 16.0, rect.top() + 0.5);
    let m = (l + r) / 2.0;
    let mut mesh = Mesh::default();
    let mint = |a: f32| theme::ACCENT().gamma_multiply(a);
    for (x, a) in [(l, 0.0), (m, 0.5), (r, 0.0)] {
        mesh.colored_vertex(pos2(x, y - 0.5), mint(a));
        mesh.colored_vertex(pos2(x, y + 0.5), mint(a));
    }
    for k in 0..2u32 {
        let b = 2 * k;
        mesh.add_triangle(b, b + 1, b + 2);
        mesh.add_triangle(b + 1, b + 3, b + 2);
    }
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(pos2(l, y + 0.5), mint(0.06));
    mesh.colored_vertex(pos2(r, y + 0.5), mint(0.06));
    mesh.colored_vertex(pos2(l, y + 10.5), Color32::TRANSPARENT);
    mesh.colored_vertex(pos2(r, y + 10.5), Color32::TRANSPARENT);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base + 1, base + 3, base + 2);
    p.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(level: Level, target: Option<Target>) -> Line {
        Line {
            level,
            at: "12:04:31.118".into(),
            text: "ServerScriptService.Main:12: boom".into(),
            span: Some(0..27),
            target,
        }
    }

    fn file(n: usize) -> Option<Target> {
        Some(Target::File(PathBuf::from(format!("f{n}.luau")), n))
    }

    #[test]
    fn counts_and_cap() {
        let mut o = Output::new();
        o.push(line(Level::Warn, None));
        for _ in 0..CAP {
            o.push(line(Level::Error, None));
        }
        assert_eq!(
            (o.warnings, o.errors),
            (0, CAP),
            "the dropped warning is uncounted"
        );
        assert!(o.dropped);
        assert_eq!(o.rows.len(), CAP);
        assert_eq!(o.display_rows(), CAP + 1, "plus the cap row");
    }

    #[test]
    fn f8_steps_through_resolvable_rows_and_wraps() {
        let mut o = Output::new();
        assert_eq!(o.step(1), None);
        o.push(line(Level::Info, None));
        o.push(line(Level::Error, file(1)));
        o.push(line(Level::Error, Some(Target::NotInFolder("X:1".into()))));
        o.push_separator(Some("Castle"), "");
        o.push(line(Level::Warn, file(2)));
        let jump = |n: usize| Some(OutputAction::Jump(PathBuf::from(format!("f{n}.luau")), n));
        assert_eq!(o.step(1), jump(1));
        assert_eq!(o.step(1), jump(2), "skips unresolvable rows");
        assert_eq!(o.step(1), jump(1), "wraps");
        assert_eq!(o.step(-1), jump(2), "and back");
        let mut o2 = Output::new();
        o2.push(line(Level::Error, file(1)));
        o2.push(line(Level::Error, file(2)));
        assert_eq!(o2.step(-1), jump(2), "Shift+F8 first: the last row");
    }

    #[test]
    fn local_time_is_hh_mm_ss() {
        let t = local_hms();
        let parts: Vec<u32> = t.split(':').map(|p| p.parse().unwrap()).collect();
        assert_eq!((t.len(), parts.len()), (8, 3), "{t}");
        assert!(parts[0] < 24 && parts[1] < 60 && parts[2] < 61, "{t}");
    }

    #[test]
    fn separator_texts() {
        let mut o = Output::new();
        o.push_separator(Some("Castle"), "12:00:01");
        o.push_separator(None, "");
        let texts: Vec<String> = o
            .rows
            .iter()
            .map(|r| match &r.kind {
                RowKind::Separator { text, .. } => text.to_uppercase(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            texts,
            [
                "RUSTUDIO CONNECTED · CASTLE · 12:00:01",
                "RUSTUDIO DISCONNECTED"
            ]
        );
    }

    #[test]
    fn message_job_styles_the_span_and_survives_bad_spans() {
        let job = message_job(&line(Level::Error, file(1)));
        assert_eq!(job.sections.len(), 3);
        assert_eq!(job.sections[1].format.color, theme::LINK());
        let unresolved = line(Level::Error, Some(Target::NotInFolder("X:1".into())));
        assert_eq!(
            message_job(&unresolved).sections.len(),
            1,
            "no link styling"
        );
        let mut bad = line(Level::Info, file(1));
        bad.text = "é".into();
        bad.span = Some(1..2); // inside a char
        assert_eq!(message_job(&bad).sections.len(), 1);
    }

    #[test]
    fn log_file_has_utc_times_and_rotates() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z", "a leap day");
        let state = std::env::temp_dir().join(format!("atomacode-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&state);
        append_log(&state, Level::Error, "settings.toml:2: bad").unwrap();
        append_log(&state, Level::Info, "second").unwrap();
        let log = state.join("logs").join("atomacode.log");
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].ends_with("Z error settings.toml:2: bad"),
            "{}",
            lines[0]
        );
        // Over the limit, the next line starts a new file.
        std::fs::write(&log, vec![b'x'; LOG_MAX as usize + 1]).unwrap();
        append_log(&state, Level::Warn, "fresh").unwrap();
        assert!(
            std::fs::read_to_string(&log)
                .unwrap()
                .ends_with("warn fresh\n")
        );
        assert!(state.join("logs").join("atomacode.1.log").exists());
        let _ = std::fs::remove_dir_all(&state);
    }

    #[test]
    fn panel_renders_every_state_and_clicks_jump() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut o = Output::new();
        let mut selected = 0;
        let mut tabs = BottomTabs::default();
        let mut frame = |o: &mut Output, status: &LinkStatus, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut action = None;
            let channels = [STUDIO_NAME, "Atoma Code"];
            let mut out = ctx.run_ui(input, |ui| {
                action = o.ui(ui, status, 47801, &channels, &mut selected, &mut tabs)
            });
            out.textures_delta.clear();
            action
        };
        let mut app = Output::channel("Atoma Code", false);
        frame(
            &mut app,
            &LinkStatus::Connected {
                name: "Castle".into(),
            },
            vec![],
        );
        app.push(line(Level::Warn, None));
        frame(&mut app, &LinkStatus::Waiting, vec![]);
        for s in [
            LinkStatus::Waiting,
            LinkStatus::Connected {
                name: "Castle".into(),
            },
            LinkStatus::PortBusy,
            LinkStatus::Mismatch {
                other: "Other".into(),
            },
        ] {
            frame(&mut o, &s, vec![]);
        }
        o.push(line(Level::Error, file(7)));
        let s = LinkStatus::Connected {
            name: "Castle".into(),
        };
        frame(&mut o, &s, vec![]);
        // Click the first row (header 28px, row 18px).
        let p = pos2(200.0, 28.0 + 9.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&mut o, &s, vec![egui::Event::PointerMoved(p), button(true)]);
        let a = frame(&mut o, &s, vec![button(false)]);
        assert_eq!(a, Some(OutputAction::Jump(PathBuf::from("f7.luau"), 7)));
        assert!(o.last_jumped.is_some(), "the clicked row gets the mint bar");
    }
}
