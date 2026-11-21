//! The Settings window (ADR 0023, design spec §4.36): every setting as a control. A change
//! is written to the user's `settings.toml` or `keymap.toml` at once, one key at a time, and
//! applies as any edit to those files does.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{
    Align, CentralPanel, Frame, Id, Key, KeyboardShortcut, Layout, Margin, Modifiers, Panel,
    RichText, ScrollArea, Sense, TextEdit, Ui, vec2,
};

use crate::commands::{COMMANDS, Command, Keymap, format_keys};
use crate::ext::{Extension, ThemeChoice};
use crate::paint::{self, PillKind, PillSize};
use crate::settings::Value;
use crate::theme;

/// One of the files behind the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Settings,
    FolderSettings,
    Keymap,
}

/// What the window asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Write this key of the user's settings, such as `editor.font_size`; `None` takes it
    /// out, which is its default.
    Set(String, Option<Value>),
    /// Bind the command with this id to these keys; `None` gives it its default keys back.
    Bind(&'static str, Option<KeyboardShortcut>),
    /// Use this colour theme in the code view; `None` for AtomaCode's own colours.
    UseTheme(Option<ThemeChoice>),
    /// Trust the open folder.
    Trust,
    /// Stop trusting this folder, as the trust list names it.
    Untrust(String),
    /// Open this file in the editor.
    Open(File),
}

/// A language server as the Languages page lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    /// Its `[lsp.<name>]` key.
    pub name: String,
    /// Its command line, and the file endings it is for.
    pub line: String,
    pub files: String,
    /// Not turned off by `[lsp.<name>] enabled = false`.
    pub on: bool,
    /// Its program is on `PATH`.
    pub found: bool,
}

