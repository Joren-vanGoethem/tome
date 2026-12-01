//! Library page: Author/Reader sidebar and the book grid.

use eframe::egui;

use egui::{Align2, CornerRadius, Id, Label, Margin, Rect, RichText, Sense, Ui, Vec2, vec2};

use crate::model::{Book, BookPosition};

use super::actions::Action;
use super::icons::{self, Icon};
use super::library_filter::{LibraryView, name_list, visible_books};
use super::strings as s;
use super::theme::{self, CARD_RADIUS};
use super::view::ViewCx;
use super::widgets;

pub const CARD_COVER: u32 = 200;
const CARD_MARGIN: i8 = 8;
const GRID_GAP: f32 = 16.0;
const MAX_COLUMNS: usize = 6;
const PLAY_BUTTON: f32 = 48.0;
const MIN_CARD_COVER: u32 = 100;

/// 1–6 columns of cards with `cover`-pixel covers that fit `width`.
pub fn grid_columns(width: f32, cover: u32) -> usize {
    let card = cover as f32 + 2.0 * CARD_MARGIN as f32;
    let fit = ((width + GRID_GAP) / (card + GRID_GAP)).floor() as usize;
    fit.clamp(1, MAX_COLUMNS)
}

/// Cover size of a card: two columns on phones, [`CARD_COVER`] otherwise.
pub fn card_cover(width: f32, compact: bool) -> u32 {
    if !compact {
        return CARD_COVER;
    }
    let half = (width - GRID_GAP) / 2.0 - 2.0 * CARD_MARGIN as f32;
    (half.floor().max(0.0) as u32).clamp(MIN_CARD_COVER, CARD_COVER)
}

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    if cx.state.view != LibraryView::Recent && widgets::is_compact(ui) {
        egui::Panel::top("tome-names").show(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| name_items(ui, cx));
            });
        });
    } else if cx.state.view != LibraryView::Recent {
        egui::Panel::left("tome-names")
            .resizable(true)
            .default_size(200.0)
            .show(ui, |ui| sidebar(ui, cx));
    }
    egui::CentralPanel::default().show(ui, |ui| grid(ui, cx));
}

fn sidebar(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space(6.0);
        name_items(ui, cx);
    });
}

/// "All" plus every author or reader, in the sidebar or the phone chip row.
fn name_items(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let library = cx.library;
    let names = name_list(&library.books, cx.state.view, &cx.filter(None));
    let selected = cx.state.selected_name.clone();
    if ui.selectable_label(selected.is_none(), s::ALL).clicked() {
        cx.push(Action::SelectName(None));
    }
    for name in names {
        let is_selected = selected.as_deref() == Some(name.as_str());
        if ui.selectable_label(is_selected, name.as_str()).clicked() {
            cx.push(Action::SelectName(Some(name)));
        }
    }
}

fn grid(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let library = cx.library;
    let selected = cx.state.selected_name.clone();
    let books = visible_books(&library.books, &cx.filter(selected.as_deref()));
    if books.is_empty() {
        empty_library(ui, cx.state.view);
        return;
    }
    let cover = card_cover(ui.available_width(), widgets::is_compact(ui));
    let columns = grid_columns(ui.available_width(), cover);
    let card_width = cover as f32 + 2.0 * CARD_MARGIN as f32;
    let used = columns as f32 * card_width + (columns - 1) as f32 * GRID_GAP;
    let indent = ((ui.available_width() - used) / 2.0).max(0.0);
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(GRID_GAP / 2.0);
            for row in books.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    ui.spacing_mut().item_spacing.x = GRID_GAP;
                    for book in row {
                        card(ui, cx, book, cover);
                    }
                });
                ui.add_space(GRID_GAP);
            }
        });
}

fn empty_library(ui: &mut Ui, view: LibraryView) {
    if view == LibraryView::Recent {
        widgets::empty_state(ui, s::NO_RECENT_TITLE, s::NO_RECENT_TEXT);
        return;
    }
    widgets::empty_state(ui, s::NO_BOOKS, "");
}

fn card(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book, cover_px: u32) {
    let palette = theme::palette_of(ui);
    let frame = egui::Frame::new()
        .fill(palette.card)
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(Margin::same(CARD_MARGIN));
    frame.show(ui, |ui| {
        ui.set_width(cover_px as f32);
        ui.vertical(|ui| {
            let cover = widgets::cover(ui, cx.covers, book, cover_px, Sense::click());
            cover_overlay(ui, cx, book, &cover);
            if cover.clicked() {
                cx.push(Action::OpenDetail(book.id));
            }
            cover.context_menu(|ui| book_menu(ui, cx, book));
            ui.add(Label::new(RichText::new(&book.name).strong()).truncate());
            let author = RichText::new(book.author_for(cx.swap())).color(palette.muted);
            ui.add(Label::new(author).truncate());
        });
    });
}

