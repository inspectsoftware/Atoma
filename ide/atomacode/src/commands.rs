//! The command registry, the keymap that runs its commands from the keyboard (ADR 0007), and
//! the command palette (Ctrl+Shift+P, docs/ATOMACODE_DESIGN.md §4.20). One table feeds both,
//! so a command added here is reachable from the keyboard and from the palette.

use std::path::Path;

use egui::{
    Align2, Color32, Event, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, RichText, Sense,
    Stroke, TextEdit, pos2, vec2,
};
use serde::Deserialize;

use crate::settings::{Problem, toml_problem};
use crate::theme;

/// Everything the app can be asked to do from a shortcut or the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Palette,
    OpenFolder,
    Save,
    SaveAll,
    CloseTab,
    NextTab,
    PrevTab,
    Find,
    Replace,
    FindNext,
    FindPrev,
    ToggleSide,
    ToggleOutput,
    FocusTree,
    ShowFiles,
    ShowInstances,
    FocusOutput,
    NextLocation,
    PrevLocation,
    TrustFolder,
    OpenSettings,
    OpenWorkspaceSettings,
    OpenKeymap,
}

/// One registry row: the command, its stable id (keymap files name it, so renaming one
/// breaks them), its palette title, and its default shortcuts (the first is shown).
pub struct Entry {
    pub command: Command,
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static [KeyboardShortcut],
}

const fn key(m: Modifiers, k: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(m, k)
}
const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);
const NONE: Modifiers = Modifiers::NONE;
const SHIFT: Modifiers = Modifiers::SHIFT;

/// The registry (§7). Order is the palette's order for an empty query.
pub const COMMANDS: &[Entry] = &[
    Entry {
        command: Command::Palette,
        id: "command_palette",
        title: "Show all commands",
        keys: &[key(CMD_SHIFT, Key::P)],
    },
    Entry {
        command: Command::OpenFolder,
        id: "open_folder",
        title: "Open folder",
        keys: &[key(CMD, Key::O)],
    },
    Entry {
        command: Command::Save,
        id: "save",
        title: "Save",
        keys: &[key(CMD, Key::S)],
    },
    Entry {
        command: Command::SaveAll,
        id: "save_all",
        title: "Save all",
        keys: &[],
    },
    Entry {
        command: Command::CloseTab,
        id: "close_tab",
        title: "Close tab",
        keys: &[key(CMD, Key::W)],
    },
    Entry {
        command: Command::NextTab,
        id: "next_tab",
        title: "Next tab",
        keys: &[key(CMD, Key::Tab), key(CMD, Key::PageDown)],
    },
    Entry {
        command: Command::PrevTab,
        id: "prev_tab",
        title: "Previous tab",
        keys: &[key(CMD_SHIFT, Key::Tab), key(CMD, Key::PageUp)],
    },
    Entry {
        command: Command::Find,
        id: "find",
        title: "Find",
        keys: &[key(CMD, Key::F)],
    },
    Entry {
        command: Command::Replace,
        id: "replace",
        title: "Replace",
        keys: &[key(CMD, Key::H)],
    },
    Entry {
        command: Command::FindNext,
        id: "find_next",
        title: "Find next",
        keys: &[key(NONE, Key::F3)],
    },
    Entry {
        command: Command::FindPrev,
        id: "find_prev",
        title: "Find previous",
        keys: &[key(SHIFT, Key::F3)],
    },
    Entry {
        command: Command::ToggleSide,
        id: "toggle_side_panel",
        title: "Toggle side panel",
        keys: &[key(CMD, Key::B)],
    },
    Entry {
        command: Command::ToggleOutput,
        id: "toggle_output",
        title: "Toggle Output",
        keys: &[key(CMD, Key::J)],
    },
    Entry {
        command: Command::FocusTree,
        id: "focus_tree",
        title: "Focus the side panel tree",
        keys: &[key(CMD_SHIFT, Key::E)],
    },
    Entry {
        command: Command::ShowFiles,
        id: "show_files",
        title: "Show Files",
        keys: &[],
    },
    Entry {
        command: Command::ShowInstances,
        id: "show_instances",
        title: "Show Instances",
        keys: &[],
    },
    Entry {
        command: Command::FocusOutput,
        id: "focus_output",
        title: "Focus Output",
        keys: &[key(CMD_SHIFT, Key::U)],
    },
    Entry {
        command: Command::NextLocation,
        id: "next_location",
        title: "Go to next Output location",
        keys: &[key(NONE, Key::F8)],
    },
    Entry {
        command: Command::PrevLocation,
        id: "prev_location",
        title: "Go to previous Output location",
        keys: &[key(SHIFT, Key::F8)],
    },
    Entry {
        command: Command::TrustFolder,
        id: "trust_folder",
        title: "Trust this folder",
        keys: &[],
    },
    Entry {
        command: Command::OpenSettings,
        id: "open_settings",
        title: "Open settings",
        keys: &[key(CMD, Key::Comma)],
    },
    Entry {
        command: Command::OpenWorkspaceSettings,
        id: "open_workspace_settings",
        title: "Open folder settings",
        keys: &[],
    },
    Entry {
        command: Command::OpenKeymap,
        id: "open_keymap",
        title: "Open keyboard shortcuts",
        keys: &[],
    },
];