/// What the window shows. The app gathers it when the settings load.
pub struct Data<'a> {
    /// The user's settings file and the open folder's, as written.
    pub user: &'a toml::Table,
    pub folder: &'a toml::Table,
    /// What is wrong with the user's file when it can't be read: nothing can be saved.
    pub problem: Option<&'a str>,
    pub keymap: &'a Keymap,
    pub extensions: &'a [Extension],
    pub colour_theme: Option<&'a ThemeChoice>,
    pub servers: &'a [Server],
    /// Each agent's name, its command line, and whether its program is on `PATH`.
    pub agents: &'a [(String, String, bool)],
    pub trusted: &'a [String],
    /// The open folder's name and whether it is trusted.
    pub open: Option<(&'a str, bool)>,
    /// The fonts installed on this system, once listed.
    pub fonts: Option<&'a [crate::fonts::Family]>,
    /// The config folder and the state folder.
    pub folders: [Option<&'a PathBuf>; 2],
}

const PAGES: [&str; 11] = [
    "Appearance",
    "Editor",
    "Saving",
    "Files",
    "Languages",
    "Terminal",
    "Agents",
    "Discord",
    "Keyboard",
    "Trust",
    "About",
];
const APPEARANCE: usize = 0;
const FILES: usize = 3;
const LANGUAGES: usize = 4;
const TERMINAL: usize = 5;
const AGENTS: usize = 6;
const DISCORD: usize = 7;
const KEYBOARD: usize = 8;
const TRUST: usize = 9;
const ABOUT: usize = 10;

/// How a setting is shown and what its default is.
enum Kind {
    Toggle(bool),
    /// The default value, then each value with its label.
    Choice(&'static str, &'static [(&'static str, &'static str)]),
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
    },
    /// A line of text, with the hint an empty field shows.
    Text(&'static str),
}

/// One setting: its page, its key in `settings.toml`, and how it reads.
struct Row {
    page: usize,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    kind: Kind,
}

const fn row(
    page: usize,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    kind: Kind,
) -> Row {
    Row {
        page,
        key,
        label,
        help,
        kind,
    }
}

/// Every setting that is one key. The pages add their lists below these.
const ROWS: &[Row] = &[
    row(
        APPEARANCE,
        "editor.theme",
        "Light or dark",
        "Atoma Code's own look. It changes at once; \"As the system\" follows the system's setting.",
        Kind::Choice(
            "system",
            &[
                ("system", "As the system"),
                ("light", "Light"),
                ("dark", "Dark"),
            ],
        ),
    ),
    row(
        APPEARANCE,
        "window.zoom",
        "Zoom",
        "The size of everything in the window.",
        Kind::Number {
            default: 1.0,
            min: 0.5,
            max: 3.0,
            step: 0.1,
            unit: "×",
        },
    ),
    row(
        APPEARANCE,
        "editor.font",
        "Code font",
        "The font of the code and the terminal: a font installed on this system, or the path \
         of a font file. Empty is Atoma Code's own, Geist Mono.",
        Kind::Text("Geist Mono"),
    ),
    row(
        APPEARANCE,
        "window.font",
        "Window font",
        "The font of everything else, with its bold face when it has one. Empty is \
         Atoma Code's own, Geist.",
        Kind::Text("Geist"),
    ),
    row(
        APPEARANCE,
        "editor.font_size",
        "Code size",
        "The size of the code's text. The terminal follows it.",
        Kind::Number {
            default: 14.0,
            min: 8.0,
            max: 40.0,
            step: 1.0,
            unit: "px",
        },
    ),
    row(
        1,
        "editor.line_numbers",
        "Line numbers",
        "The numbers left of the code.",
        Kind::Toggle(true),
    ),
    row(
        1,
        "editor.wrap",
        "Wrap long lines",
        "A line wider than the code view goes on in the rows below it; nothing scrolls sideways.",
        Kind::Toggle(false),
    ),
    row(
        1,
        "editor.minimap",
        "Minimap",
        "The whole file, small, at the right of the code. Click or drag in it to go there.",
        Kind::Toggle(false),
    ),
    row(
        1,
        "editor.highlight_line",
        "Highlight the caret's line",
        "A band on the line the caret is on.",
        Kind::Toggle(true),
    ),
    row(
        1,
        "editor.auto_close",
        "Close brackets and quotes",
        "Typing an opening bracket or a quote adds its closer.",
        Kind::Toggle(true),
    ),
    row(
        1,
        "editor.word_completion",
        "Complete words",
        "In a file no language server completes, typing a word of three letters lists the \
         file's words, those of other open files of its language, and its keywords.",
        Kind::Toggle(true),
    ),
    row(
        1,
        "editor.indent",
        "Indentation of a new file",
        "What Tab inserts in a file that has no indentation yet. An indented file keeps its own.",
        Kind::Choice(
            "tab",
            &[
                ("tab", "Tab"),
                ("spaces_2", "2 spaces"),
                ("spaces_4", "4 spaces"),
            ],
        ),
    ),
    row(
        2,
        "editor.auto_save",
        "Auto-save",
        "Save without Ctrl+S: after a pause in typing, or when the editor loses the focus.",
        Kind::Choice(
            "off",
            &[
                ("off", "Off"),
                ("after_delay", "After a pause"),
                ("focus_change", "On focus change"),
            ],
        ),
    ),
    row(
        2,
        "editor.auto_save_delay_ms",
        "Auto-save pause",
        "How long typing rests before a file is saved, for auto-save after a pause.",
        Kind::Number {
            default: 1000.0,
            min: 100.0,
            max: 60_000.0,
            step: 100.0,
            unit: "ms",
        },
    ),
    row(
        2,
        "editor.hot_exit",
        "Keep unsaved edits on quit",
        "Quit without the question, and bring the unsaved text back at the next start.",
        Kind::Toggle(true),
    ),
    row(
        2,
        "editor.trim_trailing_whitespace",
        "Trim line ends on save",
        "Save removes spaces and tabs at the ends of lines. Auto-save doesn't.",
        Kind::Toggle(false),
    ),
    row(
        2,
        "editor.final_newline",
        "End the file with a line break on save",
        "Save adds a line break after the last line when there is none.",
        Kind::Toggle(false),
    ),
    row(
        2,
        "format.on_save",
        "Format on save",
        "Ctrl+S formats the file first: StyLua for Luau, the formatter an extension names, or \
         the file's language server.",
        Kind::Toggle(false),
    ),
    row(
        FILES,
        "files.exclude",
        "Leave out",
        "Folders and files the Files tree, Go to file and Search leave out: comma-separated \
         globs, written as in .gitignore. Empty is the default.",
        Kind::Text(crate::settings::FILES_EXCLUDE),
    ),
    row(
        FILES,
        "files.watcher_exclude",
        "Don't follow changes in",
        "Globs whose changes on disk Atoma Code doesn't follow, for folders that tools rewrite \
         by the thousand. A tab open on a file there doesn't reload by itself. Empty is the \
         default.",
        Kind::Text(crate::settings::WATCHER_EXCLUDE),
    ),
    row(
        LANGUAGES,
        "format.stylua",
        "StyLua",
        "The program that formats Luau: a name on PATH, or a path.",
        Kind::Text("stylua"),
    ),
    row(
        LANGUAGES,
        "lsp.max_lines",
        "Largest file for a language server",
        "A file with more lines gets no language server.",
        Kind::Number {
            default: 100_000.0,
            min: 10_000.0,
            max: 10_000_000.0,
            step: 10_000.0,
            unit: "lines",
        },
    ),
    row(
        TERMINAL,
        "terminal.shell",
        "Shell",
        "The program a terminal runs: a name on PATH, or a path. Empty is the system's own: \
         PowerShell on Windows, $SHELL elsewhere.",
        Kind::Text("The system's shell"),
    ),
    row(
        AGENTS,
        "agents.wire_log",
        "Log agent messages",
        "Write every message to and from an agent into its Output channel.",
        Kind::Toggle(false),
    ),
    row(
        AGENTS,
        "agents.keep_awake",
        "Keep the computer awake",
        "While an agent works, the computer doesn't go to sleep. The screen may still turn off.",
        Kind::Toggle(true),
    ),
    row(
        AGENTS,
        "agents.notifications",
        "Notifications",
        "A Windows notification when a thread in the background needs you, finishes or \
         stops with an error, while Atoma Code isn't in front.",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.presence",
        "Discord Rich Presence",
        "Your Discord profile shows that you are in Atoma Code, and what you work on. It \
         needs the Discord app running on this computer.",
        Kind::Toggle(false),
    ),
    row(
        DISCORD,
        "discord.folder",
        "Folder name",
        "The open folder's name, as \"In MyGame\".",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.file",
        "File name",
        "The open file's name, as \"Working on main.rs\". Off, the card names the language \
         only.",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.position",
        "Line and column",
        "Where the caret is, after the file's name.",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.language",
        "Language logo",
        "The language's logo as a small badge on Atoma Code's. Off, Atoma Code's logo is \
         shown alone.",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.repository",
        "View Repository button",
        "A button that opens the folder's git remote in a browser. Its address is sent \
         without a user name, password or token.",
        Kind::Toggle(true),
    ),
    row(
        DISCORD,
        "discord.elapsed",
        "Elapsed time",
        "How long Atoma Code has been open.",
        Kind::Toggle(true),
    ),
];

/// The value at a dotted key of a settings file's table.
fn at<'a>(table: &'a toml::Table, key: &str) -> Option<&'a toml::Value> {
    let mut parts = key.split('.');
    let mut value = table.get(parts.next()?)?;
    for p in parts {
        value = value.as_table()?.get(p)?;
    }
    Some(value)
}

