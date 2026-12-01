//! Book detail page.

use eframe::egui;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{Align, CornerRadius, Label, Layout, Margin, RichText, Sense, Shape, Ui, Vec2};

use crate::model::{Book, Chapter, ChapterId};
use crate::timefmt;

use super::actions::Action;
use super::icons::{self, Icon};
use super::library_filter::{by_speed, chapters_by_disc, is_on_external_storage};
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const DETAIL_COVER: u32 = 256;
const ROW_HEIGHT: f32 = 34.0;

/// Play button text.
pub fn play_button_label(playing: bool, progress: Duration) -> &'static str {
    if playing {
        return s::PAUSE;
    }
    if progress.is_zero() {
        return s::START;
    }
    s::RESUME
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// What the header part of the page shows, computed once per frame.
struct Summary {
    fraction: f32,
    elapsed: Duration,
    total: Duration,
    speed: f32,
    playing: bool,
}

fn summary(cx: &ViewCx<'_>, book: &Book) -> Summary {
    let speed = if cx.is_loaded(book.id) {
        cx.player.speed()
    } else {
        book.speed
    };
    let fraction = cx.fraction(book);
    let duration = book.duration();
    Summary {
        fraction,
        elapsed: duration.mul_f32(fraction),
        total: duration,
        speed,
        playing: cx.is_playing_book(book.id),
    }
}

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.add_space(12.0);
            if cx.library.has_missing_files(book) {
                banner(ui);
            }
            if widgets::is_compact(ui) {
                let px = DETAIL_COVER.min(ui.available_width() as u32);
                ui.vertical_centered(|ui| widgets::cover(ui, cx.covers, book, px, Sense::hover()));
                ui.add_space(12.0);
                info(ui, cx, book);
            } else {
                ui.horizontal_top(|ui| {
                    widgets::cover(ui, cx.covers, book, DETAIL_COVER, Sense::hover());
                    ui.add_space(16.0);
                    ui.vertical(|ui| info(ui, cx, book));
                });
            }
            ui.add_space(16.0);
            chapters(ui, cx, book);
        });
}

fn banner(ui: &mut Ui) {
    let palette = theme::palette_of(ui);
    egui::Frame::new()
        .fill(palette.warning_bg)
        .corner_radius(CornerRadius::same(theme::COVER_RADIUS))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(s::MISSING_FILES_BANNER);
        });
    ui.add_space(10.0);
}

fn info(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    let sum = summary(cx, book);
    let palette = theme::palette_of(ui);
    ui.horizontal_top(|ui| {
        // Leaves room for the menu button; long titles wrap on phones.
        let title = Vec2::new(
            (ui.available_width() - 36.0).max(0.0),
            ui.available_height(),
        );
        ui.allocate_ui(title, |ui| {
            ui.add(Label::new(RichText::new(&book.name).strong().size(24.0)).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            detail_menu(ui, cx, book)
        });
    });
    let author = ui.add(
        Label::new(RichText::new(book.author_for(cx.swap())).size(16.0)).sense(Sense::click()),
    );
    let reader = ui.add(
        Label::new(RichText::new(book.reader_for(cx.swap())).color(palette.muted))
            .sense(Sense::click()),
    );
    if author.clicked() || reader.clicked() {
        cx.push(Action::EditPeople(book.id));
    }
    author.on_hover_text(s::EDIT_PEOPLE);
    reader.on_hover_text(s::EDIT_PEOPLE);
    ui.add_space(12.0);
    let max = Some(by_speed(sum.total, sum.speed));
    ui.add(
        egui::ProgressBar::new(sum.fraction)
            .desired_height(8.0)
            .fill(palette.accent),
    );
    ui.horizontal(|ui| {
        ui.label(timefmt::clock(by_speed(sum.elapsed, sum.speed), max, true));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(timefmt::clock(by_speed(sum.total, sum.speed), max, true));
        });
    });
    ui.add_space(8.0);
    let label = play_button_label(sum.playing, sum.elapsed);
    let button = egui::Button::new(RichText::new(label).color(palette.on_accent).strong())
        .fill(palette.accent)
        .min_size(Vec2::new(120.0, 34.0));
    if ui.add(button).clicked() {
        cx.push(Action::PlayPauseBook(book.id));
    }
    ui.add_space(8.0);
    let remaining = by_speed(sum.total.saturating_sub(sum.elapsed), sum.speed);
    let remaining = format!("{} {}", timefmt::human(remaining), s::REMAINING_SUFFIX);
    ui.label(RichText::new(remaining).color(palette.muted));
    let delta = timefmt::date_delta(book.last_played, now_unix());
    ui.label(RichText::new(format!("{} {delta}", s::LAST_PLAYED_PREFIX)).color(palette.muted));
}

