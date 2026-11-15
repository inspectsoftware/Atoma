//! AtomaCode's own icons (docs/ATOMACODE_DESIGN.md §3.7): line pictograms on a 14px grid,
//! drawn with the painter, so they are sharp at any scale and take the print's colours.
//!
//! Each icon is written as a path in a small SVG-like notation ([`art`]). They are
//! AtomaCode's own drawings: a moon for Luau, a gear for Rust, a cup for Java. No language's
//! or product's logo is copied.

use std::path::Path;
use std::sync::OnceLock;

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};

use crate::theme;

/// The grid every icon is drawn on, and the size it is painted at by default.
pub const GRID: f32 = 14.0;
/// Stroke width on the grid.
const LINE: f32 = 1.3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    // Files and folders.
    Folder,
    FolderOpen,
    File,
    Luau,
    Rust,
    Python,
    JavaScript,
    TypeScript,
    Go,
    C,
    Cpp,
    CSharp,
    Java,
    Html,
    Css,
    Json,
    Yaml,
    Toml,
    Markdown,
    Shell,
    Image,
    Lock,
    Git,
    Config,
    Archive,
    // Instances (§4.8).
    Script,
    LocalScript,
    ModuleScript,
    Part,
    // Completion kinds (§4.28).
    Function,
    Variable,
    Class,
    Keyword,
    Snippet,
    Word,
}

/// Every icon, in declaration order: `ALL[icon as usize] == icon`.
pub const ALL: [Icon; 35] = {
    use Icon::*;
    [
        Folder,
        FolderOpen,
        File,
        Luau,
        Rust,
        Python,
        JavaScript,
        TypeScript,
        Go,
        C,
        Cpp,
        CSharp,
        Java,
        Html,
        Css,
        Json,
        Yaml,
        Toml,
        Markdown,
        Shell,
        Image,
        Lock,
        Git,
        Config,
        Archive,
        Script,
        LocalScript,
        ModuleScript,
        Part,
        Function,
        Variable,
        Class,
        Keyword,
        Snippet,
        Word,
    ]
};

/// Letters shared by the initials: a J and a small C on the left half, an S on the right.
const J: &str = "M5.4 3.6v4.7C5.4 11.1 1.6 11.1 1.4 8.6";
const S: &str =
    "M12.4 4.9C11.6 3.2 8.1 3.2 8.1 5.2C8.1 7.5 12.6 6.5 12.6 8.8C12.6 10.9 8.8 10.9 7.9 9.1";
const SMALL_C: &str = "M6 5C5 3 1.3 3.1 1.3 7C1.3 10.9 5 10.9 6 9";

/// A page with a folded corner: the body of several icons.
const PAGE: &str = "M3.5 1.5h4.5l2.5 2.5v8.5h-7z M8 1.5v2.5h2.5";

