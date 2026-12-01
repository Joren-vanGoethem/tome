//! Network sharing in the UI: the "Connect to a Computer" dialog, the
//! network storages it adds, and (desktop) the share server behind the
//! Network Sharing preference.

use eframe::egui;

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{RichText, Ui};

use crate::network;

use super::actions::Action;
use super::app::TomeApp;
use super::jobs::JobEvent;
use super::state::{ConnectForm, Dialog};
use super::strings as s;
use super::theme;
use super::view::ViewCx;

/// While a shared book plays, its progress goes to the server this often,
/// and once more when playback pauses or stops.
const PUSH_INTERVAL: Duration = Duration::from_secs(120);

#[derive(Debug, Default)]
pub struct ProgressPush {
    was_playing: bool,
    last: Option<Instant>,
}

impl ProgressPush {
    /// Whether to send now: playback just stopped, or the interval passed.
    fn due(&mut self, playing: bool, now: Instant) -> bool {
        let stopped = self.was_playing && !playing;
        self.was_playing = playing;
        let interval_passed = playing
            && self
                .last
                .is_none_or(|last| now.duration_since(last) >= PUSH_INTERVAL);
        if !stopped && !interval_passed {
            return false;
        }
        self.last = Some(now);
        true
    }
}

/// Returning to Tome resyncs network storages at most this often.
const RESYNC_AFTER: Duration = Duration::from_secs(5 * 60);

/// Tracks window focus to resync shares when the user comes back: a phone
/// keeps Tome running for days, and the computer may have played on.
#[derive(Debug)]
pub struct Resync {
    focused: bool,
    last: Instant,
}

impl Resync {
    /// The launch sync counts as the first one.
    pub fn new(now: Instant) -> Self {
        Self {
            focused: false,
            last: now,
        }
    }

    fn due(&mut self, focused: bool, now: Instant) -> bool {
        let regained = focused && !self.focused;
        self.focused = focused;
        if !regained || now.duration_since(self.last) < RESYNC_AFTER {
            return false;
        }
        self.last = now;
        true
    }
}

impl TomeApp {
    /// A quiet sync of network storages when Tome regains focus.
    pub(super) fn resync_on_focus(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(false));
        if !self.resync.due(focused, Instant::now()) || self.jobs.is_scanning() {
            return;
        }
        let has_share = self
            .library
            .storages
            .iter()
            .any(|s| network::is_remote(&s.path));
        if has_share {
            self.start_scan();
            self.state.quiet_scan = true;
        }
    }

    /// Keeps the server current with what this device listens to.
    pub(super) fn push_progress_if_due(&mut self) {
        let playing = self.player.is_playing();
        if !self.progress_push.due(playing, Instant::now()) {
            return;
        }
        let book = self.player.book().map(|b| b.id);
        let Some(book) = book.and_then(|id| self.db.book(id).ok().flatten()) else {
            return;
        };
        network::client::push_in_background(&book);
    }

    pub(super) fn open_connect(&mut self) {
        self.state.dialog = Some(Dialog::Connect(ConnectForm::default()));
        self.search_servers();
    }

    pub(super) fn search_servers(&mut self) {
        let Some(Dialog::Connect(form)) = &mut self.state.dialog else {
            return;
        };
        if form.searching {
            return;
        }
        form.searching = true;
        self.jobs.start_discovery();
    }

    pub(super) fn connect_share(&mut self, address: &str, key: &str) {
        let Some(Dialog::Connect(form)) = &mut self.state.dialog else {
            return;
        };
        form.connecting = true;
        form.error = None;
        self.jobs.start_connect(network::share_url(address, key));
    }

    /// Discovery results and connection outcomes.
    pub(super) fn on_network_event(&mut self, event: JobEvent) {
        let form = match &mut self.state.dialog {
            Some(Dialog::Connect(form)) => Some(form),
            _ => None,
        };
        match (event, form) {
            (JobEvent::Discovered(found), Some(form)) => {
                form.searching = false;
                form.found = found;
            }
            (JobEvent::ConnectFailed(message), Some(form)) => {
                form.connecting = false;
                form.error = Some(message);
            }
            (JobEvent::Connected { url, name }, _) => self.add_share(&url, &name),
            _ => {}
        }
    }

    /// Adds the share as a storage (offline copies allowed) and syncs it.
    fn add_share(&mut self, url: &str, name: &str) {
        self.state.dialog = None;
        let path = Path::new(url);
        let known = self.library.storages.iter().any(|s| s.path == path);
        if !known && let Err(e) = self.db.add_storage(path, true) {
            return self.report(Err(e));
        }
        self.settings.update(|s| s.first_launch = false);
        self.reload_library();
        self.toast(format!("{} {name}", s::CONNECTED_TO));
        self.start_scan();
    }
}

/// The body of [`Dialog::Connect`].
pub fn connect_dialog(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    let Some(Dialog::Connect(form)) = &mut cx.state.dialog else {
        return;
    };
    let palette = theme::palette_of(ui);
    ui.heading(s::CONNECT_TITLE);
    ui.label(RichText::new(s::CONNECT_TEXT).color(palette.muted));
    ui.add_space(6.0);
    let mut actions = Vec::new();
    found_list(ui, form, &mut actions);
    ui.add_space(6.0);
    ui.label(s::CONNECT_ADDRESS);
    let field = |text| egui::TextEdit::singleline(text).desired_width(f32::INFINITY);
    ui.add(field(&mut form.address).hint_text(s::CONNECT_ADDRESS_HINT));
    ui.label(s::CONNECT_KEY);
    ui.add(field(&mut form.key).hint_text(s::CONNECT_KEY_HINT));
    if let Some(error) = &form.error {
        ui.label(RichText::new(error).color(palette.accent));
    }
    ui.add_space(8.0);
    let ready = !form.connecting && !form.address.trim().is_empty() && !form.key.trim().is_empty();
    let label = if form.connecting {
        s::CONNECTING
    } else {
        s::CONNECT
    };
    let (address, key) = (form.address.clone(), form.key.clone());
    ui.horizontal(|ui| {
        if ui.button(s::CANCEL).clicked() {
            actions.push(Action::CloseDialog);
        }
        if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
            actions.push(Action::ConnectShare { address, key });
        }
    });
    cx.actions.extend(actions);
}

