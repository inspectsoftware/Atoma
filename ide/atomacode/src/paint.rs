//! Shared painters: every custom-drawn control and glyph (docs/ATOMACODE_DESIGN.md §4,
//! "Shared painters", §4.4–§4.8, §4.11, §4.16, §4.17).
//!
//! All decoration is painted with `egui::Painter`; no egui `Button` styling and no icon font.
//! Meshes get a 1px alpha-0 feather ring because egui does not anti-alias meshes.

use std::f32::consts::PI;

use egui::text::{LayoutJob, TextFormat};
use egui::{
    Color32, Id, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    pos2, vec2,
};

use crate::theme;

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
    /// 26px tall, padding 11.
    Inline,
    /// 34px tall, padding 16.
    Hero,
}

/// A button (§4.11, ADR 0015): square, its label an uppercase micro label, instant
/// hover/pressed colours, the accent focus ring when focused. `Disabled` never reports
/// clicks. Still called a pill after its v1 shape.
/// Gives a painted widget its screen-reader role and name (roadmap M13).
pub fn named(resp: &Response, role: egui::Role, name: &str, enabled: bool) {
    resp.widget_info(|| egui::WidgetInfo::labeled(role, enabled, name));
}

/// Names a text field for screen readers: egui gives its hint only as a placeholder.
pub fn name_input(resp: &Response, name: &str) {
    resp.ctx
        .accesskit_node_builder(resp.id, |n| n.set_label(name));
}

pub fn pill(ui: &mut Ui, label: &str, kind: PillKind, size: PillSize) -> Response {
    let (h, pad) = match size {
        PillSize::Inline => (26.0, 11.0),
        PillSize::Hero => (34.0, 16.0),
    };
    let galley = ui.fonts_mut(|f| {
        f.layout_job(micro_job(
            label,
            Color32::PLACEHOLDER,
            theme::MICRO_TRACKING,
        ))
    });
    let sense = match kind {
        PillKind::Disabled => Sense::hover(),
        _ => Sense::click(),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 2.0 * pad, h), sense);
    named(&resp, egui::Role::Button, label, kind != PillKind::Disabled);
    if ui.is_rect_visible(rect) {
        let enabled = kind != PillKind::Disabled;
        let (fill, border, text) = pill_colours(
            kind,
            enabled && resp.hovered(),
            enabled && resp.is_pointer_button_down_on(),
        );
        let p = ui.painter();
        p.rect_filled(rect, 0.0, fill);
        if border != Color32::TRANSPARENT {
            p.rect_stroke(rect, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
        }
        p.galley(rect.center() - galley.size() / 2.0, galley, text);
        if resp.has_focus() {
            focus_ring(p, rect, 0.0);
        }
    }
    resp
}

/// (fill, border, text) of a button in a state (§4.11, ADR 0015). Transparent means none.
/// Primary is an ink fill; Outlined and Danger sit on the sheet behind a hairline that
/// darkens on hover; Ghost has no border.
pub fn pill_colours(kind: PillKind, hovered: bool, pressed: bool) -> (Color32, Color32, Color32) {
    let none = Color32::TRANSPARENT;
    let fill = |rest: Color32, hover: Color32| {
        if pressed {
            theme::BG_PILL()
        } else if hovered {
            hover
        } else {
            rest
        }
    };
    let border = |rest: Color32| {
        if hovered || pressed {
            theme::LINE_HANDLE()
        } else {
            rest
        }
    };
    match kind {
        PillKind::Primary => {
            let fill = if pressed {
                theme::PRIMARY_PRESSED()
            } else if hovered {
                theme::PRIMARY_HOVER()
            } else {
                theme::PRIMARY_FILL()
            };
            (fill, none, theme::PRIMARY_TEXT())
        }
        PillKind::Outlined => (
            fill(theme::BG_SURFACE(), theme::BG_RAISED()),
            border(theme::LINE_STRONG()),
            theme::TEXT_PRIMARY(),
        ),
        PillKind::Danger => (
            fill(theme::BG_SURFACE(), theme::ERROR_WASH()),
            border(theme::ERROR_LINE()),
            theme::ERROR(),
        ),
        PillKind::Ghost => {
            let text = if hovered || pressed {
                theme::TEXT_PRIMARY()
            } else {
                theme::TEXT_SECONDARY()
            };
            (fill(none, theme::BG_RAISED()), none, text)
        }
        PillKind::Disabled => (theme::BG_DISABLED(), none, theme::TEXT_DISABLED()),
    }
}

/// The hero primary pill with the metal ring (§4.17): the ring turns 90° over 500 ms
/// (cubic-in-out) on each hover-enter and is static otherwise.
pub fn hero_pill(ui: &mut Ui, id: Id, label: &str) -> Response {
    let resp = pill(ui, label, PillKind::Primary, PillSize::Hero);
    let now = ui.input(|i| i.time);
    // (settled phase, start of the running quarter turn or -1, hovered last frame)
    let (mut base, mut start, was_hovered) =
        ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || (0.0f32, -1.0f64, false)));
    let running = start >= 0.0 && now - start < 0.5;
    if start >= 0.0 && !running {
        base += PI / 2.0;
        start = -1.0;
    }
    if resp.hovered() && !was_hovered {
        if start >= 0.0 {
            base += PI / 2.0; // finish the turn in progress at once
        }
        start = now;
    }
    let phase = if start >= 0.0 {
        let t = ((now - start) / 0.5).clamp(0.0, 1.0) as f32;
        ui.ctx().request_repaint();
        base + PI / 2.0 * egui::emath::easing::cubic_in_out(t)
    } else {
        base
    };
    ui.data_mut(|d| d.insert_temp(id, (base, start, resp.hovered())));
    metal_ring(ui.painter(), resp.rect, 0.0, phase);
    resp
}

