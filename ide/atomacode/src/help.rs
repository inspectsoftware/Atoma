//! The help pages (design spec §4.32): Getting started and the user guide. Both are built
//! into the program with `include_str!`, so they need no file beside it, and are shown in
//! the place of the code as read-only Markdown, with their headings listed on the left.

use std::path::Path;

use egui::{Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};

use crate::ext_ui::hairline;
use crate::markdown::{Markdown, Picture};
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

const GETTING_STARTED: &str = include_str!("../../../docs/GETTING_STARTED.md");
const USER_GUIDE: &str = include_str!("../../../docs/USER_GUIDE.md");

/// The widest the text runs, as on an extension's page.
const TEXT_WIDTH: f32 = 860.0;

/// One of the help pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Doc {
    GettingStarted,
    UserGuide,
}

impl Doc {
    const ALL: [Doc; 2] = [Doc::GettingStarted, Doc::UserGuide];

    pub fn title(self) -> &'static str {
        match self {
            Doc::GettingStarted => "Getting started",
            Doc::UserGuide => "User guide",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Doc::GettingStarted => GETTING_STARTED,
            Doc::UserGuide => USER_GUIDE,
        }
    }

    /// Its file in `docs/`, by which the pages link to each other.
    fn file(self) -> &'static str {
        match self {
            Doc::GettingStarted => "GETTING_STARTED.md",
            Doc::UserGuide => "USER_GUIDE.md",
        }
    }
}

/// Where a link that isn't to the web goes from page `from`: a page, and the anchor of one
/// of its headings. `None` when it is to neither page.
fn resolve(from: Doc, url: &str) -> Option<(Doc, Option<&str>)> {
    let (path, anchor) = url.split_once('#').unwrap_or((url, ""));
    let name = path.trim_start_matches("./").trim_start_matches("docs/");
    let doc = if name.is_empty() {
        from
    } else {
        *Doc::ALL
            .iter()
            .find(|d| d.file().eq_ignore_ascii_case(name))?
    };
    Some((doc, (!anchor.is_empty()).then_some(anchor)))
}

/// The help page on screen.
pub struct Page {
    doc: Doc,
    text: Markdown,
    /// The headings under the title, for the list on the left: block, level and text.
    toc: Vec<(usize, u8, String)>,
    /// The page's scroll offset and the furthest it goes, as last drawn, for its keys.
    scroll: (f32, f32),
}

impl Page {
    pub fn new(doc: Doc) -> Self {
        let text = Markdown::with_local_links(doc.text());
        let toc = text
            .headings()
            .filter(|(_, level, _)| (2..=3).contains(level))
            .map(|(i, level, t)| (i, level, t.to_owned()))
            .collect();
        Page {
            doc,
            text,
            toc,
            scroll: (0.0, 0.0),
        }
    }

    pub fn doc(&self) -> Doc {
        self.doc
    }

    /// Follows a link that isn't to the web: a heading of this page (`#settings`), or the
    /// other page, at its top or at a heading (`USER_GUIDE.md#settings`). False when it goes
    /// to neither page or to no heading there.
    pub fn follow(&mut self, url: &str) -> bool {
        let Some((doc, anchor)) = resolve(self.doc, url) else {
            return false;
        };
        if doc != self.doc {
            *self = Page::new(doc);
            self.text.jump_to(0);
        }
        match anchor {
            None => true,
            Some(a) => match self.text.anchor(a) {
                Some(block) => {
                    self.text.jump_to(block);
                    true
                }
                None => false,
            },
        }
    }

