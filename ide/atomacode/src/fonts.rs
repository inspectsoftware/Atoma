//! The fonts the user may choose (ADR 0023, amended 2026-11-15): `[editor] font` for the
//! code and the terminal, `[window] font` for the rest. A setting is a family installed on
//! this system, or a path to a font file. A file is read and checked here, with the parser
//! egui uses, before egui gets it: egui stops the program on a font it can't read.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// The largest font file read.
const MAX_FONT: u64 = 64 << 20;

/// A font chosen and checked: its bytes and the face's index in them.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub bytes: Vec<u8>,
    pub index: u32,
}

/// One family installed on this system, with where its regular and bold faces are.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub name: String,
    /// Every face of it has letters of one width.
    pub monospaced: bool,
    regular: (PathBuf, u32),
    bold: Option<(PathBuf, u32)>,
}

/// Checks that `bytes` hold a face egui can draw text with: it parses, and it has the
/// letters and digits code and labels need.
pub fn check(bytes: &[u8], index: u32) -> Result<(), String> {
    use skrifa::MetadataProvider;
    let font = skrifa::FontRef::from_index(bytes, index)
        .map_err(|e| format!("it is not a font AtomaCode can read ({e})"))?;
    let map = font.charmap();
    if ['a', 'Z', '0'].iter().any(|c| map.map(*c).is_none()) {
        return Err("it has no Latin letters or digits".to_owned());
    }
    Ok(())
}

/// Reads and checks face `index` of the file at `path`.
fn read(path: &Path, index: u32) -> Result<Face, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FONT {
        return Err("the file is over 64 MB".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    check(&bytes, index)?;
    Ok(Face { bytes, index })
}

/// Whether a setting names a file rather than a family.
fn is_path(setting: &str) -> bool {
    let lower = setting.to_lowercase();
    setting.contains(['/', '\\'])
        || [".ttf", ".otf", ".ttc", ".otc"]
            .iter()
            .any(|x| lower.ends_with(x))
}

/// What a font setting asks for, once known.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    /// The setting is empty: AtomaCode's own font.
    Own,
    /// The regular face, and the bold one when the family has one.
    Font(Face, Option<Face>),
    /// The family is looked for: the system's fonts are still being listed.
    Waiting,
    /// It can't be used: why, as a sentence's end.
    Failed(String),
}

/// The fonts installed on this system, listed once, on a thread, when first asked for.
#[derive(Default)]
pub struct SystemFonts {
    rx: Option<Receiver<Vec<Family>>>,
    families: Option<Vec<Family>>,
}

impl SystemFonts {
    /// Starts listing the system's fonts, if that isn't started yet. `ctx` is woken when the
    /// list is ready.
    pub fn start(&mut self, ctx: &egui::Context) {
        if self.rx.is_some() || self.families.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("system fonts".into())
            .spawn(move || {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                let _ = tx.send(families(&db));
                ctx.request_repaint();
            });
        if started.is_ok() {
            self.rx = Some(rx);
        } else {
            self.families = Some(Vec::new());
        }
    }

    /// Takes in the list once it is ready. Returns whether it arrived in this call.
    pub fn poll(&mut self) -> bool {
        let Some(list) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return false;
        };
        self.rx = None;
        self.families = Some(list);
        true
    }

    /// The families, in name order, once they are listed.
    pub fn families(&self) -> Option<&[Family]> {
        self.families.as_deref()
    }

    /// What `setting` asks for: a path is read at once; a family is looked for in the
    /// list, which is started when it isn't yet.
    pub fn resolve(&mut self, setting: &str, ctx: &egui::Context) -> Chosen {
        let setting = setting.trim();
        if setting.is_empty() {
            return Chosen::Own;
        }
        if is_path(setting) {
            return match read(Path::new(setting), 0) {
                Ok(face) => Chosen::Font(face, None),
                Err(e) => Chosen::Failed(format!("{setting} can't be used: {e}")),
            };
        }
        self.start(ctx);
        let Some(list) = &self.families else {
            return Chosen::Waiting;
        };
        let Some(family) = list.iter().find(|f| f.name.eq_ignore_ascii_case(setting)) else {
            return Chosen::Failed(format!("no font named {setting} is installed"));
        };
        let face = |at: &(PathBuf, u32)| read(&at.0, at.1);
        match face(&family.regular) {
            Ok(regular) => {
                let bold = family.bold.as_ref().and_then(|b| face(b).ok());
                Chosen::Font(regular, bold)
            }
            Err(e) => Chosen::Failed(format!("{} can't be used: {e}", family.name)),
        }
    }
}

