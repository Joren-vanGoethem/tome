//! Search: a query field and grouped results.

use eframe::egui;

use egui::{Label, RichText, Sense, Ui};

use super::actions::Action;
use super::library_filter::{LibraryView, search};
use super::strings as s;
use super::theme;
use super::view::ViewCx;
use super::widgets;

const RESULT_COVER: u32 = 52;

/// The query field shown under the header while search is open.
pub fn bar(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let state = &mut cx.state.search;
    let edit = egui::TextEdit::singleline(&mut state.query)
        .hint_text(s::SEARCH_HINT)
        .desired_width(f32::INFINITY);
    let response = ui.add(edit);
    if state.focus_pending {
        response.request_focus();
        state.focus_pending = false;
    }
    if response.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        cx.push(Action::CloseSearch);
    }
}

/// Grouped results replacing the library page while a query is entered.
pub fn results(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let library = cx.library;
    let query = cx.state.search.query.clone();
    if query.trim().is_empty() {
        widgets::empty_state(ui, s::SEARCH_HINT, "");
        return;
    }
    let found = search(&library.books, &query, &cx.filter(None));
    if found.is_empty() {
        widgets::empty_state(ui, s::NO_RESULTS, "");
        return;
    }
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            if !found.books.is_empty() {
                widgets::section(ui, s::GROUP_BOOK);
                for id in &found.books {
                    book_row(ui, cx, *id);
                }
            }
            name_group(ui, cx, s::GROUP_AUTHOR, LibraryView::Author, &found.authors);
            name_group(ui, cx, s::GROUP_READER, LibraryView::Reader, &found.readers);
        });
}

fn book_row(ui: &mut Ui, cx: &mut ViewCx<'_>, id: i64) {
    let library = cx.library;
    let Some(book) = library.book(id) else {
        return;
    };
    let muted = theme::palette_of(ui).muted;
    let row = ui.horizontal(|ui| {
        widgets::cover(ui, cx.covers, book, RESULT_COVER, Sense::hover());
        ui.vertical(|ui| {
            ui.add(
                Label::new(RichText::new(&book.name).strong())
                    .truncate()
                    .selectable(false),
            );
            let author = RichText::new(book.author_for(cx.swap())).color(muted);
            ui.add(Label::new(author).truncate().selectable(false));
        });
    });
    let response = ui.interact(
        row.response.rect,
        ui.scope_id().with(("search-book", id)),
        Sense::click(),
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        cx.push(Action::OpenDetail(id));
    }
}

fn name_group(ui: &mut Ui, cx: &mut ViewCx<'_>, title: &str, view: LibraryView, names: &[String]) {
    if names.is_empty() {
        return;
    }
    widgets::section(ui, title);
    for name in names {
        if ui.selectable_label(false, name.as_str()).clicked() {
            cx.push(Action::ShowName(view, name.clone()));
        }
    }
}
