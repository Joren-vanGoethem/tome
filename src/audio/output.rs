//! cpal output stream fed from a short-critical-section ring buffer.
//!
//! The engine thread pushes interleaved device-format samples; the cpal
//! callback pops them with `try_lock` (never waiting), applies the volume
//! ramp and writes silence on underrun, while paused, or if the lock is
//! momentarily held.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    ErrorKind, FromSample, OutputCallbackInfo, Sample, SampleFormat, SizedSample, StreamConfig,
};
use crossbeam_channel::Sender;

use super::EngineEvent;

/// Seconds a volume change takes to reach its target (click-free ramp).
const VOLUME_RAMP_SECS: f32 = 0.02;

/// Samples queued for the device plus a running count of played samples.
#[derive(Default)]
struct Ring {
    samples: VecDeque<f32>,
    /// Samples handed to the device since the output was opened.
    played: u64,
}

/// State shared between the engine thread and the cpal callback.
struct Shared {
    ring: Mutex<Ring>,
    /// Target gain as `f32` bits.
    volume: AtomicU32,
    paused: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Ring> {
        // A poisoned lock only means a callback panicked mid-copy; the queue
        // itself is still a valid sequence of samples.
        self.ring.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fill(&self) -> Fill {
        let ring = self.lock();
        Fill {
            played: ring.played,
            queued: ring.samples.len(),
        }
    }
}

/// Counters describing the queue, all in samples (not frames).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    /// Total samples the device has consumed.
    pub played: u64,
    /// Samples still queued.
    pub queued: usize,
}

impl Fill {
    /// Total samples ever queued (`played + queued`).
    pub fn written(&self) -> u64 {
        self.played + self.queued as u64
    }
}

/// An open output device stream.
pub struct Output {
    stream: cpal::Stream,
    shared: Arc<Shared>,
    rate: u32,
    channels: usize,
}

impl Output {
    /// Opens the default output device, initially paused. Stream errors are
    /// reported on `events`.
    pub fn open(volume: f32, events: Sender<EngineEvent>) -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("no audio output device available"))?;
        let supported = device
            .default_output_config()
            .context("cannot query the output device configuration")?;
        let format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let shared = Arc::new(Shared {
            ring: Mutex::new(Ring::default()),
            volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()),
            paused: AtomicBool::new(true),
        });
        let stream = build_stream(&device, &config, format, &shared, events)?;
        Ok(Self {
            stream,
            shared,
            rate: config.sample_rate,
            channels: usize::from(config.channels.max(1)),
        })
    }

    /// Device sample rate in Hz.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Device channel count.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Starts (or resumes) playback of the queued samples.
    pub fn play(&self) -> Result<()> {
        self.shared.paused.store(false, Ordering::Release);
        self.stream.play().context("cannot start the output stream")
    }

    /// Stops consuming samples; the queue and position are kept.
    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::Release);
        if let Err(e) = self.stream.pause() {
            // The paused flag already makes the callback output silence.
            log::debug!("output stream cannot pause, emitting silence: {e}");
        }
    }

    /// Sets the target gain; the callback ramps towards it.
    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    }

    /// Queues interleaved samples and returns the new queue state.
    pub fn push(&self, samples: &[f32]) -> Fill {
        let mut ring = self.shared.lock();
        ring.samples.extend(samples);
        Fill {
            played: ring.played,
            queued: ring.samples.len(),
        }
    }

    /// Drops all queued samples and returns the new (empty) queue state.
    pub fn clear(&self) -> Fill {
        let mut ring = self.shared.lock();
        ring.samples.clear();
        Fill {
            played: ring.played,
            queued: 0,
        }
    }

    /// Current queue state.
    pub fn fill(&self) -> Fill {
        self.shared.fill()
    }
}

fn build_stream(
    device: &cpal::Device,
    config: &StreamConfig,
    format: SampleFormat,
    shared: &Arc<Shared>,
    events: Sender<EngineEvent>,
) -> Result<cpal::Stream> {
    let stream = match format {
        SampleFormat::F32 => build_typed::<f32>(device, config, shared, events),
        SampleFormat::F64 => build_typed::<f64>(device, config, shared, events),
        SampleFormat::I16 => build_typed::<i16>(device, config, shared, events),
        SampleFormat::I32 => build_typed::<i32>(device, config, shared, events),
        SampleFormat::U16 => build_typed::<u16>(device, config, shared, events),
        SampleFormat::U8 => build_typed::<u8>(device, config, shared, events),
        other => return Err(anyhow!("unsupported device sample format {other}")),
    }
    .context("cannot open the output stream")?;
    if let Err(e) = stream.pause() {
        log::debug!("new output stream cannot pause: {e}");
    }
    Ok(stream)
}

