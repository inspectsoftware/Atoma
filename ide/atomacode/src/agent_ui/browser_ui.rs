//! The Code column's Browser (ADR 0026, after Claude Code+'s browser pane): a WebView2
//! view in the column, its address bar, `Send page`, and the agents' `browser_` tools.

use super::*;
use crate::browser::{self, Browser};

/// The agent window's title, which the browser finds its window by.
pub const AGENT_WINDOW_TITLE: &str = "Atoma Code Agents";

/// The tools [`AgentPanel::browser_tool`] answers.
pub const BROWSER_TOOLS: [&str; 5] = [
    "browser_open",
    "browser_read",
    "browser_click",
    "browser_type",
    "browser_run",
];

impl AgentPanel {
    /// The agent window closes: the view goes with it.
    pub fn drop_browser(&mut self) {
        self.browser = None;
    }

    /// One of [`BROWSER_TOOLS`]; the answer comes on `reply` once the page has given it.
    pub fn browser_tool(&mut self, tool: &str, args: &serde_json::Value, reply: browser::Reply) {
        let arg = |k: &str| args.get(k).and_then(|v| v.as_str()).map(str::to_owned);
        if tool == "browser_open" {
            let Some(url) = arg("url") else {
                let _ = reply.send(Err("browser_open needs url".into()));
                return;
            };
            self.browser_mode = true;
            self.page = Page::Chat;
            let r = match &mut self.browser {
                Some(b) => b
                    .load(&url)
                    .map(|()| format!("Opened {}", browser::normalize(&url))),
                None => {
                    self.browser_url = browser::normalize(&url);
                    self.browser_pending = Some(url);
                    Ok(
                        "Opening it in the agent window's browser. Read it with browser_read in a \
                        moment."
                            .into(),
                    )
                }
            };
            let _ = reply.send(r);
            return;
        }
        let Some(b) = &self.browser else {
            let _ = reply.send(Err(
                "The browser isn't open: open a page with browser_open first".into(),
            ));
            return;
        };
        let script = match tool {
            "browser_read" => browser::READ_PAGE.to_owned(),
            "browser_click" => match arg("selector") {
                Some(s) => browser::click_script(&s),
                None => {
                    let _ = reply.send(Err("browser_click needs selector".into()));
                    return;
                }
            },
            "browser_type" => match (arg("selector"), arg("text")) {
                (Some(s), Some(t)) => browser::type_script(&s, &t),
                _ => {
                    let _ = reply.send(Err("browser_type needs selector and text".into()));
                    return;
                }
            },
            "browser_run" => match arg("script") {
                Some(s) => s,
                None => {
                    let _ = reply.send(Err("browser_run needs script".into()));
                    return;
                }
            },
            _ => {
                let _ = reply.send(Err(format!("Unknown tool {tool}")));
                return;
            }
        };
        b.eval(&script, reply);
    }

    /// The Browser in the Code column: back, reload, the address, `Send page`, then the view
    /// laid over the rest of the column.
    pub(super) fn browser_pane(
        &mut self,
        ui: &mut Ui,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        if let Some(b) = &mut self.browser {
            b.poll();
            if !ui.memory(|m| m.has_focus(Id::unique("agent-browser-url"))) {
                self.browser_url = b.url.clone();
            }
        }
        egui::Panel::top("agent-browser-bar")
            .exact_size(36.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::NONE
                    .fill(theme::BG_PANEL())
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if paint::pill(ui, "Code", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::DiffMode(false));
                    }
                    if paint::pill(ui, "Back", PillKind::Ghost, PillSize::Inline).clicked()
                        && let Some(b) = &self.browser
                    {
                        b.back();
                    }
                    if paint::pill(ui, "Reload", PillKind::Ghost, PillSize::Inline).clicked()
                        && let Some(b) = &self.browser
                    {
                        b.reload();
                    }
                    let edit = ui.add(
                        TextEdit::singleline(&mut self.browser_url)
                            .id(Id::unique("agent-browser-url"))
                            .hint_text("localhost:3000 or an address")
                            .font(theme::ui_font(theme::SMALL))
                            .desired_width((ui.available_width() - 110.0).max(80.0)),
                    );
                    paint::name_input(&edit, "The browser's address");
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        clicks.push(Click::BrowserGo);
                    }
                    if paint::pill(ui, "Send page", PillKind::Outlined, PillSize::Inline)
                        .on_hover_text("The page's address and text go with the next message")
                        .clicked()
                    {
                        clicks.push(Click::SendPage);
                    }
                });
            });
        let rect = ui.available_rect_before_wrap();
        let ppp = ui.ctx().pixels_per_point();
        let px = [
            rect.min.x * ppp,
            rect.min.y * ppp,
            rect.width() * ppp,
            rect.height() * ppp,
        ];
        if self.browser.is_none() {
            let url = self.browser_pending.take().unwrap_or_else(|| {
                if self.browser_url.trim().is_empty() {
                    "about:blank".into()
                } else {
                    self.browser_url.clone()
                }
            });
            let profile = self
                .state
                .clone()
                .unwrap_or_else(std::env::temp_dir)
                .join("browser");
            match Browser::open(AGENT_WINDOW_TITLE, profile, &url, px) {
                Ok(b) => self.browser = Some(b),
                Err(e) => {
                    out.push(PanelEvent::Status(e.clone(), true));
                    egui::CentralPanel::default()
                        .frame(Frame::NONE.fill(theme::BG_CODE()))
                        .show(ui, |ui| {
                            centered(ui, "The browser couldn't start.", Some(&e))
                        });
                    self.browser_mode = false;
                    return;
                }
            }
        }
        if let Some(b) = &mut self.browser {
            b.place(px);
            self.browser_drawn = true;
        }
        // The view covers this; egui draws nothing under it.
        ui.allocate_rect(rect, Sense::hover());
        // Page loads repaint through the view's own window; keep the address fresh.
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }

    pub(super) fn browser_click(&mut self, c: Click, out: &mut Vec<PanelEvent>) {
        match c {
            Click::BrowserMode => {
                self.browser_mode = true;
                self.diff_mode = false;
            }
            Click::BrowserGo => {
                let url = self.browser_url.clone();
                match &mut self.browser {
                    Some(b) => {
                        if let Err(e) = b.load(&url) {
                            out.push(PanelEvent::Status(e, true));
                        }
                    }
                    None => self.browser_pending = Some(url),
                }
            }
            Click::SendPage => match &self.browser {
                Some(b) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    b.eval(browser::READ_PAGE, tx);
                    self.page_rx = Some(rx);
                }
                None => out.push(PanelEvent::Status("No page is open".into(), false)),
            },
            _ => {}
        }
    }

    /// `Send page`'s answer, once the page gave it.
    pub(super) fn poll_page(&mut self, out: &mut Vec<PanelEvent>) {
        let Some(rx) = &self.page_rx else { return };
        if let Ok(r) = rx.try_recv() {
            self.page_rx = None;
            match r {
                Ok(text) => {
                    self.page_text = Some(text);
                    self.focus = true;
                }
                Err(e) => out.push(PanelEvent::Status(
                    format!("Couldn't read the page: {e}"),
                    true,
                )),
            }
        }
    }
}
