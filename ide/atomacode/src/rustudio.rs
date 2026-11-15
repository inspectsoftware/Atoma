//! rustudio project support: detection, `sourcemap.json`, Output locations, and the
//! Instances tab (docs/ATOMACODE_DESIGN.md §4.8, docs/RUSTUDIO_LINK.md, ADR 0005).

use std::collections::HashSet;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use egui::{Id, Rect, Sense, Stroke, Ui, pos2, vec2};
use serde::Deserialize;

use crate::files::{self, RowGlyph, TreeAction, TreeRow};
use crate::paint::{self, ClassGlyph};
use crate::theme;

/// The studio's display name in the UI. One place to change it if the product is renamed.
pub const STUDIO_NAME: &str = "rustudio";

/// Where rustudio writes the sourcemap: `[sourcemap] path = "..."` in `root/rustudio.toml`
/// if present (a minimal line scan of that one table; no TOML crate), else
/// `root/sourcemap.json`. The configured path goes through [`contained_path`]; an escaping
/// path falls back to the default.
pub fn sourcemap_path(root: &Path) -> PathBuf {
    let default = root.join("sourcemap.json");
    let Ok(toml) = std::fs::read_to_string(root.join("rustudio.toml")) else {
        return default;
    };
    let mut in_table = false;
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_table = line == "[sourcemap]";
            continue;
        }
        let Some(value) = in_table
            .then(|| line.strip_prefix("path"))
            .flatten()
            .and_then(|r| r.trim_start().strip_prefix('='))
        else {
            continue;
        };
        let v = value.trim();
        let quote = v.chars().next().filter(|c| *c == '"' || *c == '\'');
        let Some(q) = quote else { continue };
        if let Some(end) = v[1..].find(q) {
            return contained_path(root, &v[1..1 + end]).unwrap_or(default);
        }
    }
    default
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

#[derive(Deserialize)]
struct RawInstance {
    name: String,
    #[serde(rename = "className")]
    class: String,
    #[serde(rename = "filePaths", default)]
    file_paths: Vec<String>,
    #[serde(default)]
    children: Vec<RawInstance>,
}

impl From<RawInstance> for Instance {
    fn from(r: RawInstance) -> Self {
        Instance {
            name: r.name,
            class: r.class,
            file_paths: r.file_paths,
            children: r.children.into_iter().map(Instance::from).collect(),
        }
    }
}

/// How deep a sourcemap's instances may nest.
pub const MAX_DEPTH: usize = 256;

/// Parses `sourcemap.json`. Unknown fields are ignored; a missing `name`/`className` is an
/// error. Instances nest up to [`MAX_DEPTH`] levels: deeper input is an error, not a stack
/// overflow.
pub fn parse_sourcemap(bytes: &[u8]) -> Result<Instance, String> {
    // Each instance level is an object and its `children` array.
    if json_depth(bytes) > 2 * MAX_DEPTH {
        return Err(format!("instances nest deeper than {MAX_DEPTH} levels"));
    }
    // With the depth bounded, serde_json's own limit (128 JSON levels) can go. The parse
    // recurses per level, so it gets a thread with room for that (a reservation, not memory).
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .name("sourcemap".into())
            .stack_size(64 << 20)
            .spawn_scoped(s, || {
                let mut de = serde_json::Deserializer::from_slice(bytes);
                de.disable_recursion_limit();
                let raw = RawInstance::deserialize(&mut de).map_err(|e| e.to_string())?;
                de.end().map_err(|e| e.to_string())?;
                Ok(Instance::from(raw))
            })
            .map_err(|e| format!("couldn't start reading it: {e}"))?
            .join()
            .map_err(|_| "reading it failed".to_owned())?
    })
}

