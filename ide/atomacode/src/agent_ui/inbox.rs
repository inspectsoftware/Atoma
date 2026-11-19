//! The Inbox and Usage pages (ADR 0026, after Claude Code+): what needs you, with its
//! questions answered in place; what to review; today's recap; and what the agents cost.

use super::work::Column;
use super::*;

fn title(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold(theme::BODY))
            .color(theme::TEXT_PRIMARY()),
    );
}

fn section(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    soft::micro_label(ui, text, theme::TEXT_MUTED());
    ui.add_space(6.0);
}

fn tile(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
    ui.add_space(6.0);
}

/// Title, agent, cost (millionths, currency), context (used, window).
/// A Usage row: the thread's meta, and whether it's a hub's worker shown under its hub.
type UsageRow = (Meta, bool);

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The last answer's first line in `items`.
fn last_answer(items: &[Item]) -> String {
    items
        .iter()
        .rev()
        .find_map(|i| match i {
            Item::Agent { text } => text.lines().find(|l| !l.trim().is_empty()),
            _ => None,
        })
        .unwrap_or_default()
        .chars()
        .take(140)
        .collect()
}

/// The one rule for "needs you": an open question, or an agent that stopped with an error.
pub(super) fn needs(s: &Session) -> bool {
    waiting(s) || matches!(s.state, State::Failed(_) | State::Exited(_))
}

impl AgentPanel {
    /// How many threads need you: a question open, or the agent failed (ADR 0029). The
    /// rail's dot and the Inbox count every thread; the Environment card the others.
    pub(super) fn needs_you(&self) -> usize {
        self.session.iter().filter(|s| needs(s)).count() + self.others_need_you()
    }

    pub(super) fn others_need_you(&self) -> usize {
        self.parked.iter().filter(|p| needs(&p.session)).count()
    }

