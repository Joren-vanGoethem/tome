//! The engine thread: owns the decoder, the processing chain and the output
//! stream, executes commands and reports events.

use std::path::Path;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError, unbounded};

use super::decoder::{Chunk, Decoder};
use super::output::Output;
use super::pipeline::{Pipeline, Timeline};
use super::{EngineCommand, EngineEvent, EngineState, MAX_SPEED, MIN_SPEED};

/// How often a position is reported while playing.
const POSITION_INTERVAL: Duration = Duration::from_millis(250);
/// How long the thread sleeps between buffer checks once the buffer is full.
const IDLE_POLL: Duration = Duration::from_millis(20);
/// Seconds of device audio kept queued ahead of the callback.
const BUFFER_SECS: f64 = 0.3;

enum Message {
    Command(EngineCommand),
    Shutdown,
}

enum Wake {
    Command(EngineCommand),
    Tick,
    Quit,
}

/// Handle to the audio engine thread. Dropping it stops the thread.
pub struct Engine {
    commands: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the engine thread and returns its handle plus the event stream.
    pub fn spawn() -> (Engine, Receiver<EngineEvent>) {
        let (commands, inbox) = unbounded();
        let (events, event_rx) = unbounded();
        let worker_events = events.clone();
        let thread = thread::Builder::new()
            .name("tome-audio".into())
            .spawn(move || Worker::new(inbox, worker_events).run())
            .inspect_err(|e| {
                // The receiver is still held by this function, so this cannot fail.
                let _ = events.send(EngineEvent::Error(format!(
                    "cannot start the audio thread: {e}"
                )));
            })
            .ok();
        (Engine { commands, thread }, event_rx)
    }

    /// Queues a command; returns immediately, all I/O runs on the engine thread.
    pub fn send(&self, cmd: EngineCommand) {
        if self.commands.send(Message::Command(cmd)).is_err() {
            log::warn!("audio engine thread is gone; command dropped");
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Fails only when the thread already exited, which is the goal anyway.
        let _ = self.commands.send(Message::Shutdown);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if thread.join().is_err() {
            log::error!("audio engine thread panicked");
        }
    }
}

/// The loaded file and its playback bookkeeping.
struct Source {
    decoder: Decoder,
    pipeline: Option<Pipeline>,
    timeline: Timeline,
    /// Last known media position (used while no output is open).
    position: Duration,
    /// The decoder is exhausted and the stretcher flushed.
    finished: bool,
}

impl Source {
    /// Restarts the bookkeeping at `target` after a seek; clears queued audio.
    fn restart(&mut self, target: Duration, output: Option<&Output>) {
        if let Some(pipeline) = &mut self.pipeline {
            pipeline.reset();
        }
        self.finished = false;
        self.position = target;
        let played = output.map_or(0, |o| o.clear().played);
        self.timeline.reset(played, target.as_secs_f64());
    }

    /// Decodes one chunk and queues it on `output`.
    fn feed(&mut self, output: &Output, speed: f32, scratch: &mut Vec<f32>) -> anyhow::Result<()> {
        scratch.clear();
        let chunk = match self.decoder.next_chunk() {
            Ok(Some(chunk)) => chunk,
            Ok(None) => return self.finish(output, scratch),
            Err(e) => {
                self.finished = true;
                return Err(e);
            }
        };
        let pipeline = self.pipeline_for(&chunk, output);
        pipeline.process(&chunk.samples, speed, scratch);
        let fill = output.push(scratch);
        self.timeline.add(fill.written(), chunk.end().as_secs_f64());
        Ok(())
    }

    /// Flushes the chain at the end of the stream.
    fn finish(&mut self, output: &Output, scratch: &mut Vec<f32>) -> anyhow::Result<()> {
        self.finished = true;
        let Some(pipeline) = &mut self.pipeline else {
            return Ok(());
        };
        pipeline.finish(scratch);
        output.push(scratch);
        Ok(())
    }

    fn pipeline_for(&mut self, chunk: &Chunk, output: &Output) -> &mut Pipeline {
        let src = (chunk.rate, chunk.channels);
        let pipeline = self
            .pipeline
            .take()
            .filter(|p| p.accepts(src.0, src.1))
            .unwrap_or_else(|| Pipeline::new(src, (output.rate(), output.channels())));
        self.pipeline.insert(pipeline)
    }
}

/// State living on the engine thread.
struct Worker {
    inbox: Receiver<Message>,
    events: Sender<EngineEvent>,
    state: EngineState,
    speed: f32,
    volume: f32,
    output: Option<Output>,
    source: Option<Source>,
    scratch: Vec<f32>,
    last_report: Instant,
}

impl Worker {
    fn new(inbox: Receiver<Message>, events: Sender<EngineEvent>) -> Self {
        Self {
            inbox,
            events,
            state: EngineState::Stopped,
            speed: 1.0,
            volume: 1.0,
            output: None,
            source: None,
            scratch: Vec::new(),
            last_report: Instant::now(),
        }
    }

