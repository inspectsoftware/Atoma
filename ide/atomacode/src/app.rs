//! The application shell: panels, status bar, link chip, heroes, unsaved-changes sheet,
//! shortcuts, window title and close handling (docs/ATOMACODE_DESIGN.md §2, §4.1–§4.4,
//! §4.17, §4.19, §5–§7).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{
    Align, Align2, Color32, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, RichText,
    Sense, Stroke, Ui, ViewportCommand, vec2,
};

use crate::commands::{self, Command, Palette};
use crate::editor::{Editors, Status};
use crate::files::{FileTree, Watcher};
use crate::link::{Link, LinkEvent};
use crate::output::{self, LinkStatus, Output, OutputAction, Target};
use crate::paint::{self, ChipGlyph, ChipStyle, PillKind, PillSize};
use crate::rustudio::{self, InstanceTree, STUDIO_NAME};
use crate::{Args, theme};

/// The open folder and everything derived from it.
struct Folder {
    root: PathBuf,
    name: String,
    files: FileTree,
    instances: InstanceTree,
    watcher: Option<Watcher>,
}

/// The unsaved-changes sheet (§4.19).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sheet {
    CloseTab(usize),
    Quit,
}

/// What rustudio last said about itself on the link.
struct Hello {
    project: String,
    name: String,
}

/// Test harness state for `--screenshot`.
struct Shot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    /// Set by the screenshot callback once the file is written.
    done: Arc<AtomicBool>,
}

pub struct App {
    folder: Option<Folder>,
    editors: Editors,
    link: Link,
    port_busy: bool,
    retrying: bool,
    hello: Option<Hello>,
    connected_at: Option<Instant>,
    output: Output,
    side_tab: usize,
    show_side: bool,
    show_output: bool,
    status: Option<(Status, Instant)>,
    caret: Option<(usize, usize)>,
    /// Set by Ctrl+Shift+E; cleared by Esc, opening a file, a jump or a click.
    tree_focus: bool,
    sheet: Option<Sheet>,
    sheet_error: Option<String>,
    /// The command palette (Ctrl+Shift+P, §4.20).
    palette: Palette,
    quit_confirmed: bool,
    title: String,
    first_frame: bool,
    shot: Option<Shot>,
}

