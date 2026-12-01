//! Header bar: back / view switcher, search toggle, background
//! work indicator and the main menu.

use eframe::egui;

use egui::{Align, Layout, PopupCloseBehavior, RichText, Ui};

use super::actions::Action;
use super::icons::{self, Icon};
use super::library_filter::LibraryView;
use super::state::Page;
use super::strings as s;
use super::view::ViewCx;

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>, has_library: bool) {
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        if cx.state.page != Page::Library {
            if icons::button(ui, Icon::Back, 18.0, s::BACK).clicked() {
                cx.push(Action::Back);
            }
        } else if has_library && !cx.state.search.open {
            view_switcher(ui, cx);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            main_menu(ui, cx);
            busy_indicator(ui, cx);
            if has_library && icons::button(ui, Icon::Search, 18.0, s::SEARCH).clicked() {
                cx.push(toggle_search(cx.state.search.open));
            }
            if !has_library {
                ui.label(RichText::new(s::APP_NAME).strong().size(16.0));
            }
        });
    });
}

fn toggle_search(open: bool) -> Action {
    if open {
        return Action::CloseSearch;
    }
    Action::OpenSearch
}

fn view_switcher(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let current = cx.state.view;
    for (view, label) in [
        (LibraryView::Recent, s::VIEW_RECENT),
        (LibraryView::Author, s::VIEW_AUTHOR),
        (LibraryView::Reader, s::VIEW_READER),
    ] {
        if ui.selectable_label(current == view, label).clicked() && current != view {
            cx.push(Action::SelectView(view));
        }
    }
}

fn busy_indicator(ui: &mut Ui, cx: &ViewCx<'_>) {
    let Some(busy) = &cx.busy else {
        return;
    };
    let spinner = ui
        .add(egui::Spinner::new().size(18.0))
        .interact(egui::Sense::click());
    egui::Popup::from_toggle_button_response(&spinner)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.label(&busy.message);
            ui.add(
                egui::ProgressBar::new(busy.progress)
                    .desired_width(220.0)
                    .show_percentage(),
            );
        });
}

fn main_menu(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let button = icons::button(ui, Icon::Menu, 18.0, s::MAIN_MENU);
    egui::Popup::menu(&button).show(|ui| {
        let can_scan = !cx.locked && !cx.library.storages.is_empty();
        if ui
            .add_enabled(can_scan, egui::Button::new(s::SCAN_LIBRARY))
            .clicked()
        {
            cx.push(Action::Scan);
        }
        let mut hide = cx.settings.hide_offline;
        if ui.checkbox(&mut hide, s::HIDE_UNAVAILABLE).changed() {
            cx.push(Action::SetHideOffline(hide));
        }
        ui.separator();
        if ui.button(s::PREFERENCES).clicked() {
            cx.push(Action::OpenPreferences);
        }
        if ui.button(s::ABOUT).clicked() {
            cx.push(Action::OpenAbout);
        }
        if ui.button(s::QUIT).clicked() {
            cx.push(Action::Quit);
        }
    });
}
