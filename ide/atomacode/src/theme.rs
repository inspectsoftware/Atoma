//! Design tokens (ADR 0015, docs/ATOMACODE_DESIGN.md §3), fonts and the egui style (§4.1).
//!
//! Two prints of one palette: Paper (light) and Negative (dark). [`choose`] picks one per
//! run, before the app is built, so every colour baked into a cached layout matches it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke, Theme};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

static NEGATIVE: AtomicBool = AtomicBool::new(false);

/// True when the Negative (dark) print is in use.
pub fn is_dark() -> bool {
    NEGATIVE.load(Ordering::Relaxed)
}

/// Where a context keeps its print's generation.
fn generation_id() -> egui::Id {
    egui::Id::unique("atomacode-print-generation")
}

/// How many times the print or the fonts were chosen for `ctx` (ADR 0015, amended
/// 2026-11-15). What keeps colours or text from when it was laid out (Markdown, Output,
/// Search) lays itself out again when this changes.
pub fn generation(ctx: &egui::Context) -> u64 {
    ctx.data(|d| d.get_temp::<u64>(generation_id()))
        .unwrap_or(0)
}

/// The print or the fonts of `ctx` changed.
fn new_generation(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        let g = d.get_temp::<u64>(generation_id()).unwrap_or(0);
        d.insert_temp(generation_id(), g + 1);
    });
}

fn set_dark(dark: bool) {
    NEGATIVE.store(dark, Ordering::Relaxed);
}