const INFO_STATUS: Duration = Duration::from_secs(3);
const ERROR_STATUS: Duration = Duration::from_secs(4);
const BEAM_LAP: f32 = 0.9;

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        let ctx = cc.egui_ctx.clone();
        let mut app = App {
            folder: None,
            editors: Editors::new(),
            link: Link::start(args.port, ctx.clone()),
            port_busy: false,
            retrying: false,
            hello: None,
            connected_at: None,
            output: Output::new(),
            side_tab: 0,
            show_side: true,
            show_output: true,
            status: None,
            caret: None,
            tree_focus: false,
            sheet: None,
            sheet_error: None,
            palette: Palette::default(),
            quit_confirmed: false,
            title: String::new(),
            first_frame: true,
            shot: args.screenshot.map(|path| Shot {
                path,
                frames: 0,
                requested: false,
                done: Arc::new(AtomicBool::new(false)),
            }),
        };
        if let Some(dir) = args.folder {
            app.open_folder(dir, &ctx);
        }
        app
    }

    fn set_status(&mut self, text: impl Into<String>, error: bool) {
        self.status = Some((
            Status {
                text: text.into(),
                error,
            },
            Instant::now(),
        ));
    }

    fn post(&mut self, s: Status) {
        self.status = Some((s, Instant::now()));
    }

    fn link_status(&self) -> LinkStatus {
        if self.port_busy {
            return LinkStatus::PortBusy;
        }
        match (&self.hello, &self.folder) {
            (None, _) => LinkStatus::Waiting,
            (Some(h), Some(f)) if !same_folder(&h.project, &f.root) => LinkStatus::Mismatch {
                other: h.name.clone(),
            },
            (Some(h), _) => LinkStatus::Connected {
                name: h.name.clone(),
            },
        }
    }

    // ------------------------------------------------------------------ folder

    fn pick_folder(&mut self, ctx: &egui::Context) {
        if let Some(dir) = rfd::FileDialog::new()
            .set_title("Open folder")
            .pick_folder()
        {
            self.open_folder(dir, ctx);
        }
    }

    fn open_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let root = match clean_canonical(&dir) {
            Some(p) if p.is_dir() => p,
            _ => {
                self.set_status(
                    format!("Couldn't open {}: not a folder", dir.display()),
                    true,
                );
                return;
            }
        };
        if self.editors.any_dirty() {
            self.set_status(
                "Save or close your changed files before opening another folder.",
                true,
            );
            return;
        }
        while !self.editors.bufs.is_empty() {
            self.editors.close(0);
        }
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        let watcher = match Watcher::start(&root, ctx.clone()) {
            Ok(w) => Some(w),
            Err(e) => {
                self.set_status(
                    format!("Can't watch {name}: {e}. Changes made outside AtomaCode won't show."),
                    true,
                );
                None
            }
        };
        self.folder = Some(Folder {
            files: FileTree::new(root.clone()),
            instances: InstanceTree::new(&root),
            watcher,
            name,
            root,
        });
    }

    fn open_file(&mut self, path: &Path) {
        self.tree_focus = false;
        if let Err(e) = self.editors.open(path) {
            let error = !e.contains("not UTF-8 text");
            self.set_status(e, error);
        }
    }

    // ------------------------------------------------------------------ background events

    fn poll_watcher(&mut self) {
        let Some(folder) = self.folder.as_mut() else {
            return;
        };
        let Some(w) = folder.watcher.as_ref() else {
            return;
        };
        let changed = w.drain();
        if changed.is_empty() {
            return;
        }
        folder.files.on_changed(&changed);
        folder.instances.on_changed(&changed);
        let msgs = self.editors.on_disk_changed(&changed);
        if let Some(last) = msgs.into_iter().last() {
            self.post(last);
        }
    }

    fn poll_link(&mut self, ctx: &egui::Context) {
        for ev in self.link.drain() {
            match ev {
                LinkEvent::Listening => {
                    self.port_busy = false;
                    self.retrying = false;
                }
                LinkEvent::BindFailed(_) => {
                    if self.retrying {
                        self.set_status(format!("Port {} is still busy.", self.link.port()), true);
                    }
                    self.port_busy = true;
                    self.retrying = false;
                }
                LinkEvent::Connected { project, name } => {
                    self.output.push_separator(Some(&name), "");
                    let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
                    self.connected_at = focused.then(Instant::now);
                    self.hello = Some(Hello { project, name });
                }
                LinkEvent::Disconnected => {
                    if self.hello.take().is_some() {
                        self.output.push_separator(None, "");
                    }
                    self.connected_at = None;
                }
                LinkEvent::Line { level, at, text } => {
                    let line = self.output_line(level, at, text);
                    self.output.push(line);
                }
            }
        }
    }

    fn output_line(&self, level: crate::link::Level, at: String, text: String) -> output::Line {
        let Some(loc) = rustudio::parse_location(&text) else {
            return output::Line {
                level,
                at,
                text,
                span: None,
                target: None,
            };
        };
        let file = self
            .folder
            .as_ref()
            .and_then(|f| rustudio::resolve_location(&loc, f.instances.sourcemap(), &f.root));
        let target = match file {
            Some(p) => Target::File(p, loc.line),
            None => Target::NotInFolder(format!("{}:{}", loc.target, loc.line)),
        };
        output::Line {
            level,
            at,
            span: Some(loc.span.clone()),
            text,
            target: Some(target),
        }
    }

    fn act(&mut self, action: OutputAction) {
        match action {
            OutputAction::Jump(path, line) => {
                self.tree_focus = false;
                match self.editors.jump_to(&path, line, 1) {
                    Ok(Some(s)) => self.post(s),
                    Ok(None) => {}
                    Err(e) => self.set_status(e, true),
                }
            }
            OutputAction::NotInFolder(loc) => {
                self.set_status(format!("Not in this folder: {loc}"), true)
            }
        }
    }

    // ------------------------------------------------------------------ input

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.sheet.is_some() || self.palette.open {
            return;
        }
        // The registry's shortcuts, most specific first (commands::shortcuts).
        for (shortcut, command) in commands::shortcuts() {
            if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) {
                self.run(command, ctx);
            }
        }
        // Esc with nothing focused returns to the editor (TextEdit itself drops focus on Esc).
        let esc =
            ctx.input(|i| i.key_pressed(Key::Escape)) && ctx.memory(|m| m.focused().is_none());
        if esc && self.editors.active.is_some() {
            self.tree_focus = false;
            self.editors.focus_code();
        }
        // A click anywhere ends "the tree has focus" for the Ctrl+Shift+E toggle.
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.tree_focus = false;
        }
    }

    /// Runs a registry command (§7, §4.20), from its shortcut or the command palette.
    fn run(&mut self, command: Command, ctx: &egui::Context) {
        match command {
            Command::Palette => self.palette.show(),
            Command::OpenFolder => self.pick_folder(ctx),
            Command::Save => {
                if let Some(s) = self.editors.save_active() {
                    self.post(s);
                }
            }
            Command::SaveAll => {
                let dirty = self.editors.dirty_names().len();
                match self.editors.save_all().first() {
                    Some((name, e)) => self.set_status(format!("Couldn't save {name}: {e}"), true),
                    None if dirty == 1 => self.set_status("Saved 1 file", false),
                    None if dirty > 1 => self.set_status(format!("Saved {dirty} files"), false),
                    None => {}
                }
            }
            Command::CloseTab => {
                if let Some(idx) = self.editors.active
                    && let Some(dirty) = self.editors.request_close(idx)
                {
                    self.sheet = Some(Sheet::CloseTab(dirty));
                }
            }
            Command::NextTab => self.editors.cycle(1),
            Command::PrevTab => self.editors.cycle(-1),
            Command::Find => self.editors.open_find(false),
            Command::Replace => self.editors.open_find(true),
            Command::FindNext => self.editors.find_step(true),
            Command::FindPrev => self.editors.find_step(false),
            Command::ToggleSide => self.show_side = !self.show_side,
            Command::ToggleOutput => self.show_output = !self.show_output,
            Command::FocusTree => {
                // Pressed again while the tree still has focus: switch Files <-> Instances (§7).
                if self.show_side && self.tree_focus {
                    self.side_tab = 1 - self.side_tab;
                }
                self.tree_focus = true;
                self.show_side = true;
                if let Some(f) = self.folder.as_mut() {
                    if self.side_tab == 0 {
                        f.files.request_focus();
                    } else {
                        f.instances.request_focus();
                    }
                }
            }
            Command::ShowFiles | Command::ShowInstances => {
                self.show_side = true;
                self.side_tab = usize::from(command == Command::ShowInstances);
            }
            Command::FocusOutput => {
                self.show_output = true;
                self.output.request_focus();
            }
            Command::NextLocation | Command::PrevLocation => {
                let dir = if command == Command::NextLocation {
                    1
                } else {
                    -1
                };
                if let Some(a) = self.output.step(dir) {
                    self.act(a);
                }
            }
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !self.quit_confirmed && self.editors.any_dirty() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.sheet = Some(Sheet::Quit);
            self.sheet_error = None;
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let mut t = String::new();
        if self.editors.any_dirty() {
            t.push_str("● ");
        }
        if let Some(f) = &self.folder {
            if let Some(p) = self.editors.active_path() {
                t.push_str(&file_name(p));
                t.push_str(" — ");
            }
            t.push_str(&f.name);
            t.push_str(" — ");
        }
        t.push_str("AtomaCode");
        if t != self.title {
            ctx.send_viewport_cmd(ViewportCommand::Title(t.clone()));
            self.title = t;
        }
    }

    // ------------------------------------------------------------------ panels

    fn status_bar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let rect = ui.max_rect();
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, theme::LINE_HAIRLINE),
        );
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            // Folder chip (§4.3).
            let (label, color) = match &self.folder {
                Some(f) => (f.name.clone(), theme::TEXT_SECONDARY),
                None => ("No folder".to_string(), theme::TEXT_MUTED),
            };
            let tip = match &self.folder {
                Some(f) => format!("{}\nOpen another folder (Ctrl+O)", f.root.display()),
                None => "Open folder (Ctrl+O)".to_string(),
            };
            let style = ChipStyle {
                fill: Color32::TRANSPARENT,
                border: Color32::TRANSPARENT,
                text: color,
                hover_fill: Some(theme::BG_RAISED),
            };
            if paint::chip(
                ui,
                20.0,
                style,
                ChipGlyph::Folder,
                &label,
                Sense::click(),
                None,
            )
            .on_hover_text(tip)
            .clicked()
            {
                self.pick_folder(ctx);
            }

            // Link chip (§4.4).
            let port = self.link.port();
            let status = self.link_status();
            let beam_t = self.connected_at.and_then(|t0| {
                let t = t0.elapsed().as_secs_f32() / BEAM_LAP;
                (t < 1.0).then_some(t)
            });
            if beam_t.is_some() {
                ctx.request_repaint();
            } else {
                self.connected_at = None;
            }
            let (style, glyph, text, tip, sense) =
                link_chip(&status, port, self.folder.as_ref().map(|f| f.name.as_str()));
            let beam = if matches!(status, LinkStatus::Connected { .. }) {
                beam_t
            } else {
                None
            };
            let r = paint::chip(ui, 18.0, style, glyph, &text, sense, beam).on_hover_text(tip);
            if matches!(status, LinkStatus::PortBusy) && r.clicked() {
                self.retrying = true;
                self.link.retry();
            }

            ui.add_space(8.0);
            // Message slot (§4.2).
            if let Some((s, at)) = &self.status {
                let life = if s.error { ERROR_STATUS } else { INFO_STATUS };
                let age = at.elapsed();
                if age < life {
                    let c = if s.error {
                        theme::ERROR
                    } else {
                        theme::TEXT_MUTED
                    };
                    ui.label(
                        RichText::new(&s.text)
                            .font(theme::ui_font(theme::SMALL))
                            .color(c),
                    );
                    ctx.request_repaint_after(life - age);
                } else {
                    self.status = None;
                }
            }

            if let Some((l, c)) = self.caret.filter(|_| self.editors.active.is_some()) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Ln {l}, Col {c}"))
                            .font(theme::ui_font(theme::SMALL))
                            .color(theme::TEXT_SECONDARY),
                    );
                });
            }
        });
    }

    fn side_panel(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        // The 36px header: the switch inset 8px on each side (§4.5). An explicit rect, because
        // egui 0.36's `horizontal` centres its items and would ignore a leading space.
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
        let track = egui::Rect::from_min_max(
            egui::pos2(header.left() + 8.0, header.top() + 5.0),
            egui::pos2(header.right() - 8.0, header.top() + 31.0),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(track), |ui| {
            paint::segmented(
                ui,
                Id::unique("side-switch"),
                ["Files", "Instances"],
                &mut self.side_tab,
            );
        });
        let Some(folder) = self.folder.as_mut() else {
            let tab = self.side_tab;
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.add_space((ui.available_height() * 0.38).max(24.0));
                paint::micro_label(ui, "No folder", theme::TEXT_MUTED);
                ui.add_space(8.0);
                let text = if tab == 0 {
                    "Open a folder to browse its files."
                } else {
                    "Open a folder to see its instance tree."
                };
                ui.label(RichText::new(text).color(theme::TEXT_SECONDARY));
                if tab == 0 {
                    ui.add_space(10.0);
                    if paint::pill(ui, "Open folder", PillKind::Outlined, PillSize::Inline)
                        .clicked()
                    {
                        self.pick_folder(ctx);
                    }
                }
            });
            return;
        };
        let active = self.editors.active_path().map(Path::to_path_buf);
        let editors = &self.editors;
        let open = if self.side_tab == 0 {
            folder
                .files
                .ui(ui, active.as_deref(), &|p| editors.is_dirty(p))
        } else {
            folder.instances.ui(ui, active.as_deref())
        };
        if let Some(p) = open {
            self.open_file(&p);
        }
    }

    fn central(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.folder.is_none() {
            self.hero(ui, ctx, true);
            return;
        }
        if let Some(idx) = self.editors.tab_strip_ui(ui) {
            self.sheet = Some(Sheet::CloseTab(idx));
            self.sheet_error = None;
        }
        if let Some(s) = self.editors.banner_ui(ui) {
            self.post(s);
        }
        if let Some(s) = self.editors.find_ui(ui) {
            self.post(s);
        }
        if self.editors.active.is_some() {
            self.caret = self.editors.code_ui(ui);
        } else {
            self.caret = None;
            self.hero(ui, ctx, false);
        }
    }

    /// The empty-state heroes (§4.17): `big` for no folder, small for "folder open, no file".
    fn hero(&mut self, ui: &mut Ui, ctx: &egui::Context, big: bool) {
        let avail = ui.available_rect_before_wrap();
        let (arc_w, sag, content_h) = if big {
            ((avail.width() * 0.6).min(520.0), 22.0, 214.0)
        } else {
            ((avail.width() * 0.4).min(360.0), 12.0, 140.0)
        };
        let top = avail.top() + ((avail.height() - content_h) * 0.5).max(16.0);
        let painter = ui.painter().clone();
        let base_y = top + sag + 2.0;
        if big {
            paint::arc(
                &painter,
                avail.center().x,
                base_y,
                arc_w,
                sag,
                1.5,
                0.8,
                true,
                40.0,
                0.06,
            );
        } else {
            paint::arc(
                &painter,
                avail.center().x,
                base_y,
                arc_w,
                sag,
                1.0,
                0.5,
                false,
                24.0,
                0.04,
            );
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(egui::Rect::from_min_max(
                    egui::pos2(avail.left(), base_y + 18.0),
                    avail.max,
                ))
                .layout(Layout::top_down(Align::Center)),
        );
        let ui = &mut child;
        let (label, title, body) = match (&self.folder, big) {
            (Some(f), false) => (
                f.name.clone(),
                "Nothing open",
                "Open a file from Files or a script from Instances.",
            ),
            _ => (
                "AtomaCode".to_string(),
                "Open a folder to start",
                "Edit the Luau files in a project folder and watch rustudio's Output live.",
            ),
        };
        let job = paint::micro_job(
            &label,
            theme::TEXT_MUTED,
            if big { 2.4 } else { theme::MICRO_TRACKING },
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let (r, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
        ui.painter().galley(r.min, galley, theme::TEXT_MUTED);
        ui.add_space(12.0);
        ui.label(
            RichText::new(title)
                .font(theme::semibold(22.0))
                .color(theme::TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.set_max_width(360.0);
            ui.add(egui::Label::new(RichText::new(body).color(theme::TEXT_SECONDARY)).wrap());
        });
        if big {
            ui.add_space(20.0);
            if paint::hero_pill(ui, Id::unique("hero-open"), "Open folder").clicked() {
                self.pick_folder(ctx);
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new("Ctrl+O")
                    .font(theme::ui_font(theme::CAPTION))
                    .color(theme::TEXT_MUTED),
            );
        }
    }

    // ------------------------------------------------------------------ sheet

    fn sheet_ui(&mut self, ctx: &egui::Context) {
        let Some(sheet) = self.sheet else { return };
        let id = Id::unique("unsaved-sheet");
        let t = ctx.animate_bool_with_time_and_easing(id, true, 0.18, emath_cubic_out);
        let names: Vec<String> = match sheet {
            Sheet::CloseTab(i) => self
                .editors
                .bufs
                .get(i)
                .map(|b| file_name(&b.path))
                .into_iter()
                .collect(),
            Sheet::Quit => self.editors.dirty_names(),
        };
        if names.is_empty() {
            self.sheet = None;
            return;
        }
        let frame = Frame::NONE
            .fill(theme::BG_SURFACE)
            .stroke(Stroke::new(1.0, theme::LINE_STRONG))
            .corner_radius(16)
            .inner_margin(Margin::same(20))
            .shadow(ctx.global_style().visuals.window_shadow);
        let area = egui::Modal::default_area(id)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -96.0 + 16.0 * (1.0 - t)));
        let mut choice: Option<u8> = None; // 0 cancel, 1 don't save, 2 save
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha((140.0 * t) as u8))
            .show(ctx, |ui| {
                ui.multiply_opacity(t);
                ui.set_width(380.0);
                let top = ui.max_rect().top();
                let cx = ui.max_rect().center().x;
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(egui::pos2(cx, top - 12.0 + 2.0), vec2(36.0, 4.0)),
                    2.0,
                    theme::LINE_HANDLE,
                );
                paint::micro_label(ui, "Unsaved", theme::WARN);
                ui.add_space(8.0);
                let (title, body) = match sheet {
                    Sheet::CloseTab(_) => (
                        format!("Save changes to {}?", names[0]),
                        "Your edits will be lost if you don't save.".to_string(),
                    ),
                    Sheet::Quit => (
                        format!("Save changes to {} files?", names.len()),
                        "Your edits will be lost if you don't save.".to_string(),
                    ),
                };
                let title = if matches!(sheet, Sheet::Quit) && names.len() == 1 {
                    format!("Save changes to {}?", names[0])
                } else {
                    title
                };
                ui.label(
                    RichText::new(title)
                        .font(theme::semibold(15.0))
                        .color(theme::TEXT_PRIMARY),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(body).color(theme::TEXT_SECONDARY));
                if matches!(sheet, Sheet::Quit) && names.len() > 1 {
                    ui.add_space(6.0);
                    for n in names.iter().take(6) {
                        ui.label(RichText::new(n).color(theme::TEXT_CODE));
                    }
                    if names.len() > 6 {
                        ui.label(
                            RichText::new(format!("and {} more", names.len() - 6))
                                .color(theme::TEXT_CODE),
                        );
                    }
                }
                if let Some(e) = &self.sheet_error {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("Couldn't save: {e}"))
                            .font(theme::ui_font(12.0))
                            .color(theme::ERROR),
                    );
                }
                ui.add_space(20.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let save = if matches!(sheet, Sheet::Quit) && names.len() > 1 {
                        "Save all"
                    } else {
                        "Save"
                    };
                    if paint::pill(ui, save, PillKind::Primary, PillSize::Inline).clicked() {
                        choice = Some(2);
                    }
                    if paint::pill(ui, "Don't save", PillKind::Outlined, PillSize::Inline).clicked()
                    {
                        choice = Some(1);
                    }
                    if paint::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked() {
                        choice = Some(0);
                    }
                });
            });
        if t < 1.0 {
            ctx.request_repaint();
        }
        let (enter, alt_n) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_shortcut(&KeyboardShortcut::new(Modifiers::ALT, Key::N)),
            )
        });
        if modal.should_close() {
            choice = choice.or(Some(0));
        }
        if enter {
            choice = choice.or(Some(2));
        }
        if alt_n {
            choice = choice.or(Some(1));
        }
        match choice {
            Some(0) => {
                self.sheet = None;
                self.sheet_error = None;
            }
            Some(1) => match sheet {
                Sheet::CloseTab(i) => {
                    self.editors.close(i);
                    self.sheet = None;
                }
                Sheet::Quit => {
                    self.quit_confirmed = true;
                    self.sheet = None;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            },
            Some(_) => match sheet {
                Sheet::CloseTab(i) => {
                    self.editors.active = Some(i);
                    match self.editors.save_active() {
                        Some(s) if s.error => self.sheet_error = Some(strip_couldnt(&s.text)),
                        Some(s) => {
                            self.editors.close(i);
                            self.sheet = None;
                            self.sheet_error = None;
                            self.post(s);
                        }
                        None => {
                            self.editors.close(i);
                            self.sheet = None;
                        }
                    }
                }
                Sheet::Quit => {
                    let errors = self.editors.save_all();
                    if errors.is_empty() {
                        self.quit_confirmed = true;
                        self.sheet = None;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    } else {
                        let list: Vec<String> =
                            errors.iter().map(|(n, e)| format!("{n}: {e}")).collect();
                        self.sheet_error = Some(list.join("; "));
                    }
                }
            },
            None => {}
        }
        if self.sheet.is_none() {
            ctx.animate_bool_with_time(id, false, 0.0);
        }
    }

    // ------------------------------------------------------------------ test harness

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(shot) = self.shot.as_mut() else {
            return;
        };
        if shot.done.load(Ordering::SeqCst) {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        shot.frames += 1;
        if !shot.requested && shot.frames >= 90 {
            shot.requested = true;
            // egui 0.37 hands the image to a callback (on the render thread), not an event.
            let (path, done, repaint) = (shot.path.clone(), shot.done.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                let [w, h] = image.size;
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for p in &image.pixels {
                    ppm.extend_from_slice(&[p.r(), p.g(), p.b()]);
                }
                match std::fs::write(&path, ppm) {
                    Ok(()) => eprintln!("atomacode: screenshot written to {}", path.display()),
                    Err(e) => eprintln!("atomacode: screenshot {}: {e}", path.display()),
                }
                done.store(true, Ordering::SeqCst);
                repaint.request_repaint();
            });
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG_CODE.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            let small = ctx
                .input(|i| i.viewport().monitor_size)
                .is_some_and(|s| s.x < 1480.0 || s.y < 980.0);
            if small && self.shot.is_none() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            }
        }
        self.handle_close_request(&ctx);
        self.poll_watcher();
        self.poll_link(&ctx);
        self.shortcuts(&ctx);

        egui::Panel::bottom("status")
            .exact_size(24.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(theme::BG_PANEL)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| self.status_bar(ui, &ctx));

        if self.show_side {
            egui::Panel::left("side")
                .resizable(true)
                .default_size(248.0)
                .size_range(180.0..=420.0)
                .frame(Frame::NONE.fill(theme::BG_PANEL))
                .show(ui, |ui| self.side_panel(ui, &ctx));
        }

        if self.show_output {
            let max = (ctx.content_rect().height() * 0.6).max(120.0);
            egui::Panel::bottom("output")
                .resizable(true)
                .default_size(180.0)
                .size_range(96.0..=max)
                .show_separator_line(false)
                .frame(Frame::NONE.fill(theme::BG_CODE))
                .show(ui, |ui| {
                    let status = self.link_status();
                    let port = self.link.port();
                    if let Some(a) = self.output.ui(ui, &status, port) {
                        self.act(a);
                    }
                });
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG_CODE))
            .show(ui, |ui| self.central(ui, &ctx));

        self.sheet_ui(&ctx);
        if let Some(command) = self.palette.ui(&ctx) {
            self.run(command, &ctx);
        }
        self.update_title(&ctx);
        self.screenshot(&ctx);
    }
}

