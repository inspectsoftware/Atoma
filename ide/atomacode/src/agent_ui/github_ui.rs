//! The GitHub page (ADR 0026, after Claude Code+'s code review tab): the folder's open
//! pull requests and issues through `gh`, sent to an agent, and CI auto-fix.

use super::*;
use crate::github::{self, Verdict};

/// How often the page reads GitHub again while an auto-fix is on.
const AUTOFIX_EVERY: Duration = Duration::from_secs(120);

impl AgentPanel {
    /// Starts a read of GitHub unless one is running.
    pub(super) fn gh_refresh(&mut self, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        if self.gh_rx.is_some() {
            return;
        }
        if !self.trusted {
            out.push(PanelEvent::Status(
                "Trust this folder to read GitHub: gh runs git.".into(),
                false,
            ));
            out.push(PanelEvent::AskTrust);
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.gh_rx = Some(github::refresh(folder, Some(ctx.clone())));
        self.gh_at = Some(Instant::now());
    }

    /// Takes in a finished read, and starts the auto-fixes it calls for.
    pub(super) fn gh_poll(&mut self, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        let wants = !self.board.autofix.is_empty();
        if wants
            && self.trusted
            && self.gh_rx.is_none()
            && self.gh_at.is_none_or(|t| t.elapsed() >= AUTOFIX_EVERY)
        {
            self.gh_refresh(ctx, out);
        }
        let Some(rx) = &self.gh_rx else { return };
        let Ok(r) = rx.try_recv() else { return };
        self.gh_rx = None;
        match r {
            Ok(inbox) => {
                self.gh_error = None;
                self.autofix(&inbox, ctx, out);
                self.gh = Some(inbox);
            }
            Err(e) => self.gh_error = Some(e),
        }
    }

    /// A pull request with auto-fix on whose checks failed at a commit not tried yet gets
    /// a thread to fix it.
    fn autofix(&mut self, inbox: &github::Inbox, ctx: &egui::Context, out: &mut Vec<PanelEvent>) {
        let (Some(folder), Some(dir)) = (self.folder.clone(), self.threads_dir()) else {
            return;
        };
        let mut changed = false;
        for p in &inbox.pulls {
            let Some(f) = self.board.autofix.iter().position(|a| a.number == p.number) else {
                continue;
            };
            if p.verdict() != Some(Verdict::Fail) || self.board.autofix[f].tried == p.head_ref_oid {
                continue;
            }
            let mut t = Thread::new(&self.current, &folder, Some(&dir));
            t.edit_meta(|m| m.title = format!("Fix CI on #{}", p.number));
            let mut s = Session::new(t);
            match self.start_session(&mut s, ctx) {
                Ok(_) => {
                    s.prompt_with(&github::fix_prompt(p), None, Vec::new());
                    self.parked.push(Parked {
                        session: s,
                        view: View {
                            root: folder.clone(),
                            ..View::default()
                        },
                        attention: None,
                    });
                    out.push(PanelEvent::Status(
                        format!("CI failed on #{}: an agent is fixing it", p.number),
                        false,
                    ));
                }
                Err(e) => out.push(PanelEvent::Status(
                    format!(
                        "Couldn't start the CI fix for #{}: {}",
                        p.number,
                        work::why(&e)
                    ),
                    true,
                )),
            }
            self.board.autofix[f].tried = p.head_ref_oid.clone();
            changed = true;
        }
        if changed && let Err(e) = self.board.save(&dir) {
            out.push(PanelEvent::Status(e, true));
        }
    }

    pub(super) fn github_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("agent-github")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("GitHub")
                                .font(theme::semibold(theme::BODY))
                                .color(theme::TEXT_PRIMARY()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let label = if self.gh_rx.is_some() { "Reading…" } else { "Refresh" };
                            if soft::pill(ui, label, PillKind::Outlined, PillSize::Inline).clicked() {
                                clicks.push(Click::GhRefresh);
                            }
                        });
                    });
                    muted(
                        ui,
                        "This folder's open pull requests and issues, through your own GitHub \
                         CLI (gh). Auto-fix gives a pull request's failing checks to an agent \
                         while Atoma Code is open.",
                    );
                    if let Some(e) = &self.gh_error {
                        ui.add_space(6.0);
                        error_row(ui, e);
                    }
                    let Some(inbox) = self.gh.clone() else {
                        ui.add_space(12.0);
                        muted(ui, "Not read yet: Refresh.");
                        return;
                    };
                    ui.add_space(12.0);
                    soft::micro_label(ui, &format!("Pull requests · {}", inbox.pulls.len()), theme::TEXT_MUTED());
                    ui.add_space(6.0);
                    for p in &inbox.pulls {
                        let auto = self.board.autofix.iter().any(|a| a.number == p.number);
                        gh_tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (colour, word) = match p.verdict() {
                                    Some(Verdict::Pass) => (theme::ACCENT(), "checks pass"),
                                    Some(Verdict::Fail) => (theme::ERROR(), "checks fail"),
                                    Some(Verdict::Pending) => (theme::WARN(), "checks running"),
                                    None => (theme::TEXT_MUTED(), "no checks"),
                                };
                                let (r, _) = ui.allocate_exact_size(vec2(8.0, 18.0), Sense::hover());
                                ui.painter().circle_filled(r.center(), 3.5, colour);
                                ui.label(
                                    RichText::new(format!("#{} {}", p.number, p.title))
                                        .font(theme::ui_font(theme::BODY))
                                        .color(theme::TEXT_PRIMARY()),
                                );
                                let draft = if p.is_draft { " · draft" } else { "" };
                                muted(ui, &format!("{} · {} · {word}{draft}", p.author.login, p.head_ref_name));
                            });
                            let failing: Vec<&str> = p
                                .status_check_rollup
                                .iter()
                                .filter(|c| c.verdict() == Verdict::Fail)
                                .map(github::Check::label)
                                .collect();
                            if !failing.is_empty() {
                                muted(ui, &format!("Failing: {}", failing.join(", ")));
                            }
                            ui.horizontal(|ui| {
                                if soft::pill(ui, "Send to agent", PillKind::Outlined, PillSize::Inline)
                                    .on_hover_text("A new thread with a review request in its message box: pick the model, then send")
                                    .clicked()
                                {
                                    clicks.push(Click::GhSend(review_prompt(p), false));
                                }
                                if soft::pill(ui, "Ask", PillKind::Ghost, PillSize::Inline)
                                    .on_hover_text("A new thread with it in the composer, to ask your own question")
                                    .clicked()
                                {
                                    clicks.push(Click::GhSend(format!("About pull request #{} “{}” ({}): ", p.number, p.title, p.url), false));
                                }
                                let (label, kind) = if auto {
                                    ("Auto-fix CI: on", PillKind::Outlined)
                                } else {
                                    ("Auto-fix CI: off", PillKind::Ghost)
                                };
                                if soft::pill(ui, label, kind, PillSize::Inline)
                                    .on_hover_text("When its checks fail on a new commit, an agent gets the failure to fix and push")
                                    .clicked()
                                {
                                    clicks.push(Click::GhAutofix(p.number));
                                }
                                if soft::pill(ui, "Open on GitHub", PillKind::Ghost, PillSize::Inline).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(&p.url));
                                }
                            });
                        });
                    }
                    ui.add_space(12.0);
                    soft::micro_label(ui, &format!("Issues · {}", inbox.issues.len()), theme::TEXT_MUTED());
                    ui.add_space(6.0);
                    for i in &inbox.issues {
                        gh_tile(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("#{} {}", i.number, i.title))
                                        .font(theme::ui_font(theme::BODY))
                                        .color(theme::TEXT_PRIMARY()),
                                );
                                muted(ui, &i.author.login);
                            });
                            ui.horizontal(|ui| {
                                if soft::pill(ui, "Send to agent", PillKind::Outlined, PillSize::Inline)
                                    .on_hover_text("A new thread with the task in its message box: pick the model, then send")
                                    .clicked()
                                {
                                    clicks.push(Click::GhSend(
                                        format!(
                                            "Work on issue #{} “{}” ({}). Read it with `gh issue view {}`, then fix it.",
                                            i.number, i.title, i.url, i.number
                                        ),
                                        false,
                                    ));
                                }
                                if soft::pill(ui, "Ask", PillKind::Ghost, PillSize::Inline).clicked() {
                                    clicks.push(Click::GhSend(format!("About issue #{} “{}” ({}): ", i.number, i.title, i.url), false));
                                }
                                if soft::pill(ui, "Open on GitHub", PillKind::Ghost, PillSize::Inline).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(&i.url));
                                }
                            });
                        });
                    }
                });
        });
    }
}

fn review_prompt(p: &github::Pull) -> String {
    format!(
        "Review pull request #{} “{}” ({}). Read it with `gh pr view {}` and `gh pr diff {}`, \
         and tell me what you would change and why.",
        p.number, p.title, p.url, p.number, p.number
    )
}

fn gh_tile(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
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
