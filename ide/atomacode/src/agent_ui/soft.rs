//! The agent window's own controls (ADR 0027): rounded, in sentence case, with line icons.
//! The main window keeps `paint.rs`'s square ones. The colours are the theme's.

use std::f32::consts::PI;

use egui::{
    Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};

use crate::paint::{self, ChipGlyph, ChipStyle, PillKind, PillSize};
use crate::theme;

/// The corner radius of rows, buttons and chips.
pub const R: f32 = 7.0;
/// The corner radius of cards: the composer, the Environment card, a transcript card.
pub const CARD_R: u8 = 12;

/// A button: `paint::pill`'s colours on a rounded shape, its label as written.
pub fn pill(ui: &mut Ui, label: &str, kind: PillKind, size: PillSize) -> Response {
    let (h, pad) = match size {
        PillSize::Inline => (26.0, 10.0),
        PillSize::Hero => (34.0, 16.0),
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::ui_font(theme::SMALL),
        Color32::PLACEHOLDER,
    );
    let enabled = kind != PillKind::Disabled;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 2.0 * pad, h), sense);
    paint::named(&resp, egui::Role::Button, label, enabled);
    if ui.is_rect_visible(rect) {
        let (fill, border, text) = paint::pill_colours(
            kind,
            enabled && resp.hovered(),
            enabled && resp.is_pointer_button_down_on(),
        );
        let p = ui.painter();
        p.rect_filled(rect, R, fill);
        if border != Color32::TRANSPARENT {
            p.rect_stroke(rect, R, Stroke::new(1.0, border), StrokeKind::Inside);
        }
        p.galley(rect.center() - galley.size() / 2.0, galley, text);
        if resp.has_focus() {
            paint::focus_ring(p, rect, R);
        }
        if enabled && resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    resp
}

/// A small label for a group or a field: 12px, as written.
pub fn micro_label(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::ui_font(theme::SMALL), color);
    let (rect, resp) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
    resp
}

/// `paint::chip` rounded: a glyph, then 12px text.
pub fn chip(
    ui: &mut Ui,
    height: f32,
    style: ChipStyle,
    glyph: ChipGlyph,
    text: &str,
    sense: Sense,
    _beam: Option<f32>,
) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::ui_font(theme::SMALL), style.text);
    let size = vec2(8.0 + 8.0 + 6.0 + galley.size().x + 9.0, height.max(24.0));
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if sense.senses_click() {
        paint::named(&resp, egui::Role::Button, text, true);
    }
    let p = ui.painter();
    let fill = match style.hover_fill {
        Some(h) if resp.hovered() => h,
        _ => style.fill,
    };
    p.rect_filled(rect, R, fill);
    if style.border != Color32::TRANSPARENT {
        p.rect_stroke(rect, R, Stroke::new(1.0, style.border), StrokeKind::Inside);
    }
    let gc = pos2(rect.left() + 12.0, rect.center().y);
    match glyph {
        ChipGlyph::Dot(c) => {
            p.circle_filled(gc, 3.0, c);
        }
        ChipGlyph::Chevron => icon(p, gc, Icon::Chevron, theme::TEXT_GUTTER()),
        ChipGlyph::Folder => icon(p, gc, Icon::Folder, theme::TEXT_GUTTER()),
        ChipGlyph::DottedRing => {
            for k in 0..8 {
                let a = k as f32 * PI / 4.0;
                p.circle_filled(gc + 3.5 * vec2(a.cos(), a.sin()), 0.8, theme::TEXT_GUTTER());
            }
        }
    }
    p.galley(
        pos2(rect.left() + 22.0, rect.center().y - galley.size().y / 2.0),
        galley,
        style.text,
    );
    if sense.senses_click() {
        if resp.has_focus() {
            paint::focus_ring(p, rect, R);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    resp
}

/// A line icon in a 16px box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Threads,
    Inbox,
    Board,
    Clock,
    Branch,
    Bars,
    Folder,
    Remote,
    Search,
    Compose,
    Plus,
    ArrowUp,
    Stop,
    Terminal,
    Globe,
    Changes,
    Laptop,
    Upload,
    Sub,
    Code,
    External,
    Panel,
    Dots,
    Chevron,
}

