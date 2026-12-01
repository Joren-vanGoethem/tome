//! Bottom player bar: cover, titles, transport, chapter seek bar,
//! speed, volume and sleep timer.

use eframe::egui;

use std::time::Duration;

use egui::{
    Align, Label, Layout, PopupCloseBehavior, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2,
};

use crate::audio::{MAX_SPEED, MIN_SPEED, SPEED_STEP};
use crate::core::SleepTimer;
use crate::model::{Book, Chapter};
use crate::timefmt;

use super::actions::Action;
use super::icons::{self, Icon};
use super::library_filter::by_speed;
use super::sleep_timer;
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const BAR_COVER: u32 = 46;
const RIGHT_CONTROLS: f32 = 170.0;
const TIME_LABEL: f32 = 64.0;
const TITLES_WIDTH: f32 = 180.0;
/// Rewind, play and forward buttons with their spacing.
const COMPACT_TRANSPORT: f32 = 150.0;
/// Speed and sleep-timer buttons on the compact seek row.
const COMPACT_RIGHT: f32 = 110.0;

/// Seek-bar labels: elapsed and "-remaining", both speed-adjusted and
/// formatted with the chapter length as the hour-width reference.
pub fn seek_labels(position: Duration, length: Duration, speed: f32) -> (String, String) {
    let max = Some(by_speed(length, speed));
    let elapsed = timefmt::clock(by_speed(position, speed), max, true);
    let left = timefmt::clock(by_speed(length.saturating_sub(position), speed), max, true);
    (elapsed, format!("-{left}"))
}

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let (Some(book), Some(chapter)) = (cx.player.book(), cx.player.chapter()) else {
        return;
    };
    let (book, chapter) = (book.clone(), chapter.clone());
    ui.add_space(6.0);
    if widgets::is_compact(ui) {
        compact(ui, cx, &book, &chapter);
        ui.add_space(6.0);
        return;
    }
    ui.horizontal(|ui| {
        cover(ui, cx, &book);
        titles(ui, &book, &chapter, TITLES_WIDTH);
        transport(ui, cx);
        let seek_width = (ui.available_width() - RIGHT_CONTROLS).max(120.0);
        seek_bar(ui, cx, &chapter, seek_width);
        speed_popover(ui, cx);
        volume_popover(ui, cx);
        timer_popover(ui, cx);
    });
    ui.add_space(6.0);
}

/// Phones: cover, titles and transport, with the seek bar, speed and
/// sleep timer on a second row (volume is on the hardware keys).
fn compact(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book, chapter: &Chapter) {
    ui.horizontal(|ui| {
        cover(ui, cx, book);
        let width = (ui.available_width() - COMPACT_TRANSPORT).max(60.0);
        titles(ui, book, chapter, width);
        transport(ui, cx);
    });
    ui.horizontal(|ui| {
        let seek_width = (ui.available_width() - COMPACT_RIGHT).max(120.0);
        seek_bar(ui, cx, chapter, seek_width);
        speed_popover(ui, cx);
        timer_popover(ui, cx);
    });
}

fn cover(ui: &mut Ui, cx: &mut ViewCx<'_>, book: &Book) {
    let cover = widgets::cover(ui, cx.covers, book, BAR_COVER, Sense::click());
    if cover
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        cx.push(Action::OpenDetail(book.id));
    }
}

fn titles(ui: &mut Ui, book: &Book, chapter: &Chapter, width: f32) {
    let muted = theme::palette_of(ui).muted;
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.add(Label::new(RichText::new(&book.name).strong()).truncate());
        ui.add(Label::new(RichText::new(chapter.display_name()).color(muted)).truncate());
    });
}

fn transport(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let palette = theme::palette_of(ui);
    if icons::button(ui, Icon::Rewind, 20.0, s::REWIND).clicked() {
        cx.push(Action::Rewind);
    }
    let icon = icons::play_pause(cx.player.is_playing());
    let label = if cx.player.is_playing() {
        s::PAUSE
    } else {
        s::PLAY
    };
    let play = icons::filled_button(ui, icon, 40.0, palette.accent, palette.on_accent);
    if play.on_hover_text(label).clicked() {
        cx.push(Action::TogglePlayback);
    }
    if icons::button(ui, Icon::Forward, 20.0, s::FORWARD).clicked() {
        cx.push(Action::Forward);
    }
}

