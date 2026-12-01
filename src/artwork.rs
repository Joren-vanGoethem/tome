//! Cover art: embedded or folder `cover.*` images, resized
//! to square-fitting PNGs in `paths::artwork_dir()/<book-id>/`.
//!
//! The file name is `<source-hash>-<px>.png`: when a cover changes, its
//! PNG gets a new path (and older PNGs of the book are removed), so callers
//! that cache by path never show a stale cover.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat};

use crate::db::Database;
use crate::model::{Book, BookId};

/// Folder images; the stem "cover" matches case-insensitively
///
const COVER_STEM: &str = "cover";
const COVER_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "gif"];
const PNG_EXTENSION: &str = "png";
const TEMP_EXTENSION: &str = "tmp";

pub struct ArtworkCache {
    dir: PathBuf,
}

impl ArtworkCache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Path of a PNG fitting `px`×`px` for the book, created on demand.
    /// `None` when the book has no cover anywhere.
    pub fn cover_png(
        &self,
        db: &Database,
        book: &Book,
        px: u32,
        prefer_external: bool,
    ) -> Option<PathBuf> {
        let bytes = cover_bytes(db, book, prefer_external)?;
        self.png_for(book.id, &bytes, px.max(1))
    }

    /// Wipes the cache (scan start, prefer-external-cover toggle).
    pub fn clear(&self) {
        if let Err(e) = fs::remove_dir_all(&self.dir)
            && e.kind() != io::ErrorKind::NotFound
        {
            log::warn!("cannot clear {}: {e}", self.dir.display());
        }
        if let Err(e) = fs::create_dir_all(&self.dir) {
            log::warn!("cannot create {}: {e}", self.dir.display());
        }
    }

    /// The cached PNG for these source bytes, written when missing or
    /// broken. `None` when the bytes are not a decodable image.
    fn png_for(&self, book: BookId, bytes: &[u8], px: u32) -> Option<PathBuf> {
        let hash = source_hash(bytes);
        let book_dir = self.dir.join(book.to_string());
        let path = book_dir.join(format!("{hash}-{px}.{PNG_EXTENSION}"));
        if usable_png(&path) {
            return Some(path);
        }
        let image = image::load_from_memory(bytes)
            .map_err(|e| log::info!("undecodable cover of book {book}: {e}"))
            .ok()?;
        if let Err(e) = write_png(&image, px, &path) {
            log::warn!("cannot write {}: {e}", path.display());
            return None;
        }
        remove_stale(&book_dir, &hash);
        Some(path)
    }
}

/// The book's original cover image: embedded or from its folder, in the
/// preferred order. Also what a share server sends to its clients.
pub fn cover_bytes(db: &Database, book: &Book, prefer_external: bool) -> Option<Vec<u8>> {
    let embedded = || {
        db.book_cover(book.id)
            .map_err(|e| log::warn!("cover: {e:#}"))
            .ok()
            .flatten()
    };
    let folder = || folder_cover(book);
    let mut sources: [&dyn Fn() -> Option<Vec<u8>>; 2] = [&embedded, &folder];
    if prefer_external {
        sources.reverse();
    }
    sources.iter().find_map(|load| load())
}

fn source_hash(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// An existing file whose header decodes; broken files are deleted.
fn usable_png(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    if image::image_dimensions(path).is_ok() {
        return true;
    }
    if let Err(e) = fs::remove_file(path) {
        log::warn!("cannot delete broken {}: {e}", path.display());
    }
    false
}

/// Lanczos3 fit into `px`×`px` (never enlarged, like PIL's thumbnail),
/// written atomically via a temporary file.
fn write_png(image: &DynamicImage, px: u32, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let fitted = if image.width() > px || image.height() > px {
        image.resize(px, px, FilterType::Lanczos3)
    } else {
        image.clone()
    };
    let temp = path.with_extension(TEMP_EXTENSION);
    fitted
        .save_with_format(&temp, ImageFormat::Png)
        .map_err(io::Error::other)?;
    fs::rename(&temp, path)
}

/// Removes PNGs of the book made from other (older) cover sources.
fn remove_stale(book_dir: &Path, hash: &str) {
    let Ok(entries) = fs::read_dir(book_dir) else {
        return;
    };
    let prefix = format!("{hash}-");
    entries
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with(&prefix))
        .for_each(|entry| {
            let _ = fs::remove_file(entry.path());
        });
}

