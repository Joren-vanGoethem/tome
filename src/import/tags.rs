//! Tag mapping: lofty tag values ⇒ book name, author, reader, disc,
//! track number and title, with fallbacks.

use std::path::Path;

use lofty::file::FileType;
use lofty::prelude::{Accessor, ItemKey};
use lofty::tag::Tag;

/// Shown when no author / reader tag exists.
pub const UNKNOWN: &str = crate::model::UNKNOWN_PERSON;
const NAME_JOINER: &str = "; ";

/// Tag values as read, before any fallback.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawTags {
    /// Ogg container (Vorbis, Opus, Speex): author = artist, reader = performer.
    pub ogg: bool,
    pub album: Option<String>,
    pub artists: Vec<String>,
    pub composers: Vec<String>,
    pub performers: Vec<String>,
    pub title: Option<String>,
    pub disc: Option<u32>,
    pub track: Option<u32>,
}

/// Tag values after the fallbacks.
#[derive(Debug, Clone, PartialEq)]
pub struct MappedTags {
    pub book_name: String,
    pub author: String,
    pub reader: String,
    pub disc: u32,
    pub track_number: u32,
    pub title: String,
}

pub fn raw_tags(tag: Option<&Tag>, file_type: FileType) -> RawTags {
    let ogg = matches!(
        file_type,
        FileType::Vorbis | FileType::Opus | FileType::Speex
    );
    let Some(tag) = tag else {
        return RawTags {
            ogg,
            ..RawTags::default()
        };
    };
    let strings = |key: ItemKey| tag.get_strings(key).map(str::to_string).collect();
    RawTags {
        ogg,
        album: tag.album().map(|a| a.into_owned()),
        artists: strings(ItemKey::TrackArtist),
        composers: strings(ItemKey::Composer),
        performers: strings(ItemKey::Performer),
        title: tag.title().map(|t| t.into_owned()),
        disc: tag.disk(),
        track: tag.track(),
    }
}

pub fn map_tags(raw: &RawTags, path: &Path) -> MappedTags {
    let (authors, readers) = if raw.ogg {
        (&raw.artists, &raw.performers)
    } else {
        (&raw.composers, &raw.artists)
    };
    MappedTags {
        book_name: non_empty(raw.album.as_deref()).unwrap_or_else(|| folder_name(path)),
        author: join_names(authors),
        reader: join_names(readers),
        disc: raw.disc.filter(|disc| *disc > 0).unwrap_or(1),
        track_number: raw.track.unwrap_or(0),
        title: non_empty(raw.title.as_deref()).unwrap_or_else(|| file_stem(path)),
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn join_names(values: &[String]) -> String {
    let names: Vec<&str> = values
        .iter()
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .collect();
    if names.is_empty() {
        return UNKNOWN.to_string();
    }
    names.join(NAME_JOINER)
}

fn folder_name(path: &Path) -> String {
    let folder = path.parent().and_then(Path::file_name);
    folder
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    fn sample(ogg: bool) -> RawTags {
        RawTags {
            ogg,
            album: Some(" The Book ".into()),
            artists: strings(&["string 0", " string 1 "]),
            composers: strings(&["Composer"]),
            performers: strings(&["Performer"]),
            title: Some("Chapter One".into()),
            disc: Some(2),
            track: Some(7),
        }
    }

    #[test]
    fn non_ogg_maps_composer_to_author_and_artist_to_reader() {
        let mapped = map_tags(&sample(false), Path::new("/lib/x/a.mp3"));
        assert_eq!(mapped.book_name, "The Book");
        assert_eq!(mapped.author, "Composer");
        assert_eq!(mapped.reader, "string 0; string 1");
        assert_eq!((mapped.disc, mapped.track_number), (2, 7));
        assert_eq!(mapped.title, "Chapter One");
    }

    #[test]
    fn ogg_maps_artist_to_author_and_performer_to_reader() {
        let mapped = map_tags(&sample(true), Path::new("/lib/x/a.ogg"));
        assert_eq!(mapped.author, "string 0; string 1");
        assert_eq!(mapped.reader, "Performer");
    }

    #[test]
    fn missing_tags_fall_back() {
        let mapped = map_tags(
            &RawTags::default(),
            Path::new("/abc/def hij/a nice file.mp3"),
        );
        assert_eq!(mapped.book_name, "def hij");
        assert_eq!(mapped.title, "a nice file");
        assert_eq!(
            (mapped.author.as_str(), mapped.reader.as_str()),
            (UNKNOWN, UNKNOWN)
        );
        assert_eq!((mapped.disc, mapped.track_number), (1, 0));
    }

    #[test]
    fn lofty_tag_is_read() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        tag.set_album("Album".into());
        tag.insert_text(ItemKey::TrackArtist, "Artist".into());
        let raw = raw_tags(Some(&tag), FileType::Opus);
        assert!(raw.ogg);
        assert_eq!(raw.album.as_deref(), Some("Album"));
        assert_eq!(raw.artists, ["Artist"]);
        assert!(!raw_tags(None, FileType::Flac).ogg);
    }
}