impl Icon {
    /// The drawing, on the 14px grid: `M L H V C Q Z` as in SVG (lower case is relative),
    /// plus `O cx cy r` for a ring and `D cx cy r` for a disc.
    fn art(self) -> &'static [&'static str] {
        match self {
            Icon::Folder => &["M1.5 3.5h4l1.5 2h5.5v6.5h-11z"],
            Icon::FolderOpen => &["M1.5 12v-8.5h4l1.5 2h4v2 M1.5 12l2-4.5h9.5l-2 4.5z"],
            Icon::File => &[PAGE, "M5.5 7.5h3 M5.5 9.5h3"],
            // A crescent moon: Lua is the moon.
            Icon::Luau => &["M9.5 1.7C2.6 1.5 2.6 12.5 9.5 12.3C5.9 10.4 5.9 3.6 9.5 1.7z"],
            // A gear.
            Icon::Rust => &[
                "O7 7 3.3 D7 7 1.1",
                "M7 1.3v1.9 M7 10.8v1.9 M1.3 7h1.9 M10.8 7h1.9",
                "M2.97 2.97l1.34 1.34 M9.69 9.69l1.34 1.34 M11.03 2.97l-1.34 1.34 M4.31 9.69l-1.34 1.34",
            ],
            // A snake.
            Icon::Python => &[
                "M10.2 3.5H6.3C3.4 3.5 3.4 7 6.3 7h1.4C10.6 7 10.6 10.5 7.7 10.5H2.5",
                "D11 3.5 1",
            ],
            // A cup, steaming.
            Icon::Java => &[
                "M2.5 6.5h7v2.5c0 4-7 4-7 0z",
                "M9.5 7.3h.9c1.7 0 1.7 2.6 0 2.6h-.9",
                "M4.6 1.7c-.9 1 .9 1.6 0 2.8 M7.4 1.7c-.9 1 .9 1.6 0 2.8",
            ],
            Icon::Html => &["M4.7 4L1.7 7l3 3 M9.3 4l3 3-3 3 M8.2 2.7L5.8 11.3"],
            Icon::Css => &["M5.4 2.3l-1.1 9.4 M9.7 2.3l-1.1 9.4 M2.4 5.5h9.6 M2 8.5h9.6"],
            Icon::Json => &[
                "M5.5 2.3c-1.6 0-2.1.5-2.1 2v1.2c0 1-.5 1.5-1.6 1.5c1.1 0 1.6.5 1.6 1.5v1.2c0 1.5.5 2 2.1 2",
                "M8.5 2.3c1.6 0 2.1.5 2.1 2v1.2c0 1 .5 1.5 1.6 1.5c-1.1 0-1.6.5-1.6 1.5v1.2c0 1.5-.5 2-2.1 2",
            ],
            Icon::Yaml => &["M1.8 3.5h2 M5.8 3.5h6.4 M3.8 7h2 M7.8 7h4.4 M1.8 10.5h2 M5.8 10.5h5"],
            Icon::Toml => &["M5 2.5H2.5v9H5 M9 2.5h2.5v9H9", "D7 7 1.1"],
            // A capital M and an arrow down.
            Icon::Markdown => {
                &["M1.5 10.5v-7l2.5 3.2 2.5-3.2v7 M10.8 3.5v6.5 M8.6 8l2.2 2.4 2.2-2.4"]
            }
            // A prompt.
            Icon::Shell => &["M2 3.8l3.4 3.2-3.4 3.2 M7.2 10.5h4.8"],
            // A picture: hills and a sun.
            Icon::Image => &[
                "M1.5 2.5h11v9h-11z M1.5 10l3.2-3.4 2.6 2.7 1.9-1.8 3.3 3.3",
                "D9.4 5.2 1",
            ],
            Icon::Lock => &[
                "M3.5 6.5h7v5.5h-7z M5 6.5v-1.7c0-3.1 4-3.1 4 0v1.7",
                "D7 9.2 .9",
            ],
            // A branch.
            Icon::Git => &[
                "O4 3.2 1.4 O4 10.8 1.4 O10.2 5 1.4",
                "M4 4.6v4.8 M10.2 6.4c0 2.4-6.2 .8-6.2 3",
            ],
            // Sliders.
            Icon::Config => &[
                "M1.8 3.8h10.4 M1.8 7h10.4 M1.8 10.2h10.4",
                "D4.8 3.8 1.5 D9.2 7 1.5 D5.6 10.2 1.5",
            ],
            // A box with a lid.
            Icon::Archive => &["M1.5 2.5h11v2.5h-11z M2.5 5v6.5h9v-6.5 M5.5 7.5h3"],
            // A language with no picture of its own is its initials, drawn like the rest:
            // glyphs are painted, never taken from a font (§3.5).
            Icon::JavaScript => &[J, S],
            Icon::TypeScript => &["M1.2 3.6h5.2 M3.8 3.6v6.9", S],
            Icon::Go => &[
                "M6.1 5C5.1 3 1.3 3.1 1.3 7C1.3 10.9 5.2 10.9 6.2 9V7.2H4",
                "M10.3 3.6C7.2 3.6 7.2 10.4 10.3 10.4C13.4 10.4 13.4 3.6 10.3 3.6z",
            ],
            Icon::C => &["M10.6 4.7C9.2 2.2 3.4 2.3 3.4 7C3.4 11.7 9.2 11.8 10.6 9.3"],
            Icon::Cpp => &[SMALL_C, "M10.3 4.7v4.6 M8 7h4.6"],
            Icon::CSharp => &[
                SMALL_C,
                "M9.7 3.9l-.6 6.2 M12 3.9l-.6 6.2 M8 5.9h4.9 M7.7 8.1h4.9",
            ],
            // A page with a prompt: code that runs on the server.
            Icon::Script => &[PAGE, "M5.3 6.6l1.7 1.6-1.7 1.6"],
            // A screen: code that runs on the player's machine.
            Icon::LocalScript => &[
                "M1.5 2.5h11v7h-11z M7 9.5v2.5 M4.5 12h5",
                "M4.6 4.9l1.4 1.2-1.4 1.2",
            ],
            // Layers: code that others take from.
            Icon::ModuleScript => &[
                "M7 1.8l5.3 2.6-5.3 2.6-5.3-2.6z M1.7 7.2l5.3 2.6 5.3-2.6 M1.7 10l5.3 2.6 5.3-2.6",
            ],
            // A block.
            Icon::Part => {
                &["M7 1.6l4.7 2.7v5.4l-4.7 2.7-4.7-2.7v-5.4z M2.3 4.3l4.7 2.7 4.7-2.7 M7 7v5.4"]
            }
            // Brackets around a call.
            Icon::Function => &[
                "M5 2.2C2.3 4.6 2.3 9.4 5 11.8 M9 2.2C11.7 4.6 11.7 9.4 9 11.8",
                "D7 7 1.2",
            ],
            // A tag.
            Icon::Variable => &["M2 2.5h5l5 5-4.5 4.5-5.5-5.5z", "D5 5.3 1"],
            Icon::Class => &[
                "M7 1.8l5.3 2.6-5.3 2.6-5.3-2.6z M1.7 7.2l5.3 2.6 5.3-2.6 M1.7 10l5.3 2.6 5.3-2.6",
            ],
            // A key.
            Icon::Keyword => &["O4.4 7 2.5", "M6.9 7h5.3v2.4 M9.8 7v1.8"],
            // A sheet with a corner cut out: a piece to fill in.
            Icon::Snippet => &["M2.5 2.5h9v5.5l-3.5 3.5h-5.5z M8 11.5v-3.5h3.5"],
            // Words.
            Icon::Word => &["M2 4h10 M2 7h7 M2 10h9"],
        }
    }

    /// The icon of a file, from its name: a few whole names, then its ending.
    pub fn for_path(path: &Path) -> Icon {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name.starts_with(".git") {
            return Icon::Git;
        }
        let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
        match ext {
            "luau" | "lua" => Icon::Luau,
            "rs" => Icon::Rust,
            "py" | "pyi" | "pyw" => Icon::Python,
            "js" | "mjs" | "cjs" | "jsx" => Icon::JavaScript,
            "ts" | "mts" | "cts" | "tsx" => Icon::TypeScript,
            "go" => Icon::Go,
            "c" | "h" => Icon::C,
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "cu" => Icon::Cpp,
            "cs" => Icon::CSharp,
            "java" => Icon::Java,
            "html" | "htm" => Icon::Html,
            "css" | "scss" | "less" => Icon::Css,
            "json" | "jsonc" | "json5" => Icon::Json,
            "yaml" | "yml" => Icon::Yaml,
            "toml" => Icon::Toml,
            "md" | "markdown" => Icon::Markdown,
            "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" => Icon::Shell,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "icns" | "svg" => Icon::Image,
            "lock" => Icon::Lock,
            "zip" | "vsix" | "tar" | "gz" | "7z" | "rar" => Icon::Archive,
            "ini" | "cfg" | "conf" | "env" | "editorconfig" | "properties" => Icon::Config,
            _ => Icon::File,
        }
    }

    /// The colour a file's icon is drawn in: a hue per family of languages, ink for plain
    /// things. They are the print's own tokens, so each holds on Paper and on Negative.
    pub fn tint(self) -> Color32 {
        match self {
            Icon::Luau | Icon::CSharp | Icon::ModuleScript | Icon::Class => theme::GLYPH_MODULE(),
            Icon::Python | Icon::TypeScript | Icon::C | Icon::Cpp | Icon::Function => {
                theme::SYN_FUNCTION()
            }
            Icon::Go | Icon::Shell | Icon::LocalScript => theme::GLYPH_LOCAL(),
            Icon::Rust | Icon::Html | Icon::Git => theme::ERROR(),
            Icon::JavaScript | Icon::Java | Icon::Archive => theme::WARN(),
            Icon::Css | Icon::Yaml | Icon::Image => theme::SYN_NUMBER(),
            Icon::Script => theme::GLYPH_SCRIPT(),
            Icon::Keyword => theme::SYN_KEYWORD(),
            Icon::Json | Icon::Toml | Icon::Markdown | Icon::Variable | Icon::Snippet => {
                theme::TEXT_SECONDARY()
            }
            Icon::Folder
            | Icon::FolderOpen
            | Icon::File
            | Icon::Lock
            | Icon::Config
            | Icon::Part
            | Icon::Word => theme::TEXT_GUTTER(),
        }
    }
}