fn build_typed<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    shared: &Arc<Shared>,
    events: Sender<EngineEvent>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    let mut render = Renderer::new(Arc::clone(shared), config);
    let on_error = move |err: cpal::Error| {
        if matches!(err.kind(), ErrorKind::Xrun) {
            log::debug!("audio underrun: {err}");
            return;
        }
        // The receiver may be gone during shutdown; nothing to report to then.
        let _ = events.send(EngineEvent::Error(format!("audio device error: {err}")));
    };
    device.build_output_stream(
        *config,
        move |data: &mut [T], _: &OutputCallbackInfo| render.fill(data),
        on_error,
        None,
    )
}

/// Callback-side state: pops samples and applies the gain ramp.
struct Renderer {
    shared: Arc<Shared>,
    channels: usize,
    gain: f32,
    /// Maximum gain change per frame.
    ramp_step: f32,
}

impl Renderer {
    fn new(shared: Arc<Shared>, config: &StreamConfig) -> Self {
        let gain = f32::from_bits(shared.volume.load(Ordering::Acquire));
        let ramp_frames = (config.sample_rate as f32 * VOLUME_RAMP_SECS).max(1.0);
        Self {
            shared,
            channels: usize::from(config.channels.max(1)),
            gain,
            ramp_step: 1.0 / ramp_frames,
        }
    }

    fn fill<T: Sample + FromSample<f32>>(&mut self, data: &mut [T]) {
        let copied = self.copy_from_ring(data);
        data[copied..].fill(T::EQUILIBRIUM);
    }

    /// Copies as many queued samples as fit; returns how many were written.
    fn copy_from_ring<T: Sample + FromSample<f32>>(&mut self, data: &mut [T]) -> usize {
        if self.shared.paused.load(Ordering::Acquire) {
            return 0;
        }
        let Ok(mut ring) = self.shared.ring.try_lock() else {
            return 0;
        };
        let target = f32::from_bits(self.shared.volume.load(Ordering::Acquire));
        let count = ring.samples.len().min(data.len());
        let count = count - count % self.channels;
        let mut source = ring.samples.drain(..count);
        for frame in data[..count].chunks_exact_mut(self.channels) {
            self.gain = approach(self.gain, target, self.ramp_step);
            for (slot, sample) in frame.iter_mut().zip(&mut source) {
                *slot = T::from_sample(sample * self.gain);
            }
        }
        drop(source);
        ring.played += count as u64;
        count
    }
}

/// Moves `current` towards `target` by at most `step`.
fn approach(current: f32, target: f32, step: f32) -> f32 {
    current + (target - current).clamp(-step, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn renderer(samples: &[f32], volume: f32, paused: bool) -> Renderer {
        let ring = Ring {
            samples: samples.iter().copied().collect(),
            played: 0,
        };
        let shared = Arc::new(Shared {
            ring: Mutex::new(ring),
            volume: AtomicU32::new(volume.to_bits()),
            paused: AtomicBool::new(paused),
        });
        let config = StreamConfig {
            channels: 2,
            sample_rate: 10_000,
            buffer_size: cpal::BufferSize::Default,
        };
        Renderer::new(shared, &config)
    }

    #[test]
    fn callback_copies_then_pads_with_silence() {
        let mut r = renderer(&[0.5, -0.5, 0.25, -0.25], 1.0, false);
        let mut data = [9.0f32; 6];
        r.fill(&mut data);
        assert_eq!(data, [0.5, -0.5, 0.25, -0.25, 0.0, 0.0]);
        assert_eq!(
            r.shared.fill(),
            Fill {
                played: 4,
                queued: 0
            }
        );
    }

    #[test]
    fn paused_callback_keeps_queue() {
        let mut r = renderer(&[0.5, 0.5], 1.0, true);
        let mut data = [9.0f32; 2];
        r.fill(&mut data);
        assert_eq!(data, [0.0, 0.0]);
        assert_eq!(
            r.shared.fill(),
            Fill {
                played: 0,
                queued: 2
            }
        );
    }

    #[test]
    fn volume_change_ramps() {
        let mut r = renderer(&[1.0; 400], 1.0, false);
        r.shared.volume.store(0.0f32.to_bits(), Ordering::Release);
        let mut data = [0.0f32; 400];
        r.fill(&mut data);
        assert!(data[0] > 0.9, "first frame jumps: {}", data[0]);
        assert_eq!(data[1], data[0], "channels of one frame share a gain");
        assert!(data[399].abs() < 1e-4);
        assert!(data.windows(2).all(|w| w[1] <= w[0]));
    }

    #[test]
    fn integer_devices_get_converted_samples() {
        let mut r = renderer(&[1.0, -1.0], 0.5, false);
        let mut data = [0i16; 2];
        r.fill(&mut data);
        assert!((i32::from(data[0]) - 16_384).abs() <= 1);
        assert!((i32::from(data[1]) + 16_384).abs() <= 1);
    }
}
