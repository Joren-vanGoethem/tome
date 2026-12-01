//! Library import: walks storages, reads tags and chapters, writes
//! the database on a background thread.

mod bytes;
mod chapters;
mod copy;
mod id3;
mod mp4;
mod read;
mod scan;
mod tags;
mod worker;

use std::path::PathBuf;

use crossbeam_channel::Receiver;

pub(crate) use copy::copy_error_message;
pub(crate) use worker::spawn_worker;

/// Candidate extensions, compared lower-cased.
pub const AUDIO_EXTENSIONS: [&str; 8] = ["mp3", "ogg", "flac", "m4a", "m4b", "mp4", "wav", "opus"];

#[derive(Debug, Clone, PartialEq)]
pub struct ScanReport {
    /// Files written to the database by this scan.
    pub imported: Vec<PathBuf>,
    /// Candidates that could not be read, with a human-readable reason.
    pub failed: Vec<(PathBuf, String)>,
    /// Network storages that could not be synced, as messages.
    pub unreachable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScanEvent {
    /// 0.0..=1.0
    Progress(f32),
    Finished(ScanReport),
    /// The scan could not run at all (e.g. database unavailable).
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum CopyEvent {
    Progress(f32),
    /// Copy done; the caller starts a scan.
    Finished,
    /// Messages, e.g. "Cannot copy: Disk is full".
    Failed(String),
}

/// Scans `roots` (existing directories only) on a new thread,
/// opening its own connection to `db_path`. Dropping the receiver does not
/// stop the scan; it finishes writing the database.
pub fn spawn_scan(db_path: PathBuf, roots: Vec<PathBuf>) -> Receiver<ScanEvent> {
    spawn_worker("tome-scan", ScanEvent::Failed, move |events| {
        scan::run_scan(&db_path, &roots, events)
    })
}

/// Copies dropped files/folders into `destination` on a thread.
pub fn spawn_copy(sources: Vec<PathBuf>, destination: PathBuf) -> Receiver<CopyEvent> {
    spawn_worker("tome-copy", CopyEvent::Failed, move |events| {
        copy::run_copy(&sources, &destination, events)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::Duration;

    use super::read::read_file;
    use super::tags::UNKNOWN;
    use crate::db::Database;

    /// 16-bit mono PCM WAV of silence.
    fn write_wav(path: &Path, rate: u32, secs: u32) {
        let data_len = rate * secs * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.resize(bytes.len() + data_len as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn read_file_falls_back_to_folder_and_file_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("My Book");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Part One.WAV");
        write_wav(&path, 8000, 2);
        let file = read_file(&path).unwrap();
        assert_eq!(file.book_name, "My Book");
        assert_eq!(
            (file.author.as_str(), file.reader.as_str()),
            (UNKNOWN, UNKNOWN)
        );
        assert_eq!(file.chapters.len(), 1);
        assert_eq!(file.chapters[0].name, "Part One");
        assert_eq!(file.chapters[0].length, Duration::from_secs(2));
        assert_eq!(file.disc, 1);
    }

    #[test]
    fn scan_imports_valid_files_and_reports_failures() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("lib/Book");
        std::fs::create_dir_all(&library).unwrap();
        write_wav(&library.join("01.wav"), 8000, 1);
        write_wav(&library.join("02.wav"), 8000, 1);
        std::fs::write(library.join("broken.mp3"), b"definitely not audio").unwrap();
        std::fs::write(library.join("notes.txt"), b"ignored").unwrap();
        let db_path = dir.path().join("tome.db");
        let roots = vec![dir.path().join("lib"), dir.path().join("missing")];

        let report = scan_result(spawn_scan(db_path.clone(), roots.clone()));
        assert_eq!(report.imported.len(), 2);
        assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
        let books = Database::open(&db_path).unwrap().books().unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].chapters.len(), 2);

        let again = scan_result(spawn_scan(db_path, roots));
        assert!(again.imported.is_empty());
    }

    fn scan_result(events: Receiver<ScanEvent>) -> ScanReport {
        let mut last_progress = 0.0;
        for event in events.iter() {
            match event {
                ScanEvent::Progress(p) => {
                    assert!(p >= last_progress);
                    last_progress = p;
                }
                ScanEvent::Finished(report) => return report,
                ScanEvent::Failed(e) => panic!("scan failed: {e}"),
            }
        }
        panic!("scan ended without a result");
    }
}