/// A number as its row shows and writes it: whole, or with one decimal when its step has one.
fn number(v: f64, step: f64) -> Value {
    if step.fract() == 0.0 {
        Value::Int(v.round() as i64)
    } else {
        Value::Float((v * 10.0).round() / 10.0)
    }
}

/// The shortcut a key press in the Keyboard page records. `None` for a press that can't be
/// one: a key with no Ctrl or Alt would be taken from typing, unless it is a function key.
fn recorded(key: Key, m: Modifiers) -> Option<KeyboardShortcut> {
    let function = key.name().len() > 1 && key.name().starts_with('F');
    let command = m.command || m.ctrl || m.mac_cmd;
    (command || m.alt || function).then(|| {
        let mods = Modifiers {
            alt: m.alt,
            shift: m.shift,
            command,
            ..Modifiers::NONE
        };
        KeyboardShortcut::new(mods, key)
    })
}

fn small(text: impl Into<String>, colour: egui::Color32) -> RichText {
    RichText::new(text).size(theme::SMALL).color(colour)
}

fn strong(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .font(theme::semibold(theme::BODY))
        .color(theme::TEXT_PRIMARY())
}

fn hairline(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(line, 0.0, theme::LINE_HAIRLINE());
}

const PAD: Margin = Margin::symmetric(20, 10);