fn emath_cubic_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

/// The link chip's look and text for each state (§4.4).
fn link_chip(
    status: &LinkStatus,
    port: u16,
    folder: Option<&str>,
) -> (ChipStyle, ChipGlyph, String, String, Sense) {
    match status {
        LinkStatus::Waiting => (
            ChipStyle {
                fill: theme::BG_RAISED,
                border: theme::LINE_STRONG,
                text: theme::TEXT_SECONDARY,
                hover_fill: None,
            },
            ChipGlyph::DottedRing,
            format!("Waiting for {STUDIO_NAME}"),
            format!("Listening on 127.0.0.1:{port}. Start {STUDIO_NAME} and open this project."),
            Sense::hover(),
        ),
        LinkStatus::Connected { name } => (
            ChipStyle {
                fill: theme::MINT_WASH,
                border: theme::MINT.gamma_multiply(0.35),
                text: theme::TEXT_PRIMARY,
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::MINT_DOT),
            format!("{STUDIO_NAME} · {name}"),
            format!("Connected to {STUDIO_NAME}. Project: {name}."),
            Sense::hover(),
        ),
        LinkStatus::Mismatch { other } => (
            ChipStyle {
                fill: theme::WARN_WASH,
                border: theme::WARN_LINE,
                text: theme::WARN,
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::WARN),
            format!("Project mismatch · {other}"),
            format!(
                "{STUDIO_NAME} has \"{other}\" open, but this folder is \"{}\". Open the matching folder (Ctrl+O) or switch projects in {STUDIO_NAME}.",
                folder.unwrap_or("none")
            ),
            Sense::hover(),
        ),
        LinkStatus::PortBusy => (
            ChipStyle {
                fill: theme::ERROR_WASH,
                border: theme::WINE,
                text: theme::ERROR,
                hover_fill: None,
            },
            ChipGlyph::Dot(theme::ERROR),
            format!("Port {port} busy · Retry"),
            format!(
                "Another program is using port {port}, so {STUDIO_NAME} can't connect. Close that program, then click to retry."
            ),
            Sense::click(),
        ),
    }
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `Couldn't save {name}: {err}` becomes `{err}` for the sheet's inline error.
fn strip_couldnt(text: &str) -> String {
    text.split_once(": ")
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| text.to_string())
}