// ---------------------------------------------------------------------- keymap

/// Where a binding applies: anywhere, or only while that part of the window has keyboard
/// focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Always,
    Editor,
    Tree,
    Output,
    Find,
}

/// One shortcut (one key or a two-step chord) bound to a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub keys: Vec<KeyboardShortcut>,
    pub command: Command,
    pub when: When,
}

/// The effective bindings: `keymap.toml` entries first, then the registry defaults it did
/// not remove. Dispatch tries the most modifiers first (egui's `consume_shortcut` ignores
/// extra Shift and Alt, so Ctrl+Shift+Tab must come before Ctrl+Tab), then focus-specific
/// bindings before `Always` ones, then file order.
pub struct Keymap {
    /// User entries, then defaults.
    bindings: Vec<Binding>,
    /// Indexes into `bindings` in dispatch order.
    order: Vec<usize>,
    /// The first step of a chord, waiting for the second key.
    pending: Option<KeyboardShortcut>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeymapFile {
    #[serde(default)]
    bind: Vec<toml::Spanned<BindEntry>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindEntry {
    key: Option<String>,
    command: String,
    when: Option<String>,
}

/// Parses `ctrl+shift+p` or a chord `ctrl+k ctrl+c`. `ctrl` and `cmd` both mean the
/// platform's command key (Ctrl, or ⌘ on macOS), as the defaults do. Key names are egui's
/// (`PageDown`, `F3`, `Escape`, `Comma` or `,`), any case.
pub fn parse_keys(s: &str) -> Result<Vec<KeyboardShortcut>, String> {
    let strokes: Vec<&str> = s.split_whitespace().collect();
    if strokes.is_empty() || strokes.len() > 2 {
        return Err(format!("\"{s}\": give one key or a two-step chord"));
    }
    strokes
        .iter()
        .map(|stroke| {
            let mut rest = *stroke;
            let mut m = Modifiers::NONE;
            loop {
                let lower = rest.to_ascii_lowercase();
                let (len, add) = if lower.starts_with("ctrl+") || lower.starts_with("cmd+") {
                    (lower.find('+').unwrap() + 1, Modifiers::COMMAND)
                } else if lower.starts_with("shift+") {
                    (6, Modifiers::SHIFT)
                } else if lower.starts_with("alt+") {
                    (4, Modifiers::ALT)
                } else {
                    break;
                };
                m = m.plus(add);
                rest = &rest[len..];
            }
            Key::ALL
                .iter()
                .copied()
                .find(|k| k.name().eq_ignore_ascii_case(rest))
                .or_else(|| Key::from_name(rest))
                .map(|k| KeyboardShortcut::new(m, k))
                .ok_or_else(|| format!("unknown key \"{rest}\" in \"{s}\""))
        })
        .collect()
}

fn parse_when(s: &str) -> Option<When> {
    Some(match s {
        "editor" => When::Editor,
        "tree" => When::Tree,
        "output" => When::Output,
        "find" => When::Find,
        _ => return None,
    })
}

fn weight(m: Modifiers) -> u8 {
    u8::from(m.command) + u8::from(m.ctrl) + u8::from(m.shift) + u8::from(m.alt)
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::from_toml("", Path::new(crate::settings::KEYMAP_FILE)).0
    }
}

impl Keymap {
    /// The keymap from a `keymap.toml`'s text. Bad entries are skipped and reported; a file
    /// that does not parse leaves the defaults alone.
    pub fn from_toml(text: &str, file: &Path) -> (Keymap, Vec<Problem>) {
        let mut problems = Vec::new();
        let entries = match toml::from_str::<KeymapFile>(text) {
            Ok(f) => f.bind,
            Err(e) => {
                problems.push(toml_problem(text, file, &e));
                Vec::new()
            }
        };
        let mut user = Vec::new();
        let mut removed: Vec<(Command, Option<Vec<KeyboardShortcut>>)> = Vec::new();
        for spanned in entries {
            let line = crate::settings::line_of(text, spanned.span().start);
            let mut problem = |message: String| {
                problems.push(Problem {
                    file: file.to_path_buf(),
                    line,
                    message,
                    error: true,
                })
            };
            let b = spanned.into_inner();
            let (remove, id) = match b.command.strip_prefix('-') {
                Some(id) => (true, id),
                None => (false, b.command.as_str()),
            };
            let Some(e) = COMMANDS.iter().find(|e| e.id == id) else {
                problem(format!("unknown command \"{id}\""));
                continue;
            };
            let keys = match b.key.as_deref().map(parse_keys) {
                Some(Ok(k)) => Some(k),
                Some(Err(m)) => {
                    problem(m);
                    continue;
                }
                None => None,
            };
            let when = match b.when.as_deref() {
                None => When::Always,
                Some(w) => match parse_when(w) {
                    Some(w) => w,
                    None => {
                        problem(format!(
                            "unknown when \"{w}\": use editor, tree, output or find"
                        ));
                        continue;
                    }
                },
            };
            if remove {
                removed.push((e.command, keys));
            } else if let Some(keys) = keys {
                user.push(Binding {
                    keys,
                    command: e.command,
                    when,
                });
            } else {
                problem(format!("[[bind]] for \"{id}\" needs a key"));
            }
        }
        let defaults = COMMANDS.iter().flat_map(|e| {
            e.keys.iter().map(|k| Binding {
                keys: vec![*k],
                command: e.command,
                when: When::Always,
            })
        });
        let mut bindings: Vec<Binding> = user;
        bindings.extend(defaults.filter(|d| {
            !removed
                .iter()
                .any(|(c, k)| *c == d.command && k.as_ref().is_none_or(|k| *k == d.keys))
        }));
        let mut order: Vec<usize> = (0..bindings.len()).collect();
        order.sort_by_key(|&i| {
            let b = &bindings[i];
            (
                std::cmp::Reverse(weight(b.keys[0].modifiers)),
                b.when == When::Always,
            )
        });
        (
            Keymap {
                bindings,
                order,
                pending: None,
            },
            problems,
        )
    }