/// A switch, 30 by 16: the accent with the knob at the right when on.
fn toggle(ui: &mut Ui, on: bool, name: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, name));
    let p = ui.painter();
    let (track, knob) = if on {
        (theme::ACCENT(), theme::BG_CODE())
    } else {
        (theme::BG_PILL(), theme::TEXT_MUTED())
    };
    p.rect_filled(rect, 0.0, track);
    let x = if on {
        rect.right() - 14.0
    } else {
        rect.left() + 2.0
    };
    let knob_rect = egui::Rect::from_min_size(egui::pos2(x, rect.top() + 2.0), vec2(12.0, 12.0));
    p.rect_filled(knob_rect, 0.0, knob);
    if resp.has_focus() {
        paint::focus_ring(p, rect, 0.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The window's own state: the page, the search, and what is being typed or recorded.
#[derive(Default)]
pub struct View {
    page: usize,
    /// The search over every page's settings.
    query: String,
    /// The Keyboard page's filter, and the command whose new keys are being recorded.
    key_query: String,
    recording: Option<Command>,
    /// What the last recorded press was refused for.
    record_note: Option<&'static str>,
    /// Text fields being typed in, by their key.
    drafts: HashMap<&'static str, String>,
    /// The filter over the system's fonts on the Appearance page.
    font_query: String,
    /// The last thing a change said: the text, and whether it is an error.
    pub message: Option<(String, bool)>,
}

impl View {
    /// Whether a shortcut is being recorded: the window's own keys wait meanwhile.
    pub fn recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Draws the window's contents and returns what was asked for.
    pub fn ui(&mut self, ui: &mut Ui, data: &Data<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        let panel = Frame::NONE.fill(theme::BG_PANEL());
        Panel::bottom("settings-foot")
            .resizable(false)
            .show_separator_line(false)
            .frame(panel.inner_margin(Margin::symmetric(20, 6)))
            .show(ui, |ui| {
                let (text, colour) = match &self.message {
                    Some((t, true)) => (t.as_str(), theme::ERROR()),
                    Some((t, false)) => (t.as_str(), theme::TEXT_SECONDARY()),
                    None => (
                        "A change is saved at once, to settings.toml.",
                        theme::TEXT_MUTED(),
                    ),
                };
                ui.label(small(text, colour));
            });
        Panel::left("settings-pages")
            .exact_size(190.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(panel.inner_margin(Margin::symmetric(12, 12)))
            .show(ui, |ui| self.pages_ui(ui));
        CentralPanel::default()
            .frame(Frame::NONE.fill(theme::BG_SURFACE()))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .id_salt(("settings-page", self.page, self.query.is_empty()))
                    .show(ui, |ui| self.page_ui(ui, data, &mut actions));
            });
        actions
    }

    /// The search field and the list of pages.
    fn pages_ui(&mut self, ui: &mut Ui) {
        let hint = "Search settings";
        let edit = ui.add(
            TextEdit::singleline(&mut self.query)
                .id(Id::unique("settings-query"))
                .hint_text(hint)
                .font(theme::ui_font(theme::BODY))
                .desired_width(f32::INFINITY),
        );
        paint::name_input(&edit, hint);
        ui.add_space(10.0);
        for (i, name) in PAGES.iter().enumerate() {
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
            let chosen = self.page == i && self.query.trim().is_empty();
            paint::named(&resp, egui::Role::Tab, name, true);
            let fill = match (chosen, resp.hovered()) {
                (true, _) => theme::BG_PILL(),
                (false, true) => theme::BG_RAISED(),
                _ => egui::Color32::TRANSPARENT,
            };
            ui.painter().rect_filled(rect, 0.0, fill);
            if chosen {
                let bar = egui::Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
                ui.painter().rect_filled(bar, 0.0, theme::ACCENT());
            }
            ui.painter().text(
                rect.left_center() + vec2(10.0, 0.0),
                egui::Align2::LEFT_CENTER,
                name,
                theme::ui_font(theme::BODY),
                if chosen {
                    theme::TEXT_PRIMARY()
                } else {
                    theme::TEXT_SECONDARY()
                },
            );
            if resp.has_focus() {
                paint::focus_ring(ui.painter(), rect, 0.0);
            }
            if resp.clicked() {
                self.page = i;
                self.query.clear();
                self.recording = None;
            }
        }
    }

    /// The page on the right: the search's results, or the chosen page.
    fn page_ui(&mut self, ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        let query = self.query.trim().to_lowercase();
        let on_file = |page: usize| page < KEYBOARD;
        if let Some(problem) = data
            .problem
            .filter(|_| !query.is_empty() || on_file(self.page))
        {
            // Nothing can be written into a file that can't be read.
            Frame::NONE.inner_margin(PAD).show(ui, |ui| {
                paint::micro_label(ui, "settings.toml has a mistake", theme::ERROR());
                ui.add_space(4.0);
                ui.label(small(problem, theme::TEXT_SECONDARY()));
                ui.label(small(
                    "Until it is fixed in the file, nothing here can be changed.",
                    theme::TEXT_SECONDARY(),
                ));
                ui.add_space(6.0);
                let open = "Open settings.toml";
                if paint::pill(ui, open, PillKind::Outlined, PillSize::Inline).clicked() {
                    actions.push(Action::Open(File::Settings));
                }
            });
            return;
        }
        if !query.is_empty() {
            let found: Vec<&Row> = ROWS
                .iter()
                .filter(|r| {
                    [r.label, r.help, r.key, PAGES[r.page]]
                        .iter()
                        .any(|t| t.to_lowercase().contains(&query))
                })
                .collect();
            Frame::NONE.inner_margin(PAD).show(ui, |ui| {
                let head = match found.len() {
                    0 => "No setting matches".to_owned(),
                    1 => "1 setting".to_owned(),
                    n => format!("{n} settings"),
                };
                paint::micro_label(ui, &head, theme::TEXT_MUTED());
            });
            for r in found {
                hairline(ui);
                self.row_ui(ui, r, data, actions, true);
            }
            return;
        }
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(
                RichText::new(PAGES[self.page])
                    .font(theme::semibold(17.0))
                    .color(theme::TEXT_PRIMARY()),
            );
        });
        let page = self.page;
        for r in ROWS.iter().filter(|r| r.page == page) {
            hairline(ui);
            self.row_ui(ui, r, data, actions, false);
        }
        match self.page {
            APPEARANCE => {
                self.fonts_ui(ui, data, actions);
                Self::themes_ui(ui, data, actions);
            }
            LANGUAGES => Self::servers_ui(ui, data, actions),
            FILES => Self::note(
                ui,
                "What .gitignore or .ignore leaves out is left out of Go to file and Search \
                 too; the Files tree shows it. Inside .git, only what Source control needs is \
                 followed.",
            ),
            TERMINAL => Self::note(
                ui,
                "Arguments for the shell are `args` under [terminal] in the file.",
            ),
            AGENTS => Self::agents_ui(ui, data, actions),
            DISCORD => Self::note(
                ui,
                "Everyone who can see your Discord profile sees the card. It says \
                 \"Idling...\" when no file is open, and after 10 minutes without typing or moving \
                 the caret.",
            ),
            KEYBOARD => self.keyboard_ui(ui, data, actions),
            TRUST => Self::trust_ui(ui, data, actions),
            ABOUT => Self::about_ui(ui, data, actions),
            _ => {}
        }
    }

    /// A line of small text under a page's rows.
    fn note(ui: &mut Ui, text: &str) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(small(text, theme::TEXT_MUTED()));
        });
    }

    /// One setting: its name, what it does, its control, and whether the open folder's own
    /// file sets it too.
    fn row_ui(
        &mut self,
        ui: &mut Ui,
        r: &Row,
        data: &Data<'_>,
        actions: &mut Vec<Action>,
        with_page: bool,
    ) {
        let set = at(data.user, r.key);
        // Writes `v`, or takes the key out when `v` is its default.
        let mut write = |v: Value, default: Value| {
            let v = (v != default).then_some(v);
            actions.push(Action::Set(r.key.to_owned(), v));
        };
        ui.push_id(r.key, |ui| {
            Frame::NONE.inner_margin(PAD).show(ui, |ui| {
                if with_page {
                    paint::micro_label(ui, PAGES[r.page], theme::TEXT_MUTED());
                }
                ui.label(strong(r.label));
                ui.label(small(r.help, theme::TEXT_SECONDARY()));
                ui.add_space(4.0);
                match &r.kind {
                    Kind::Toggle(default) => {
                        let on = set.and_then(|v| v.as_bool()).unwrap_or(*default);
                        if toggle(ui, on, r.label).clicked() {
                            write(Value::Bool(!on), Value::Bool(*default));
                        }
                    }
                    Kind::Choice(default, options) => {
                        let now = set.and_then(|v| v.as_str()).unwrap_or(default);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (value, label) in *options {
                                let kind = if *value == now {
                                    PillKind::Primary
                                } else {
                                    PillKind::Outlined
                                };
                                let pill = paint::pill(ui, label, kind, PillSize::Inline);
                                if pill.clicked() && *value != now {
                                    let text = |s: &str| Value::Text(s.to_owned());
                                    write(text(value), text(default));
                                }
                            }
                        });
                    }
                    Kind::Number {
                        default,
                        min,
                        max,
                        step,
                        unit,
                    } => {
                        let read = |v: &toml::Value| {
                            v.as_float().or_else(|| v.as_integer().map(|n| n as f64))
                        };
                        let now = set.and_then(read).unwrap_or(*default).clamp(*min, *max);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let mut next = None;
                            for (label, to) in [("−", now - step), ("+", now + step)] {
                                let kind = if (*min..=*max).contains(&to) {
                                    PillKind::Outlined
                                } else {
                                    PillKind::Disabled
                                };
                                let pill = paint::pill(ui, label, kind, PillSize::Inline);
                                if pill.clicked() && kind != PillKind::Disabled {
                                    next = Some(to);
                                }
                                if label == "−" {
                                    let shown = match number(now, *step) {
                                        Value::Int(n) => format!("{n} {unit}"),
                                        _ => format!("{now:.1} {unit}"),
                                    };
                                    ui.label(
                                        RichText::new(shown)
                                            .font(theme::mono(theme::BODY))
                                            .color(theme::TEXT_PRIMARY()),
                                    );
                                }
                            }
                            if let Some(to) = next {
                                write(number(to, *step), number(*default, *step));
                            }
                        });
                    }
                    Kind::Text(hint) => {
                        let now = set.and_then(|v| v.as_str()).unwrap_or_default();
                        let draft = self.drafts.entry(r.key).or_insert_with(|| now.to_owned());
                        let edit = ui.add(
                            TextEdit::singleline(draft)
                                .hint_text(*hint)
                                .font(theme::mono(theme::BODY))
                                .desired_width(360.0),
                        );
                        paint::name_input(&edit, r.label);
                        if edit.lost_focus() && draft.trim() != now {
                            write(
                                Value::Text(draft.trim().to_owned()),
                                Value::Text(String::new()),
                            );
                        }
                        if !edit.has_focus() && !edit.lost_focus() {
                            // Not being typed in: it shows what the file says.
                            self.drafts.remove(r.key);
                        }
                    }
                }
                if at(data.folder, r.key).is_some() {
                    ui.add_space(4.0);
                    // An untrusted folder's fonts and program settings are ignored (ADR 0007).
                    let untrusted = data.open.is_some_and(|(_, trusted)| !trusted);
                    let note = if untrusted && crate::settings::needs_trust(r.key) {
                        small(
                            "This folder's own settings file sets this; it applies once you \
                             trust the folder.",
                            theme::TEXT_SECONDARY(),
                        )
                    } else {
                        small(
                            "This folder's own settings file sets this, and wins here.",
                            theme::WARN(),
                        )
                    };
                    ui.label(note);
                }
            });
        });
    }

    /// Appearance: the fonts installed on this system, filtered, each with a pill that puts
    /// it to use for the code or the window.
    fn fonts_ui(&mut self, ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        /// The most fonts listed at once; the filter finds the rest.
        const SHOWN: usize = 12;
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(strong("Fonts on this system"));
            let Some(fonts) = data.fonts else {
                ui.label(small("Listing this system's fonts…", theme::TEXT_MUTED()));
                return;
            };
            ui.label(small(
                "Monospaced fonts, whose letters all have one width, suit code.",
                theme::TEXT_SECONDARY(),
            ));
            ui.add_space(4.0);
            let hint = "Filter fonts";
            let edit = ui.add(
                TextEdit::singleline(&mut self.font_query)
                    .hint_text(hint)
                    .font(theme::ui_font(theme::BODY))
                    .desired_width(360.0),
            );
            paint::name_input(&edit, hint);
            let query = self.font_query.trim().to_lowercase();
            // Monospaced ones first while nothing is typed.
            let mut shown: Vec<&crate::fonts::Family> = fonts
                .iter()
                .filter(|f| f.name.to_lowercase().contains(&query))
                .collect();
            if query.is_empty() {
                shown.sort_by_key(|f| !f.monospaced);
            }
            let more = shown.len().saturating_sub(SHOWN);
            for family in shown.into_iter().take(SHOWN) {
                ui.add_space(4.0);
                ui.push_id(&family.name, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let name = Value::Text(family.name.clone());
                        for (pill, key) in [("Code", "editor.font"), ("Window", "window.font")] {
                            let used = at(data.user, key)
                                .and_then(|v| v.as_str())
                                .is_some_and(|v| v.eq_ignore_ascii_case(&family.name));
                            let kind = if used {
                                PillKind::Primary
                            } else {
                                PillKind::Outlined
                            };
                            if paint::pill(ui, pill, kind, PillSize::Inline).clicked() {
                                let value = (!used).then(|| name.clone());
                                actions.push(Action::Set(key.to_owned(), value));
                            }
                        }
                        ui.label(RichText::new(&family.name).color(theme::TEXT_PRIMARY()));
                        if family.monospaced {
                            ui.label(small("monospaced", theme::TEXT_MUTED()));
                        }
                    });
                });
            }
            if more > 0 {
                ui.add_space(4.0);
                ui.label(small(
                    format!("{more} more: filter to find them."),
                    theme::TEXT_MUTED(),
                ));
            }
        });
    }

    /// Appearance: the colour themes of the installed extensions, for the code.
    fn themes_ui(ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(strong("Colour theme of the code"));
            ui.label(small(
                "A theme from an installed extension colours the code. The rest of the window \
                 keeps Atoma Code's own look.",
                theme::TEXT_SECONDARY(),
            ));
            let mut choice = |ui: &mut Ui, label: &str, from: &str, this: Option<ThemeChoice>| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let chosen = data.colour_theme == this.as_ref();
                    let (pill, kind) = if chosen {
                        ("In use", PillKind::Disabled)
                    } else {
                        ("Use", PillKind::Outlined)
                    };
                    let clicked = ui
                        .push_id((label, from), |ui| {
                            paint::pill(ui, pill, kind, PillSize::Inline).clicked()
                        })
                        .inner;
                    if clicked && !chosen {
                        actions.push(Action::UseTheme(this));
                    }
                    ui.label(RichText::new(label).color(theme::TEXT_PRIMARY()));
                    ui.label(small(from, theme::TEXT_MUTED()));
                });
            };
            choice(ui, "Atoma Code's colours", "", None);
            for e in data.extensions {
                for t in &e.themes {
                    let this = ThemeChoice {
                        extension: e.id.clone(),
                        label: t.label.clone(),
                    };
                    choice(ui, &t.label, &e.title, Some(this));
                }
            }
            if data.extensions.iter().all(|e| e.themes.is_empty()) {
                ui.add_space(6.0);
                ui.label(small(
                    "No installed extension has a colour theme. The Extensions view finds them.",
                    theme::TEXT_MUTED(),
                ));
            }
        });
    }

    /// Languages: each language server, with a switch.
    fn servers_ui(ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(strong("Language servers"));
            ui.label(small(
                "A server starts when a file of its language opens and its program is on PATH.",
                theme::TEXT_SECONDARY(),
            ));
        });
        for s in data.servers {
            hairline(ui);
            ui.push_id(&s.name, |ui| {
                Frame::NONE.inner_margin(PAD).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if toggle(ui, s.on, &s.name).clicked() {
                            // On is the default: only "off" is written.
                            let v = s.on.then_some(Value::Bool(false));
                            actions.push(Action::Set(format!("lsp.{}.enabled", s.name), v));
                        }
                        ui.label(strong(&s.name));
                        if !s.found {
                            ui.label(small("not installed", theme::WARN()));
                        }
                    });
                    ui.label(
                        RichText::new(&s.line)
                            .font(theme::mono(theme::SMALL))
                            .color(theme::TEXT_SECONDARY()),
                    );
                    ui.label(small(&s.files, theme::TEXT_MUTED()));
                });
            });
        }
    }

    /// Agents: the agents as the settings give them. Their commands are edited in the file.
    fn agents_ui(ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(strong("Agents"));
            ui.label(small(
                "An agent is a program of yours that Atoma Code starts. Another command for one, \
                 or an agent of your own, is a table under [agents] in the file.",
                theme::TEXT_SECONDARY(),
            ));
            for (name, line, found) in data.agents {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(strong(name));
                    if !found {
                        ui.label(small("not installed", theme::WARN()));
                    }
                });
                ui.label(
                    RichText::new(line)
                        .font(theme::mono(theme::SMALL))
                        .color(theme::TEXT_SECONDARY()),
                );
            }
            ui.add_space(8.0);
            let open = "Open settings.toml";
            if paint::pill(ui, open, PillKind::Outlined, PillSize::Inline).clicked() {
                actions.push(Action::Open(File::Settings));
            }
        });
    }

    /// Keyboard: every command with its keys; `Change` records new ones.
    fn keyboard_ui(&mut self, ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        let ctx = ui.ctx().clone();
        if let Some(command) = self.recording {
            // The next key press is the shortcut; Esc alone leaves it as it was.
            let pressed = ctx.input_mut(|i| {
                let found = i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                });
                if found.is_some() {
                    i.events
                        .retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
                }
                found
            });
            match pressed {
                Some((Key::Escape, m)) if m.is_none() => self.recording = None,
                Some((key, m)) => match recorded(key, m) {
                    Some(keys) => {
                        let id = crate::commands::entry(command).id;
                        actions.push(Action::Bind(id, Some(keys)));
                        (self.recording, self.record_note) = (None, None);
                    }
                    None => {
                        self.record_note = Some("Hold Ctrl or Alt with it, or use a function key.")
                    }
                },
                None => {}
            }
        }
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            let hint = "Filter commands";
            let edit = ui.add(
                TextEdit::singleline(&mut self.key_query)
                    .hint_text(hint)
                    .font(theme::ui_font(theme::BODY))
                    .desired_width(360.0),
            );
            paint::name_input(&edit, hint);
            ui.add_space(4.0);
            ui.label(small(
                "Change records one press. A two-step chord, or a shortcut for one part of the \
                 window, is written in keymap.toml.",
                theme::TEXT_MUTED(),
            ));
            ui.add_space(4.0);
            let open = "Open keymap.toml";
            if paint::pill(ui, open, PillKind::Outlined, PillSize::Inline).clicked() {
                actions.push(Action::Open(File::Keymap));
            }
        });
        let query = self.key_query.trim().to_lowercase();
        for e in COMMANDS {
            let keys = data.keymap.keys_for(e.command);
            let shown = keys.map(|k| format_keys(&ctx, k)).unwrap_or_default();
            let matches = [e.title, e.id, shown.as_str()]
                .iter()
                .any(|t| t.to_lowercase().contains(&query));
            if !matches {
                continue;
            }
            hairline(ui);
            ui.push_id(e.id, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(20, 6))
                    .show(ui, |ui| {
                        let recording = self.recording == Some(e.command);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(e.title).color(theme::TEXT_PRIMARY()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                // From the right: Change in one column, then Reset.
                                let label = if recording { "Cancel" } else { "Change" };
                                if paint::pill(ui, label, PillKind::Outlined, PillSize::Inline)
                                    .clicked()
                                {
                                    self.recording = (!recording).then_some(e.command);
                                    self.record_note = None;
                                }
                                if data.keymap.customised(e.command)
                                    && paint::pill(ui, "Reset", PillKind::Ghost, PillSize::Inline)
                                        .clicked()
                                {
                                    actions.push(Action::Bind(e.id, None));
                                }
                                let keys_text = if shown.is_empty() { "—" } else { &shown };
                                ui.label(
                                    RichText::new(keys_text)
                                        .font(theme::mono(theme::SMALL))
                                        .color(theme::TEXT_SECONDARY()),
                                );
                            });
                        });
                        if recording {
                            let note = self
                                .record_note
                                .unwrap_or("Press the new shortcut. Esc leaves it as it is.");
                            ui.label(small(note, theme::ACCENT()));
                        }
                        let also = keys.map(|k| data.keymap.clashes(e.command, k));
                        if let Some(also) = also.filter(|a| !a.is_empty()) {
                            let text = format!("The same keys also mean: {}.", also.join(", "));
                            ui.label(small(text, theme::WARN()));
                        }
                    });
            });
        }
    }

    /// Trust: the folders whose settings and tasks may run programs.
    fn trust_ui(ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(small(
                "A trusted folder's own settings and tasks may run programs: language servers, \
                 formatters, agents, the terminal's shell, tasks, tests and the debugger. Git, \
                 and with it agent checkpoints and worktrees, runs only in a trusted folder.",
                theme::TEXT_SECONDARY(),
            ));
            if let Some((name, trusted)) = data.open {
                ui.add_space(8.0);
                if trusted {
                    ui.label(small(format!("{name} is trusted."), theme::TEXT_PRIMARY()));
                } else {
                    ui.label(small(format!("{name} is not trusted."), theme::WARN()));
                    ui.add_space(4.0);
                    let trust = "Trust this folder";
                    if paint::pill(ui, trust, PillKind::Outlined, PillSize::Inline).clicked() {
                        actions.push(Action::Trust);
                    }
                }
            }
        });
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            let head = format!("Trusted folders · {}", data.trusted.len());
            paint::micro_label(ui, &head, theme::TEXT_MUTED());
            for folder in data.trusted {
                ui.add_space(6.0);
                ui.push_id(folder, |ui| {
                    ui.horizontal(|ui| {
                        let stop = "Stop trusting";
                        if paint::pill(ui, stop, PillKind::Outlined, PillSize::Inline).clicked() {
                            actions.push(Action::Untrust(folder.clone()));
                        }
                        ui.label(
                            RichText::new(folder)
                                .font(theme::mono(theme::SMALL))
                                .color(theme::TEXT_SECONDARY()),
                        );
                    });
                });
            }
        });
    }

    /// About: the version, and where AtomaCode keeps its files.
    fn about_ui(ui: &mut Ui, data: &Data<'_>, actions: &mut Vec<Action>) {
        hairline(ui);
        Frame::NONE.inner_margin(PAD).show(ui, |ui| {
            ui.label(strong(format!("Atoma Code {}", env!("CARGO_PKG_VERSION"))));
            ui.add_space(8.0);
            let files = [
                ("Settings", "settings.toml", File::Settings),
                (
                    "This folder's settings",
                    ".atomacode/settings.toml",
                    File::FolderSettings,
                ),
                ("Keyboard shortcuts", "keymap.toml", File::Keymap),
            ];
            for (label, name, file) in files {
                if file == File::FolderSettings && data.open.is_none() {
                    continue;
                }
                ui.horizontal(|ui| {
                    let open = ui
                        .push_id(name, |ui| {
                            paint::pill(ui, "Open", PillKind::Outlined, PillSize::Inline)
                        })
                        .inner;
                    if open.clicked() {
                        actions.push(Action::Open(file));
                    }
                    ui.label(RichText::new(label).color(theme::TEXT_PRIMARY()));
                    ui.label(small(name, theme::TEXT_MUTED()));
                });
                ui.add_space(4.0);
            }
            ui.add_space(8.0);
            let folders = ["Settings folder", "Extensions, sessions and logs"];
            for (label, path) in folders.iter().zip(data.folders) {
                let Some(path) = path else { continue };
                ui.label(small(*label, theme::TEXT_MUTED()));
                ui.label(
                    RichText::new(path.display().to_string())
                        .font(theme::mono(theme::SMALL))
                        .color(theme::TEXT_SECONDARY()),
                );
                ui.add_space(4.0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: Modifiers = Modifiers::COMMAND;

    #[test]
    fn rows_name_real_keys_and_read_the_file() {
        // Every row's default loads as a setting, and its key is one the settings file takes.
        for r in ROWS {
            let value = match &r.kind {
                Kind::Toggle(d) => Value::Bool(!d),
                Kind::Choice(_, options) => Value::Text(options.last().unwrap().0.to_owned()),
                Kind::Number { max, step, .. } => number(*max, *step),
                Kind::Text(_) => Value::Text("x".into()),
            };
            let text = crate::settings::with_key("", r.key, Some(&value)).unwrap();
            let dir = std::env::temp_dir().join(format!("atomacode-rows-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join(format!("{}.toml", r.key));
            std::fs::write(&file, &text).unwrap();
            let (_, problems) = crate::settings::load(Some(&file), None, true);
            let _ = std::fs::remove_dir_all(&dir);
            assert!(problems.is_empty(), "{}: {problems:?}\n{text}", r.key);
            assert!(r.page < PAGES.len() && !r.label.is_empty() && r.help.ends_with('.'));
            if let Kind::Choice(default, options) = &r.kind {
                assert!(options.iter().any(|(v, _)| v == default), "{}", r.key);
            }
        }
        let table: toml::Table =
            toml::from_str("[editor]\nfont_size = 16\n[lsp.luau]\nenabled = false\n").unwrap();
        assert_eq!(
            at(&table, "editor.font_size").and_then(|v| v.as_integer()),
            Some(16)
        );
        assert_eq!(
            at(&table, "lsp.luau.enabled").and_then(|v| v.as_bool()),
            Some(false)
        );
        assert!(at(&table, "editor.zoom").is_none() && at(&table, "window.zoom").is_none());
        assert!(at(&table, "editor.font_size.more").is_none());
        // A whole number is written whole, a zoom with one decimal.
        assert_eq!(number(15.0, 1.0), Value::Int(15));
        assert_eq!(number(1.1 + 0.1, 0.1), Value::Float(1.2));
    }

    #[test]
    fn a_recorded_press_needs_a_modifier_or_a_function_key() {
        assert_eq!(
            recorded(Key::K, Modifiers::NONE),
            None,
            "a letter alone is typing"
        );
        assert_eq!(recorded(Key::K, Modifiers::SHIFT), None);
        assert_eq!(
            recorded(Key::F9, Modifiers::NONE),
            Some(KeyboardShortcut::new(Modifiers::NONE, Key::F9))
        );
        // Windows gives Ctrl as both `ctrl` and `command`: the shortcut keeps `command`, as
        // the default ones are written.
        let held = Modifiers {
            ctrl: true,
            command: true,
            shift: true,
            ..Modifiers::NONE
        };
        assert_eq!(
            recorded(Key::K, held),
            Some(KeyboardShortcut::new(CMD.plus(Modifiers::SHIFT), Key::K))
        );
        assert!(recorded(Key::Enter, Modifiers::ALT).is_some());
    }

    fn draw(view: &mut View, data: &Data<'_>, events: Vec<egui::Event>) -> Vec<Action> {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(860.0, 2400.0),
            )),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(input, |ui| actions = view.ui(ui, data));
        out.textures_delta.clear();
        actions
    }

    /// Every page draws, with and without things to list, and asks for nothing by itself.
    #[test]
    fn each_page_draws_and_a_press_is_recorded() {
        let empty = toml::Table::new();
        let user: toml::Table = toml::from_str(
            "[editor]\nfont_size = 18\nauto_save = \"after_delay\"\n[window]\nzoom = 1.5\n\
             [format]\nstylua = \"C:/tools/stylua.exe\"\n",
        )
        .unwrap();
        let folder: toml::Table = toml::from_str("[editor]\nfont_size = 12\n").unwrap();
        let keymap = Keymap::default();
        let extensions = crate::ext::builtin();
        let servers = [Server {
            name: "pyright".into(),
            line: "pyright-langserver --stdio".into(),
            files: ".py .pyi".into(),
            on: true,
            found: false,
        }];
        let agents = [("Claude".to_owned(), "claude-agent-acp".to_owned(), false)];
        let trusted = ["c:/work/project".to_owned()];
        let config = PathBuf::from("config");
        let full = Data {
            user: &user,
            folder: &folder,
            problem: None,
            keymap: &keymap,
            extensions: &extensions,
            colour_theme: None,
            servers: &servers,
            agents: &agents,
            trusted: &trusted,
            open: Some(("project", false)),
            folders: [Some(&config), None],
            fonts: Some(&[]),
        };
        let bare = Data {
            user: &empty,
            folder: &empty,
            extensions: &[],
            servers: &[],
            agents: &[],
            trusted: &[],
            open: None,
            folders: [None, None],
            fonts: None,
            ..full
        };
        let broken = Data {
            problem: Some("line 3: expected a value"),
            ..bare
        };
        let mut view = View::default();
        for (page, name) in PAGES.iter().enumerate() {
            view.page = page;
            for data in [&full, &bare, &broken] {
                assert_eq!(draw(&mut view, data, vec![]), [], "{name}");
            }
        }
        view.query = "save".into();
        assert_eq!(draw(&mut view, &full, vec![]), [], "search results");
        view.query = "no such setting".into();
        assert_eq!(draw(&mut view, &full, vec![]), [], "no results");

        // Keyboard: a press while recording binds the command; a bare letter is refused and
        // Esc gives up.
        let press = |key: Key, modifiers: Modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        view.query.clear();
        view.page = KEYBOARD;
        view.recording = Some(Command::Save);
        assert!(view.recording());
        assert_eq!(
            draw(&mut view, &full, vec![press(Key::K, Modifiers::NONE)]),
            []
        );
        assert!(view.recording() && view.record_note.is_some());
        let got = draw(
            &mut view,
            &full,
            vec![press(Key::K, CMD.plus(Modifiers::ALT))],
        );
        let keys = KeyboardShortcut::new(CMD.plus(Modifiers::ALT), Key::K);
        assert_eq!(got, [Action::Bind("save", Some(keys))]);
        assert!(!view.recording());
        view.recording = Some(Command::Save);
        assert_eq!(
            draw(&mut view, &full, vec![press(Key::Escape, Modifiers::NONE)]),
            []
        );
        assert!(!view.recording());
    }

    /// Under a row the folder's own file sets, the note says whether that value applies: an
    /// untrusted folder's fonts don't, its other settings do (ADR 0007, amended 2026-11-15).
    #[test]
    fn a_folder_font_is_said_to_wait_for_trust() {
        let empty = toml::Table::new();
        let folder: toml::Table =
            toml::from_str("[editor]\nfont = 'x.ttf'\nfont_size = 12\n[window]\nfont = 'y'\n")
                .unwrap();
        let keymap = Keymap::default();
        let notes = |trusted: bool| {
            let data = Data {
                user: &empty,
                folder: &folder,
                problem: None,
                keymap: &keymap,
                extensions: &[],
                colour_theme: None,
                servers: &[],
                agents: &[],
                trusted: &[],
                open: Some(("project", trusted)),
                fonts: None,
                folders: [None, None],
            };
            let ctx = egui::Context::default();
            theme::choose(&ctx, false);
            ctx.enable_accesskit();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(860.0, 2400.0),
                )),
                ..Default::default()
            };
            let mut view = View::default();
            let mut out = ctx.run_ui(input, |ui| {
                view.ui(ui, &data);
            });
            out.textures_delta.clear();
            let update = out
                .platform_output
                .accesskit_update
                .expect("AccessKit is on");
            let count = |text: &str| {
                let has = |n: &&egui::accesskit::Node| {
                    n.role() == egui::accesskit::Role::Label
                        && n.value().is_some_and(|v| v.starts_with(text))
                };
                update.nodes.iter().map(|(_, n)| n).filter(has).count()
            };
            (
                count("This folder's own settings file sets this, and wins here."),
                count("This folder's own settings file sets this; it applies once you trust"),
            )
        };
        assert_eq!(notes(false), (1, 2), "the code size wins; both fonts wait");
        assert_eq!(notes(true), (3, 0));
    }
}