/// `cover.{jpg,jpeg,png,gif}` next to the first chapter's file.
fn folder_cover(book: &Book) -> Option<Vec<u8>> {
    let folder = book.chapters.first()?.path.parent()?;
    let mut candidates: Vec<PathBuf> = fs::read_dir(folder)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_cover_file(path))
        .collect();
    candidates.sort();
    candidates.into_iter().find_map(|path| fs::read(path).ok())
}

fn is_cover_file(path: &Path) -> bool {
    let stem_matches = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.eq_ignore_ascii_case(COVER_STEM));
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase);
    stem_matches
        && extension.is_some_and(|ext| COVER_EXTENSIONS.contains(&ext.as_str()))
        && path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImportedChapter, ImportedFile};
    use image::RgbImage;
    use std::time::Duration;

    fn png_bytes(width: u32, height: u32, shade: u8) -> Vec<u8> {
        let image =
            DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, image::Rgb([shade; 3])));
        let mut out = io::Cursor::new(Vec::new());
        image.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn setup(dir: &Path, cover: Option<Vec<u8>>) -> (Database, Book) {
        let db = Database::open_in_memory().unwrap();
        let file = ImportedFile {
            path: dir.join("book/a.mp3"),
            modified: 1,
            book_name: "B".into(),
            author: "A".into(),
            reader: "R".into(),
            disc: 1,
            cover,
            chapters: vec![ImportedChapter {
                name: "a".into(),
                number: 1,
                start: Duration::ZERO,
                length: Duration::from_secs(1),
            }],
        };
        let id = db.import_file(&file).unwrap();
        fs::create_dir_all(dir.join("book")).unwrap();
        let book = db.book(id).unwrap().unwrap();
        (db, book)
    }

    #[test]
    fn embedded_cover_is_resized_and_reused() {
        let dir = tempfile::tempdir().unwrap();
        let (db, book) = setup(dir.path(), Some(png_bytes(400, 200, 10)));
        let cache = ArtworkCache::new(dir.path().join("cache"));
        let path = cache.cover_png(&db, &book, 100, false).unwrap();
        assert_eq!(image::image_dimensions(&path).unwrap(), (100, 50));
        assert_eq!(cache.cover_png(&db, &book, 100, false).unwrap(), path);

        fs::write(&path, b"broken").unwrap();
        let again = cache.cover_png(&db, &book, 100, false).unwrap();
        assert_eq!(image::image_dimensions(&again).unwrap(), (100, 50));

        cache.clear();
        assert!(!path.exists());
    }

    #[test]
    fn folder_cover_order_follows_preference() {
        let dir = tempfile::tempdir().unwrap();
        let (db, book) = setup(dir.path(), Some(png_bytes(20, 20, 10)));
        fs::write(dir.path().join("book/Cover.PNG"), png_bytes(30, 30, 200)).unwrap();
        let cache = ArtworkCache::new(dir.path().join("cache"));
        let embedded = cache.cover_png(&db, &book, 64, false).unwrap();
        let external = cache.cover_png(&db, &book, 64, true).unwrap();
        assert_ne!(embedded, external);
        assert_eq!(image::image_dimensions(&external).unwrap(), (30, 30));
    }

    #[test]
    fn no_cover_anywhere_yields_none() {
        let dir = tempfile::tempdir().unwrap();
        let (db, book) = setup(dir.path(), None);
        fs::write(dir.path().join("book/cover.txt"), b"x").unwrap();
        let cache = ArtworkCache::new(dir.path().join("cache"));
        assert_eq!(cache.cover_png(&db, &book, 64, true), None);
    }
}
