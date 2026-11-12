//! Design tokens (docs/ATOMACODE_DESIGN.md §3), fonts and the egui style (§4.1).

use std::sync::Arc;

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow, Stroke};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

// Surfaces (§3.1).
pub const BG_CODE: Color32 = hex(0x0C0B0E);
pub const BG_PANEL: Color32 = hex(0x0F0E11);
pub const BG_TRACK: Color32 = hex(0x141316);
pub const BG_SURFACE: Color32 = hex(0x16151A);
pub const BG_RAISED: Color32 = hex(0x1B1A1F);
pub const BG_PILL: Color32 = hex(0x232227);
pub const BG_PILL_HOVER: Color32 = hex(0x2C2B2E);
pub const BG_DISABLED: Color32 = hex(0x1E1D22);
pub const CODE_CURRENT: Color32 = hex(0x1A191F);
pub const CODE_SELECTION: Color32 = hex(0x213229);
pub const CODE_JUMP: Color32 = hex(0x2A1A1D);

// Lines.
pub const LINE_HAIRLINE: Color32 = hex(0x232126);
pub const LINE_STRONG: Color32 = hex(0x34323A);
pub const LINE_HANDLE: Color32 = hex(0x3C393D);
pub const INDENT_GUIDE: Color32 = hex(0x1E1D21);

// Text.
pub const TEXT_PRIMARY: Color32 = hex(0xECEAE6);
pub const TEXT_CODE: Color32 = hex(0xD7D4CF);
pub const TEXT_SECONDARY: Color32 = hex(0xA6A2AB);
pub const TEXT_MUTED: Color32 = hex(0x8C8892);
/// Line numbers, chevrons and outline glyphs. Only on `BG_CODE` / `BG_PANEL` (§3.2 rules).
pub const TEXT_GUTTER: Color32 = hex(0x827E88);
pub const TEXT_DISABLED: Color32 = hex(0x5C5962);

// Accents and states.
pub const MINT: Color32 = hex(0x7EDCAA);
pub const MINT_DOT: Color32 = hex(0x8BD7B6);
pub const MINT_WASH: Color32 = hex(0x1C2620);
pub const PRIMARY_FILL: Color32 = hex(0xF3F1ED);
pub const PRIMARY_HOVER: Color32 = hex(0xFFFFFF);
pub const PRIMARY_PRESSED: Color32 = hex(0xDAD7D1);
pub const PRIMARY_TEXT: Color32 = hex(0x141316);
pub const WARN: Color32 = hex(0xE9B864);
pub const WARN_WASH: Color32 = hex(0x2A2216);
pub const WARN_LINE: Color32 = hex(0x5A4524);
pub const ERROR: Color32 = hex(0xF0918A);
pub const ERROR_WASH: Color32 = hex(0x241619);
pub const WINE: Color32 = hex(0x482A2D);
pub const LINK: Color32 = hex(0x7FD3EA);
pub const GLYPH_SCRIPT: Color32 = hex(0x7FD3EA);
pub const GLYPH_LOCAL: Color32 = hex(0x9CC2FF);
pub const GLYPH_MODULE: Color32 = hex(0xC49BFF);

/// Connect-beam colours, head first: mint, cyan, violet, magenta; the tail fades to alpha 0 (§4.4).
pub const BEAM: [Color32; 4] = [hex(0x7EDCAA), hex(0x5ED6E8), hex(0x8A6CFF), hex(0xE255C8)];
/// Metal ring ramp, two cycles around the hero pill (§4.17).
pub const METAL: [Color32; 4] = [hex(0xFFFFFF), hex(0xB9B6BE), hex(0x5A5760), hex(0xF3F1ED)];

// Luau syntax (§3.6).
pub const SYN_DEFAULT: Color32 = hex(0xD7D4CF);
pub const SYN_KEYWORD: Color32 = hex(0xC49BFF);
pub const SYN_STRING: Color32 = hex(0xE6C07B);
pub const SYN_NUMBER: Color32 = hex(0xF29CC8);
pub const SYN_COMMENT: Color32 = hex(0x9A96A1);
pub const SYN_FUNCTION: Color32 = hex(0x7FD3EA);
pub const SYN_BUILTIN: Color32 = hex(0x9CC2FF);
pub const SYN_TYPE: Color32 = hex(0x94D6C4);
pub const SYN_OPERATOR: Color32 = hex(0xA8A4AE);

