//! The Source control view (ADR 0014, design §4.31): the folder's git changes, staging and
//! commits.

use std::path::{Path, PathBuf};

use egui::{Align2, Id, Key, Modifiers, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2};

use crate::files::{empty_state, label_row};
use crate::git::{Change, Git, GitState, letter_colour};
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
}

const ROW_H: f32 = 22.0;

#[derive(Default)]
pub struct ScmView {
    message: String,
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
                        &format!("Git {v} is older than 2.25, which AtomaCode needs."),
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
                         AtomaCode runs no git in a folder you haven't trusted.",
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
            if send && !self.message.trim().is_empty() && !staged.is_empty() {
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
            let kind = if can && !staged.is_empty() {
                PillKind::Primary
            } else {
                PillKind::Disabled
            };
            if paint::pill(ui, "Commit", kind, PillSize::Inline).clicked()
                && can
                && !staged.is_empty()
            {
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
        if changes.is_empty() {
            empty_state(ui, None, &["No changes."], None);
            return action;
        }
        // One flat list of equal rows, so only the visible ones are laid out (50,000 changes
        // stay under a frame, roadmap M9).
        let sections = [
            Section::new("Conflicts", conflicts, None, None),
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

/// A section of the list. `stage`: `Some(true)` rows stage, `Some(false)` unstage, `None`
/// (conflicts) neither.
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
        if let (Some(b), Some(_)) = (self.button, self.stage)
            && action_button(ui, head, b, resp.hovered(), (self.title, usize::MAX))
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
        let clicked_button = match (button, stage) {
            (Some(b), Some(_)) if action_button(ui, r, b, resp.hovered(), (title, i)) => {
                *action = Some(self.act(vec![c.path.clone()]));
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

/// The stage or unstage button at a row's right, shown while the row is hovered. Returns
/// whether it was clicked.
fn action_button(ui: &mut Ui, row: Rect, glyph: char, hovered: bool, key: (&str, usize)) -> bool {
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
        let tip = if glyph == '+' { "Stage" } else { "Unstage" };
        return resp.on_hover_text(tip).clicked();
    }
    false
}