/// Canonical path without Windows' `\\?\` prefix (kept for UNC paths).
fn clean_canonical(p: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(p).ok()?;
    let s = c.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => Some(PathBuf::from(rest)),
        _ => Some(c),
    }
}

/// Compares the project path rustudio sent with the open folder: canonical when possible,
/// separators normalised, case-insensitive on Windows.
fn same_folder(project: &str, root: &Path) -> bool {
    let norm = |p: &Path| {
        let p = clean_canonical(p).unwrap_or_else(|| p.to_path_buf());
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(Path::new(project)) == norm(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_folder_normalises() {
        let dir = std::env::temp_dir();
        let s = dir.to_string_lossy().to_string();
        assert!(same_folder(&s, &dir));
        assert!(same_folder(&format!("{}/", s.replace('\\', "/")), &dir));
        if cfg!(windows) {
            assert!(same_folder(&s.to_uppercase(), &dir));
        }
        assert!(!same_folder("/definitely/not/here", &dir));
    }

    #[test]
    fn strip_couldnt_keeps_error() {
        assert_eq!(
            strip_couldnt("Couldn't save a.luau: Access is denied."),
            "Access is denied."
        );
        assert_eq!(strip_couldnt("weird"), "weird");
    }

    #[test]
    fn link_chip_texts() {
        let (_, _, t, _, _) = link_chip(&LinkStatus::Waiting, 47801, None);
        assert_eq!(t, format!("Waiting for {STUDIO_NAME}"));
        let (_, _, t, _, s) = link_chip(&LinkStatus::PortBusy, 5, None);
        assert_eq!(t, "Port 5 busy · Retry");
        assert_eq!(s, Sense::click());
    }
}
