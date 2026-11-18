//! The Extensions view (ADR 0020 decision 5, design spec §4.33): what is installed, a
//! search of Open VSX, and how to add or remove an extension.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Frame, Id, Margin, RichText, ScrollArea, Sense, TextEdit, Ui, vec2};

use crate::ext::{Extension, ProgramKind, ThemeChoice};
use crate::ext_page::{Source, icon_ui};
use crate::openvsx::{Found, Registry, Reply, Results};
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// How long typing must rest before a search goes out.
const REST: Duration = Duration::from_millis(500);
/// The shortest query that is searched.
const MIN_QUERY: usize = 2;

/// What the view asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    InstallVsix,
    /// Remove the extension in this folder.
    Uninstall(PathBuf),
    /// Ask Open VSX for this query.
    Search(String),
    /// Download and install this search result.
    Install(Found),
    /// Let the extension with this id start the programs it names, or take that back.
    Allow(String, bool),
    /// Use this colour theme in the code view; `None` for AtomaCode's own colours.
    UseTheme(Option<ThemeChoice>),
    /// Show this extension's own page (ADR 0020 decision 13), and close the page shown.
    Show(Source),
    ClosePage,
}

/// The side of an extension's icon in a row of the view.
const ROW_ICON: f32 = 32.0;

/// An extension's name in a row: a click shows its page.
fn title_link(ui: &mut Ui, title: &str) -> bool {
    let text = RichText::new(title)
        .font(theme::semibold(theme::BODY))
        .color(theme::TEXT_PRIMARY());
    let resp = ui.add(egui::Label::new(text).sense(Sense::click()));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Show its page")
        .clicked()
}

/// The view's own state: the search box, and what the registry answered.
#[derive(Default)]
pub struct View {
    query: String,
    /// When the query last changed, until its search went out.
    typed: Option<Instant>,
    /// The query sent last. Answers to older ones are dropped.
    asked: Option<String>,
    /// The answer on screen: its query, then the results and the registry's total.
    answer: Option<(String, Results)>,
    /// Ids being downloaded and installed.
    installing: Vec<String>,
}

/// What AtomaCode uses from `e`, in one line.
pub fn summary(e: &Extension) -> String {
    let mut ids: Vec<&str> = e.languages.iter().map(|l| l.id.as_str()).collect();
    ids.dedup();
    let servers: Vec<&str> = e
        .programs
        .iter()
        .filter(|p| p.kind == ProgramKind::Server)
        .map(|p| p.name.as_str())
        .collect();
    match (ids.is_empty(), e.grammars.is_empty(), servers.is_empty()) {
        (true, true, true) if e.programs.is_empty() && !e.themes.is_empty() => {
            format!("Colour themes: {}", e.themes.len())
        }
        (true, true, true) if e.programs.is_empty() => "Nothing Atoma Code uses yet.".to_owned(),
        (true, true, true) => format!("Formatters: {}", e.programs.len()),
        (true, true, false) => format!("Language servers: {}", servers.join(", ")),
        (true, false, _) => format!("Grammars: {}", e.grammars.len()),
        (false, _, _) => format!("Languages: {}", ids.join(", ")),
    }
}

/// `1234567` as `1.2M`, for download counts.
pub(crate) fn short_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}K", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

pub(crate) fn small(text: impl Into<String>, colour: egui::Color32) -> RichText {
    RichText::new(text).size(theme::SMALL).color(colour)
}

pub(crate) fn hairline(ui: &mut Ui) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(line, 0.0, theme::LINE_HAIRLINE());
}

impl View {
    /// Takes the registry's answers. Returns the status-bar text for a finished install:
    /// the message, and whether it is an error.
    pub fn reply(&mut self, reply: Reply) -> Option<(String, bool)> {
        match reply {
            Reply::Found(query, found) => {
                if self.asked.as_deref() == Some(query.as_str()) {
                    self.asked = None;
                    self.answer = Some((query, found));
                }
                None
            }
            Reply::Installed(id, done) => {
                self.installing.retain(|i| i != &id);
                Some(match done {
                    Ok(d) => (format!("Installed {} {}.", d.id, d.version), false),
                    Err(e) => (format!("Couldn't install {id}: {e}"), true),
                })
            }
            // A page's answer goes to the page.
            Reply::Page(..) => None,
        }
    }

    /// The ids being downloaded and installed.
    pub fn installing(&self) -> &[String] {
        &self.installing
    }

    /// An install of `id` was asked for: its buttons wait for the outcome.
    pub fn start_install(&mut self, id: String) {
        if !self.installing.contains(&id) {
            self.installing.push(id);
        }
    }