/// An uppercase micro label job (§4.6, ADR 0015): Martian Mono 10, `tracking` extra letter
/// spacing (`MICRO_TRACKING` normally, more for the hero label). Converts `text` to uppercase.
pub fn micro_job(text: &str, color: Color32, tracking: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0,
        TextFormat {
            font_id: theme::label(theme::MICRO),
            color,
            extra_letter_spacing: tracking,
            ..Default::default()
        },
    );
    job
}

/// The chrome mark (assets/mark-256.png) as a texture, decoded once per context.
pub fn mark(ctx: &egui::Context) -> egui::TextureHandle {
    let id = Id::unique("atomacode-mark");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let icon = eframe::icon_data::from_png_bytes(crate::ICON).expect("the bundled icon is a PNG");
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    let t = ctx.load_texture("atomacode-mark", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Paints the mark fitted to `rect`.
pub fn paint_mark(ui: &Ui, rect: Rect) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter()
        .image(mark(ui.ctx()).id(), rect, uv, Color32::WHITE);
}

/// Allocates and paints a micro label with tracking 1.2.
pub fn micro_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui.fonts_mut(|f| f.layout_job(micro_job(text, color, theme::MICRO_TRACKING)));
    let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    resp
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ChipGlyph {
    /// Static dotted ring: 8 dots r 0.8 on a 3.5px circle, `TEXT_GUTTER` (§4.4 Waiting).
    DottedRing,
    /// Solid 6px dot.
    Dot(Color32),
    /// Painted folder outline, 10x8, 1.2px `TEXT_GUTTER` (§4.3).
    Folder,
    /// A down chevron: the chip opens a menu (the Output channel chip).
    Chevron,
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
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::ui_font(theme::SMALL), style.text);
    let slot = if glyph == ChipGlyph::Folder {
        10.0
    } else {
        8.0
    };
    let size = vec2(8.0 + slot + 6.0 + galley.size().x + 8.0, height);
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if sense.senses_click() {
        named(&resp, egui::Role::Button, text, true);
    }
    let p = ui.painter();
    let r = 0.0;
    let fill = match style.hover_fill {
        Some(h) if resp.hovered() => h,
        _ => style.fill,
    };
    p.rect_filled(rect, r, fill);
    if style.border != Color32::TRANSPARENT {
        p.rect_stroke(rect, r, Stroke::new(1.0, style.border), StrokeKind::Inside);
    }
    let gc = pos2(rect.left() + 8.0 + slot / 2.0, rect.center().y);
    match glyph {
        ChipGlyph::DottedRing => {
            for k in 0..8 {
                let a = k as f32 * PI / 4.0;
                p.circle_filled(gc + 3.5 * vec2(a.cos(), a.sin()), 0.8, theme::TEXT_GUTTER());
            }
        }
        ChipGlyph::Dot(c) => {
            p.rect_filled(Rect::from_center_size(gc, vec2(6.0, 6.0)), 0.0, c);
        }
        ChipGlyph::Folder => {
            let o = gc - vec2(5.0, 4.0);
            let pts = [
                (0.0, 8.0),
                (0.0, 0.5),
                (3.5, 0.5),
                (4.5, 1.8),
                (10.0, 1.8),
                (10.0, 8.0),
            ]
            .iter()
            .map(|&(x, y)| o + vec2(x, y))
            .collect();
            p.add(Shape::closed_line(
                pts,
                Stroke::new(1.2, theme::TEXT_GUTTER()),
            ));
        }
        ChipGlyph::Chevron => down_chevron(p, gc, theme::TEXT_GUTTER()),
    }
    p.galley(
        pos2(
            rect.left() + 8.0 + slot + 6.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        style.text,
    );
    if let Some(t) = beam_t {
        beam(p, rect, r, t);
    }
    if sense.senses_click() {
        if resp.has_focus() {
            focus_ring(p, rect, r);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    resp
}

/// A side view's glyph in the icon switch (§4.5, ADR 0008), about 14px.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ViewGlyph {
    Files,
    Instances,
    Search,
    /// A branch: two 3px dots joined by a 1.5px curve (ADR 0008, M9).
    SourceControl,
    /// Three 5px blocks in an L and a fourth lifted off the corner (ADR 0020).
    Extensions,
}

/// Paints `g` centred on `c`.
pub fn view_glyph(p: &Painter, c: Pos2, g: ViewGlyph, colour: Color32) {
    let stroke = Stroke::new(1.3, colour);
    match g {
        ViewGlyph::Files => {
            let o = c - vec2(7.0, 5.5);
            let pts = [
                (0.0, 11.0),
                (0.0, 0.6),
                (4.9, 0.6),
                (6.3, 2.5),
                (14.0, 2.5),
                (14.0, 11.0),
            ]
            .iter()
            .map(|&(x, y)| o + vec2(x, y))
            .collect();
            p.add(Shape::closed_line(pts, stroke));
        }
        ViewGlyph::Instances => {
            let square = |x: f32, y: f32| Rect::from_min_size(c + vec2(x, y), vec2(4.5, 4.5));
            p.rect_filled(square(-6.5, -6.5), 1.2, colour);
            p.rect_filled(square(1.0, -2.0), 1.2, colour);
            p.rect_filled(square(1.0, 3.5), 1.2, colour);
            let x = c.x - 4.25;
            p.line_segment([pos2(x, c.y - 2.0), pos2(x, c.y + 5.75)], stroke);
            p.line_segment([pos2(x, c.y + 0.25), c + vec2(1.0, 0.25)], stroke);
            p.line_segment([pos2(x, c.y + 5.75), c + vec2(1.0, 5.75)], stroke);
        }
        ViewGlyph::Search => {
            p.circle_stroke(c - vec2(1.5, 1.5), 4.5, Stroke::new(1.5, colour));
            p.line_segment(
                [c + vec2(1.8, 1.8), c + vec2(5.5, 5.5)],
                Stroke::new(1.5, colour),
            );
        }
        ViewGlyph::SourceControl => {
            let (a, b) = (c + vec2(-3.5, -4.5), c + vec2(3.5, 4.5));
            p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [a, a + vec2(0.0, 6.0), b + vec2(0.0, -6.0), b],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.5, colour),
            ));
            p.circle_filled(a, 1.5, colour);
            p.circle_filled(b, 1.5, colour);
        }
        ViewGlyph::Extensions => {
            let block = |x: f32, y: f32| Rect::from_min_size(c + vec2(x, y), vec2(5.0, 5.0));
            p.rect_filled(block(-7.0, -4.5), 1.2, colour);
            p.rect_filled(block(-7.0, 1.5), 1.2, colour);
            p.rect_filled(block(-1.0, 1.5), 1.2, colour);
            p.rect_filled(block(1.5, -7.0), 1.2, colour);
        }
    }
}

