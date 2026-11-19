//! Threads across folders (ADR 0026, after Claude Code+'s projects and spaces): every
//! folder with threads in the state folder, and their threads. One from another folder
//! opens that folder first, since an agent works in the open folder only.

use super::*;

impl AgentPanel {
    /// Every folder's threads, newest folder first: (folder, its threads newest first).
    pub(super) fn all_folders(&self) -> Vec<(PathBuf, Vec<(PathBuf, Meta)>)> {
        let Some(state) = &self.state else {
            return Vec::new();
        };
        let Ok(dirs) = std::fs::read_dir(state.join("threads")) else {
            return Vec::new();
        };
        let mut out: Vec<(PathBuf, Vec<(PathBuf, Meta)>)> = dirs
            .filter_map(|d| d.ok().map(|d| d.path()))
            .filter(|d| d.is_dir())
            .filter_map(|d| {
                let list = Thread::list(&d);
                let folder = list.first()?.1.folder.clone();
                Some((folder, list))
            })
            .collect();
        out.sort_by(|a, b| b.1[0].1.id.cmp(&a.1[0].1.id));
        out
    }

    pub(super) fn folders_page(&mut self, ui: &mut Ui, clicks: &mut Vec<Click>) {
        if self.folders.is_none() {
            self.folders = Some(self.all_folders());
        }
        let folders = self.folders.clone().unwrap_or_default();
        let here = self.folder.clone();
        Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("agent-folders")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("All folders")
                                .font(theme::semibold(theme::BODY))
                                .color(theme::TEXT_PRIMARY()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if soft::pill(ui, "Refresh", PillKind::Ghost, PillSize::Inline)
                                .clicked()
                            {
                                clicks.push(Click::FoldersRefresh);
                            }
                        });
                    });
                    muted(
                        ui,
                        "Threads of every folder you used agents in. One from another folder \
                         opens that folder in Atoma Code; its running agents stop, as when you \
                         open a folder yourself.",
                    );
                    if folders.is_empty() {
                        ui.add_space(12.0);
                        muted(ui, "No threads yet.");
                    }
                    for (folder, threads) in folders {
                        ui.add_space(12.0);
                        let this = here.as_ref() == Some(&folder);
                        let name = folder.file_name().map_or_else(
                            || folder.display().to_string(),
                            |n| n.to_string_lossy().into_owned(),
                        );
                        ui.horizontal(|ui| {
                            soft::micro_label(
                                ui,
                                &format!(
                                    "{name} · {}{}",
                                    threads.len(),
                                    if this { " · open" } else { "" }
                                ),
                                if this {
                                    theme::ACCENT()
                                } else {
                                    theme::TEXT_MUTED()
                                },
                            )
                            .on_hover_text(folder.display().to_string());
                        });
                        ui.add_space(4.0);
                        for (path, meta) in threads.iter().take(12) {
                            let sub = format!("{} · {}", self.name(&meta.agent), ago(meta.created));
                            let resp = soft::row(
                                ui,
                                soft::Lead::Ring,
                                &thread_title(meta),
                                &sub,
                                false,
                                0.0,
                            );
                            if resp.clicked() {
                                clicks.push(if this {
                                    Click::Open(path.clone())
                                } else {
                                    Click::OtherFolder(folder.clone(), path.clone())
                                });
                            }
                        }
                        if threads.len() > 12 {
                            muted(ui, &format!("and {} more", threads.len() - 12));
                        }
                    }
                });
        });
    }
}
