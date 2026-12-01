//! Small reusable widgets: covers with placeholder, progress ring, empty
//! states, path entry with a portal-free fallback.

use eframe::egui;

use std::f32::consts::TAU;
use std::path::PathBuf;

use egui::{
    Align, CornerRadius, Layout, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, Ui, Vec2,
};

use crate::model::Book;

use super::covers::Covers;
use super::icons::{self, Icon, arc_points};
use super::strings as s;
use super::theme::{self, COVER_RADIUS};

/// Below this width (phones in portrait) pages stack instead of using
/// side-by-side columns.
pub const COMPACT_WIDTH: f32 = 600.0;

/// Whether `ui` is narrower than [`COMPACT_WIDTH`].
pub fn is_compact(ui: &Ui) -> bool {
    ui.ctx().content_rect().width() < COMPACT_WIDTH
}

/// Square cover of `px` logical pixels; a book icon when there is none.
pub fn cover(ui: &mut Ui, covers: &mut Covers, book: &Book, px: u32, sense: Sense) -> Response {
    let size = Vec2::splat(px as f32);
    let radius = CornerRadius::same(COVER_RADIUS);
    if let Some(texture) = covers.texture(ui.ctx(), book, px) {
        let image = egui::Image::from_texture(&texture)
            .fit_to_exact_size(size)
            .corner_radius(radius)
            .sense(sense);
        return ui.add(image);
    }
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let palette = theme::palette_of(ui);
    ui.painter().rect_filled(rect, radius, palette.placeholder);
    let icon_rect = Rect::from_center_size(rect.center(), size * 0.45);
    icons::paint(ui.painter(), icon_rect, Icon::Book, palette.muted);
    response
}

/// Ring from 12 o'clock clockwise; nothing at 0.
pub fn progress_ring(ui: &Ui, center: Pos2, radius: f32, fraction: f32, width: f32) {
    if fraction <= 0.0 {
        return;
    }
    let points = arc_points(center, radius, 0.0, TAU * fraction.min(1.0));
    let stroke = Stroke::new(width, egui::Color32::WHITE);
    ui.painter().add(Shape::line(points, stroke));
}

/// Centered title + explanation, used for empty pages.
pub fn empty_state(ui: &mut Ui, title: &str, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        ui.heading(RichText::new(title).strong());
        ui.add_space(6.0);
        ui.label(RichText::new(text).color(theme::palette_of(ui).muted));
    });
}

/// Text entry for a path with an "Add"/"Locate" button: the fallback when
/// no xdg-desktop-portal FileChooser is available. Returns the entered
/// path on Enter or button click.
pub fn path_entry(ui: &mut Ui, buffer: &mut String, hint: &str, button: &str) -> Option<PathBuf> {
    ui.horizontal(|ui| {
        let edit = egui::TextEdit::singleline(buffer)
            .hint_text(hint)
            .desired_width(ui.available_width() - 90.0);
        let response = ui.add(edit);
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let clicked = ui
            .add_enabled(!buffer.trim().is_empty(), egui::Button::new(button))
            .clicked();
        let text = buffer.trim();
        if (entered || clicked) && !text.is_empty() {
            return Some(expand_home(text));
        }
        None
    })
    .inner
}

/// Expands a leading `~/` so typed paths behave like in a shell.
pub fn expand_home(text: &str) -> PathBuf {
    if let Some(rest) = text.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(text)
}

/// A section heading in dialogs and preferences.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(
        RichText::new(title)
            .strong()
            .color(theme::palette_of(ui).accent),
    );
}

/// A right-aligned row of dialog buttons; returns the clicked label index.
pub fn dialog_buttons(ui: &mut Ui, labels: &[&str]) -> Option<usize> {
    let mut clicked = None;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        for (index, label) in labels.iter().enumerate().rev() {
            if ui.button(*label).clicked() {
                clicked = Some(index);
            }
        }
    });
    clicked
}

/// The "Browse…" button next to a path entry.
pub fn browse_button(ui: &mut Ui, enabled: bool) -> bool {
    ui.add_enabled(enabled, egui::Button::new(s::BROWSE))
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_home_only_touches_tilde_prefix() {
        assert_eq!(expand_home("/abs/path"), PathBuf::from("/abs/path"));
        if let Some(home) = dirs::home_dir() {
            assert_eq!(expand_home("~/Books"), home.join("Books"));
        }
    }
}