/// The families in `db`, each with its regular face (the one nearest weight 400, upright)
/// and its bold one (the nearest to 600 at 600 or over, upright). In name order.
fn families(db: &fontdb::Database) -> Vec<Family> {
    let mut by_name: std::collections::BTreeMap<String, Vec<&fontdb::FaceInfo>> =
        Default::default();
    for face in db.faces() {
        let Some((name, _)) = face.families.first() else {
            continue;
        };
        if face.style != fontdb::Style::Normal {
            continue;
        }
        by_name.entry(name.clone()).or_default().push(face);
    }
    let path = |face: &fontdb::FaceInfo| match &face.source {
        fontdb::Source::File(p) => Some((p.clone(), face.index)),
        _ => None,
    };
    by_name
        .into_iter()
        .filter_map(|(name, faces)| {
            let near = |want: u16| move |f: &&&fontdb::FaceInfo| f.weight.0.abs_diff(want);
            let regular = faces.iter().min_by_key(near(400))?;
            let bold = faces
                .iter()
                .filter(|f| f.weight.0 >= 600)
                .min_by_key(near(600))
                .and_then(|f| path(f));
            Some(Family {
                monospaced: faces.iter().all(|f| f.monospaced),
                regular: path(regular)?,
                bold,
                name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEIST_MONO: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");

    #[test]
    fn a_font_file_is_checked_before_egui_gets_it() {
        assert_eq!(check(GEIST_MONO, 0), Ok(()));
        assert!(check(GEIST_MONO, 1).is_err(), "it has one face");
        assert!(check(b"not a font", 0).unwrap_err().contains("not a font"));
        assert!(check(&GEIST_MONO[..200], 0).is_err(), "a cut-off file");
        // A path is a file; a name is a family.
        assert!(is_path("C:\\Fonts\\x.ttf") && is_path("fonts/x") && is_path("x.OTF"));
        assert!(!is_path("Cascadia Mono") && !is_path("JetBrains Mono NL"));
    }

    #[test]
    fn a_setting_is_resolved_to_a_checked_face() {
        let dir = std::env::temp_dir().join(format!("atomacode-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("mono.ttf");
        std::fs::write(&good, GEIST_MONO).unwrap();
        let bad = dir.join("bad.ttf");
        std::fs::write(&bad, b"nope").unwrap();
        let ctx = egui::Context::default();
        let mut fonts = SystemFonts::default();
        assert_eq!(fonts.resolve("  ", &ctx), Chosen::Own);
        let Chosen::Font(face, None) = fonts.resolve(&good.to_string_lossy(), &ctx) else {
            panic!("a good file is a font");
        };
        assert_eq!((face.bytes.len(), face.index), (GEIST_MONO.len(), 0));
        assert!(matches!(
            fonts.resolve(&bad.to_string_lossy(), &ctx),
            Chosen::Failed(_)
        ));
        let missing = dir.join("none.ttf");
        assert!(matches!(
            fonts.resolve(&missing.to_string_lossy(), &ctx),
            Chosen::Failed(_)
        ));
        assert!(fonts.rx.is_none(), "a path needs no list");

        // A family is looked for in a list made from the files given here.
        let mut db = fontdb::Database::new();
        db.load_font_file(&good).unwrap();
        fonts.families = Some(families(&db));
        let listed = fonts.families().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Geist Mono");
        assert!(listed[0].monospaced);
        assert!(matches!(
            fonts.resolve("geist mono", &ctx),
            Chosen::Font(_, None)
        ));
        let Chosen::Failed(why) = fonts.resolve("No Such Font", &ctx) else {
            panic!("an unknown family fails");
        };
        assert_eq!(why, "no font named No Such Font is installed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The real system's fonts: listed in a few seconds, and Consolas on Windows.
    #[test]
    #[ignore = "reads every font of this system: run by hand"]
    fn lists_this_systems_fonts() {
        let ctx = egui::Context::default();
        let mut fonts = SystemFonts::default();
        let started = std::time::Instant::now();
        fonts.start(&ctx);
        while !fonts.poll() {
            assert!(started.elapsed().as_secs() < 120, "no list in 2 minutes");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let list = fonts.families().unwrap();
        let mono = list.iter().filter(|f| f.monospaced).count();
        println!(
            "  {} families ({mono} monospaced) in {:?}",
            list.len(),
            started.elapsed()
        );
        if cfg!(windows) {
            assert!(matches!(
                fonts.resolve("Consolas", &ctx),
                Chosen::Font(_, Some(_))
            ));
        }
    }
}
