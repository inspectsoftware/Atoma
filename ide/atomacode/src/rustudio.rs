//! rustudio project support: detection, `sourcemap.json`, Output locations, and the
//! Instances tab (docs/ATOMACODE_DESIGN.md §4.8, docs/RUSTUDIO_LINK.md, ADR 0005).

use std::ops::Range;
use std::path::{Path, PathBuf};

use egui::Ui;

/// The studio's display name in the UI. One place to change it if the product is renamed.
pub const STUDIO_NAME: &str = "rustudio";

/// The first `*.project.json` directly inside `root`, sorted by name.
pub fn find_project_file(root: &Path) -> Option<PathBuf> {
    let _ = root;
    todo!()
}

/// Where rustudio writes the sourcemap: `[sourcemap] path = "..."` in `root/rustudio.toml`
/// if present (a minimal line scan of that one table; no TOML crate), else
/// `root/sourcemap.json`. The configured path goes through [`contained_path`]; an escaping
/// path falls back to the default.
pub fn sourcemap_path(root: &Path) -> PathBuf {
    let _ = root;
    todo!()
}

/// One node of a Rojo-format sourcemap: `{name, className, filePaths?, children?}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub class: String,
    /// Paths relative to the project folder, `/`-separated, untrusted.
    pub file_paths: Vec<String>,
    pub children: Vec<Instance>,
}

/// Parses `sourcemap.json`. Unknown fields are ignored; a missing `name`/`className` is an
/// error. Nesting deeper than 256 levels is rejected (no stack overflow on hostile input).
pub fn parse_sourcemap(bytes: &[u8]) -> Result<Instance, String> {
    let _ = bytes;
    todo!()
}

impl Instance {
    /// Resolves a Roblox full name such as `ServerScriptService.Main` or
    /// `ReplicatedStorage.Shared.Util` starting at this node's children (this node is the
    /// DataModel). Names may contain dots: at each level try the children whose name is a
    /// prefix of the remaining path followed by `.` or the end, longest first, backtracking.
    pub fn resolve(&self, full_name: &str) -> Option<&Instance> {
        let _ = full_name;
        todo!()
    }

    /// The first `.luau` or `.lua` entry of `file_paths`.
    pub fn script_file(&self) -> Option<&str> {
        todo!()
    }
}

/// Joins an untrusted relative path onto `root` and returns it only if it stays inside
/// `root`: rejects absolute paths, drive prefixes, `..` components, and (when the file
/// exists) anything whose canonical path is outside the canonical root.
pub fn contained_path(root: &Path, rel: &str) -> Option<PathBuf> {
    let _ = (root, rel);
    todo!()
}

/// A source location mentioned in an Output line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// A Roblox full name (`ServerScriptService.Main`) or a relative file path.
    pub target: String,
    pub line: usize,
    /// Byte range of the location text inside the line (styled as a link).
    pub span: Range<usize>,
}

/// Finds the location in an Output line. Recognised forms (first match wins):
/// 1. `Full.Name:12: message` at the start (rustudio's error format, `error_origin`);
/// 2. `message — Full.Name:12` at the end (rustudio's print/warn format);
/// 3. `Script 'Full.Name', Line 12` (stack trace lines).
///
/// `Full.Name` must be non-empty and contain no spaces; `line` must be a positive integer.
pub fn parse_location(text: &str) -> Option<Location> {
    let _ = text;
    todo!()
}

/// Resolves a location to a file inside `root`: first as an instance full name through the
/// sourcemap (its script file), else as a relative file path. `None` means "Not in this folder".
pub fn resolve_location(loc: &Location, sourcemap: Option<&Instance>, root: &Path) -> Option<PathBuf> {
    let _ = (loc, sourcemap, root);
    todo!()
}

/// The Instances tab (§4.8): loads the sourcemap, shows the tree (expansion and selection
/// kept by instance path across reloads), the legend row, and the states of §5 (no
/// sourcemap, unreadable sourcemap, script with no file, missing file).
pub struct InstanceTree {
    _private: (),
}

impl InstanceTree {
    pub fn new(root: &Path) -> Self {
        let _ = root;
        todo!()
    }

    /// The parsed sourcemap, if it loaded.
    pub fn sourcemap(&self) -> Option<&Instance> {
        todo!()
    }

    /// The watcher saw these paths change; reloads when the sourcemap or rustudio.toml is
    /// among them.
    pub fn on_changed(&mut self, paths: &[PathBuf]) {
        let _ = paths;
        todo!()
    }

    pub fn request_focus(&mut self) {
        todo!()
    }

    /// Draws the tab. Returns a script file to open (click or Enter on a script row).
    /// `active` is the file in the active tab.
    pub fn ui(&mut self, ui: &mut Ui, active: Option<&Path>) -> Option<PathBuf> {
        let _ = (ui, active);
        todo!()
    }
}
