//! Client side of the `tome <command>` control subcommands: talks to a
//! running instance over its MPRIS interface, e.g. from Hyprland keybinds
//! (`bind = , XF86AudioPlay, exec, tome play-pause`).

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Context, bail};
use zbus::blocking::proxy::Builder as ProxyBuilder;
use zbus::blocking::{Connection, Proxy, fdo::DBusProxy};
use zbus::names::BusName;
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedValue;

use super::mpris::{PLAYER_INTERFACE, ROOT_INTERFACE};
use super::{MPRIS_BUS_NAME, MPRIS_OBJECT_PATH};
use crate::timefmt;

const MICROS_PER_SECOND: i64 = 1_000_000;

/// A command sent to the running Tome instance.
#[derive(clap::Subcommand, Debug, Clone)]
pub enum ControlCommand {
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Toggle between playing and paused.
    PlayPause,
    /// Stop playback.
    Stop,
    /// MPRIS Next: skip forward by the forward duration. Two taps within
    /// 400 ms skip to the next chapter.
    Next,
    /// MPRIS Previous: rewind by the rewind duration; two quick taps go to
    /// the previous chapter.
    Previous,
    /// Go to the next chapter at once.
    NextChapter,
    /// Go to the previous chapter at once.
    PreviousChapter,
    /// Seek relative to the current position; negative rewinds.
    Seek {
        #[arg(allow_hyphen_values = true)]
        seconds: i64,
    },
    /// Set the playback rate (0.5–3.5).
    Speed { rate: f64 },
    /// Set the volume (0.0–1.0).
    Volume { level: f64 },
    /// Bring the Tome window to the front.
    Raise,
    /// Quit Tome.
    Quit,
    /// Print `status<TAB>book<TAB>chapter<TAB>position/length`.
    Status,
}

/// Executes `cmd` against the running instance.
/// Fails with "Tome is not running" when nobody owns the MPRIS name.
pub fn run(cmd: &ControlCommand) -> anyhow::Result<()> {
    let connection = Connection::session().context("no D-Bus session bus")?;
    if !name_has_owner(&connection)? {
        bail!("Tome is not running");
    }
    let player = proxy(&connection, PLAYER_INTERFACE)?;
    match cmd {
        ControlCommand::Play => call(&player, "Play"),
        ControlCommand::Pause => call(&player, "Pause"),
        ControlCommand::PlayPause => call(&player, "PlayPause"),
        ControlCommand::Stop => call(&player, "Stop"),
        ControlCommand::Next => call(&player, "Next"),
        ControlCommand::Previous => call(&player, "Previous"),
        ControlCommand::NextChapter => double_tap(&player, "Next"),
        ControlCommand::PreviousChapter => double_tap(&player, "Previous"),
        ControlCommand::Seek { seconds } => seek(&player, *seconds),
        ControlCommand::Speed { rate } => Ok(player.set_property("Rate", *rate)?),
        ControlCommand::Volume { level } => Ok(player.set_property("Volume", *level)?),
        ControlCommand::Raise => call(&proxy(&connection, ROOT_INTERFACE)?, "Raise"),
        ControlCommand::Quit => call(&proxy(&connection, ROOT_INTERFACE)?, "Quit"),
        ControlCommand::Status => print_status(&player),
    }
}

/// Whether a Tome instance currently owns [`MPRIS_BUS_NAME`].
pub fn is_running() -> bool {
    let owned = Connection::session()
        .map_err(anyhow::Error::from)
        .and_then(|connection| name_has_owner(&connection));
    owned.unwrap_or_else(|error| {
        log::debug!("cannot query {MPRIS_BUS_NAME}: {error:#}");
        false
    })
}

fn name_has_owner(connection: &Connection) -> anyhow::Result<bool> {
    let name = BusName::try_from(MPRIS_BUS_NAME)?;
    Ok(DBusProxy::new(connection)?.name_has_owner(name)?)
}