// Sizes (§3.4, §3.5).
pub const CODE_SIZE: f32 = 14.0;
pub const CODE_LINE: f32 = 20.0;
pub const OUTPUT_SIZE: f32 = 12.5;
pub const OUTPUT_ROW: f32 = 18.0;
pub const TREE_ROW: f32 = 22.0;
pub const BODY: f32 = 13.0;
pub const SMALL: f32 = 12.0;
pub const CAPTION: f32 = 11.5;
pub const MICRO: f32 = 10.5;
pub const MICRO_TRACKING: f32 = 1.2;

/// egui font family name for the semibold UI face.
pub const SEMIBOLD: &str = "semibold";

pub fn ui_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Fonts are read from the system at start; each list is tried in order and a missing
/// file falls through to egui's built-in fonts (§3.5). No fonts are bundled.
const UI_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\segoeui.ttf",
    "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
    "/usr/share/fonts/opentype/inter/Inter-Regular.otf",
];
const UI_SEMIBOLD_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\seguisb.ttf",
    "/usr/share/fonts/truetype/inter/Inter-SemiBold.ttf",
    "/usr/share/fonts/opentype/inter/Inter-SemiBold.otf",
];
const MONO_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\CascadiaMono.ttf",
    r"C:\Windows\Fonts\CascadiaCode.ttf",
    r"C:\Windows\Fonts\consola.ttf",
    "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
];

fn first_readable(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let builtin_prop = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let builtin_mono = defs
        .families
        .get(&FontFamily::Monospace)
        .cloned()
        .unwrap_or_default();
    let mut semibold_chain = Vec::new();

    if let Some(bytes) = first_readable(UI_FONTS) {
        defs.font_data
            .insert("ui".into(), Arc::new(FontData::from_owned(bytes)));
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
    } else {
        eprintln!("atomacode: no system UI font found, using egui's built-in font");
    }
    if let Some(bytes) = first_readable(UI_SEMIBOLD_FONTS) {
        defs.font_data
            .insert("ui-semibold".into(), Arc::new(FontData::from_owned(bytes)));
        semibold_chain.push("ui-semibold".to_string());
    }
    if defs.font_data.contains_key("ui") {
        semibold_chain.push("ui".to_string());
    }
    semibold_chain.extend(builtin_prop);
    defs.families
        .insert(FontFamily::Name(SEMIBOLD.into()), semibold_chain);

    if let Some(bytes) = first_readable(MONO_FONTS) {
        defs.font_data
            .insert("mono".into(), Arc::new(FontData::from_owned(bytes)));
        let mut chain = vec!["mono".to_string()];
        chain.extend(builtin_mono);
        defs.families.insert(FontFamily::Monospace, chain);
    } else {
        eprintln!("atomacode: no system monospace font found, using egui's built-in font");
    }
    defs
}

/// Installs fonts and the dark style. Call once, before the first frame.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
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
            .insert(egui::TextStyle::Monospace, mono(CODE_SIZE));

        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 4.0);
        s.interact_size.y = 22.0;
        s.scroll = egui::style::ScrollStyle::thin();
        s.scroll.bar_width = 6.0;
        s.window_margin = Margin::same(20);

        style.interaction.tooltip_delay = 0.5;

        let v = &mut style.visuals;
        v.dark_mode = true;
        v.panel_fill = BG_PANEL;
        v.window_fill = BG_SURFACE;
        v.extreme_bg_color = BG_CODE;
        v.code_bg_color = BG_CODE;
        v.faint_bg_color = BG_RAISED;
        v.hyperlink_color = LINK;
        v.warn_fg_color = WARN;
        v.error_fg_color = ERROR;
        v.selection.bg_fill = CODE_SELECTION;
        v.selection.stroke = Stroke::new(1.0, TEXT_PRIMARY);
        v.text_cursor.stroke = Stroke::new(2.0, MINT);
        v.text_cursor.blink = false;
        v.window_stroke = Stroke::new(1.0, LINE_STRONG);
        v.window_corner_radius = egui::CornerRadius::same(16);
        v.window_shadow = Shadow {
            offset: [0, 12],
            blur: 32,
            spread: 0,
            color: Color32::from_black_alpha(153),
        };
        v.popup_shadow = v.window_shadow;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE_HAIRLINE);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_CODE);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_SECONDARY);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
        v.widgets.inactive.weak_bg_fill = BG_RAISED;
        v.widgets.hovered.weak_bg_fill = BG_PILL;
        v.widgets.active.weak_bg_fill = BG_PILL;
    });
}