    /// Draws the page. True when it asks to be closed: the × or Esc.
    pub fn ui(&mut self, ui: &mut Ui) -> bool {
        let mut close = false;
        let mut switch = None;
        // The page's keys work when nothing has the keyboard, or one of its own buttons
        // has it (a heading clicked in the list): not while a field or a panel beside it
        // (the terminal, the agent window) is being typed in, and not while a sheet (an
        // egui Modal: the trust question, Settings, …) is over the page. The sheets are
        // drawn after the page, so without this the page would take their Esc first.
        let whole = ui.available_rect_before_wrap();
        let free = ui.memory(|m| m.is_above_modal_layer(ui.layer_id()));
        let keys = free
            && ui.memory(|m| m.focused()).is_none_or(|id| {
                let ctx = ui.ctx();
                !ctx.text_edit_focused()
                    && ctx
                        .read_response(id)
                        .is_some_and(|r| whole.contains_rect(r.rect))
            });
        Frame::NONE
            .fill(theme::BG_PANEL())
            .inner_margin(Margin::symmetric(24, 16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Help")
                            .font(theme::semibold(20.0))
                            .color(theme::TEXT_PRIMARY()),
                    );
                    ui.add_space(12.0);
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for doc in Doc::ALL {
                        let kind = if doc == self.doc {
                            PillKind::Primary
                        } else {
                            PillKind::Outlined
                        };
                        if paint::pill(ui, doc.title(), kind, PillSize::Inline).clicked() {
                            switch = Some(doc);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                        paint::named(&resp, egui::Role::Button, "Close this page", true);
                        let colour = if resp.hovered() {
                            theme::TEXT_PRIMARY()
                        } else {
                            theme::TEXT_MUTED()
                        };
                        paint::close_x(ui.painter(), rect.center(), colour);
                        close |= resp.on_hover_text("Close this page (Esc)").clicked();
                    });
                });
            });
        hairline(ui);
        if let Some(doc) = switch.filter(|d| *d != self.doc) {
            self.follow(doc.file());
        }

        let body = ui.available_rect_before_wrap();
        let toc_w = (body.width() * 0.28).clamp(150.0, 240.0);
        let left = Rect::from_min_max(body.min, pos2(body.left() + toc_w, body.bottom()));
        let right = Rect::from_min_max(pos2(left.right() + 1.0, body.top()), body.max);
        let mut jump = None;
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            ScrollArea::vertical()
                .auto_shrink(false)
                .id_salt(("help-toc", self.doc))
                .show(ui, |ui| {
                    Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        paint::micro_label(ui, "On this page", theme::TEXT_MUTED());
                        ui.add_space(6.0);
                        for (block, level, text) in &self.toc {
                            let (size, colour, indent) = if *level == 2 {
                                (theme::BODY, theme::TEXT_SECONDARY(), 0.0)
                            } else {
                                (theme::SMALL, theme::TEXT_MUTED(), 12.0)
                            };
                            ui.horizontal(|ui| {
                                ui.add_space(indent);
                                let label = RichText::new(text).size(size).color(colour);
                                let b = egui::Button::new(label).frame(false).truncate();
                                if ui.add(b).clicked() {
                                    jump = Some(*block);
                                }
                            });
                        }
                    });
                });
        });
        ui.painter().vline(
            left.right() + 0.5,
            body.y_range(),
            Stroke::new(1.0, theme::LINE_HAIRLINE()),
        );
        if let Some(block) = jump {
            self.text.jump_to(block);
        }
        // The page's keys (`keys` above): a screen at a time, or to either end. The offset
        // is set outright, inside the page, so it never overshoots and bounces back.
        let (offset, end) = self.scroll;
        let step = (right.height() - 40.0).max(40.0);
        let to = ui.input(|i| {
            use egui::Key;
            [
                (Key::PageDown, offset + step),
                (Key::PageUp, offset - step),
                (Key::End, end),
                (Key::Home, 0.0),
            ]
            .into_iter()
            .find(|(k, _)| keys && i.key_pressed(*k))
            .map(|(_, y)| y.clamp(0.0, end))
        });
        let out = ui.scope_builder(UiBuilder::new().max_rect(right), |ui| {
            let mut area = ScrollArea::vertical()
                .auto_shrink(false)
                .id_salt(("help-page", self.doc));
            if let Some(y) = to {
                area = area.vertical_scroll_offset(y);
            }
            area.show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(24, 16))
                    .show(ui, |ui| {
                        ui.set_max_width(TEXT_WIDTH.min(ui.available_width()));
                        self.text.ui_with(ui, &mut |_| Picture::Failed);
                    });
            })
        });
        let out = out.inner;
        let end = (out.content_size.y - out.inner_rect.height()).max(0.0);
        self.scroll = (out.state.clamped_offset().y.clamp(0.0, end), end);
        ui.advance_cursor_after_rect(body);
        if let Some(url) = self.text.take_followed() {
            // shortcut: a link to neither page does nothing; both pages' links are tested.
            self.follow(&url);
        }
        if free
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
            && ui.memory(|m| m.focused().is_none())
        {
            close = true;
        }
        close
    }
}

/// The name of the mark that Getting started was opened on the first start.
const SHOWN: &str = "getting-started-shown";

