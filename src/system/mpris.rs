//! MPRIS2 server: exposes `org.mpris.MediaPlayer2` and
//! `org.mpris.MediaPlayer2.Player` so media keys, `playerctl` and waybar can
//! drive Tome.
//!
//! Threading model: zbus' blocking connection runs the object server on its
//! own executor thread. Property getters read the shared [`NowPlaying`]
//! snapshot on demand, and method calls are forwarded as [`RemoteCommand`]s.
//! Change notifications are produced by a dedicated `tome-mpris` thread:
//! [`MprisHandle::refresh`] only pokes it through a bounded(1) channel with
//! `try_send`, so the UI thread never blocks on D-Bus and repeated calls
//! coalesce into a single diff.
//!
//! Units: MPRIS offsets are microseconds, and [`RemoteCommand::SeekBy`] is
//! forwarded unchanged, so the core must interpret `SeekBy(i64)` as
//! **microseconds**.

use std::collections::HashMap;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Context;
use crossbeam_channel::{Receiver, Sender, TrySendError};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::fdo;
use zbus::names::BusName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use super::{APP_ID, MPRIS_BUS_NAME, MPRIS_OBJECT_PATH};
use crate::remote::{NowPlaying, PlaybackStatus, RemoteCommand, RemoteLink};

/// Interface name of the MPRIS root object.
pub const ROOT_INTERFACE: &str = "org.mpris.MediaPlayer2";
/// Interface name of the MPRIS player object.
pub const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
/// Prefix of track ids; the chapter's database id is appended.
pub const TRACK_ID_PREFIX: &str = "/io/github/tome/Tome/chapter/";
/// Track id MPRIS reserves for "nothing loaded".
pub const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
/// Slowest playback rate advertised over MPRIS.
pub const MIN_RATE: f64 = 0.5;
/// Fastest playback rate advertised over MPRIS.
pub const MAX_RATE: f64 = 3.5;
/// Deviation from expected progress that counts as a seek.
const SEEK_TOLERANCE: Duration = Duration::from_millis(1500);
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";

/// Keeps the MPRIS server alive; dropping it releases the bus name and
/// stops the change-notification thread.
pub struct MprisHandle {
    tick: Sender<()>,
    _connection: Connection,
}

impl MprisHandle {
    /// Asks the notifier thread to diff the current snapshot against the last
    /// emitted one and emit `PropertiesChanged`/`Seeked` as needed.
    /// Non-blocking; extra calls while a diff is pending are coalesced.
    pub fn refresh(&self) {
        match self.tick.try_send(()) {
            Ok(()) | Err(TrySendError::Full(())) => {}
            Err(TrySendError::Disconnected(())) => log::debug!("MPRIS notifier has stopped"),
        }
    }
}

/// Registers the MPRIS objects under [`MPRIS_BUS_NAME`] on the session bus.
/// Fails when there is no session bus or the name is already taken.
pub fn spawn(link: RemoteLink) -> anyhow::Result<MprisHandle> {
    let connection = Builder::session()
        .context("no D-Bus session bus")?
        .name(MPRIS_BUS_NAME)?
        .serve_at(MPRIS_OBJECT_PATH, RootIface { link: link.clone() })?
        .serve_at(MPRIS_OBJECT_PATH, PlayerIface { link: link.clone() })?
        .build()
        .with_context(|| format!("cannot register {MPRIS_BUS_NAME}"))?;
    let (tick, ticks) = crossbeam_channel::bounded(1);
    let notifier = Notifier::new(connection.clone(), link);
    thread::Builder::new()
        .name("tome-mpris".into())
        .spawn(move || notifier.run(&ticks))
        .context("cannot start the MPRIS notifier thread")?;
    Ok(MprisHandle {
        tick,
        _connection: connection,
    })
}

/// Formats the MPRIS track id of a chapter.
pub fn track_id(chapter_id: Option<i64>) -> ObjectPath<'static> {
    let no_track = ObjectPath::from_static_str_unchecked(NO_TRACK);
    let Some(id) = chapter_id else {
        return no_track;
    };
    ObjectPath::try_from(format!("{TRACK_ID_PREFIX}{id}")).unwrap_or(no_track)
}

/// Extracts the chapter id from a track id produced by [`track_id`].
pub fn parse_track_id(path: &str) -> Option<i64> {
    path.strip_prefix(TRACK_ID_PREFIX)?.parse().ok()
}

/// Converts a duration to MPRIS microseconds, saturating at `i64::MAX`.
pub fn micros(duration: Duration) -> i64 {
    i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
}

