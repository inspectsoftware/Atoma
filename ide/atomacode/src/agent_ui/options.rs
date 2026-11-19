//! The agent's options under the composer (ADR 0027, amended): every one with its name, a
//! menu for a list, segments for levels, a switch for on and off. The owner picked this
//! from three prototypes on 2026-11-19 ("no idea what i'm even supposed to be picking").

use super::*;
use acp_schema::{SessionConfigKind, SessionConfigOptionCategory as Category};

/// A menu lists this many choices, then the rest under `More`.
const MENU_FIRST: usize = 5;

/// How one option with choices is shown.
#[derive(Debug, PartialEq, Eq)]
enum Control {
    /// On and off: the indexes of the two choices.
    Switch {
        on: usize,
        off: usize,
    },
    Levels,
    Menu,
}

/// One choice of an option: its value, its name, and what the agent says about it.
struct Choice {
    value: acp_schema::SessionConfigValueId,
    name: String,
    about: Option<String>,
}

fn control_for(level: bool, choices: &[Choice]) -> Control {
    let at = |want: &[&str]| {
        choices
            .iter()
            .position(|c| want.contains(&c.value.0.to_lowercase().as_str()))
    };
    if choices.len() == 2
        && let (Some(on), Some(off)) = (at(&["on", "true"]), at(&["off", "false"]))
    {
        return Control::Switch { on, off };
    }
    let short = choices
        .iter()
        .all(|c| c.about.is_none() && c.name.chars().count() <= 10);
    if (2..=6).contains(&choices.len()) && (level || short) {
        Control::Levels
    } else {
        Control::Menu
    }
}

/// A mode that lets the agent act without asking (ADR 0029): switching to it asks first.
fn risky(id: &str, name: &str) -> bool {
    let both = format!("{id} {name}").to_lowercase();
    ["bypass", "yolo", "full-access", "full access", "dangerous"]
        .iter()
        .any(|w| both.contains(w))
}

/// A level's name as shown: the agent's raw short forms written out.
fn level_name(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "xhigh" | "x-high" => "Extra high".into(),
        _ => name.to_owned(),
    }
}

/// What a menu's button says: the choice's name, or what a `Default` stands for when the
/// agent says so ("Default (recommended)" with "Opus 5.5" becomes "Opus 5.5").
fn shown(c: &Choice) -> String {
    match &c.about {
        Some(about) if c.value.0.eq_ignore_ascii_case("default") && !about.is_empty() => {
            format!("Default ({about})")
        }
        _ => c.name.clone(),
    }
}

