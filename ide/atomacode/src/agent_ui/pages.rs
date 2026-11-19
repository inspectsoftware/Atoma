//! The agent window's Board and Automations pages (ADR 0025, after Claude Code+).

use super::work::Column;
use super::*;

fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::semibold(theme::BODY))
            .color(theme::TEXT_PRIMARY()),
    );
}

fn small(ui: &mut Ui, text: &str) {
    ui.add(
        Label::new(
            RichText::new(text)
                .font(theme::ui_font(theme::SMALL))
                .color(theme::TEXT_MUTED()),
        )
        .wrap(),
    );
}

/// A bordered card holding `body`.
fn tile(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    Frame::NONE
        .fill(theme::BG_SURFACE())
        .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

impl AgentPanel {
    /// The Board (ADR 0025): to-dos in five columns. A started to-do moves with its
    /// thread: Running while it works, Needs you while it asks, Review when it stops.
    pub(super) fn board_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            heading(ui, "Board");
            small(
                ui,
                &format!(
                    "Write what needs doing. Start gives it to {} in a new thread.",
                    self.name(&self.current)
                ),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let edit = ui.add(
                    TextEdit::singleline(&mut self.todo_text)
                        .hint_text("A new to-do")
                        .font(theme::ui_font(theme::BODY))
                        .desired_width((ui.available_width() - 80.0).max(80.0)),
                );
                paint::name_input(&edit, "A new to-do");
                let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if soft::pill(ui, "Add", PillKind::Primary, PillSize::Inline).clicked() || enter {
                    clicks.push(Click::Board(BoardClick::AddTodo));
                }
            });
            ui.add_space(12.0);
            let columns = [
                (Column::ToDo, "To do"),
                (Column::Running, "Running"),
                (Column::NeedsYou, "Needs you"),
                (Column::Review, "Review"),
                (Column::Done, "Done"),
            ];
            let agents: Vec<(String, String)> = self
                .agents
                .list
                .iter()
                .map(|a| (a.id.clone(), a.name.clone()))
                .collect();
            let states: HashMap<String, (Option<Color32>, String)> = self
                .task_rows()
                .into_iter()
                .map(|r| (r.id.clone(), (r.dot, r.sub.clone())))
                .collect();
            let todos: Vec<(Column, crate::board::Todo)> = self
                .board
                .todos
                .iter()
                .map(|t| (self.column(t), t.clone()))
                .collect();
            ScrollArea::vertical()
                .id_salt("agent-board")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.columns(columns.len(), |cols| {
                        for (ui, (col, label)) in cols.iter_mut().zip(columns) {
                            let mine: Vec<_> = todos.iter().filter(|(c, _)| *c == col).collect();
                            soft::micro_label(
                                ui,
                                &format!("{label} · {}", mine.len()),
                                theme::TEXT_MUTED(),
                            );
                            ui.add_space(6.0);
                            for (_, t) in mine {
                                tile(ui, |ui| {
                                    ui.add(
                                        Label::new(
                                            RichText::new(&t.text)
                                                .font(theme::ui_font(theme::BODY))
                                                .color(theme::TEXT_PRIMARY()),
                                        )
                                        .wrap(),
                                    );
                                    if let Some((dot, sub)) =
                                        t.thread.as_ref().and_then(|id| states.get(id))
                                    {
                                        ui.horizontal(|ui| {
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(8.0, 14.0),
                                                Sense::hover(),
                                            );
                                            let c = dot.unwrap_or(theme::TEXT_MUTED());
                                            ui.painter().circle_filled(r.center(), 3.0, c);
                                            small(ui, sub);
                                        });
                                    }
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        let b = |c| Click::Board(c);
                                        let mut pill = |ui: &mut Ui, label, kind, c| {
                                            if soft::pill(ui, label, kind, PillSize::Inline)
                                                .clicked()
                                            {
                                                clicks.push(b(c));
                                            }
                                        };
                                        match col {
                                            Column::ToDo => {
                                                pill(
                                                    ui,
                                                    "Start",
                                                    PillKind::Primary,
                                                    BoardClick::StartTodo(t.id, None),
                                                );
                                                pill(
                                                    ui,
                                                    "Done",
                                                    PillKind::Ghost,
                                                    BoardClick::TodoDone(t.id),
                                                );
                                            }
                                            Column::Done => {
                                                pill(
                                                    ui,
                                                    "Reopen",
                                                    PillKind::Ghost,
                                                    BoardClick::TodoDone(t.id),
                                                );
                                            }
                                            _ => {
                                                pill(
                                                    ui,
                                                    "Open",
                                                    PillKind::Outlined,
                                                    BoardClick::OpenTodo(t.id),
                                                );
                                                pill(
                                                    ui,
                                                    "Done",
                                                    PillKind::Ghost,
                                                    BoardClick::TodoDone(t.id),
                                                );
                                            }
                                        }
                                        pill(
                                            ui,
                                            "Delete",
                                            PillKind::Ghost,
                                            BoardClick::DeleteTodo(t.id),
                                        );
                                        if col == Column::ToDo && agents.len() > 1 {
                                            let with = soft::pill(
                                                ui,
                                                "Start with…",
                                                PillKind::Ghost,
                                                PillSize::Inline,
                                            );
                                            egui::Popup::menu(&with).show(|ui| {
                                                for (id, name) in &agents {
                                                    if ui.button(name).clicked() {
                                                        clicks.push(Click::Board(
                                                            BoardClick::StartTodo(
                                                                t.id,
                                                                Some(id.clone()),
                                                            ),
                                                        ));
                                                    }
                                                }
                                            });
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                            }
                        }
                    });
                });
        });
    }

    /// Automations (ADR 0025): a prompt sent to an agent on a schedule, in a new thread
    /// each time or in one thread that builds on the runs before.
    pub(super) fn automations_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("agent-automations")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    heading(ui, "Automations");
                    small(
                        ui,
                        "A prompt sent to an agent on a schedule. They run while Atoma Code is \
                         open on this folder; a run that asks permission waits in the Inbox.",
                    );
                    ui.add_space(10.0);
                    let agents: Vec<(String, String)> = self
                        .agents
                        .list
                        .iter()
                        .map(|a| (a.id.clone(), a.name.clone()))
                        .collect();
                    let current = self.current.clone();
                    tile(ui, |ui| {
                        let f = &mut self.auto_form;
                        ui.label(RichText::new("Name").font(theme::ui_font(theme::SMALL)));
                        let e = ui.add(
                            TextEdit::singleline(&mut f.name)
                                .hint_text("e.g. Morning review")
                                .desired_width(f32::INFINITY),
                        );
                        paint::name_input(&e, "The automation's name");
                        ui.label(RichText::new("Prompt").font(theme::ui_font(theme::SMALL)));
                        let e = ui.add(
                            TextEdit::multiline(&mut f.prompt)
                                .hint_text(
                                    "e.g. Look over yesterday's commits and list what needs tests",
                                )
                                .desired_rows(3)
                                .desired_width(f32::INFINITY),
                        );
                        paint::name_input(&e, "The automation's prompt");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.daily, false, "Every");
                            ui.radio_value(&mut f.daily, true, "Daily at");
                            let hint = if f.daily { "09:00" } else { "60" };
                            if f.when.is_empty() {
                                f.when = hint.to_owned();
                            }
                            let e = ui.add(
                                TextEdit::singleline(&mut f.when)
                                    .hint_text(hint)
                                    .desired_width(60.0),
                            );
                            paint::name_input(&e, "When it runs");
                            if !f.daily {
                                ui.label("minutes");
                            }
                        });
                        ui.checkbox(&mut f.same_thread, "Each run continues the same thread");
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Agent").font(theme::ui_font(theme::SMALL)));
                            let id = if f.agent.is_empty() {
                                current.clone()
                            } else {
                                f.agent.clone()
                            };
                            let name = agents
                                .iter()
                                .find(|(a, _)| *a == id)
                                .map_or(id.clone(), |(_, n)| n.clone());
                            egui::ComboBox::from_id_salt("auto-agent")
                                .selected_text(name)
                                .show_ui(ui, |ui| {
                                    for (a, n) in &agents {
                                        ui.selectable_value(&mut f.agent, a.clone(), n);
                                    }
                                });
                        });
                        let ready = !f.name.trim().is_empty() && !f.prompt.trim().is_empty();
                        ui.horizontal(|ui| {
                            let kind = if ready {
                                PillKind::Primary
                            } else {
                                PillKind::Disabled
                            };
                            if soft::pill(ui, "Add automation", kind, PillSize::Inline)
                                .on_hover_text("It needs a name and a prompt")
                                .clicked()
                                && ready
                            {
                                clicks.push(Click::Board(BoardClick::AddAutomation));
                            }
                        });
                    });
                    ui.add_space(12.0);
                    if self.board.automations.is_empty() {
                        small(ui, "No automations in this folder yet.");
                    }
                    for a in self.board.automations.clone() {
                        tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                let dot = if a.enabled {
                                    theme::ACCENT()
                                } else {
                                    theme::TEXT_MUTED()
                                };
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.0, dot);
                                heading(ui, &a.name);
                                let last = a.last_run.filter(|_| a.thread.is_some()).map_or_else(
                                    || "not run yet".to_owned(),
                                    |t| format!("ran {}", ago(t)),
                                );
                                small(
                                    ui,
                                    &format!("{} · {} · {last}", self.name(&a.agent), a.when()),
                                );
                            });
                            small(ui, &a.prompt);
                            ui.horizontal(|ui| {
                                let mut pill = |ui: &mut Ui, label: &str, kind, c| {
                                    if soft::pill(ui, label, kind, PillSize::Inline).clicked() {
                                        clicks.push(Click::Board(c));
                                    }
                                };
                                pill(ui, "Run now", PillKind::Outlined, BoardClick::RunNow(a.id));
                                let toggle = if a.enabled { "Pause" } else { "Resume" };
                                pill(
                                    ui,
                                    toggle,
                                    PillKind::Ghost,
                                    BoardClick::ToggleAutomation(a.id),
                                );
                                if a.thread.is_some() {
                                    pill(
                                        ui,
                                        "Open last run",
                                        PillKind::Ghost,
                                        BoardClick::OpenAutomation(a.id),
                                    );
                                }
                                pill(
                                    ui,
                                    "Delete",
                                    PillKind::Ghost,
                                    BoardClick::DeleteAutomation(a.id),
                                );
                            });
                        });
                        ui.add_space(6.0);
                    }
                });
        });
    }
}