    /// The query to search for now, once typing has rested. `None` while it is too short,
    /// already asked or already answered.
    fn due(&mut self, now: Instant) -> Option<String> {
        let query = self.query.trim();
        let rested = self.typed.is_some_and(|t| now.duration_since(t) >= REST);
        if !rested || query.chars().count() < MIN_QUERY {
            return None;
        }
        self.typed = None;
        let known = self.asked.as_deref() == Some(query)
            || self.answer.as_ref().is_some_and(|(q, _)| q == query);
        (!known).then(|| {
            self.asked = Some(query.to_owned());
            query.to_owned()
        })
    }

    /// Draws the view. `allowed` are the programs the user let extensions start
    /// (`ext::allow_key`); `busy` is a `.vsix` file being installed; `registry` gives the
    /// icons.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        extensions: &[Extension],
        allowed: &[String],
        theme: Option<&ThemeChoice>,
        busy: bool,
        registry: &mut Registry,
    ) -> Option<Action> {
        let mut action = None;
        let pad = Margin::symmetric(12, 8);
        Frame::NONE.inner_margin(pad).show(ui, |ui| {
            let hint = "Search Open VSX";
            let edit = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(Id::unique("extensions-query"))
                    .hint_text(hint)
                    .font(theme::ui_font(theme::BODY))
                    .desired_width(f32::INFINITY),
            );
            paint::name_input(&edit, hint);
            if edit.changed() {
                self.typed = Some(Instant::now());
                if self.query.trim().chars().count() < MIN_QUERY {
                    (self.asked, self.answer) = (None, None);
                }
            }
        });
        if let Some(t) = self.typed {
            // Wake up when the rest is over, without repainting until then.
            ui.ctx()
                .request_repaint_after(REST.saturating_sub(t.elapsed()));
        }
        if let Some(query) = self.due(Instant::now()) {
            action = Some(Action::Search(query));
        }
        if self.query.trim().chars().count() >= MIN_QUERY {
            self.results_ui(ui, extensions, registry, &mut action);
        } else {
            Self::installed_ui(ui, extensions, allowed, theme, busy, registry, &mut action);
        }
        action
    }

    fn results_ui(
        &mut self,
        ui: &mut Ui,
        extensions: &[Extension],
        registry: &mut Registry,
        action: &mut Option<Action>,
    ) {
        let pad = Margin::symmetric(12, 8);
        let waiting = self.asked.is_some() || self.typed.is_some();
        let (found, total) = match &self.answer {
            Some((_, Ok((found, total)))) => (found.as_slice(), *total),
            Some((_, Err(e))) if !waiting => {
                Frame::NONE.inner_margin(pad).show(ui, |ui| {
                    ui.label(small(e.as_str(), theme::ERROR()));
                });
                return;
            }
            _ => (&[][..], 0),
        };
        Frame::NONE.inner_margin(pad).show(ui, |ui| {
            let head = match (waiting, found.len() as u64) {
                (true, _) => "Searching open-vsx.org…".to_owned(),
                (false, 0) => "No extensions found on open-vsx.org".to_owned(),
                (false, n) if n < total => format!("open-vsx.org · first {n} of {total}"),
                (false, n) => format!("open-vsx.org · {n}"),
            };
            paint::micro_label(ui, &head, theme::TEXT_MUTED());
        });
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for f in found {
                hairline(ui);
                let id = f.id();
                ui.push_id(&id, |ui| {
                    Frame::NONE.inner_margin(pad).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            icon_ui(ui, f.icon.as_deref(), ROW_ICON, registry);
                            ui.vertical(|ui| {
                                if title_link(ui, &f.title) {
                                    *action = Some(Action::Show(Source::Found(f.clone())));
                                }
                                let line = format!(
                                    "{id} · {} · {} downloads",
                                    f.version,
                                    short_count(f.downloads)
                                );
                                ui.label(small(line, theme::TEXT_MUTED()));
                            });
                        });
                        if !f.description.is_empty() {
                            ui.label(small(f.description.as_str(), theme::TEXT_SECONDARY()));
                        }
                        if !f.verified {
                            ui.label(small(
                                "Its publisher isn't verified by Open VSX.",
                                theme::WARN(),
                            ));
                        }
                        if f.deprecated {
                            ui.label(small("Deprecated by its publisher.", theme::WARN()));
                        }
                        ui.add_space(4.0);
                        let have = extensions.iter().find(|e| e.id.eq_ignore_ascii_case(&id));
                        let (label, kind) = match have {
                            _ if self.installing.contains(&id) => {
                                ("Installing…", PillKind::Disabled)
                            }
                            Some(e) if e.version == f.version => ("Installed", PillKind::Disabled),
                            Some(_) => ("Update", PillKind::Outlined),
                            None => ("Install", PillKind::Outlined),
                        };
                        if paint::pill(ui, label, kind, PillSize::Inline).clicked()
                            && kind != PillKind::Disabled
                        {
                            *action = Some(Action::Install(f.clone()));
                        }
                    });
                });
            }
        });
    }

    fn installed_ui(
        ui: &mut Ui,
        extensions: &[Extension],
        allowed: &[String],
        theme: Option<&ThemeChoice>,
        busy: bool,
        registry: &mut Registry,
        action: &mut Option<Action>,
    ) {
        let pad = Margin::symmetric(12, 8);
        Frame::NONE.inner_margin(pad).show(ui, |ui| {
            paint::micro_label(
                ui,
                &format!(
                    "Installed · {}",
                    extensions.iter().filter(|e| !e.builtin).count()
                ),
                theme::TEXT_MUTED(),
            );
            ui.add_space(6.0);
            let (label, kind) = if busy {
                ("Installing…", PillKind::Disabled)
            } else {
                ("Install from VSIX…", PillKind::Outlined)
            };
            if paint::pill(ui, label, kind, PillSize::Inline).clicked() && !busy {
                *action = Some(Action::InstallVsix);
            }
            if let Some(t) = theme {
                ui.add_space(8.0);
                ui.label(small(
                    format!("Colour theme: {}", t.label),
                    theme::TEXT_SECONDARY(),
                ));
                let back = "Use Atoma Code's colours";
                if paint::pill(ui, back, PillKind::Outlined, PillSize::Inline).clicked() {
                    *action = Some(Action::UseTheme(None));
                }
            }
        });
        if extensions.iter().all(|e| e.builtin) {
            Frame::NONE.inner_margin(pad).show(ui, |ui| {
                let hint = "An extension adds a language: its file types and its colours. \
                            Atoma Code reads VS Code extensions and never runs their code. \
                            Search above, or install a .vsix file.";
                ui.label(small(hint, theme::TEXT_SECONDARY()));
            });
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for e in extensions {
                hairline(ui);
                ui.push_id(&e.dir, |ui| {
                    Frame::NONE.inner_margin(pad).show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            let icon = e.icon.as_ref().map(|p| format!("file:{}", p.display()));
                            icon_ui(ui, icon.as_deref(), ROW_ICON, registry);
                            ui.vertical(|ui| {
                                if title_link(ui, &e.title) {
                                    let this = Source::Installed(Box::new(e.clone()));
                                    *action = Some(Action::Show(this));
                                }
                                ui.label(small(
                                    format!("{} · {}", e.id, e.version),
                                    theme::TEXT_MUTED(),
                                ));
                            });
                        });
                        if !e.description.is_empty() {
                            ui.label(small(e.description.as_str(), theme::TEXT_SECONDARY()));
                        }
                        ui.label(small(summary(e), theme::TEXT_SECONDARY()));
                        if e.has_code {
                            ui.label(small(
                                "Has code that Atoma Code doesn't run.",
                                theme::WARN(),
                            ));
                        }
                        if e.builtin {
                            ui.label(small("Built into Atoma Code.", theme::TEXT_MUTED()));
                            return;
                        }
                        // Its colour themes, each with the pill that puts it to use.
                        for t in &e.themes {
                            let chosen =
                                theme.is_some_and(|c| c.extension == e.id && c.label == t.label);
                            ui.add_space(4.0);
                            ui.label(small(
                                format!("Colour theme: {}", t.label),
                                theme::TEXT_SECONDARY(),
                            ));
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
                        }
                        // The programs it names run only once the user allows them (ADR
                        // 0020 decision 3): the whole command line is shown first.
                        let keys = crate::ext::allow_keys(e);
                        if !keys.is_empty() {
                            let may = keys.iter().all(|k| allowed.contains(k));
                            let (lead, colour, pill) = if may {
                                ("May start", theme::TEXT_SECONDARY(), "Stop allowing")
                            } else {
                                ("Wants to start", theme::WARN(), "Allow")
                            };
                            let lines = e.programs.iter().map(|p| p.line());
                            for line in lines.chain(e.tasks.iter().map(|t| t.line())) {
                                ui.label(small(format!("{lead}: {line}"), colour));
                            }
                            ui.add_space(4.0);
                            if paint::pill(ui, pill, PillKind::Outlined, PillSize::Inline).clicked()
                            {
                                *action = Some(Action::Allow(e.id.clone(), !may));
                            }
                        }
                        ui.add_space(4.0);
                        if paint::pill(ui, "Uninstall", PillKind::Outlined, PillSize::Inline)
                            .clicked()
                        {
                            *action = Some(Action::Uninstall(e.dir.clone()));
                        }
                    });
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::tests::{Temp, write_toy};
    use crate::openvsx::tests::SEARCH;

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
        assert_eq!(summary(&found[0]), "Nothing Atoma Code uses yet.");
        assert_eq!(
            [0, 999, 1_000, 324_755, 7_730_687].map(short_count),
            ["0", "999", "1.0K", "324.8K", "7.7M"]
        );
    }

    #[test]
    fn a_search_goes_out_once_typing_rests_and_old_answers_are_dropped() {
        let mut v = View::default();
        let t0 = Instant::now();
        let typed = |v: &mut View, text: &str, at: Instant| {
            v.query = text.to_owned();
            v.typed = Some(at);
        };
        typed(&mut v, "r", t0);
        assert_eq!(v.due(t0 + REST), None, "one letter is not searched");
        typed(&mut v, "ru", t0);
        assert_eq!(v.due(t0 + REST / 2), None, "still typing");
        typed(&mut v, " rust ", t0 + REST / 2);
        assert_eq!(
            v.due(t0 + REST),
            None,
            "the rest starts again with each key"
        );
        assert_eq!(v.due(t0 + REST * 2).as_deref(), Some("rust"));
        assert_eq!(v.due(t0 + REST * 3), None, "asked once");

        // An answer to a query that is no longer the one asked is dropped.
        let found = crate::openvsx::parse_search(SEARCH).unwrap();
        assert_eq!(v.reply(Reply::Found("ru".into(), Ok(found.clone()))), None);
        assert!(v.answer.is_none());
        v.reply(Reply::Found("rust".into(), Ok(found.clone())));
        assert_eq!(v.answer.as_ref().map(|(q, _)| q.as_str()), Some("rust"));
        // The same query again is already answered.
        typed(&mut v, "rust", t0);
        assert_eq!(v.due(t0 + REST), None);

        // A finished install gives the status text and frees the row's button.
        v.installing.push("vscode.rust".into());
        let done = crate::vsix::Installed {
            id: "vscode.rust".into(),
            version: "1.95.3".into(),
            dir: PathBuf::from("x"),
        };
        assert_eq!(
            v.reply(Reply::Installed("vscode.rust".into(), Ok(done))),
            Some(("Installed vscode.rust 1.95.3.".into(), false))
        );
        assert!(v.installing.is_empty());
        assert_eq!(
            v.reply(Reply::Installed("a.b".into(), Err("no network".into()))),
            Some(("Couldn't install a.b: no network".into(), true))
        );
    }

    /// The view draws in each of its states and asks for nothing unless something is done.
    #[test]
    fn the_view_draws_each_state() {
        let t = Temp::new("view-draw");
        write_toy(&t.0);
        let (found, _) = crate::ext::scan(&t.0);
        let results = crate::openvsx::parse_search(SEARCH).unwrap();
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut registry = Registry::offline(&ctx);
        crate::ext::tests::write_tools(&t.0);
        let (with_tools, _) = crate::ext::scan(&t.0);
        let tools = with_tools.iter().find(|e| e.id == "acme.tools").unwrap();
        assert_eq!(summary(tools), "Language servers: toy-ls");
        let keys: Vec<String> = tools
            .programs
            .iter()
            .map(|p| crate::ext::allow_key(tools, p))
            .collect();
        for allowed in [&[][..], &keys[..]] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(260.0, 900.0),
                )),
                ..Default::default()
            };
            let mut asked = None;
            let mut out = ctx.run_ui(input, |ui| {
                asked = View::default().ui(ui, &with_tools, allowed, None, false, &mut registry)
            });
            out.textures_delta.clear();
            assert_eq!(asked, None, "programs listed, {} allowed", allowed.len());
        }
        let allowed: &[String] = &[];
        let mut draw = |v: &mut View, list: &[Extension], busy: bool| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(260.0, 500.0),
                )),
                ..Default::default()
            };
            let mut asked = None;
            let mut out = ctx.run_ui(input, |ui| {
                asked = v.ui(ui, list, allowed, None, busy, &mut registry)
            });
            out.textures_delta.clear();
            asked
        };
        let mut v = View::default();
        assert_eq!(draw(&mut v, &[], false), None, "nothing installed");
        let builtin = crate::ext::builtin();
        assert_eq!(
            draw(&mut v, &builtin, false),
            None,
            "only the built-in ones"
        );
        assert_eq!(draw(&mut v, &found, false), None, "the installed list");
        assert_eq!(draw(&mut v, &found, true), None, "a file being installed");
        v.query = "rust".into();
        v.asked = Some("rust".into());
        assert_eq!(draw(&mut v, &found, false), None, "searching");
        v.reply(Reply::Found("rust".into(), Ok(results)));
        v.installing.push("vscode.rust".into());
        assert_eq!(
            draw(&mut v, &found, false),
            None,
            "results, one being installed"
        );
        v.answer = Some((
            "rust".into(),
            Err("Open VSX couldn't be reached: timeout".into()),
        ));
        assert_eq!(draw(&mut v, &found, false), None, "an error");
        v.answer = Some(("rust".into(), Ok((vec![], 0))));
        assert_eq!(draw(&mut v, &found, false), None, "no results");
    }
}
