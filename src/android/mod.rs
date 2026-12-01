//! Android entry point. `NativeActivity` (subclassed by `TomeActivity` in
//! `android/java`) loads `libtome_android.so`, whose `android_main` calls
//! [`main`]. The app is the desktop UI on an eframe instance driven by our
//! own winit loop, so playback keeps ticking while the window is gone.

pub mod bridge;
mod event_loop;
pub mod media;

use std::path::PathBuf;

use anyhow::{Context, Result};
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;

pub use winit::platform::android::activity::AndroidApp;

use crate::ui;

/// Where Android mounts the user's shared storage when `EXTERNAL_STORAGE`
/// is unset.
const SHARED_STORAGE: &str = "/storage/emulated/0";

/// Runs Tome until the activity is destroyed, then ends the process: winit
/// allows one event loop per process, and a later launch needs a new one.
pub fn main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("tome"),
    );
    if let Err(err) = run(app) {
        log::error!("tome: {err:#}");
    }
    bridge::stop_session();
    std::process::exit(0);
}

fn run(app: AndroidApp) -> Result<()> {
    set_dirs(&app)?;
    bridge::init(&app)?;
    bridge::request_storage_permission();
    let context = crate::build_context()?;
    let event_loop = EventLoop::<eframe::UserEvent>::with_user_event()
        .with_android_app(app)
        .build()
        .context("cannot create the event loop")?;
    let (creator, handle) = ui::creator(context);
    let options = eframe::NativeOptions::default();
    let eframe = eframe::create_native(ui::APP_NAME, options, creator, &event_loop);
    let mut shell = event_loop::Shell::new(eframe, handle);
    event_loop
        .run_app(&mut shell)
        .context("the event loop failed")
}

/// Points the XDG variables at app-private storage and `HOME` at shared
/// storage, so `paths` and `~/Audiobooks` resolve as on the desktop.
fn set_dirs(app: &AndroidApp) -> Result<()> {
    let private = app
        .internal_data_path()
        .context("Android gave no app data directory")?;
    let shared = std::env::var_os("EXTERNAL_STORAGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SHARED_STORAGE));
    // SAFETY: this runs before Tome starts any thread, and no other thread
    // reads the environment concurrently.
    unsafe {
        std::env::set_var("HOME", shared);
        std::env::set_var("XDG_DATA_HOME", private.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", private.join("config"));
        std::env::set_var("XDG_CACHE_HOME", private.join("cache"));
    }
    Ok(())
}
