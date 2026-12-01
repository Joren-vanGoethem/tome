//! The scan worker: discovery, change detection, parallel
//! tag reading and a single database writer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use anyhow::Result;
use crossbeam_channel::{Sender, bounded};
use walkdir::WalkDir;

use super::read::{mtime_secs, read_file};
use super::{AUDIO_EXTENSIONS, ScanEvent, ScanReport};
use crate::db::Database;
use crate::model::ImportedFile;
use crate::network;

/// Progress steps: started, discovered, then 0.05 + 0.9 · done.
const PROGRESS_STARTED: f32 = 0.025;
const PROGRESS_DISCOVERED: f32 = 0.05;
const PROGRESS_IMPORT_SPAN: f32 = 0.9;
const MAX_READERS: usize = 4;

type ReadResult = (PathBuf, Result<ImportedFile>);

pub fn run_scan(db_path: &Path, roots: &[PathBuf], events: &Sender<ScanEvent>) {
    let event = match scan(db_path, roots, events) {
        Ok(report) => ScanEvent::Finished(report),
        Err(e) => ScanEvent::Failed(format!("{e:#}")),
    };
    let _ = events.send(event);
}

fn scan(db_path: &Path, roots: &[PathBuf], events: &Sender<ScanEvent>) -> Result<ScanReport> {
    let db = Database::open(db_path)?;
    progress(events, PROGRESS_STARTED);
    let (shares, folders): (Vec<PathBuf>, Vec<PathBuf>) =
        roots.iter().cloned().partition(|r| network::is_remote(r));
    let known = db.file_modifications()?;
    let files = changed_files(discover(&folders), &known);
    progress(events, PROGRESS_DISCOVERED);
    let mut report = import_all(&db, &files, events);
    for share in &shares {
        sync_share(&db, share, &mut report);
    }
    Ok(report)
}

/// Network storages are synced from their server instead of walked.
fn sync_share(db: &Database, share: &Path, report: &mut ScanReport) {
    let root = share.to_str().unwrap_or_default();
    match network::client::sync(db, root) {
        Ok(synced) => {
            report.imported.extend(synced.imported);
            report.failed.extend(synced.failed);
        }
        Err(e) => {
            log::warn!("cannot sync {}: {e:#}", share.display());
            report.unreachable.push(format!("{e:#}"));
        }
    }
}

fn progress(events: &Sender<ScanEvent>, fraction: f32) {
    let _ = events.send(ScanEvent::Progress(fraction));
}

/// Every candidate below the existing roots, symlinks not followed.
pub fn discover(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .filter(|root| root.is_dir())
        .flat_map(|root| WalkDir::new(root).follow_links(false))
        .filter_map(|entry| entry.map_err(|e| log::warn!("scan: {e}")).ok())
        .filter(|entry| entry.file_type().is_file() && is_candidate(entry.path()))
        .map(walkdir::DirEntry::into_path)
        .collect()
}

pub fn is_candidate(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_lowercase();
    AUDIO_EXTENSIONS.contains(&ext.as_str())
}

/// Unknown files, or known ones whose mtime grew; mtime errors skip.
fn changed_files(candidates: Vec<PathBuf>, known: &HashMap<PathBuf, i64>) -> Vec<PathBuf> {
    candidates
        .into_iter()
        .filter(|path| {
            let Ok(mtime) = mtime_secs(path) else {
                return false;
            };
            known.get(path).is_none_or(|stored| mtime > *stored)
        })
        .collect()
}

/// A few threads read tags while this thread writes the database.
fn import_all(db: &Database, files: &[PathBuf], events: &Sender<ScanEvent>) -> ScanReport {
    let mut report = ScanReport {
        imported: Vec::new(),
        failed: Vec::new(),
        unreachable: Vec::new(),
    };
    let readers = thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_READERS);
    let next = AtomicUsize::new(0);
    let (results_tx, results) = bounded::<ReadResult>(readers * 2);
    thread::scope(|scope| {
        for _ in 0..readers {
            let (tx, next) = (results_tx.clone(), &next);
            scope.spawn(move || read_worker(files, next, &tx));
        }
        drop(results_tx);
        for (done, (path, result)) in results.iter().enumerate() {
            record(db, path, result, &mut report);
            let fraction = (done + 1) as f32 / files.len() as f32;
            progress(
                events,
                PROGRESS_DISCOVERED + PROGRESS_IMPORT_SPAN * fraction,
            );
        }
    });
    progress(events, 1.0);
    report
}

fn read_worker(files: &[PathBuf], next: &AtomicUsize, results: &Sender<ReadResult>) {
    loop {
        let index = next.fetch_add(1, Ordering::Relaxed);
        let Some(path) = files.get(index) else {
            return;
        };
        if results.send((path.clone(), read_file(path))).is_err() {
            return;
        }
    }
}

fn record(db: &Database, path: PathBuf, result: Result<ImportedFile>, report: &mut ScanReport) {
    let written = result.and_then(|file| db.import_file(&file));
    match written {
        Ok(_) => report.imported.push(path),
        Err(e) => {
            log::info!("cannot import {}: {e:#}", path.display());
            report.failed.push((path, format!("{e:#}")));
        }
    }
}