impl AgentPanel {
    /// The row under the composer's card: the mode and the agent's options at the left,
    /// wrapping, and the agent at the right.
    pub(super) fn options_row(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let agent_id = self.agent_id().to_owned();
        let agent_w = ui
            .painter()
            .layout_no_wrap(
                self.name(&agent_id),
                theme::ui_font(theme::SMALL),
                Color32::PLACEHOLDER,
            )
            .size()
            .x
            + 52.0;
        ui.add_space(6.0);
        ui.horizontal_top(|ui| {
            ui.add_space(4.0);
            let w = (ui.available_width() - agent_w - 8.0).max(120.0);
            let wrap = Layout::left_to_right(Align::Center).with_main_wrap(true);
            ui.allocate_ui_with_layout(vec2(w, 26.0), wrap, |ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 6.0);
                self.option_fields(ui, &agent_id, clicks);
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                ui.add_space(4.0);
                self.agent_chip(ui, clicks);
            });
        });
    }

    fn option_fields(&self, ui: &mut Ui, agent_id: &str, clicks: &mut Vec<Click>) {
        let Some(s) = &self.session else { return };
        if s.modes.is_none() && s.config.is_empty() && !s.is_live() && self.folder.is_some() {
            let name = self.name(agent_id);
            let text = if self.trusted {
                format!("{name}'s mode and model show here once it has started.")
            } else {
                format!(
                    "{name}'s mode and model show here after your first message, or as soon \
                     as you trust this folder."
                )
            };
            ui.label(
                RichText::new(text)
                    .font(theme::ui_font(theme::SMALL))
                    .color(theme::TEXT_MUTED()),
            );
            return;
        }
        let modes = s.modes.as_ref().filter(|m| !m.available_modes.is_empty());
        if let Some(m) = modes {
            let current = &m.current_mode_id.0;
            let name = m
                .available_modes
                .iter()
                .find(|x| x.id.0 == *current)
                .map_or_else(|| current.to_string(), |x| x.name.clone());
            let ask = self.spec(agent_id).and_then(|s| s.ask_mode.as_deref());
            let warn = ask.is_some_and(|a| a != &**current);
            let ask_name = ask
                .and_then(|a| m.available_modes.iter().find(|x| &*x.id.0 == a))
                .map_or_else(|| "the asking mode".to_owned(), |x| x.name.clone());
            let hint = if warn {
                format!(
                    "{name}: the agent may change files or run commands without asking you \
                     first. {ask_name} asks every time."
                )
            } else {
                "How much the agent may do without asking you".to_owned()
            };
            let field = soft::field_menu(ui, "Mode", &name, warn).on_hover_text(hint);
            egui::Popup::menu(&field).show(|ui| {
                for mode in &m.available_modes {
                    let on = mode.id.0 == *current;
                    if soft::menu_item(ui, on, &mode.name, mode.description.as_deref()).clicked() {
                        let id = mode.id.0.to_string();
                        clicks.push(if risky(&id, &mode.name) {
                            Click::AskMode(id, mode.name.clone())
                        } else {
                            Click::SetMode(id)
                        });
                    }
                }
            });
        }
        for opt in &s.config {
            // The mode is above already: an agent may list it as an option too.
            if modes.is_some() && opt.category == Some(Category::Mode) {
                continue;
            }
            let about = opt.description.as_deref().unwrap_or_default();
            let set = |clicks: &mut Vec<Click>, v: acp_schema::SessionConfigOptionValue| {
                clicks.push(Click::SetConfig(opt.id.0.to_string(), v));
            };
            match &opt.kind {
                SessionConfigKind::Select(sel) => {
                    let options: Vec<acp_schema::SessionConfigSelectOption> = match &sel.options {
                        acp_schema::SessionConfigSelectOptions::Ungrouped(v) => v.clone(),
                        acp_schema::SessionConfigSelectOptions::Grouped(g) => {
                            g.iter().flat_map(|g| g.options.clone()).collect()
                        }
                        _ => Vec::new(),
                    };
                    let choices: Vec<Choice> = options
                        .into_iter()
                        .map(|o| Choice {
                            value: o.value,
                            name: o.name,
                            about: o.description,
                        })
                        .collect();
                    let at = choices.iter().position(|c| c.value == sel.current_value);
                    let level = opt.category == Some(Category::ThoughtLevel);
                    match control_for(level, &choices) {
                        Control::Switch { on, off } => {
                            let is_on = at == Some(on);
                            if soft::field_switch(ui, &opt.name, is_on)
                                .on_hover_text(about)
                                .clicked()
                            {
                                let to = if is_on { off } else { on };
                                set(clicks, choices[to].value.clone().into());
                            }
                        }
                        Control::Levels => {
                            let names: Vec<String> =
                                choices.iter().map(|c| level_name(&c.name)).collect();
                            let current = at.unwrap_or(usize::MAX);
                            let hint = if level {
                                format!(
                                    "{about}\nHow long the agent thinks before it answers: \
                                     higher is slower and uses more of your plan. Default is \
                                     the agent's own choice for its model."
                                )
                            } else {
                                about.to_owned()
                            };
                            let step = level
                                && ui.input_mut(|i| {
                                    i.consume_key(
                                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                                        Key::E,
                                    )
                                });
                            let stepped = step.then(|| at.map_or(0, |a| (a + 1) % choices.len()));
                            let hint = if level {
                                format!("{hint}\nCtrl+Shift+E steps through the levels.")
                            } else {
                                hint
                            };
                            if let Some(i) =
                                soft::field_levels(ui, &opt.name, &names, current, hint.trim())
                                    .or(stepped)
                            {
                                set(clicks, choices[i].value.clone().into());
                            }
                        }
                        Control::Menu => {
                            let value = at.map_or_else(
                                || sel.current_value.0.to_string(),
                                |i| shown(&choices[i]),
                            );
                            let field =
                                soft::field_menu(ui, &opt.name, &value, false).on_hover_text(about);
                            egui::Popup::menu(&field).show(|ui| {
                                let item = |ui: &mut Ui, clicks: &mut Vec<Click>, c: &Choice| {
                                    let on = c.value == sel.current_value;
                                    if soft::menu_item(ui, on, &c.name, c.about.as_deref())
                                        .clicked()
                                    {
                                        set(clicks, c.value.clone().into());
                                    }
                                };
                                // A short list whole; a long one's rest under `More`.
                                let first = if choices.len() > MENU_FIRST + 2 {
                                    MENU_FIRST
                                } else {
                                    choices.len()
                                };
                                for c in &choices[..first] {
                                    item(ui, clicks, c);
                                }
                                if first < choices.len() {
                                    ui.separator();
                                    let rest = choices.len() - first;
                                    let more = if opt.category == Some(Category::Model) {
                                        format!("Older models ({rest})")
                                    } else {
                                        format!("More ({rest})")
                                    };
                                    ui.menu_button(more, |ui| {
                                        for c in &choices[first..] {
                                            item(ui, clicks, c);
                                        }
                                    });
                                }
                            });
                        }
                    }
                }
                SessionConfigKind::Boolean(b) => {
                    let flipped = soft::field_switch(ui, &opt.name, b.current_value)
                        .on_hover_text(about)
                        .clicked();
                    if flipped {
                        set(clicks, (!b.current_value).into());
                    }
                }
                _ => {}
            }
        }
        if soft::field_switch(ui, "Follow", self.follow)
            .on_hover_text("The editor goes to each file the agent writes or points at")
            .clicked()
        {
            clicks.push(Click::ToggleFollow);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(value: &str, name: &str, about: Option<&str>) -> Choice {
        Choice {
            value: acp_schema::SessionConfigValueId::new(value),
            name: name.into(),
            about: about.map(str::to_owned),
        }
    }

    /// The options claude-agent-acp 0.109.0 lists, each as the control it gets.
    #[test]
    fn each_option_gets_the_control_that_fits_it() {
        let fast = [choice("off", "Off", None), choice("on", "On", None)];
        assert_eq!(control_for(false, &fast), Control::Switch { on: 1, off: 0 });
        let ultracode = [choice("on", "On", None), choice("off", "Off", None)];
        assert_eq!(
            control_for(false, &ultracode),
            Control::Switch { on: 0, off: 1 }
        );
        let effort: Vec<Choice> = ["default", "low", "medium", "high", "xhigh", "max"]
            .iter()
            .map(|v| choice(v, v, None))
            .collect();
        assert_eq!(control_for(true, &effort), Control::Levels);
        let model: Vec<Choice> = (0..14)
            .map(|i| choice(&format!("m{i}"), "Model", Some("What it is for")))
            .collect();
        assert_eq!(control_for(false, &model), Control::Menu);
        // Two choices that aren't on and off are levels, and seven are a menu.
        let two = [choice("a", "Fast", None), choice("b", "Careful", None)];
        assert_eq!(control_for(false, &two), Control::Levels);
        let seven: Vec<Choice> = (0..7).map(|i| choice(&i.to_string(), "x", None)).collect();
        assert_eq!(control_for(true, &seven), Control::Menu);
        // The button names the model a default stands for.
        let default = choice("default", "Default (recommended)", Some("Opus 5.5"));
        assert_eq!(shown(&default), "Default (Opus 5.5)");
        assert_eq!(
            shown(&choice("opus", "Opus 5.5", Some("For complex work"))),
            "Opus 5.5"
        );
        assert_eq!(shown(&choice("default", "Default", None)), "Default");
        assert_eq!(level_name("Xhigh"), "Extra high");
        assert_eq!(level_name("Max"), "Max");
        assert!(risky("bypassPermissions", "Bypass permissions"));
        assert!(!risky("acceptEdits", "Accept edits") && !risky("plan", "Plan"));
    }
}
