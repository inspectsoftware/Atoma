//! The Remote page and the answers to another device's requests (ADR 0026).

use super::*;
use serde_json::{Value, json};

impl AgentPanel {
    /// Answers what the other device asked since the last frame.
    pub(super) fn remote_poll(&mut self, ctx: &egui::Context) {
        let Some(server) = &self.remote else { return };
        let requests: Vec<crate::remote::Request> = server.requests().collect();
        for r in requests {
            let answer = match r.what.as_str() {
                "state" => Ok(self.remote_state()),
                "answer" => self.remote_answer(&r.body),
                "send" => self
                    .mcp_tool("thread_send", &r.body, "", ctx)
                    .map(|t| json!({"ok": t})),
                _ => Err("Unknown request".into()),
            };
            let _ = r.reply.send(answer);
        }
    }

    fn remote_state(&self) -> Value {
        let mut threads = Vec::new();
        let live: Vec<(&Session, Option<Attention>)> = self
            .session
            .iter()
            .map(|s| (s, None))
            .chain(self.parked.iter().map(|p| (&p.session, p.attention)))
            .collect();
        for (s, a) in &live {
            let items = &s.thread.items;
            let question = items.iter().enumerate().rev().find_map(|(i, it)| match it {
                Item::Permission {
                    tool_call,
                    options,
                    answer: None,
                } => Some(json!({
                    "item": i,
                    "title": permission_title(items, tool_call),
                    "options": options.iter().map(|o| json!({"id": o.option_id.0.to_string(), "name": o.name})).collect::<Vec<_>>(),
                })),
                _ => None,
            });
            let answer = items.iter().rev().find_map(|i| match i {
                Item::Agent { text } => Some(text.chars().take(400).collect::<String>()),
                _ => None,
            });
            threads.push(json!({
                "id": s.thread.meta.id,
                "title": thread_title(&s.thread.meta),
                "agent": self.name(&s.thread.meta.agent),
                "state": task_state(s, *a).1,
                "answer": answer,
                "question": question,
                "live": true,
            }));
        }
        for (_, m) in self.history.iter().take(20) {
            if live.iter().any(|(s, _)| s.thread.meta.id == m.id) {
                continue;
            }
            threads.push(json!({
                "id": m.id,
                "title": thread_title(m),
                "agent": self.name(&m.agent),
                "state": ago(m.created),
                "live": false,
            }));
        }
        let folder = self
            .folder
            .as_ref()
            .and_then(|f| f.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        json!({"folder": folder, "threads": threads})
    }

    fn remote_answer(&mut self, body: &Value) -> Result<Value, String> {
        let id = body["thread"].as_str().ok_or("No thread")?.to_owned();
        let item = body["item"].as_u64().ok_or("No item")? as usize;
        let option = body["option"].as_str().ok_or("No option")?.to_owned();
        let parked = self.parked.iter_mut().map(|p| &mut p.session);
        let s = self
            .session
            .iter_mut()
            .chain(parked)
            .find(|s| s.thread.meta.id == id)
            .ok_or("That thread isn't running")?;
        s.answer(item, &option);
        Ok(json!({"ok": true}))
    }

    pub(super) fn remote_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.label(
                RichText::new("Remote access")
                    .font(theme::semibold(theme::BODY))
                    .color(theme::TEXT_PRIMARY()),
            );
            muted(
                ui,
                "Another device on this network (a phone, a laptop) opens an address that \
                 lists this folder's threads, answers their questions and sends them \
                 messages. It works while this is on and Atoma Code is open.",
            );
            ui.add_space(10.0);
            match &self.remote {
                None => {
                    if paint::pill(ui, "Turn on", PillKind::Primary, PillSize::Inline).clicked() {
                        clicks.push(Click::RemoteToggle);
                    }
                    ui.add_space(8.0);
                    muted(
                        ui,
                        "Windows may ask whether Atoma Code may use the network: allow private \
                         networks only.",
                    );
                }
                Some(server) => {
                    let url = server.url();
                    paint::micro_label(ui, "Open this on the other device", theme::TEXT_MUTED());
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&url)
                                .font(theme::mono(12.0))
                                .color(theme::TEXT_CODE()),
                        );
                        if paint::pill(ui, "Copy", PillKind::Ghost, PillSize::Inline).clicked() {
                            ui.ctx().copy_text(url.clone());
                        }
                    });
                    ui.add_space(8.0);
                    card(
                        ui,
                        true,
                        "Anyone with this address can answer your agents",
                        Some(
                            "It is plain HTTP: someone who can watch this network can read it. \
                             Use it on a network you trust, and turn it off when you're done. \
                             Turning it on again makes a new address.",
                        ),
                        None,
                    );
                    ui.add_space(8.0);
                    if paint::pill(ui, "Turn off", PillKind::Danger, PillSize::Inline).clicked() {
                        clicks.push(Click::RemoteToggle);
                    }
                }
            }
        });
    }

    pub(super) fn remote_toggle(&mut self, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        if self.remote.take().is_some() {
            out.push(PanelEvent::Status("Remote access is off".into(), false));
            return;
        }
        match crate::remote::Server::start(Some(ctx.clone())) {
            Ok(s) => {
                self.remote = Some(s);
                out.push(PanelEvent::Status("Remote access is on".into(), false));
            }
            Err(e) => out.push(PanelEvent::Status(
                format!("Couldn't turn remote access on: {e}"),
                true,
            )),
        }
    }
}
