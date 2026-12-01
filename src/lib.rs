//! Tome: an audiobook player for Wayland (Hyprland included) and Android.
//!
//! On the desktop, `tome` opens the window (or raises the running one);
//! `tome <command>` controls the running instance over MPRIS, for compositor
//! keybinds such as Hyprland's `bind = , XF86AudioPlay, exec, tome play-pause`.
//! On Android, [`android::main`] is the entry point the `tome-android` crate
//! exports to `NativeActivity`.

mod artwork;
mod audio;
mod core;
mod db;
mod import;
mod model;
mod offline;
mod paths;
mod remote;
mod settings;
mod system;
mod timefmt;
mod ui;

#[cfg(target_os = "android")]
pub mod android;

use std::rc::Rc;

use anyhow::{Context, Result};

#[cfg(not(target_os = "android"))]
pub use desktop::desktop_main;

#[cfg(not(target_os = "android"))]
mod desktop {
    use std::process::ExitCode;

    use anyhow::Result;
    use clap::Parser;

    use crate::system::cli_client::{self, ControlCommand};

    #[derive(Parser, Debug)]
    #[command(
        name = "tome",
        version,
        about = "An audiobook player for Wayland and Hyprland"
    )]
    struct Cli {
        /// Control a running Tome instead of opening the window.
        #[command(subcommand)]
        command: Option<ControlCommand>,
    }

    /// The desktop entry point behind `src/main.rs`.
    pub fn desktop_main() -> ExitCode {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
        let cli = Cli::parse();
        let result = match cli.command {
            Some(command) => cli_client::run(&command),
            None => launch(),
        };
        let Err(err) = result else {
            return ExitCode::SUCCESS;
        };
        eprintln!("tome: {err:#}");
        ExitCode::FAILURE
    }

    /// Single instance: a second launch raises the first window and exits.
    fn launch() -> Result<()> {
        if cli_client::is_running() {
            return cli_client::run(&ControlCommand::Raise);
        }
        crate::ui::run(super::build_context()?)
    }
}

/// Opens the library and wires the player, artwork cache and media remote.
fn build_context() -> Result<ui::AppContext> {
    let db_path = paths::database_file()?;
    let db = Rc::new(db::Database::open(&db_path).context("cannot open the library database")?);
    if let Err(err) = db.clean_books() {
        log::warn!("library cleanup failed: {err:#}");
    }
    let offline_dir = paths::offline_dir()?;
    let settings = settings::SettingsStore::load(&paths::settings_file()?);
    let artwork = artwork::ArtworkCache::new(paths::artwork_dir()?);
    let player = core::Player::new(db.clone(), settings.values.volume, offline_dir.clone());
    let (link, remote) = ui::remote_link();
    let mpris = system::mpris::spawn(link)
        .map_err(|err| log::warn!("media remote unavailable: {err:#}"))
        .ok();
    Ok(ui::AppContext {
        db,
        db_path,
        offline_dir,
        settings,
        artwork,
        player,
        remote,
        mpris,
    })
}
