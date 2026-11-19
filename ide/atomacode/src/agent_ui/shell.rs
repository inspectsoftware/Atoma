//! The agent window's frame (ADR 0027): the icon rail, the Threads column, the bar over the
//! conversation, the Environment card, and the notice.

use super::soft::{Icon, Lead};
use super::*;

/// The widest the conversation and the composer get; wider windows centre them.
const COLUMN: f32 = 760.0;
/// Earlier threads listed before `Show more`.
const EARLIER: usize = 8;
/// How often the Environment card reads the branch again.
const BRANCH_EVERY: Duration = Duration::from_secs(3);

/// The space left and right of the conversation's column in a pane `width` wide.
pub(super) fn column_side(width: f32) -> f32 {
    ((width - COLUMN) / 2.0).max(16.0)
}

/// A frame that puts a strip over the conversation in the conversation's column. A margin
/// holds 127 points, so two carry it: past 254 a strip starts left of the column.
pub(super) fn column_frame(width: f32) -> Frame {
    let side = column_side(width);
    let outer = side.min(127.0);
    let inner = (side - outer).min(127.0);
    Frame::NONE
        .outer_margin(Margin::symmetric(outer as i8, 0))
        .inner_margin(Margin::symmetric(inner as i8, 0))
}

/// The branch checked out in `dir` or a folder above it, read from `.git` without running
/// git (so an untrusted folder is as safe as a trusted one): its name, or a commit's start.
fn branch_of(dir: &Path) -> Option<String> {
    let git = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|g| g.exists())?;
    let git = if git.is_file() {
        // A worktree: `.git` is a file naming its real folder.
        let text = std::fs::read_to_string(&git).ok()?;
        let to = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
        if to.is_absolute() {
            to
        } else {
            git.parent()?.join(to)
        }
    } else {
        git
    };
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: refs/heads/") {
        Some(name) => name.to_owned(),
        None => head.chars().take(7).collect(),
    })
}

/// A group's label in the Threads column or the Environment card.
fn group(ui: &mut Ui, text: &str) {
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(18.0);
        soft::micro_label(ui, text, theme::TEXT_MUTED());
    });
    ui.add_space(4.0);
}

