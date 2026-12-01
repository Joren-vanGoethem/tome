//! The library as the views see it: books, storages and the file-existence
//! facts that need disk access. Rebuilt only after library changes, never
//! per frame.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Result;

use crate::db::Database;
use crate::model::{Book, BookId, ChapterId, Storage};

use super::library_filter::{offline_roots, unavailable_books};

#[derive(Debug, Default)]
pub struct Library {
    pub books: Vec<Book>,
    pub storages: Vec<Storage>,
    /// Chapters whose file does not exist ("File not Found" rows).
    pub missing: HashSet<ChapterId>,
    /// Books hidden by "Hide unavailable books".
    pub unavailable: HashSet<BookId>,
}

impl Library {
    pub fn load(db: &Database) -> Result<Self> {
        let books = db.books()?;
        let storages = db.storages()?;
        let exists = |path: &Path| crate::network::exists(path);
        let missing = books
            .iter()
            .flat_map(|b| b.chapters.iter())
            .filter(|c| !exists(&c.path))
            .map(|c| c.id)
            .collect();
        let roots = offline_roots(&storages, exists);
        let unavailable = unavailable_books(&books, &roots, exists);
        Ok(Library {
            books,
            storages,
            missing,
            unavailable,
        })
    }

    pub fn book(&self, id: BookId) -> Option<&Book> {
        self.books.iter().find(|b| b.id == id)
    }

    pub fn default_storage(&self) -> Option<&Storage> {
        self.storages.iter().find(|s| s.default)
    }

    /// Banner: some chapter file of the book is missing and no
    /// complete offline copy exists.
    pub fn has_missing_files(&self, book: &Book) -> bool {
        if book.offline && book.downloaded {
            return false;
        }
        book.chapters.iter().any(|c| self.missing.contains(&c.id))
    }
}
