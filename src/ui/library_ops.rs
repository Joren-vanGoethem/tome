//! Library-changing operations behind actions and picker results: scans,
//! drag-and-drop, storages, offline copies, relocating files.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::model::{BookId, ChapterId, StorageId};
use crate::offline;
use crate::paths;

use super::actions::PickPurpose;
use super::app::TomeApp;
use super::library_filter::looks_external;
use super::state::Dialog;
use super::strings as s;

/// A storage folder must be absolute and exist .
pub fn validate_folder(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() || !path.is_dir() {
        bail!("{} {}", s::NOT_A_FOLDER, path.display());
    }
    Ok(path.to_path_buf())
}

impl TomeApp {
    /// Every storage folder that exists right now.
    pub(super) fn start_scan(&mut self) {
        if self.jobs.is_scanning() {
            return;
        }
        let roots: Vec<PathBuf> = self
            .library
            .storages
            .iter()
            .map(|s| s.path.clone())
            .filter(|p| crate::network::is_remote(p) || p.is_dir())
            .collect();
        if roots.is_empty() {
            self.toast(s::NO_STORAGE_ONLINE);
            return;
        }
        self.covers.clear_cache();
        self.jobs.start_scan(self.db_path.clone(), roots);
    }

    /// Copy into the default storage, then scan.
    pub(super) fn drop_files(&mut self, paths: Vec<PathBuf>) {
        // Files can only be copied into a local folder.
        let default = self
            .library
            .default_storage()
            .filter(|s| !crate::network::is_remote(&s.path));
        let Some(default) = default else {
            self.toast(s::NO_DEFAULT_STORAGE);
            return;
        };
        let destination = default.path.clone();
        self.jobs.start_copy(paths, destination);
    }

    pub(super) fn on_picked(&mut self, purpose: PickPurpose, path: PathBuf) {
        match purpose {
            PickPurpose::WelcomeFolder { create_default } => {
                self.finish_welcome(create_default, Some(path))
            }
            PickPurpose::AddStorage => self.add_storage_folder(&path),
            PickPurpose::RebaseStorage(id) => {
                self.state.preferences.rebase = None;
                self.rebase_storage(id, &path);
            }
            PickPurpose::Locate { chapter, .. } => self.relocate(chapter, &path),
        }
    }

    fn try_add_storage(&self, path: &Path) -> Result<()> {
        let folder = validate_folder(path)?;
        // Picking the default folder on the welcome page adds it only once.
        if self.db.storages()?.iter().any(|s| s.path == folder) {
            return Ok(());
        }
        self.db.add_storage(&folder, looks_external(&folder))?;
        Ok(())
    }

    pub(super) fn add_storage_folder(&mut self, path: &Path) {
        let result = self.try_add_storage(path);
        let added = result.is_ok();
        self.report(result);
        self.reload_library();
        if added {
            self.start_scan();
        }
    }

    fn create_default_storage(&self) -> Result<()> {
        let dir = paths::default_library_dir().context("cannot resolve the home directory")?;
        fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        self.db.add_storage(&dir, false)?;
        Ok(())
    }

    /// The optional ~/Audiobooks becomes the default storage (it is
    /// added first); a chosen folder is added next.
    pub(super) fn finish_welcome(&mut self, create_default: bool, folder: Option<PathBuf>) {
        if create_default {
            let result = self.create_default_storage();
            self.report(result);
        }
        if let Some(folder) = folder {
            let result = self.try_add_storage(&folder);
            self.report(result);
        }
        self.reload_library();
        if self.library.storages.is_empty() {
            return;
        }
        self.settings.update(|s| s.first_launch = false);
        self.start_scan();
    }

    fn try_rebase(&self, id: StorageId, path: &Path) -> Result<()> {
        let folder = validate_folder(path)?;
        self.db.rebase_storage(id, &folder)
    }

    /// Re-point a storage; no rescan.
    pub(super) fn rebase_storage(&mut self, id: StorageId, path: &Path) {
        let result = self.try_rebase(id, path);
        self.after_change(result);
    }

    /// Removes a storage, including its offline-cache copies.
    pub(super) fn remove_storage(&mut self, id: StorageId) {
        let result = offline::remove_storage(&self.db, &self.offline_dir, id);
        self.after_change(result);
    }

    /// Re-points the chapter, then rescan.
    pub(super) fn relocate(&mut self, chapter: ChapterId, path: &Path) {
        if !path.is_file() {
            self.toast(format!("{}: {}", s::FILE_NOT_FOUND, path.display()));
            return;
        }
        self.state.dialog = None;
        let result = self.db.relocate_chapter(chapter, path);
        self.after_change(result);
        self.start_scan();
    }

    /// Toggle.
    pub(super) fn set_offline(&mut self, id: BookId, on: bool) {
        if !on {
            let result = offline::remove_offline(&self.db, &self.offline_dir, id);
            self.after_change(result);
            return;
        }
        let title = self
            .library
            .book(id)
            .map(|b| b.name.clone())
            .unwrap_or_default();
        self.jobs
            .start_offline(self.db_path.clone(), self.offline_dir.clone(), id, title);
        self.reload_library();
    }

    /// The folder of the first existing chapter file, otherwise the
    /// File-not-Found dialog for the first chapter.
    pub(super) fn open_in_files(&mut self, id: BookId) {
        let Some(book) = self.library.book(id) else {
            return;
        };
        let Some(folder) = book.first_existing_file().and_then(Path::parent) else {
            if let Some(first) = book.chapters.first() {
                let dialog = Dialog::FileNotFound {
                    chapter: first.id,
                    path: first.path.clone(),
                    typed: String::new(),
                };
                self.state.dialog = Some(dialog);
            }
            return;
        };
        match Command::new("xdg-open").arg(folder).spawn() {
            // Reap the child on a thread so it does not linger as a zombie.
            Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
            Err(err) => self.toast(format!("{} {err}", s::OPEN_FAILED)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_must_be_absolute_existing_directories() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(validate_folder(dir.path()).is_ok());
        assert!(validate_folder(Path::new("relative/dir")).is_err());
        assert!(validate_folder(&dir.path().join("missing")).is_err());
    }
}
