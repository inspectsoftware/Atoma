//! The Source control view (ADR 0014, design §4.31): the folder's git changes, staging and
//! commits.

use std::path::{Path, PathBuf};

use egui::{Align2, Id, Key, Modifiers, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2};

use crate::files::{empty_state, label_row};
use crate::git::{Change, Git, GitState, Op, Progress, Step, letter_colour};
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// What the view asks of the app.
pub enum ScmAction {
    Open(PathBuf),
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Commit {
        message: String,
        amend: bool,
    },
    /// `Trust this folder`: open the trust question.
    Trust,
    /// The banner's Abort, Continue or Skip for the stopped command (the app asks first
    /// for Abort and Skip).
    Step(Op, Step),
    /// A conflict row's `+`: mark this repository path resolved (the app checks for
    /// markers left, and asks Keep or Delete for a delete/modify conflict).
    Resolve(String),
    /// `Turn on long paths for this repository` (the app asks first).
    LongPaths,
}

const ROW_H: f32 = 22.0;

#[derive(Default)]
pub struct ScmView {
    message: String,
    /// The `MERGE_HEAD` whose message was put in the box, so it is put there once, and
    /// that message, so it is taken out again if the merge ends some other way.
    filled: Option<(String, String)>,
}

impl ScmView {
    /// Clears the message box after a commit went through.
    pub fn committed(&mut self) {
        self.message.clear();
    }