impl AgentPanel {
    /// The rail at the window's left edge: Atoma Code's mark, then a button per page.
    pub(super) fn rail(&self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let n = self.needs_you();
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint::paint_mark(ui, mark);
            ui.add_space(10.0);
            let inbox = match n {
                0 => "Inbox".to_owned(),
                1 => "Inbox: 1 thread needs you".to_owned(),
                n => format!("Inbox: {n} threads need you"),
            };
            for (i, (page, icon, name)) in [
                (
                    Page::Chat,
                    Icon::Threads,
                    "Threads (Ctrl+1; again, or Ctrl+B, folds the list)",
                ),
                (Page::Inbox, Icon::Inbox, inbox.as_str()),
                (Page::Board, Icon::Board, "Board"),
                (Page::Automations, Icon::Clock, "Automations"),
                (Page::GitHub, Icon::Branch, "GitHub"),
                (Page::Usage, Icon::Bars, "Usage"),
                (Page::Folders, Icon::Folder, "All folders"),
                (Page::Remote, Icon::Remote, "Remote access"),
            ]
            .into_iter()
            .enumerate()
            {
                if i == 4 {
                    ui.add_space(10.0);
                }
                let b = soft::icon_button(ui, icon, name, self.page == page);
                if page == Page::Inbox && n > 0 {
                    ui.painter().circle_filled(
                        b.rect.right_top() + vec2(-6.0, 6.0),
                        3.0,
                        theme::WARN(),
                    );
                }
                if b.clicked() {
                    clicks.push(if page == Page::Chat && self.page == Page::Chat {
                        Click::FoldThreads
                    } else {
                        Click::Page(page)
                    });
                }
            }
        });
    }

    /// The Threads column (ADR 0022 decision 3, ADR 0025, ADR 0027): the folder's name, `New
    /// thread`, a search, then the folder's threads: pinned first, then the live ones by how
    /// much they need you, then the earlier ones. Side chats list under their thread. A
    /// row's menu renames, pins, archives, snoozes, shows it side by side and deletes it.
    pub(super) fn tasks(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let has_folder = self.folder.is_some();
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(10.0);
        let search_id = Id::unique("agent-thread-search");
        let row = Layout::left_to_right(Align::Center);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), row, |ui| {
            ui.add_space(18.0);
            let name = self
                .folder
                .as_deref()
                .map_or_else(|| "Atoma Code".to_owned(), file_name);
            let w = (ui.available_width() - 48.0).max(20.0);
            ui.allocate_ui(vec2(w, 24.0), |ui| {
                let label = Label::new(
                    RichText::new(name)
                        .font(theme::semibold(15.0))
                        .color(theme::TEXT_PRIMARY()),
                )
                .truncate();
                let path = self.folder.as_ref().map(|f| f.display().to_string());
                let resp = ui.add(label);
                if let Some(path) = path {
                    resp.on_hover_text(path);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                let open = self.search_open || !self.search.is_empty();
                if soft::icon_button(ui, Icon::Search, "Search threads (Ctrl+K)", open).clicked() {
                    self.search_open = !open;
                    if open {
                        self.search.clear();
                    } else {
                        ui.memory_mut(|m| m.request_focus(search_id));
                    }
                }
            });
        });
        ui.add_space(6.0);
        if soft::row(ui, Lead::Icon(Icon::Compose), "New thread", "", false, 0.0)
            .on_hover_text("Pick an agent under the message box, then say what it should do")
            .clicked()
            && has_folder
        {
            clicks.push(Click::NewThread(self.current.clone()));
        }
        if self.search_open || !self.search.is_empty() {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                Frame::NONE
                    .fill(theme::BG_TRACK())
                    .corner_radius(soft::R as u8)
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        let edit = ui.add(
                            TextEdit::singleline(&mut self.search)
                                .id(search_id)
                                .frame(Frame::NONE)
                                .hint_text("Search threads")
                                .font(theme::ui_font(theme::SMALL))
                                .desired_width(ui.available_width() - 18.0),
                        );
                        paint::name_input(&edit, "Search threads");
                        let (enter, esc) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                        if edit.lost_focus() && esc {
                            self.search.clear();
                            self.search_open = false;
                        } else if edit.lost_focus() && enter {
                            self.search_enter = true;
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 12.0);
                self.resume_strip(ui, clicks);
            });
        });
        let rows = self.task_rows();
        let archived = rows.iter().filter(|r| r.meta.archived).count();
        let query = self.search.trim().to_lowercase();
        // Two letters or more also look inside the threads (ADR 0026).
        let inside = if query.chars().count() >= 2 {
            self.text_matches(&query)
        } else {
            HashSet::new()
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let snoozed = rows
            .iter()
            .filter(|r| r.meta.snooze_until.is_some_and(|t| t > now))
            .count();
        let enter = std::mem::take(&mut self.search_enter);
        let shown: Vec<&TaskRow> = rows
            .iter()
            .filter(|r| self.show_archived || !r.meta.archived || r.selected)
            .filter(|r| {
                r.selected || !query.is_empty() || r.meta.snooze_until.is_none_or(|t| t <= now)
            })
            .filter(|r| {
                query.is_empty()
                    || r.title.to_lowercase().contains(&query)
                    || r.sub.to_lowercase().contains(&query)
                    || inside.contains(&r.id)
            })
            .collect();
        // Enter in the search opens the first thread found.
        if enter
            && !query.is_empty()
            && let Some(c) = shown.iter().find_map(|r| r.click.clone())
        {
            clicks.push(c);
        }
        let earlier_all = shown
            .iter()
            .filter(|r| r.rank == 5 && !r.meta.pinned)
            .count();
        let cap = if self.more_threads || !query.is_empty() {
            usize::MAX
        } else {
            EARLIER
        };
        ScrollArea::vertical()
            .id_salt("agent-tasks")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let (mut pinned, mut threads, mut earlier) = (false, false, 0usize);
                for r in &shown {
                    let old = r.rank == 5 && !r.meta.pinned;
                    let nested = (r.meta.side || r.meta.worker) && r.meta.parent.is_some();
                    if r.meta.pinned && !pinned {
                        pinned = true;
                        group(ui, "Pinned");
                    } else if old && earlier == 0 {
                        group(ui, "Earlier");
                    } else if !r.meta.pinned && !old && !threads && !nested {
                        threads = true;
                        group(ui, "Threads");
                    }
                    if old {
                        earlier += 1;
                        if earlier > cap && !r.selected {
                            continue;
                        }
                    }
                    if let Some((at, text)) = &mut self.renaming
                        && r.path.as_ref() == Some(at)
                    {
                        let id = Id::unique(("rename-thread", &r.id));
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            let edit = ui.add(
                                TextEdit::singleline(text)
                                    .id(id)
                                    .font(theme::ui_font(theme::BODY))
                                    .desired_width(ui.available_width() - 18.0),
                            );
                            paint::name_input(&edit, "The thread's name");
                            let (enter, esc) = ui
                                .input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                            if esc {
                                clicks.push(Click::CancelRename);
                            } else if enter || edit.lost_focus() {
                                clicks.push(Click::CommitRename);
                            } else if !edit.has_focus() {
                                edit.request_focus();
                            }
                        });
                        ui.add_space(4.0);
                        continue;
                    }
                    // The state, or how long ago: what follows the agent's name.
                    let word = r.sub.rsplit(" · ").next().unwrap_or_default();
                    let word = if word == "Idle" { "" } else { word };
                    let lead = r.dot.map_or(Lead::Ring, Lead::Dot);
                    let indent = if nested { 14.0 } else { 0.0 };
                    let resp = soft::row(ui, lead, &r.title, word, r.selected, indent)
                        .on_hover_text(format!("{}\n{}", r.title, r.sub));
                    if resp.clicked()
                        && let Some(c) = &r.click
                    {
                        clicks.push(c.clone());
                    }
                    if let Some(i) = r.parked
                        && ui.rect_contains_pointer(resp.rect)
                    {
                        let b = Rect::from_center_size(
                            pos2(resp.rect.right() - 26.0, resp.rect.center().y),
                            vec2(24.0, 24.0),
                        );
                        let split = self.split.as_deref() == Some(r.id.as_str());
                        let name = if split {
                            "Close side by side"
                        } else {
                            "Show side by side"
                        };
                        let side =
                            ui.interact(b, Id::unique(("side-by-side", &r.id)), Sense::click());
                        paint::named(&side, egui::Role::Button, name, true);
                        let p = ui.painter();
                        p.rect_filled(b, soft::R, theme::BG_PILL());
                        soft::icon(p, b.center(), Icon::Panel, theme::TEXT_PRIMARY());
                        if side.on_hover_text(name).clicked() {
                            clicks.push(if split {
                                Click::Unsplit
                            } else {
                                Click::Split(i)
                            });
                        }
                    }
                    let Some(path) = r.path.clone() else { continue };
                    resp.context_menu(|ui| {
                        if ui.button("Rename…").clicked() {
                            clicks.push(Click::Rename(path.clone(), r.title.clone()));
                        }
                        let pin = if r.meta.pinned { "Unpin" } else { "Pin" };
                        if ui.button(pin).clicked() {
                            clicks.push(Click::Pin(path.clone()));
                        }
                        let archive = if r.meta.archived {
                            "Unarchive"
                        } else {
                            "Archive"
                        };
                        if ui.button(archive).clicked() {
                            clicks.push(Click::Archive(path.clone()));
                        }
                        ui.menu_button("Snooze", |ui| {
                            for (label, minutes) in [
                                ("30 minutes", Some(30)),
                                ("1 hour", Some(60)),
                                ("2 hours", Some(120)),
                                ("Tomorrow at 09:00", None),
                            ] {
                                if ui.button(label).clicked() {
                                    clicks.push(Click::Snooze(path.clone(), minutes));
                                }
                            }
                        });
                        if let Some(i) = r.parked {
                            let split = self.split.as_deref() == Some(r.id.as_str());
                            let label = if split {
                                "Close side by side"
                            } else {
                                "Show side by side"
                            };
                            if ui.button(label).clicked() {
                                clicks.push(if split {
                                    Click::Unsplit
                                } else {
                                    Click::Split(i)
                                });
                            }
                        }
                        ui.separator();
                        let delete = ui
                            .add_enabled(!r.running, egui::Button::new("Delete thread…"))
                            .on_disabled_hover_text("Stop the turn first");
                        if delete.clicked() {
                            clicks.push(Click::DeleteThread(path.clone(), r.title.clone()));
                        }
                    });
                }
                let quiet = |ui: &mut Ui, text: &str| {
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.add(
                            Label::new(
                                RichText::new(text)
                                    .font(theme::ui_font(theme::SMALL))
                                    .color(theme::TEXT_MUTED()),
                            )
                            .sense(Sense::click()),
                        )
                    })
                    .inner
                    .on_hover_cursor(CursorIcon::PointingHand)
                };
                if query.is_empty() && earlier_all > EARLIER {
                    ui.add_space(6.0);
                    let label = if self.more_threads {
                        "Show fewer".to_owned()
                    } else {
                        format!("Show {} more", earlier_all - EARLIER)
                    };
                    if quiet(ui, &label).clicked() {
                        self.more_threads = !self.more_threads;
                    }
                }
                if shown.is_empty() {
                    ui.add_space(20.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        muted(
                            ui,
                            if !has_folder {
                                "Open a folder to give an agent a task."
                            } else if !query.is_empty() {
                                "No thread matches."
                            } else {
                                "No threads in this folder yet."
                            },
                        );
                    });
                }
                if snoozed > 0 {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        let what = if snoozed == 1 { "thread" } else { "threads" };
                        muted(ui, &format!("{snoozed} snoozed {what}: search shows them."));
                    });
                }
                if archived > 0 {
                    ui.add_space(8.0);
                    let label = if self.show_archived {
                        format!("Hide archived ({archived})")
                    } else {
                        format!("Show archived ({archived})")
                    };
                    if quiet(ui, &label).clicked() {
                        clicks.push(Click::ShowArchived);
                    }
                }
                ui.add_space(12.0);
            });
    }

    /// The bar over the conversation: the thread's name, then find, the terminal, the side
    /// panel and the thread's menu.
    pub(super) fn top_bar(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let title = self
            .session
            .as_ref()
            .map(|s| s.thread.meta.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "New thread".into());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.add_space(18.0);
            let w = (ui.available_width() - 140.0).max(20.0);
            ui.allocate_ui(vec2(w, 24.0), |ui| {
                ui.add(
                    Label::new(
                        RichText::new(title)
                            .font(theme::semibold(theme::BODY))
                            .color(theme::TEXT_PRIMARY()),
                    )
                    .truncate(),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                let dots = soft::icon_button(ui, Icon::Dots, "Thread", false);
                self.thread_menu(&dots, clicks);
                let side = self.code_open || self.env_open;
                let name = if side {
                    "Hide the side panel"
                } else {
                    "Show the side panel"
                };
                if soft::icon_button(ui, Icon::Panel, name, side).clicked() {
                    clicks.push(Click::SideToggle);
                }
                let term =
                    soft::icon_button(ui, Icon::Terminal, "Terminal (Ctrl+`)", self.term_open);
                if term.clicked() {
                    clicks.push(Click::ToggleTerminal);
                }
                let find = self.find.is_some();
                if soft::icon_button(ui, Icon::Search, "Find in this thread (Ctrl+F)", find)
                    .clicked()
                {
                    if find {
                        clicks.push(Click::CloseFind);
                    } else {
                        self.find = Some((String::new(), 0));
                        ui.memory_mut(|m| m.request_focus(find_id()));
                    }
                }
            });
        });
    }

    /// The agent under the composer: a click lists the agents (each starts a new thread),
    /// handing this thread to another, a worktree thread and a hub.
    pub(super) fn agent_chip(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let running = self.running();
        let has_folder = self.folder.is_some();
        let id = self.agent_id().to_owned();
        let name = self.name(&id);
        let style = ChipStyle {
            fill: Color32::TRANSPARENT,
            border: Color32::TRANSPARENT,
            text: theme::TEXT_PRIMARY(),
            hover_fill: Some(theme::BG_RAISED()),
        };
        // Spaces leave room for the chevron after the name.
        let chip = soft::chip(
            ui,
            24.0,
            style,
            ChipGlyph::Dot(self.dot(&id)),
            &format!("{name}    "),
            Sense::click(),
            None,
        );
        soft::icon(
            ui.painter(),
            pos2(chip.rect.right() - 13.0, chip.rect.center().y),
            Icon::Chevron,
            theme::TEXT_GUTTER(),
        );
        if chip.clicked() {
            self.check();
        }
        let info = self.session.as_ref().map(|s| s.info.clone());
        let program = self.spec(&id).map(|s| s.program.clone());
        let chip = chip.on_hover_ui(|ui| {
            if let Some(p) = &program {
                let shown =
                    crate::proc::find(p).map_or_else(|| p.clone(), |f| f.display().to_string());
                ui.label(shown);
            }
            if let Some(i) = info.as_ref().filter(|i| i.name.is_some()) {
                ui.label(format!(
                    "{} {}",
                    i.name.as_deref().unwrap_or_default(),
                    i.version.as_deref().unwrap_or_default()
                ));
            }
        });
        egui::Popup::menu(&chip).show(|ui| {
            for (a, ready) in self.agents.list.iter().zip(&self.ready) {
                let state = match ready {
                    Ok(()) => "Ready",
                    Err(NotReady::NotInstalled | NotReady::NoClaudeCli) => "Not installed",
                    Err(NotReady::NoNode) => "Needs Node.js",
                    Err(NotReady::Other(_)) => "Can't start",
                };
                let label = format!("{}  ·  {state}", a.name);
                let r = ui.add_enabled_ui(has_folder, |ui| {
                    ui.selectable_label(a.id == id, label)
                        .on_hover_text("A new thread with this agent; the shown one keeps running")
                });
                if r.inner.clicked() {
                    clicks.push(Click::NewThread(a.id.clone()));
                }
            }
            let has = self
                .session
                .as_ref()
                .is_some_and(|s| !s.thread.items.is_empty());
            if has && !running {
                ui.separator();
                for a in self.agents.list.iter().filter(|a| a.id != id) {
                    if ui
                        .button(format!("Continue this thread with {}", a.name))
                        .on_hover_text(
                            "A copy of the thread for that agent, with this conversation",
                        )
                        .clicked()
                    {
                        clicks.push(Click::HandOff(a.id.clone()));
                    }
                }
            }
            ui.separator();
            let r = ui
                .add_enabled(
                    has_folder && self.trusted,
                    egui::Button::new("New thread in a worktree"),
                )
                .on_hover_text(
                    "The agent works in its own git worktree, a copy of this folder. Apply its \
                     work here when you're ready.",
                )
                .on_disabled_hover_text(if has_folder && !self.trusted {
                    "Off until you trust this folder: worktrees run git, and git runs programs \
                     the repository names."
                } else {
                    "Open a folder first."
                });
            if r.clicked() {
                clicks.push(Click::NewWorktreeThread(id.clone()));
            }
            if ui
                .add_enabled(has_folder, egui::Button::new("New hub…"))
                .on_hover_text(
                    "A coordinator that splits a goal among up to 8 worker threads and combines \
                     their work. The shown thread keeps running.",
                )
                .clicked()
            {
                clicks.push(Click::HubBox);
            }
        });
    }

    /// The branch for the git controls' words.
    pub(super) fn git_branch(&self) -> String {
        if self.git.branch.is_empty() {
            "this branch".into()
        } else {
            self.git.branch.clone()
        }
    }

    pub(super) fn git_upstream(&self) -> String {
        self.git
            .upstream
            .clone()
            .unwrap_or_else(|| "its remote".into())
    }

    /// The Commit strip's files: this thread's first, then the rest of what git lists.
    pub(super) fn commit_files(&self) -> Vec<(String, bool)> {
        let root = self.git.root.as_deref();
        let mine = |rel: &str| {
            root.is_some_and(|r| {
                let abs = r.join(rel);
                self.view.changed.1.iter().any(|(p, _, _)| *p == abs)
            })
        };
        let mut out: Vec<(String, bool)> = self
            .git
            .changes
            .iter()
            .map(|p| (p.clone(), mine(p)))
            .collect();
        out.sort_by_key(|(_, m)| !m);
        out
    }

    /// Git in this folder, as the Thread menu and the Environment card offer it (ADR 0029:
    /// each item says what it does to which branch; Pull and Push ask first).
    pub(super) fn git_menu(&self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        let (branch, upstream) = (self.git_branch(), self.git_upstream());
        if ui
            .button("Commit…")
            .on_hover_text("Pick the files and write a message. Nothing is pushed.")
            .clicked()
        {
            clicks.push(Click::CommitBox);
        }
        if ui
            .button("New branch…")
            .on_hover_text("Make a branch here and switch to it. Your changes come with you.")
            .clicked()
        {
            clicks.push(Click::BranchBox);
        }
        ui.separator();
        if ui
            .button(format!("Pull from {upstream}"))
            .on_hover_text(format!(
                "Bring {upstream}'s new commits into {branch}. Asks first."
            ))
            .clicked()
        {
            clicks.push(Click::AskGit(GitAsk::Pull));
        }
        if ui
            .button(format!("Push {branch} to {upstream}"))
            .on_hover_text("Send your commits to the remote. Asks first.")
            .clicked()
        {
            clicks.push(Click::AskGit(GitAsk::Push));
        }
        ui.separator();
        if ui
            .button("Create pull request")
            .on_hover_text("Runs gh pr create in a terminal: it needs the GitHub CLI")
            .clicked()
        {
            clicks.push(Click::Git(GitAsk::PullRequest));
        }
    }

    /// The subagents the running turn started and hasn't heard back from (ADR 0025).
    pub(super) fn subagents(s: &Session) -> Vec<String> {
        s.thread
            .items
            .iter()
            .rev()
            .take_while(|i| !matches!(i, Item::User { .. }))
            .filter_map(|i| match i {
                Item::Tool { call }
                    if is_subagent(call)
                        && matches!(
                            call.status,
                            ToolCallStatus::Pending | ToolCallStatus::InProgress
                        ) =>
                {
                    Some(call.title.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// The files the shown thread changed, counted again when it has new items.
    pub(super) fn refresh_changed(&mut self) {
        let items: &[Item] = self.session.as_ref().map_or(&[], |s| &s.thread.items);
        if self.view.changed.0 != items.len() || items.is_empty() {
            self.view.changed = (items.len(), changed_files(items));
        }
    }

    /// The Environment card (ADR 0027), at the conversation's right when the Code column is
    /// closed: what the thread changed, where it works, git, the tools, the other threads,
    /// its usage and the way to the editor.
    pub(super) fn env_card(
        &mut self,
        ui: &mut Ui,
        clicks: &mut Vec<Click>,
        out: &mut Vec<PanelEvent>,
    ) {
        self.refresh_changed();
        let work = self
            .session
            .as_ref()
            .and_then(|s| s.thread.meta.worktree.clone());
        let dir = work.clone().or_else(|| self.folder.clone());
        if self
            .branch
            .as_ref()
            .is_none_or(|(at, of, _)| at.elapsed() > BRANCH_EVERY || of != &dir)
        {
            let name = dir.as_deref().and_then(branch_of);
            self.branch = Some((Instant::now(), dir.clone(), name));
        }
        let branch = self.branch.as_ref().and_then(|(_, _, b)| b.clone());
        let hub = self
            .session
            .as_ref()
            .filter(|s| s.thread.meta.hub.is_some())
            .map(|s| s.thread.meta.id.clone());
        let workers: Vec<TaskRow> = match &hub {
            Some(id) => self
                .task_rows()
                .into_iter()
                .filter(|r| r.meta.worker && r.meta.parent.as_deref() == Some(id.as_str()))
                .collect(),
            None => Vec::new(),
        };
        Frame::NONE
            .fill(theme::BG_PANEL())
            .stroke(Stroke::new(1.0, theme::LINE_HAIRLINE()))
            .corner_radius(soft::CARD_R)
            .inner_margin(Margin::symmetric(0, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(18.0);
                    soft::micro_label(ui, "Environment", theme::TEXT_MUTED());
                });
                ui.add_space(4.0);
                let first = self
                    .view
                    .changed
                    .1
                    .iter()
                    .find(|(_, _, deleted)| !deleted)
                    .map(|(p, l, _)| (p.clone(), *l));
                let files = match self.view.changed.1.len() {
                    0 => "None".to_owned(),
                    1 => "1 file".to_owned(),
                    n => format!("{n} files"),
                };
                if soft::row(ui, Lead::Icon(Icon::Changes), "Changes", &files, false, 0.0)
                    .on_hover_text("What this thread changed, as a diff")
                    .clicked()
                {
                    match first {
                        Some((path, line)) => {
                            clicks.push(Click::Jump(path, line));
                            clicks.push(Click::DiffMode(true));
                        }
                        None => clicks.push(Click::CodeOpen),
                    }
                }
                let (place, tip) = match (&work, &self.folder) {
                    (Some(w), _) => ("Worktree", w.display().to_string()),
                    (None, Some(f)) => ("Local", f.display().to_string()),
                    (None, None) => ("No folder", "Open a folder in the main window".into()),
                };
                let name = dir.as_deref().map(file_name).unwrap_or_default();
                if soft::row(ui, Lead::Icon(Icon::Laptop), place, &name, false, 0.0)
                    .on_hover_text(format!("{tip}\nClick to go to the main window"))
                    .clicked()
                {
                    out.push(PanelEvent::FocusEditor);
                }
                if let Some(b) = &branch {
                    let row = soft::row(ui, Lead::Icon(Icon::Branch), b, "", false, 0.0)
                        .on_hover_text("The branch checked out here. Click for git.");
                    egui::Popup::menu(&row).show(|ui| self.git_menu(ui, clicks));
                }
                let git = soft::row(
                    ui,
                    Lead::Icon(Icon::Upload),
                    "Commit & push",
                    "",
                    false,
                    0.0,
                );
                egui::Popup::menu(&git).show(|ui| self.git_menu(ui, clicks));

                group(ui, "Tools");
                let on = if self.term_open { "Open" } else { "Ctrl+`" };
                if soft::row(ui, Lead::Icon(Icon::Terminal), "Terminal", on, false, 0.0)
                    .on_hover_text("A shell where this thread's agent works")
                    .clicked()
                {
                    clicks.push(Click::ToggleTerminal);
                }
                if soft::row(ui, Lead::Icon(Icon::Globe), "Browser", "", false, 0.0)
                    .on_hover_text("A browser for previews, which agents can use too")
                    .clicked()
                {
                    clicks.push(Click::BrowserMode);
                }

                let working = self
                    .parked
                    .iter()
                    .filter(|p| p.session.thread.is_turn_running())
                    .count();
                let need = self.others_need_you();
                if working + need > 0 {
                    group(ui, "Other threads");
                    let label = match working {
                        0 => "None working".to_owned(),
                        n => format!("{n} working"),
                    };
                    let trailing = match need {
                        0 => String::new(),
                        1 => "1 needs you".to_owned(),
                        n => format!("{n} need you"),
                    };
                    if soft::row(ui, Lead::Icon(Icon::Inbox), &label, &trailing, false, 0.0)
                        .on_hover_text("Open the Inbox")
                        .clicked()
                    {
                        clicks.push(Click::Page(Page::Inbox));
                    }
                }
                if !workers.is_empty() {
                    group(ui, "Workers");
                    for w in &workers {
                        let word = w.sub.rsplit(" · ").next().unwrap_or_default();
                        let lead = w.dot.map_or(Lead::Ring, Lead::Dot);
                        if soft::row(ui, lead, &w.title, word, false, 0.0)
                            .on_hover_text("Show this worker")
                            .clicked()
                            && let Some(c) = &w.click
                        {
                            clicks.push(c.clone());
                        }
                    }
                }
                let subs = self
                    .session
                    .as_ref()
                    .filter(|s| s.thread.is_turn_running())
                    .map(Self::subagents)
                    .unwrap_or_default();
                if !subs.is_empty() {
                    group(ui, "Subagents");
                    for s in subs.iter().take(4) {
                        soft::row(ui, Lead::Icon(Icon::Sub), s, "", false, 0.0);
                    }
                }
                if let Some(u) = self.session.as_ref().and_then(|s| s.usage.as_ref()) {
                    group(ui, "Usage");
                    if soft::row(ui, Lead::Icon(Icon::Bars), &usage_text(u), "", false, 0.0)
                        .on_hover_text(
                            "Context in use / context window, and the session's cost. Click \
                             for every thread's.",
                        )
                        .clicked()
                    {
                        clicks.push(Click::Page(Page::Usage));
                    }
                }

                group(ui, "Editor");
                if soft::row(ui, Lead::Icon(Icon::Code), "Editor view", "", false, 0.0)
                    .on_hover_text("The changed files, to read and edit beside the conversation")
                    .clicked()
                {
                    clicks.push(Click::CodeOpen);
                }
                if soft::row(
                    ui,
                    Lead::Icon(Icon::External),
                    "Main window",
                    "",
                    false,
                    0.0,
                )
                .clicked()
                {
                    out.push(PanelEvent::FocusEditor);
                }
                ui.add_space(2.0);
            });
    }

    /// The last status message, over the top of the window for [`NOTICE_FOR`].
    pub(super) fn notice_toast(&mut self, ctx: &egui::Context) {
        let Some((text, error, at)) = &self.notice else {
            return;
        };
        let left = NOTICE_FOR.saturating_sub(at.elapsed());
        if left.is_zero() {
            self.notice = None;
            return;
        }
        ctx.request_repaint_after(left);
        let (colour, line) = if *error {
            (theme::ERROR(), theme::ERROR_LINE())
        } else {
            (theme::TEXT_PRIMARY(), theme::LINE_STRONG())
        };
        egui::Area::new(Id::unique("agent-notice"))
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, 8.0))
            .order(egui::Order::Foreground)
            .interactable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(theme::BG_RAISED())
                    .stroke(Stroke::new(1.0, line))
                    .corner_radius(soft::R as u8)
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        ui.add(
                            Label::new(
                                RichText::new(text)
                                    .font(theme::ui_font(theme::SMALL))
                                    .color(colour),
                            )
                            .truncate(),
                        );
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_branch_is_read_without_git() {
        let dir = std::env::temp_dir().join(format!("atomacode-branch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = dir.join(".git");
        std::fs::create_dir(&git).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        let sub = dir.join("src");
        std::fs::create_dir(&sub).unwrap();
        assert_eq!(branch_of(&sub).as_deref(), Some("feature/x"));
        std::fs::write(git.join("HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(branch_of(&dir).as_deref(), Some("0123456"));
        // A worktree's `.git` is a file naming the folder that has its HEAD.
        let real = dir.join("real");
        std::fs::create_dir(&real).unwrap();
        std::fs::write(real.join("HEAD"), "ref: refs/heads/tree\n").unwrap();
        let tree = dir.join("tree");
        std::fs::create_dir(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", real.display())).unwrap();
        assert_eq!(branch_of(&tree).as_deref(), Some("tree"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(column_side(400.0), 16.0);
        assert_eq!(column_side(1000.0), 120.0);
    }
}
