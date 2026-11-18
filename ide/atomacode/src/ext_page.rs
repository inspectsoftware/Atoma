//! An extension's own page (ADR 0020 decision 13, design spec §4.33), in the place of the
//! code while it is open: its icon and facts, its documentation with pictures, what it gives
//! AtomaCode and what only VS Code would run, and its changelog. For an installed extension
//! it is read from its folder; for a search result it comes from Open VSX.

use std::path::PathBuf;

use egui::{Frame, Margin, RichText, ScrollArea, Sense, Ui, vec2};

use crate::ext::{Extension, Gift, ProgramKind, ThemeChoice};
use crate::ext_ui::{Action, hairline, short_count, small};
use crate::markdown::{Markdown, Picture};
use crate::openvsx::{Details, Found, Registry};
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// What the page is of: an extension on this machine, or a search result.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Installed(Box<Extension>),
    Found(Found),
}

impl Source {
    /// `publisher.name`.
    pub fn id(&self) -> String {
        match self {
            Source::Installed(e) => e.id.clone(),
            Source::Found(f) => f.id(),
        }
    }
}

const TABS: [&str; 3] = ["Details", "What it gives", "Changelog"];
/// The widest the text of a page runs, so its lines stay readable.
const TEXT_WIDTH: f32 = 860.0;
const ICON: f32 = 64.0;

/// What is on the page once it is known.
struct Shown {
    readme: Option<Markdown>,
    changelog: Option<Markdown>,
    gives: Vec<Gift>,
    /// `1.2M downloads`, `rated 4.5 by 23`, the licence: one line, joined with dots.
    facts: Vec<String>,
    /// Places on the web, by name: they open in the browser.
    links: Vec<(&'static str, String)>,
    /// The picture key of its icon (`openvsx::Registry::picture`).
    icon: Option<String>,
    /// An installed extension's folder: its README's own pictures are in it.
    dir: Option<PathBuf>,
}

/// One extension's page.
pub struct Page {
    source: Source,
    tab: usize,
    /// `None` while Open VSX is asked; an error when it couldn't answer.
    shown: Option<Result<Shown, String>>,
}

impl Page {
    /// The page of an installed or built-in extension, read from its files now.
    pub fn installed(e: &Extension) -> Self {
        let about = crate::ext::about(e);
        let mut facts = Vec::new();
        if e.builtin {
            facts.push("Built into Atoma Code".to_owned());
        }
        if !about.licence.is_empty() {
            facts.push(about.licence);
        }
        Page {
            source: Source::Installed(Box::new(e.clone())),
            // With no README, what it gives is the page.
            tab: usize::from(about.readme.is_none()),
            shown: Some(Ok(Shown {
                readme: about.readme.as_deref().map(Markdown::rich),
                changelog: about.changelog.as_deref().map(Markdown::rich),
                gives: about.gives,
                facts,
                links: about.links,
                icon: about.icon,
                dir: (!e.builtin).then(|| e.dir.clone()),
            })),
        }
    }

    /// The page of a search result. It shows what the search said until the registry's
    /// answer comes ([`Page::details`]); the caller asks for it.
    pub fn found(found: Found) -> Self {
        Page {
            source: Source::Found(found),
            tab: 0,
            shown: None,
        }
    }

    /// `publisher.name` of the extension on the page.
    pub fn id(&self) -> String {
        self.source.id()
    }

    /// Takes the registry's answer for the extension `id`, if this page still waits for it.
    pub fn details(&mut self, id: &str, details: Result<Box<Details>, String>) {
        let Source::Found(found) = &mut self.source else {
            return;
        };
        if !found.id().eq_ignore_ascii_case(id) || self.shown.is_some() {
            return;
        }
        self.shown = Some(details.map(|d| {
            let d = *d;
            let mut facts = vec![format!("{} downloads", short_count(d.found.downloads))];
            if let Some((stars, by)) = d.rating {
                facts.push(format!("rated {stars:.1} by {by}"));
            }
            if !d.updated.is_empty() {
                facts.push(format!("updated {}", d.updated));
            }
            if !d.licence.is_empty() {
                facts.push(d.licence);
            }
            // The registry's own word on the newest version, its publisher and its marks.
            *found = d.found;
            Shown {
                readme: d.readme.as_deref().map(Markdown::rich),
                changelog: d.changelog.as_deref().map(Markdown::rich),
                gives: d.gives,
                facts,
                links: d.links,
                icon: d.icon,
                dir: None,
            }
        }));
    }

