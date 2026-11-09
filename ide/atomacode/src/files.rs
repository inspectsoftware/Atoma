//! The Files tab tree (docs/ATOMACODE_DESIGN.md §4.7) and the folder watcher.

use std::path::{Path, PathBuf};

use egui::Ui;

/// Watches the open folder recursively (`notify`) on its own thread.
pub struct Watcher {
    _private: (),
}

impl Watcher {
    /// Starts watching `root`. Each batch of events calls `ctx.request_repaint_after(50 ms)`
    /// (never a continuous repaint).
    pub fn start(root: &Path, ctx: egui::Context) -> Result<Self, String> {
        let _ = (root, ctx);
        todo!()
    }

    /// Paths created, modified, removed or renamed (both names) since the last call,
    /// deduplicated. Never blocks.
    pub fn drain(&self) -> Vec<PathBuf> {
        todo!()
    }
}

/// The folder tree, read lazily: a directory is read when first expanded, and re-read
/// when the watcher reports a change inside it. Expansion state survives re-reads.
/// Folders first, then files, each sorted case-insensitively. Rows are 22px; draws with
/// `ScrollArea::vertical().show_rows` over a flattened list of visible rows (§4.7).
pub struct FileTree {
    _private: (),
}

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        let _ = root;
        todo!()
    }

    pub fn root(&self) -> &Path {
        todo!()
    }

    /// The watcher saw these paths change: re-read the loaded directories that contain them.
    pub fn on_changed(&mut self, paths: &[PathBuf]) {
        let _ = paths;
        todo!()
    }

    /// Asks the tree to take keyboard focus on its next frame (Ctrl+Shift+E).
    pub fn request_focus(&mut self) {
        todo!()
    }

    /// Draws the label row (the folder name as a micro label) and the tree. Returns a file
    /// the user asked to open (click or Enter). `active` is the file shown in the active
    /// tab (label in `TEXT_PRIMARY`); `is_dirty` marks rows with a 5px dot. Handles the
    /// empty-folder and unreadable-folder states (§5) and the keyboard keys of §7
    /// (Up/Down/Left/Right/Enter/Space/Home/End) while focused.
    pub fn ui(&mut self, ui: &mut Ui, active: Option<&Path>, is_dirty: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
        let _ = (ui, active, is_dirty);
        todo!()
    }
}
