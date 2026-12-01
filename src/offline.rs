//! Offline cache: copies a book's files from an external storage to
//! `paths::offline_dir()/<uuid>` and picks the copy for playback. Builds on
//! the `Database` offline-entry rows.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use crossbeam_channel::{Receiver, Sender};

use crate::db::{Database, OfflineEntry};
use crate::import::{copy_error_message, spawn_worker};
use crate::model::{Book, BookId, Chapter, StorageId};
use crate::network;

const INCOMPLETE: &str = "Some files of this book could not be copied";
const CANCELLED: &str = "Copy cancelled";

#[derive(Debug, Clone, PartialEq)]
pub enum OfflineEvent {
    /// "Copying <book>" with 0.0..=1.0 progress.
    Progress {
        book: BookId,
        fraction: f32,
    },
    /// The book is fully copied and marked downloaded.
    Finished(BookId),
    Failed {
        book: BookId,
        message: String,
    },
}

/// On: marks the book offline, creates entries and copies the files
/// on a thread (own DB connection to `db_path`). Dropping the receiver
/// cancels the copy after the current file.
pub fn spawn_make_offline(
    db_path: PathBuf,
    offline_dir: PathBuf,
    book: BookId,
) -> Receiver<OfflineEvent> {
    let failed = move |message| OfflineEvent::Failed { book, message };
    spawn_worker("tome-offline", failed, move |events| {
        let event = match make_offline(&db_path, &offline_dir, book, events) {
            Ok(()) => OfflineEvent::Finished(book),
            Err(e) => OfflineEvent::Failed {
                book,
                message: format!("{e:#}"),
            },
        };
        let _ = events.send(event);
    })
}

/// Copies every entry not yet copied whose source exists, then sets
/// `downloaded` = every file has a copied entry (intended semantics).
fn make_offline(
    db_path: &Path,
    dir: &Path,
    book: BookId,
    events: &Sender<OfflineEvent>,
) -> Result<()> {
    let db = Database::open(db_path)?;
    db.set_book_offline(book, true)?;
    fs::create_dir_all(dir)?;
    let pending: Vec<OfflineEntry> = db
        .create_offline_entries(book)?
        .into_iter()
        .filter(|e| !e.copied)
        .collect();
    for (done, entry) in pending.iter().enumerate() {
        copy_entry(&db, dir, entry)?;
        let fraction = (done + 1) as f32 / pending.len() as f32;
        if events
            .send(OfflineEvent::Progress { book, fraction })
            .is_err()
        {
            bail!(CANCELLED);
        }
    }
    let downloaded = db.book_fully_copied(book)?;
    db.set_book_downloaded(book, downloaded)?;
    if !downloaded {
        bail!(INCOMPLETE);
    }
    Ok(())
}

fn copy_entry(db: &Database, dir: &Path, entry: &OfflineEntry) -> Result<()> {
    if network::is_remote(&entry.original_path) {
        let url = entry.original_path.to_str().unwrap_or_default();
        network::client::download(url, &dir.join(&entry.cached_file), |_, _| {})?;
        return db.mark_offline_copied(entry.file_id, true);
    }
    if !entry.original_path.exists() {
        log::info!("offline: source missing: {}", entry.original_path.display());
        return Ok(());
    }
    fs::copy(&entry.original_path, dir.join(&entry.cached_file))
        .map_err(|e| anyhow!(copy_error_message(&e)))?;
    db.mark_offline_copied(entry.file_id, true)
}

/// Off: deletes cached files and rows, clears offline/downloaded.
pub fn remove_offline(db: &Database, offline_dir: &Path, book: BookId) -> Result<()> {
    let entries = db.delete_offline_entries(book)?;
    delete_cached_files(offline_dir, &entries);
    db.set_book_offline(book, false)?;
    db.set_book_downloaded(book, false)
}

