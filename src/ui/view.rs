//! The per-frame context every view renders from.

use crate::core::Player;
use crate::model::{Book, BookId};
use crate::settings::Settings;

use super::actions::Action;
use super::covers::Covers;
use super::jobs::Busy;
use super::library_data::Library;
use super::library_filter::{FilterOptions, live_fraction};
use super::state::UiState;

pub struct ViewCx<'a> {
    pub library: &'a Library,
    pub settings: &'a Settings,
    pub player: &'a Player,
    pub busy: Option<Busy>,
    /// Background work runs: storage settings and offline toggles locked.
    pub locked: bool,
    pub covers: &'a mut Covers,
    pub state: &'a mut UiState,
    pub actions: Vec<Action>,
}

impl ViewCx<'_> {
    pub fn push(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn swap(&self) -> bool {
        self.settings.swap_author_reader
    }

    pub fn is_loaded(&self, book: BookId) -> bool {
        self.player.book().is_some_and(|b| b.id == book)
    }

    pub fn is_playing_book(&self, book: BookId) -> bool {
        self.is_loaded(book) && self.player.is_playing()
    }

    /// Progress of a book, live while it is loaded.
    pub fn fraction(&self, book: &Book) -> f32 {
        if !self.is_loaded(book.id) {
            return book.progress_fraction();
        }
        let Some(chapter) = self.player.chapter() else {
            return book.progress_fraction();
        };
        let index = book.chapter_index(chapter.id).unwrap_or(0);
        live_fraction(book, index, self.player.position_in_chapter())
    }

    /// Filter options with `selected` supplied by the caller (it is owned
    /// by the mutable UI state and must be cloned first).
    pub fn filter<'s>(&'s self, selected: Option<&'s str>) -> FilterOptions<'s> {
        FilterOptions {
            view: self.state.view,
            selected,
            hide_offline: self.settings.hide_offline,
            swap: self.swap(),
            unavailable: &self.library.unavailable,
        }
    }
}
