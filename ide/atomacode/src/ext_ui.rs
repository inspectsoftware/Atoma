//! The Extensions view (ADR 0020 decision 5): what is installed, and how to add or remove
//! one.

use std::path::PathBuf;

use egui::{Frame, Margin, RichText, ScrollArea, Sense, Ui, vec2};

use crate::ext::Extension;
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// What the view asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    InstallVsix,
    /// Remove the extension in this folder.
    Uninstall(PathBuf),
}

/// What AtomaCode uses from `e`, in one line.
pub fn summary(e: &Extension) -> String {
    let mut ids: Vec<&str> = e.languages.iter().map(|l| l.id.as_str()).collect();
    ids.dedup();
    match (ids.is_empty(), e.grammars.is_empty()) {
        (true, true) => "Nothing AtomaCode uses yet.".to_owned(),
        (true, false) => format!("Grammars: {}", e.grammars.len()),
        (false, _) => format!("Languages: {}", ids.join(", ")),
    }
}

/// Draws the view. `busy` is an install in progress.
pub fn ui(ui: &mut Ui, extensions: &[Extension], busy: bool) -> Option<Action> {
    let mut action = None;
    let pad = Margin::symmetric(12, 8);
    Frame::NONE.inner_margin(pad).show(ui, |ui| {
        ui.horizontal(|ui| {
            paint::micro_label(
                ui,
                &format!("Installed · {}", extensions.len()),
                theme::TEXT_MUTED(),
            );
        });
        ui.add_space(6.0);
        let kind = if busy {
            PillKind::Disabled
        } else {
            PillKind::Outlined
        };
        let label = if busy {
            "Installing…"
        } else {
            "Install from VSIX…"
        };
        if paint::pill(ui, label, kind, PillSize::Inline).clicked() && !busy {
            action = Some(Action::InstallVsix);
        }
    });
    if extensions.is_empty() {
        Frame::NONE.inner_margin(pad).show(ui, |ui| {
            let hint = "An extension adds a language: its file types and its colours. \
                        AtomaCode reads VS Code extensions (.vsix files) and never runs their code.";
            ui.label(
                RichText::new(hint)
                    .size(theme::SMALL)
                    .color(theme::TEXT_SECONDARY()),
            );
        });
        return action;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for e in extensions {
            let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
            ui.painter().rect_filled(line, 0.0, theme::LINE_HAIRLINE());
            ui.push_id(&e.dir, |ui| {
                Frame::NONE.inner_margin(pad).show(ui, |ui| {
                    ui.label(
                        RichText::new(&e.title)
                            .font(theme::semibold(theme::BODY))
                            .color(theme::TEXT_PRIMARY()),
                    );
                    let small =
                        |text: String, colour| RichText::new(text).size(theme::SMALL).color(colour);
                    ui.label(small(
                        format!("{} · {}", e.id, e.version),
                        theme::TEXT_MUTED(),
                    ));
                    if !e.description.is_empty() {
                        ui.label(small(e.description.clone(), theme::TEXT_SECONDARY()));
                    }
                    ui.label(small(summary(e), theme::TEXT_SECONDARY()));
                    if e.has_code {
                        ui.label(small(
                            "Has code that AtomaCode doesn't run.".to_owned(),
                            theme::WARN(),
                        ));
                    }
                    ui.add_space(4.0);
                    if paint::pill(ui, "Uninstall", PillKind::Outlined, PillSize::Inline).clicked()
                    {
                        action = Some(Action::Uninstall(e.dir.clone()));
                    }
                });
            });
        }
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::tests::{Temp, write_toy};

    #[test]
    fn the_summary_says_what_is_used() {
        let t = Temp::new("view-ui");
        write_toy(&t.0);
        let (mut found, _) = crate::ext::scan(&t.0);
        assert_eq!(found[0].title, "toy", "no displayName: the name");
        assert_eq!(summary(&found[0]), "Languages: toy");
        found[0].languages.clear();
        assert_eq!(summary(&found[0]), "Grammars: 1");
        found[0].grammars.clear();
        assert_eq!(summary(&found[0]), "Nothing AtomaCode uses yet.");
    }

    /// The view draws in each of its states and asks for nothing unless clicked.
    #[test]
    fn the_view_draws_empty_listed_and_busy() {
        let t = Temp::new("view-draw");
        write_toy(&t.0);
        let (found, _) = crate::ext::scan(&t.0);
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        for (list, busy) in [
            (&found[..0], false),
            (&found[..], false),
            (&found[..], true),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(260.0, 500.0),
                )),
                ..Default::default()
            };
            let mut asked = None;
            let mut out = ctx.run_ui(input, |ui| asked = super::ui(ui, list, busy));
            out.textures_delta.clear();
            assert_eq!(asked, None);
        }
    }
}
