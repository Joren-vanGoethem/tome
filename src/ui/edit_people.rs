//! Correcting a book's author and reader from within Tome. Corrections live
//! in the library database (the audio files are not rewritten) and rescans
//! keep them until the user resets them to the tag values.

use eframe::egui;

use egui::{RichText, Ui};

use crate::model::{Book, BookId};

use super::actions::Action;
use super::app::TomeApp;
use super::state::Dialog;
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const FIELD_WIDTH: f32 = 380.0;

/// The dialog shows names the way the library shows them. With
/// swap-author-reader on, the shown author is the stored reader, so a save
/// swaps back before it reaches the database.
pub fn stored_order(swap: bool, shown_author: String, shown_reader: String) -> (String, String) {
    if swap {
        return (shown_reader, shown_author);
    }
    (shown_author, shown_reader)
}

pub fn show(ui: &mut Ui, cx: &mut ViewCx<'_>, book: BookId) {
    let Some(found) = cx.library.book(book) else {
        cx.push(Action::CloseDialog);
        return;
    };
    let edited = found.people_edited;
    ui.heading(s::EDIT_PEOPLE_TITLE);
    ui.label(RichText::new(&found.name).strong());
    ui.add_space(8.0);
    let Some(Dialog::EditPeople { author, reader, .. }) = &mut cx.state.dialog else {
        return;
    };
    name_field(ui, s::AUTHOR_LABEL, author);
    name_field(ui, s::READER_LABEL, reader);
    if ui.button(s::SWAP_FIELDS).clicked() {
        std::mem::swap(author, reader);
    }
    let muted = theme::palette_of(ui).muted;
    ui.label(RichText::new(s::EDIT_PEOPLE_HINT).color(muted));
    ui.add_space(8.0);
    let (author, reader) = (author.clone(), reader.clone());
    buttons(ui, cx, book, edited, (author, reader));
}

fn name_field(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(label);
    ui.add(egui::TextEdit::singleline(value).desired_width(FIELD_WIDTH.min(ui.available_width())));
    ui.add_space(4.0);
}

fn buttons(ui: &mut Ui, cx: &mut ViewCx<'_>, book: BookId, edited: bool, names: (String, String)) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(edited, egui::Button::new(s::RESET_TO_TAGS))
            .on_hover_text(s::RESET_TO_TAGS_HINT)
            .clicked()
        {
            cx.push(Action::ResetBookPeople(book));
        }
        match widgets::dialog_buttons(ui, &[s::CANCEL, s::SAVE]) {
            Some(0) => cx.push(Action::CloseDialog),
            Some(_) => cx.push(Action::SaveBookPeople {
                book,
                author: names.0,
                reader: names.1,
            }),
            None => {}
        }
    });
}

impl TomeApp {
    /// Opens the editor filled with the names as the library shows them.
    pub(super) fn open_people_editor(&mut self, book: &Book) {
        let swap = self.settings.values.swap_author_reader;
        self.state.dialog = Some(Dialog::EditPeople {
            book: book.id,
            author: book.author_for(swap).to_string(),
            reader: book.reader_for(swap).to_string(),
        });
    }

    pub(super) fn save_people(&mut self, book: BookId, author: String, reader: String) {
        self.state.dialog = None;
        let swap = self.settings.values.swap_author_reader;
        let (author, reader) = stored_order(swap, author, reader);
        let result = self.db.set_book_people(book, &author, &reader);
        self.after_change(result);
    }

    pub(super) fn reset_people(&mut self, book: BookId) {
        self.state.dialog = None;
        let result = self.db.reset_book_people(book);
        self.after_change(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_setting_is_undone_before_saving() {
        let shown = || ("Tolkien".to_string(), "Serkis".to_string());
        let (a, r) = shown();
        assert_eq!(stored_order(false, a, r), shown());
        let (a, r) = shown();
        assert_eq!(
            stored_order(true, a, r),
            ("Serkis".to_string(), "Tolkien".to_string())
        );
    }
}