/// One drawn piece of an icon, in grid units.
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    /// An open line through these points.
    Line(Vec<Pos2>),
    /// A closed outline.
    Loop(Vec<Pos2>),
    Ring(Pos2, f32),
    Disc(Pos2, f32),
}

/// Segments a curve is cut into.
const CURVE_STEPS: usize = 10;

/// Reads the path notation of [`Icon::art`] into pieces, and says whether it read to the
/// end. A command it doesn't know, or one cut short, ends the drawing there: the tests
/// check that every icon reads whole.
fn parse(d: &str) -> (Vec<Piece>, bool) {
    let mut out = Vec::new();
    let mut pts: Vec<Pos2> = Vec::new();
    let mut cur = Pos2::ZERO;
    let mut cmd = ' ';
    let mut whole = true;
    let mut chars = d.chars().peekable();
    // The next number: digits with at most one dot, after an optional sign.
    let number = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| -> Option<f32> {
        while chars.peek().is_some_and(|c| *c == ' ' || *c == ',') {
            chars.next();
        }
        let mut s = String::new();
        if chars.peek() == Some(&'-') {
            s.push('-');
            chars.next();
        }
        let mut dot = false;
        while let Some(&c) = chars.peek() {
            if c.is_ascii_digit() || (c == '.' && !dot) {
                dot |= c == '.';
                s.push(c);
                chars.next();
            } else {
                break;
            }
        }
        s.parse().ok()
    };
    let flush = |pts: &mut Vec<Pos2>, out: &mut Vec<Piece>, closed: bool| {
        if pts.len() > 1 {
            let p = std::mem::take(pts);
            out.push(if closed {
                Piece::Loop(p)
            } else {
                Piece::Line(p)
            });
        }
        pts.clear();
    };
    loop {
        while chars.peek().is_some_and(|c| *c == ' ' || *c == ',') {
            chars.next();
        }
        let Some(&c) = chars.peek() else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            chars.next();
            if cmd == 'Z' || cmd == 'z' {
                flush(&mut pts, &mut out, true);
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let base = if rel { cur.to_vec2() } else { vec2(0.0, 0.0) };
        let point = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
            Some(pos2(number(chars)?, number(chars)?) + base)
        };
        // Anything that stops the reading early leaves through here.
        whole = false;
        match cmd.to_ascii_uppercase() {
            'M' => {
                let Some(p) = point(&mut chars) else { break };
                flush(&mut pts, &mut out, false);
                pts.push(p);
                cur = p;
                // More pairs after a move are lines.
                cmd = if rel { 'l' } else { 'L' };
            }
            'L' => {
                let Some(p) = point(&mut chars) else { break };
                pts.push(p);
                cur = p;
            }
            'H' => {
                let Some(x) = number(&mut chars) else { break };
                cur.x = if rel { cur.x + x } else { x };
                pts.push(cur);
            }
            'V' => {
                let Some(y) = number(&mut chars) else { break };
                cur.y = if rel { cur.y + y } else { y };
                pts.push(cur);
            }
            'C' => {
                let (Some(a), Some(b), Some(e)) =
                    (point(&mut chars), point(&mut chars), point(&mut chars))
                else {
                    break;
                };
                for k in 1..=CURVE_STEPS {
                    let t = k as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    let p = cur.to_vec2() * (u * u * u)
                        + a.to_vec2() * (3.0 * u * u * t)
                        + b.to_vec2() * (3.0 * u * t * t)
                        + e.to_vec2() * (t * t * t);
                    pts.push(p.to_pos2());
                }
                cur = e;
            }
            'Q' => {
                let (Some(a), Some(e)) = (point(&mut chars), point(&mut chars)) else {
                    break;
                };
                for k in 1..=CURVE_STEPS {
                    let t = k as f32 / CURVE_STEPS as f32;
                    let u = 1.0 - t;
                    let p = cur.to_vec2() * (u * u)
                        + a.to_vec2() * (2.0 * u * t)
                        + e.to_vec2() * (t * t);
                    pts.push(p.to_pos2());
                }
                cur = e;
            }
            'O' | 'D' => {
                let (Some(x), Some(y), Some(r)) =
                    (number(&mut chars), number(&mut chars), number(&mut chars))
                else {
                    break;
                };
                flush(&mut pts, &mut out, false);
                out.push(if cmd == 'O' {
                    Piece::Ring(pos2(x, y), r)
                } else {
                    Piece::Disc(pos2(x, y), r)
                });
            }
            _ => break,
        }
        whole = true;
    }
    flush(&mut pts, &mut out, false);
    (out, whole)
}