/// The segmented switch (§4.5): track 26px radius 13 `BG_TRACK` with a 1px `LINE_HAIRLINE`
/// inside; selected pill inset 2px, 22px, radius 11, `BG_PILL` with 1px `LINE_STRONG`. One
/// equal segment per entry, each a glyph (`TEXT_PRIMARY` when selected or hovered, else
/// `TEXT_SECONDARY`) with its text as the tooltip. The pill slides over 160 ms cubic-out and
/// its trailing edge lags by `6 * sin(pi * p)` px. Left/Right keys switch while focused.
/// Fills the available width. Writes the new index into `selected` and returns the track
/// response (`changed()` is set when it switched). With `active` false no segment is drawn
/// as selected: what the switch chooses between is hidden.
pub fn segmented(
    ui: &mut Ui,
    id: Id,
    segments: &[(ViewGlyph, &str)],
    selected: &mut usize,
    active: bool,
) -> Response {
    let n = segments.len().max(1);
    let width = (ui.max_rect().right() - ui.cursor().min.x).max(0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    let mut resp = ui.interact(rect, id, Sense::click());
    let before = *selected;
    let index_at = |x: f32| (((x - rect.left()) / rect.width() * n as f32) as usize).min(n - 1);
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *selected = index_at(pos.x);
    }
    if resp.has_focus() {
        let filter = egui::EventFilter {
            horizontal_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let (l, r) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        if l {
            *selected = selected.saturating_sub(1);
        } else if r {
            *selected = (*selected + 1).min(n - 1);
        }
    }
    *selected = (*selected).min(n - 1);
    if *selected != before {
        resp.mark_changed();
    }
    if let Some((_, name)) = segments.get(*selected) {
        named(&resp, egui::Role::TabList, name, true);
    }
    // Linear position from egui, eased here: (from, to) is recorded when the target changes.
    let target = *selected as f32;
    let ctx = ui.ctx().clone();
    let x = ctx.animate_value_with_time(id, target, 0.16);
    let span_id = id.with("span");
    let (mut from, to) = ctx
        .data(|d| d.get_temp::<(f32, f32)>(span_id))
        .unwrap_or((target, target));
    if to != target {
        from = x;
        ctx.data_mut(|d| d.insert_temp(span_id, (x, target)));
    }
    let lin = if (target - from).abs() < 1e-3 {
        1.0
    } else {
        ((x - from) / (target - from)).clamp(0.0, 1.0)
    };
    let t = egui::emath::easing::cubic_out(lin);
    let pos = from + t * (target - from);
    let p = ui.painter();
    p.rect_filled(rect, 0.0, theme::BG_TRACK());
    p.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, theme::LINE_HAIRLINE()),
        StrokeKind::Inside,
    );
    let (x0, x1) = segment_pill_edges(
        rect.left() + 2.0,
        rect.right() - 2.0,
        n,
        pos,
        t,
        target > from,
    );
    let pill_rect = Rect::from_x_y_ranges(x0..=x1, rect.top() + 2.0..=rect.bottom() - 2.0);
    if active {
        p.rect_filled(pill_rect, 0.0, theme::BG_PILL());
        p.rect_stroke(
            pill_rect,
            0.0,
            Stroke::new(1.0, theme::LINE_STRONG()),
            StrokeKind::Inside,
        );
        // The registration mark on the selected cell's corner (ADR 0015).
        p.rect_filled(
            Rect::from_min_size(pill_rect.min - vec2(2.0, 2.0), vec2(4.0, 4.0)),
            0.0,
            theme::TEXT_PRIMARY(),
        );
    }
    let hover_i = resp.hover_pos().map(|h| index_at(h.x));
    let seg_w = rect.width() / n as f32;
    for (i, (glyph, _)) in segments.iter().enumerate() {
        let c = pos2(rect.left() + seg_w * (i as f32 + 0.5), rect.center().y);
        let colour = if (active && i == *selected) || hover_i == Some(i) {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_SECONDARY()
        };
        view_glyph(p, c, *glyph, colour);
    }
    if resp.has_focus() {
        focus_ring(p, rect, 0.0);
    }
    if lin < 1.0 {
        ctx.request_repaint();
    }
    match hover_i.and_then(|i| segments.get(i)) {
        Some((_, tip)) => resp.on_hover_text(*tip),
        None => resp,
    }
}

