//! What a share server sends: `GET <share URL>/library` returns
//! [`RemoteLibrary`] as JSON, `GET <share URL>/cover/<book id>` the cover
//! image and `GET <share URL>/file/<file id>.<ext>` the audio file (with
//! HTTP range support). `POST <share URL>/progress` with a
//! [`RemoteProgress`] stores a client's progress when it is newer.

#[cfg(not(target_os = "android"))]
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::progress::RemoteProgress;
use crate::model::{ImportedChapter, ImportedFile};

/// Bumped when the JSON changes incompatibly.
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteLibrary {
    pub version: u32,
    /// The server's host name, shown to the user.
    pub name: String,
    pub files: Vec<RemoteFile>,
    /// Listening progress per book; servers before 0.3 send none.
    #[serde(default)]
    pub progress: Vec<RemoteProgress>,
}

/// One audio file and the chapters it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteFile {
    /// The server's file id.
    pub id: i64,
    /// Lower-case extension, used for the URL and the decoder hint.
    pub extension: String,
    /// The server's mtime, unix seconds; a change triggers a re-import.
    pub modified: i64,
    /// The server's book id, for the cover URL.
    pub book_id: i64,
    pub book: String,
    pub author: String,
    pub reader: String,
    pub disc: u32,
    pub chapters: Vec<RemoteChapter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteChapter {
    pub name: String,
    pub number: u32,
    pub start_ms: u64,
    pub length_ms: u64,
}

impl RemoteFile {
    /// Path of this file under the share URL `root`.
    pub fn path(&self, root: &str) -> String {
        format!("{root}/file/{}.{}", self.id, self.extension)
    }

    /// The import record for this file, as if Tome had read its tags.
    pub fn imported(&self, root: &str, cover: Option<Vec<u8>>) -> ImportedFile {
        ImportedFile {
            path: self.path(root).into(),
            modified: self.modified,
            book_name: self.book.clone(),
            author: self.author.clone(),
            reader: self.reader.clone(),
            disc: self.disc,
            cover,
            chapters: self.chapters.iter().map(RemoteChapter::imported).collect(),
        }
    }
}

impl RemoteChapter {
    fn imported(&self) -> ImportedChapter {
        ImportedChapter {
            name: self.name.clone(),
            number: self.number,
            start: Duration::from_millis(self.start_ms),
            length: Duration::from_millis(self.length_ms),
        }
    }
}

/// Lower-case extension of a server-side path, `bin` when it has none.
#[cfg(not(target_os = "android"))]
pub fn extension_of(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map_or_else(|| "bin".to_string(), str::to_lowercase)
}

/// Parses the `<id>.<ext>` in a file URL.
pub fn parse_file_id(segment: &str) -> Option<i64> {
    segment.split('.').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> RemoteFile {
        RemoteFile {
            id: 12,
            extension: "m4b".into(),
            modified: 100,
            book_id: 3,
            book: "Book".into(),
            author: "A".into(),
            reader: "R".into(),
            disc: 1,
            chapters: vec![RemoteChapter {
                name: "One".into(),
                number: 1,
                start_ms: 1500,
                length_ms: 60_000,
            }],
        }
    }

    #[test]
    fn remote_files_import_under_the_share_url() {
        let imported = file().imported("http://h:7878/k/KEY", None);
        assert_eq!(
            imported.path.to_str(),
            Some("http://h:7878/k/KEY/file/12.m4b")
        );
        assert_eq!(imported.chapters[0].start, Duration::from_millis(1500));
        assert_eq!(imported.book_name, "Book");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn file_ids_parse_from_url_segments() {
        assert_eq!(parse_file_id("12.m4b"), Some(12));
        assert_eq!(parse_file_id("7"), Some(7));
        assert_eq!(parse_file_id("x.mp3"), None);
        assert_eq!(extension_of(Path::new("/a/B.MP3")), "mp3");
    }
}