fn seek_bar(ui: &mut Ui, cx: &mut ViewCx<'_>, chapter: &Chapter, width: f32) {
    let length = chapter.length.as_secs_f32();
    let live = cx.player.position_in_chapter().as_secs_f32();
    let mut value = cx.state.seek_preview.unwrap_or(live).min(length);
    let speed = cx.player.speed();
    let (elapsed, remaining) = seek_labels(Duration::from_secs_f32(value), chapter.length, speed);
    ui.add_sized([TIME_LABEL, 20.0], Label::new(elapsed));
    ui.spacing_mut().slider_width = (width - 2.0 * TIME_LABEL - 24.0).max(60.0);
    let response = ui.add(egui::Slider::new(&mut value, 0.0..=length.max(0.001)).show_value(false));
    ui.add_sized([TIME_LABEL, 20.0], Label::new(remaining));
    if response.dragged() {
        cx.state.seek_preview = Some(value);
        return;
    }
    if response.drag_stopped() || response.changed() {
        cx.state.seek_preview = None;
        cx.push(Action::Seek(Duration::from_secs_f32(value.max(0.0))));
    }
}

fn popover(response: &egui::Response, add: impl FnOnce(&mut Ui)) {
    egui::Popup::from_toggle_button_response(response)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(add);
}

/// Width of the widest speed label, so the speed button and its popover
/// keep their size and position while the speed changes.
fn speed_label_width(ui: &Ui, style: egui::TextStyle) -> f32 {
    let steps = ((MAX_SPEED - MIN_SPEED) / SPEED_STEP).round() as u32;
    (0..=steps)
        .map(|step| MIN_SPEED + step as f32 * SPEED_STEP)
        .map(|speed| {
            egui::WidgetText::from(timefmt::speed_label(speed))
                .into_galley(ui, None, f32::INFINITY, style.clone())
                .size()
                .x
        })
        .fold(0.0, f32::max)
}

fn speed_popover(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let speed = cx.player.speed();
    let padding = 2.0 * ui.spacing().button_padding.x;
    let width = speed_label_width(ui, egui::TextStyle::Button) + padding;
    let button = egui::Button::new(timefmt::speed_label(speed)).min_size(Vec2::new(width, 0.0));
    let button = ui.add(button).on_hover_text(s::PLAYBACK_SPEED);
    popover(&button, |ui| {
        ui.label(RichText::new(s::PLAYBACK_SPEED).strong());
        let mut value = speed;
        ui.spacing_mut().slider_width = 220.0;
        let slider = egui::Slider::new(&mut value, MIN_SPEED..=MAX_SPEED)
            .step_by(f64::from(SPEED_STEP))
            .show_value(false);
        let response = ui.add(slider);
        paint_speed_mark(ui, response.rect);
        ui.horizontal(|ui| {
            let label_width = speed_label_width(ui, egui::TextStyle::Body);
            let height = ui.spacing().interact_size.y;
            ui.add_sized(
                [label_width, height],
                Label::new(timefmt::speed_label(value)),
            );
            if ui.small_button(timefmt::speed_label(1.0)).clicked() {
                cx.push(Action::SetSpeed(1.0));
            }
        });
        if response.changed() {
            cx.push(Action::SetSpeed(value));
        }
    });
}

/// Tick under the slider at 1.0 x.
fn paint_speed_mark(ui: &Ui, rect: Rect) {
    let radius = rect.height() / 2.0;
    let usable = rect.width() - 2.0 * radius;
    let x = rect.left() + radius + usable * (1.0 - MIN_SPEED) / (MAX_SPEED - MIN_SPEED);
    let color = theme::palette_of(ui).muted;
    ui.painter().line_segment(
        [pos2(x, rect.bottom()), pos2(x, rect.bottom() + 5.0)],
        Stroke::new(2.0, color),
    );
}

fn volume_popover(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let button = icons::button(ui, Icon::Volume, 18.0, s::VOLUME);
    let volume = cx.player.volume();
    popover(&button, |ui| {
        let mut value = volume;
        let slider = egui::Slider::new(&mut value, 0.0..=1.0)
            .vertical()
            .show_value(false);
        if ui.add(slider).changed() {
            cx.push(Action::SetVolume(value));
        }
    });
}

fn timer_popover(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let active = cx.player.sleep_timer() != SleepTimer::Off;
    let button = icons::button(ui, Icon::Timer, 18.0, s::SLEEP_TIMER);
    if active {
        let dot = button.rect.right_top() + Vec2::new(-6.0, 6.0);
        ui.painter()
            .circle_filled(dot, 4.0, theme::palette_of(ui).accent);
    }
    popover(&button, |ui| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| sleep_timer::show(ui, cx));
    });
}