/// The selected pill's (left, right) in a track from `left` to `right` with `n` equal
/// segments, at position `pos` (a segment index, fractional while sliding) and eased progress
/// `t`. The trailing edge lags by `6 * sin(pi * t)`.
pub fn segment_pill_edges(
    left: f32,
    right: f32,
    n: usize,
    pos: f32,
    t: f32,
    moving_right: bool,
) -> (f32, f32) {
    let w = (right - left) / n.max(1) as f32;
    let x0 = left + pos * w;
    let stretch = 6.0 * (PI * t).sin();
    if moving_right {
        ((x0 - stretch).max(left), x0 + w)
    } else {
        (x0, (x0 + w + stretch).min(right))
    }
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
    let points = fibonacci_orb(n_dots, angle);
    let scale = diameter / 2.0;
    let r_scale = diameter / 28.0;
    for (x, y, depth) in points {
        let r = (0.7 + 0.5 * depth) * r_scale;
        let a = alpha.0 + (alpha.1 - alpha.0) * depth;
        painter.circle_filled(center + vec2(x, y) * scale, r, color.gamma_multiply(a));
    }
}

/// Unit Fibonacci-sphere dots rotated about Y by `angle` with a fixed 20° tilt about X,
/// projected orthographically: (x, y, depth 0 back .. 1 front), sorted back to front.
pub fn fibonacci_orb(n: usize, angle: f32) -> Vec<(f32, f32, f32)> {
    let golden = PI * (3.0 - 5f32.sqrt());
    let (sa, ca) = angle.sin_cos();
    let (st, ct) = 20f32.to_radians().sin_cos();
    let mut out: Vec<(f32, f32, f32)> = (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let phi = i as f32 * golden;
            let (x, z) = (phi.cos() * r, phi.sin() * r);
            let (x, z) = (x * ca + z * sa, -x * sa + z * ca);
            let (y, z) = (y * ct - z * st, y * st + z * ct);
            (x, y, (z + 1.0) / 2.0)
        })
        .collect();
    out.sort_by(|a, b| a.2.total_cmp(&b.2));
    out
}

/// Length of a rounded rect's outline.
pub fn perimeter_len(rect: Rect, radius: f32) -> f32 {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    2.0 * (rect.width() - 2.0 * r) + 2.0 * (rect.height() - 2.0 * r) + 2.0 * PI * r
}

/// The point at arc length `s` along a rounded rect's outline, clockwise from the end of
/// the top-left corner, and the outward normal there.
pub fn perimeter_point(rect: Rect, radius: f32, s: f32) -> (Pos2, Vec2) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let (w, h, q) = (
        rect.width() - 2.0 * r,
        rect.height() - 2.0 * r,
        PI / 2.0 * r,
    );
    let mut s = s.rem_euclid(perimeter_len(rect, radius).max(f32::EPSILON));
    let corner = |c: Pos2, start: f32, s: f32| {
        let a = start + if r > 0.0 { s / r } else { 0.0 };
        let n = vec2(a.cos(), a.sin());
        (c + n * r, n)
    };
    let (l, t, rt, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    type Segment<'a> = (f32, &'a dyn Fn(f32) -> (Pos2, Vec2));
    let segments: [Segment<'_>; 8] = [
        (w, &|s| (pos2(l + r + s, t), vec2(0.0, -1.0))),
        (q, &|s| corner(pos2(rt - r, t + r), -PI / 2.0, s)),
        (h, &|s| (pos2(rt, t + r + s), vec2(1.0, 0.0))),
        (q, &|s| corner(pos2(rt - r, b - r), 0.0, s)),
        (w, &|s| (pos2(rt - r - s, b), vec2(0.0, 1.0))),
        (q, &|s| corner(pos2(l + r, b - r), PI / 2.0, s)),
        (h, &|s| (pos2(l, b - r - s), vec2(-1.0, 0.0))),
        (q, &|s| corner(pos2(l + r, t + r), PI, s)),
    ];
    for (len, f) in segments {
        if s <= len {
            return f(s);
        }
        s -= len;
    }
    (pos2(l + r, t), vec2(0.0, -1.0))
}

