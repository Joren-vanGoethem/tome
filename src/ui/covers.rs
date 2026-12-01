//! Lazily loaded cover textures, keyed by (book id, physical px). Loading is
//! rate-limited per frame so a large library does not stall the UI.

use eframe::egui;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::artwork::ArtworkCache;
use crate::db::Database;
use crate::model::{Book, BookId};

/// Covers decoded per frame at most; the rest wait for the next frame.
const LOADS_PER_FRAME: u32 = 3;

type Key = (BookId, u32);

pub struct Covers {
    artwork: ArtworkCache,
    db: Rc<Database>,
    prefer_external: bool,
    textures: HashMap<Key, Option<TextureHandle>>,
    paths: HashMap<Key, Option<PathBuf>>,
    budget: u32,
    starved: bool,
}

fn decode_png(path: &Path) -> Option<ColorImage> {
    let image = image::open(path)
        .map_err(|err| log::debug!("cannot decode cover {}: {err}", path.display()))
        .ok()?
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

impl Covers {
    pub fn new(artwork: ArtworkCache, db: Rc<Database>, prefer_external: bool) -> Self {
        Covers {
            artwork,
            db,
            prefer_external,
            textures: HashMap::new(),
            paths: HashMap::new(),
            budget: LOADS_PER_FRAME,
            starved: false,
        }
    }

    /// Resets the per-frame decode budget.
    pub fn begin_frame(&mut self) {
        self.budget = LOADS_PER_FRAME;
        self.starved = false;
    }

    /// True when some covers were postponed and another frame is needed.
    pub fn wants_repaint(&self) -> bool {
        self.starved
    }

    /// Path of the cached PNG for `px` logical pixels (memoised).
    pub fn path(&mut self, book: &Book, px: u32) -> Option<PathBuf> {
        let key = (book.id, px);
        if let Some(path) = self.paths.get(&key) {
            return path.clone();
        }
        let path = self
            .artwork
            .cover_png(&self.db, book, px, self.prefer_external);
        self.paths.insert(key, path.clone());
        path
    }

    /// Texture for a cover drawn at `px` logical pixels, `None` for the
    /// placeholder (no cover, or not loaded yet).
    pub fn texture(&mut self, ctx: &Context, book: &Book, px: u32) -> Option<TextureHandle> {
        let physical = (px as f32 * ctx.pixels_per_point()).round() as u32;
        let key = (book.id, physical);
        if let Some(texture) = self.textures.get(&key) {
            return texture.clone();
        }
        if self.budget == 0 {
            self.starved = true;
            return None;
        }
        self.budget -= 1;
        let texture = self.load(ctx, book, physical);
        self.textures.insert(key, texture.clone());
        texture
    }

    fn load(&mut self, ctx: &Context, book: &Book, physical: u32) -> Option<TextureHandle> {
        let path = self.path(book, physical)?;
        let image = decode_png(&path)?;
        let name = format!("cover-{}-{physical}", book.id);
        Some(ctx.load_texture(name, image, TextureOptions::LINEAR))
    }

    /// Drops decoded textures (after a scan: covers may have changed).
    pub fn invalidate(&mut self) {
        self.textures.clear();
        self.paths.clear();
    }

    /// Wipes the on-disk artwork cache too (scan start).
    pub fn clear_cache(&mut self) {
        self.artwork.clear();
        self.invalidate();
    }

    /// Toggling the preference clears the cache.
    pub fn set_prefer_external(&mut self, prefer_external: bool) {
        self.prefer_external = prefer_external;
        self.clear_cache();
    }
}
