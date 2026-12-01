//! egui front-end. `main` builds an [`AppContext`] and calls [`run`].
//!
//! ```ignore
//! let (link, inbox) = ui::remote_link();
//! let mpris = system::mpris::spawn(link).ok();
//! ui::run(ui::AppContext { db, db_path, offline_dir, settings, artwork, player, remote: inbox, mpris })
//! ```

use eframe::egui;

mod actions;
mod app;
mod covers;
mod detail;
mod dialogs;
mod edit_people;
mod folder_browser;
mod handlers;
mod header;
mod icons;
mod jobs;
mod library;
mod library_data;
mod library_filter;
mod library_ops;
mod player_bar;
mod preferences;
mod search;
#[cfg(target_os = "android")]
mod shared;
mod sharing;
mod shortcuts;
mod sleep_timer;
mod state;
mod strings;
mod theme;
mod view;
mod welcome;
mod widgets;

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, RwLock};

use crossbeam_channel::Receiver;

use crate::artwork::ArtworkCache;
use crate::core::Player;
use crate::db::Database;
use crate::remote::{NowPlaying, RemoteCommand, RemoteLink, SharedNowPlaying};
use crate::settings::SettingsStore;
use crate::system::mpris::MprisHandle;
#[cfg(target_os = "android")]
pub use shared::{AppHandle, creator};
#[cfg(target_os = "android")]
pub use strings::APP_NAME;

#[cfg(not(target_os = "android"))]
const MIN_WINDOW: [f32; 2] = [420.0, 480.0];

/// Receiving side of the remote link (MPRIS / CLI commands), kept by the UI.
pub struct RemoteInbox {
    pub commands: Receiver<RemoteCommand>,
    pub now_playing: SharedNowPlaying,
    repaint: Arc<OnceLock<egui::Context>>,
}

impl RemoteInbox {
    /// Lets the remote waker repaint this context (set once at start-up).
    fn attach(&self, ctx: &egui::Context) {
        let _ = self.repaint.set(ctx.clone());
    }
}

/// Creates the command channel and snapshot shared with MPRIS. The waker
/// requests a repaint once the UI is running, so commands are handled
/// even while the app is idle.
pub fn remote_link() -> (RemoteLink, RemoteInbox) {
    let (commands_tx, commands) = crossbeam_channel::unbounded();
    let now_playing: SharedNowPlaying = Arc::new(RwLock::new(NowPlaying::default()));
    let repaint: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let slot = Arc::clone(&repaint);
    let link = RemoteLink {
        commands: commands_tx,
        now_playing: Arc::clone(&now_playing),
        waker: Arc::new(move || {
            if let Some(ctx) = slot.get() {
                ctx.request_repaint();
            }
        }),
    };
    (
        link,
        RemoteInbox {
            commands,
            now_playing,
            repaint,
        },
    )
}

/// Everything the UI needs; built by `main`.
pub struct AppContext {
    /// UI-thread connection (after `clean_books`).
    pub db: Rc<Database>,
    /// Path of the database file, for worker threads' own connections.
    pub db_path: PathBuf,
    /// `paths::offline_dir()`.
    pub offline_dir: PathBuf,
    pub settings: SettingsStore,
    /// `ArtworkCache::new(paths::artwork_dir()?)`.
    pub artwork: ArtworkCache,
    /// `Player::new(db.clone(), settings.values.volume, offline_dir.clone())`;
    /// the UI calls `restore_last_played` itself.
    pub player: Player,
    pub remote: RemoteInbox,
    pub mpris: Option<MprisHandle>,
}

#[cfg(not(target_os = "android"))]
fn native_options(settings: &SettingsStore) -> eframe::NativeOptions {
    use crate::system::{APP_ID, compositor_manages_geometry};

    let values = &settings.values;
    let viewport = egui::ViewportBuilder::default()
        .with_app_id(APP_ID)
        .with_title(strings::APP_NAME)
        .with_inner_size([values.window_width, values.window_height])
        .with_min_inner_size(MIN_WINDOW)
        .with_maximized(values.window_maximized && !compositor_manages_geometry())
        .with_drag_and_drop(true);
    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

/// Opens the main window and runs until it is closed.
#[cfg(not(target_os = "android"))]
pub fn run(context: AppContext) -> anyhow::Result<()> {
    let options = native_options(&context.settings);
    eframe::run_native(
        strings::APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::TomeApp::new(cc, context)))),
    )
    .map_err(|err| anyhow::anyhow!("cannot run the window: {err}"))
}
