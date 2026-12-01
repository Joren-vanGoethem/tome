//! In-app folder and file browser, used where no desktop portal exists
//! (Android) or when `TOME_BUILTIN_PICKER` is set. It walks the file system
//! directly, so it shows exactly what Tome itself is allowed to read.

use eframe::egui;

use std::fs;
use std::path::{Path, PathBuf};

use egui::{Id, RichText, ScrollArea, Ui};

use crate::import::AUDIO_EXTENSIONS;
use crate::paths;
use crate::system;

use super::actions::PickPurpose;
use super::strings as s;
use super::theme;
use super::widgets;

const MAX_WIDTH: f32 = 480.0;
const ROW_HEIGHT: f32 = 40.0;

/// What the user did with the browser this frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Open,
    Picked(PathBuf),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

pub struct FolderBrowser {
    pub purpose: PickPurpose,
    dir: PathBuf,
    entries: Vec<Entry>,
    error: Option<String>,
    /// Last seen storage permission; a change re-reads the folder.
    had_access: bool,
}

/// Whether pickers use this browser instead of the desktop portal.
pub fn is_builtin() -> bool {
    cfg!(target_os = "android") || std::env::var_os("TOME_BUILTIN_PICKER").is_some()
}

fn start_dir() -> PathBuf {
    paths::default_library_dir()
        .filter(|dir| dir.is_dir())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn wants_files(purpose: &PickPurpose) -> bool {
    matches!(purpose, PickPurpose::Locate { .. })
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext.as_str()))
}

/// Visible subfolders (and audio files when `files`), folders first.
fn list(dir: &Path, files: bool) -> std::io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let is_dir = path.is_dir();
            let shown = !name.starts_with('.') && (is_dir || (files && is_audio(&path)));
            shown.then_some(Entry { name, path, is_dir })
        })
        .collect();
    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
    Ok(entries)
}

impl FolderBrowser {
    pub fn new(purpose: PickPurpose) -> Self {
        let mut browser = Self {
            purpose,
            dir: PathBuf::new(),
            entries: Vec::new(),
            error: None,
            had_access: system::has_full_storage_access(),
        };
        browser.open(start_dir());
        browser
    }

    fn open(&mut self, dir: PathBuf) {
        match list(&dir, wants_files(&self.purpose)) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(err) => {
                self.entries.clear();
                self.error = Some(format!("{}: {err}", s::CANNOT_OPEN_FOLDER));
            }
        }
        self.dir = dir;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Outcome {
        let access = system::has_full_storage_access();
        if access != self.had_access {
            self.had_access = access;
            self.refresh();
        }
        let width = MAX_WIDTH.min(ctx.content_rect().width() - 32.0);
        let height = ctx.content_rect().height() * 0.6;
        let modal = egui::Modal::new(Id::unique("tome-folder-browser")).show(ctx, |ui| {
            ui.set_width(width);
            self.header(ui);
            ui.separator();
            let clicked = self.rows(ui, height);
            ui.separator();
            self.access_hint(ui);
            clicked.unwrap_or_else(|| self.buttons(ui))
        });
        if modal.should_close() {
            return Outcome::Cancelled;
        }
        modal.inner
    }

    fn header(&mut self, ui: &mut Ui) {
        let title = if wants_files(&self.purpose) {
            s::CHOOSE_FILE
        } else {
            s::CHOOSE_FOLDER
        };
        ui.heading(title);
        ui.horizontal(|ui| {
            let parent = self.dir.parent().map(Path::to_path_buf);
            if ui
                .add_enabled(parent.is_some(), egui::Button::new(s::FOLDER_UP))
                .clicked()
                && let Some(parent) = parent
            {
                self.open(parent);
            }
            ui.label(RichText::new(self.dir.display().to_string()).monospace());
        });
    }

    /// The listing; returns `Picked` when a file was chosen.
    fn rows(&mut self, ui: &mut Ui, height: f32) -> Option<Outcome> {
        let muted = theme::palette_of(ui).muted;
        if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(muted));
        }
        let mut target = None;
        ScrollArea::vertical().max_height(height).show(ui, |ui| {
            if self.entries.is_empty() && self.error.is_none() {
                ui.label(RichText::new(s::FOLDER_EMPTY).color(muted));
            }
            for entry in &self.entries {
                let label = if entry.is_dir {
                    format!("{}/", entry.name)
                } else {
                    entry.name.clone()
                };
                let row = egui::Button::new(label)
                    .frame(false)
                    .min_size(egui::vec2(ui.available_width(), ROW_HEIGHT));
                if ui.add(row).clicked() {
                    target = Some(entry.clone());
                }
            }
        });
        let entry = target?;
        if entry.is_dir {
            self.open(entry.path);
            return None;
        }
        Some(Outcome::Picked(entry.path))
    }

    fn access_hint(&self, ui: &mut Ui) {
        if system::has_full_storage_access() {
            return;
        }
        ui.label(RichText::new(s::STORAGE_ACCESS_HINT).color(theme::palette_of(ui).muted));
        if ui.button(s::STORAGE_ACCESS_GRANT).clicked() {
            system::request_full_storage_access();
        }
    }

    fn buttons(&mut self, ui: &mut Ui) -> Outcome {
        if wants_files(&self.purpose) {
            return match widgets::dialog_buttons(ui, &[s::CANCEL]) {
                Some(_) => Outcome::Cancelled,
                None => Outcome::Open,
            };
        }
        match widgets::dialog_buttons(ui, &[s::CANCEL, s::USE_FOLDER]) {
            Some(0) => Outcome::Cancelled,
            Some(_) => Outcome::Picked(self.dir.clone()),
            None => Outcome::Open,
        }
    }

    /// Re-reads the folder, e.g. after storage access was granted.
    fn refresh(&mut self) {
        self.open(self.dir.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_folders_first_and_hides_dotfiles() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("b-folder")).unwrap();
        fs::create_dir(dir.path().join(".hidden")).unwrap();
        fs::write(dir.path().join("a.mp3"), b"").unwrap();
        fs::write(dir.path().join("notes.txt"), b"").unwrap();
        let names = |files| -> Vec<String> {
            list(dir.path(), files)
                .unwrap()
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names(false), ["b-folder"]);
        assert_eq!(names(true), ["b-folder", "a.mp3"]);
    }
}
