//! The fonts the user may choose (ADR 0023, amended 2026-11-15): `[editor] font` for the
//! code and the terminal, `[window] font` for the rest. A setting is a family installed on
//! this system, or a path to a font file. A file is read and checked here, with the parser
//! egui uses, before egui gets it: egui stops the program on a font it can't read. Every
//! file is read on a thread, never in a frame, and a path that isn't on this computer is
//! refused before anything touches it (owner, 2026-11-15).

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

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
        .map_err(|e| format!("it is not a font Atoma Code can read ({e})"))?;
    let map = font.charmap();
    if ['a', 'Z', '0'].iter().any(|c| map.map(*c).is_none()) {
        return Err("it has no Latin letters or digits".to_owned());
    }
    Ok(())
}

/// Reads and checks face `index` of the file at `path`. Blocks: run it on a thread.
fn read(path: &Path, index: u32) -> Result<Face, String> {
    if on_network_drive(path) {
        return Err("it is on a network drive, and a font file must be on this computer".into());
    }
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

/// Why a font file's path is refused before anything touches it, if it is. A network path
/// (`\\server\share\x.ttf`) makes Windows connect to that server and offer the user's sign-in;
/// a device path (`\\?\`, `\\.\`) is not a plain file; a relative path would depend on the
/// folder AtomaCode started in. No file is opened here.
fn refused(setting: &str) -> Option<&'static str> {
    let sep = |c: char| c == '/' || c == '\\';
    let mut start = setting.chars();
    let network = "it is a network or device path, and a font file must be on this computer";
    if start.next().is_some_and(sep) && start.next().is_some_and(sep) {
        return Some(network);
    }
    let path = Path::new(setting);
    match path.components().next() {
        Some(Component::Prefix(p)) if !matches!(p.kind(), Prefix::Disk(_)) => Some(network),
        _ if !path.is_absolute() => Some("a font file is named by its full path"),
        _ => None,
    }
}

/// Whether `path` is on a drive letter mapped to a network share. Asks Windows about the
/// drive, not the file.
#[cfg(windows)]
fn on_network_drive(path: &Path) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(p)) = path.components().next() else {
        return false;
    };
    let Prefix::Disk(letter) = p.kind() else {
        return false;
    };
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: `root` is a NUL-terminated UTF-16 string that lives for the whole call, and
    // GetDriveTypeW only reads it.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    // DRIVE_REMOTE (WinBase.h), named here to keep windows-sys to one more feature.
    kind == 4
}

#[cfg(not(windows))]
fn on_network_drive(_: &Path) -> bool {
    false
}

/// What a font setting asks for, once known.
#[derive(Clone, Debug, PartialEq)]
pub enum Chosen {
    /// The setting is empty: AtomaCode's own font.
    Own,
    /// The regular face, and the bold one when the family has one.
    Font(Face, Option<Face>),
    /// Not known yet: the system's fonts are still being listed, or the file is being read.
    Waiting,
    /// It can't be used: why, as a sentence's end.
    Failed(String),
}

/// The fonts installed on this system, listed once, on a thread, when first asked for.
#[derive(Default)]
pub struct SystemFonts {
    rx: Option<Receiver<Vec<Family>>>,
    families: Option<Vec<Family>>,
    /// The font files being read on a thread, and those read, by the setting that named
    /// them. Kept only until the fonts are put to use ([`SystemFonts::forget`]).
    reads: HashMap<String, Reading>,
}

enum Reading {
    Busy(Receiver<Chosen>),
    Done(Chosen),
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

    /// What `setting` asks for: a path's file, or a family looked for in the list (started
    /// when it isn't yet). Its files are read on a thread: `Waiting` until they are, and
    /// `ctx` is woken then. A path that isn't on this computer is refused at once.
    pub fn resolve(&mut self, setting: &str, ctx: &egui::Context) -> Chosen {
        let setting = setting.trim();
        if setting.is_empty() {
            return Chosen::Own;
        }
        let path = is_path(setting);
        if let Some(why) = refused(setting).filter(|_| path) {
            return Chosen::Failed(format!("{setting} can't be used: {why}"));
        }
        match self.reads.get_mut(setting) {
            Some(Reading::Done(c)) => return c.clone(),
            Some(Reading::Busy(rx)) => {
                let c = match rx.try_recv() {
                    Ok(c) => c,
                    Err(TryRecvError::Empty) => return Chosen::Waiting,
                    Err(TryRecvError::Disconnected) => {
                        Chosen::Failed(format!("{setting} can't be used: it couldn't be read"))
                    }
                };
                self.reads
                    .insert(setting.to_owned(), Reading::Done(c.clone()));
                return c;
            }
            None => {}
        }
        let name = setting.to_owned();
        let job: Box<dyn FnOnce() -> Chosen + Send> = if path {
            Box::new(move || match read(Path::new(&name), 0) {
                Ok(face) => Chosen::Font(face, None),
                Err(e) => Chosen::Failed(format!("{name} can't be used: {e}")),
            })
        } else {
            self.start(ctx);
            let Some(list) = &self.families else {
                return Chosen::Waiting;
            };
            let Some(family) = list.iter().find(|f| f.name.eq_ignore_ascii_case(setting)) else {
                return Chosen::Failed(format!("no font named {setting} is installed"));
            };
            let family = family.clone();
            Box::new(move || {
                let face = |at: &(PathBuf, u32)| read(&at.0, at.1);
                match face(&family.regular) {
                    Ok(regular) => {
                        let bold = family.bold.as_ref().and_then(|b| face(b).ok());
                        Chosen::Font(regular, bold)
                    }
                    Err(e) => Chosen::Failed(format!("{} can't be used: {e}", family.name)),
                }
            })
        };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("font file".into())
            .spawn(move || {
                let _ = tx.send(job());
                ctx.request_repaint();
            });
        match started {
            Ok(_) => {
                self.reads.insert(setting.to_owned(), Reading::Busy(rx));
                Chosen::Waiting
            }
            Err(e) => Chosen::Failed(format!("{setting} can't be used: {e}")),
        }
    }

