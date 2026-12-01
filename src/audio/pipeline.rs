//! Processing chain from decoded audio to device samples, and the timeline
//! that maps played device samples back to media time.

use std::collections::VecDeque;

use super::resample::{Resampler, remix};
use super::stretch::Stretcher;

/// Speeds this close to 1.0 bypass the stretcher.
const UNITY_EPSILON: f32 = 1e-3;

/// Stretch → resample → remix chain for one source format.
pub struct Pipeline {
    src_rate: u32,
    src_channels: usize,
    dst_channels: usize,
    stretcher: Stretcher,
    resampler: Resampler,
    /// Speed the stretcher last ran at, used when flushing it.
    stretch_speed: f32,
    stretched: Vec<f32>,
    resampled: Vec<f32>,
}

impl Pipeline {
    /// Builds a chain converting `src` (rate, channels) to `dst`.
    pub fn new(src: (u32, usize), dst: (u32, usize)) -> Self {
        Self {
            src_rate: src.0,
            src_channels: src.1,
            dst_channels: dst.1,
            stretcher: Stretcher::new(src.0, src.1),
            resampler: Resampler::new(src.0, dst.0, src.1),
            stretch_speed: 1.0,
            stretched: Vec::new(),
            resampled: Vec::new(),
        }
    }

    /// True if this chain accepts audio with the given rate and channels.
    pub fn accepts(&self, rate: u32, channels: usize) -> bool {
        self.src_rate == rate && self.src_channels == channels
    }

    /// Converts `input` at `speed`, appending device samples to `out`.
    pub fn process(&mut self, input: &[f32], speed: f32, out: &mut Vec<f32>) {
        self.stretched.clear();
        if (speed - 1.0).abs() < UNITY_EPSILON {
            self.stretcher
                .flush(self.stretch_speed, &mut self.stretched);
            self.stretched.extend_from_slice(input);
        } else {
            self.stretcher.process(input, speed, &mut self.stretched);
            self.stretch_speed = speed;
        }
        self.convert(out);
    }

    /// Emits the audio still held by the stretcher (end of stream).
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        self.stretched.clear();
        self.stretcher
            .flush(self.stretch_speed, &mut self.stretched);
        self.convert(out);
    }

    /// Drops all internal state, e.g. after a seek.
    pub fn reset(&mut self) {
        self.stretcher.reset();
        self.resampler.reset();
    }

    fn convert(&mut self, out: &mut Vec<f32>) {
        self.resampled.clear();
        self.resampler.process(&self.stretched, &mut self.resampled);
        remix(&self.resampled, self.src_channels, self.dst_channels, out);
    }
}

/// Maps the output sample counter to media time.
///
/// Each queued block is recorded as a mark `(written sample count after the
/// block, media time after the block)`; positions inside a block are linearly
/// interpolated, which also covers time-stretched audio.
#[derive(Debug, Default)]
pub struct Timeline {
    origin: (u64, f64),
    marks: VecDeque<(u64, f64)>,
}

impl Timeline {
    /// Restarts the mapping: output sample `sample` plays media time `media`.
    pub fn reset(&mut self, sample: u64, media: f64) {
        self.origin = (sample, media);
        self.marks.clear();
    }

    /// Records that output up to sample `sample` ends at media time `media`.
    pub fn add(&mut self, sample: u64, media: f64) {
        self.marks.push_back((sample, media));
    }

    /// Media time being heard when `played` samples have been output.
    pub fn position(&mut self, played: u64) -> f64 {
        while let Some(&mark) = self.marks.front().filter(|m| m.0 <= played) {
            self.origin = mark;
            self.marks.pop_front();
        }
        let Some(&(end, media_end)) = self.marks.front() else {
            return self.origin.1;
        };
        let span = (end - self.origin.0) as f64;
        let frac = played.saturating_sub(self.origin.0) as f64 / span;
        self.origin.1 + (media_end - self.origin.1) * frac
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeline_interpolates_inside_blocks() {
        let mut t = Timeline::default();
        t.reset(1_000, 10.0);
        t.add(1_100, 11.0);
        t.add(1_300, 12.0);
        assert_eq!(t.position(1_000), 10.0);
        assert!((t.position(1_050) - 10.5).abs() < 1e-9);
        assert!((t.position(1_200) - 11.5).abs() < 1e-9);
        assert_eq!(t.position(5_000), 12.0);
    }

    #[test]
    fn unity_speed_only_resamples_and_remixes() {
        let mut p = Pipeline::new((48_000, 1), (48_000, 2));
        let mut out = Vec::new();
        p.process(&[0.1, 0.2], 1.0, &mut out);
        assert_eq!(out, [0.1, 0.1, 0.2, 0.2]);
    }

    #[test]
    fn stretched_audio_is_flushed_when_returning_to_unity() {
        let mut p = Pipeline::new((8_000, 1), (8_000, 1));
        let mut out = Vec::new();
        p.process(&vec![0.25; 4_000], 2.0, &mut out);
        let stretched = out.len();
        p.process(&[], 1.0, &mut out);
        assert!(out.len() > stretched);
        assert!(!p.stretcher.has_pending());
    }
}
