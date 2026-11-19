//! The agent window's terminal (ADR 0026, after Claude Code+): a shell per thread, in the
//! folder the thread's agent works in (its worktree, if it has one). Its last lines can go
//! with the next message.

use super::*;
use crate::terminal::{TermAction, Terminal};

impl AgentPanel {
    /// `[terminal] shell` from the settings; `None` uses the default shell.
    pub fn set_shell(&mut self, shell: Option<crate::terminal::ShellSpec>) {
        self.shell = shell;
    }

    /// The shown thread's id and work folder, or the folder with no thread.
    fn term_key(&self) -> Option<(String, PathBuf)> {
        match &self.session {
            Some(s) => Some((
                s.thread.meta.id.clone(),
                s.thread.meta.work_folder().to_path_buf(),
            )),
            None => self.folder.clone().map(|f| (String::new(), f)),
        }
    }

    /// Takes in what every thread's shell wrote.
    pub(super) fn poll_terms(&mut self) {
        for t in self.terms.values_mut() {
            t.poll();
        }
        self.terms.retain(|_, t| !t.ended());
    }

    /// The terminal strip at the bottom of the window, while it is open.
    pub(super) fn terminal_panel(
        &mut self,
        ui: &mut Ui,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        if !self.term_open {
            return;
        }
        let Some((key, cwd)) = self.term_key() else {
            return;
        };
        egui::Panel::bottom("agent-terminal")
            .resizable(true)
            .default_size(240.0)
            .size_range(120.0..=600.0)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(theme::BG_CODE()))
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(
                    r.x_range(),
                    r.top() + 0.5,
                    Stroke::new(1.0, theme::LINE_HAIRLINE()),
                );
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), 30.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add_space(12.0);
                        paint::micro_label(ui, "Terminal", theme::TEXT_MUTED());
                        ui.add(
                            Label::new(
                                RichText::new(cwd.display().to_string())
                                    .font(theme::ui_font(theme::CAPTION))
                                    .color(theme::TEXT_MUTED()),
                            )
                            .truncate(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(12.0);
                            if paint::pill(ui, "Close", PillKind::Ghost, PillSize::Inline)
                                .on_hover_text("Hide the terminal; its shell keeps running")
                                .clicked()
                            {
                                clicks.push(Click::ToggleTerminal);
                            }
                            if paint::pill(ui, "Restart", PillKind::Ghost, PillSize::Inline)
                                .clicked()
                            {
                                clicks.push(Click::RestartTerminal);
                            }
                            if paint::pill(ui, "Send output", PillKind::Outlined, PillSize::Inline)
                                .on_hover_text(
                                    "The terminal's last 200 lines go with the next message",
                                )
                                .clicked()
                            {
                                clicks.push(Click::SendTermOutput);
                            }
                        });
                    },
                );
                if !self.terms.contains_key(&key) {
                    let shell = match &self.shell {
                        Some(s) => Ok(s.clone()),
                        None => crate::terminal::default_shell(),
                    };
                    let started = shell.and_then(|sh| {
                        Terminal::start(
                            &sh,
                            Some(&cwd),
                            Some(ui.ctx().clone()),
                            Id::unique(("agent-terminal", &key)),
                        )
                    });
                    match started {
                        Ok(mut t) => {
                            t.request_focus();
                            self.terms.insert(key.clone(), t);
                        }
                        Err(e) => {
                            out.push(PanelEvent::Status(
                                format!("Couldn't start a terminal: {e}"),
                                true,
                            ));
                            self.term_open = false;
                            return;
                        }
                    }
                }
                let rect = ui.available_rect_before_wrap();
                if let Some(t) = self.terms.get_mut(&key) {
                    match t.ui(ui, rect) {
                        Some(TermAction::Status(text, error)) => {
                            out.push(PanelEvent::Status(text, error))
                        }
                        Some(TermAction::Open(path, line, _)) => {
                            clicks.push(Click::Jump(path, line));
                        }
                        Some(TermAction::Find(..)) | None => {}
                    }
                }
            });
    }

    pub(super) fn term_click(&mut self, c: &Click, out: &mut Vec<PanelEvent>) {
        let key = self.term_key().map(|(k, _)| k).unwrap_or_default();
        match c {
            Click::ToggleTerminal => self.term_open = !self.term_open,
            Click::RestartTerminal => {
                self.terms.remove(&key);
            }
            Click::SendTermOutput => match self.terms.get(&key) {
                Some(t) => {
                    // The last 200 lines, scrollback included.
                    let all = t.all_text();
                    let lines: Vec<&str> = all.trim_end().lines().collect();
                    let text = lines[lines.len().saturating_sub(200)..].join(
                        "
",
                    );
                    if text.is_empty() {
                        out.push(PanelEvent::Status("The terminal is empty".into(), false));
                    } else {
                        self.term_text = Some(text);
                        self.focus = true;
                    }
                }
                None => out.push(PanelEvent::Status("Open the terminal first".into(), false)),
            },
            _ => {}
        }
    }
}
