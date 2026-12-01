//! Preferences window (§8). Error reporting is omitted on purpose: Tome
//! sends no telemetry.

use eframe::egui;

use egui::{RichText, Ui};

use crate::model::Storage;
use crate::network;
use crate::settings::{DURATION_STEP_SECS, MAX_SKIP_SECS, MIN_SKIP_SECS, Theme};

use super::actions::{Action, PickPurpose};
use super::sharing;
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const WINDOW_WIDTH: f32 = 520.0;

/// The default storage and the only storage cannot be removed.
pub fn can_remove(storage: &Storage, count: usize) -> bool {
    !storage.default && count > 1
}

pub fn show(ctx: &egui::Context, cx: &mut ViewCx<'_>) {
    let mut open = cx.state.preferences.open;
    let screen = ctx.content_rect();
    let window = egui::Window::new(s::PREFERENCES)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_width(WINDOW_WIDTH.min(screen.width() - 16.0))
        .max_width(screen.width() - 16.0)
        .max_height(screen.height() - 32.0);
    // Phones: a centred sheet using the whole screen.
    let window = if screen.width() < widgets::COMPACT_WIDTH {
        let size = egui::vec2(screen.width() - 32.0, screen.height() - 96.0);
        window
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .fixed_size(size)
    } else {
        window
    };
    window.show(ctx, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            general(ui, cx);
            ui.separator();
            storage(ui, cx);
            #[cfg(not(target_os = "android"))]
            {
                ui.separator();
                sharing::preferences_section(ui, cx);
            }
        });
    });
    cx.state.preferences.open = open;
}

fn skip_slider(ui: &mut Ui, label: &str, value: u32) -> Option<u32> {
    let mut secs = value;
    let slider = egui::Slider::new(&mut secs, MIN_SKIP_SECS..=MAX_SKIP_SECS)
        .step_by(f64::from(DURATION_STEP_SECS))
        .text(label);
    ui.add(slider).changed().then_some(secs)
}

fn general(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let settings = cx.settings;
    widgets::section(ui, s::PREF_TAGS);
    let mut swap = settings.swap_author_reader;
    if ui
        .checkbox(&mut swap, s::PREF_SWAP)
        .on_hover_text(s::PREF_SWAP_HINT)
        .changed()
    {
        cx.push(Action::SetSwap(swap));
    }
    widgets::section(ui, s::PREF_PLAYBACK);
    let mut replay = settings.replay;
    if ui
        .checkbox(&mut replay, s::PREF_REPLAY)
        .on_hover_text(s::PREF_REPLAY_HINT)
        .changed()
    {
        cx.push(Action::SetReplay(replay));
    }
    if let Some(secs) = skip_slider(ui, s::PREF_REWIND, settings.rewind_secs) {
        cx.push(Action::SetRewindSecs(secs));
    }
    if let Some(secs) = skip_slider(ui, s::PREF_FORWARD, settings.forward_secs) {
        cx.push(Action::SetForwardSecs(secs));
    }
    widgets::section(ui, s::PREF_APPEARANCE);
    let mut choice = settings.theme;
    ui.horizontal(|ui| {
        ui.selectable_value(&mut choice, Theme::System, s::THEME_SYSTEM);
        ui.selectable_value(&mut choice, Theme::Light, s::THEME_LIGHT);
        ui.selectable_value(&mut choice, Theme::Dark, s::THEME_DARK);
    });
    if choice != settings.theme {
        cx.push(Action::SetTheme(choice));
    }
}

fn storage(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    widgets::section(ui, s::PREF_ARTWORK);
    let mut prefer = cx.settings.prefer_external_cover;
    if ui.checkbox(&mut prefer, s::PREF_PREFER_EXTERNAL).changed() {
        cx.push(Action::SetPreferExternal(prefer));
    }
    widgets::section(ui, s::PREF_LOCATIONS);
    if cx.locked {
        ui.label(RichText::new(s::PREF_LOCKED).color(theme::palette_of(ui).muted));
    }
    let enabled = !cx.locked;
    let library = cx.library;
    let storages = &library.storages;
    ui.add_enabled_ui(enabled, |ui| {
        for storage in storages {
            storage_row(ui, cx, storage, storages.len());
        }
        add_storage(ui, cx);
    });
}

fn storage_row(ui: &mut Ui, cx: &mut ViewCx<'_>, storage: &Storage, count: usize) {
    let palette = theme::palette_of(ui);
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(sharing::storage_label(&storage.path)).strong());
            if storage.default {
                ui.label(RichText::new(s::PREF_DEFAULT).color(palette.accent));
            }
        });
        // Wraps so the buttons fit a phone screen.
        ui.horizontal_wrapped(|ui| storage_buttons(ui, cx, storage, count));
        rebase_entry(ui, cx, storage);
    });
}

fn storage_buttons(ui: &mut Ui, cx: &mut ViewCx<'_>, storage: &Storage, count: usize) {
    // A network storage is always "external" and has no folder to pick.
    let local = !network::is_remote(&storage.path);
    let mut external = storage.external;
    if local && ui.checkbox(&mut external, s::PREF_EXTERNAL).changed() {
        cx.push(Action::SetStorageExternal(storage.id, external));
    }
    // The default storage receives dropped files, so it must be local.
    if local
        && ui
            .add_enabled(!storage.default, egui::Button::new(s::PREF_SET_DEFAULT))
            .clicked()
    {
        cx.push(Action::SetDefaultStorage(storage.id));
    }
    if local && ui.button(s::PREF_CHANGE_PATH).clicked() {
        let typed = storage.path.display().to_string();
        cx.state.preferences.rebase = Some((storage.id, typed));
        cx.push(Action::Pick(PickPurpose::RebaseStorage(storage.id)));
    }
    let removable = can_remove(storage, count);
    if ui
        .add_enabled(removable, egui::Button::new(s::REMOVE))
        .clicked()
    {
        cx.push(Action::RemoveStorage(storage.id));
    }
}

/// Typed fallback for "Change Location" (no portal file chooser).
fn rebase_entry(ui: &mut Ui, cx: &mut ViewCx<'_>, storage: &Storage) {
    let Some((id, typed)) = &mut cx.state.preferences.rebase else {
        return;
    };
    if *id != storage.id {
        return;
    }
    let Some(path) = widgets::path_entry(ui, typed, s::TYPE_PATH_HINT, s::PREF_CHANGE_PATH) else {
        return;
    };
    cx.state.preferences.rebase = None;
    cx.push(Action::RebaseStorage(storage.id, path));
}

fn add_storage(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(s::PREF_ADD_STORAGE).strong());
        if widgets::browse_button(ui, true) {
            cx.push(Action::Pick(PickPurpose::AddStorage));
        }
    });
    let buffer = &mut cx.state.preferences.new_storage;
    if let Some(path) = widgets::path_entry(ui, buffer, s::TYPE_PATH_HINT, s::ADD) {
        buffer.clear();
        cx.push(Action::AddStorage(path));
    }
    sharing::connect_button(ui, cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_or_only_storage_cannot_be_removed() {
        let storage = |default| Storage {
            id: 1,
            path: "/a".into(),
            default,
            external: false,
        };
        assert!(!can_remove(&storage(true), 2));
        assert!(!can_remove(&storage(false), 1));
        assert!(can_remove(&storage(false), 2));
    }
}