/// Whether this is the first start ever, so Getting started opens: no settings file in
/// `config`, no folder from last time and no mark in `state`. The mark is written now, so
/// it opens once; with no state folder to keep it in, it doesn't open.
pub fn first_start(config: Option<&Path>, state: Option<&Path>) -> bool {
    let Some(state) = state else {
        return false;
    };
    let mark = state.join(SHOWN);
    let settings = config.is_some_and(|c| c.join(crate::settings::SETTINGS_FILE).exists());
    if mark.exists() || settings || crate::session::last_folder(state).is_some() {
        return false;
    }
    std::fs::create_dir_all(state)
        .and_then(|()| std::fs::write(&mark, ""))
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(page: &mut Page, events: Vec<egui::Event>) -> (bool, egui::FullOutput) {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        draw_in(&ctx, page, events)
    }

    /// One frame. The print is chosen once beforehand, as in the app: choosing it again
    /// every frame would lay the page out afresh each time.
    fn draw_in(
        ctx: &egui::Context,
        page: &mut Page,
        events: Vec<egui::Event>,
    ) -> (bool, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut close = false;
        let mut out = ctx.run_ui(input, |ui| close = page.ui(ui));
        out.textures_delta.clear();
        (close, out)
    }

    /// Every link in either page that isn't to the web goes to a heading of a page, or to
    /// the other page; each page has its headings in the list.
    #[test]
    fn every_link_between_the_pages_resolves() {
        let mut links = 0;
        for doc in Doc::ALL {
            let page = Page::new(doc);
            assert!(page.toc.len() >= 5, "{doc:?} has its headings");
            let urls: Vec<String> = pulldown_cmark::Parser::new(doc.text())
                .filter_map(|e| match e {
                    pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link {
                        dest_url, ..
                    }) => Some(dest_url.to_string()),
                    _ => None,
                })
                .filter(|u| !u.starts_with("https://") && !u.starts_with("http://"))
                .collect();
            for url in urls {
                links += 1;
                let mut page = Page::new(doc);
                assert!(page.follow(&url), "{doc:?}: {url} goes nowhere");
                let (to, _) = resolve(doc, &url).expect("resolved");
                assert_eq!(page.doc(), to);
            }
        }
        assert!(links >= 6, "Getting started links into the guide ({links})");
        // A link to neither page, or to a heading that isn't there.
        let mut page = Page::new(Doc::GettingStarted);
        assert!(!page.follow("KNOWN_ISSUES.md"));
        assert!(!page.follow("#no-such-heading"));
        assert_eq!(page.doc(), Doc::GettingStarted);
        assert!(page.follow("./docs/user_guide.md"));
        assert_eq!(page.doc(), Doc::UserGuide);
        assert!(page.follow("GETTING_STARTED.md#the-trust-question"));
        assert_eq!(page.doc(), Doc::GettingStarted);
    }

    /// Both pages draw in both prints, a heading in the list scrolls the page to it, the
    /// other page's pill switches to it, screen readers get the text, and Esc closes it.
    #[test]
    fn the_page_draws_jumps_switches_and_closes() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut page = Page::new(Doc::UserGuide);
        for dark in [false, true] {
            theme::choose(&ctx, dark);
            let (close, _) = draw_in(&ctx, &mut page, vec![]);
            assert!(!close);
        }
        theme::choose(&ctx, false);
        let (_, out) = draw_in(&ctx, &mut page, vec![]);
        let update = out
            .platform_output
            .accesskit_update
            .as_ref()
            .expect("AccessKit is on");
        let named: Vec<(egui::Role, &str)> = update
            .nodes
            .iter()
            .filter_map(|(_, n)| Some((n.role(), n.label()?)))
            .collect();
        assert!(
            named.contains(&(egui::Role::Heading, "Atoma Code user guide")),
            "{named:?}"
        );
        // A paragraph is a label whose value is its text.
        assert!(update.nodes.iter().any(|(_, n)| {
            n.role() == egui::Role::Label
                && n.value()
                    .is_some_and(|v| v.starts_with("New to Atoma Code?"))
        }));
        assert!(named.contains(&(egui::Role::Button, "Where things are kept")));

        // Where a node with this role and name is on screen: its top, or None when it isn't.
        let top_of = |out: &egui::FullOutput, role, name| {
            let update = out.platform_output.accesskit_update.as_ref().unwrap();
            update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == role && n.label() == Some(name))
                .and_then(|(_, n)| n.bounds())
                .map(|b| b.y0 as f32)
        };
        // Clicks a heading in the list and lets the page settle.
        let click = |page: &mut Page, out: &egui::FullOutput, name| {
            let update = out.platform_output.accesskit_update.as_ref().unwrap();
            let bounds = update
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::Role::Button && n.label() == Some(name))
                .and_then(|(_, n)| n.bounds())
                .expect("the heading is in the list");
            let at = pos2(
                ((bounds.x0 + bounds.x1) / 2.0) as f32,
                ((bounds.y0 + bounds.y1) / 2.0) as f32,
            );
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            draw_in(
                &ctx,
                page,
                vec![egui::Event::PointerMoved(at), button(true)],
            );
            draw_in(&ctx, page, vec![button(false)]);
            for _ in 0..3 {
                draw_in(&ctx, page, vec![]);
            }
            draw_in(&ctx, page, vec![]).1
        };

        // A heading in the middle lands at the top of the page area, under the head with
        // the pills (about 57 points high) and the text's 16-point margin (71 when written),
        // not merely somewhere in view.
        let middle = "Source control";
        assert_eq!(top_of(&out, egui::Role::Heading, middle), None, "below");
        let after = click(&mut page, &out, middle);
        let top = top_of(&after, egui::Role::Heading, middle).expect("in view");
        assert!((60.0..=85.0).contains(&top), "{middle} is at {top}");

        // A click on the last heading in the list scrolls the page down to it.
        let out = click(&mut page, &after, "Where things are kept");
        let shown = |out: &egui::FullOutput| {
            top_of(out, egui::Role::Heading, "Where things are kept").is_some()
        };
        assert!(shown(&out), "the last heading is in view");

        // Home goes back to the top: the title is in view again, the last heading not.
        draw_in(&ctx, &mut page, vec![key(egui::Key::Home)]);
        let (_, out) = draw_in(&ctx, &mut page, vec![]);
        assert!(!shown(&out), "Home scrolls to the top");
        assert_eq!(page.scroll.0, 0.0);
        // PageDown a screen down, End to the end, where the last heading is.
        draw_in(&ctx, &mut page, vec![key(egui::Key::PageDown)]);
        draw_in(&ctx, &mut page, vec![]);
        assert!(page.scroll.0 > 300.0, "{:?}", page.scroll);
        draw_in(&ctx, &mut page, vec![key(egui::Key::End)]);
        let (_, out) = draw_in(&ctx, &mut page, vec![]);
        assert!(shown(&out), "End scrolls to the end");

        assert!(page.follow(Doc::GettingStarted.file()));
        assert_eq!(page.doc(), Doc::GettingStarted);
        let (close, _) = draw(&mut page, vec![key(egui::Key::Escape)]);
        assert!(close, "Esc closes it");
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// While a sheet (an egui Modal, drawn after the page as in the app) is over the page,
    /// Esc is the sheet's and the page's keys don't scroll it: on the first start, Esc for
    /// "Not now" on the trust question leaves Getting started open.
    #[test]
    fn a_sheet_over_the_page_keeps_the_keys() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut page = Page::new(Doc::GettingStarted);
        let frame = |page: &mut Page, events, sheet: bool| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 700.0))),
                events,
                ..Default::default()
            };
            let mut close = false;
            let mut esc = false;
            let mut out = ctx.run_ui(input, |ui| {
                close = page.ui(ui);
                if sheet {
                    let m = egui::Modal::new(egui::Id::unique("sheet")).show(ui.ctx(), |ui| {
                        ui.label("Do you trust this folder?");
                    });
                    esc = m.should_close();
                }
            });
            out.textures_delta.clear();
            (close, esc)
        };
        frame(&mut page, vec![], true);
        for k in [egui::Key::End, egui::Key::PageDown] {
            frame(&mut page, vec![key(k)], true);
            frame(&mut page, vec![], true);
            assert_eq!(page.scroll.0, 0.0, "{k:?} is the sheet's");
        }
        let (close, esc) = frame(&mut page, vec![key(egui::Key::Escape)], true);
        assert!(esc, "the sheet takes Esc");
        assert!(!close, "the page stays open");
        // The sheet gone, the page's keys are its own again.
        frame(&mut page, vec![], false);
        frame(&mut page, vec![key(egui::Key::End)], false);
        frame(&mut page, vec![], false);
        assert!(page.scroll.0 > 0.0);
        let (close, _) = frame(&mut page, vec![key(egui::Key::Escape)], false);
        assert!(close);
    }

    /// Getting started opens on the first start only: not with a settings file, not with a
    /// folder from last time, and not again once shown.
    #[test]
    fn getting_started_opens_on_the_first_start_only() {
        let base = std::env::temp_dir().join(format!("atomacode-help-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (config, state) = (base.join("config"), base.join("state"));
        assert!(
            !first_start(Some(&config), None),
            "nowhere to keep the mark"
        );
        assert!(first_start(Some(&config), Some(&state)));
        assert!(!first_start(Some(&config), Some(&state)), "only once");

        // Someone who used AtomaCode before has settings, or a folder from last time.
        std::fs::remove_file(state.join(SHOWN)).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join(crate::settings::SETTINGS_FILE), "").unwrap();
        assert!(!first_start(Some(&config), Some(&state)));
        std::fs::remove_file(config.join(crate::settings::SETTINGS_FILE)).unwrap();
        std::fs::write(state.join("last-folder.json"), "\"C:/x\"").unwrap();
        assert!(!first_start(Some(&config), Some(&state)));
        let _ = std::fs::remove_dir_all(&base);
    }
}
