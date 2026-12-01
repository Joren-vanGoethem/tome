//! File decoding with symphonia: probing, packet decoding to interleaved
//! `f32`, and sample-accurate seeking.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::packet::Packet;
use symphonia::core::units::{Time, TimeBase};

/// A block of decoded audio.
pub struct Chunk {
    /// Interleaved samples.
    pub samples: Vec<f32>,
    /// Sample rate in Hz.
    pub rate: u32,
    /// Number of interleaved channels.
    pub channels: usize,
    /// Media time of the first frame.
    pub start: Duration,
}

impl Chunk {
    /// Number of frames in the chunk.
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// Removes the frames before media time `target`.
    fn trim_before(&mut self, target: Duration) {
        let offset = target.saturating_sub(self.start).as_secs_f64();
        let frames = ((offset * f64::from(self.rate)).round() as usize).min(self.frames());
        self.samples.drain(..frames * self.channels);
        self.start = target;
    }

    /// Media time just after the last frame.
    pub fn end(&self) -> Duration {
        self.start + Duration::from_secs_f64(self.frames() as f64 / f64::from(self.rate.max(1)))
    }
}

/// Decoder for the default audio track of one file.
pub struct Decoder {
    format: Box<dyn FormatReader>,
    codec: Box<dyn AudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    duration: Option<Duration>,
    /// After a seek: frames before this time are discarded.
    skip_until: Option<Duration>,
    /// Media time following the last returned chunk, for packets lacking a
    /// usable timestamp.
    cursor: Duration,
}

/// A local file, or a file on a network share streamed over HTTP.
fn open_source(path: &Path) -> Result<Box<dyn MediaSource>> {
    if crate::network::is_remote(path) {
        return Ok(Box::new(crate::network::source::HttpSource::open(path)?));
    }
    let file = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
    Ok(Box::new(file))
}

impl Decoder {
    /// Opens `path` and prepares a decoder for its default audio track.
    pub fn open(path: &Path) -> Result<Self> {
        let mss = MediaSourceStream::new(open_source(path)?, Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .with_context(|| format!("unsupported format: {}", path.display()))?;
        Self::from_format(format)
    }

    fn from_format(format: Box<dyn FormatReader>) -> Result<Self> {
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| anyhow!("no audio track"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| anyhow!("audio track has no codec parameters"))?;
        let codec = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .context("unsupported codec")?;
        let duration = track_duration(track, params.sample_rate);
        let (track_id, time_base) = (track.id, track.time_base);
        Ok(Self {
            format,
            codec,
            track_id,
            time_base,
            duration,
            skip_until: None,
            cursor: Duration::ZERO,
        })
    }

    /// Total length of the track, if the container reports it.
    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    /// Seeks so that the next chunk starts exactly at `target` (clamped to
    /// the track length). Returns the effective target.
    pub fn seek(&mut self, target: Duration) -> Result<Duration> {
        let target = self.duration.map_or(target, |d| target.min(d));
        let time = Time::try_from_secs_f64(target.as_secs_f64())
            .ok_or_else(|| anyhow!("invalid seek target {target:?}"))?;
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track_id),
        };
        self.format
            .seek(SeekMode::Accurate, to)
            .context("seek failed")?;
        self.codec.reset();
        self.skip_until = Some(target);
        self.cursor = target;
        Ok(target)
    }

    /// Decodes the next non-empty chunk; `Ok(None)` at the end of the track.
    pub fn next_chunk(&mut self) -> Result<Option<Chunk>> {
        loop {
            let Some(packet) = self.next_packet()? else {
                return Ok(None);
            };
            let Some(mut chunk) = self.decode(&packet) else {
                continue;
            };
            if let Some(target) = self.skip_until {
                if chunk.end() <= target {
                    continue;
                }
                chunk.trim_before(target);
                self.skip_until = None;
            }
            self.cursor = chunk.end();
            if chunk.frames() > 0 {
                return Ok(Some(chunk));
            }
        }
    }

    /// Reads the next packet of our track; `Ok(None)` at the end.
    fn next_packet(&mut self) -> Result<Option<Packet>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) | Err(SymphoniaError::ResetRequired) => return Ok(None),
                Err(SymphoniaError::IoError(e))
                    if e.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(anyhow!("read error: {e}")),
            };
            if packet.track_id == self.track_id {
                return Ok(Some(packet));
            }
        }
    }

    /// Decodes one packet; corrupt packets are logged and skipped.
    fn decode(&mut self, packet: &Packet) -> Option<Chunk> {
        let start = self.packet_start(packet);
        let buffer = match self.codec.decode(packet) {
            Ok(buffer) => buffer,
            Err(e) => {
                log::warn!("skipping undecodable packet: {e}");
                return None;
            }
        };
        let spec = buffer.spec();
        let (rate, channels) = (spec.rate(), spec.channels().count());
        let mut samples = Vec::new();
        buffer.copy_to_vec_interleaved(&mut samples);
        Some(Chunk {
            samples,
            rate,
            channels,
            start,
        })
    }

    fn packet_start(&self, packet: &Packet) -> Duration {
        let Some(time) = self.time_base.and_then(|tb| tb.calc_time(packet.pts)) else {
            return self.cursor;
        };
        Duration::try_from_secs_f64(time.as_secs_f64()).unwrap_or(Duration::ZERO)
    }
}