    pub fn ui(&mut self, ui: &mut Ui, git: &Git, root: &Path) -> Option<ScmAction> {
        let branch = &git.status.branch;
        label_row(
            ui,
            &if git.ready() && !branch.is_empty() {
                format!("Source control · {branch}")
            } else {
                "Source control".to_owned()
            },
        );
        match &git.state {
            GitState::Checking => {
                empty_state(ui, None, &["Looking for git…"], None);
                return None;
            }
            GitState::Missing => {
                empty_state(
                    ui,
                    Some("No git"),
                    &[
                        "Git wasn't found on PATH.",
                        "Install Git (git-scm.com), then open the folder again.",
                    ],
                    None,
                );
                return None;
            }
            GitState::TooOld(v) => {
                empty_state(
                    ui,
                    Some("Git too old"),
                    &[
                        &format!("Git {v} is older than 2.25, which Atoma Code needs."),
                        "Update Git, then open the folder again.",
                    ],
                    None,
                );
                return None;
            }
            GitState::NotRepo => {
                empty_state(
                    ui,
                    Some("Not a repository"),
                    &["This folder isn't in a git repository."],
                    Some("git init"),
                );
                return None;
            }
            // ADR 0007, amended 2026-11-15: a repository's config names programs git runs.
            GitState::Untrusted => {
                empty_state(
                    ui,
                    Some("Restricted"),
                    &[
                        "Git is off until you trust this folder.",
                        "A repository's own settings can name programs git runs, so \
                         Atoma Code runs no git in a folder you haven't trusted.",
                    ],
                    None,
                );
                ui.add_space(8.0);
                let mut trust = false;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    trust = paint::pill(
                        ui,
                        "Trust this folder",
                        PillKind::Outlined,
                        PillSize::Inline,
                    )
                    .clicked();
                });
                return trust.then_some(ScmAction::Trust);
            }
            GitState::Ready => {}
        }
        let mut action = None;
        let changes = &git.status.changes;
        let staged: Vec<&Change> = changes.iter().filter(|c| c.staged()).collect();
        let unstaged: Vec<&Change> = changes.iter().filter(|c| c.unstaged()).collect();
        let conflicts: Vec<&Change> = changes.iter().filter(|c| c.conflicted()).collect();
        let progress = git.status.progress.as_ref();
        if let Some(p) = progress {
            action = banner(ui, p, branch, conflicts.is_empty(), git.busy > 0);
        }
        // A merge's message, once, into an empty box.
        if let Some(Progress::Merging { head, message, .. }) = progress {
            if self.message.trim().is_empty() && self.filled.as_ref().is_none_or(|(h, _)| h != head)
            {
                self.message = message.clone();
                self.filled = Some((head.clone(), message.clone()));
            }
        } else if let Some((_, put)) = self.filled.take()
            && self.message == put
        {
            // The merge was aborted (or committed elsewhere): its untouched message goes.
            self.message.clear();
        }
        // A merge with every conflict resolved commits even with nothing new staged.
        let merged = matches!(progress, Some(Progress::Merging { .. })) && conflicts.is_empty();
        let to_commit = !staged.is_empty() || merged;

        // The message box, then Commit and Amend.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let edit = ui.add(
                TextEdit::multiline(&mut self.message)
                    .id(Id::unique("scm-message"))
                    .hint_text("Message (Ctrl+Enter commits)")
                    .font(theme::ui_font(theme::BODY))
                    .desired_rows(3)
                    .desired_width(ui.available_width() - 8.0),
            );
            crate::paint::name_input(&edit, "Commit message");
            let send =
                edit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            if send && !self.message.trim().is_empty() && to_commit {
                action = Some(ScmAction::Commit {
                    message: self.message.clone(),
                    amend: false,
                });
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let can = !self.message.trim().is_empty() && git.busy == 0;
            let kind = if can && to_commit {
                PillKind::Primary
            } else {
                PillKind::Disabled
            };
            if paint::pill(ui, "Commit", kind, PillSize::Inline).clicked() && can && to_commit {
                action = Some(ScmAction::Commit {
                    message: self.message.clone(),
                    amend: false,
                });
            }
            let kind = if can {
                PillKind::Ghost
            } else {
                PillKind::Disabled
            };
            if paint::pill(ui, "Amend", kind, PillSize::Inline).clicked() && can {
                action = Some(ScmAction::Commit {
                    message: self.message.clone(),
                    amend: true,
                });
            }
            if git.busy > 0 {
                ui.label(
                    RichText::new("Working…")
                        .color(theme::TEXT_MUTED())
                        .size(theme::SMALL),
                );
            }
        });
        ui.add_space(8.0);
        if let Some(a) = unreadable_rows(ui, &git.status.unreadable, git.busy > 0) {
            action = Some(a);
        }
        if changes.is_empty() {
            empty_state(ui, None, &["No changes."], None);
            return action;
        }
        // One flat list of equal rows, so only the visible ones are laid out (50,000 changes
        // stay under a frame, roadmap M9).
        let sections = [
            Section::new("Conflicts", conflicts, Some('+'), None),
            Section::new("Staged", staged, Some('−'), Some(false)),
            Section::new("Changes", unstaged, Some('+'), Some(true)),
        ];
        let rows: Vec<(usize, Option<usize>)> = sections
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.items.is_empty())
            .flat_map(|(k, s)| {
                std::iter::once((k, None)).chain((0..s.items.len()).map(move |i| (k, Some(i))))
            })
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("scm-list")
            .auto_shrink([false; 2])
            .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for &(k, i) in &rows[range] {
                    let s = &sections[k];
                    match i {
                        None => s.head(ui, &mut action),
                        Some(i) => s.row(ui, i, root, &mut action),
                    }
                }
            });
        action
    }
}

/// The stopped command's banner (§4.31): what it is, what to do next, and its buttons:
/// Continue (not for a merge, which ends with Commit) once no conflict is left, Skip for a
/// rebase, and Abort.
fn banner(
    ui: &mut Ui,
    p: &Progress,
    branch: &str,
    resolved: bool,
    busy: bool,
) -> Option<ScmAction> {
    let op = p.op();
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(p.title(branch))
                .font(theme::semibold(theme::BODY))
                .color(theme::WARN()),
        );
    });
    let next = match (op, resolved) {
        (Op::Merge, false) => "Resolve the conflicts, then commit.",
        (Op::Merge, true) => "Commit to finish the merge.",
        (_, false) => "Resolve the conflicts, then Continue.",
        (_, true) => "Continue when you're ready.",
    };
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        ui.label(
            RichText::new(next)
                .color(theme::TEXT_MUTED())
                .size(theme::SMALL),
        );
    });
    ui.add_space(4.0);
    let mut action = None;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let kind = |on: bool, k: PillKind| if on { k } else { PillKind::Disabled };
        let mut button = |label: &str, on: bool, k: PillKind, step: Step| {
            if paint::pill(ui, label, kind(on, k), PillSize::Inline).clicked() && on {
                action = Some(ScmAction::Step(op, step));
            }
        };
        if op != Op::Merge {
            button(
                "Continue",
                resolved && !busy,
                PillKind::Primary,
                Step::Continue,
            );
        }
        if op == Op::Rebase {
            button("Skip", !busy, PillKind::Ghost, Step::Skip);
        }
        button("Abort", !busy, PillKind::Ghost, Step::Abort);
    });
    ui.add_space(4.0);
    action
}