pub fn icon(p: &Painter, c: Pos2, icon: Icon, colour: Color32) {
    let s = Stroke::new(1.3, colour);
    let at = |x: f32, y: f32| c + vec2(x, y);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| at(x, y)).collect(), s));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            s,
        ));
    };
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        p.rect_stroke(
            Rect::from_min_max(at(x0, y0), at(x1, y1)),
            r,
            s,
            StrokeKind::Middle,
        );
    };
    let ring = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r, s);
    };
    match icon {
        Icon::Threads => {
            rr(-6.5, -5.5, 6.5, 3.5, 2.5);
            line(&[(-3.0, 3.5), (-3.0, 6.5), (0.5, 3.5)]);
        }
        Icon::Inbox => {
            closed(&[
                (-6.5, 1.0),
                (-4.0, -5.5),
                (4.0, -5.5),
                (6.5, 1.0),
                (6.5, 5.5),
                (-6.5, 5.5),
            ]);
            line(&[
                (-6.5, 1.0),
                (-2.5, 1.0),
                (-1.5, 3.0),
                (1.5, 3.0),
                (2.5, 1.0),
                (6.5, 1.0),
            ]);
        }
        Icon::Board => {
            rr(-6.5, -5.5, -2.8, 5.5, 1.0);
            rr(-1.8, -5.5, 1.8, 1.0, 1.0);
            rr(2.8, -5.5, 6.5, 3.5, 1.0);
        }
        Icon::Clock => {
            ring(0.0, 0.0, 6.5);
            line(&[(0.0, -3.5), (0.0, 0.0), (2.5, 1.5)]);
        }
        Icon::Branch => {
            ring(-3.5, -4.5, 1.8);
            ring(-3.5, 4.5, 1.8);
            ring(4.0, -2.5, 1.8);
            line(&[(-3.5, -2.7), (-3.5, 2.7)]);
            line(&[(4.0, -0.7), (4.0, 0.5), (-3.5, 2.2)]);
        }
        Icon::Bars => {
            line(&[(-5.0, 5.5), (-5.0, 0.0)]);
            line(&[(0.0, 5.5), (0.0, -5.5)]);
            line(&[(5.0, 5.5), (5.0, -2.0)]);
        }
        Icon::Folder => closed(&[
            (-6.5, 5.0),
            (-6.5, -4.5),
            (-2.0, -4.5),
            (-0.5, -2.5),
            (6.5, -2.5),
            (6.5, 5.0),
        ]),
        Icon::Remote => {
            rr(-6.5, -5.5, 6.5, 3.0, 1.5);
            line(&[(-3.0, 6.0), (3.0, 6.0)]);
            line(&[(0.0, 3.0), (0.0, 6.0)]);
        }
        Icon::Search => {
            ring(-1.0, -1.0, 4.5);
            line(&[(2.3, 2.3), (6.0, 6.0)]);
        }
        Icon::Compose => {
            line(&[
                (0.5, -6.0),
                (-6.0, -6.0),
                (-6.0, 6.0),
                (6.0, 6.0),
                (6.0, -0.5),
            ]);
            line(&[(6.5, -6.5), (0.0, 0.0)]);
        }
        Icon::Plus => {
            line(&[(-5.0, 0.0), (5.0, 0.0)]);
            line(&[(0.0, -5.0), (0.0, 5.0)]);
        }
        Icon::ArrowUp => {
            line(&[(0.0, 5.5), (0.0, -5.5)]);
            line(&[(-4.5, -1.0), (0.0, -5.5), (4.5, -1.0)]);
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(9.0, 9.0)), 2.0, colour);
        }
        Icon::Terminal => {
            rr(-6.5, -5.5, 6.5, 5.5, 2.0);
            line(&[(-3.5, -2.0), (-1.0, 0.2), (-3.5, 2.4)]);
            line(&[(0.5, 2.5), (3.5, 2.5)]);
        }
        Icon::Globe => {
            ring(0.0, 0.0, 6.5);
            line(&[(-6.5, 0.0), (6.5, 0.0)]);
            p.add(Shape::ellipse_stroke(c, vec2(2.8, 6.5), s));
        }
        Icon::Changes => {
            rr(-5.5, -6.5, 5.5, 6.5, 2.0);
            line(&[(-2.5, -2.0), (2.5, -2.0)]);
            line(&[(0.0, -4.5), (0.0, 0.5)]);
            line(&[(-2.5, 3.5), (2.5, 3.5)]);
        }
        Icon::Laptop => {
            rr(-5.5, -5.0, 5.5, 2.5, 1.5);
            line(&[(-7.0, 5.0), (7.0, 5.0)]);
        }
        Icon::Upload => {
            line(&[(0.0, 2.5), (0.0, -6.0)]);
            line(&[(-3.5, -2.5), (0.0, -6.0), (3.5, -2.5)]);
            line(&[(-6.0, 2.0), (-6.0, 6.0), (6.0, 6.0), (6.0, 2.0)]);
        }
        Icon::Sub => {
            ring(-4.5, 0.0, 1.8);
            ring(4.5, -4.0, 1.8);
            ring(4.5, 4.0, 1.8);
            line(&[(-2.7, 0.0), (0.0, 0.0), (0.0, -4.0), (2.7, -4.0)]);
            line(&[(0.0, 0.0), (0.0, 4.0), (2.7, 4.0)]);
        }
        Icon::Code => {
            line(&[(-2.5, -4.0), (-6.5, 0.0), (-2.5, 4.0)]);
            line(&[(2.5, -4.0), (6.5, 0.0), (2.5, 4.0)]);
        }
        Icon::External => {
            line(&[
                (-1.0, -5.5),
                (-5.5, -5.5),
                (-5.5, 5.5),
                (5.5, 5.5),
                (5.5, 1.0),
            ]);
            line(&[(0.0, 0.0), (6.0, -6.0)]);
            line(&[(2.0, -6.0), (6.0, -6.0), (6.0, -2.0)]);
        }
        Icon::Panel => {
            rr(-6.5, -5.5, 6.5, 5.5, 2.0);
            line(&[(2.0, -5.5), (2.0, 5.5)]);
        }
        Icon::Dots => {
            for x in [-5.0, 0.0, 5.0] {
                p.circle_filled(at(x, 0.0), 1.2, colour);
            }
        }
        Icon::Chevron => line(&[(-3.0, -1.5), (0.0, 1.5), (3.0, -1.5)]),
    }
}

