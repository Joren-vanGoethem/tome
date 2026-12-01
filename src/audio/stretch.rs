//! WSOLA (waveform-similarity overlap-add) time stretching.
//!
//! The stretcher changes the playback speed of interleaved `f32` audio
//! without changing its pitch. Each output hop takes a Hann-windowed segment
//! from the input near its nominal position (`output position * speed`) and
//! picks, within a small tolerance, the offset whose start best matches the
//! natural continuation of the previously copied segment. Overlap-adding
//! those segments at a fixed hop keeps waveforms phase-aligned.

/// Length of one analysis/synthesis window in seconds.
const WINDOW_SECS: f64 = 0.025;
/// Maximum distance, in seconds, a segment may move away from its nominal
/// position to find a better waveform match. Covers one period of 100 Hz.
const TOLERANCE_SECS: f64 = 0.010;

/// Pitch-preserving time stretcher for interleaved audio.
pub struct Stretcher {
    channels: usize,
    window: Vec<f32>,
    hop: usize,
    tolerance: usize,
    /// Interleaved input not yet fully consumed.
    input: Vec<f32>,
    /// Overlap-add accumulator, one window long (interleaved).
    acc: Vec<f32>,
    /// Nominal input frame of the next segment, relative to `input`.
    analysis: f64,
    /// Input frame that naturally follows the previously copied segment
    /// (its start plus one hop), relative to `input`.
    natural: usize,
    started: bool,
}

impl Stretcher {
    /// Creates a stretcher for audio with the given rate and channel count.
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let half = ((f64::from(sample_rate) * WINDOW_SECS / 2.0).round() as usize).max(8);
        let len = half * 2;
        let tolerance = ((f64::from(sample_rate) * TOLERANCE_SECS).round() as usize).max(1);
        Self {
            channels,
            window: hann(len),
            hop: half,
            tolerance,
            input: Vec::new(),
            acc: vec![0.0; len * channels],
            analysis: 0.0,
            natural: 0,
            started: false,
        }
    }

    /// Feeds interleaved `input` and appends every completed output sample
    /// to `out`. The output is about `input.len() / speed` samples long.
    pub fn process(&mut self, input: &[f32], speed: f32, out: &mut Vec<f32>) {
        self.input.extend_from_slice(input);
        while self.step(f64::from(speed), out) {}
        self.compact();
    }

    /// Pushes the audio still held inside the stretcher to `out`, padding the
    /// tail with silence, and leaves the stretcher empty.
    pub fn flush(&mut self, speed: f32, out: &mut Vec<f32>) {
        if !self.has_pending() {
            self.reset();
            return;
        }
        let pad = self.window.len() + 2 * self.tolerance + self.hop;
        let silence = vec![0.0; pad * self.channels];
        self.process(&silence, speed, out);
        self.reset();
    }

    /// Returns true if input has been fed that is not yet fully output.
    pub fn has_pending(&self) -> bool {
        self.started || !self.input.is_empty()
    }

    /// Drops all buffered audio, e.g. after a seek.
    pub fn reset(&mut self) {
        self.input.clear();
        self.acc.fill(0.0);
        self.analysis = 0.0;
        self.natural = 0;
        self.started = false;
    }

    fn frames(&self) -> usize {
        self.input.len() / self.channels
    }

    /// Produces one hop of output; returns false when more input is needed.
    fn step(&mut self, speed: f64, out: &mut Vec<f32>) -> bool {
        let len = self.window.len();
        if !self.started {
            if self.frames() < len {
                return false;
            }
            self.started = true;
            self.emit_segment(0, speed, out);
            return true;
        }
        let natural = self.natural;
        let nominal = self.analysis.round() as usize;
        let lo = nominal.saturating_sub(self.tolerance);
        let hi = nominal + self.tolerance;
        if self.frames() < (hi + len).max(natural + len) {
            return false;
        }
        let best = self.best_offset(lo, hi, natural);
        self.emit_segment(best, speed, out);
        true
    }

    /// Overlap-adds the segment starting at `start`, outputs one hop and
    /// advances the analysis position.
    fn emit_segment(&mut self, start: usize, speed: f64, out: &mut Vec<f32>) {
        let ch = self.channels;
        let segment = &self.input[start * ch..(start + self.window.len()) * ch];
        for (i, (acc, sample)) in self.acc.iter_mut().zip(segment).enumerate() {
            *acc += sample * self.window[i / ch];
        }
        let hop_samples = self.hop * ch;
        out.extend_from_slice(&self.acc[..hop_samples]);
        self.acc.copy_within(hop_samples.., 0);
        let tail = self.acc.len() - hop_samples;
        self.acc[tail..].fill(0.0);
        self.natural = start + self.hop;
        self.analysis += self.hop as f64 * speed;
    }

    /// Finds the start in `lo..=hi` whose first `hop` frames correlate best
    /// (energy-normalised) with the frames starting at `natural`.
    fn best_offset(&self, lo: usize, hi: usize, natural: usize) -> usize {
        let overlap = self.hop;
        let reference = self.mono(natural, overlap);
        let candidates = self.mono(lo, hi - lo + overlap);
        let mut energy: f32 = candidates[..overlap].iter().map(|s| s * s).sum();
        let mut best = (lo, f32::NEG_INFINITY);
        for k in 0..=(hi - lo) {
            if k > 0 {
                let gone = candidates[k - 1];
                let new = candidates[k + overlap - 1];
                energy = (energy - gone * gone + new * new).max(0.0);
            }
            let score = correlation(&reference, &candidates[k..k + overlap], energy);
            if score > best.1 {
                best = (lo + k, score);
            }
        }
        best.0
    }

    /// Returns `count` frames starting at `start`, summed to mono.
    fn mono(&self, start: usize, count: usize) -> Vec<f32> {
        let ch = self.channels;
        self.input[start * ch..(start + count) * ch]
            .chunks_exact(ch)
            .map(|frame| frame.iter().sum())
            .collect()
    }

    /// Drops input frames that no future segment can reference.
    fn compact(&mut self) {
        if !self.started {
            return;
        }
        let next_lo = (self.analysis.round() as usize).saturating_sub(self.tolerance);
        let drop = next_lo.min(self.natural).min(self.frames());
        if drop == 0 {
            return;
        }
        self.input.drain(..drop * self.channels);
        self.natural -= drop;
        self.analysis -= drop as f64;
    }
}

