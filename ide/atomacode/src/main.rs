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
#[cfg(test)]
mod bench;
mod buffer;
mod code_view;
mod commands;
mod diff;
mod editing;
mod editor;
mod files;
mod find;
mod folds;
mod format;
mod git;
mod index;
mod intel;
mod link;
mod lsp;
mod luau;
mod markdown;
mod output;
mod paint;
mod problems;
mod proc;
mod rpc;
mod rustudio;
mod scm;
mod search;
mod session;
mod settings;
mod terminal;
mod theme;
mod thread;

use std::path::PathBuf;

const USAGE: &str = "usage: atomacode [FOLDER] [--port N] [--screenshot OUT.ppm]";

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
}

fn main() -> eframe::Result {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(a) => a,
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
            .with_title("AtomaCode")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("the bundled icon is a PNG")),
        ..Default::default()
    };
    eframe::run_native(
        "AtomaCode",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            Ok(Box::new(app::App::new(cc, args)))
        }),
    )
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
    }

    #[test]
    fn bundled_icon_decodes() {
        let icon = eframe::icon_data::from_png_bytes(ICON).unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
    }
}
