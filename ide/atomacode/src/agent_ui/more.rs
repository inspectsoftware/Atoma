//! More from Claude Code+ (ADR 0026): snooze, the open-thread tabs, search inside
//! threads, pinned messages, quote, continue, handing a thread to another agent, `@agent`,
//! and resuming the turns Atoma Code was closed in.

use super::*;

/// The open-thread tabs kept above the conversation.
const TABS: usize = 6;

/// Seconds since the Unix epoch.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// When a snooze of `choice` ends: minutes from now, or `None` for tomorrow at 09:00.
pub(super) fn snooze_end(minutes: Option<u64>, now: u64, tod: u64) -> u64 {
    match minutes {
        Some(m) => now + m * 60,
        None => now + (86_400 - tod) + 9 * 3600,
    }
}

impl AgentPanel {
    /// The shown thread joins the tabs once it has something in it.
    pub(super) fn track_tab(&mut self) {
        let Some(s) = self.session.as_ref().filter(|s| !s.thread.items.is_empty()) else {
            return;
        };
        let id = s.thread.meta.id.clone();
        if !self.tabs.contains(&id) {
            self.tabs.insert(0, id);
            self.tabs.truncate(TABS);
        }
    }

    /// The open-thread tabs (ADR 0026): a click shows one, its × closes the tab.
    pub(super) fn tab_strip(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        self.track_tab();
        if self.tabs.len() < 2 {
            return;
        }
        let shown = self.session.as_ref().map(|s| s.thread.meta.id.clone());
        let titles: Vec<(String, String)> = self
            .tabs
            .iter()
            .map(|id| {
                let title = self
                    .session
                    .iter()
                    .chain(self.parked.iter().map(|p| &p.session))
                    .find(|s| &s.thread.meta.id == id)
                    .map(|s| thread_title(&s.thread.meta))
                    .or_else(|| {
                        self.history
                            .iter()
                            .find(|(_, m)| &m.id == id)
                            .map(|(_, m)| thread_title(m))
                    })
                    .unwrap_or_else(|| "Thread".into());
                (id.clone(), title)
            })
            .collect();
        egui::Panel::top("agent-tabs")
            .exact_size(30.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let w = ((ui.available_width() - 8.0) / titles.len() as f32).clamp(60.0, 180.0);
                    for (id, title) in titles {
                        let on = shown.as_deref() == Some(id.as_str());
                        let (r, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
                        paint::named(&resp, egui::Role::Tab, &title, true);
                        let p = ui.painter();
                        if on {
                            p.rect_filled(r, 0.0, theme::BG_PILL());
                        } else if resp.hovered() {
                            p.rect_filled(r, 0.0, theme::BG_RAISED());
                        }
                        let colour = if on {
                            theme::TEXT_PRIMARY()
                        } else {
                            theme::TEXT_SECONDARY()
                        };
                        let g =
                            one_line(ui, &title, theme::ui_font(theme::SMALL), colour, w - 30.0);
                        ui.painter().galley(
                            pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0),
                            g,
                            colour,
                        );
                        let x = Rect::from_center_size(
                            pos2(r.right() - 11.0, r.center().y),
                            vec2(16.0, 16.0),
                        );
                        let xr = ui.interact(x, Id::unique(("agent-tab-x", &id)), Sense::click());
                        if resp.hovered() || xr.hovered() || on {
                            paint::close_x(ui.painter(), x.center(), theme::TEXT_MUTED());
                        }
                        if xr.clicked() {
                            clicks.push(Click::CloseTab(id.clone()));
                        } else if resp.clicked() && !on {
                            clicks.push(Click::ShowThread(id.clone()));
                        }
                    }
                });
            });
    }

    /// Threads whose text holds the Tasks search, by id (ADR 0026). The files are read
    /// once each, again when they change.
    pub(super) fn text_matches(&mut self, query: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        for (path, meta) in &self.history {
            let stamp = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            let fresh = self.bodies.get(path).is_some_and(|(t, _)| *t == stamp);
            if !fresh {
                let text = Thread::load(path)
                    .map(|(t, _)| t.search_text())
                    .unwrap_or_default();
                self.bodies.insert(path.clone(), (stamp, text));
            }
            if self.bodies[path].1.contains(query) {
                out.insert(meta.id.clone());
            }
        }
        let parked = self.parked.iter().map(|p| &p.session);
        for s in self.session.iter().chain(parked) {
            if s.thread.search_text().contains(query) {
                out.insert(s.thread.meta.id.clone());
            }
        }
        out
    }

    /// Snoozed threads that are due come back with a reminder; the offer to resume what
    /// was running when Atoma Code closed is made once a folder's threads are read.
    pub(super) fn tick_more(&mut self, out: &mut Vec<PanelEvent>) {
        let now = now_secs();
        let due: Vec<(PathBuf, String)> = self
            .history
            .iter()
            .filter(|(_, m)| m.snooze_until.is_some_and(|t| t <= now))
            .map(|(p, m)| (p.clone(), thread_title(m)))
            .collect();
        for (path, title) in due {
            self.edit_thread(&path, |m| m.snooze_until = None, out);
            out.push(PanelEvent::Status(format!("Reminder: “{title}”"), false));
            out.push(PanelEvent::Attention(format!("Reminder: “{title}”")));
        }
        if self.resumable.is_none() {
            let r: Vec<PathBuf> = self
                .history
                .iter()
                .filter(|(_, m)| m.resume)
                .map(|(p, _)| p.clone())
                .collect();
            self.resumable = Some(r);
        }
    }

    /// `Resume them`: each thread stopped mid-turn by a quit starts its agent again in the
    /// background and is asked to go on.
    pub(super) fn resume_all(&mut self, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        let paths = self.resumable.take().unwrap_or_default();
        self.resumable = Some(Vec::new());
        for path in paths {
            let Ok((mut t, _)) = Thread::load(&path) else {
                continue;
            };
            t.edit_meta(|m| m.resume = false);
            let mut s = Session::new(t);
            match self.start_session(&mut s, ctx) {
                Ok(_) => {
                    s.prompt_with(
                        "Atoma Code was closed while you were working. Go on where you stopped.",
                        None,
                        Vec::new(),
                    );
                    let root = s.thread.meta.folder.clone();
                    self.parked.push(Parked {
                        session: s,
                        view: View {
                            root,
                            ..View::default()
                        },
                        attention: None,
                    });
                }
                Err(e) => out.push(PanelEvent::Status(
                    format!("Couldn't resume a thread: {}", work::why(&e)),
                    true,
                )),
            }
        }
    }

    /// `Dismiss`: the threads keep their history and are not offered again.
    pub(super) fn dismiss_resume(&mut self, out: &mut Vec<PanelEvent>) {
        for path in self.resumable.take().unwrap_or_default() {
            self.edit_thread(&path, |m| m.resume = false, out);
        }
        self.resumable = Some(Vec::new());
    }

    /// The Tasks column's resume offer, when there is one.
    pub(super) fn resume_strip(&self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let n = self.resumable.as_ref().map_or(0, Vec::len);
        if n == 0 {
            return;
        }
        Frame::NONE
            .fill(theme::BG_SURFACE())
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let what = if n == 1 { "thread was" } else { "threads were" };
                muted(ui, &format!("{n} {what} working when Atoma Code closed."));
                ui.horizontal(|ui| {
                    if paint::pill(ui, "Resume", PillKind::Primary, PillSize::Inline)
                        .on_hover_text("Start their agents again and ask them to go on")
                        .clicked()
                    {
                        clicks.push(Click::Resume);
                    }
                    if paint::pill(ui, "Dismiss", PillKind::Ghost, PillSize::Inline).clicked() {
                        clicks.push(Click::DismissResume);
                    }
                });
            });
        ui.add_space(6.0);
    }

    /// The pinned messages strip: a chip per pin, a click scrolls to it.
    pub(super) fn pins_strip(&self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let Some(s) = &self.session else { return };
        let pins: Vec<(usize, String)> = s
            .thread
            .meta
            .pins
            .iter()
            .filter_map(|&i| {
                let t = searchable(s.thread.items.get(i)?)?;
                Some((
                    i,
                    t.lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(40)
                        .collect(),
                ))
            })
            .collect();
        if pins.is_empty() {
            return;
        }
        egui::Panel::top("agent-pins")
            .exact_size(30.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    paint::micro_label(ui, "Pinned", theme::TEXT_MUTED());
                    let style = ChipStyle {
                        fill: theme::BG_RAISED(),
                        border: theme::LINE_STRONG(),
                        text: theme::TEXT_SECONDARY(),
                        hover_fill: Some(theme::BG_PILL()),
                    };
                    for (i, label) in pins {
                        if paint::chip(
                            ui,
                            22.0,
                            style,
                            ChipGlyph::Dot(theme::ACCENT()),
                            &label,
                            Sense::click(),
                            None,
                        )
                        .on_hover_text("Go to it. Its ··· menu unpins it.")
                        .clicked()
                        {
                            clicks.push(Click::GoTo(i));
                        }
                    }
                });
            });
    }

    /// The `@agent` a message starts with, when it names another agent: the message goes
    /// to a new thread with that agent, carrying this conversation (ADR 0026).
    pub(super) fn agent_mention(&self, text: &str) -> Option<(String, String)> {
        let first = text.split_whitespace().next()?.strip_prefix('@')?;
        let a = self.agents.list.iter().find(|a| a.id == first)?;
        if a.id == self.agent_id() {
            return None;
        }
        let rest = text.trim_start()[first.len() + 1..].trim().to_owned();
        (!rest.is_empty()).then(|| (a.id.clone(), rest))
    }

    /// `Continue with <agent>`, and `@agent`: a fork of the whole thread with another
    /// agent (Claude Code+'s handoff).
    pub(super) fn hand_off(&mut self, agent: &str, out: &mut Vec<PanelEvent>) {
        let n = self.session.as_ref().map_or(0, |s| s.thread.items.len());
        self.fork(n, false, out);
        let name = self.name(agent);
        if let Some(s) = &mut self.session {
            s.thread.edit_meta(|m| m.agent = agent.to_owned());
        }
        self.current = agent.to_owned();
        out.push(PanelEvent::Status(
            format!("Handed the thread to {name}: your next message starts it there"),
            false,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snooze_ends_when_asked() {
        assert_eq!(snooze_end(Some(30), 1000, 0), 1000 + 1800);
        // At 22:00 local, tomorrow 09:00 is 11 hours on.
        assert_eq!(snooze_end(None, 1000, 22 * 3600), 1000 + 11 * 3600);
    }
}