/// The deepest `{`/`[` nesting in JSON text, not counting brackets inside strings.
fn json_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut max) = (0usize, 0usize);
    let (mut in_str, mut escaped) = (false, false);
    for &b in bytes {
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' | b'[' => {
                depth += 1;
                max = max.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    max
}

impl Instance {
    /// Resolves a Roblox full name such as `ServerScriptService.Main` or
    /// `ReplicatedStorage.Shared.Util` starting at this node's children (this node is the
    /// DataModel). Names may contain dots: at each level try the children whose name is a
    /// prefix of the remaining path followed by `.` or the end, longest first, backtracking.
    pub fn resolve(&self, full_name: &str) -> Option<&Instance> {
        let mut candidates: Vec<&Instance> = self
            .children
            .iter()
            .filter(|c| {
                full_name
                    .strip_prefix(c.name.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            })
            .collect();
        candidates.sort_by_key(|c| std::cmp::Reverse(c.name.len()));
        candidates.into_iter().find_map(|c| {
            let rest = &full_name[c.name.len()..];
            match rest.strip_prefix('.') {
                None => Some(c),
                Some(rest) => c.resolve(rest),
            }
        })
    }

    /// The first `.luau` or `.lua` entry of `file_paths`.
    pub fn script_file(&self) -> Option<&str> {
        self.file_paths
            .iter()
            .map(String::as_str)
            .find(|p| p.ends_with(".luau") || p.ends_with(".lua"))
    }
}

/// Joins an untrusted relative path onto `root` and returns it only if it stays inside
/// `root`: rejects absolute paths, drive prefixes, `..` components, and (when the file
/// exists) anything whose canonical path is outside the canonical root.
pub fn contained_path(root: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.starts_with(['/', '\\']) {
        return None;
    }
    let mut out = root.to_path_buf();
    for part in rel.split(['/', '\\']) {
        let mut comps = Path::new(part).components();
        match (comps.next(), comps.next()) {
            (None, _) => {} // empty segment, as in `a//b`
            (Some(Component::CurDir), None) => {}
            (Some(Component::Normal(n)), None) => out.push(n),
            _ => return None, // `..`, a drive or root, or a segment Rust splits further
        }
    }
    if out.exists() {
        let canon_root = std::fs::canonicalize(root).ok()?;
        let canon = std::fs::canonicalize(&out).ok()?;
        if !canon.starts_with(&canon_root) {
            return None;
        }
    }
    Some(out)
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

/// `name:digits` exactly, with a non-empty name without spaces and a positive line.
fn name_line(s: &str) -> Option<(&str, usize)> {
    let (name, digits) = s.rsplit_once(':')?;
    let line = digits_line(digits)?;
    (!name.is_empty() && !name.contains(char::is_whitespace)).then_some((name, line))
}

fn digits_line(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| *n > 0)
}

/// Finds the location in an Output line. Recognised forms (first match wins):
/// 1. `Full.Name:12: message` at the start (rustudio's error format, `error_origin`);
/// 2. `message — Full.Name:12` at the end (rustudio's print/warn format);
/// 3. `Script 'Full.Name', Line 12` (stack trace lines).
///
/// `Full.Name` must be non-empty and contain no spaces; `line` must be a positive integer.
pub fn parse_location(text: &str) -> Option<Location> {
    // 1. `Name:12:` at the start.
    let first = text.find(':');
    if let Some(c1) = first
        && let Some(c2) = text[c1 + 1..].find(':').map(|i| c1 + 1 + i)
        && let Some((name, line)) = name_line(&text[..c2])
    {
        return Some(Location {
            target: name.to_owned(),
            line,
            span: 0..c2,
        });
    }
    // 2. ` — Name:12` at the end.
    if let Some(dash) = text.rfind(" \u{2014} ") {
        let start = dash + " \u{2014} ".len();
        if let Some((name, line)) = name_line(text[start..].trim_end()) {
            return Some(Location {
                target: name.to_owned(),
                line,
                span: start..start + text[start..].trim_end().len(),
            });
        }
    }
    // 3. `Script 'Name', Line 12`.
    let at = text.find("Script '")?;
    let name_start = at + "Script '".len();
    let name_end = name_start + text[name_start..].find('\'')?;
    let name = &text[name_start..name_end];
    let rest = text[name_end + 1..].strip_prefix(", Line ")?;
    let digits_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    let line = digits_line(&rest[..digits_end])?;
    if name.is_empty() || name.contains(char::is_whitespace) {
        return None;
    }
    Some(Location {
        target: name.to_owned(),
        line,
        span: at..name_end + 1 + ", Line ".len() + digits_end,
    })
}

/// Resolves a location to a file inside `root`: first as an instance full name through the
/// sourcemap (its script file), else as a relative file path. `None` means "Not in this folder".
pub fn resolve_location(
    loc: &Location,
    sourcemap: Option<&Instance>,
    root: &Path,
) -> Option<PathBuf> {
    let via_sourcemap = sourcemap
        .and_then(|sm| sm.resolve(&loc.target))
        .and_then(Instance::script_file)
        .and_then(|f| contained_path(root, f));
    via_sourcemap.or_else(|| contained_path(root, &loc.target).filter(|p| p.is_file()))
}

/// The loaded sourcemap, or why there is none.
enum Load {
    /// The first read hasn't finished.
    Reading,
    Missing,
    Error(String),
    Loaded(Instance),
}

/// The Instances tab (§4.8): loads the sourcemap, shows the tree (expansion and selection
/// kept by instance path across reloads), the legend row, and the states of §5 (no
/// sourcemap, unreadable sourcemap, script with no file, missing file). The sourcemap is
/// read on a background thread; a reload keeps the old tree on screen until it lands.
pub struct InstanceTree {
    root: PathBuf,
    path: PathBuf,
    load: Load,
    /// The read in flight: when it started, and where its result arrives.
    reading: Option<(Instant, Receiver<Load>)>,
    ctx: egui::Context,
    /// Expanded instances by path key (names joined with `\0`).
    expanded: HashSet<String>,
    cursor: Option<String>,
    want_focus: bool,
    id: Id,
}

/// One flattened instance row.
struct Flat<'a> {
    depth: usize,
    key: String,
    node: &'a Instance,
}

fn load(path: &Path) -> Load {
    match std::fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Load::Missing,
        Err(e) => Load::Error(e.to_string()),
        Ok(bytes) => match parse_sourcemap(&bytes) {
            Ok(sm) => Load::Loaded(sm),
            Err(e) => Load::Error(e),
        },
    }
}