/// Each token is a function returning its Paper or Negative value.
macro_rules! tokens {
    ($($(#[$doc:meta])* $name:ident = $paper:literal, $negative:literal;)*) => {$(
        $(#[$doc])*
        #[allow(non_snake_case)]
        #[inline]
        pub fn $name() -> Color32 {
            if is_dark() { hex($negative) } else { hex($paper) }
        }
    )*};
}

tokens! {
    // Surfaces (§3.1): paper, its darker track and the lighter code sheet.
    BG_CODE = 0xF5F5F2, 0x0C0C0E;
    BG_PANEL = 0xECECE8, 0x111114;
    BG_TRACK = 0xE2E2DD, 0x17171B;
    BG_SURFACE = 0xF5F5F2, 0x17171B;
    BG_RAISED = 0xE2E2DD, 0x1C1C21;
    BG_PILL = 0xDCDDE8, 0x22232F;
    BG_PILL_HOVER = 0xD0D1DF, 0x2B2C3A;
    BG_DISABLED = 0xE4E4E0, 0x1A1A1E;
    CODE_CURRENT = 0xEAEAE6, 0x15151A;
    CODE_SELECTION = 0xD9DAF0, 0x272A4D;
    CODE_JUMP = 0xF2E1DC, 0x2A1916;

    // Lines: hairline rules, stronger rules, the ink line for handles and frames.
    LINE_HAIRLINE = 0xD3D3D8, 0x27282E;
    LINE_STRONG = 0xB4B5BE, 0x3C3D46;
    LINE_HANDLE = 0x83848F, 0x5F606B;
    INDENT_GUIDE = 0xE3E3E6, 0x1B1B20;

    // Ink.
    TEXT_PRIMARY = 0x141418, 0xE7E7E2;
    TEXT_CODE = 0x1E1E24, 0xD9D9D3;
    TEXT_SECONDARY = 0x3B3C45, 0xB8B9C0;
    TEXT_MUTED = 0x5E5F6A, 0x8E8F9A;
    /// Line numbers, chevrons and outline glyphs. Only on `BG_CODE` / `BG_PANEL` (§3.2 rules).
    TEXT_GUTTER = 0x66676F, 0x82838E;
    TEXT_DISABLED = 0x9A9BA4, 0x55565F;

    /// The one spot colour: caret, focus, live and selected states.
    ACCENT = 0x3A40C4, 0xA3A8FF;
    ACCENT_DOT = 0x3A40C4, 0xA3A8FF;
    ACCENT_WASH = 0xDEDFF2, 0x20223A;
    /// The primary button is ink.
    PRIMARY_FILL = 0x141418, 0xE7E7E2;
    PRIMARY_HOVER = 0x3B3C45, 0xFFFFFF;
    PRIMARY_PRESSED = 0x000000, 0xCFCFC9;
    PRIMARY_TEXT = 0xF5F5F2, 0x111114;
    WARN = 0x8A5A00, 0xE6AE48;
    WARN_WASH = 0xF1E8D4, 0x2A2216;
    WARN_LINE = 0xCDB27A, 0x5A4524;
    ERROR = 0xB83A24, 0xFF8A70;
    ERROR_WASH = 0xF3E2DD, 0x2A1816;
    ERROR_LINE = 0xDDA79B, 0x5A2C26;
    LINK = 0x3A40C4, 0xA3A8FF;
    GLYPH_SCRIPT = 0x3A40C4, 0xA3A8FF;
    GLYPH_LOCAL = 0x2E7D6E, 0x6FCFBB;
    GLYPH_MODULE = 0x8B4BA8, 0xC9A0E8;

    // Luau syntax (§3.6).
    SYN_DEFAULT = 0x1E1E24, 0xD9D9D3;
    SYN_KEYWORD = 0x4A2C8A, 0xC3A6FF;
    SYN_STRING = 0x3A40C4, 0xA3A8FF;
    SYN_NUMBER = 0x9A3B6E, 0xF0A0C8;
    SYN_COMMENT = 0x66676F, 0x8E8F9A;
    SYN_FUNCTION = 0x1F5F8B, 0x8EC7F0;
    SYN_BUILTIN = 0x3B3C45, 0xB8B9C0;
    SYN_TYPE = 0x2E6B60, 0x93D3C3;
    SYN_OPERATOR = 0x5E5F6A, 0xA6A7AF;
}

/// The code view's colours that an extension's colour theme replaces (ADR 0020 decision 8).
/// Only the code view reads them through [`code`]: every other surface keeps the tokens
/// above, so the rest of AtomaCode keeps its own design (ADR 0015).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Background,
    Foreground,
    CurrentLine,
    Selection,
    /// Line numbers.
    Gutter,
    Keyword,
    Str,
    Num,
    Comment,
    Function,
    Builtin,
    Type,
    Op,
}

/// The colour theme's value for each [`Code`], as `0xFF_RRGGBB`; 0 where it sets none.
static CODE: [std::sync::atomic::AtomicU32; 13] =
    [const { std::sync::atomic::AtomicU32::new(0) }; 13];

/// A code-view colour: the colour theme's, else AtomaCode's own token.
pub fn code(c: Code) -> Color32 {
    match CODE[c as usize].load(Ordering::Relaxed) {
        0 => match c {
            Code::Background => BG_CODE(),
            Code::Foreground => SYN_DEFAULT(),
            Code::CurrentLine => CODE_CURRENT(),
            Code::Selection => CODE_SELECTION(),
            Code::Gutter => TEXT_GUTTER(),
            Code::Keyword => SYN_KEYWORD(),
            Code::Str => SYN_STRING(),
            Code::Num => SYN_NUMBER(),
            Code::Comment => SYN_COMMENT(),
            Code::Function => SYN_FUNCTION(),
            Code::Builtin => SYN_BUILTIN(),
            Code::Type => SYN_TYPE(),
            Code::Op => SYN_OPERATOR(),
        },
        v => hex(v),
    }
}

/// Uses a colour theme's code-view colours from now on. What it doesn't list, and an empty
/// list, go back to AtomaCode's own.
pub fn set_code_colours(colours: &[(Code, Color32)]) {
    for slot in &CODE {
        slot.store(0, Ordering::Relaxed);
    }
    for (c, colour) in colours {
        let rgb = u32::from(colour.r()) << 16 | u32::from(colour.g()) << 8 | u32::from(colour.b());
        CODE[*c as usize].store(0xFF00_0000 | rgb, Ordering::Relaxed);
    }
}

/// Connect-beam colours, head first; the tail fades to alpha 0 (§4.4).
#[allow(non_snake_case)]
pub fn BEAM() -> [Color32; 4] {
    if is_dark() {
        [hex(0xA3A8FF), hex(0x8D92F0), hex(0x5D6080), hex(0x3C3D46)]
    } else {
        [hex(0x3A40C4), hex(0x6E74D8), hex(0x8E91AE), hex(0xB4B5BE)]
    }
}

/// Metal ring ramp, two cycles around the hero pill (§4.17).
#[allow(non_snake_case)]
pub fn METAL() -> [Color32; 4] {
    if is_dark() {
        [hex(0xFFFFFF), hex(0xB9B6BE), hex(0x5A5760), hex(0xF3F1ED)]
    } else {
        [hex(0xFFFFFF), hex(0xA7A8B2), hex(0x3B3C45), hex(0xE2E2DD)]
    }
}

// Sizes (§3.4, §3.5).
/// The code's default size, and the sizes `[editor] font_size` may take (ADR 0023).
pub const CODE_SIZE_DEFAULT: f32 = 14.0;
pub const CODE_SIZE_RANGE: std::ops::RangeInclusive<f32> = 8.0..=40.0;

/// The code's size in use, as `f32` bits: one for every code view, like the print.
static CODE_SIZE: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(CODE_SIZE_DEFAULT.to_bits());

/// The size of the code's text.
pub fn code_size() -> f32 {
    f32::from_bits(CODE_SIZE.load(Ordering::Relaxed))
}

/// The height of a line of code: 20 at the default 14, and in that proportion.
pub fn code_line() -> f32 {
    (code_size() * 10.0 / 7.0).round()
}

/// Sets the code's size from now on, kept inside [`CODE_SIZE_RANGE`].
pub fn set_code_size(size: f32) {
    let size = size.clamp(*CODE_SIZE_RANGE.start(), *CODE_SIZE_RANGE.end());
    CODE_SIZE.store(size.to_bits(), Ordering::Relaxed);
}

pub const OUTPUT_SIZE: f32 = 12.5;
pub const OUTPUT_ROW: f32 = 18.0;
pub const TREE_ROW: f32 = 22.0;
pub const BODY: f32 = 13.0;
pub const SMALL: f32 = 12.0;
pub const CAPTION: f32 = 11.5;
pub const MICRO: f32 = 10.0;
pub const MICRO_TRACKING: f32 = 0.4;

/// egui font family names beyond Proportional and Monospace.
pub const SEMIBOLD: &str = "semibold";
pub const LABEL: &str = "label";
pub const DISPLAY: &str = "display";

pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Martian Mono: the uppercase micro labels.
pub fn label(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(LABEL.into()))
}

