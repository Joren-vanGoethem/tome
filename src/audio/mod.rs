//! Pure-Rust audio engine: symphonia decodes, a WSOLA stretcher changes
//! speed without changing pitch, and cpal plays the result.
//!
//! The engine runs on its own threads. Callers drive it through
//! [`Engine::send`] and observe it through the [`EngineEvent`] receiver.

mod decoder;
mod engine;
mod output;
mod pipeline;
mod resample;
mod stretch;

pub use engine::Engine;

#[cfg(all(test, not(target_os = "android")))]
pub(crate) use decoder::Decoder;
#[cfg(all(test, not(target_os = "android")))]
pub(crate) use decoder::tests::sine_wav;

use std::path::PathBuf;
use std::time::Duration;

pub const MIN_SPEED: f32 = 0.5;
pub const MAX_SPEED: f32 = 3.5;
/// Every speed is a multiple of this step (5 %): slider, keys, MPRIS, CLI.
pub const SPEED_STEP: f32 = 0.05;

/// Clamps to the speed range and snaps to the nearest [`SPEED_STEP`].
pub fn snap_speed(speed: f32) -> f32 {
    let steps = (speed.clamp(MIN_SPEED, MAX_SPEED) / SPEED_STEP).round();
    // Round to two decimals so float noise never shows up in labels.
    ((steps * SPEED_STEP) * 100.0).round() / 100.0
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineCommand {
    /// Opens a file and seeks to `start`. Plays at once if `autoplay`.
    Load {
        path: PathBuf,
        start: Duration,
        autoplay: bool,
    },
    Play,
    Pause,
    /// Absolute seek inside the loaded file.
    Seek(Duration),
    /// Clamped to [`MIN_SPEED`, `MAX_SPEED`]; pitch stays the same.
    SetSpeed(f32),
    /// Linear gain in 0.0..=1.0.
    SetVolume(f32),
    /// Unloads the file and releases the output device.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Stopped,
    Paused,
    Playing,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
    /// Media position of the audio currently heard, sent about 4 times a second
    /// while playing and once after every seek or load.
    Position(Duration),
    /// Total length of the loaded file, once known.
    Duration(Duration),
    StateChanged(EngineState),
    /// The loaded file has played to its end.
    EndOfStream,
    /// The file could not be opened or decoded, or the device failed.
    Error(String),
}
