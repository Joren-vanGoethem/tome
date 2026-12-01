//! Desktop integration that works on any freedesktop compositor, Hyprland
//! included: MPRIS (media keys, playerctl, waybar), logind sleep inhibition,
//! and the D-Bus client behind the `tome` control subcommands.
//!
//! Android has no D-Bus: there `mpris` is the playback notification and
//! media session (`crate::android::media`), and sleep needs no inhibitor.

#[cfg(not(target_os = "android"))]
pub mod cli_client;
#[cfg(not(target_os = "android"))]
pub mod inhibit;
#[cfg(not(target_os = "android"))]
pub mod mpris;

#[cfg(target_os = "android")]
pub use crate::android::media as mpris;

#[cfg(target_os = "android")]
pub mod inhibit {
    //! Android keeps the device awake for active audio output and for the
    //! foreground playback service, so there is no lock to hold.

    #[derive(Default)]
    pub struct SleepInhibitor;

    impl SleepInhibitor {
        pub fn new() -> Self {
            Self
        }

        pub fn set_active(&mut self, _active: bool) {}
    }
}

/// Wayland app_id and desktop-file id. Hyprland matches windowrules on it:
/// `windowrule = float, class:^(io\.github\.tome\.Tome)$`.
#[cfg(not(target_os = "android"))]
pub const APP_ID: &str = "io.github.tome.Tome";

/// Well-known MPRIS bus name; `playerctl --player=tome` targets it.
#[cfg(not(target_os = "android"))]
pub const MPRIS_BUS_NAME: &str = "org.mpris.MediaPlayer2.tome";

#[cfg(not(target_os = "android"))]
pub const MPRIS_OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";

/// Whether a tiling compositor (Hyprland) owns the window geometry.
///
/// Hyprland reports tiled windows as maximized, and it honours maximize
/// requests by maximizing the window over the layout. Restoring a saved
/// maximized flag or tile size would therefore fight the user's layout, so
/// Tome leaves geometry to windowrules there.
pub fn compositor_manages_geometry() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

/// Whether Tome may read every file in shared storage (covers, any folder).
/// Always true on the desktop; Android needs "All files access".
pub fn has_full_storage_access() -> bool {
    #[cfg(target_os = "android")]
    return crate::android::bridge::has_all_files_access();
    #[cfg(not(target_os = "android"))]
    true
}

/// Opens the system page that grants [`has_full_storage_access`].
pub fn request_full_storage_access() {
    #[cfg(target_os = "android")]
    crate::android::bridge::open_all_files_settings();
}

/// Sends Tome to the background, as Android's back gesture does on the
/// top-level page. Desktop windows stay where they are.
pub fn move_to_background() {
    #[cfg(target_os = "android")]
    crate::android::bridge::move_task_to_back();
}