/// Grenze Gotisch: the wordmark only.
pub fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(DISPLAY.into()))
}

/// The bundled faces (OFL, notices in installer/third-party).
const GEIST: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const GEIST_MONO: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const MARTIAN: &[u8] = include_bytes!("../assets/fonts/MartianMono-NrMd.ttf");
const GRENZE: &[u8] = include_bytes!("../assets/fonts/GrenzeGotisch-Bold.ttf");

/// The faces an SVG's text may use (openvsx.rs): AtomaCode's own, never the system's.
pub const BUNDLED_FONTS: [&[u8]; 3] = [GEIST, GEIST_SEMIBOLD, GEIST_MONO];

/// System faces after the bundled ones, for scripts Geist lacks; a missing file is skipped.
const UI_FALLBACK: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];
const MONO_FALLBACK: &[&str] = &[
    r"C:\Windows\Fonts\consola.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
];

/// The fonts the user chose (`fonts.rs`, ADR 0023): for the code and the terminal, and for
/// the rest of the window with its bold face. `None` is AtomaCode's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserFonts {
    pub code: Option<crate::fonts::Face>,
    pub ui: Option<(crate::fonts::Face, Option<crate::fonts::Face>)>,
}

static USER_FONTS: std::sync::Mutex<UserFonts> = std::sync::Mutex::new(UserFonts {
    code: None,
    ui: None,
});