/// Works out the track length from the container's duration or frame count.
fn track_duration(track: &Track, sample_rate: Option<u32>) -> Option<Duration> {
    let from_time_base = track
        .time_base
        .zip(track.duration)
        .and_then(|(tb, d)| tb.calc_duration(d))
        .and_then(|t| Duration::try_from_secs_f64(t.as_secs_f64()).ok());
    if from_time_base.is_some() {
        return from_time_base;
    }
    let (frames, rate) = track.num_frames.zip(sample_rate.filter(|r| *r > 0))?;
    Some(Duration::from_secs_f64(frames as f64 / f64::from(rate)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// Writes a 16-bit PCM WAV file; used as a test fixture.
    pub(crate) fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        samples
            .iter()
            .for_each(|s| bytes.extend_from_slice(&s.to_le_bytes()));
        let mut file = File::create(path).expect("create wav");
        file.write_all(&bytes).expect("write wav");
    }

    /// Writes a mono 440 Hz sine of `secs` seconds at 44.1 kHz.
    pub(crate) fn sine_wav(dir: &Path, secs: u32) -> std::path::PathBuf {
        let path = dir.join("sine.wav");
        let samples: Vec<i16> = (0..44_100 * secs)
            .map(|i| {
                let t = i as f32 / 44_100.0;
                ((2.0 * std::f32::consts::PI * 440.0 * t).sin() * 16_000.0) as i16
            })
            .collect();
        write_wav(&path, 44_100, 1, &samples);
        path
    }

    fn decode_all(decoder: &mut Decoder) -> Vec<f32> {
        let mut all = Vec::new();
        while let Some(chunk) = decoder.next_chunk().expect("decode") {
            assert_eq!((chunk.rate, chunk.channels), (44_100, 1));
            all.extend(chunk.samples);
        }
        all
    }

    #[test]
    fn reads_wav_duration_and_samples() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sine_wav(dir.path(), 3);
        let mut decoder = Decoder::open(&path).expect("open");
        assert_eq!(decoder.duration(), Some(Duration::from_secs(3)));
        let samples = decode_all(&mut decoder);
        assert_eq!(samples.len(), 3 * 44_100);
        let expected =
            ((2.0 * std::f32::consts::PI * 440.0 * 100.0 / 44_100.0).sin() * 16_000.0) as i16;
        assert!((samples[100] * 32_768.0 - f32::from(expected)).abs() < 1.0);
    }

    #[test]
    fn seek_is_sample_accurate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sine_wav(dir.path(), 3);
        let mut full = Decoder::open(&path).expect("open");
        let all = decode_all(&mut full);
        let mut decoder = Decoder::open(&path).expect("open");
        let target = Duration::from_millis(1_234);
        assert_eq!(decoder.seek(target).expect("seek"), target);
        let first = decoder.next_chunk().expect("decode").expect("chunk");
        assert_eq!(first.start, target);
        let mut rest = first.samples;
        rest.extend(decode_all(&mut decoder));
        let skipped = (1.234f64 * 44_100.0).round() as usize;
        assert_eq!(rest.len(), all.len() - skipped);
        assert_eq!(rest[..64], all[skipped..skipped + 64]);
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Decoder::open(Path::new("/nonexistent/file.mp3")).is_err());
    }
}