    /// Draws the page. `installing` are the ids being downloaded and installed.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        extensions: &[Extension],
        allowed: &[String],
        theme: Option<&ThemeChoice>,
        installing: &[String],
        registry: &mut Registry,
    ) -> Option<Action> {
        let mut action = None;
        let id = self.id();
        // The same extension as it is on this machine now, whichever way the page opened.
        let have = extensions.iter().find(|e| e.id.eq_ignore_ascii_case(&id));
        Frame::NONE
            .fill(theme::BG_PANEL())
            .inner_margin(Margin::symmetric(24, 16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.head_ui(ui, have, installing, registry, &mut action);
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (i, name) in TABS.iter().enumerate() {
                        let kind = if self.tab == i {
                            PillKind::Primary
                        } else {
                            PillKind::Outlined
                        };
                        if paint::pill(ui, name, kind, PillSize::Inline).clicked() {
                            self.tab = i;
                        }
                    }
                });
            });
        hairline(ui);
        let tab = self.tab;
        ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt(("extension-page", &id, tab))
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(24, 16))
                    .show(ui, |ui| {
                        ui.set_max_width(TEXT_WIDTH.min(ui.available_width()));
                        match &mut self.shown {
                            None => {
                                ui.label(small("Asking open-vsx.org…", theme::TEXT_MUTED()));
                            }
                            Some(Err(e)) => {
                                ui.label(small(e.as_str(), theme::ERROR()));
                            }
                            Some(Ok(shown)) => {
                                let dir = shown.dir.clone();
                                let dir = dir.as_deref();
                                match tab {
                                    0 => {
                                        let text = shown.readme.as_mut();
                                        document(ui, text, "README", dir, registry)
                                    }
                                    1 => {
                                        let gives = &shown.gives;
                                        gives_ui(ui, gives, have, allowed, theme, &mut action)
                                    }
                                    _ => {
                                        let text = shown.changelog.as_mut();
                                        document(ui, text, "changelog", dir, registry)
                                    }
                                }
                            }
                        }
                    });
            });
        // Not while a sheet (an egui Modal, drawn after the page) is over it: Esc is the sheet's.
        if ui.input(|i| i.key_pressed(egui::Key::Escape))
            && ui.memory(|m| m.focused().is_none() && m.is_above_modal_layer(ui.layer_id()))
        {
            action = Some(Action::ClosePage);
        }
        action
    }

    /// The icon, the name and facts, and what can be done with the extension.
    fn head_ui(
        &self,
        ui: &mut Ui,
        have: Option<&Extension>,
        installing: &[String],
        registry: &mut Registry,
        action: &mut Option<Action>,
    ) {
        let id = self.id();
        let shown = self.shown.as_ref().and_then(|s| s.as_ref().ok());
        // What the page says of it: the search result's word, or the installed one's.
        let (title, version, description) = match &self.source {
            Source::Installed(e) => (&e.title, &e.version, &e.description),
            Source::Found(f) => (&f.title, &f.version, &f.description),
        };
        ui.horizontal_top(|ui| {
            let icon = shown
                .and_then(|s| s.icon.as_deref())
                .or(match &self.source {
                    Source::Found(f) => f.icon.as_deref(),
                    Source::Installed(_) => None,
                });
            icon_ui(ui, icon, ICON, registry);
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(theme::semibold(20.0))
                            .color(theme::TEXT_PRIMARY()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        paint::named(&resp, egui::Role::Button, "Close this page", true);
                        let colour = if resp.hovered() {
                            theme::TEXT_PRIMARY()
                        } else {
                            theme::TEXT_MUTED()
                        };
                        paint::close_x(ui.painter(), rect.center(), colour);
                        if resp.on_hover_text("Close this page (Esc)").clicked() {
                            *action = Some(Action::ClosePage);
                        }
                    });
                });
                ui.label(small(format!("{id} · {version}"), theme::TEXT_MUTED()));
                if !description.is_empty() {
                    ui.label(RichText::new(description.as_str()).color(theme::TEXT_SECONDARY()));
                }
                if let Some(facts) = shown.map(|s| &s.facts).filter(|f| !f.is_empty()) {
                    ui.label(small(facts.join(" · "), theme::TEXT_MUTED()));
                }
                if let Source::Found(f) = &self.source {
                    if !f.verified {
                        let text = "Its publisher isn't verified by Open VSX.";
                        ui.label(small(text, theme::WARN()));
                    }
                    if f.deprecated {
                        ui.label(small("Deprecated by its publisher.", theme::WARN()));
                    }
                }
                if have.is_some_and(|e| e.has_code) {
                    let text = "Has code that Atoma Code doesn't run. See What it gives.";
                    ui.label(small(text, theme::WARN()));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    // Install, update or remove; a built-in one stays.
                    let newer = match (&self.source, have) {
                        (Source::Found(f), Some(e)) => e.version != f.version,
                        _ => false,
                    };
                    if let Source::Found(f) = &self.source {
                        let (label, kind) = match have {
                            _ if installing.contains(&id) => ("Installing…", PillKind::Disabled),
                            Some(_) if newer => ("Update", PillKind::Primary),
                            Some(_) => ("Installed", PillKind::Disabled),
                            None => ("Install", PillKind::Primary),
                        };
                        if paint::pill(ui, label, kind, PillSize::Inline).clicked()
                            && kind != PillKind::Disabled
                        {
                            *action = Some(Action::Install(f.clone()));
                        }
                    }
                    if let Some(e) = have.filter(|e| !e.builtin)
                        && paint::pill(ui, "Uninstall", PillKind::Outlined, PillSize::Inline)
                            .clicked()
                    {
                        *action = Some(Action::Uninstall(e.dir.clone()));
                    }
                    for (name, url) in shown.map(|s| s.links.as_slice()).unwrap_or_default() {
                        let pill = paint::pill(ui, name, PillKind::Ghost, PillSize::Inline);
                        if pill.on_hover_text(url.as_str()).clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                    }
                });
            });
        });
    }
}