/// Uses these fonts from now on: they are installed in `ctx` at once, and what keeps laid
/// out text lays out again. The same fonts again change nothing.
pub fn set_user_fonts(ctx: &egui::Context, chosen: UserFonts) {
    {
        let mut now = USER_FONTS.lock().unwrap_or_else(|e| e.into_inner());
        if *now == chosen {
            return;
        }
        *now = chosen;
    }
    ctx.set_fonts(fonts());
    new_generation(ctx);
}

fn first_readable(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let builtin =
        |defs: &FontDefinitions, f: FontFamily| defs.families.get(&f).cloned().unwrap_or_default();
    let builtin_prop = builtin(&defs, FontFamily::Proportional);
    let builtin_mono = builtin(&defs, FontFamily::Monospace);
    for (name, bytes) in [
        ("geist", GEIST),
        ("geist-semibold", GEIST_SEMIBOLD),
        ("geist-mono", GEIST_MONO),
        ("martian", MARTIAN),
        ("grenze", GRENZE),
    ] {
        defs.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let mut ui_tail = Vec::new();
    if let Some(bytes) = first_readable(UI_FALLBACK) {
        defs.font_data
            .insert("ui-fallback".into(), Arc::new(FontData::from_owned(bytes)));
        ui_tail.push("ui-fallback".to_string());
    }
    ui_tail.extend(builtin_prop);
    let mut mono_tail = Vec::new();
    if let Some(bytes) = first_readable(MONO_FALLBACK) {
        defs.font_data.insert(
            "mono-fallback".into(),
            Arc::new(FontData::from_owned(bytes)),
        );
        mono_tail.push("mono-fallback".to_string());
    }
    mono_tail.extend(builtin_mono);

    let chain = |head: &[&str], tail: &[String]| -> Vec<String> {
        head.iter()
            .map(|s| s.to_string())
            .chain(tail.iter().cloned())
            .collect()
    };
    // The user's fonts first, AtomaCode's after them for what they lack (ADR 0023).
    let user = USER_FONTS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut insert = |name: &str, face: &crate::fonts::Face| {
        let mut data = FontData::from_owned(face.bytes.clone());
        data.index = face.index;
        defs.font_data.insert(name.into(), Arc::new(data));
    };
    if let Some(face) = &user.code {
        insert("user-code", face);
    }
    if let Some((regular, bold)) = &user.ui {
        insert("user-ui", regular);
        insert("user-ui-bold", bold.as_ref().unwrap_or(regular));
    }
    let (ui, bold): (&[&str], &[&str]) = if user.ui.is_some() {
        (
            &["user-ui", "geist"],
            &["user-ui-bold", "geist-semibold", "geist"],
        )
    } else {
        (&["geist"], &["geist-semibold", "geist"])
    };
    let mono: &[&str] = if user.code.is_some() {
        &["user-code", "geist-mono"]
    } else {
        &["geist-mono"]
    };
    defs.families
        .insert(FontFamily::Proportional, chain(ui, &ui_tail));
    defs.families
        .insert(FontFamily::Name(SEMIBOLD.into()), chain(bold, &ui_tail));
    defs.families
        .insert(FontFamily::Monospace, chain(mono, &mono_tail));
    defs.families.insert(
        FontFamily::Name(LABEL.into()),
        chain(&["martian", "geist-mono"], &mono_tail),
    );
    defs.families.insert(
        FontFamily::Name(DISPLAY.into()),
        chain(&["grenze", "geist"], &ui_tail),
    );
    defs
}

/// Picks the print, then installs the fonts and its style: on the first frame (when egui
/// knows the OS theme), and again whenever the print changes. [`generation`] then tells the
/// caches with colours in them to lay out again.
pub fn choose(ctx: &egui::Context, dark: bool) {
    set_dark(dark);
    new_generation(ctx);
    let theme = if dark { Theme::Dark } else { Theme::Light };
    ctx.set_fonts(fonts());
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |style| {
        style
            .text_styles
            .insert(egui::TextStyle::Body, ui_font(BODY));
        style
            .text_styles
            .insert(egui::TextStyle::Button, ui_font(BODY));
        style
            .text_styles
            .insert(egui::TextStyle::Small, ui_font(SMALL));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, mono(CODE_SIZE_DEFAULT));

        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 4.0);
        s.interact_size.y = 22.0;
        s.scroll = egui::style::ScrollStyle::thin();
        s.scroll.bar_width = 6.0;
        s.window_margin = Margin::same(20);

        style.interaction.tooltip_delay = 0.5;

        let v = &mut style.visuals;
        v.dark_mode = dark;
        v.panel_fill = BG_PANEL();
        v.window_fill = BG_SURFACE();
        v.extreme_bg_color = BG_CODE();
        v.code_bg_color = BG_CODE();
        v.faint_bg_color = BG_RAISED();
        v.hyperlink_color = LINK();
        v.warn_fg_color = WARN();
        v.error_fg_color = ERROR();
        v.selection.bg_fill = CODE_SELECTION();
        v.selection.stroke = Stroke::new(1.0, TEXT_PRIMARY());
        v.text_cursor.stroke = Stroke::new(2.0, ACCENT());
        v.text_cursor.blink = false;
        v.window_stroke = Stroke::new(1.0, LINE_STRONG());
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        v.window_shadow = Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: Color32::from_black_alpha(if dark { 150 } else { 46 }),
        };
        v.popup_shadow = v.window_shadow;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::ZERO;
        }
        v.widgets.noninteractive.bg_fill = BG_PANEL();
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE_HAIRLINE());
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_CODE());
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY());
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY());
        v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY());
        v.widgets.inactive.bg_fill = BG_RAISED();
        v.widgets.inactive.weak_bg_fill = BG_RAISED();
        v.widgets.hovered.bg_fill = BG_PILL();
        v.widgets.hovered.weak_bg_fill = BG_PILL();
        v.widgets.active.bg_fill = BG_PILL();
        v.widgets.active.weak_bg_fill = BG_PILL();
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, LINE_STRONG());
        v.widgets.active.bg_stroke = Stroke::new(1.0, LINE_HANDLE());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the gutter slot is touched: other tests read the syntax colours, and all tests
    /// share these statics.
    #[test]
    fn a_colour_theme_replaces_only_what_it_lists() {
        let gutter = Color32::from_rgb(1, 2, 3);
        set_code_colours(&[(Code::Gutter, gutter)]);
        assert_eq!(code(Code::Gutter), gutter);
        assert_eq!(code(Code::Keyword), SYN_KEYWORD());
        assert_eq!(code(Code::Background), BG_CODE());
        set_code_colours(&[]);
        assert_eq!(code(Code::Gutter), TEXT_GUTTER());
    }

    // The print flag is global, so tests never flip it: other tests read tokens in parallel.
    #[test]
    fn bundled_fonts_load() {
        let defs = fonts();
        for f in ["geist", "geist-semibold", "geist-mono", "martian", "grenze"] {
            assert!(defs.font_data.contains_key(f), "{f}");
        }
        let ctx = egui::Context::default();
        ctx.set_fonts(defs);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for family in [label(10.0), display(20.0), mono(14.0), semibold(13.0)] {
                assert!(
                    ui.fonts_mut(|f| f.layout_no_wrap("Ab".into(), family, Color32::BLACK))
                        .size()
                        .x
                        > 0.0
                );
            }
        });
        out.textures_delta.clear();
    }
}
