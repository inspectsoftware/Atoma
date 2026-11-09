//! The application shell: panels, status bar, link chip, heroes, sheet and shortcuts
//! (docs/ATOMACODE_DESIGN.md §2, §4.1–§4.4, §4.17, §4.19, §5–§7).
//! Placeholder until the modules it composes are implemented.

use crate::Args;

pub struct App {
    #[allow(dead_code)]
    args: Args,
}

impl App {
    pub fn new(_cc: &eframe::CreationContext<'_>, args: Args) -> Self {
        App { args }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |_ui| {});
    }
}