fn owned<'a>(value: impl Into<Value<'a>>) -> Option<OwnedValue> {
    value.into().try_to_owned().ok()
}

/// Builds the `Metadata` property of the player interface.
pub fn metadata(now: &NowPlaying) -> HashMap<String, OwnedValue> {
    let mut entries: Vec<(&str, Option<OwnedValue>)> =
        vec![("mpris:trackid", owned(track_id(now.chapter_id)))];
    if now.chapter_id.is_some() {
        entries.extend([
            ("mpris:length", owned(micros(now.length))),
            ("xesam:title", owned(now.chapter_title.as_str())),
            ("xesam:album", owned(now.book_title.as_str())),
            ("xesam:artist", owned(vec![now.author.as_str()])),
            ("xesam:composer", owned(vec![now.reader.as_str()])),
            (
                "xesam:trackNumber",
                owned(i32::try_from(now.chapter_number).unwrap_or(i32::MAX)),
            ),
        ]);
    }
    if let Some(cover) = now.cover_path.as_ref().filter(|_| now.chapter_id.is_some()) {
        entries.push(("mpris:artUrl", owned(format!("file://{}", cover.display()))));
    }
    entries
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value?)))
        .collect()
}

/// `org.mpris.MediaPlayer2`.
struct RootIface {
    link: RemoteLink,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl RootIface {
    fn raise(&self) {
        self.link.send(RemoteCommand::Raise);
    }

    fn quit(&self) {
        self.link.send(RemoteCommand::Quit);
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn identity(&self) -> &str {
        "Tome"
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn desktop_entry(&self) -> &str {
        APP_ID
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_quit(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_set_fullscreen(&self) -> bool {
        false
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

/// `org.mpris.MediaPlayer2.Player`.
struct PlayerIface {
    link: RemoteLink,
}

impl PlayerIface {
    /// Validates a `SetPosition` request; `None` means "ignore" per spec.
    fn position_command(&self, track: &str, position: i64) -> Option<RemoteCommand> {
        let now = self.link.snapshot();
        let chapter_id = parse_track_id(track).filter(|id| Some(*id) == now.chapter_id)?;
        let position = Duration::from_micros(u64::try_from(position).ok()?);
        if position > now.length {
            return None;
        }
        Some(RemoteCommand::SetPosition {
            chapter_id,
            position,
        })
    }
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl PlayerIface {
    fn next(&self) {
        self.link.send(RemoteCommand::Next);
    }

    fn previous(&self) {
        self.link.send(RemoteCommand::Previous);
    }

    fn pause(&self) {
        self.link.send(RemoteCommand::Pause);
    }

    fn play_pause(&self) {
        self.link.send(RemoteCommand::PlayPause);
    }

    fn stop(&self) {
        self.link.send(RemoteCommand::Stop);
    }

    fn play(&self) {
        self.link.send(RemoteCommand::Play);
    }

    /// Relative seek in microseconds, forwarded as `SeekBy(µs)`.
    fn seek(&self, offset: i64) {
        self.link.send(RemoteCommand::SeekBy(offset));
    }

    fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
        if let Some(command) = self.position_command(track_id.as_str(), position) {
            self.link.send(command);
        }
    }

    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("Tome cannot open URIs".into()))
    }

    /// Declared for introspection; emitted by the notifier thread.
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        self.link.snapshot().status.as_mpris()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        metadata(&self.link.snapshot())
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        micros(self.link.snapshot().position)
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.link.snapshot().volume
    }

    #[zbus(property)]
    fn set_volume(&self, volume: f64) {
        self.link.send(RemoteCommand::SetVolume(volume.max(0.0)));
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.link.snapshot().rate
    }

    /// Per spec a rate of 0 means pause; other values are clamped.
    #[zbus(property)]
    fn set_rate(&self, rate: f64) {
        if rate <= 0.0 {
            self.link.send(RemoteCommand::Pause);
            return;
        }
        self.link
            .send(RemoteCommand::SetRate(rate.clamp(MIN_RATE, MAX_RATE)));
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn minimum_rate(&self) -> f64 {
        MIN_RATE
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn maximum_rate(&self) -> f64 {
        MAX_RATE
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.link.snapshot().can_go_next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.link.snapshot().can_go_previous
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

/// Player properties whose changes differ between two snapshots.
pub fn changed_properties(
    previous: &NowPlaying,
    now: &NowPlaying,
) -> HashMap<&'static str, Value<'static>> {
    let mut changed = HashMap::new();
    if previous.status != now.status {
        changed.insert("PlaybackStatus", Value::from(now.status.as_mpris()));
    }
    let new_metadata = metadata(now);
    if metadata(previous) != new_metadata {
        changed.insert("Metadata", Value::from(new_metadata));
    }
    if previous.volume != now.volume {
        changed.insert("Volume", Value::from(now.volume));
    }
    if previous.rate != now.rate {
        changed.insert("Rate", Value::from(now.rate));
    }
    if previous.can_go_next != now.can_go_next {
        changed.insert("CanGoNext", Value::from(now.can_go_next));
    }
    if previous.can_go_previous != now.can_go_previous {
        changed.insert("CanGoPrevious", Value::from(now.can_go_previous));
    }
    changed
}

/// Whether the position moved in a way normal playback cannot explain.
/// A chapter change is announced through `Metadata`, not `Seeked`.
pub fn is_seek_jump(previous: &NowPlaying, now: &NowPlaying, elapsed: Duration) -> bool {
    if previous.chapter_id != now.chapter_id {
        return false;
    }
    if now.position < previous.position {
        return true;
    }
    let progress = match previous.status {
        PlaybackStatus::Playing => elapsed.mul_f64(previous.rate.max(0.0)),
        PlaybackStatus::Paused | PlaybackStatus::Stopped => Duration::ZERO,
    };
    let expected = previous.position + progress;
    now.position.abs_diff(expected) > SEEK_TOLERANCE
}

/// Diffs snapshots on request and emits the resulting signals.
struct Notifier {
    connection: Connection,
    link: RemoteLink,
    last: NowPlaying,
    last_at: Instant,
}

impl Notifier {
    fn new(connection: Connection, link: RemoteLink) -> Self {
        let last = link.snapshot();
        Self {
            connection,
            link,
            last,
            last_at: Instant::now(),
        }
    }

    fn run(mut self, ticks: &Receiver<()>) {
        while ticks.recv().is_ok() {
            self.notify();
        }
    }

    fn notify(&mut self) {
        let now = self.link.snapshot();
        let at = Instant::now();
        let changed = changed_properties(&self.last, &now);
        if !changed.is_empty() {
            self.emit(
                PROPERTIES_INTERFACE,
                "PropertiesChanged",
                &(PLAYER_INTERFACE, changed, Vec::<&str>::new()),
            );
        }
        if is_seek_jump(&self.last, &now, at.duration_since(self.last_at)) {
            self.emit(PLAYER_INTERFACE, "Seeked", &(micros(now.position),));
        }
        self.last = now;
        self.last_at = at;
    }

    fn emit<B>(&self, interface: &str, signal: &str, body: &B)
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        let result = self.connection.emit_signal(
            None::<BusName<'_>>,
            MPRIS_OBJECT_PATH,
            interface,
            signal,
            body,
        );
        if let Err(error) = result {
            log::warn!("cannot emit MPRIS {signal}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn playing(position_secs: u64) -> NowPlaying {
        NowPlaying {
            status: PlaybackStatus::Playing,
            chapter_id: Some(7),
            book_title: "Dune".into(),
            chapter_title: "Chapter 1".into(),
            author: "Frank Herbert".into(),
            reader: "Scott Brick".into(),
            chapter_number: 1,
            position: Duration::from_secs(position_secs),
            length: Duration::from_secs(600),
            volume: 1.0,
            rate: 1.0,
            ..NowPlaying::default()
        }
    }

    #[test]
    fn track_id_round_trips() {
        let id = track_id(Some(42));
        assert_eq!(id.as_str(), "/io/github/tome/Tome/chapter/42");
        assert_eq!(parse_track_id(id.as_str()), Some(42));
    }

    #[test]
    fn missing_or_invalid_chapter_is_no_track() {
        assert_eq!(track_id(None).as_str(), NO_TRACK);
        assert_eq!(track_id(Some(-1)).as_str(), NO_TRACK);
        assert_eq!(parse_track_id(NO_TRACK), None);
        assert_eq!(parse_track_id("/io/github/tome/Tome/chapter/x"), None);
    }

    #[test]
    fn metadata_contains_book_fields() {
        let mut now = playing(0);
        now.cover_path = Some(PathBuf::from("/tmp/cover.jpg"));
        let map = metadata(&now);
        assert_eq!(
            map["mpris:length"].downcast_ref::<i64>().ok(),
            Some(600_000_000)
        );
        assert_eq!(
            map["xesam:title"].downcast_ref::<&str>().ok(),
            Some("Chapter 1")
        );
        assert_eq!(map["xesam:album"].downcast_ref::<&str>().ok(), Some("Dune"));
        assert_eq!(map["xesam:trackNumber"].downcast_ref::<i32>().ok(), Some(1));
        assert_eq!(
            map["mpris:artUrl"].downcast_ref::<&str>().ok(),
            Some("file:///tmp/cover.jpg")
        );
        let artists: Vec<String> = map["xesam:artist"]
            .try_clone()
            .ok()
            .and_then(|v| v.try_into().ok())
            .unwrap_or_default();
        assert_eq!(artists, vec!["Frank Herbert".to_owned()]);
    }

    #[test]
    fn empty_metadata_has_only_no_track() {
        let map = metadata(&NowPlaying::default());
        assert_eq!(map.len(), 1);
        let id = map["mpris:trackid"].downcast_ref::<ObjectPath<'_>>().ok();
        assert_eq!(id.map(|p| p.to_string()), Some(NO_TRACK.to_owned()));
    }

    #[test]
    fn position_change_alone_changes_no_properties() {
        assert!(changed_properties(&playing(0), &playing(5)).is_empty());
    }

    #[test]
    fn changed_properties_lists_only_changes() {
        let mut now = playing(0);
        now.status = PlaybackStatus::Paused;
        now.rate = 1.5;
        let changed = changed_properties(&playing(0), &now);
        let mut keys: Vec<_> = changed.keys().copied().collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["PlaybackStatus", "Rate"]);
    }

    #[test]
    fn normal_progress_is_not_a_seek() {
        assert!(!is_seek_jump(
            &playing(10),
            &playing(11),
            Duration::from_secs(1)
        ));
    }

    #[test]
    fn progress_scales_with_rate() {
        let mut previous = playing(10);
        previous.rate = 2.0;
        assert!(!is_seek_jump(
            &previous,
            &playing(14),
            Duration::from_secs(2)
        ));
        assert!(is_seek_jump(
            &playing(10),
            &playing(14),
            Duration::from_secs(2)
        ));
    }

    #[test]
    fn jump_forward_while_paused_is_a_seek() {
        let mut previous = playing(10);
        previous.status = PlaybackStatus::Paused;
        assert!(is_seek_jump(
            &previous,
            &playing(12),
            Duration::from_secs(5)
        ));
    }

    #[test]
    fn going_backwards_is_a_seek() {
        assert!(is_seek_jump(&playing(10), &playing(9), Duration::ZERO));
    }

    /// End-to-end over the real session bus: the CLI client drives the
    /// server and the commands arrive on the core's channel.
    #[test]
    #[ignore = "needs a D-Bus session bus and a free org.mpris.MediaPlayer2.tome"]
    fn cli_client_drives_server_over_session_bus() -> anyhow::Result<()> {
        use crate::system::cli_client::{self, ControlCommand};
        use std::sync::{Arc, RwLock};

        let (commands, received) = crossbeam_channel::unbounded();
        let now_playing = Arc::new(RwLock::new(playing(42)));
        let link = RemoteLink {
            commands,
            now_playing: now_playing.clone(),
            waker: Arc::new(|| {}),
        };
        let handle = spawn(link)?;
        assert!(cli_client::is_running());

        cli_client::run(&ControlCommand::PlayPause)?;
        cli_client::run(&ControlCommand::Seek { seconds: -30 })?;
        cli_client::run(&ControlCommand::Speed { rate: 9.0 })?;
        cli_client::run(&ControlCommand::Status)?;
        let got: Vec<_> = received.try_iter().collect();
        assert_eq!(
            got,
            vec![
                RemoteCommand::PlayPause,
                RemoteCommand::SeekBy(-30_000_000),
                RemoteCommand::SetRate(MAX_RATE)
            ]
        );

        if let Ok(mut snapshot) = now_playing.write() {
            snapshot.position = Duration::from_secs(5);
        }
        handle.refresh();
        thread::sleep(Duration::from_millis(200));
        drop(handle);
        thread::sleep(Duration::from_millis(200));
        assert!(!cli_client::is_running());
        Ok(())
    }

    #[test]
    fn chapter_change_is_not_a_seek() {
        let mut now = playing(0);
        now.chapter_id = Some(8);
        assert!(!is_seek_jump(
            &playing(300),
            &now,
            Duration::from_millis(200)
        ));
    }
}