    fn run(mut self) {
        loop {
            match self.wait() {
                Wake::Quit => return,
                Wake::Command(cmd) => self.handle(cmd),
                Wake::Tick => self.tick(),
            }
        }
    }

    /// Blocks while idle; polls while playing so the buffer stays topped up.
    fn wait(&self) -> Wake {
        if self.state != EngineState::Playing {
            return wake(self.inbox.recv().ok());
        }
        if self.needs_audio() {
            return match self.inbox.try_recv() {
                Ok(message) => wake(Some(message)),
                Err(TryRecvError::Empty) => Wake::Tick,
                Err(TryRecvError::Disconnected) => Wake::Quit,
            };
        }
        match self.inbox.recv_timeout(IDLE_POLL) {
            Ok(message) => wake(Some(message)),
            Err(RecvTimeoutError::Timeout) => Wake::Tick,
            Err(RecvTimeoutError::Disconnected) => Wake::Quit,
        }
    }

    fn needs_audio(&self) -> bool {
        let (Some(source), Some(output)) = (&self.source, &self.output) else {
            return false;
        };
        let target = f64::from(output.rate()) * output.channels() as f64 * BUFFER_SECS;
        !source.finished && (output.fill().queued as f64) < target
    }

    fn handle(&mut self, cmd: EngineCommand) {
        match cmd {
            EngineCommand::Load {
                path,
                start,
                autoplay,
            } => self.load(&path, start, autoplay),
            EngineCommand::Play => self.play(),
            EngineCommand::Pause => self.pause(),
            EngineCommand::Seek(target) => self.seek(target),
            EngineCommand::SetSpeed(speed) => self.set_speed(speed),
            EngineCommand::SetVolume(volume) => self.set_volume(volume),
            EngineCommand::Stop => self.stop(),
        }
    }

    fn tick(&mut self) {
        if self.needs_audio() {
            self.feed();
        }
        if self.last_report.elapsed() >= POSITION_INTERVAL {
            self.report_position();
        }
        self.check_end();
    }

    fn feed(&mut self) {
        let (Some(source), Some(output)) = (&mut self.source, &self.output) else {
            return;
        };
        if let Err(e) = source.feed(output, self.speed, &mut self.scratch) {
            self.emit(EngineEvent::Error(format!("{e:#}")));
        }
    }

    /// Emits end of stream once the decoder is done and the queue drained.
    fn check_end(&mut self) {
        let (Some(source), Some(output)) = (&self.source, &self.output) else {
            return;
        };
        if !source.finished || output.fill().queued > 0 {
            return;
        }
        output.pause();
        self.report_position();
        self.emit(EngineEvent::EndOfStream);
        self.set_state(EngineState::Paused);
    }

    fn load(&mut self, path: &Path, start: Duration, autoplay: bool) {
        self.source = None;
        if let Some(output) = &self.output {
            output.pause();
            output.clear();
        }
        let decoder = match Decoder::open(path) {
            Ok(decoder) => decoder,
            Err(e) => {
                self.emit(EngineEvent::Error(format!("{e:#}")));
                self.set_state(EngineState::Stopped);
                return;
            }
        };
        if let Some(duration) = decoder.duration() {
            self.emit(EngineEvent::Duration(duration));
        }
        self.source = Some(Source {
            decoder,
            pipeline: None,
            timeline: Timeline::default(),
            position: Duration::ZERO,
            finished: false,
        });
        self.open_output();
        self.seek(start);
        self.set_state(EngineState::Paused);
        if autoplay {
            self.play();
        }
    }

    fn play(&mut self) {
        if self.source.is_none() || self.state == EngineState::Playing || !self.open_output() {
            return;
        }
        let Some(output) = &self.output else {
            return;
        };
        if let Err(e) = output.play() {
            self.emit(EngineEvent::Error(format!("{e:#}")));
            return;
        }
        self.last_report = Instant::now();
        self.set_state(EngineState::Playing);
    }

    fn pause(&mut self) {
        if self.state != EngineState::Playing {
            return;
        }
        if let Some(output) = &self.output {
            output.pause();
        }
        self.report_position();
        self.set_state(EngineState::Paused);
    }

    fn seek(&mut self, target: Duration) {
        let Some(source) = &mut self.source else {
            return;
        };
        let target = match source.decoder.seek(target) {
            Ok(target) => target,
            Err(e) => {
                self.emit(EngineEvent::Error(format!("{e:#}")));
                return;
            }
        };
        source.restart(target, self.output.as_ref());
        self.report_position();
    }

    fn set_speed(&mut self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        self.speed = speed.clamp(MIN_SPEED, MAX_SPEED);
    }

    fn set_volume(&mut self, volume: f32) {
        if !volume.is_finite() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(output) = &self.output {
            output.set_volume(self.volume);
        }
    }

    fn stop(&mut self) {
        self.source = None;
        self.output = None;
        self.set_state(EngineState::Stopped);
    }