/// With the cached copies: removes the storage (refused for the
/// default one) and deletes the offline files of its books.
pub fn remove_storage(db: &Database, offline_dir: &Path, id: StorageId) -> Result<()> {
    let storages = db.storages()?;
    let Some(storage) = storages.iter().find(|s| s.id == id) else {
        bail!("unknown storage {id}");
    };
    let entries = db.offline_entries_under(&storage.path)?;
    db.remove_storage(id)?;
    delete_cached_files(offline_dir, &entries);
    Ok(())
}

fn delete_cached_files(offline_dir: &Path, entries: &[OfflineEntry]) {
    for entry in entries {
        let path = offline_dir.join(&entry.cached_file);
        if let Err(e) = fs::remove_file(&path)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("cannot delete {}: {e}", path.display());
        }
    }
}

/// The cached copy when the book is offline+downloaded and the copy
/// exists, otherwise the chapter's original path.
pub fn playback_path(db: &Database, offline_dir: &Path, book: &Book, chapter: &Chapter) -> PathBuf {
    if !(book.offline && book.downloaded) {
        return chapter.path.clone();
    }
    let entry = db
        .offline_entry_for_file(chapter.file_id)
        .map_err(|e| log::warn!("offline lookup failed: {e:#}"))
        .ok()
        .flatten();
    let cached = entry
        .filter(|e| e.copied)
        .map(|e| offline_dir.join(e.cached_file));
    cached
        .filter(|path| path.exists())
        .unwrap_or_else(|| chapter.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImportedChapter, ImportedFile};
    use std::time::Duration;

    fn import(db: &Database, path: &Path) -> BookId {
        db.import_file(&ImportedFile {
            path: path.to_path_buf(),
            modified: 1,
            book_name: "B".into(),
            author: "A".into(),
            reader: "R".into(),
            disc: 1,
            cover: None,
            chapters: vec![ImportedChapter {
                name: "a".into(),
                number: 1,
                start: Duration::ZERO,
                length: Duration::from_secs(1),
            }],
        })
        .unwrap()
    }

    fn last_event(events: Receiver<OfflineEvent>) -> OfflineEvent {
        events.iter().last().unwrap()
    }

    #[test]
    fn copies_book_and_plays_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let (db_path, cache) = (dir.path().join("tome.db"), dir.path().join("offline"));
        let source = dir.path().join("ext/a.mp3");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, b"audio").unwrap();
        let db = Database::open(&db_path).unwrap();
        let id = import(&db, &source);

        let events = spawn_make_offline(db_path.clone(), cache.clone(), id);
        assert_eq!(last_event(events), OfflineEvent::Finished(id));
        let book = db.book(id).unwrap().unwrap();
        assert!(book.offline && book.downloaded);
        let path = playback_path(&db, &cache, &book, &book.chapters[0]);
        assert!(path.starts_with(&cache));
        assert_eq!(fs::read(&path).unwrap(), b"audio");

        remove_offline(&db, &cache, id).unwrap();
        assert!(!path.exists());
        let book = db.book(id).unwrap().unwrap();
        assert!(!book.offline && !book.downloaded);
        assert_eq!(playback_path(&db, &cache, &book, &book.chapters[0]), source);
    }

    #[test]
    fn missing_sources_leave_the_book_not_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("tome.db");
        let db = Database::open(&db_path).unwrap();
        let id = import(&db, &dir.path().join("gone.mp3"));
        let events = spawn_make_offline(db_path, dir.path().join("offline"), id);
        assert!(matches!(last_event(events), OfflineEvent::Failed { .. }));
        assert!(!db.book(id).unwrap().unwrap().downloaded);
    }

    #[test]
    fn removing_a_storage_deletes_its_cached_files() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open_in_memory().unwrap();
        db.add_storage(Path::new("/home/lib"), false).unwrap();
        let ext = db.add_storage(Path::new("/media/ext"), true).unwrap();
        let id = import(&db, Path::new("/media/ext/a.mp3"));
        let entry = db.create_offline_entries(id).unwrap().remove(0);
        let cached = dir.path().join(&entry.cached_file);
        fs::write(&cached, b"x").unwrap();
        remove_storage(&db, dir.path(), ext).unwrap();
        assert!(!cached.exists());
        assert!(db.books().unwrap().is_empty());
    }
}