fn proxy<'a>(connection: &Connection, interface: &'a str) -> anyhow::Result<Proxy<'a>> {
    let proxy = ProxyBuilder::new(connection)
        .destination(MPRIS_BUS_NAME)?
        .path(MPRIS_OBJECT_PATH)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()?;
    Ok(proxy)
}

fn call(proxy: &Proxy<'_>, method: &str) -> anyhow::Result<()> {
    proxy
        .call_method(method, &())
        .with_context(|| format!("{method} failed"))?;
    Ok(())
}

/// Two calls well inside the player's 400 ms double-tap window.
fn double_tap(proxy: &Proxy<'_>, method: &str) -> anyhow::Result<()> {
    call(proxy, method)?;
    call(proxy, method)
}

fn seek(player: &Proxy<'_>, seconds: i64) -> anyhow::Result<()> {
    let offset = seconds.saturating_mul(MICROS_PER_SECOND);
    player
        .call_method("Seek", &(offset,))
        .context("Seek failed")?;
    Ok(())
}

fn print_status(player: &Proxy<'_>) -> anyhow::Result<()> {
    let status: String = player.get_property("PlaybackStatus")?;
    let metadata: HashMap<String, OwnedValue> = player.get_property("Metadata")?;
    let position: i64 = player.get_property("Position")?;
    let line = StatusLine {
        status: &status,
        book: metadata_str(&metadata, "xesam:album"),
        chapter: metadata_str(&metadata, "xesam:title"),
        position_us: position,
        length_us: metadata
            .get("mpris:length")
            .and_then(|value| value.downcast_ref::<i64>().ok())
            .unwrap_or(0),
    };
    println!("{}", line.format());
    Ok(())
}

fn metadata_str<'a>(metadata: &'a HashMap<String, OwnedValue>, key: &str) -> &'a str {
    metadata
        .get(key)
        .and_then(|value| value.downcast_ref::<&str>().ok())
        .unwrap_or("")
}

/// The fields printed by `tome status`.
pub struct StatusLine<'a> {
    pub status: &'a str,
    pub book: &'a str,
    pub chapter: &'a str,
    pub position_us: i64,
    pub length_us: i64,
}

impl StatusLine<'_> {
    /// `Playing<TAB>book<TAB>chapter<TAB>m:ss/m:ss`; tabs inside titles are
    /// replaced with spaces so the line stays machine-splittable.
    pub fn format(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}/{}",
            self.status,
            self.book.replace('\t', " "),
            self.chapter.replace('\t', " "),
            clock(self.position_us, self.length_us),
            clock(self.length_us, self.length_us),
        )
    }
}

/// Shared clock format; the length sets the hour width of both values.
fn clock(micros: i64, length_us: i64) -> String {
    let as_duration = |us: i64| Duration::from_micros(u64::try_from(us).unwrap_or(0));
    timefmt::clock(as_duration(micros), Some(as_duration(length_us)), true)
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        command: ControlCommand,
    }

    #[test]
    fn status_line_is_tab_separated() {
        let line = StatusLine {
            status: "Playing",
            book: "Dune",
            chapter: "Part\tOne",
            position_us: 61 * MICROS_PER_SECOND,
            length_us: 600 * MICROS_PER_SECOND,
        };
        assert_eq!(line.format(), "Playing\tDune\tPart One\t01:01/10:00");
    }

    #[test]
    fn seek_accepts_negative_seconds() {
        let cli = Cli::try_parse_from(["tome", "seek", "-30"]).ok();
        assert!(matches!(
            cli.map(|c| c.command),
            Some(ControlCommand::Seek { seconds: -30 })
        ));
    }

    #[test]
    fn play_pause_uses_kebab_case() {
        let cli = Cli::try_parse_from(["tome", "play-pause"]).ok();
        assert!(matches!(
            cli.map(|c| c.command),
            Some(ControlCommand::PlayPause)
        ));
    }
}