    /// Opens the device if needed; reports failure and returns false.
    fn open_output(&mut self) -> bool {
        if self.output.is_some() {
            return true;
        }
        let output = match Output::open(self.volume, self.events.clone()) {
            Ok(output) => output,
            Err(e) => {
                self.emit(EngineEvent::Error(format!("{e:#}")));
                return false;
            }
        };
        if let Some(source) = &mut self.source {
            // Nothing was decoded without a device, so the decoder still
            // sits at `position`; only the sample mapping restarts.
            source.restart(source.position, Some(&output));
        }
        self.output = Some(output);
        true
    }

    fn report_position(&mut self) {
        self.last_report = Instant::now();
        let Some(source) = &mut self.source else {
            return;
        };
        if let Some(output) = &self.output {
            let secs = source.timeline.position(output.fill().played);
            source.position = Duration::try_from_secs_f64(secs).unwrap_or(Duration::ZERO);
        }
        let position = source.position;
        self.emit(EngineEvent::Position(position));
    }

    fn set_state(&mut self, state: EngineState) {
        if self.state == state {
            return;
        }
        self.state = state;
        self.emit(EngineEvent::StateChanged(state));
    }

    fn emit(&self, event: EngineEvent) {
        // The UI may have dropped its receiver while shutting down.
        let _ = self.events.send(event);
    }
}

fn wake(message: Option<Message>) -> Wake {
    match message {
        Some(Message::Command(cmd)) => Wake::Command(cmd),
        Some(Message::Shutdown) | None => Wake::Quit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::tests::sine_wav;

    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Collects events until `done` matches one or the timeout passes.
    fn collect_until(
        events: &Receiver<EngineEvent>,
        done: impl Fn(&EngineEvent) -> bool,
    ) -> Vec<EngineEvent> {
        let deadline = Instant::now() + TIMEOUT;
        let mut seen = Vec::new();
        while let Ok(event) = events.recv_deadline(deadline) {
            let finished = done(&event);
            seen.push(event);
            if finished {
                break;
            }
        }
        seen
    }

    fn is_device_error(event: &EngineEvent) -> bool {
        matches!(event, EngineEvent::Error(msg) if msg.contains("output") || msg.contains("device"))
    }

    #[test]
    fn load_reports_duration_position_and_state() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sine_wav(dir.path(), 3);
        let (engine, events) = Engine::spawn();
        engine.send(EngineCommand::SetVolume(0.0));
        let start = Duration::from_secs(1);
        engine.send(EngineCommand::Load {
            path,
            start,
            autoplay: false,
        });
        let seen = collect_until(&events, |e| {
            *e == EngineEvent::StateChanged(EngineState::Paused)
        });
        assert!(
            seen.contains(&EngineEvent::Duration(Duration::from_secs(3))),
            "{seen:?}"
        );
        assert!(seen.contains(&EngineEvent::Position(start)), "{seen:?}");
        engine.send(EngineCommand::Seek(Duration::from_millis(2_500)));
        let seen = collect_until(&events, |e| matches!(e, EngineEvent::Position(_)));
        assert_eq!(
            seen.last(),
            Some(&EngineEvent::Position(Duration::from_millis(2_500)))
        );
    }

    #[test]
    fn bad_file_reports_error_and_keeps_running() {
        let (engine, events) = Engine::spawn();
        engine.send(EngineCommand::Load {
            path: "/nonexistent/book.m4b".into(),
            start: Duration::ZERO,
            autoplay: true,
        });
        let seen = collect_until(&events, |e| matches!(e, EngineEvent::Error(_)));
        assert!(
            matches!(seen.last(), Some(EngineEvent::Error(_))),
            "{seen:?}"
        );
        engine.send(EngineCommand::Play);
        engine.send(EngineCommand::Stop);
        drop(engine);
    }

    #[test]
    fn plays_to_end_of_stream_when_a_device_exists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sine_wav(dir.path(), 3);
        let (engine, events) = Engine::spawn();
        engine.send(EngineCommand::SetVolume(0.0));
        engine.send(EngineCommand::SetSpeed(2.0));
        let start = Duration::from_millis(2_000);
        engine.send(EngineCommand::Load {
            path,
            start,
            autoplay: true,
        });
        let seen = collect_until(&events, |e| {
            *e == EngineEvent::EndOfStream || is_device_error(e)
        });
        if seen.iter().any(is_device_error) {
            eprintln!("no usable audio device, skipping playback check: {seen:?}");
            return;
        }
        assert_eq!(seen.last(), Some(&EngineEvent::EndOfStream), "{seen:?}");
        assert!(seen.contains(&EngineEvent::StateChanged(EngineState::Playing)));
        let positions: Vec<Duration> = seen
            .iter()
            .filter_map(|e| match e {
                EngineEvent::Position(p) => Some(*p),
                _ => None,
            })
            .collect();
        assert!(positions.windows(2).all(|w| w[0] <= w[1]), "{positions:?}");
        let last = positions.last().copied().unwrap_or_default();
        assert!(last > Duration::from_millis(2_900), "{positions:?}");
    }
}
