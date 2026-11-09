//! Shared painters: every custom-drawn control and glyph (docs/ATOMACODE_DESIGN.md §4,
//! "Shared painters", §4.4–§4.8, §4.11, §4.16, §4.17).
//!
//! All decoration is painted with `egui::Painter`; no egui `Button` styling and no icon font.
//! Meshes get a 1px alpha-0 feather ring because egui does not anti-alias meshes.

use egui::text::LayoutJob;
use egui::{Color32, Id, Painter, Pos2, Rect, Response, Sense, Ui};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PillKind {
    Primary,
    Outlined,
    Danger,
    Ghost,
    Disabled,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PillSize {
    /// 24px tall, radius 12, padding 12.
    Inline,
    /// 32px tall, radius 16, padding 16.
    Hero,
}

/// A pill button (§4.11): instant hover/pressed colours, a 1.5px mint focus ring at 70%
/// offset 2px when focused. `Disabled` never reports clicks.
pub fn pill(ui: &mut Ui, label: &str, kind: PillKind, size: PillSize) -> Response {
    let _ = (ui, label, kind, size);
    todo!()
}

/// The hero primary pill with the metal ring (§4.17): the ring turns 90° over 500 ms
/// (cubic-in-out) on each hover-enter and is static otherwise.
pub fn hero_pill(ui: &mut Ui, id: Id, label: &str) -> Response {
    let _ = (ui, id, label);
    todo!()
}

/// An uppercase, letter-spaced micro label job (§4.6): semibold 10.5, `tracking` extra
/// letter spacing (1.2 normally, 2.4 for the hero label). Converts `text` to uppercase.
pub fn micro_job(text: &str, color: Color32, tracking: f32) -> LayoutJob {
    let _ = (text, color, tracking);
    todo!()
}

/// Allocates and paints a micro label with tracking 1.2.
pub fn micro_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let _ = (ui, text, color);
    todo!()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChipGlyph {
    /// Static dotted ring: 8 dots r 0.8 on a 3.5px circle, `TEXT_GUTTER` (§4.4 Waiting).
    DottedRing,
    /// Solid 6px dot.
    Dot(Color32),
    /// Painted folder outline, 10x8, 1.2px `TEXT_GUTTER` (§4.3).
    Folder,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChipStyle {
    /// `Color32::TRANSPARENT` for no fill.
    pub fill: Color32,
    /// `Color32::TRANSPARENT` for no border.
    pub border: Color32,
    pub text: Color32,
    /// Fill while hovered, if the chip reacts to hover.
    pub hover_fill: Option<Color32>,
}

/// A status chip (§4.3 folder chip, §4.4 link chip): `height` 18 or 20, radius height/2,
/// 8px horizontal padding, glyph slot, 6px gap, 12px text. `beam_t: Some(t)` with t in
/// 0..1 draws one frame of the connect beam lap (see [`beam`]). Draws the focus ring when
/// the response has focus and `sense` is clickable.
pub fn chip(
    ui: &mut Ui,
    height: f32,
    style: ChipStyle,
    glyph: ChipGlyph,
    text: &str,
    sense: Sense,
    beam_t: Option<f32>,
) -> Response {
    let _ = (ui, height, style, glyph, text, sense, beam_t);
    todo!()
}

/// Segmented two-option switch (§4.5): track 26px radius 13 `BG_TRACK` with a 1px
/// `LINE_HAIRLINE` inside; selected pill inset 2px, 22px, radius 11, `BG_PILL` with 1px
/// `LINE_STRONG`; selected label semibold `TEXT_PRIMARY`, others `TEXT_SECONDARY`
/// (`TEXT_PRIMARY` on hover). The pill slides over 160 ms cubic-out and its trailing edge
/// lags by `6 * sin(pi * p)` px. Left/Right keys switch while focused. Fills the available
/// width. Writes the new index into `selected` and returns the track response
/// (`changed()` is set when it switched).
pub fn segmented(ui: &mut Ui, id: Id, labels: [&str; 2], selected: &mut usize) -> Response {
    let _ = (ui, id, labels, selected);
    todo!()
}

/// Static warm arc (§4.9 tab strip, §4.17 heroes): a quadratic curve from
/// `(center_x - width/2, base_y)` to `(center_x + width/2, base_y)` whose middle is `sag`
/// px higher, `stroke` px wide in `PRIMARY_FILL`, alpha `peak_alpha * sin(pi*t)^1.5` along
/// it. `glow` adds a 6px pass at 10%. `spill_h > 0` paints a soft spill below the arc that
/// fades from `spill_alpha` to 0 vertically and with `sin(pi*t)` horizontally. 64 segments,
/// feathered mesh.
#[allow(clippy::too_many_arguments)]
pub fn arc(
    painter: &Painter,
    center_x: f32,
    base_y: f32,
    width: f32,
    sag: f32,
    stroke: f32,
    peak_alpha: f32,
    glow: bool,
    spill_h: f32,
    spill_alpha: f32,
) {
    let _ = (painter, center_x, base_y, width, sag, stroke, peak_alpha, glow, spill_h, spill_alpha);
    todo!()
}

/// Dotted Fibonacci-sphere orb (§4.16): `n_dots` on a unit sphere, rotated about Y by
/// `angle` (radians) with a fixed 20° tilt about X, projected orthographically into a
/// circle of `diameter`. Dot radius 0.7..1.2 (scaled by diameter/28) and alpha
/// `alpha.0..alpha.1` by depth.
pub fn orb(
    painter: &Painter,
    center: Pos2,
    diameter: f32,
    n_dots: usize,
    angle: f32,
    color: Color32,
    alpha: (f32, f32),
) {
    let _ = (painter, center, diameter, n_dots, angle, color, alpha);
    todo!()
}

/// One frame of the connect beam (§4.4) around a rounded rect: 1.5px core plus a 4px glow
/// at 25%; the head is at `cubic_out(t)` of the perimeter (clockwise from the top-left
/// corner's end); the tail covers 35% of the perimeter, coloured `BEAM` head to tail and
/// fading to alpha 0. The perimeter is sampled every 2px and drawn as one feathered mesh.
pub fn beam(painter: &Painter, rect: Rect, radius: f32, t: f32) {
    let _ = (painter, rect, radius, t);
    todo!()
}

/// Metal ring (§4.17): a 1.5px annulus 2px outside `rect`, per-vertex colour from the
/// `METAL` ramp (two cycles) at `angle + phase` (radians).
pub fn metal_ring(painter: &Painter, rect: Rect, radius: f32, phase: f32) {
    let _ = (painter, rect, radius, phase);
    todo!()
}

/// 1.5px `MINT` ring at 70% alpha, 2px outside `rect` (keyboard focus).
pub fn focus_ring(painter: &Painter, rect: Rect, radius: f32) {
    let _ = (painter, rect, radius);
    todo!()
}

/// 6x3.5 chevron of 1.5px lines centred on `center`, pointing right, or down when expanded.
pub fn chevron(painter: &Painter, center: Pos2, expanded: bool, color: Color32) {
    let _ = (painter, center, expanded, color);
    todo!()
}

/// Close cross: two 1.2px lines, 8px long, centred on `center`.
pub fn close_x(painter: &Painter, center: Pos2, color: Color32) {
    let _ = (painter, center, color);
    todo!()
}

/// 9px check mark, 1.5px stroke, at `alpha` (0..1).
pub fn check(painter: &Painter, center: Pos2, color: Color32, alpha: f32) {
    let _ = (painter, center, color, alpha);
    todo!()
}

/// Down chevron, 8px wide, 1.5px (the "new lines" chip).
pub fn down_chevron(painter: &Painter, center: Pos2, color: Color32) {
    let _ = (painter, center, color);
    todo!()
}

/// Output level glyphs (§4.14): filled 7px triangle for warnings, filled 7px circle for errors.
pub fn warn_glyph(painter: &Painter, center: Pos2) {
    let _ = (painter, center);
    todo!()
}

pub fn error_glyph(painter: &Painter, center: Pos2) {
    let _ = (painter, center);
    todo!()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileGlyph {
    /// `.luau` / `.lua`: filled 7x7 radius 2 `GLYPH_MODULE`.
    Luau,
    /// `.json`: 1.2px outline in `TEXT_SECONDARY`.
    Json,
    /// Anything else: filled `TEXT_DISABLED` (decorative).
    Other,
}

impl FileGlyph {
    pub fn for_path(path: &std::path::Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
            Some("luau" | "lua") => FileGlyph::Luau,
            Some("json") => FileGlyph::Json,
            _ => FileGlyph::Other,
        }
    }
}

pub fn file_glyph(painter: &Painter, center: Pos2, kind: FileGlyph) {
    let _ = (painter, center, kind);
    todo!()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassGlyph {
    /// Filled rounded square 9x9 radius 2, `GLYPH_SCRIPT`.
    Script,
    /// Filled circle d 9, `GLYPH_LOCAL`.
    LocalScript,
    /// Filled diamond 10x10, `GLYPH_MODULE`.
    ModuleScript,
    /// Outlined square 8x8, 1.2px `TEXT_GUTTER` (services, folders, models).
    Container,
    /// 4px dot, `TEXT_DISABLED`.
    Other,
}

impl ClassGlyph {
    pub fn for_class(class: &str) -> Self {
        match class {
            "Script" => ClassGlyph::Script,
            "LocalScript" => ClassGlyph::LocalScript,
            "ModuleScript" => ClassGlyph::ModuleScript,
            "DataModel" | "Folder" | "Model" | "Workspace" | "Configuration" => ClassGlyph::Container,
            c if c.ends_with("Service")
                || c.ends_with("Storage")
                || matches!(c, "Lighting" | "Players" | "StarterPlayer" | "StarterPlayerScripts"
                    | "StarterCharacterScripts" | "StarterGui" | "StarterPack" | "Teams" | "SoundService" | "Chat") =>
            {
                ClassGlyph::Container
            }
            _ => ClassGlyph::Other,
        }
    }
}

/// Instance class glyph (§4.8) in a 10px box; `dim` draws it at 40% (script with no file).
pub fn class_glyph(painter: &Painter, center: Pos2, glyph: ClassGlyph, dim: bool) {
    let _ = (painter, center, glyph, dim);
    todo!()
}