    /// The shortcut the palette shows for `command` (a user binding before a default).
    pub fn keys_for(&self, command: Command) -> Option<&[KeyboardShortcut]> {
        self.bindings
            .iter()
            .find(|b| b.command == command)
            .map(|b| b.keys.as_slice())
    }

    fn in_order(&self) -> impl Iterator<Item = &Binding> {
        self.order.iter().map(|&i| &self.bindings[i])
    }

    /// The first step of a chord waiting for its second key, for the status bar.
    pub fn pending(&self) -> Option<KeyboardShortcut> {
        self.pending
    }

    /// Consumes this frame's key presses that match a binding for the focus context
    /// `now`, and returns the command to run. A chord's first step is held until the next
    /// key: a second step that matches no chord is swallowed and returned as `Err` with
    /// the chord's text, so the app can say so.
    pub fn dispatch(&mut self, ctx: &egui::Context, now: When) -> Result<Option<Command>, String> {
        let applies = |b: &Binding| b.when == When::Always || b.when == now;
        if let Some(first) = self.pending {
            let pressed = ctx.input(|i| {
                i.events
                    .iter()
                    .any(|e| matches!(e, Event::Key { pressed: true, .. }))
            });
            if !pressed {
                return Ok(None);
            }
            self.pending = None;
            for b in self
                .in_order()
                .filter(|b| b.keys.len() == 2 && b.keys[0] == first)
            {
                if applies(b) && ctx.input_mut(|i| i.consume_shortcut(&b.keys[1])) {
                    return Ok(Some(b.command));
                }
            }
            ctx.input_mut(|i| {
                i.events
                    .retain(|e| !matches!(e, Event::Key { .. } | Event::Text(_)))
            });
            return Err(format!(
                "{} then that key is not a shortcut",
                ctx.format_shortcut(&first)
            ));
        }
        // A chord's first step wins over a single key bound to the same shortcut.
        let mut chord_start = None;
        for b in self.in_order().filter(|b| b.keys.len() == 2) {
            if applies(b) && ctx.input_mut(|i| i.consume_shortcut(&b.keys[0])) {
                chord_start = Some(b.keys[0]);
                break;
            }
        }
        if chord_start.is_some() {
            self.pending = chord_start;
            return Ok(None);
        }
        for b in self.in_order().filter(|b| b.keys.len() == 1) {
            if applies(b) && ctx.input_mut(|i| i.consume_shortcut(&b.keys[0])) {
                return Ok(Some(b.command));
            }
        }
        Ok(None)
    }
}

/// `Ctrl+K Ctrl+C` for display.
pub fn format_keys(ctx: &egui::Context, keys: &[KeyboardShortcut]) -> String {
    keys.iter()
        .map(|k| ctx.format_shortcut(k))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Matches `query` as a case-insensitive subsequence of `text`. Returns a score (higher is
/// better) and the char positions matched, or `None` when some query char is missing.
/// Consecutive chars and word starts score higher; skipped chars after the first match cost.
pub fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    let mut positions: Vec<usize> = Vec::new();
    let mut score = 0;
    let mut at = 0;
    for qc in query.chars().filter(|c| !c.is_whitespace()) {
        let qc = qc.to_lowercase().next().unwrap_or(qc);
        let found = (at..chars.len()).find(|&i| chars[i].to_lowercase().next() == Some(qc))?;
        score += 1;
        if let Some(&prev) = positions.last() {
            if found == prev + 1 {
                score += 5;
            } else {
                score -= (found - prev - 1).min(10) as i32;
            }
        }
        if found == 0 || !chars[found - 1].is_alphanumeric() {
            score += 8;
        }
        positions.push(found);
        at = found + 1;
    }
    Some((score, positions))
}

/// The palette's state: open or not, the typed query and the highlighted row.
#[derive(Default)]
pub struct Palette {
    pub open: bool,
    query: String,
    selected: usize,
    focus: bool,
}

impl Palette {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.focus = true;
    }

    /// The registry rows matching the query, best first (ties keep registry order).
    fn rows(&self) -> Vec<(&'static Entry, Vec<usize>)> {
        let mut rows: Vec<(i32, usize, &'static Entry, Vec<usize>)> = COMMANDS
            .iter()
            .enumerate()
            .filter(|(_, e)| e.command != Command::Palette)
            .filter_map(|(i, e)| fuzzy(&self.query, e.title).map(|(s, p)| (s, i, e, p)))
            .collect();
        rows.sort_by_key(|(s, i, _, _)| (std::cmp::Reverse(*s), *i));
        rows.into_iter().map(|(_, _, e, p)| (e, p)).collect()
    }

    /// Draws the palette while open (§4.20), with each command's effective shortcut. Up/Down
    /// move, Enter or a click runs, Esc or a click outside closes. Returns the command to run.
    pub fn ui(&mut self, ctx: &egui::Context, keymap: &Keymap) -> Option<Command> {
        if !self.open {
            return None;
        }
        let (up, down, enter, esc) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let rows = self.rows();
        let n = rows.len();
        if n > 0 {
            if down {
                self.selected = (self.selected + 1) % n;
            }
            if up {
                self.selected = (self.selected + n - 1) % n;
            }
        }
        self.selected = self.selected.min(n.saturating_sub(1));
        let mut run = (enter && n > 0).then(|| rows[self.selected].0.command);

        let id = Id::unique("command-palette");
        let frame = Frame::NONE
            .fill(theme::BG_SURFACE)
            .stroke(Stroke::new(1.0, theme::LINE_STRONG))
            .corner_radius(12)
            .inner_margin(Margin::same(8))
            .shadow(ctx.global_style().visuals.window_shadow);
        let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, vec2(0.0, 64.0));
        let modal = egui::Modal::new(id)
            .area(area)
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(60))
            .show(ctx, |ui| {
                ui.set_width(560.0);
                let edit = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(id.with("query"))
                        .hint_text("Type a command")
                        .font(theme::ui_font(theme::BODY))
                        .desired_width(f32::INFINITY),
                );
                if std::mem::take(&mut self.focus) || !edit.has_focus() {
                    edit.request_focus();
                }
                if edit.changed() {
                    self.selected = 0;
                }
                ui.add_space(6.0);
                if rows.is_empty() {
                    ui.label(
                        RichText::new("No matching commands")
                            .font(theme::ui_font(theme::BODY))
                            .color(theme::TEXT_MUTED),
                    );
                }
                for (i, (entry, matched)) in rows.iter().take(12).enumerate() {
                    let (rect, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                    if resp.hovered() && ui.input(|inp| inp.pointer.delta() != egui::Vec2::ZERO) {
                        self.selected = i;
                    }
                    let p = ui.painter();
                    if i == self.selected {
                        p.rect_filled(rect, 6.0, theme::BG_PILL);
                    }
                    let mut job = egui::text::LayoutJob::default();
                    for (k, c) in entry.title.chars().enumerate() {
                        let colour = if matched.contains(&k) {
                            theme::TEXT_PRIMARY
                        } else {
                            theme::TEXT_SECONDARY
                        };
                        let font = if matched.contains(&k) {
                            theme::semibold(theme::BODY)
                        } else {
                            theme::ui_font(theme::BODY)
                        };
                        job.append(
                            &c.to_string(),
                            0.0,
                            egui::text::TextFormat::simple(font, colour),
                        );
                    }
                    let g = p.layout_job(job);
                    p.galley(
                        pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0),
                        g,
                        theme::TEXT_PRIMARY,
                    );
                    if let Some(k) = keymap.keys_for(entry.command) {
                        p.text(
                            pos2(rect.right() - 10.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            format_keys(ui.ctx(), k),
                            theme::ui_font(theme::SMALL),
                            theme::TEXT_MUTED,
                        );
                    }
                    if resp.clicked() {
                        run = Some(entry.command);
                    }
                }
            });
        if run.is_some() || esc || modal.should_close() {
            self.open = false;
        }
        run
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_word_starts_and_runs() {
        assert!(fuzzy("tgo", "Toggle Output").is_some());
        assert!(fuzzy("xyz", "Toggle Output").is_none());
        assert_eq!(fuzzy("", "Save").map(|(s, _)| s), Some(0));
        let (_, pos) = fuzzy("to", "Toggle Output").unwrap();
        assert_eq!(pos, [0, 1]);
        // A word-start match beats a scattered one.
        let save = fuzzy("sa", "Save all").unwrap().0;
        let side = fuzzy("sa", "Show all commands").unwrap().0;
        assert!(save > side, "{save} vs {side}");
    }

    #[test]
    fn registry_ids_and_default_keys_are_unique_and_ordered() {
        for (i, a) in COMMANDS.iter().enumerate() {
            for b in &COMMANDS[i + 1..] {
                assert!(a.id != b.id, "duplicate id {}", a.id);
            }
        }
        let k = Keymap::default();
        let all: Vec<&Binding> = k.in_order().collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert!(a.keys != b.keys, "duplicate shortcut {:?}", a.keys);
            }
        }
        let pos = |s: KeyboardShortcut| all.iter().position(|b| b.keys == [s]).unwrap();
        assert!(pos(key(CMD_SHIFT, Key::Tab)) < pos(key(CMD, Key::Tab)));
        assert!(pos(key(SHIFT, Key::F3)) < pos(key(NONE, Key::F3)));
        assert!(pos(key(SHIFT, Key::F8)) < pos(key(NONE, Key::F8)));
    }

    #[test]
    fn parses_keys_and_chords() {
        assert_eq!(parse_keys("ctrl+shift+p"), Ok(vec![key(CMD_SHIFT, Key::P)]));
        assert_eq!(parse_keys("Shift+F3"), Ok(vec![key(SHIFT, Key::F3)]));
        assert_eq!(
            parse_keys("cmd+pagedown"),
            Ok(vec![key(CMD, Key::PageDown)])
        );
        assert_eq!(parse_keys("ctrl++"), Ok(vec![key(CMD, Key::Plus)]));
        assert_eq!(
            parse_keys("ctrl+k  ctrl+c"),
            Ok(vec![key(CMD, Key::K), key(CMD, Key::C)])
        );
        assert_eq!(
            parse_keys("alt+,"),
            Ok(vec![key(Modifiers::ALT, Key::Comma)])
        );
        assert!(parse_keys("ctrl+nope").is_err());
        assert!(parse_keys("").is_err());
        assert!(parse_keys("a b c").is_err());
    }

    #[test]
    fn keymap_file_adds_overrides_removes_and_reports() {
        let text = "\
[[bind]]
key = \"ctrl+shift+k\"
command = \"close_tab\"
when = \"editor\"

[[bind]]
command = \"-save\"

[[bind]]
key = \"ctrl+w\"
command = \"-close_tab\"

[[bind]]
key = \"ctrl+q\"
command = \"no_such\"

[[bind]]
key = \"ctrl+q\"
command = \"save\"
when = \"sidebar\"
";
        let (k, p) = Keymap::from_toml(text, Path::new("keymap.toml"));
        let lines: Vec<usize> = p.iter().map(|p| p.line).collect();
        assert_eq!(lines, [13, 17], "each entry's [[bind]] line: {p:?}");
        assert_eq!(
            k.keys_for(Command::CloseTab),
            Some(&[key(CMD_SHIFT, Key::K)][..])
        );
        assert!(
            k.keys_for(Command::Save).is_none(),
            "every save binding removed"
        );
        assert!(
            !k.bindings.iter().any(|b| b.keys == [key(CMD, Key::W)]),
            "only that one default removed"
        );
        let (k, p) = Keymap::from_toml("[[bind]\n", Path::new("keymap.toml"));
        assert_eq!(p.len(), 1);
        assert!(
            k.keys_for(Command::Save).is_some(),
            "a broken file keeps the defaults"
        );
    }

    fn press(k: Key, m: Modifiers) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }
    }

    /// Runs one frame of dispatch with these events.
    fn dispatch(
        ctx: &egui::Context,
        k: &mut Keymap,
        now: When,
        events: Vec<egui::Event>,
    ) -> Result<Option<Command>, String> {
        let mut r = Ok(None);
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| r = k.dispatch(ui.ctx(), now));
        out.textures_delta.clear();
        r
    }

    #[test]
    fn dispatch_honours_when_and_chords() {
        let ctx = egui::Context::default();
        let text = "\
[[bind]]
key = \"ctrl+k ctrl+w\"
command = \"save_all\"

[[bind]]
key = \"f2\"
command = \"find\"
when = \"editor\"
";
        let (mut k, p) = Keymap::from_toml(text, Path::new("keymap.toml"));
        assert!(p.is_empty(), "{p:?}");
        let ctrl = Modifiers::COMMAND;
        let shift_ctrl = ctrl.plus(Modifiers::SHIFT);
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Always,
                vec![press(Key::Tab, shift_ctrl)]
            ),
            Ok(Some(Command::PrevTab)),
            "Ctrl+Shift+Tab is not taken for Ctrl+Tab"
        );
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Tree,
                vec![press(Key::F2, Modifiers::NONE)]
            ),
            Ok(None)
        );
        assert_eq!(
            dispatch(
                &ctx,
                &mut k,
                When::Editor,
                vec![press(Key::F2, Modifiers::NONE)]
            ),
            Ok(Some(Command::Find))
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::K, ctrl)]),
            Ok(None)
        );
        assert!(k.pending().is_some());
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![]),
            Ok(None),
            "still waiting"
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::W, ctrl)]),
            Ok(Some(Command::SaveAll)),
            "the chord, not Ctrl+W"
        );
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::K, ctrl)]),
            Ok(None)
        );
        assert!(
            dispatch(
                &ctx,
                &mut k,
                When::Always,
                vec![press(Key::X, Modifiers::NONE)]
            )
            .is_err()
        );
        assert!(k.pending().is_none());
        assert_eq!(
            dispatch(&ctx, &mut k, When::Always, vec![press(Key::W, ctrl)]),
            Ok(Some(Command::CloseTab)),
            "Ctrl+W alone still closes"
        );
    }

    #[test]
    fn palette_filters_and_runs_with_keys() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut p = Palette::default();
        p.show();
        let frame = |p: &mut Palette, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(900.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut ran = None;
            let mut out = ctx.run_ui(input, |ui| ran = p.ui(ui.ctx(), &Keymap::default()));
            out.textures_delta.clear();
            ran
        };
        let key_ev = |k: Key| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&mut p, vec![]);
        frame(&mut p, vec![egui::Event::Text("tog out".into())]);
        assert_eq!(p.rows()[0].0.command, Command::ToggleOutput);
        assert_eq!(
            frame(&mut p, vec![key_ev(Key::Enter)]),
            Some(Command::ToggleOutput)
        );
        assert!(!p.open);
        p.show();
        frame(&mut p, vec![]);
        frame(&mut p, vec![key_ev(Key::Escape)]);
        assert!(!p.open, "Esc closes");
    }
}
