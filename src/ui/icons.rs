//! Vector icons painted with egui shapes. The bundled default fonts carry no
//! symbol glyphs, so every icon is drawn instead of typed.

use eframe::egui;

use std::f32::consts::{PI, TAU};

use egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Rewind,
    Forward,
    Search,
    Menu,
    Back,
    More,
    Volume,
    Timer,
    Book,
}

/// Points of a circular arc; angles in radians, 0 = 12 o'clock, clockwise.
pub fn arc_points(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = (((to - from).abs() / TAU) * 48.0).ceil().max(2.0) as usize;
    (0..=steps)
        .map(|i| {
            let angle = from + (to - from) * i as f32 / steps as f32;
            center + radius * vec2(angle.sin(), -angle.cos())
        })
        .collect()
}

fn triangle(painter: &Painter, rect: Rect, right: bool, color: Color32) {
    let (tip, base) = if right {
        (rect.right_center(), [rect.left_top(), rect.left_bottom()])
    } else {
        (rect.left_center(), [rect.right_top(), rect.right_bottom()])
    };
    painter.add(Shape::convex_polygon(
        vec![base[0], tip, base[1]],
        color,
        Stroke::NONE,
    ));
}

fn play(painter: &Painter, r: Rect, color: Color32) {
    let inner = Rect::from_center_size(r.center() + vec2(r.width() * 0.06, 0.0), r.size() * 0.7);
    triangle(painter, inner, true, color);
}

fn pause(painter: &Painter, r: Rect, color: Color32) {
    let bar = vec2(r.width() * 0.22, r.height() * 0.7);
    for dx in [-0.17, 0.17] {
        let center = r.center() + vec2(r.width() * dx, 0.0);
        painter.rect_filled(Rect::from_center_size(center, bar), 1.5, color);
    }
}

fn double_triangle(painter: &Painter, r: Rect, right: bool, color: Color32) {
    let half = vec2(r.width() * 0.36, r.height() * 0.55);
    for dx in [-0.18, 0.18] {
        let center = r.center() + vec2(r.width() * dx, 0.0);
        triangle(painter, Rect::from_center_size(center, half), right, color);
    }
}

fn search(painter: &Painter, r: Rect, stroke: Stroke) {
    let radius = r.width() * 0.28;
    let center = r.center() - vec2(r.width() * 0.08, r.height() * 0.08);
    painter.circle_stroke(center, radius, stroke);
    let start = center + Vec2::splat(radius * 0.72);
    painter.line_segment(
        [start, r.right_bottom() - Vec2::splat(r.width() * 0.12)],
        stroke,
    );
}

fn menu(painter: &Painter, r: Rect, stroke: Stroke) {
    for dy in [-0.25, 0.0, 0.25] {
        let y = r.center().y + r.height() * dy;
        painter.line_segment([pos2(r.left() + 3.0, y), pos2(r.right() - 3.0, y)], stroke);
    }
}

fn back(painter: &Painter, r: Rect, stroke: Stroke) {
    let c = r.center();
    let d = r.width() * 0.22;
    let points = vec![
        c + vec2(d, -2.0 * d),
        c + vec2(-d, 0.0),
        c + vec2(d, 2.0 * d),
    ];
    painter.add(Shape::line(points, stroke));
}

fn more(painter: &Painter, r: Rect, color: Color32) {
    for dy in [-0.28, 0.0, 0.28] {
        painter.circle_filled(
            r.center() + vec2(0.0, r.height() * dy),
            r.width() * 0.08,
            color,
        );
    }
}

fn volume(painter: &Painter, r: Rect, stroke: Stroke) {
    let c = r.center() - vec2(r.width() * 0.15, 0.0);
    let (w, h) = (r.width() * 0.14, r.height() * 0.16);
    let body = vec![
        c + vec2(-w * 1.6, -h),
        c + vec2(-w * 0.2, -h),
        c + vec2(w * 1.2, -h * 2.4),
        c + vec2(w * 1.2, h * 2.4),
        c + vec2(-w * 0.2, h),
        c + vec2(-w * 1.6, h),
    ];
    painter.add(Shape::convex_polygon(body, stroke.color, Stroke::NONE));
    let wave = c + vec2(w * 1.4, 0.0);
    painter.add(Shape::line(
        arc_points(wave, r.width() * 0.2, PI * 0.25, PI * 0.75),
        stroke,
    ));
    painter.add(Shape::line(
        arc_points(wave, r.width() * 0.34, PI * 0.25, PI * 0.75),
        stroke,
    ));
}

fn timer(painter: &Painter, r: Rect, stroke: Stroke) {
    let c = r.center();
    let radius = r.width() * 0.36;
    painter.circle_stroke(c, radius, stroke);
    painter.line_segment([c, c + vec2(0.0, -radius * 0.65)], stroke);
    painter.line_segment([c, c + vec2(radius * 0.5, 0.0)], stroke);
}

fn book(painter: &Painter, r: Rect, stroke: Stroke) {
    let page = Rect::from_center_size(r.center(), vec2(r.width() * 0.55, r.height() * 0.7));
    painter.rect_stroke(page, 3.0, stroke, egui::StrokeKind::Middle);
    for dy in [-0.15, 0.0, 0.15] {
        let y = page.center().y + r.height() * dy;
        let x = page.left() + page.width() * 0.25;
        painter.line_segment(
            [pos2(x, y), pos2(page.right() - page.width() * 0.2, y)],
            stroke,
        );
    }
}

/// Paints `icon` inside `rect` with the given colour.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new((rect.width() / 12.0).max(1.5), color);
    match icon {
        Icon::Play => play(painter, rect, color),
        Icon::Pause => pause(painter, rect, color),
        Icon::Rewind => double_triangle(painter, rect, false, color),
        Icon::Forward => double_triangle(painter, rect, true, color),
        Icon::Search => search(painter, rect, stroke),
        Icon::Menu => menu(painter, rect, stroke),
        Icon::Back => back(painter, rect, stroke),
        Icon::More => more(painter, rect, color),
        Icon::Volume => volume(painter, rect, stroke),
        Icon::Timer => timer(painter, rect, stroke),
        Icon::Book => book(painter, rect, stroke),
    }
}

pub fn play_pause(playing: bool) -> Icon {
    if playing {
        return Icon::Pause;
    }
    Icon::Play
}

/// A flat round button showing an icon, with a hover highlight.
pub fn button(ui: &mut Ui, icon: Icon, size: f32, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size + 10.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        if response.hovered() || response.has_focus() {
            ui.painter()
                .circle_filled(rect.center(), rect.width() / 2.0, visuals.weak_bg_fill);
        }
        let color = visuals.fg_stroke.color;
        paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), Vec2::splat(size)),
            icon,
            color,
        );
    }
    response.on_hover_text(tooltip)
}

/// A round button filled with the accent colour (main play button).
pub fn filled_button(ui: &mut Ui, icon: Icon, size: f32, fill: Color32, fg: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            fill.gamma_multiply(0.85)
        } else {
            fill
        };
        ui.painter().circle_filled(rect.center(), size / 2.0, fill);
        let inner = Rect::from_center_size(rect.center(), Vec2::splat(size * 0.5));
        paint(ui.painter(), inner, icon, fg);
    }
    response
}