/// Servers that answered discovery; picking one fills the address.
fn found_list(ui: &mut Ui, form: &mut ConnectForm, actions: &mut Vec<Action>) {
    let muted = theme::palette_of(ui).muted;
    if form.searching {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new());
            ui.label(RichText::new(s::CONNECT_SEARCHING).color(muted));
        });
        return;
    }
    if form.found.is_empty() {
        ui.label(RichText::new(s::CONNECT_NONE_FOUND).color(muted));
    }
    for server in form.found.clone() {
        let label = format!("{}  ({})", server.name, server.address);
        let selected = form.address == server.address;
        if ui.selectable_label(selected, label).clicked() {
            form.address = server.address;
        }
    }
    if ui.small_button(s::CONNECT_SEARCH_AGAIN).clicked() {
        actions.push(Action::SearchServers);
    }
}

/// The button that opens the dialog, on the welcome page and in
/// Preferences.
pub fn connect_button(ui: &mut Ui, cx: &mut ViewCx<'_>) {
    if ui.button(s::CONNECT_COMPUTER).clicked() {
        cx.push(Action::OpenConnect);
    }
}

/// The host of a network storage, for the storage list; the access key in
/// its URL stays hidden.
pub fn storage_label(path: &Path) -> String {
    network::display_name(path)
        .map(|host| format!("{host} ({})", s::NETWORK_STORAGE))
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_goes_out_on_pause_and_every_interval() {
        let mut push = ProgressPush::default();
        let start = Instant::now();
        assert!(!push.due(false, start));
        assert!(push.due(true, start));
        assert!(!push.due(true, start + Duration::from_secs(10)));
        assert!(push.due(true, start + PUSH_INTERVAL));
        assert!(push.due(false, start + PUSH_INTERVAL + Duration::from_secs(1)));
        assert!(!push.due(false, start + PUSH_INTERVAL * 2));
    }

    #[test]
    fn coming_back_resyncs_only_after_a_while() {
        let start = Instant::now();
        let mut resync = Resync::new(start);
        assert!(!resync.due(true, start + Duration::from_secs(1)));
        assert!(!resync.due(false, start + RESYNC_AFTER));
        assert!(resync.due(true, start + RESYNC_AFTER));
        assert!(!resync.due(true, start + RESYNC_AFTER * 2));
    }
}

#[cfg(not(target_os = "android"))]
pub use desktop::preferences_section;

#[cfg(not(target_os = "android"))]
mod desktop {
    //! The share server: started at launch when enabled, restarted with a
    //! new access key, stopped when sharing is turned off.

    use super::*;
    use crate::network::server::{ShareConfig, ShareServer, local_address};
    use crate::ui::widgets;

    impl TomeApp {
        /// Starts the server if the setting is on; turns the setting off
        /// when the port cannot be opened.
        pub(in crate::ui) fn start_sharing(&mut self) {
            self.share = None;
            self.state.preferences.share_address = None;
            if !self.settings.values.share_enabled {
                return;
            }
            if self.settings.values.share_key.is_empty() {
                self.settings.update(|s| s.share_key = network::new_key());
            }
            let values = &self.settings.values;
            let config = ShareConfig::new(
                self.db_path.clone(),
                values.share_key.clone(),
                values.prefer_external_cover,
            );
            match ShareServer::start(config) {
                Ok(server) => {
                    let host = local_address().unwrap_or_else(|| "localhost".into());
                    self.state.preferences.share_address =
                        Some(format!("{host}:{}", server.port()));
                    self.share = Some(server);
                }
                Err(e) => {
                    self.settings.update(|s| s.share_enabled = false);
                    self.report(Err(e));
                }
            }
        }

        pub(in crate::ui) fn set_sharing(&mut self, on: bool) {
            self.settings.update(|s| s.share_enabled = on);
            self.start_sharing();
        }

        pub(in crate::ui) fn new_share_key(&mut self) {
            self.settings.update(|s| s.share_key = network::new_key());
            self.start_sharing();
        }
    }

    /// Preferences → Network Sharing.
    pub fn preferences_section(ui: &mut Ui, cx: &mut ViewCx<'_>) {
        widgets::section(ui, s::PREF_SHARING);
        let mut on = cx.settings.share_enabled;
        if ui.checkbox(&mut on, s::PREF_SHARE_LIBRARY).changed() {
            cx.push(Action::SetSharing(on));
        }
        let muted = theme::palette_of(ui).muted;
        ui.label(RichText::new(s::PREF_SHARE_HINT).color(muted));
        let Some(address) = cx.state.preferences.share_address.clone() else {
            return;
        };
        egui::Grid::new("tome-share").num_columns(2).show(ui, |ui| {
            ui.label(s::PREF_SHARE_ADDRESS);
            ui.label(RichText::new(address).monospace().strong());
            ui.end_row();
            ui.label(s::PREF_SHARE_KEY);
            ui.label(RichText::new(&cx.settings.share_key).monospace().strong());
            ui.end_row();
        });
        if ui
            .button(s::PREF_NEW_KEY)
            .on_hover_text(s::PREF_NEW_KEY_HINT)
            .clicked()
        {
            cx.push(Action::NewShareKey);
        }
    }
}
