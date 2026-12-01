//! Applies view actions to the player, database and settings.

use eframe::egui;

use crate::core::SleepTimer;
use crate::model::BookPosition;

use super::actions::Action;
use super::app::TomeApp;
use super::sleep_timer;
use super::state::{Dialog, Page};
use super::theme;

impl TomeApp {
    /// Dispatch table for every action; each arm delegates to one call.
    /// Longer than the 50-line target on purpose: a flat match with one call
    /// per arm reads better than splitting the table.
    pub(super) fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let skip = self.skip();
        match action {
            Action::OpenDetail(id) => self.open_page(Page::Detail(id)),
            Action::Back => self.open_page(Page::Library),
            Action::SystemBack => self.system_back(),
            Action::SelectView(view) => {
                self.state.view = view;
                self.state.selected_name = None;
            }
            Action::SelectName(name) => self.state.selected_name = name,
            Action::ShowName(view, name) => {
                self.state.view = view;
                self.state.selected_name = Some(name);
                self.open_page(Page::Library);
            }
            Action::OpenSearch => self.open_search(),
            Action::CloseSearch => self.close_search(),
            Action::OpenPreferences => self.state.preferences.open = true,
            Action::OpenAbout => self.state.dialog = Some(Dialog::About),
            Action::CloseDialog => self.state.dialog = None,
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::PlayPauseBook(id) => self.player.play_pause_book(id),
            Action::PlayChapter(book, chapter) => self.player.play_chapter(book, chapter),
            Action::SetRead(id, read) => self.set_read(id, read),
            Action::RemoveFromRecents(id) => {
                let result = self.db.set_last_played(id, 0);
                self.after_change(result);
            }
            Action::OpenInFiles(id) => self.open_in_files(id),
            Action::AskRemoveBook(id) => self.state.dialog = Some(Dialog::ConfirmRemove(id)),
            Action::RemoveBook(id) => self.remove_book(id),
            Action::EditPeople(id) => self.edit_people(id),
            Action::SaveBookPeople {
                book,
                author,
                reader,
            } => self.save_people(book, author, reader),
            Action::ResetBookPeople(id) => self.reset_people(id),
            Action::SetOffline(id, on) => self.set_offline(id, on),
            Action::Scan => self.start_scan(),
            Action::SetHideOffline(hide) => self.settings.update(|s| s.hide_offline = hide),
            Action::DropFiles(paths) => self.drop_files(paths),
            Action::FinishWelcome {
                create_default,
                folder,
            } => self.finish_welcome(create_default, folder),
            Action::TogglePlayback => self.player.toggle(),
            Action::Rewind => self.player.rewind(skip),
            Action::Forward => self.player.forward(skip),
            Action::NextChapter => self.player.next_chapter(),
            Action::PreviousChapter => self.player.previous_chapter(),
            Action::Seek(position) => self.player.seek_in_chapter(position),
            Action::SetSpeed(speed) => self.player.set_speed(speed),
            Action::ChangeSpeed(delta) => self.player.set_speed(self.player.speed() + delta),
            Action::SetVolume(volume) => self.set_volume(volume),
            Action::ChangeVolume(delta) => self.set_volume(self.player.volume() + delta),
            Action::SetSleepTimer(timer) => self.set_sleep_timer(timer),
            Action::ExtendSleepTimer => self.player.extend_sleep_timer(sleep_timer::extend_by()),
            Action::SetPower(power) => self.player.set_power_action(power),
            Action::SetSwap(swap) => self.settings.update(|s| s.swap_author_reader = swap),
            Action::SetReplay(replay) => self.settings.update(|s| s.replay = replay),
            Action::SetRewindSecs(secs) => self.settings.update(|s| s.rewind_secs = secs),
            Action::SetForwardSecs(secs) => self.settings.update(|s| s.forward_secs = secs),
            Action::SetPreferExternal(prefer) => {
                self.settings.update(|s| s.prefer_external_cover = prefer);
                self.covers.set_prefer_external(prefer);
            }
            Action::SetTheme(choice) => {
                self.settings.update(|s| s.theme = choice);
                theme::apply(ctx, choice);
            }
            Action::AddStorage(path) => self.add_storage_folder(&path),
            Action::SetDefaultStorage(id) => {
                let result = self.db.set_default_storage(id);
                self.after_change(result);
            }
            Action::SetStorageExternal(id, external) => {
                let result = self.db.set_storage_external(id, external);
                self.after_change(result);
            }
            Action::RebaseStorage(id, path) => self.rebase_storage(id, &path),
            Action::RemoveStorage(id) => self.remove_storage(id),
            Action::Pick(purpose) => self.jobs.start_picker(purpose),
            Action::Relocate(chapter, path) => self.relocate(chapter, &path),
        }
    }

    fn open_page(&mut self, page: Page) {
        self.state.page = page;
        self.close_search();
    }

    /// Closes the browser, a dialog, preferences, search or the detail
    /// page, in that order; on the library page Tome goes to the background.
    fn system_back(&mut self) {
        if self.jobs.close_browser() {
            return;
        }
        if self.state.dialog.take().is_some() {
            return;
        }
        if self.state.preferences.open {
            self.state.preferences.open = false;
            return;
        }
        if self.state.search.open {
            self.close_search();
            return;
        }
        if let Page::Detail(_) = self.state.page {
            self.open_page(Page::Library);
            return;
        }
        crate::system::move_to_background();
    }

    fn open_search(&mut self) {
        self.state.search.open = true;
        self.state.search.focus_pending = true;
    }

    fn close_search(&mut self) {
        self.state.search.open = false;
        self.state.search.query.clear();
    }

    /// Reports a failed library change, then refreshes everything that
    /// shows library data.
    pub(super) fn after_change(&mut self, result: anyhow::Result<()>) {
        self.report(result);
        self.player.reload_book();
        self.reload_library();
    }

    fn set_read(&mut self, id: i64, read: bool) {
        let position = if read {
            BookPosition::Finished
        } else {
            BookPosition::NotStarted
        };
        let result = self.db.set_book_position(id, position);
        self.after_change(result);
    }

    fn remove_book(&mut self, id: i64) {
        self.state.dialog = None;
        self.player.unload_book(id);
        let result = self.db.remove_book(id);
        if self.state.page == Page::Detail(id) {
            self.state.page = Page::Library;
        }
        self.after_change(result);
    }

    fn edit_people(&mut self, id: i64) {
        let Some(book) = self.library.book(id).cloned() else {
            return;
        };
        self.open_people_editor(&book);
    }

    fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(volume.clamp(0.0, 1.0));
        self.persist_volume();
    }

    fn set_sleep_timer(&mut self, timer: SleepTimer) {
        self.player.set_sleep_timer(timer);
        self.state.sleep.choice = None;
    }
}