    /// Drops the files read, once their fonts are in use: a later change reads again.
    pub fn forget(&mut self) {
        self.reads.clear();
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

    /// Resolves `setting` as the app does each frame, until its file is read; fails after 10 s.
    fn settle(fonts: &mut SystemFonts, setting: &str, ctx: &egui::Context) -> Chosen {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match fonts.resolve(setting, ctx) {
                Chosen::Waiting => {}
                c => return c,
            }
            assert!(std::time::Instant::now() < until, "{setting} never read");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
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
        let good = good.to_string_lossy();
        // The file is read on a thread, not in this call: even a small local file waits.
        assert_eq!(fonts.resolve(&good, &ctx), Chosen::Waiting);
        let Chosen::Font(face, None) = settle(&mut fonts, &good, &ctx) else {
            panic!("a good file is a font");
        };
        assert_eq!((face.bytes.len(), face.index), (GEIST_MONO.len(), 0));
        // Read once: asked again, it is known at once, until it is forgotten.
        assert!(matches!(fonts.resolve(&good, &ctx), Chosen::Font(..)));
        fonts.forget();
        assert_eq!(fonts.resolve(&good, &ctx), Chosen::Waiting);
        assert!(matches!(
            settle(&mut fonts, &bad.to_string_lossy(), &ctx),
            Chosen::Failed(_)
        ));
        let missing = dir.join("none.ttf");
        assert!(matches!(
            settle(&mut fonts, &missing.to_string_lossy(), &ctx),
            Chosen::Failed(_)
        ));
        assert!(fonts.rx.is_none(), "a path needs no list");

        // A family is looked for in a list made from the files given here.
        let mut db = fontdb::Database::new();
        db.load_font_file(&*good).unwrap();
        fonts.families = Some(families(&db));
        let listed = fonts.families().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Geist Mono");
        assert!(listed[0].monospaced);
        assert!(matches!(
            settle(&mut fonts, "geist mono", &ctx),
            Chosen::Font(_, None)
        ));
        let Chosen::Failed(why) = fonts.resolve("No Such Font", &ctx) else {
            panic!("an unknown family fails");
        };
        assert_eq!(why, "no font named No Such Font is installed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A network or device path, or a relative one, is refused before any file is touched
    /// (owner, 2026-11-15): no thread starts, so Windows makes no connection.
    #[test]
    fn a_path_off_this_computer_is_refused_untouched() {
        let ctx = egui::Context::default();
        let mut fonts = SystemFonts::default();
        for setting in [
            r"\\127.0.0.1\share\x.ttf",
            r"\\server\share\x.ttf",
            "//server/share/x.ttf",
            r"\/server\share\x.ttf",
            r"\\?\C:\Windows\Fonts\consola.ttf",
            r"\\?\UNC\server\share\x.ttf",
            r"\\.\C:\x.ttf",
            "fonts/x.ttf",
            "x.ttf",
        ] {
            let Chosen::Failed(why) = fonts.resolve(setting, &ctx) else {
                panic!("{setting} is refused");
            };
            assert!(
                why.starts_with(&format!("{setting} can't be used: ")),
                "{why}"
            );
            assert!(fonts.reads.is_empty(), "{setting}: nothing is read");
        }
        assert!(refused(r"\\server\s\x.ttf").unwrap().contains("network"));
        assert!(refused("fonts/x.ttf").unwrap().contains("full path"));
        if cfg!(windows) {
            assert_eq!(refused(r"C:\Windows\Fonts\consola.ttf"), None);
            assert!(
                refused(r"C:x.ttf").is_some(),
                "relative to a drive's folder"
            );
            assert!(refused(r"\Windows\Fonts\x.ttf").is_some(), "no drive");
            assert!(!on_network_drive(Path::new(
                r"C:\Windows\Fonts\consola.ttf"
            )));
        } else {
            assert_eq!(refused("/usr/share/fonts/x.ttf"), None);
        }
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