impl InstanceTree {
    /// Starts reading the folder's sourcemap; a finished read repaints `ctx`.
    pub fn new(root: &Path, ctx: &egui::Context) -> Self {
        let mut t = InstanceTree {
            load: Load::Reading,
            reading: None,
            ctx: ctx.clone(),
            path: sourcemap_path(root),
            root: root.to_path_buf(),
            expanded: HashSet::new(),
            cursor: None,
            want_focus: false,
            id: Id::unique(("instances", root)),
        };
        t.read();
        t
    }

    /// Reads `self.path` in the background. A read already in flight is dropped.
    fn read(&mut self) {
        let (tx, rx) = channel();
        let (path, ctx) = (self.path.clone(), self.ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("read sourcemap".into())
            .spawn(move || {
                let _ = tx.send(load(&path));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.reading = Some((Instant::now(), rx)),
            Err(e) => {
                self.reading = None;
                self.load = Load::Error(format!("couldn't start reading it: {e}"));
            }
        }
    }

    /// Takes a finished read. Call it each frame.
    pub fn poll(&mut self) {
        let Some((_, rx)) = &self.reading else { return };
        match rx.try_recv() {
            Ok(load) => self.load = load,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.load = Load::Error("reading it failed".to_owned());
            }
        }
        self.reading = None;
    }

    /// The parsed sourcemap, if it loaded.
    pub fn sourcemap(&self) -> Option<&Instance> {
        match &self.load {
            Load::Loaded(sm) => Some(sm),
            _ => None,
        }
    }

    /// The watcher saw these paths change; reloads when the sourcemap or rustudio.toml is
    /// among them.
    pub fn on_changed(&mut self, paths: &[PathBuf]) {
        let toml = self.root.join("rustudio.toml");
        if paths.iter().any(|p| *p == self.path || *p == toml) {
            self.path = sourcemap_path(&self.root);
            self.read();
        }
    }

    pub fn request_focus(&mut self) {
        self.want_focus = true;
    }

    /// The id that has keyboard focus while the tree does.
    pub fn id(&self) -> Id {
        self.id
    }

    fn flatten(&self) -> Vec<Flat<'_>> {
        fn walk<'a>(
            t: &InstanceTree,
            n: &'a Instance,
            key: &str,
            depth: usize,
            out: &mut Vec<Flat<'a>>,
        ) {
            for c in &n.children {
                let k = if key.is_empty() {
                    c.name.clone()
                } else {
                    format!("{key}\0{}", c.name)
                };
                let open = t.expanded.contains(&k);
                out.push(Flat {
                    depth,
                    key: k.clone(),
                    node: c,
                });
                if open {
                    walk(t, c, &k, depth + 1, out);
                }
            }
        }
        let mut out = Vec::new();
        if let Some(sm) = self.sourcemap() {
            walk(self, sm, "", 0, &mut out);
        }
        out
    }

    /// Draws the tab. Returns a script file to open (click or Enter on a script row).
    /// `active` is the file in the active tab.
    pub fn ui(&mut self, ui: &mut Ui, active: Option<&Path>) -> Option<PathBuf> {
        self.poll();
        let file_name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sm = match &self.load {
            Load::Reading => {
                if let Some((since, _)) = &self.reading {
                    files::loading_row(ui, &format!("Reading {file_name}…"), *since);
                }
                return None;
            }
            Load::Missing => {
                files::empty_state(
                    ui,
                    Some("No sourcemap"),
                    &[
                        &format!("{file_name} was not found in this folder."),
                        &format!(
                            "{STUDIO_NAME} writes it for the open project. The tree loads when the file appears."
                        ),
                    ],
                    None,
                );
                return None;
            }
            Load::Error(e) => {
                files::empty_state(
                    ui,
                    Some("Sourcemap error"),
                    &[&format!("{file_name} could not be read.")],
                    Some(e),
                );
                files::empty_state(
                    ui,
                    None,
                    &["Fix or regenerate the file. The tree reloads when it changes."],
                    None,
                );
                return None;
            }
            Load::Loaded(sm) => sm,
        };
        files::label_row(ui, &format!("Instances · {}", sm.name));

        let mut want_focus = std::mem::take(&mut self.want_focus);
        let flat = self.flatten();
        let rows: Vec<TreeRow<'_>> = flat
            .iter()
            .map(|f| {
                let n = f.node;
                let glyph = ClassGlyph::for_class(&n.class);
                let script = matches!(
                    glyph,
                    ClassGlyph::Script | ClassGlyph::LocalScript | ClassGlyph::ModuleScript
                );
                let full = f.key.replace('\0', ".");
                let file = n.script_file();
                let path = file.and_then(|p| contained_path(&self.root, p));
                let usable = path.as_ref().is_some_and(|p| p.is_file());
                let tooltip = if script {
                    Some(match (file, usable) {
                        (None, _) => "No file for this script in sourcemap.json".to_owned(),
                        (Some(f), false) => format!("File not found: {f}"),
                        (Some(f), true) => format!("{full} · {}\n{f}", n.class),
                    })
                } else {
                    Some(n.class.clone())
                };
                let colour = if script && !usable {
                    theme::TEXT_MUTED()
                } else if script {
                    if path.as_deref() == active {
                        theme::TEXT_PRIMARY()
                    } else {
                        theme::TEXT_SECONDARY()
                    }
                } else if glyph == ClassGlyph::Container {
                    theme::TEXT_CODE()
                } else {
                    theme::TEXT_MUTED()
                };
                TreeRow {
                    depth: f.depth,
                    label: &n.name,
                    colour,
                    glyph: RowGlyph::Class(glyph, script && !usable),
                    expandable: !n.children.is_empty(),
                    expanded: self.expanded.contains(&f.key),
                    dirty: false,
                    openable: script && usable,
                    tooltip,
                    message: false,
                    job: None,
                    badge: None,
                    git: None,
                }
            })
            .collect();

        // The legend row is pinned to the bottom; the tree takes the rest.
        let legend_h = 24.0;
        let avail = ui.available_rect_before_wrap();
        let tree_rect =
            Rect::from_min_max(avail.min, pos2(avail.right(), avail.bottom() - legend_h));
        let mut cursor = self
            .cursor
            .as_ref()
            .and_then(|c| flat.iter().position(|f| &f.key == c));
        let action = ui
            .scope_builder(egui::UiBuilder::new().max_rect(tree_rect), |ui| {
                files::tree_ui(ui, self.id, &rows, &mut cursor, &mut want_focus)
            })
            .inner;
        legend(
            ui,
            Rect::from_min_max(pos2(avail.left(), tree_rect.bottom()), avail.max),
        );

        let key_of = |i: usize| flat.get(i).map(|f| f.key.clone());
        let new_cursor = cursor.and_then(key_of);
        let open = match action {
            Some(TreeAction::Open(i)) => flat
                .get(i)
                .and_then(|f| f.node.script_file())
                .and_then(|p| contained_path(&self.root, p)),
            _ => None,
        };
        let toggle = match action {
            Some(TreeAction::Toggle(i)) => key_of(i),
            _ => None,
        };
        drop(rows);
        drop(flat);
        self.want_focus = want_focus;
        self.cursor = new_cursor.or(self.cursor.take());
        if let Some(k) = toggle
            && !self.expanded.remove(&k)
        {
            self.expanded.insert(k);
        }
        open
    }
}