    /// The Inbox (ADR 0026).
    pub(super) fn inbox_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("agent-inbox")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    title(ui, "Inbox");
                    muted(
                        ui,
                        "What needs you, what to review, and what the agents did today.",
                    );
                    section(ui, "Needs you");
                    let mut any = false;
                    let live: Vec<&Session> = self
                        .session
                        .iter()
                        .chain(self.parked.iter().map(|p| &p.session))
                        .collect();
                    for s in &live {
                        let items = &s.thread.items;
                        let open = items.iter().enumerate().rev().find_map(|(i, it)| match it {
                            Item::Permission {
                                tool_call,
                                options,
                                answer: None,
                            } => Some((i, tool_call, options)),
                            _ => None,
                        });
                        let failed = matches!(s.state, State::Failed(_) | State::Exited(_));
                        if open.is_none() && !failed {
                            continue;
                        }
                        any = true;
                        let id = s.thread.meta.id.clone();
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(thread_title(&s.thread.meta))
                                        .font(theme::ui_font(theme::BODY))
                                        .color(theme::TEXT_PRIMARY()),
                                );
                                muted(ui, &self.name(&s.thread.meta.agent));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if soft::pill(ui, "Open", PillKind::Ghost, PillSize::Inline)
                                        .clicked()
                                    {
                                        clicks.push(Click::ShowThread(id.clone()));
                                    }
                                });
                            });
                            match open {
                                Some((i, call, options)) => {
                                    muted(ui, &permission_title(items, call));
                                    ui.horizontal_wrapped(|ui| {
                                        for o in options {
                                            let kind = match o.kind {
                                                PermissionOptionKind::RejectOnce
                                                | PermissionOptionKind::RejectAlways => {
                                                    PillKind::Ghost
                                                }
                                                _ => PillKind::Outlined,
                                            };
                                            if soft::pill(ui, &o.name, kind, PillSize::Inline)
                                                .clicked()
                                            {
                                                clicks.push(Click::AnswerIn(
                                                    id.clone(),
                                                    i,
                                                    o.option_id.0.to_string(),
                                                ));
                                            }
                                        }
                                    });
                                }
                                None => error_row(ui, "Its agent stopped with an error."),
                            }
                        });
                    }
                    if !any {
                        muted(ui, "Nothing waits for you.");
                    }
                    section(ui, "To review");
                    let review: Vec<(u64, String)> = self
                        .board
                        .todos
                        .iter()
                        .filter(|t| self.column(t) == Column::Review)
                        .map(|t| (t.id, t.text.clone()))
                        .collect();
                    let finished: Vec<(String, String, String)> = self
                        .parked
                        .iter()
                        .filter(|p| p.attention == Some(Attention::Finished))
                        .map(|p| {
                            let m = &p.session.thread.meta;
                            (m.id.clone(), thread_title(m), self.name(&m.agent))
                        })
                        .collect();
                    if review.is_empty() && finished.is_empty() {
                        muted(
                            ui,
                            "No finished thread or started to-do waits for a review.",
                        );
                    }
                    for (id, t, agent) in finished {
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(t).font(theme::ui_font(theme::BODY)));
                                muted(ui, &format!("{agent} · Done"));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if soft::pill(ui, "Reviewed", PillKind::Ghost, PillSize::Inline)
                                        .on_hover_text("Take it off this list")
                                        .clicked()
                                    {
                                        clicks.push(Click::Reviewed(id.clone()));
                                    }
                                    if soft::pill(ui, "Open", PillKind::Outlined, PillSize::Inline)
                                        .clicked()
                                    {
                                        clicks.push(Click::ShowThread(id.clone()));
                                    }
                                });
                            });
                        });
                    }
                    for (id, text) in review {
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(text).font(theme::ui_font(theme::BODY)));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if soft::pill(ui, "Done", PillKind::Ghost, PillSize::Inline)
                                        .clicked()
                                    {
                                        clicks.push(Click::Board(BoardClick::TodoDone(id)));
                                    }
                                    if soft::pill(ui, "Open", PillKind::Outlined, PillSize::Inline)
                                        .clicked()
                                    {
                                        clicks.push(Click::Board(BoardClick::OpenTodo(id)));
                                    }
                                });
                            });
                        });
                    }
                    section(ui, "Today");
                    let today = crate::board::local_tod().map(|tod| now_secs() - tod);
                    let mut recap: Vec<(String, String, String, String)> = Vec::new();
                    for (path, meta) in &self.history {
                        let touched = std::fs::metadata(path)
                            .and_then(|m| m.modified())
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs());
                        if today.is_some_and(|t| touched.is_some_and(|m| m >= t)) {
                            // Read only when live, below: the list keeps no items.
                            let answer = String::new();
                            recap.push((
                                meta.id.clone(),
                                thread_title(meta),
                                self.name(&meta.agent),
                                answer,
                            ));
                        }
                    }
                    // Live threads have their items at hand: their last answer.
                    for s in &live {
                        let id = &s.thread.meta.id;
                        let answer = last_answer(&s.thread.items);
                        match recap.iter_mut().find(|r| &r.0 == id) {
                            Some(r) => r.3 = answer,
                            None if !s.thread.items.is_empty() => recap.push((
                                id.clone(),
                                thread_title(&s.thread.meta),
                                self.name(&s.thread.meta.agent),
                                answer,
                            )),
                            None => {}
                        }
                    }
                    if recap.is_empty() {
                        muted(ui, "No thread was worked on today.");
                    }
                    let states: HashMap<String, (Option<Color32>, String)> = self
                        .task_rows()
                        .into_iter()
                        .map(|r| (r.id.clone(), (r.dot, r.sub.clone())))
                        .collect();
                    for (id, t, agent, answer) in recap {
                        let state = states.get(&id).cloned();
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some((dot, _)) = &state {
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                                    let c = dot.unwrap_or(theme::TEXT_MUTED());
                                    ui.painter().circle_filled(r.center(), 3.0, c);
                                }
                                ui.label(RichText::new(t).font(theme::ui_font(theme::BODY)));
                                match &state {
                                    Some((_, sub)) => muted(ui, sub),
                                    None => muted(ui, &agent),
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if soft::pill(ui, "Open", PillKind::Ghost, PillSize::Inline)
                                        .clicked()
                                    {
                                        clicks.push(Click::ShowThread(id.clone()));
                                    }
                                });
                            });
                            if !answer.is_empty() {
                                muted(ui, &answer);
                            }
                        });
                    }
                });
        });
    }

    /// Usage (ADR 0026): each thread's context and cost as its agent last reported them.
    pub(super) fn usage_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("agent-usage")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    title(ui, "Usage");
                    muted(
                        ui,
                        "The cost each agent reported for its session, and the context it last \
                         used. Agents that report no cost show a dash.",
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let today = self.usage_today;
                        let names = ["Today".to_owned(), "Every thread".to_owned()];
                        if let Some(i) =
                            soft::field_levels(ui, "Show", &names, usize::from(!today), "")
                        {
                            self.usage_today = i == 0;
                        }
                    });
                    ui.add_space(8.0);
                    let since = if self.usage_today {
                        crate::board::local_tod().map(|tod| now_secs() - tod)
                    } else {
                        None
                    };
                    let live: Vec<&Session> = self
                        .session
                        .iter()
                        .chain(self.parked.iter().map(|p| &p.session))
                        .collect();
                    let mut metas: Vec<Meta> = live.iter().map(|s| s.thread.meta.clone()).collect();
                    for (_, m) in &self.history {
                        if !metas.iter().any(|x| x.id == m.id) {
                            metas.push(m.clone());
                        }
                    }
                    metas.retain(|m| since.is_none_or(|t| m.created >= t));
                    // Workers go right under their hub.
                    let mut rows: Vec<UsageRow> = Vec::new();
                    let is_worker = |m: &Meta| {
                        m.worker
                            && m.parent
                                .as_ref()
                                .is_some_and(|p| metas.iter().any(|x| &x.id == p))
                    };
                    for m in metas.iter().filter(|m| !is_worker(m)) {
                        rows.push((m.clone(), false));
                        for w in metas
                            .iter()
                            .filter(|w| is_worker(w) && w.parent.as_deref() == Some(&m.id))
                        {
                            rows.push((w.clone(), true));
                        }
                    }
                    let mut totals: Vec<(String, f64)> = Vec::new();
                    for (micros, cur) in rows.iter().filter_map(|(m, _)| m.cost.as_ref()) {
                        {
                            let amount = *micros as f64 / 1e6;
                            match totals.iter_mut().find(|t| &t.0 == cur) {
                                Some(t) => t.1 += amount,
                                None => totals.push((cur.clone(), amount)),
                            }
                        }
                    }
                    let total = if totals.is_empty() {
                        "No cost reported yet".to_owned()
                    } else {
                        totals
                            .iter()
                            .map(|(c, a)| format!("{a:.2} {c}"))
                            .collect::<Vec<_>>()
                            .join(" · ")
                    };
                    let scope = if self.usage_today {
                        "Today"
                    } else {
                        "This folder"
                    };
                    soft::micro_label(ui, &format!("{scope} · {total}"), theme::TEXT_SECONDARY());
                    ui.add_space(8.0);
                    egui::Grid::new("agent-usage-grid")
                        .striped(true)
                        .num_columns(4)
                        .spacing(vec2(16.0, 6.0))
                        .show(ui, |ui| {
                            for h in ["Thread", "Agent", "Context", "Cost"] {
                                soft::micro_label(ui, h, theme::TEXT_MUTED());
                            }
                            ui.end_row();
                            for (m, worker) in &rows {
                                let title = if *worker {
                                    format!("↳ {}", thread_title(m))
                                } else {
                                    thread_title(m)
                                };
                                if ui
                                    .add(Label::new(title).sense(Sense::click()))
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text("Open this thread")
                                    .clicked()
                                {
                                    clicks.push(Click::ShowThread(m.id.clone()));
                                }
                                ui.label(self.name(&m.agent));
                                ui.label(m.context.map_or_else(
                                    || "–".to_owned(),
                                    |(u, s)| format!("{}k / {}k", u / 1000, s / 1000),
                                ));
                                // A hub's cost with its workers'.
                                let own = m.cost.as_ref().map(|(a, _)| *a).unwrap_or(0);
                                let cur = m.cost.as_ref().map(|(_, c)| c.clone());
                                let with: u64 = rows
                                    .iter()
                                    .filter(|(w, is)| *is && w.parent.as_deref() == Some(&m.id))
                                    .filter_map(|(w, _)| w.cost.as_ref().map(|(a, _)| *a))
                                    .sum();
                                let text = match (&cur, with) {
                                    (None, 0) => "–".to_owned(),
                                    (Some(c), 0) => format!("{:.2} {c}", own as f64 / 1e6),
                                    (c, w) => format!(
                                        "{:.2} {} ({:.2} with its workers)",
                                        own as f64 / 1e6,
                                        c.clone().unwrap_or_default(),
                                        (own + w) as f64 / 1e6
                                    ),
                                };
                                ui.label(text);
                                ui.end_row();
                            }
                        });
                });
        });
    }
}