/// A 28px button that is only an icon; `name` is its tooltip and its screen-reader name.
/// `on` marks the one that is active.
pub fn icon_button(ui: &mut Ui, glyph: Icon, name: &str, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    paint::named(&resp, egui::Role::Button, name, true);
    let p = ui.painter();
    if on || resp.hovered() {
        p.rect_filled(rect, R, theme::BG_RAISED());
    }
    let colour = if on || resp.hovered() {
        theme::TEXT_PRIMARY()
    } else {
        theme::TEXT_MUTED()
    };
    icon(p, rect.center(), glyph, colour);
    if resp.has_focus() {
        paint::focus_ring(p, rect, R);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(name)
}

/// What stands before a row's label.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lead {
    Icon(Icon),
    /// A thread's state.
    Dot(Color32),
    /// An earlier thread.
    Ring,
}

/// One row of a list, 30px: a lead, the label, and a muted word at the right. The selected
/// row and the hovered one get a rounded fill.
pub fn row(
    ui: &mut Ui,
    lead: Lead,
    label: &str,
    trailing: &str,
    selected: bool,
    indent: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    paint::named(&resp, egui::Role::ListItem, label, true);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let inner = rect.shrink2(vec2(8.0, 1.0));
    if selected {
        p.rect_filled(inner, R, theme::BG_RAISED());
    } else if resp.hovered() {
        p.rect_filled(inner, R, theme::BG_TRACK());
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if resp.has_focus() {
        paint::focus_ring(p, inner, R);
    }
    let ink = if selected || resp.hovered() {
        theme::TEXT_PRIMARY()
    } else {
        theme::TEXT_SECONDARY()
    };
    let mid = rect.center().y;
    let mut x = inner.left() + 10.0 + indent;
    match lead {
        Lead::Icon(i) => {
            icon(p, pos2(x + 8.0, mid), i, ink);
            x += 26.0;
        }
        Lead::Dot(c) => {
            p.circle_filled(pos2(x + 4.0, mid), 3.5, c);
            x += 18.0;
        }
        Lead::Ring => {
            p.circle_stroke(
                pos2(x + 4.0, mid),
                3.0,
                Stroke::new(1.0, theme::TEXT_GUTTER()),
            );
            x += 18.0;
        }
    }
    let mut right = inner.right() - 10.0;
    if !trailing.is_empty() {
        let g = p.layout_no_wrap(
            trailing.to_owned(),
            theme::ui_font(theme::CAPTION),
            theme::TEXT_MUTED(),
        );
        if g.size().x < (right - x) * 0.5 {
            right -= g.size().x;
            p.galley(pos2(right, mid - g.size().y / 2.0), g, theme::TEXT_MUTED());
            right -= 8.0;
        }
    }
    let g = super::one_line(ui, label, theme::ui_font(theme::BODY), ink, right - x);
    ui.painter().galley(pos2(x, mid - g.size().y / 2.0), g, ink);
    resp
}

/// The composer's round button: send, or stop. `danger` is the second press of Stop.
pub fn round_button(ui: &mut Ui, glyph: Icon, name: &str, enabled: bool, danger: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), sense);
    paint::named(&resp, egui::Role::Button, name, enabled);
    let (fill, ink) = if !enabled {
        (theme::BG_DISABLED(), theme::TEXT_DISABLED())
    } else if danger {
        (theme::ERROR(), theme::PRIMARY_TEXT())
    } else if resp.hovered() {
        (theme::PRIMARY_HOVER(), theme::PRIMARY_TEXT())
    } else {
        (theme::PRIMARY_FILL(), theme::PRIMARY_TEXT())
    };
    let p = ui.painter();
    p.circle_filled(rect.center(), 14.0, fill);
    icon(p, rect.center(), glyph, ink);
    if resp.has_focus() {
        paint::focus_ring(p, rect, 14.0);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(name)
    } else {
        resp
    }
}

