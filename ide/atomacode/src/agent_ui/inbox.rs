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
type UsageRow = (String, String, Option<(u64, String)>, Option<(u64, u64)>);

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
                    if review.is_empty() {
                        muted(ui, "No started to-do waits for a review.");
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
                    for (id, t, agent, answer) in recap {
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(t).font(theme::ui_font(theme::BODY)));
                                muted(ui, &agent);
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
    pub(super) fn usage_page(&mut self, ui: &mut Ui) {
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
                    ui.add_space(10.0);
                    let mut rows: Vec<UsageRow> = Vec::new();
                    let live: Vec<&Session> = self
                        .session
                        .iter()
                        .chain(self.parked.iter().map(|p| &p.session))
                        .collect();
                    for (_, m) in &self.history {
                        if live.iter().any(|s| s.thread.meta.id == m.id) {
                            continue;
                        }
                        rows.push((
                            thread_title(m),
                            self.name(&m.agent),
                            m.cost.clone(),
                            m.context,
                        ));
                    }
                    for s in live {
                        let m = &s.thread.meta;
                        rows.push((
                            thread_title(m),
                            self.name(&m.agent),
                            m.cost.clone(),
                            m.context,
                        ));
                    }
                    let mut totals: Vec<(String, f64)> = Vec::new();
                    for (_, _, c, _) in &rows {
                        if let Some((micros, cur)) = c {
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
                    soft::micro_label(
                        ui,
                        &format!("This folder · {total}"),
                        theme::TEXT_SECONDARY(),
                    );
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
                            for (t, agent, cost, ctx) in rows {
                                ui.label(t);
                                ui.label(agent);
                                ui.label(ctx.map_or_else(
                                    || "–".to_owned(),
                                    |(u, s)| format!("{}k / {}k", u / 1000, s / 1000),
                                ));
                                ui.label(cost.map_or_else(
                                    || "–".to_owned(),
                                    |(a, c)| format!("{:.2} {c}", a as f64 / 1e6),
                                ));
                                ui.end_row();
                            }
                        });
                });
        });
    }
}