/// A strip along `samples` (position, outward normal, colour), `width` wide with a 1px
/// alpha-0 feather on both sides. `closed` joins the last sample to the first.
fn perimeter_strip(mesh: &mut Mesh, samples: &[(Pos2, Vec2, Color32)], width: f32, closed: bool) {
    let base = mesh.vertices.len() as u32;
    let half = width / 2.0;
    for &(p, n, c) in samples {
        mesh.colored_vertex(p + n * (half + 1.0), Color32::TRANSPARENT);
        mesh.colored_vertex(p + n * half, c);
        mesh.colored_vertex(p - n * half, c);
        mesh.colored_vertex(p - n * (half + 1.0), Color32::TRANSPARENT);
    }
    let n = samples.len() as u32;
    let segs = if closed { n } else { n.saturating_sub(1) };
    for i in 0..segs {
        let a = base + 4 * i;
        let b = base + 4 * ((i + 1) % n);
        for k in 0..3 {
            mesh.add_triangle(a + k, a + k + 1, b + k);
            mesh.add_triangle(a + k + 1, b + k + 1, b + k);
        }
    }
}

fn lerp_colour(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

/// One frame of the connect beam (§4.4) around a rounded rect: 1.5px core plus a 4px glow
/// at 25%; the head is at `cubic_out(t)` of the perimeter (clockwise from the top-left
/// corner's end); the tail covers 35% of the perimeter, coloured `BEAM` head to tail and
/// fading to alpha 0. The perimeter is sampled every 2px and drawn as one feathered mesh.
pub fn beam(painter: &Painter, rect: Rect, radius: f32, t: f32) {
    let total = perimeter_len(rect, radius);
    let head = egui::emath::easing::cubic_out(t.clamp(0.0, 1.0)) * total;
    let tail = 0.35 * total;
    let steps = (tail / 2.0).ceil().max(1.0) as usize;
    let colour_at = |u: f32| {
        // u: 0 at the head, 1 at the tail end.
        let f = u * (theme::BEAM().len() - 1) as f32;
        let i = (f as usize).min(theme::BEAM().len() - 2);
        lerp_colour(theme::BEAM()[i], theme::BEAM()[i + 1], f - i as f32).gamma_multiply(1.0 - u)
    };
    let samples = |alpha: f32| -> Vec<(Pos2, Vec2, Color32)> {
        (0..=steps)
            .map(|k| {
                let u = k as f32 / steps as f32;
                let (p, n) = perimeter_point(rect, radius, head - u * tail);
                (p, n, colour_at(u).gamma_multiply(alpha))
            })
            .collect()
    };
    let mut mesh = Mesh::default();
    perimeter_strip(&mut mesh, &samples(0.25), 4.0, false);
    perimeter_strip(&mut mesh, &samples(1.0), 1.5, false);
    painter.add(Shape::mesh(mesh));
}

/// Metal ring (§4.17): a 1.5px annulus 2px outside `rect`, per-vertex colour from the
/// `METAL` ramp (two cycles) at `angle + phase` (radians).
pub fn metal_ring(painter: &Painter, rect: Rect, radius: f32, phase: f32) {
    let ring = rect.expand(2.75);
    let r = radius + 2.75;
    let total = perimeter_len(ring, r);
    let n = (total / 3.0).ceil().max(3.0) as usize;
    let c = ring.center();
    let samples: Vec<(Pos2, Vec2, Color32)> = (0..n)
        .map(|k| {
            let (p, normal) = perimeter_point(ring, r, k as f32 * total / n as f32);
            let a = (p.y - c.y).atan2(p.x - c.x) + phase;
            let f = (a / std::f32::consts::TAU * 2.0).rem_euclid(1.0) * 4.0;
            let i = f as usize % 4;
            let colour = lerp_colour(theme::METAL()[i], theme::METAL()[(i + 1) % 4], f.fract());
            (p, normal, colour)
        })
        .collect();
    let mut mesh = Mesh::default();
    perimeter_strip(&mut mesh, &samples, 1.5, true);
    painter.add(Shape::mesh(mesh));
}

/// 1.5px `MINT` ring at 70% alpha, 2px outside `rect` (keyboard focus).
pub fn focus_ring(painter: &Painter, rect: Rect, radius: f32) {
    painter.rect_stroke(
        rect.expand(2.0),
        radius + 2.0,
        Stroke::new(1.5, theme::ACCENT().gamma_multiply(0.7)),
        StrokeKind::Middle,
    );
}

/// 6x3.5 chevron of 1.5px lines centred on `center`, pointing right, or down when expanded.
pub fn chevron(painter: &Painter, center: Pos2, expanded: bool, color: Color32) {
    // Pointing right: a 3.5 wide, 6 tall ">", rotated 90° to point down when expanded.
    let pts = [vec2(-1.75, -3.0), vec2(1.75, 0.0), vec2(-1.75, 3.0)];
    let pts = pts
        .iter()
        .map(|v| center + if expanded { vec2(-v.y, v.x) } else { *v })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(1.5, color)));
}