/// Each icon's pieces, read once.
fn pieces(icon: Icon) -> &'static [Piece] {
    static READ: OnceLock<Vec<Vec<Piece>>> = OnceLock::new();
    &READ.get_or_init(|| {
        ALL.iter()
            .map(|i| i.art().iter().flat_map(|d| parse(d).0).collect())
            .collect()
    })[icon as usize]
}

/// Paints `icon` at its 14px size, centred on `c`, in `colour`.
pub fn paint(p: &Painter, c: Pos2, icon: Icon, colour: Color32) {
    paint_sized(p, c, icon, GRID, colour);
}

/// Paints `icon` `size` px wide and tall, centred on `c`. Its corner is put on a whole
/// pixel, so the strokes drawn on half units stay sharp.
pub fn paint_sized(p: &Painter, c: Pos2, icon: Icon, size: f32, colour: Color32) {
    let k = size / GRID;
    let ppp = p.pixels_per_point();
    let corner = (c - vec2(size, size) / 2.0) * ppp;
    let origin = pos2(corner.x.round(), corner.y.round()) / ppp;
    let at = |q: Pos2| origin + q.to_vec2() * k;
    let stroke = Stroke::new(LINE * k, colour);
    for piece in pieces(icon) {
        match piece {
            Piece::Line(pts) => {
                p.add(Shape::line(pts.iter().map(|q| at(*q)).collect(), stroke));
            }
            Piece::Loop(pts) => {
                p.add(Shape::closed_line(
                    pts.iter().map(|q| at(*q)).collect(),
                    stroke,
                ));
            }
            Piece::Ring(q, r) => {
                p.circle_stroke(at(*q), r * k, stroke);
            }
            Piece::Disc(q, r) => {
                p.circle_filled(at(*q), r * k, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notation_reads_lines_curves_and_circles() {
        let read = |d: &str| {
            let (pieces, whole) = parse(d);
            assert!(whole, "{d}");
            pieces
        };
        assert_eq!(
            read("M1 2h3v-1l-2 .5z"),
            [Piece::Loop(vec![
                pos2(1.0, 2.0),
                pos2(4.0, 2.0),
                pos2(4.0, 1.0),
                pos2(2.0, 1.5)
            ])]
        );
        // A move starts a new line; pairs after it are lines; `-` and `.` start numbers.
        assert_eq!(
            read("M0 0 4 0M1 1L2-3 M5 5l.5.5"),
            [
                Piece::Line(vec![pos2(0.0, 0.0), pos2(4.0, 0.0)]),
                Piece::Line(vec![pos2(1.0, 1.0), pos2(2.0, -3.0)]),
                Piece::Line(vec![pos2(5.0, 5.0), pos2(5.5, 5.5)]),
            ]
        );
        assert_eq!(
            read("O7 7 3 D2 3 .5"),
            [
                Piece::Ring(pos2(7.0, 7.0), 3.0),
                Piece::Disc(pos2(2.0, 3.0), 0.5)
            ]
        );
        // A curve ends where it says, absolute or relative.
        let pieces = read("M2 2C2 6 6 6 6 2c0-1 1-1 1 0");
        let Piece::Line(c) = &pieces[0] else {
            panic!("a line");
        };
        assert_eq!(c.len(), 1 + 2 * CURVE_STEPS);
        assert_eq!(c[CURVE_STEPS], pos2(6.0, 2.0));
        assert_eq!(c[2 * CURVE_STEPS], pos2(7.0, 2.0));
        // Half way along a symmetric curve.
        assert!((c[CURVE_STEPS / 2].y - 5.0).abs() < 1e-4);
        // A drawing cut short keeps what was whole, and says it stopped.
        assert_eq!(
            parse("M1 1h2 L3"),
            (
                vec![Piece::Line(vec![pos2(1.0, 1.0), pos2(3.0, 1.0)])],
                false
            )
        );
        assert!(!parse("M1 1 X2 2").1, "an unknown command");
    }

    /// Every icon is in `ALL` at its own place, reads to the end, and stays on the grid with
    /// room for its stroke.
    #[test]
    fn every_icon_reads_whole_and_stays_on_the_grid() {
        for (i, icon) in ALL.iter().enumerate() {
            assert_eq!(*icon as usize, i, "{icon:?} is out of order in ALL");
            let read = pieces(*icon);
            assert!(!read.is_empty(), "{icon:?} draws nothing");
            for d in icon.art() {
                assert!(parse(d).1, "{icon:?} stops early: {d}");
            }
            let inside = |q: &Pos2, r: f32| {
                let lo = 0.6 + r;
                (lo..=GRID - lo).contains(&q.x) && (lo..=GRID - lo).contains(&q.y)
            };
            for piece in read {
                match piece {
                    Piece::Line(pts) | Piece::Loop(pts) => {
                        assert!(pts.iter().all(|q| inside(q, 0.0)), "{icon:?}: {pts:?}");
                    }
                    Piece::Ring(q, r) | Piece::Disc(q, r) => {
                        assert!(inside(q, *r), "{icon:?}: a circle at {q:?} r {r}");
                    }
                }
            }
        }
    }

    #[test]
    fn files_get_their_icon_by_name_and_ending() {
        let icon = |name: &str| Icon::for_path(Path::new(name));
        assert_eq!(icon("src/Main.server.luau"), Icon::Luau);
        assert_eq!(icon("lib.RS"), Icon::Rust);
        assert_eq!(icon("types.d.ts"), Icon::TypeScript);
        assert_eq!(icon("Cargo.lock"), Icon::Lock);
        assert_eq!(icon(".gitignore"), Icon::Git);
        assert_eq!(icon("notes.md"), Icon::Markdown);
        assert_eq!(icon("logo.PNG"), Icon::Image);
        assert_eq!(icon("Makefile"), Icon::File);
        assert_eq!(icon(".env"), Icon::Config);
        assert_eq!(icon("README"), Icon::File);
    }
}