/// Cross-correlation of `a` and `b`, normalised by the energy of `b`.
fn correlation(a: &[f32], b: &[f32], energy_b: f32) -> f32 {
    if energy_b <= f32::EPSILON {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    dot / energy_b.sqrt()
}

/// Periodic Hann window; copies at half-window hops sum to exactly one.
fn hann(len: usize) -> Vec<f32> {
    (0..len)
        .map(|n| {
            let phase = 2.0 * std::f64::consts::PI * n as f64 / len as f64;
            (0.5 - 0.5 * phase.cos()) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    fn sine(freq: f32, secs: f32, channels: usize) -> Vec<f32> {
        let frames = (RATE as f32 * secs) as usize;
        (0..frames)
            .flat_map(|i| {
                let s = (2.0 * std::f32::consts::PI * freq * i as f32 / RATE as f32).sin() * 0.5;
                std::iter::repeat_n(s, channels)
            })
            .collect()
    }

    fn stretch(input: &[f32], speed: f32, channels: usize) -> Vec<f32> {
        let mut st = Stretcher::new(RATE, channels);
        let mut out = Vec::new();
        for chunk in input.chunks(1024 * channels) {
            st.process(chunk, speed, &mut out);
        }
        st.flush(speed, &mut out);
        out
    }

    /// Estimates the frequency of a mono signal by counting zero crossings,
    /// ignoring the first and last 100 ms.
    fn zero_crossing_freq(signal: &[f32]) -> f32 {
        let margin = (RATE / 10) as usize;
        let body = &signal[margin..signal.len() - margin];
        let crossings = body
            .windows(2)
            .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
            .count();
        crossings as f32 / 2.0 / (body.len() as f32 / RATE as f32)
    }

    fn assert_close(actual: f32, expected: f32, tolerance: f32) {
        let error = (actual - expected).abs() / expected;
        assert!(
            error < tolerance,
            "{actual} not within {tolerance} of {expected}"
        );
    }

    #[test]
    fn output_length_follows_speed() {
        let input = sine(440.0, 2.0, 1);
        for speed in [0.5, 0.8, 1.5, 2.0, 3.5] {
            let out = stretch(&input, speed, 1);
            let expected = input.len() as f32 / speed;
            assert_close(out.len() as f32, expected, 0.05);
        }
    }

    #[test]
    fn pitch_is_preserved_when_faster() {
        let out = stretch(&sine(440.0, 3.0, 1), 2.0, 1);
        assert_close(zero_crossing_freq(&out), 440.0, 0.02);
    }

    #[test]
    fn pitch_is_preserved_when_slower() {
        let out = stretch(&sine(440.0, 1.5, 1), 0.5, 1);
        assert_close(zero_crossing_freq(&out), 440.0, 0.02);
    }

    #[test]
    fn amplitude_is_preserved() {
        let out = stretch(&sine(440.0, 2.0, 1), 1.7, 1);
        let margin = (RATE / 10) as usize;
        let peak = out[margin..out.len() - margin]
            .iter()
            .fold(0.0f32, |m, s| m.max(s.abs()));
        assert_close(peak, 0.5, 0.1);
    }

    #[test]
    fn stereo_keeps_channels_interleaved() {
        let input = sine(440.0, 1.0, 2);
        let out = stretch(&input, 1.5, 2);
        assert_eq!(out.len() % 2, 0);
        assert!(
            out.as_chunks::<2>()
                .0
                .iter()
                .all(|f| (f[0] - f[1]).abs() < 1e-6)
        );
    }

    #[test]
    fn reset_clears_pending_audio() {
        let mut st = Stretcher::new(RATE, 1);
        let mut out = Vec::new();
        st.process(&sine(440.0, 0.1, 1), 2.0, &mut out);
        assert!(st.has_pending());
        st.reset();
        assert!(!st.has_pending());
    }
}
