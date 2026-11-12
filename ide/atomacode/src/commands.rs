//! The command registry, the keyboard shortcuts that run its commands, and the command
//! palette (Ctrl+Shift+P, docs/ATOMACODE_DESIGN.md §4.20). One table feeds both, so a command
//! added here is reachable from the keyboard and from the palette.

use egui::{
    Align2, Color32, Frame, Id, Key, KeyboardShortcut, Margin, Modifiers, RichText, Sense, Stroke,
    TextEdit, pos2, vec2,
};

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
}

/// One registry row: the command, its palette title, and its shortcuts (the first is shown).
pub struct Entry {
    pub command: Command,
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
        title: "Show all commands",
        keys: &[key(CMD_SHIFT, Key::P)],
    },
    Entry {
        command: Command::OpenFolder,
        title: "Open folder",
        keys: &[key(CMD, Key::O)],
    },
    Entry {
        command: Command::Save,
        title: "Save",
        keys: &[key(CMD, Key::S)],
    },
    Entry {
        command: Command::SaveAll,
        title: "Save all",
        keys: &[],
    },
    Entry {
        command: Command::CloseTab,
        title: "Close tab",
        keys: &[key(CMD, Key::W)],
    },
    Entry {
        command: Command::NextTab,
        title: "Next tab",
        keys: &[key(CMD, Key::Tab), key(CMD, Key::PageDown)],
    },
    Entry {
        command: Command::PrevTab,
        title: "Previous tab",
        keys: &[key(CMD_SHIFT, Key::Tab), key(CMD, Key::PageUp)],
    },
    Entry {
        command: Command::Find,
        title: "Find",
        keys: &[key(CMD, Key::F)],
    },
    Entry {
        command: Command::Replace,
        title: "Replace",
        keys: &[key(CMD, Key::H)],
    },
    Entry {
        command: Command::FindNext,
        title: "Find next",
        keys: &[key(NONE, Key::F3)],
    },
    Entry {
        command: Command::FindPrev,
        title: "Find previous",
        keys: &[key(SHIFT, Key::F3)],
    },
    Entry {
        command: Command::ToggleSide,
        title: "Toggle side panel",
        keys: &[key(CMD, Key::B)],
    },
    Entry {
        command: Command::ToggleOutput,
        title: "Toggle Output",
        keys: &[key(CMD, Key::J)],
    },
    Entry {
        command: Command::FocusTree,
        title: "Focus the side panel tree",
        keys: &[key(CMD_SHIFT, Key::E)],
    },
    Entry {
        command: Command::ShowFiles,
        title: "Show Files",
        keys: &[],
    },
    Entry {
        command: Command::ShowInstances,
        title: "Show Instances",
        keys: &[],
    },
    Entry {
        command: Command::FocusOutput,
        title: "Focus Output",
        keys: &[key(CMD_SHIFT, Key::U)],
    },
    Entry {
        command: Command::NextLocation,
        title: "Go to next Output location",
        keys: &[key(NONE, Key::F8)],
    },
    Entry {
        command: Command::PrevLocation,
        title: "Go to previous Output location",
        keys: &[key(SHIFT, Key::F8)],
    },
];

/// Every (shortcut, command), most modifiers first: `consume_shortcut` ignores extra Shift
/// and Alt, so Ctrl+Shift+Tab must be tried before Ctrl+Tab.
pub fn shortcuts() -> Vec<(KeyboardShortcut, Command)> {
    let mut all: Vec<(KeyboardShortcut, Command)> = COMMANDS
        .iter()
        .flat_map(|e| e.keys.iter().map(move |k| (*k, e.command)))
        .collect();
    let weight =
        |m: Modifiers| u8::from(m.command) + u8::from(m.ctrl) + u8::from(m.shift) + u8::from(m.alt);
    all.sort_by_key(|(k, _)| std::cmp::Reverse(weight(k.modifiers)));
    all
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

    /// Draws the palette while open (§4.20). Up/Down move, Enter or a click runs, Esc or a
    /// click outside closes. Returns the command to run.
    pub fn ui(&mut self, ctx: &egui::Context) -> Option<Command> {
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
                    if let Some(k) = entry.keys.first() {
                        p.text(
                            pos2(rect.right() - 10.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            ui.ctx().format_shortcut(k),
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
    fn registry_has_no_duplicate_shortcuts_and_orders_specific_first() {
        let all = shortcuts();
        for (i, (a, _)) in all.iter().enumerate() {
            for (b, _) in &all[i + 1..] {
                assert!(a != b, "duplicate shortcut {a:?}");
            }
        }
        let pos = |k: KeyboardShortcut| all.iter().position(|(s, _)| *s == k).unwrap();
        assert!(pos(key(CMD_SHIFT, Key::Tab)) < pos(key(CMD, Key::Tab)));
        assert!(pos(key(SHIFT, Key::F3)) < pos(key(NONE, Key::F3)));
        assert!(pos(key(SHIFT, Key::F8)) < pos(key(NONE, Key::F8)));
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
            let mut out = ctx.run_ui(input, |ui| ran = p.ui(ui.ctx()));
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