/// The words of the row for `n` folders git couldn't read for `reason`.
fn unreadable_text(n: usize, reason: &str) -> String {
    let why = if reason.is_empty() {
        String::new()
    } else {
        format!(" ({reason})")
    };
    if n == 1 {
        format!("Git couldn't read 1 folder{why}. Files under it are not listed.")
    } else {
        format!("Git couldn't read {n} folders{why}. Files under them are not listed.")
    }
}

/// A row for each reason the status couldn't read folders (§4.31), so files missing from
/// the list aren't missing silently; on Windows, a path too long offers `core.longpaths`.
fn unreadable_rows(ui: &mut Ui, folders: &[(String, usize)], busy: bool) -> Option<ScmAction> {
    let mut action = None;
    for (reason, n) in folders {
        ui.horizontal_wrapped(|ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new(unreadable_text(*n, reason))
                    .color(theme::WARN())
                    .size(theme::SMALL),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Git's own words are in Output › Git.")
                    .color(theme::TEXT_MUTED())
                    .size(theme::SMALL),
            );
        });
        if cfg!(windows) && crate::git::too_long(reason) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let label = "Turn on long paths for this repository";
                let kind = if busy {
                    PillKind::Disabled
                } else {
                    PillKind::Outlined
                };
                if paint::pill(ui, label, kind, PillSize::Inline).clicked() && !busy {
                    action = Some(ScmAction::LongPaths);
                }
            });
        }
        ui.add_space(8.0);
    }
    action
}

/// A section of the list. `stage`: `Some(true)` rows stage, `Some(false)` unstage, `None`
/// (conflicts) mark resolved.
struct Section<'a> {
    title: &'static str,
    items: Vec<&'a Change>,
    button: Option<char>,
    stage: Option<bool>,
}

impl<'a> Section<'a> {
    fn new(
        title: &'static str,
        items: Vec<&'a Change>,
        button: Option<char>,
        stage: Option<bool>,
    ) -> Self {
        Section {
            title,
            items,
            button,
            stage,
        }
    }

