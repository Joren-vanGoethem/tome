//! XDG directories. Every getter creates its directory on first use.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};

const APP_DIR: &str = "tome";

fn ensure(base: Option<PathBuf>, parts: &[&str]) -> Result<PathBuf> {
    let mut dir = base.context("cannot resolve the XDG base directory")?;
    dir.push(APP_DIR);
    dir.extend(parts);
    fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    Ok(dir)
}

/// `$XDG_DATA_HOME/tome`
pub fn data_dir() -> Result<PathBuf> {
    ensure(dirs::data_dir(), &[])
}

pub fn database_file() -> Result<PathBuf> {
    Ok(data_dir()?.join("tome.db"))
}

/// `$XDG_CONFIG_HOME/tome/settings.json`
pub fn settings_file() -> Result<PathBuf> {
    Ok(ensure(dirs::config_dir(), &[])?.join("settings.json"))
}

/// `$XDG_CACHE_HOME/tome/artwork`
pub fn artwork_dir() -> Result<PathBuf> {
    ensure(dirs::cache_dir(), &["artwork"])
}

/// `$XDG_CACHE_HOME/tome/offline`
pub fn offline_dir() -> Result<PathBuf> {
    ensure(dirs::cache_dir(), &["offline"])
}

/// `~/Audiobooks`, the suggested default library. Not created here.
pub fn default_library_dir() -> Option<PathBuf> {
    dirs::home_dir().map(|home| home.join("Audiobooks"))
}