fn detail_menu(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    let more = icons::button(ui, Icon::More, 18.0, s::MAIN_MENU);
    let can_offline = !cx.locked && is_on_external_storage(book, &cx.library.storages);
    egui::Popup::menu(&more).show(|ui| {
        let mut offline = book.offline;
        let checkbox = egui::Checkbox::new(&mut offline, s::AVAILABLE_OFFLINE);
        if ui.add_enabled(can_offline, checkbox).changed() {
            cx.push(Action::SetOffline(book.id, offline));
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
    });
}

/// The chapter that carries the play/pause indicator.
fn current_chapter(cx: &ViewCx<'_>, book: &Book) -> Option<ChapterId> {
    if cx.is_loaded(book.id) {
        return cx.player.chapter().map(|c| c.id);
    }
    book.chapters
        .get(book.current_chapter_index())
        .map(|c| c.id)
}

fn chapters(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    let groups = chapters_by_disc(book);
    let current = current_chapter(cx, book);
    let multi_disc = groups.len() > 1;
    for (disc, indices) in groups {
        let title = if multi_disc {
            format!("Disc {disc}")
        } else {
            s::CHAPTERS.to_string()
        };
        widgets::section(ui, &title);
        for index in indices {
            let chapter = &book.chapters[index];
            let is_current = current == Some(chapter.id);
            if chapter_row(ui, cx, chapter, is_current).clicked() {
                cx.push(Action::PlayChapter(book.id, chapter.id));
            }
        }
    }
}

fn length_text(chapter: &Chapter, missing: bool) -> String {
    if missing {
        return s::FILE_NOT_FOUND.to_string();
    }
    timefmt::clock(chapter.length, None, true)
}

fn chapter_row(
    ui: &mut Ui,
    cx: &ViewCx<'_>,
    chapter: &Chapter,
    is_current: bool,
) -> egui::Response {
    let palette = theme::palette_of(ui);
    let background = ui.painter().add(Shape::Noop);
    let missing = cx.library.missing.contains(&chapter.id);
    let inner = ui.horizontal(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        let (slot, _) = ui.allocate_exact_size(Vec2::new(32.0, 18.0), Sense::hover());
        if is_current {
            let icon = icons::play_pause(cx.is_playing_book(chapter.book_id));
            let icon_rect = egui::Rect::from_center_size(slot.center(), Vec2::splat(16.0));
            icons::paint(ui.painter(), icon_rect, icon, palette.accent);
        } else {
            let font = egui::FontId::proportional(14.0);
            let number = chapter.number.to_string();
            ui.painter().text(
                slot.center(),
                egui::Align2::CENTER_CENTER,
                number,
                font,
                palette.muted,
            );
        }
        ui.add(
            Label::new(chapter.display_name())
                .truncate()
                .selectable(false),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(length_text(chapter, missing)).color(palette.muted));
        });
    });
    let rect = inner.response.rect;
    let response = ui.interact(
        rect,
        ui.scope_id().with(("chapter", chapter.id)),
        Sense::click(),
    );
    if response.hovered() || is_current {
        let fill = ui
            .visuals()
            .widgets
            .hovered
            .weak_bg_fill
            .gamma_multiply(0.6);
        ui.painter()
            .set(background, Shape::rect_filled(rect.expand(2.0), 6.0, fill));
    }
    let tooltip = chapter
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    response.on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_label_follows_r_5_10() {
        assert_eq!(play_button_label(true, Duration::ZERO), s::PAUSE);
        assert_eq!(play_button_label(false, Duration::ZERO), s::START);
        assert_eq!(play_button_label(false, Duration::from_secs(3)), s::RESUME);
    }
}