    /// What the row's button says on hover.
    fn tip(&self) -> &'static str {
        match self.stage {
            Some(true) => "Stage",
            Some(false) => "Unstage",
            None => "Mark resolved",
        }
    }

    fn act(&self, paths: Vec<String>) -> ScmAction {
        if self.stage == Some(true) {
            ScmAction::Stage(paths)
        } else {
            ScmAction::Unstage(paths)
        }
    }

    /// The section's micro label and count, and its all-at-once button.
    fn head(&self, ui: &mut Ui, action: &mut Option<ScmAction>) {
        let (head, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let job = paint::micro_job(
            &format!("{}  {}", self.title, self.items.len()),
            theme::TEXT_MUTED(),
            theme::MICRO_TRACKING,
        );
        let g = ui.fonts_mut(|f| f.layout_job(job));
        ui.painter().galley(
            pos2(head.left() + 8.0, head.center().y - g.size().y / 2.0),
            g,
            theme::TEXT_MUTED(),
        );
        // Conflicts have none: each file is checked for markers left on its own.
        if let (Some(b), Some(_)) = (self.button, self.stage)
            && action_button(
                ui,
                head,
                b,
                self.tip(),
                resp.hovered(),
                (self.title, usize::MAX),
            )
        {
            *action = Some(self.act(self.items.iter().map(|c| c.path.clone()).collect()));
        }
    }

    /// Change `i`: its name, folder and letter, the stage button, and a click to open it.
    fn row(&self, ui: &mut Ui, i: usize, root: &Path, action: &mut Option<ScmAction>) {
        let (c, title, button, stage) = (self.items[i], self.title, self.button, self.stage);
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 0.0, theme::BG_RAISED());
        }
        let letter = if stage == Some(false) {
            c.x
        } else {
            c.letter()
        };
        let colour = letter_colour(letter);
        let (dir, name) = match c.path.rsplit_once('/') {
            Some((d, n)) => (d, n),
            None => ("", c.path.as_str()),
        };
        let mut x = r.left() + 16.0;
        let g = ui
            .fonts_mut(|f| f.layout_no_wrap(name.to_owned(), theme::ui_font(theme::BODY), colour));
        let gw = g.size().x;
        p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, colour);
        x += gw + 6.0;
        if !dir.is_empty() {
            p.text(
                pos2(x, r.center().y),
                Align2::LEFT_CENTER,
                dir,
                theme::ui_font(11.5),
                theme::TEXT_MUTED(),
            );
        }
        p.text(
            pos2(r.right() - 10.0, r.center().y),
            Align2::RIGHT_CENTER,
            letter.to_string(),
            theme::semibold(11.0),
            colour,
        );
        let clicked_button = match button {
            Some(b) if action_button(ui, r, b, self.tip(), resp.hovered(), (title, i)) => {
                *action = Some(match stage {
                    Some(_) => self.act(vec![c.path.clone()]),
                    None => ScmAction::Resolve(c.path.clone()),
                });
                true
            }
            _ => false,
        };
        if resp.clicked() && !clicked_button && c.x != 'D' && c.y != 'D' {
            *action = Some(ScmAction::Open(root.join(&c.path)));
        }
        resp.on_hover_text(&c.path);
    }
}

