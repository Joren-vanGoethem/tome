//! Copying dropped files and folders into the default storage.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crossbeam_channel::Sender;
use walkdir::WalkDir;

use super::CopyEvent;

const READ_ONLY: &str = "Cannot copy: Audiobook directory is read only";
const DISK_FULL: &str = "Cannot copy: Disk is full";
const PERMISSION_DENIED: &str = "Cannot copy: Permission denied";

pub fn run_copy(sources: &[PathBuf], destination: &Path, events: &Sender<CopyEvent>) {
    let event = match copy_all(sources, destination, events) {
        Ok(()) => CopyEvent::Finished,
        Err(e) => CopyEvent::Failed(copy_error_message(&e)),
    };
    let _ = events.send(event);
}

fn copy_all(sources: &[PathBuf], destination: &Path, events: &Sender<CopyEvent>) -> io::Result<()> {
    let plan = plan_copy(sources, destination)?;
    for (done, (from, to)) in plan.iter().enumerate() {
        copy_one(from, to)?;
        let _ = events.send(CopyEvent::Progress((done + 1) as f32 / plan.len() as f32));
    }
    Ok(())
}

/// (source file, target file) pairs: a file goes to `<dest>/<name>`, a
/// folder to `<dest>/<folder>/…` with its structure (all files).
fn plan_copy(sources: &[PathBuf], destination: &Path) -> io::Result<Vec<(PathBuf, PathBuf)>> {
    let mut plan = Vec::new();
    for source in sources {
        let Some(name) = source.file_name() else {
            continue;
        };
        let target = destination.join(name);
        if !source.is_dir() {
            plan.push((source.clone(), target));
            continue;
        }
        for entry in WalkDir::new(source).follow_links(false) {
            let entry = entry?;
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = entry.path().strip_prefix(source).unwrap_or(entry.path());
            plan.push((entry.path().to_path_buf(), target.join(relative)));
        }
    }
    Ok(plan)
}

/// Overwrites the target; copying a file onto itself is skipped (it
/// would truncate the source).
fn copy_one(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if same_file(from, to) {
        return Ok(());
    }
    fs::copy(from, to).map(|_| ())
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

pub fn copy_error_message(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::ReadOnlyFilesystem => READ_ONLY.to_string(),
        io::ErrorKind::StorageFull => DISK_FULL.to_string(),
        io::ErrorKind::PermissionDenied => PERMISSION_DENIED.to_string(),
        _ => format!("Cannot copy: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_files_and_folders_with_structure() {
        let src = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let folder = src.path().join("Book");
        fs::create_dir_all(folder.join("cd1")).unwrap();
        fs::write(folder.join("cd1/a.mp3"), b"a").unwrap();
        fs::write(folder.join("cover.jpg"), b"c").unwrap();
        let single = src.path().join("single.m4b");
        fs::write(&single, b"s").unwrap();

        let (tx, rx) = crossbeam_channel::unbounded();
        run_copy(&[folder, single], dest.path(), &tx);
        let events: Vec<CopyEvent> = rx.try_iter().collect();
        assert_eq!(events.last(), Some(&CopyEvent::Finished));
        assert_eq!(fs::read(dest.path().join("Book/cd1/a.mp3")).unwrap(), b"a");
        assert!(dest.path().join("Book/cover.jpg").exists());
        assert!(dest.path().join("single.m4b").exists());
    }

    #[test]
    fn copying_onto_itself_keeps_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp3");
        fs::write(&file, b"keep").unwrap();
        copy_one(&file, &file).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"keep");
    }

    #[test]
    fn errors_map_to_spec_messages() {
        let message = |kind| copy_error_message(&io::Error::from(kind));
        assert_eq!(message(io::ErrorKind::ReadOnlyFilesystem), READ_ONLY);
        assert_eq!(message(io::ErrorKind::StorageFull), DISK_FULL);
        assert_eq!(message(io::ErrorKind::PermissionDenied), PERMISSION_DENIED);
    }
}
