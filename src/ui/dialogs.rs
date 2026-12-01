//! Modal dialogs (remove confirmation, File not Found with Locate, About,
//! the author/reader editor)
//! and toasts.

use eframe::egui;

use egui::{Align2, Id, RichText, Ui};

use super::actions::{Action, PickPurpose};
use super::edit_people;
use super::sharing;
use super::state::Dialog;
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const DIALOG_WIDTH: f32 = 420.0;
/// Room left around a dialog on a phone screen.
const SCREEN_MARGIN: f32 = 48.0;

pub fn show(ctx: &egui::Context, cx: &mut ViewCx<'_>) {
    let Some(dialog) = cx.state.dialog.clone() else {
        return;
    };
    let modal = egui::Modal::new(Id::unique("tome-dialog")).show(ctx, |ui| {
        ui.set_width(DIALOG_WIDTH.min(ctx.content_rect().width() - SCREEN_MARGIN));
        match dialog {
            Dialog::ConfirmRemove(book) => confirm_remove(ui, cx, book),
            Dialog::FileNotFound { chapter, path, .. } => file_not_found(ui, cx, chapter, &path),
            Dialog::About => about(ui, cx),
            Dialog::EditPeople { book, .. } => edit_people::show(ui, cx, book),
            Dialog::Connect(_) => sharing::connect_dialog(ui, cx),
        }
    });
    if modal.should_close() {
        cx.push(Action::CloseDialog);
    }
}

fn confirm_remove(ui: &mut Ui, cx: &mut ViewCx<'_>, book: i64) {
    ui.heading(s::REMOVE_BOOK_TITLE);
    if let Some(found) = cx.library.book(book) {
        ui.label(RichText::new(&found.name).strong());
    }
    ui.label(s::REMOVE_BOOK_TEXT);
    ui.add_space(8.0);
    match widgets::dialog_buttons(ui, &[s::CANCEL, s::REMOVE]) {
        Some(0) => cx.push(Action::CloseDialog),
        Some(_) => cx.push(Action::RemoveBook(book)),
        None => {}
    }
}

fn extension_of(path: &std::path::Path) -> Option<String> {
    path.extension().map(|e| e.to_string_lossy().to_lowercase())
}

fn file_not_found(ui: &mut Ui, cx: &mut ViewCx<'_>, chapter: i64, path: &std::path::Path) {
    ui.heading(s::FILE_NOT_FOUND_TITLE);
    ui.label(s::FILE_NOT_FOUND_TEXT);
    ui.label(RichText::new(path.display().to_string()).monospace());
    ui.add_space(6.0);
    if let Some(Dialog::FileNotFound { typed, .. }) = &mut cx.state.dialog
        && let Some(new_path) = widgets::path_entry(ui, typed, s::LOCATE_HINT, s::LOCATE)
    {
        cx.push(Action::Relocate(chapter, new_path));
    }
    ui.add_space(6.0);
    match widgets::dialog_buttons(ui, &[s::CANCEL, s::BROWSE]) {
        Some(0) => cx.push(Action::CloseDialog),
        Some(_) => cx.push(Action::Pick(PickPurpose::Locate {
            chapter,
            extension: extension_of(path),
        })),
        None => {}
    }
}

fn about(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    ui.vertical_centered(|ui| {
        ui.heading(RichText::new(s::APP_NAME).size(28.0).strong());
        ui.label(env!("CARGO_PKG_VERSION"));
        ui.add_space(6.0);
        ui.label(s::ABOUT_TEXT);
        ui.label(RichText::new(s::ABOUT_PRIVACY).color(theme::palette_of(ui).muted));
    });
    ui.add_space(8.0);
    if widgets::dialog_buttons(ui, &[s::CLOSE]).is_some() {
        cx.push(Action::CloseDialog);
    }
}

/// Stacked toasts at the bottom centre of the window.
pub fn toasts(ctx: &egui::Context, messages: &[String]) {
    if messages.is_empty() {
        return;
    }
    egui::Area::new(Id::unique("tome-toasts"))
        .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -96.0))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .show(ctx, |ui| {
            for message in messages {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(message);
                });
            }
        });
}
