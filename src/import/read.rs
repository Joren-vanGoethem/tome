//! Reading one audio file.

use std::fs::File;
use std::io;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use anyhow::{Result, bail};
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::flac::FlacFile;
use lofty::ogg::tag::VorbisComments;
use lofty::ogg::{OpusFile, VorbisFile};

use super::chapters::{ChapterMark, chapters_from_marks, single_chapter, vorbis_marks};
use super::tags::{map_tags, raw_tags};
use super::{id3, mp4};
use crate::model::ImportedFile;

/// Human-readable reasons for the "could not be imported" list.
pub const REASON_NON_UTF8: &str = "Non-UTF-8 path";
pub const REASON_UNSUPPORTED: &str = "Unsupported format";
pub const REASON_NO_AUDIO: &str = "No audio track";
pub const REASON_NO_DURATION: &str = "Invalid audio file: no duration";
pub const REASON_CORRUPT: &str = "Corrupt file";

/// Reads one audio file's tags, chapters and cover.
pub fn read_file(path: &Path) -> Result<ImportedFile> {
    if path.to_str().is_none() {
        bail!(REASON_NON_UTF8);
    }
    let modified = mtime_secs(path)?;
    let tagged = match lofty::read_from_path(path) {
        Ok(tagged) => tagged,
        Err(e) if e.is_unknown_format() => bail!(REASON_UNSUPPORTED),
        Err(e) => bail!("{REASON_CORRUPT}: {e}"),
    };
    let duration = audio_duration(&tagged, path)?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let mapped = map_tags(&raw_tags(tag, tagged.file_type()), path);
    let chapters = match chapter_marks(path, tagged.file_type()) {
        Some(marks) => chapters_from_marks(marks, duration),
        None => single_chapter(mapped.title, mapped.track_number, duration),
    };
    Ok(ImportedFile {
        path: path.to_path_buf(),
        modified,
        book_name: mapped.book_name,
        author: mapped.author,
        reader: mapped.reader,
        disc: mapped.disc,
        cover: first_picture(&tagged),
        chapters,
    })
}

/// File mtime in unix seconds.
pub fn mtime_secs(path: &Path) -> io::Result<i64> {
    let modified = path.metadata()?.modified()?;
    let secs = modified
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    Ok(i64::try_from(secs).unwrap_or(i64::MAX))
}

/// Duration from lofty, else from symphonia; must be > 0 with an audio track.
fn audio_duration(tagged: &TaggedFile, path: &Path) -> Result<Duration> {
    let properties = tagged.properties();
    if properties.sample_rate().is_none() && properties.channels().is_none() {
        bail!(REASON_NO_AUDIO);
    }
    let duration = Some(properties.duration())
        .filter(|d| !d.is_zero())
        .or_else(|| probe_duration(path))
        .filter(|d| !d.is_zero());
    let Some(duration) = duration else {
        bail!(REASON_NO_DURATION);
    };
    Ok(duration)
}

/// Symphonia fallback for containers lofty reports no length for.
/// (Mirrors `audio::decoder::track_duration`, which is private to `audio`.)
fn probe_duration(path: &Path) -> Option<Duration> {
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let file = File::open(path).ok()?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .ok()?;
    let track = format.default_track(TrackType::Audio)?;
    let time = track.time_base?.calc_duration(track.duration?)?;
    Duration::try_from_secs_f64(time.as_secs_f64()).ok()
}

/// (Vorbis-comment chapters are also read from FLAC, an
/// not only Ogg).
fn chapter_marks(path: &Path, file_type: FileType) -> Option<Vec<ChapterMark>> {
    match file_type {
        FileType::Mp4 => mp4::read_chapters(path),
        FileType::Mpeg => id3::read_chapters(path),
        FileType::Vorbis | FileType::Opus | FileType::Flac => vorbis_chapters(path, file_type),
        _ => None,
    }
}

/// Lofty's generic tag drops unknown keys, so the comments are re-read
/// from the concrete file type (tags only).
fn vorbis_chapters(path: &Path, file_type: FileType) -> Option<Vec<ChapterMark>> {
    let mut file = File::open(path).ok()?;
    let options = ParseOptions::new()
        .read_properties(false)
        .read_cover_art(false);
    let pairs = match file_type {
        FileType::Vorbis => comment_pairs(
            VorbisFile::read_from(&mut file, options)
                .ok()?
                .vorbis_comments(),
        ),
        FileType::Opus => comment_pairs(
            OpusFile::read_from(&mut file, options)
                .ok()?
                .vorbis_comments(),
        ),
        _ => comment_pairs(
            FlacFile::read_from(&mut file, options)
                .ok()?
                .vorbis_comments()?,
        ),
    };
    vorbis_marks(
        pairs
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str())),
    )
}

fn comment_pairs(comments: &VorbisComments) -> Vec<(String, String)> {
    comments
        .items()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// First embedded picture, primary tag first.
fn first_picture(tagged: &TaggedFile) -> Option<Vec<u8>> {
    let primary = tagged.primary_tag().into_iter();
    primary
        .chain(tagged.tags())
        .find_map(|tag| tag.pictures().first())
        .map(|picture| picture.data().to_vec())
}
