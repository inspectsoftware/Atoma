//! AtomaCode, the Atoma IDE (ADR 0005, design: docs/ATOMACODE_DESIGN.md).
//!
//! `atomacode [FOLDER] [--port N] [--screenshot OUT.ppm]`

// Release builds on Windows are GUI programs: started from the Start menu they open no
// console window. Their output still reaches a parent that redirects it (the smoke test does).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod acp;
mod agent;
mod agent_ui;
mod app;
mod awake;
#[cfg(test)]
mod bench;
mod board;
mod browser;
mod buffer;
mod checkpoint;
mod code_view;
mod commands;
mod dap;
mod debug;
mod diff;
mod editing;
mod editor;
mod ext;
mod ext_page;
mod ext_ui;
mod fileops;
mod files;
mod find;
mod folds;
mod fonts;
mod format;
mod git;
mod github;
mod grammar;
mod help;
mod icons;
mod index;
mod intel;
mod keywords;
mod link;
mod lsp;
mod luau;
mod markdown;
mod mcp;
mod openvsx;
mod output;
mod paint;
mod presence;
mod problems;
mod proc;
mod remote;
mod rpc;
mod rustudio;
mod scm;
mod screen;
mod search;
mod session;
mod settings;
mod settings_ui;
mod tasks;
mod terminal;
mod testrun;
mod theme;
mod thread;
mod toast;
mod vsix;
mod worktree;

use std::path::{Path, PathBuf};

const USAGE: &str = "usage: atomacode [FOLDER] [--port N] [--screenshot OUT.ppm] | --mcp-stdio";

/// The window and taskbar icon: the chrome mark (assets/).
const ICON: &[u8] = include_bytes!("../assets/mark-256.png");

/// Command-line arguments.
#[derive(Debug, Default, PartialEq)]
pub struct Args {
    /// Folder to open at start.
    pub folder: Option<PathBuf>,
    /// Port for the rustudio link (docs/RUSTUDIO_LINK.md).
    pub port: u16,
    /// Test harness: write a screenshot (binary PPM) once the UI has settled, then exit.
    pub screenshot: Option<PathBuf>,
}

impl Args {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut out = Args {
            port: link::DEFAULT_PORT,
            ..Default::default()
        };
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--port" => {
                    let v = it.next().ok_or("--port needs a number")?;
                    out.port = v
                        .parse()
                        .map_err(|_| format!("--port: not a port number: {v}"))?;
                }
                "--screenshot" => {
                    out.screenshot =
                        Some(it.next().ok_or("--screenshot needs a file path")?.into());
                }
                "-h" | "--help" => return Err(String::new()),
                s if s.starts_with("--") => return Err(format!("unknown option {s}")),
                _ if out.folder.is_none() => out.folder = Some(PathBuf::from(a)),
                _ => return Err(format!("unexpected argument {a}")),
            }
        }
        Ok(out)
    }

    /// The paths as given on the command line, made whole from `start`, the folder the
    /// program was started in: the program leaves that folder ([`leave_start_folder`]).
    fn rooted(mut self, start: &Path) -> Self {
        self.folder = self.folder.map(|f| start.join(f));
        self.screenshot = self.screenshot.map(|f| start.join(f));
        self
    }
}

/// On Windows, moves the process into the program's own folder and returns the folder it
/// was started in.
///
/// Windows looks for a library asked for by name in the current folder too, and the
/// terminal's crate asks for `conpty.dll` by name. Started in a downloaded project (`cd
/// project; atomacode .`), a `conpty.dll` in that project was loaded, and so run, with the
/// first terminal, whatever the trust gate said [measured with a marker library,
/// 2026-11-14]. The program's own folder is the first place Windows looks in any case, so
/// being there adds nothing to the search.
fn leave_start_folder() -> PathBuf {
    let start = std::env::current_dir().unwrap_or_default();
    if cfg!(windows)
        && let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let _ = std::env::set_current_dir(dir);
    }
    start
}

fn main() -> eframe::Result {
    // An agent runs this as its MCP server (ADR 0017): no window.
    if std::env::args().nth(1).as_deref() == Some("--mcp-stdio") {
        mcp::bridge();
        return Ok(());
    }
    // The taskbar and Windows' notifications know Atoma Code by its id (ADR 0026).
    toast::init();
    let start = leave_start_folder();
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(a) => a.rooted(&start),
        Err(e) => {
            if !e.is_empty() {
                eprintln!("atomacode: {e}");
            }
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    };
    proc::warm_up();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Atoma Code")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("the bundled icon is a PNG")),
        ..Default::default()
    };
    eframe::run_native(
        "AtomaCode",
        options,
        Box::new(move |_cc| Ok(Box::new(Boot::Start(Some(args))))),
    )
}

/// Builds the app once egui knows the OS theme, which arrives with the first frame
/// (ADR 0015). The print is set on that frame and the app built on the next, once the new
/// fonts are in, so nothing caches a layout in the wrong colours or font.
enum Boot {
    Start(Option<Args>),
    Chosen(Option<Args>),
    Running(Box<app::App>),
}

impl eframe::App for Boot {
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        match self {
            Boot::Running(app) => eframe::App::clear_color(app.as_ref(), visuals),
            _ => theme::BG_CODE().to_normalized_gamma_f32(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        match self {
            Boot::Start(args) => {
                // An extension's colour theme in use decides (ADR 0020 decision 8): a dark
                // code sheet in the light print would not read as one design.
                let themed = ext::chosen_theme_is_dark(
                    settings::config_dir().as_deref(),
                    settings::state_dir().as_deref(),
                );
                let dark = themed.unwrap_or_else(|| match settings::user_theme() {
                    settings::ThemeSetting::Light => false,
                    settings::ThemeSetting::Dark => true,
                    settings::ThemeSetting::System => ctx.system_theme() == Some(egui::Theme::Dark),
                });
                theme::choose(&ctx, dark);
                *self = Boot::Chosen(args.take());
                ctx.request_repaint();
            }
            Boot::Chosen(args) => {
                let mut app = Box::new(app::App::new(&ctx, args.take().unwrap_or_default()));
                eframe::App::ui(app.as_mut(), ui, frame);
                *self = Boot::Running(app);
            }
            Boot::Running(app) => eframe::App::ui(app.as_mut(), ui, frame),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(v: &[&str]) -> Result<Args, String> {
        Args::parse(v.iter().map(|s| s.to_string()))
    }

    #[test]
    fn args() {
        assert_eq!(parse(&[]).unwrap().port, link::DEFAULT_PORT);
        let a = parse(&["C:/game", "--port", "5000"]).unwrap();
        assert_eq!(a.folder, Some(PathBuf::from("C:/game")));
        assert_eq!(a.port, 5000);
        assert!(parse(&["--port", "x"]).is_err());
        assert!(parse(&["--port"]).is_err());
        assert!(parse(&["a", "b"]).is_err());
        assert!(parse(&["--nope"]).is_err());
        // Relative paths are made whole from the start folder; whole ones stay.
        let start = std::env::temp_dir();
        let a = parse(&["game", "--screenshot", "out.ppm"])
            .unwrap()
            .rooted(&start);
        assert_eq!(a.folder, Some(start.join("game")));
        assert_eq!(a.screenshot, Some(start.join("out.ppm")));
        let whole = start.join("elsewhere");
        let a = parse(&[&whole.to_string_lossy()])
            .unwrap()
            .rooted(Path::new("/x"));
        assert_eq!(a.folder, Some(whole));
    }

    #[test]
    fn bundled_icon_decodes() {
        let icon = eframe::icon_data::from_png_bytes(ICON).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