/// An extension's icon in a square of `side`: the picture once it is there, else the
/// Extensions glyph on a raised square.
pub fn icon_ui(ui: &mut Ui, key: Option<&str>, side: f32, registry: &mut Registry) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    match key.map(|k| registry.picture(k)) {
        Some(Picture::Ready(texture, size)) => {
            // Whole, in the square's middle, with its own proportions.
            let scale = (side / size.x).min(side / size.y);
            let fit = egui::Rect::from_center_size(rect.center(), size * scale);
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(texture, fit, uv, egui::Color32::WHITE);
        }
        _ => {
            ui.painter().rect_filled(rect, 0.0, theme::BG_RAISED());
            let glyph = paint::ViewGlyph::Extensions;
            paint::view_glyph(ui.painter(), rect.center(), glyph, theme::TEXT_GUTTER());
        }
    }
}

/// The README or the changelog, with its pictures; or a line that there is none. `dir` is
/// an installed extension's folder, where its own pictures are.
fn document(
    ui: &mut Ui,
    text: Option<&mut Markdown>,
    name: &str,
    dir: Option<&std::path::Path>,
    registry: &mut Registry,
) {
    let Some(text) = text else {
        ui.label(small(format!("It has no {name}."), theme::TEXT_MUTED()));
        return;
    };
    text.ui_with(ui, &mut |url| {
        if url.starts_with("https://") {
            return registry.picture(url);
        }
        // A picture of its own, by a path inside its folder. Nothing outside it is read.
        let own = dir
            .filter(|_| !url.contains(':'))
            .and_then(|d| crate::ext::inside(d, url.trim_start_matches("./")));
        match own {
            Some(path) => registry.picture(&format!("file:{}", path.display())),
            None => Picture::Failed,
        }
    });
}

