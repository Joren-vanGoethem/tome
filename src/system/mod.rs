//! Desktop integration that works on any freedesktop compositor, Hyprland
//! included: MPRIS (media keys, playerctl, waybar), logind sleep inhibition,
//! and the D-Bus client behind the `tome` control subcommands.

pub mod cli_client;
pub mod inhibit;
pub mod mpris;

/// Wayland app_id and desktop-file id. Hyprland matches windowrules on it:
/// `windowrule = float, class:^(io\.github\.tome\.Tome)$`.
pub const APP_ID: &str = "io.github.tome.Tome";

/// Well-known MPRIS bus name; `playerctl --player=tome` targets it.
pub const MPRIS_BUS_NAME: &str = "org.mpris.MediaPlayer2.tome";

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