/// Hover-revealed play button with progress ring and the menu button.
fn cover_overlay(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book, cover: &egui::Response) {
    let playing = cx.is_playing_book(book.id);
    let rect = cover.rect;
    let more_id = ui.scope_id().with(("card-more", book.id));
    // Keep the overlay while its menu is open, or the menu would close as
    // soon as the pointer leaves the cover.
    let menu_open = egui::Popup::is_id_open(ui.ctx(), more_id.with("popup"));
    let hovered = ui.rect_contains_pointer(rect) || menu_open;
    if !hovered && !playing {
        return;
    }
    let play_rect = Rect::from_center_size(
        rect.right_bottom() - Vec2::splat(PLAY_BUTTON / 2.0 + 10.0),
        Vec2::splat(PLAY_BUTTON),
    );
    let play = ui.interact(
        play_rect,
        ui.scope_id().with(("card-play", book.id)),
        Sense::click(),
    );
    paint_play_button(ui, play_rect, playing, cx.fraction(book), play.hovered());
    if play.on_hover_text(play_label(playing)).clicked() {
        cx.push(Action::PlayPauseBook(book.id));
    }
    if !hovered {
        return;
    }
    let more_rect = Rect::from_min_size(rect.right_top() + vec2(-38.0, 6.0), Vec2::splat(32.0));
    let more = ui.interact(more_rect, more_id, Sense::click());
    paint_more_button(ui, more_rect, more.hovered());
    egui::Popup::menu(&more).show(|ui| book_menu(ui, cx, book));
}

fn play_label(playing: bool) -> &'static str {
    if playing {
        return s::PAUSE;
    }
    s::PLAY
}

fn paint_play_button(ui: &Ui, rect: Rect, playing: bool, fraction: f32, hovered: bool) {
    let palette = theme::palette_of(ui);
    let fill = if hovered {
        palette.accent
    } else {
        palette.accent.gamma_multiply(0.9)
    };
    let painter = ui.painter();
    painter.circle_filled(
        rect.center(),
        PLAY_BUTTON / 2.0,
        egui::Color32::from_black_alpha(90),
    );
    painter.circle_filled(rect.center(), PLAY_BUTTON / 2.0 - 5.0, fill);
    widgets::progress_ring(ui, rect.center(), PLAY_BUTTON / 2.0 - 2.0, fraction, 4.0);
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(PLAY_BUTTON * 0.42));
    icons::paint(
        painter,
        inner,
        icons::play_pause(playing),
        palette.on_accent,
    );
}

fn paint_more_button(ui: &Ui, rect: Rect, hovered: bool) {
    let alpha = if hovered { 160 } else { 110 };
    let painter = ui.painter();
    painter.circle_filled(
        rect.center(),
        rect.width() / 2.0,
        egui::Color32::from_black_alpha(alpha),
    );
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(rect.width() * 0.6));
    icons::paint(painter, inner, Icon::More, egui::Color32::WHITE);
}

/// Card menu (also used by right-click).
pub fn book_menu(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    let finished = book.position == BookPosition::Finished;
    let read_label = if finished {
        s::MARK_UNREAD
    } else {
        s::MARK_READ
    };
    if ui.button(read_label).clicked() {
        cx.push(Action::SetRead(book.id, !finished));
    }
    if ui
        .add_enabled(
            book.last_played > 0,
            egui::Button::new(s::REMOVE_FROM_RECENTS),
        )
        .clicked()
    {
        cx.push(Action::RemoveFromRecents(book.id));
    }
    // Android has no file manager to hand a folder to.
    if cfg!(not(target_os = "android")) && ui.button(s::OPEN_IN_FILES).clicked() {
        cx.push(Action::OpenInFiles(book.id));
    }
    if ui.button(s::EDIT_PEOPLE).clicked() {
        cx.push(Action::EditPeople(book.id));
    }
    ui.separator();
    if ui.button(s::REMOVE_FROM_LIBRARY).clicked() {
        cx.push(Action::AskRemoveBook(book.id));
    }
}

/// Centered overlay text used by the drag-and-drop hint.
pub fn drop_overlay(ctx: &egui::Context) {
    let rect = ctx.content_rect();
    let palette = theme::palette(ctx.global_style().visuals.dark_mode);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        Id::unique("tome-drop"),
    ));
    painter.rect_filled(rect, 0.0, palette.overlay);
    let font = egui::FontId::proportional(28.0);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        s::DROP_HINT,
        font,
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_has_one_to_six_columns() {
        assert_eq!(grid_columns(100.0, CARD_COVER), 1);
        assert_eq!(grid_columns(216.0 * 2.0 + GRID_GAP, CARD_COVER), 2);
        assert_eq!(grid_columns(10_000.0, CARD_COVER), MAX_COLUMNS);
    }

    #[test]
    fn phones_get_two_columns_of_smaller_cards() {
        let width = 380.0;
        let cover = card_cover(width, true);
        assert!(cover < CARD_COVER);
        assert_eq!(grid_columns(width, cover), 2);
        assert_eq!(card_cover(width, false), CARD_COVER);
        assert_eq!(card_cover(10_000.0, true), CARD_COVER);
    }
}