/// The stage, unstage or mark-resolved button at a row's right, shown while the row is
/// hovered. Returns whether it was clicked.
fn action_button(
    ui: &mut Ui,
    row: Rect,
    glyph: char,
    tip: &str,
    hovered: bool,
    key: (&str, usize),
) -> bool {
    let r = Rect::from_center_size(pos2(row.right() - 30.0, row.center().y), vec2(18.0, 18.0));
    let resp = ui.interact(r, Id::unique(("scm-button", key.0, key.1)), Sense::click());
    if hovered || resp.hovered() {
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, 0.0, theme::BG_PILL());
        }
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            glyph.to_string(),
            theme::ui_font(theme::BODY),
            theme::TEXT_SECONDARY(),
        );
        return resp.on_hover_text(tip).clicked();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Status;

    /// One frame of the view: its buttons (name, enabled), and the action.
    fn frame(view: &mut ScmView, git: &Git) -> (Vec<(String, bool)>, Option<ScmAction>) {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        ctx.enable_accesskit();
        let mut action = None;
        let root = PathBuf::from("repo");
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            action = view.ui(ui, git, &root);
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on");
        let buttons = update
            .nodes
            .iter()
            .filter(|(_, n)| n.role() == egui::Role::Button)
            .filter_map(|(_, n)| Some((n.label()?.to_owned(), !n.is_disabled())))
            .collect();
        (buttons, action)
    }

    fn change(path: &str, x: char, y: char) -> Change {
        Change {
            path: path.into(),
            x,
            y,
            from: None,
        }
    }

    /// A git that runs nothing, showing `status` as ready.
    fn showing(status: Status) -> Git {
        let mut git = Git::open(Path::new("repo"), None, false);
        git.state = GitState::Ready;
        git.status = status;
        git
    }

    /// Folders git couldn't read get a row even with no changes listed, and a path too
    /// long offers long paths on Windows only.
    #[test]
    fn unreadable_folders_have_a_row() {
        assert_eq!(
            unreadable_text(1, "Filename too long"),
            "Git couldn't read 1 folder (Filename too long). Files under it are not listed."
        );
        assert_eq!(
            unreadable_text(3, "Permission denied"),
            "Git couldn't read 3 folders (Permission denied). Files under them are not listed."
        );
        let long = "Turn on long paths for this repository";
        let status = |w: &str| {
            let warnings = vec![w.to_owned()];
            Status {
                branch: "main".into(),
                unreadable: crate::git::unreadable(&warnings),
                warnings,
                ..Status::default()
            }
        };
        let mut view = ScmView::default();
        let (buttons, _) = frame(
            &mut view,
            &showing(status(
                "warning: could not open directory 'app/src/': Filename too long",
            )),
        );
        let offered = buttons.iter().find(|(n, _)| n == long).map(|b| b.1);
        assert_eq!(offered, cfg!(windows).then_some(true));
        let (buttons, _) = frame(
            &mut view,
            &showing(status(
                "warning: could not open directory 'app/': Permission denied",
            )),
        );
        assert!(!buttons.iter().any(|(n, _)| n == long));
    }

    /// The banner's buttons follow the stopped command and the conflicts left; a merge's
    /// message fills an empty box once, and Commit finishes a merge with nothing staged.
    #[test]
    fn the_banner_and_a_merge_commit() {
        let merging = Some(Progress::Merging {
            other: "feature/discount".into(),
            head: "abc".into(),
            message: "Merge branch 'feature/discount'\n".into(),
        });
        let mut status = Status {
            branch: "main".into(),
            changes: vec![change("src/cart.js", 'U', 'U')],
            progress: merging.clone(),
            ..Status::default()
        };
        let mut view = ScmView::default();
        let (buttons, _) = frame(&mut view, &showing(status.clone()));
        assert_eq!(view.message, "Merge branch 'feature/discount'\n");
        let has = |b: &[(String, bool)], name: &str| b.iter().find(|(n, _)| n == name).map(|b| b.1);
        assert_eq!(has(&buttons, "Abort"), Some(true));
        assert_eq!(has(&buttons, "Continue"), None, "a merge ends with Commit");
        assert_eq!(has(&buttons, "Commit"), Some(false), "a conflict is left");
        // Resolved, nothing new staged: Commit can finish the merge.
        status.changes.clear();
        let (buttons, _) = frame(&mut view, &showing(status.clone()));
        assert_eq!(has(&buttons, "Commit"), Some(true));
        // A cleared box isn't filled again for the same merge.
        view.message.clear();
        frame(&mut view, &showing(status.clone()));
        assert!(view.message.is_empty());
        // Another merge fills it; aborted, its untouched message goes, an edited one stays.
        let Some(Progress::Merging { head, .. }) = &mut status.progress else {
            unreachable!()
        };
        *head = "def".into();
        frame(&mut view, &showing(status.clone()));
        assert_eq!(view.message, "Merge branch 'feature/discount'\n");
        let merge = status.progress.take();
        frame(&mut view, &showing(status.clone()));
        assert!(view.message.is_empty(), "{:?}", view.message);
        status.progress = merge;
        frame(&mut view, &showing(status.clone()));
        view.message.push_str("\nKept ten off.");
        status.progress = None;
        frame(&mut view, &showing(status.clone()));
        assert!(view.message.ends_with("Kept ten off."));
        // Outside a merge nothing staged still means no Commit.
        view.message = "x".into();
        let (buttons, _) = frame(&mut view, &showing(status.clone()));
        assert_eq!(has(&buttons, "Commit"), Some(false));
        assert_eq!(has(&buttons, "Abort"), None);
        // A rebase: Continue once nothing conflicts, and Skip.
        status.progress = Some(Progress::Rebasing {
            branch: "main".into(),
            onto: "origin/main".into(),
            step: Some((2, 5)),
        });
        status.changes = vec![change("a.rs", 'U', 'U')];
        let (buttons, _) = frame(&mut view, &showing(status.clone()));
        assert_eq!(has(&buttons, "Continue"), Some(false));
        assert_eq!(has(&buttons, "Skip"), Some(true));
        status.changes.clear();
        let (buttons, _) = frame(&mut view, &showing(status));
        assert_eq!(has(&buttons, "Continue"), Some(true));
    }
}