/// Unified diff rows with the 1-based line each has in the new text (a removed line
/// gets the line it was at): what a review comment points to.
pub(super) fn numbered(rows: &[(char, String)]) -> Vec<(char, String, usize)> {
    let mut line = 1;
    rows.iter()
        .map(|(k, t)| {
            if *k == '@' {
                // `@@ -a,b +c,d @@`: the new text's lines start at c.
                line = t
                    .split_whitespace()
                    .find_map(|w| w.strip_prefix('+'))
                    .and_then(|w| w.split(',').next())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(line);
                return (*k, t.clone(), line);
            }
            let at = line;
            if *k != '-' {
                line += 1;
            }
            (*k, t.clone(), at)
        })
        .collect()
}

impl AgentPanel {
    /// The Code column's Diff (ADR 0025): the picked file against its text before the
    /// thread's last turn on it, or before its first. A click on a line writes a review
    /// comment; the comments go with the next message.
    pub(super) fn diff_pane(&mut self, ui: &mut Ui, editors: &Editors, clicks: &mut Vec<Click>) {
        let Some(path) = self.pane_path().map(Path::to_path_buf) else {
            centered(ui, "Pick a file to see its diff.", None);
            return;
        };
        let items: &[Item] = self.session.as_ref().map_or(&[], |s| &s.thread.items);
        let want = crate::thread::path_key(&path);
        let mut changes = items.iter().filter_map(|i| match i {
            Item::Changes { files, .. } => files
                .iter()
                .find(|f| crate::thread::path_key(&f.path) == want && !f.rejected),
            _ => None,
        });
        let (first, last) = (changes.clone().next(), changes.next_back());
        // Where the last turn's change is, for Undo this part (ADR 0029).
        let undo_at: Option<(usize, usize)> = if self.diff_all {
            None
        } else {
            items.iter().enumerate().rev().find_map(|(i, it)| match it {
                Item::Changes { files, .. } => files
                    .iter()
                    .position(|f| crate::thread::path_key(&f.path) == want && !f.rejected)
                    .filter(|&fi| {
                        let f = &files[fi];
                        f.is_own()
                            && !f.deleted
                            && f.before.is_some()
                            && current_text(editors, &path).as_deref() == Some(f.after.as_str())
                    })
                    .map(|fi| (i, fi)),
                _ => None,
            })
        };
        let Some(last) = last else {
            centered(ui, "This thread didn't change this file.", None);
            return;
        };
        let (before, after) = if self.diff_all {
            let now = current_text(editors, &path).unwrap_or_default();
            (
                first.and_then(|f| f.before.clone()).unwrap_or_default(),
                now,
            )
        } else {
            (last.before.clone().unwrap_or_default(), last.after.clone())
        };
        let key = (path.clone(), self.diff_all, before.len(), after.len());
        let rows = match &self.view.pane_diff {
            Some((k, rows)) if *k == key => rows.clone(),
            _ => {
                let rows = Arc::new(numbered(&crate::diff::unified(&before, &after, 3)));
                self.view.pane_diff = Some((key, rows.clone()));
                rows
            }
        };
        if rows.is_empty() {
            centered(ui, "No difference.", None);
            return;
        }
        ScrollArea::both()
            .id_salt("agent-pane-diff")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let w = ui.available_width().max(200.0);
                let mut hunk = 0usize;
                for (k, (kind, text, line)) in rows.iter().enumerate() {
                    let (fill, colour, prefix) = match kind {
                        '+' => (theme::ACCENT_WASH(), theme::TEXT_CODE(), "+"),
                        '-' => (theme::ERROR_WASH(), theme::TEXT_CODE(), "-"),
                        '@' => (Color32::TRANSPARENT, theme::TEXT_MUTED(), ""),
                        _ => (Color32::TRANSPARENT, theme::TEXT_SECONDARY(), " "),
                    };
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::click());
                    if fill != Color32::TRANSPARENT {
                        ui.painter().rect_filled(r, 0.0, fill);
                    }
                    if resp.hovered() && *kind != '@' {
                        ui.painter().rect_filled(r, 0.0, theme::BG_RAISED());
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let num = if *kind == '@' || *kind == '-' {
                        String::new()
                    } else {
                        line.to_string()
                    };
                    let shown = if *kind == '@' {
                        format!("      {}", hunk_words(text))
                    } else {
                        format!("{num:>5} {prefix}{text}")
                    };
                    let g = one_line(ui, &shown, theme::mono(12.0), colour, w - 8.0);
                    ui.painter().galley(
                        pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0),
                        g,
                        colour,
                    );
                    if *kind == '@' {
                        if let Some((item, file)) = undo_at {
                            let job = soft::job("Undo this part", theme::ERROR());
                            let label = ui.fonts_mut(|f| f.layout_job(job));
                            let b = Rect::from_min_size(
                                pos2(r.right() - label.size().x - 16.0, r.top() + 1.0),
                                vec2(label.size().x + 8.0, 16.0),
                            );
                            let undo = ui
                                .interact(
                                    b,
                                    Id::unique(("pane-undo-part", item, file, hunk)),
                                    Sense::click(),
                                )
                                .on_hover_text("Put these lines back as they were before the turn");
                            paint::named(&undo, egui::Role::Button, "Undo this part", true);
                            if undo.hovered() {
                                ui.painter().rect_filled(b, soft::R, theme::ERROR_WASH());
                            }
                            ui.painter()
                                .galley(b.min + vec2(4.0, 0.0), label, theme::ERROR());
                            if undo.clicked() {
                                clicks.push(Click::RejectHunk(item, file, hunk));
                            }
                        }
                        hunk += 1;
                    }
                    let comment = self
                        .comments
                        .iter()
                        .find(|(p, l, _, _)| *p == path && l == line)
                        .map(|(_, _, c, _)| c.clone());
                    let commented = comment.is_some();
                    if commented && *kind != '@' {
                        ui.painter().circle_filled(
                            pos2(r.right() - 8.0, r.center().y),
                            3.0,
                            theme::WARN(),
                        );
                    }
                    let hint = match &comment {
                        Some(c) => format!("Your comment: {c}\nClick to edit it"),
                        None => "Click to comment on this line for the agent".to_owned(),
                    };
                    if resp.on_hover_text(hint).clicked() && *kind != '@' {
                        clicks.push(Click::Comment(path.clone(), *line));
                    }
                    // The comment box under the line it is about.
                    let here = self
                        .commenting
                        .as_ref()
                        .is_some_and(|(p, l, _)| *p == path && l == line)
                        && rows.get(k + 1).is_none_or(|n| n.2 != *line || n.0 == '@');
                    if here && let Some((_, _, text)) = &mut self.commenting {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            let edit = ui.add(
                                TextEdit::singleline(text)
                                    .hint_text(format!("A comment on line {line}"))
                                    .desired_width((w - 160.0).max(80.0)),
                            );
                            paint::name_input(&edit, "A review comment");
                            if !edit.has_focus() && !edit.lost_focus() {
                                edit.request_focus();
                            }
                            let enter =
                                edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if soft::pill(ui, "Add", PillKind::Primary, PillSize::Inline).clicked()
                                || enter
                            {
                                clicks.push(Click::AddComment);
                            }
                            if soft::pill(ui, "Cancel", PillKind::Ghost, PillSize::Inline).clicked()
                            {
                                clicks.push(Click::CancelComment);
                            }
                        });
                        ui.add_space(4.0);
                    }
                }
            });
    }
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    #[test]
    fn diff_rows_know_their_new_line() {
        let rows = crate::diff::unified("a\nb\nc\nd\n", "a\nb\nX\nd\ne\n", 1);
        let got: Vec<(char, usize)> = numbered(&rows).iter().map(|(k, _, l)| (*k, *l)).collect();
        // Two hunks: b is line 2, c removed at 3, X added at 3, d at 4; then e at 5.
        assert_eq!(
            got,
            vec![
                ('@', 2),
                (' ', 2),
                ('-', 3),
                ('+', 3),
                (' ', 4),
                ('@', 5),
                ('+', 5)
            ]
        );
    }
}