/// The legend row (§4.8): glyphs at 8px with 11.5px muted labels, wrapping when narrow.
fn legend(ui: &mut Ui, rect: Rect) {
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(1.0, theme::LINE_HAIRLINE()),
    );
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 0.0))),
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(24.0);
                for (glyph, label) in [
                    (ClassGlyph::Script, "Script"),
                    (ClassGlyph::LocalScript, "Local"),
                    (ClassGlyph::ModuleScript, "Module"),
                    (ClassGlyph::Container, "Folder"),
                ] {
                    let (r, _) = ui.allocate_exact_size(vec2(14.0, 24.0), Sense::hover());
                    paint::class_glyph(ui.painter(), r.center(), glyph, false);
                    ui.add_space(-3.0);
                    ui.label(
                        egui::RichText::new(label)
                            .font(theme::ui_font(theme::CAPTION))
                            .color(theme::TEXT_MUTED()),
                    );
                    ui.add_space(4.0);
                }
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("atomacode-rs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    const SOURCEMAP: &str = r#"{"name":"Castle","className":"DataModel","extra":1,"children":[
        {"name":"ServerScriptService","className":"ServerScriptService","children":[
            {"name":"Main","className":"Script","filePaths":["src/server/Main.server.luau"]}]},
        {"name":"ReplicatedStorage","className":"ReplicatedStorage","children":[
            {"name":"Shared","className":"Folder","children":[
                {"name":"Util","className":"ModuleScript","filePaths":["src/shared/Util.json","src/shared/Util.luau"]}]},
            {"name":"Shared.Util","className":"ModuleScript","filePaths":["dotted.luau"]}]}]}"#;

    #[test]
    fn sourcemap_parses_and_resolves_dotted_names() {
        let sm = parse_sourcemap(SOURCEMAP.as_bytes()).unwrap();
        assert_eq!(sm.name, "Castle");
        let main = sm.resolve("ServerScriptService.Main").unwrap();
        assert_eq!(main.script_file(), Some("src/server/Main.server.luau"));
        // The longest matching name wins, and the shorter one is still reachable.
        let dotted = sm.resolve("ReplicatedStorage.Shared.Util").unwrap();
        assert_eq!(dotted.script_file(), Some("dotted.luau"));
        assert!(sm.resolve("ReplicatedStorage.Nope").is_none());
        assert!(parse_sourcemap(br#"{"className":"DataModel"}"#).is_err());
        // Hostile nesting is an error, not a stack overflow.
        let deep = "{\"name\":\"a\",\"className\":\"F\",\"children\":[".repeat(100_000);
        assert!(parse_sourcemap(deep.as_bytes()).is_err());
    }

    /// `levels` instances, each the only child of the one above.
    fn nested(levels: usize) -> String {
        let open = "{\"name\":\"a[{\\\"\",\"className\":\"Folder\",\"children\":[";
        let mut s = open.repeat(levels - 1);
        s.push_str("{\"name\":\"leaf\",\"className\":\"Script\",\"filePaths\":[\"x.luau\"]}");
        s.push_str(&"]}".repeat(levels - 1));
        s
    }

    #[test]
    fn sourcemaps_nest_to_the_limit_and_no_further() {
        // Brackets inside names don't count towards the depth.
        let sm = parse_sourcemap(nested(MAX_DEPTH).as_bytes()).unwrap();
        let mut n = &sm;
        let mut levels = 1;
        while let Some(c) = n.children.first() {
            n = c;
            levels += 1;
        }
        assert_eq!((levels, n.name.as_str()), (MAX_DEPTH, "leaf"));
        let e = parse_sourcemap(nested(MAX_DEPTH + 1).as_bytes()).unwrap_err();
        assert!(e.contains("256"), "{e}");
        assert_eq!(json_depth(br#"{"a":"\"[{","b":[[]]}"#), 3);
    }

    #[test]
    fn contained_paths_stay_inside() {
        let d = temp("contain");
        fs::create_dir_all(d.0.join("src")).unwrap();
        fs::write(d.0.join("src").join("a.luau"), "").unwrap();
        assert_eq!(
            contained_path(&d.0, "src/a.luau"),
            Some(d.0.join("src").join("a.luau"))
        );
        assert_eq!(
            contained_path(&d.0, "./src//a.luau"),
            Some(d.0.join("src").join("a.luau"))
        );
        for bad in ["", "/etc/passwd", "\\x", "../x", "src/../../x"] {
            assert_eq!(contained_path(&d.0, bad), None, "{bad}");
        }
        // Drive prefixes only mean anything on Windows; elsewhere `C:` is a plain name.
        if cfg!(windows) {
            for bad in ["C:/Windows", "C:x"] {
                assert_eq!(contained_path(&d.0, bad), None, "{bad}");
            }
        }
        // Not yet existing files inside are fine.
        assert!(contained_path(&d.0, "new/file.luau").is_some());
    }

    #[test]
    fn sourcemap_path_reads_the_table() {
        let d = temp("toml");
        assert_eq!(sourcemap_path(&d.0), d.0.join("sourcemap.json"));
        fs::write(
            d.0.join("rustudio.toml"),
            "[other]\npath = \"no.json\"\n\n[sourcemap]\nenabled = true\npath = 'out/map.json' # c\n",
        )
        .unwrap();
        assert_eq!(sourcemap_path(&d.0), d.0.join("out").join("map.json"));
        fs::write(
            d.0.join("rustudio.toml"),
            "[sourcemap]\npath = \"../evil.json\"\n",
        )
        .unwrap();
        assert_eq!(
            sourcemap_path(&d.0),
            d.0.join("sourcemap.json"),
            "escaping path ignored"
        );
    }

    #[test]
    fn locations_in_three_forms() {
        let l = parse_location("ServerScriptService.Main:12: attempt to index nil").unwrap();
        assert_eq!(
            (l.target.as_str(), l.line, l.span.clone()),
            ("ServerScriptService.Main", 12, 0..27)
        );
        let text = "hello world \u{2014} Workspace.Script:3";
        let l = parse_location(text).unwrap();
        assert_eq!((l.target.as_str(), l.line), ("Workspace.Script", 3));
        assert_eq!(&text[l.span.clone()], "Workspace.Script:3");
        let text = "  Script 'ReplicatedStorage.Util', Line 40 - function f";
        let l = parse_location(text).unwrap();
        assert_eq!((l.target.as_str(), l.line), ("ReplicatedStorage.Util", 40));
        assert_eq!(
            &text[l.span.clone()],
            "Script 'ReplicatedStorage.Util', Line 40"
        );
        let l = parse_location("src/server/Main.server.luau:7: boom").unwrap();
        assert_eq!(l.target, "src/server/Main.server.luau");
        for none in [
            "just text",
            "a b:12: spaced name",
            "Main:0: zero",
            "Main:x1: nan",
            "C:\\x:3",
        ] {
            assert_eq!(parse_location(none), None, "{none}");
        }
    }

    #[test]
    fn locations_resolve_through_the_sourcemap_or_as_paths() {
        let d = temp("resolve");
        fs::create_dir_all(d.0.join("src/server")).unwrap();
        fs::write(d.0.join("src/server/Main.server.luau"), "").unwrap();
        let sm = parse_sourcemap(SOURCEMAP.as_bytes()).unwrap();
        let loc = |t: &str| Location {
            target: t.into(),
            line: 1,
            span: 0..1,
        };
        assert_eq!(
            resolve_location(&loc("ServerScriptService.Main"), Some(&sm), &d.0),
            Some(d.0.join("src").join("server").join("Main.server.luau"))
        );
        assert!(resolve_location(&loc("src/server/Main.server.luau"), None, &d.0).is_some());
        assert_eq!(
            resolve_location(&loc("Workspace.Gone"), Some(&sm), &d.0),
            None
        );
        assert_eq!(resolve_location(&loc("../outside.luau"), None, &d.0), None);
    }

    impl InstanceTree {
        /// Waits for the read in flight.
        fn settle(&mut self) {
            while self.reading.is_some() {
                self.poll();
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn instance_tree_states_and_reload() {
        let d = temp("itree");
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut t = InstanceTree::new(&d.0, &ctx);
        assert!(matches!(t.load, Load::Reading));
        t.settle();
        assert!(matches!(t.load, Load::Missing));
        fs::write(d.0.join("sourcemap.json"), "{broken").unwrap();
        t.on_changed(&[d.0.join("sourcemap.json")]);
        t.settle();
        assert!(matches!(t.load, Load::Error(_)));
        fs::write(d.0.join("sourcemap.json"), SOURCEMAP).unwrap();
        t.on_changed(&[d.0.join("sourcemap.json")]);
        t.settle();
        assert_eq!(t.sourcemap().map(|s| s.name.as_str()), Some("Castle"));
        // A reload keeps the tree until the new read lands.
        t.on_changed(&[d.0.join("sourcemap.json")]);
        assert!(t.sourcemap().is_some());
        t.settle();
        assert_eq!(t.flatten().len(), 2, "top-level services, collapsed");
        t.expanded.insert("ReplicatedStorage".into());
        assert_eq!(t.flatten().len(), 4);
        // Draw every state headless.
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                t.ui(ui, None);
            });
            out.textures_delta.clear();
        }
    }
}
