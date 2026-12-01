//! Welcome page (first-launch flow) and the importing page.

use eframe::egui;

use egui::{RichText, Ui};

use crate::paths;

use super::actions::{Action, PickPurpose};
use super::sharing;
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const CONTENT_WIDTH: f32 = 460.0;

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let muted = theme::palette_of(ui).muted;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.18).max(24.0));
        ui.heading(RichText::new(s::WELCOME_TITLE).size(30.0).strong());
        ui.add_space(6.0);
        ui.label(RichText::new(s::WELCOME_TEXT).color(muted));
        ui.add_space(18.0);
        ui.set_max_width(CONTENT_WIDTH.min(ui.available_width()));
        default_dir_switch(ui, cx);
        ui.add_space(10.0);
        folder_choice(ui, cx);
        // Phones have no drag and drop.
        if cfg!(not(target_os = "android")) {
            ui.add_space(14.0);
            ui.label(RichText::new(s::DROP_HINT).color(muted));
        }
    });
}

fn default_dir_switch(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let Some(dir) = paths::default_library_dir() else {
        return;
    };
    let label = format!("{} ({})", s::CREATE_DEFAULT_DIR, dir.display());
    ui.checkbox(&mut cx.state.welcome.create_default, label);
}

fn folder_choice(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let create_default = cx.state.welcome.create_default;
    let palette = theme::palette_of(ui);
    let select = egui::Button::new(
        RichText::new(s::SELECT_FOLDER)
            .color(palette.on_accent)
            .strong(),
    )
    .fill(palette.accent)
    .min_size(egui::vec2(160.0, 36.0));
    if ui.add(select).clicked() {
        cx.push(Action::Pick(PickPurpose::WelcomeFolder { create_default }));
    }
    ui.add_space(8.0);
    let typed = &mut cx.state.welcome.typed;
    if let Some(folder) = widgets::path_entry(ui, typed, s::TYPE_PATH_HINT, s::ADD) {
        cx.push(Action::FinishWelcome {
            create_default,
            folder: Some(folder),
        });
    }
    if create_default && ui.button(s::USE_DEFAULT_DIR_ONLY).clicked() {
        cx.push(Action::FinishWelcome {
            create_default,
            folder: None,
        });
    }
    ui.add_space(8.0);
    sharing::connect_button(ui, cx);
}

pub fn importing(ui: &mut Ui, cx: &ViewCx<'_>) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).max(24.0));
        ui.add(egui::Spinner::new().size(36.0));
        ui.add_space(10.0);
        ui.heading(s::IMPORTING_TITLE);
        ui.label(s::IMPORTING_TEXT);
        if let Some(busy) = &cx.busy {
            ui.add(egui::ProgressBar::new(busy.progress).desired_width(280.0));
        }
    });
}