/// A small label's text, for a painter: 12px, as written.
pub fn job(text: &str, color: Color32) -> egui::text::LayoutJob {
    egui::text::LayoutJob::simple_singleline(text.to_owned(), theme::ui_font(theme::SMALL), color)
}

/// Height of a labelled control in the options row under the composer.
const FIELD_H: f32 = 26.0;

/// The muted label a field starts with; returns where its control begins.
fn field_label(ui: &Ui, rect: Rect, label: &str) -> f32 {
    let g = ui.painter().layout_no_wrap(
        label.to_owned(),
        theme::ui_font(theme::SMALL),
        theme::TEXT_MUTED(),
    );
    let w = g.size().x;
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - g.size().y / 2.0),
        g,
        theme::TEXT_MUTED(),
    );
    rect.left() + w + 6.0
}

fn label_width(ui: &Ui, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            label.to_owned(),
            theme::ui_font(theme::SMALL),
            Color32::PLACEHOLDER,
        )
        .size()
        .x
        + 6.0
}

/// `label`, then a button showing `value` that opens a menu. One widget, so a wrapping row
/// keeps the two together.
pub fn field_menu(ui: &mut Ui, label: &str, value: &str, warn: bool) -> Response {
    let ink = if warn {
        theme::WARN()
    } else {
        theme::TEXT_PRIMARY()
    };
    let g = ui
        .painter()
        .layout_no_wrap(value.to_owned(), theme::ui_font(theme::SMALL), ink);
    let lw = label_width(ui, label);
    let size = vec2(lw + 9.0 + g.size().x + 22.0, FIELD_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    paint::named(
        &resp,
        egui::Role::Button,
        &format!("{label}: {value}"),
        true,
    );
    let x = field_label(ui, rect, label);
    let body = Rect::from_min_max(pos2(x, rect.top() + 1.0), rect.max - vec2(0.0, 1.0));
    let p = ui.painter();
    let fill = if resp.hovered() {
        theme::BG_RAISED()
    } else {
        theme::BG_TRACK()
    };
    p.rect_filled(body, R, fill);
    if warn {
        p.rect_stroke(
            body,
            R,
            Stroke::new(1.0, theme::WARN_LINE()),
            StrokeKind::Inside,
        );
    }
    p.galley(
        pos2(body.left() + 9.0, body.center().y - g.size().y / 2.0),
        g,
        ink,
    );
    icon(
        p,
        pos2(body.right() - 11.0, body.center().y),
        Icon::Chevron,
        theme::TEXT_GUTTER(),
    );
    if resp.has_focus() {
        paint::focus_ring(p, body, R);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// `label`, then one segment per level with the current one raised. Returns the level
/// clicked.
pub fn field_levels(
    ui: &mut Ui,
    label: &str,
    names: &[String],
    current: usize,
    hint: &str,
) -> Option<usize> {
    let font = theme::ui_font(theme::SMALL);
    let widths: Vec<f32> = names
        .iter()
        .map(|n| {
            ui.painter()
                .layout_no_wrap(n.clone(), font.clone(), Color32::PLACEHOLDER)
                .size()
                .x
                + 16.0
        })
        .collect();
    let lw = label_width(ui, label);
    let size = vec2(lw + widths.iter().sum::<f32>() + 4.0, FIELD_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let resp = if hint.is_empty() {
        resp
    } else {
        resp.on_hover_text(hint)
    };
    let x = field_label(ui, rect, label);
    let track = Rect::from_min_max(pos2(x, rect.top() + 1.0), rect.max - vec2(0.0, 1.0));
    ui.painter().rect_filled(track, R, theme::BG_TRACK());
    let mut clicked = None;
    let mut focused = None;
    let mut left = track.left() + 2.0;
    for (i, (name, w)) in names.iter().zip(&widths).enumerate() {
        let seg = Rect::from_min_size(
            pos2(left, track.top() + 2.0),
            vec2(*w, track.height() - 4.0),
        );
        left += w;
        let r = ui.interact(seg, resp.id.with(i), Sense::click());
        paint::named(
            &r,
            egui::Role::RadioButton,
            &format!("{label}: {name}"),
            true,
        );
        let on = i == current;
        if r.has_focus() {
            focused = Some(i);
        }
        let p = ui.painter();
        if on {
            p.rect_filled(seg, R - 2.0, theme::BG_PILL());
            p.rect_stroke(
                seg,
                R - 2.0,
                Stroke::new(1.0, theme::ACCENT()),
                StrokeKind::Inside,
            );
        } else if r.hovered() {
            p.rect_filled(seg, R - 2.0, theme::BG_RAISED());
        }
        let ink = if on || r.hovered() {
            theme::TEXT_PRIMARY()
        } else {
            theme::TEXT_MUTED()
        };
        let g = p.layout_no_wrap(name.clone(), font.clone(), ink);
        p.galley(seg.center() - g.size() / 2.0, g, ink);
        if r.has_focus() {
            paint::focus_ring(p, seg, R - 2.0);
        }
        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
            clicked = Some(i);
        }
    }
    if let Some(f) = focused {
        let (back, on) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        let to = if back {
            f.checked_sub(1)
        } else if on {
            Some(f + 1).filter(|&t| t < names.len())
        } else {
            None
        };
        if let Some(t) = to {
            ui.memory_mut(|m| m.request_focus(resp.id.with(t)));
            if t != current {
                clicked = Some(t);
            }
        }
    }
    clicked
}

/// `label`, then a switch. A click anywhere on it flips it.
pub fn field_switch(ui: &mut Ui, label: &str, on: bool) -> Response {
    let lw = label_width(ui, label);
    let (rect, resp) = ui.allocate_exact_size(vec2(lw + 30.0, FIELD_H), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, label));
    let x = field_label(ui, rect, label);
    let track = Rect::from_min_size(pos2(x, rect.center().y - 9.0), vec2(30.0, 18.0));
    let p = ui.painter();
    let (fill, knob) = if on {
        (theme::ACCENT(), theme::PRIMARY_TEXT())
    } else {
        (theme::LINE_STRONG(), theme::TEXT_SECONDARY())
    };
    p.rect_filled(track, 9.0, fill);
    let kx = if on {
        track.right() - 9.0
    } else {
        track.left() + 9.0
    };
    p.circle_filled(pos2(kx, track.center().y), 7.0, knob);
    if resp.has_focus() {
        paint::focus_ring(p, track, 9.0);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A menu's row: the name, and under it what it means.
pub fn menu_item(ui: &mut Ui, selected: bool, name: &str, about: Option<&str>) -> Response {
    let mut job = egui::text::LayoutJob::default();
    let plain = |size: f32, color| egui::TextFormat {
        font_id: theme::ui_font(size),
        color,
        ..Default::default()
    };
    job.append(name, 0.0, plain(theme::BODY, theme::TEXT_PRIMARY()));
    if let Some(about) = about.filter(|a| !a.is_empty()) {
        job.append("\n", 0.0, plain(theme::CAPTION, theme::TEXT_MUTED()));
        job.append(about, 0.0, plain(theme::CAPTION, theme::TEXT_MUTED()));
    }
    ui.selectable_label(selected, job)
}
