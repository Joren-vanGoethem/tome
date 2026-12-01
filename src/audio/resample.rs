//! Sample-rate conversion and channel remixing for interleaved `f32` audio.

/// Streaming linear-interpolation resampler.
///
/// State carries across calls, so feeding a signal in chunks gives the same
/// result as feeding it at once.
pub struct Resampler {
    channels: usize,
    /// Input frames advanced per output frame (`from / to`).
    step: f64,
    /// Read position relative to `prev` (0.0 = `prev`, 1.0 = first new frame).
    pos: f64,
    /// Last input frame of the previous call, if any.
    prev: Option<Vec<f32>>,
}

impl Resampler {
    /// Creates a resampler converting `from` Hz to `to` Hz.
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        Self {
            channels: channels.max(1),
            step: f64::from(from) / f64::from(to.max(1)),
            pos: 0.0,
            prev: None,
        }
    }

    /// Resamples interleaved `input`, appending the result to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if (self.step - 1.0).abs() < f64::EPSILON {
            out.extend_from_slice(input);
            return;
        }
        let ch = self.channels;
        if input.len() < ch {
            return;
        }
        let (prev, input) = match self.prev.take() {
            Some(prev) => (prev, input),
            None => (input[..ch].to_vec(), &input[ch..]),
        };
        let frames = input.len() / ch;
        if frames == 0 {
            self.prev = Some(prev);
            return;
        }
        let frame = |i: usize| -> &[f32] {
            if i == 0 {
                return &prev;
            }
            &input[(i - 1) * ch..i * ch]
        };
        while self.pos < frames as f64 {
            let index = self.pos.floor() as usize;
            let frac = (self.pos - index as f64) as f32;
            let (a, b) = (frame(index), frame(index + 1));
            out.extend(a.iter().zip(b).map(|(x, y)| x + (y - x) * frac));
            self.pos += self.step;
        }
        self.pos -= frames as f64;
        self.prev = Some(input[(frames - 1) * ch..].to_vec());
    }

    /// Forgets the carried-over frame, e.g. after a seek.
    pub fn reset(&mut self) {
        self.pos = 0.0;
        self.prev = None;
    }
}

/// Converts interleaved audio from `from` to `to` channels, appending to `out`.
///
/// Mono is copied to every output channel; downmixing to mono averages all
/// channels; other conversions map input channel `j` onto output channel
/// `j % to`, averaging channels that land on the same output.
pub fn remix(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    if from == to {
        out.extend_from_slice(input);
        return;
    }
    if from == 1 {
        out.extend(input.iter().flat_map(|&s| std::iter::repeat_n(s, to)));
        return;
    }
    if from < to {
        for frame in input.chunks_exact(from) {
            out.extend((0..to).map(|i| frame[i % from]));
        }
        return;
    }
    for frame in input.chunks_exact(from) {
        out.extend((0..to).map(|i| fold_channels(frame, i, to)));
    }
}

/// Averages the samples of `frame` whose channel index is `target` mod `to`.
fn fold_channels(frame: &[f32], target: usize, to: usize) -> f32 {
    let (sum, count) = frame
        .iter()
        .skip(target)
        .step_by(to)
        .fold((0.0, 0usize), |(sum, n), s| (sum + s, n + 1));
    sum / count.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(frames: usize) -> Vec<f32> {
        (0..frames).map(|i| i as f32).collect()
    }

    #[test]
    fn equal_rates_pass_through() {
        let mut rs = Resampler::new(48_000, 48_000, 1);
        let mut out = Vec::new();
        rs.process(&ramp(100), &mut out);
        assert_eq!(out, ramp(100));
    }

    #[test]
    fn upsampling_doubles_length_and_interpolates() {
        let mut rs = Resampler::new(24_000, 48_000, 1);
        let mut out = Vec::new();
        rs.process(&ramp(10), &mut out);
        assert_eq!(out.len(), 18);
        for (i, s) in out.iter().enumerate() {
            assert!((s - i as f32 * 0.5).abs() < 1e-5);
        }
    }

    #[test]
    fn chunked_input_matches_whole_input() {
        let input: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.05).sin()).collect();
        let mut whole = Vec::new();
        Resampler::new(44_100, 48_000, 1).process(&input, &mut whole);
        let mut chunked = Vec::new();
        let mut rs = Resampler::new(44_100, 48_000, 1);
        for chunk in input.chunks(333) {
            rs.process(chunk, &mut chunked);
        }
        assert_eq!(whole.len(), chunked.len());
        assert!(
            whole
                .iter()
                .zip(&chunked)
                .all(|(a, b)| (a - b).abs() < 1e-5)
        );
        let expected = 4410.0 * 48_000.0 / 44_100.0;
        assert!((whole.len() as f32 - expected).abs() <= 2.0);
    }

    #[test]
    fn stereo_downsampling_keeps_channel_order() {
        let input: Vec<f32> = (0..200).flat_map(|i| [i as f32, -(i as f32)]).collect();
        let mut out = Vec::new();
        Resampler::new(48_000, 44_100, 2).process(&input, &mut out);
        assert!(
            out.as_chunks::<2>()
                .0
                .iter()
                .all(|f| (f[0] + f[1]).abs() < 1e-4)
        );
    }

    #[test]
    fn remix_handles_common_layouts() {
        let mut out = Vec::new();
        remix(&[0.5, -0.5], 1, 2, &mut out);
        assert_eq!(out, [0.5, 0.5, -0.5, -0.5]);
        out.clear();
        remix(&[1.0, 0.0], 2, 1, &mut out);
        assert_eq!(out, [0.5]);
        out.clear();
        remix(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 6, 2, &mut out);
        assert_eq!(out, [3.0, 4.0]);
        out.clear();
        remix(&[1.0, 2.0], 2, 4, &mut out);
        assert_eq!(out, [1.0, 2.0, 1.0, 2.0]);
    }
}