/// Close cross: two 1.2px lines, 8px long, centred on `center`.
pub fn close_x(painter: &Painter, center: Pos2, color: Color32) {
    let d = 4.0 / std::f32::consts::SQRT_2; // half of an 8px diagonal
    let s = Stroke::new(1.2, color);
    painter.line_segment([center + vec2(-d, -d), center + vec2(d, d)], s);
    painter.line_segment([center + vec2(-d, d), center + vec2(d, -d)], s);
}

/// 9px check mark, 1.5px stroke, at `alpha` (0..1).
pub fn check(painter: &Painter, center: Pos2, color: Color32, alpha: f32) {
    let points = vec![
        center + vec2(-4.0, 0.5),
        center + vec2(-1.0, 3.5),
        center + vec2(4.5, -3.5),
    ];
    painter.add(Shape::line(
        points,
        Stroke::new(1.5, color.gamma_multiply(alpha.clamp(0.0, 1.0))),
    ));
}

/// The icons of the small toolbar and status-bar buttons (§4.32), about 14px.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    NewFile,
    NewFolder,
    Refresh,
    Collapse,
    SidePanel,
    BottomPanel,
    AgentPanel,
}

/// Paints `icon` centred on `c`.
pub fn icon(p: &Painter, c: Pos2, icon: Icon, colour: Color32) {
    let s = Stroke::new(1.3, colour);
    let line =
        |pts: &[(f32, f32)]| Shape::line(pts.iter().map(|&(x, y)| c + vec2(x, y)).collect(), s);
    let plus = |at: Pos2| {
        p.line_segment([at - vec2(3.0, 0.0), at + vec2(3.0, 0.0)], s);
        p.line_segment([at - vec2(0.0, 3.0), at + vec2(0.0, 3.0)], s);
    };
    // A 14x11 window with one side filled: which panel the button shows.
    let window = |strip: Rect| {
        let r = Rect::from_center_size(c, vec2(14.0, 11.0));
        p.rect_stroke(r, 0.0, s, StrokeKind::Inside);
        p.rect_filled(strip.translate(r.min.to_vec2()), 0.0, colour);
    };
    match icon {
        Icon::NewFile => {
            p.add(line(&[(2.0, -6.5), (-5.0, -6.5), (-5.0, 6.5), (0.5, 6.5)]));
            p.add(line(&[(2.0, -6.5), (5.0, -3.5), (5.0, 0.5)]));
            plus(c + vec2(4.0, 4.0));
        }
        Icon::NewFolder => {
            p.add(line(&[
                (0.5, 5.5),
                (-7.0, 5.5),
                (-7.0, -5.0),
                (-2.5, -5.0),
                (-1.0, -3.2),
                (7.0, -3.2),
                (7.0, 0.5),
            ]));
            plus(c + vec2(4.5, 4.0));
        }
        Icon::Refresh => {
            let pts = (0..=20)
                .map(|i| {
                    let a = -0.4 * PI + 1.7 * PI * i as f32 / 20.0;
                    c + 5.0 * vec2(a.cos(), a.sin())
                })
                .collect();
            p.add(Shape::line(pts, s));
            let tip = c + 5.0 * vec2((-0.4 * PI).cos(), (-0.4 * PI).sin());
            p.add(Shape::line(
                vec![tip + vec2(-3.5, -1.0), tip, tip + vec2(-0.5, 3.5)],
                s,
            ));
        }
        Icon::Collapse => {
            let r = Rect::from_center_size(c, vec2(12.0, 12.0));
            p.rect_stroke(r, 0.0, s, StrokeKind::Inside);
            p.line_segment([c - vec2(3.0, 0.0), c + vec2(3.0, 0.0)], s);
        }
        Icon::SidePanel => window(Rect::from_min_size(Pos2::ZERO, vec2(4.5, 11.0))),
        Icon::BottomPanel => window(Rect::from_min_size(pos2(0.0, 6.5), vec2(14.0, 4.5))),
        Icon::AgentPanel => window(Rect::from_min_size(pos2(9.5, 0.0), vec2(4.5, 11.0))),
    }
}

/// A small square ghost button at `rect` with `icon` and the tooltip `tip` (§4.32). `on`
/// draws it selected (a panel that is shown).
pub fn icon_button(ui: &mut Ui, rect: Rect, id: Id, glyph: Icon, tip: &str, on: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    named(&resp, egui::Role::Button, tip, true);
    let p = ui.painter();
    if resp.hovered() || on {
        p.rect_filled(rect, 0.0, theme::BG_RAISED());
    }
    let colour = if resp.hovered() || on {
        theme::TEXT_PRIMARY()
    } else {
        theme::TEXT_SECONDARY()
    };
    icon(p, rect.center(), glyph, colour);
    if resp.has_focus() {
        focus_ring(p, rect, 0.0);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(tip)
}

/// Down chevron, 8px wide, 1.5px (the "new lines" chip).
pub fn down_chevron(painter: &Painter, center: Pos2, color: Color32) {
    let pts = vec![
        center + vec2(-4.0, -2.0),
        center + vec2(0.0, 2.0),
        center + vec2(4.0, -2.0),
    ];
    painter.add(Shape::line(pts, Stroke::new(1.5, color)));
}

/// Output level glyphs (§4.14): filled 7px triangle for warnings, filled 7px circle for errors.
pub fn warn_glyph(painter: &Painter, center: Pos2) {
    let pts = vec![
        center + vec2(0.0, -3.5),
        center + vec2(3.5, 3.0),
        center + vec2(-3.5, 3.0),
    ];
    painter.add(Shape::convex_polygon(pts, theme::WARN(), Stroke::NONE));
}

pub fn error_glyph(painter: &Painter, center: Pos2) {
    painter.circle_filled(center, 3.5, theme::ERROR());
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
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("luau" | "lua") => FileGlyph::Luau,
            Some("json") => FileGlyph::Json,
            _ => FileGlyph::Other,
        }
    }
}