/// What the extension gives: first what AtomaCode uses, then what only VS Code would run.
/// An installed one's colour themes and programs have their pills here too.
fn gives_ui(
    ui: &mut Ui,
    gives: &[Gift],
    have: Option<&Extension>,
    allowed: &[String],
    theme: Option<&ThemeChoice>,
    action: &mut Option<Action>,
) {
    let used: Vec<&Gift> = gives.iter().filter(|g| g.used).collect();
    paint::micro_label(ui, "Atoma Code uses", theme::TEXT_MUTED());
    ui.add_space(4.0);
    if used.is_empty() {
        ui.label(small(
            "Nothing Atoma Code uses yet.",
            theme::TEXT_SECONDARY(),
        ));
    }
    for g in used {
        ui.add_space(6.0);
        ui.label(
            RichText::new(g.title)
                .font(theme::semibold(theme::BODY))
                .color(theme::TEXT_PRIMARY()),
        );
        for line in &g.lines {
            ui.label(RichText::new(line).color(theme::TEXT_SECONDARY()));
        }
    }
    if let Some(e) = have.filter(|e| !e.builtin) {
        for t in &e.themes {
            let chosen = theme.is_some_and(|c| c.extension == e.id && c.label == t.label);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (pill, kind) = if chosen {
                    ("In use", PillKind::Disabled)
                } else {
                    ("Use", PillKind::Outlined)
                };
                let clicked = ui
                    .push_id(&t.label, |ui| {
                        paint::pill(ui, pill, kind, PillSize::Inline).clicked()
                    })
                    .inner;
                if clicked && !chosen {
                    *action = Some(Action::UseTheme(Some(ThemeChoice {
                        extension: e.id.clone(),
                        label: t.label.clone(),
                    })));
                }
                ui.label(small(
                    format!("Colour theme: {}", t.label),
                    theme::TEXT_SECONDARY(),
                ));
            });
        }
        // Its programs run only once the user allows them (ADR 0020 decision 3).
        let keys = crate::ext::allow_keys(e);
        if !keys.is_empty() {
            let may = keys.iter().all(|k| allowed.contains(k));
            let (lead, colour, pill) = if may {
                ("May start", theme::TEXT_SECONDARY(), "Stop allowing")
            } else {
                ("Wants to start", theme::WARN(), "Allow")
            };
            ui.add_space(6.0);
            let servers = e.programs.iter().filter(|p| p.kind == ProgramKind::Server);
            let others = e.programs.iter().filter(|p| p.kind != ProgramKind::Server);
            let lines = servers.chain(others).map(|p| p.line());
            for line in lines.chain(e.tasks.iter().map(|t| t.line())) {
                ui.label(small(format!("{lead}: {line}"), colour));
            }
            ui.add_space(4.0);
            if paint::pill(ui, pill, PillKind::Outlined, PillSize::Inline).clicked() {
                *action = Some(Action::Allow(e.id.clone(), !may));
            }
        }
    }
    let rest: Vec<&Gift> = gives.iter().filter(|g| !g.used).collect();
    if !rest.is_empty() {
        ui.add_space(16.0);
        paint::micro_label(ui, "For VS Code only", theme::TEXT_MUTED());
        ui.add_space(4.0);
        ui.label(small(
            "Atoma Code reads an extension's data and runs none of its code, so these do nothing \
             here.",
            theme::TEXT_SECONDARY(),
        ));
        for g in rest {
            for line in &g.lines {
                ui.label(small(line.as_str(), theme::TEXT_MUTED()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::tests::{Temp, write_toy};
    use crate::openvsx::tests::{DETAILS, SEARCH};

    fn draw(
        page: &mut Page,
        extensions: &[Extension],
        installing: &[String],
        events: Vec<egui::Event>,
    ) -> Option<Action> {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut registry = Registry::offline(&ctx);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(900.0, 700.0),
            )),
            events,
            ..Default::default()
        };
        let mut asked = None;
        let mut out = ctx.run_ui(input, |ui| {
            asked = page.ui(ui, extensions, &[], None, installing, &mut registry)
        });
        out.textures_delta.clear();
        asked
    }

    /// The page draws for an installed extension, a built-in one and a search result in each
    /// of its states, on each tab, and asks for nothing by itself. Esc closes it.
    #[test]
    fn the_page_draws_each_source_and_tab() {
        let t = Temp::new("page-draw");
        let dir = write_toy(&t.0);
        std::fs::write(
            dir.join("README.md"),
            "# Toy\n\nColours for *toy* files.\n\n![shot](images/shot.png)\n",
        )
        .unwrap();
        let (installed, _) = crate::ext::scan(&t.0);
        let builtin = crate::ext::builtin();
        let (found, _) = crate::openvsx::parse_search(SEARCH).unwrap();

        let mut pages = vec![
            Page::installed(&installed[0]),
            Page::installed(&builtin[0]),
            Page::found(found[0].clone()),
        ];
        assert_eq!(pages[0].id(), installed[0].id);
        for page in &mut pages {
            for tab in 0..TABS.len() {
                page.tab = tab;
                assert_eq!(draw(page, &installed, &[], vec![]), None, "tab {tab}");
            }
        }
        // The installed one's README was read from its folder.
        let Some(Ok(shown)) = &pages[0].shown else {
            panic!("an installed extension's page is known at once");
        };
        assert!(
            shown
                .readme
                .as_ref()
                .is_some_and(|r| r.text().contains("Colours for"))
        );
        assert!(shown.changelog.is_none() && shown.dir.is_some());

        // A search result waits for the registry; another extension's answer is not taken.
        let remote = &mut pages[2];
        assert!(remote.shown.is_none());
        let details = crate::openvsx::parse_details(DETAILS).unwrap();
        remote.details("someone.else", Ok(Box::new(details.clone())));
        assert!(remote.shown.is_none());
        remote.details(&found[0].id(), Ok(Box::new(details)));
        let Some(Ok(shown)) = &remote.shown else {
            panic!("the answer is on the page");
        };
        assert!(shown.facts.iter().any(|f| f.ends_with("downloads")));
        assert!(shown.facts.iter().any(|f| f.starts_with("rated 4.5 by")));
        for tab in 0..TABS.len() {
            remote.tab = tab;
            let id = found[0].id();
            assert_eq!(draw(remote, &installed, &[id], vec![]), None, "tab {tab}");
        }
        // An answer that is an error shows as one.
        let mut failed = Page::found(found[1].clone());
        failed.details(&found[1].id(), Err("Open VSX couldn't be reached".into()));
        assert_eq!(draw(&mut failed, &[], &[], vec![]), None);

        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert_eq!(
            draw(&mut failed, &[], &[], vec![esc]),
            Some(Action::ClosePage)
        );
    }
}