pub fn file_glyph(painter: &Painter, center: Pos2, kind: FileGlyph) {
    let r = Rect::from_center_size(center, vec2(7.0, 7.0));
    match kind {
        FileGlyph::Luau => {
            painter.rect_filled(r, 2.0, theme::GLYPH_MODULE());
        }
        FileGlyph::Json => {
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(1.2, theme::TEXT_SECONDARY()),
                StrokeKind::Inside,
            );
        }
        FileGlyph::Other => {
            painter.rect_filled(r, 2.0, theme::TEXT_DISABLED());
        }
    }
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
            "DataModel" | "Folder" | "Model" | "Workspace" | "Configuration" => {
                ClassGlyph::Container
            }
            c if c.ends_with("Service")
                || c.ends_with("Storage")
                || matches!(
                    c,
                    "Lighting"
                        | "Players"
                        | "StarterPlayer"
                        | "StarterPlayerScripts"
                        | "StarterCharacterScripts"
                        | "StarterGui"
                        | "StarterPack"
                        | "Teams"
                        | "SoundService"
                        | "Chat"
                ) =>
            {
                ClassGlyph::Container
            }
            _ => ClassGlyph::Other,
        }
    }
}

/// Instance class glyph (§4.8) in a 10px box; `dim` draws it at 40% (script with no file).
pub fn class_glyph(painter: &Painter, center: Pos2, glyph: ClassGlyph, dim: bool) {
    let a = if dim { 0.4 } else { 1.0 };
    match glyph {
        ClassGlyph::Script => {
            let r = Rect::from_center_size(center, vec2(9.0, 9.0));
            painter.rect_filled(r, 2.0, theme::GLYPH_SCRIPT().gamma_multiply(a));
        }
        ClassGlyph::LocalScript => {
            painter.circle_filled(center, 4.5, theme::GLYPH_LOCAL().gamma_multiply(a));
        }
        ClassGlyph::ModuleScript => {
            let pts = vec![
                center + vec2(0.0, -5.0),
                center + vec2(5.0, 0.0),
                center + vec2(0.0, 5.0),
                center + vec2(-5.0, 0.0),
            ];
            painter.add(Shape::convex_polygon(
                pts,
                theme::GLYPH_MODULE().gamma_multiply(a),
                Stroke::NONE,
            ));
        }
        ClassGlyph::Container => {
            let r = Rect::from_center_size(center, vec2(8.0, 8.0));
            painter.rect_stroke(
                r,
                1.0,
                Stroke::new(1.2, theme::TEXT_GUTTER().gamma_multiply(a)),
                StrokeKind::Inside,
            );
        }
        ClassGlyph::Other => {
            painter.circle_filled(center, 2.0, theme::TEXT_DISABLED().gamma_multiply(a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_readers_get_names_for_pills_and_inputs() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        ctx.enable_accesskit();
        let mut text = String::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            pill(ui, "Apply to folder", PillKind::Primary, PillSize::Inline);
            let edit = ui.add(egui::TextEdit::singleline(&mut text).hint_text("Find"));
            name_input(&edit, "Find");
        });
        out.textures_delta.clear();
        let update = out
            .platform_output
            .accesskit_update
            .expect("AccessKit is on");
        let named: Vec<(egui::Role, &str)> = update
            .nodes
            .iter()
            .filter_map(|(_, n)| Some((n.role(), n.label()?)))
            .collect();
        assert!(
            named.contains(&(egui::Role::Button, "Apply to folder")),
            "{named:?}"
        );
        assert!(
            named.contains(&(egui::Role::TextInput, "Find")),
            "{named:?}"
        );
    }

    #[test]
    fn perimeter_walks_the_rounded_rect_continuously() {
        for (rect, r) in [
            (
                Rect::from_min_size(pos2(10.0, 20.0), vec2(150.0, 18.0)),
                9.0,
            ),
            (Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 30.0)), 6.0),
            (Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 30.0)), 0.0),
            (Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 20.0)), 50.0),
        ] {
            let total = perimeter_len(rect, r);
            assert_eq!(
                perimeter_point(rect, r, 0.0).0,
                pos2(
                    rect.left() + r.min(10.0).min(rect.height() / 2.0),
                    rect.top()
                )
            );
            let mut prev = perimeter_point(rect, r, 0.0).0;
            let steps = 400;
            for k in 1..=steps {
                let (p, n) = perimeter_point(rect, r, total * k as f32 / steps as f32);
                assert!(
                    p.distance(prev) <= total / steps as f32 + 0.01,
                    "jump at {k} for {rect:?} r {r}"
                );
                assert!((n.length() - 1.0).abs() < 1e-3);
                assert!(rect.expand(0.01).contains(p), "{p:?} outside {rect:?}");
                prev = p;
            }
            assert!(
                prev.distance(perimeter_point(rect, r, 0.0).0) < 0.01,
                "closes"
            );
        }
    }

    #[test]
    fn segmented_pill_slides_and_stretches() {
        assert_eq!(
            segment_pill_edges(0.0, 100.0, 2, 0.0, 0.0, true),
            (0.0, 50.0)
        );
        let (l, r) = segment_pill_edges(0.0, 100.0, 2, 1.0, 1.0, false);
        assert!((l - 50.0).abs() < 1e-4 && (r - 100.0).abs() < 1e-4);
        let (l, r) = segment_pill_edges(0.0, 100.0, 2, 0.5, 0.5, true);
        assert!(
            (r - 75.0).abs() < 1e-4 && (l - 19.0).abs() < 1e-4,
            "trailing edge lags 6px"
        );
        let (l, r) = segment_pill_edges(0.0, 100.0, 2, 0.5, 0.5, false);
        assert!((l - 25.0).abs() < 1e-4 && (r - 81.0).abs() < 1e-4);
        let (l, r) = segment_pill_edges(0.0, 90.0, 3, 2.0, 1.0, true);
        assert!(
            (l - 60.0).abs() < 1e-3 && (r - 90.0).abs() < 1e-3,
            "third of three"
        );
    }

    #[test]
    fn orb_dots_are_on_the_disc_back_to_front() {
        let dots = fibonacci_orb(90, 1.0);
        assert_eq!(dots.len(), 90);
        assert!(
            dots.iter()
                .all(|(x, y, d)| x * x + y * y <= 1.0001 && (0.0..=1.0).contains(d))
        );
        assert!(dots.windows(2).all(|w| w[0].2 <= w[1].2));
    }

    #[test]
    fn pill_colours_follow_the_table() {
        let none = Color32::TRANSPARENT;
        assert_eq!(
            pill_colours(PillKind::Primary, false, false),
            (theme::PRIMARY_FILL(), none, theme::PRIMARY_TEXT())
        );
        assert_eq!(
            pill_colours(PillKind::Primary, true, false).0,
            theme::PRIMARY_HOVER()
        );
        assert_eq!(
            pill_colours(PillKind::Primary, true, true).0,
            theme::PRIMARY_PRESSED()
        );
        assert_eq!(
            pill_colours(PillKind::Danger, false, false),
            (theme::BG_SURFACE(), theme::ERROR_LINE(), theme::ERROR())
        );
        assert_eq!(
            pill_colours(PillKind::Outlined, true, false),
            (
                theme::BG_RAISED(),
                theme::LINE_HANDLE(),
                theme::TEXT_PRIMARY()
            )
        );
        assert_eq!(
            pill_colours(PillKind::Ghost, true, false),
            (theme::BG_RAISED(), none, theme::TEXT_PRIMARY())
        );
        assert_eq!(
            pill_colours(PillKind::Disabled, true, true),
            (theme::BG_DISABLED(), none, theme::TEXT_DISABLED())
        );
    }

    #[test]
    fn widgets_draw_and_respond() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut sel = 0usize;
        let mut clicks = (false, false);
        let frame = |events: Vec<egui::Event>, sel: &mut usize, clicks: &mut (bool, bool)| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                segmented(
                    ui,
                    Id::unique("seg"),
                    &[
                        (ViewGlyph::Files, "Files"),
                        (ViewGlyph::Instances, "Instances"),
                        (ViewGlyph::Search, "Search"),
                    ],
                    sel,
                    true,
                );
                clicks.0 |= pill(ui, "Off", PillKind::Disabled, PillSize::Inline).clicked();
                hero_pill(ui, Id::unique("hero"), "Open folder");
                let style = ChipStyle {
                    fill: theme::BG_RAISED(),
                    border: theme::LINE_STRONG(),
                    text: theme::TEXT_SECONDARY(),
                    hover_fill: None,
                };
                for g in [
                    ChipGlyph::DottedRing,
                    ChipGlyph::Dot(theme::ACCENT()),
                    ChipGlyph::Folder,
                ] {
                    clicks.1 |=
                        chip(ui, 18.0, style, g, "chip", Sense::click(), Some(0.5)).clicked();
                }
                orb(
                    ui.painter(),
                    pos2(50.0, 250.0),
                    28.0,
                    90,
                    0.3,
                    theme::TEXT_CODE(),
                    (0.25, 0.85),
                );
            });
            out.textures_delta.clear();
        };
        frame(vec![], &mut sel, &mut clicks);
        // Click the last third of the three-segment switch (y 13 is its middle).
        let p = pos2(300.0, 13.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            vec![egui::Event::PointerMoved(p), button(true)],
            &mut sel,
            &mut clicks,
        );
        frame(vec![button(false)], &mut sel, &mut clicks);
        assert_eq!(sel, 2, "a click selects the segment under it");
        assert!(!clicks.0, "a disabled pill never clicks");
    }
}
