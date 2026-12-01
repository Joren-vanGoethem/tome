//! Talking to a share server: library sync, covers and file downloads.
//! Everything blocks; callers run it on worker threads.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};

use super::progress::{self, ClientIds, RemoteProgress};
use super::protocol::{RemoteFile, RemoteLibrary, VERSION};
use crate::db::Database;
use crate::model::Book;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Whole-request limit for JSON and covers; streams have none.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_JSON: u64 = 64 * 1024 * 1024;
const MAX_COVER: u64 = 32 * 1024 * 1024;
const COPY_BUFFER: usize = 256 * 1024;

/// What a sync changed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SyncReport {
    pub imported: Vec<PathBuf>,
    pub removed: usize,
    pub failed: Vec<(PathBuf, String)>,
}

/// An agent for short requests.
pub(super) fn agent() -> ureq::Agent {
    agent_with(Some(REQUEST_TIMEOUT))
}

/// An agent for streams and downloads, which may take long.
pub(super) fn stream_agent() -> ureq::Agent {
    agent_with(None)
}

fn agent_with(total: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(total)
        .build()
        .into()
}

/// Turns transport and status errors into messages a user understands.
pub(super) fn explain(root: &str, error: ureq::Error) -> anyhow::Error {
    let host = super::display_name(Path::new(root)).unwrap_or_else(|| root.to_string());
    match error {
        ureq::Error::StatusCode(403) => anyhow!("{host} did not accept the access key"),
        ureq::Error::StatusCode(404) => anyhow!("{host} no longer has this file"),
        ureq::Error::StatusCode(code) => anyhow!("{host} answered with HTTP {code}"),
        other => anyhow!("cannot reach {host}: {other}"),
    }
}

/// `GET <root>/library`.
pub fn fetch_library(root: &str) -> Result<RemoteLibrary> {
    let url = format!("{root}/library");
    let mut response = agent().get(&url).call().map_err(|e| explain(root, e))?;
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_JSON)
        .read_to_vec()
        .map_err(|e| explain(root, e))?;
    let library: RemoteLibrary =
        serde_json::from_slice(&body).context("the server sent an unreadable library")?;
    if library.version != VERSION {
        bail!(
            "{} runs a different Tome version; update both",
            library.name
        );
    }
    Ok(library)
}

/// `GET <root>/cover/<book>`; `None` when the server has no cover.
pub fn fetch_cover(root: &str, book: i64) -> Result<Option<Vec<u8>>> {
    let url = format!("{root}/cover/{book}");
    let mut response = match agent().get(&url).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(e) => return Err(explain(root, e)),
    };
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_COVER)
        .read_to_vec()
        .map_err(|e| explain(root, e))?;
    Ok(Some(bytes))
}

/// Brings the database in line with the share at `root`: imports new and
/// changed files and drops files the server no longer has.
pub fn sync(db: &Database, root: &str) -> Result<SyncReport> {
    let library = fetch_library(root)?;
    let known = db.file_modifications()?;
    let mut report = SyncReport::default();
    let mut covers: HashMap<i64, Option<Vec<u8>>> = HashMap::new();
    for file in &library.files {
        let path = PathBuf::from(file.path(root));
        if known
            .get(&path)
            .is_some_and(|stored| *stored >= file.modified)
        {
            continue;
        }
        let result = import(db, root, file, &mut covers);
        match result {
            Ok(()) => report.imported.push(path),
            Err(e) => report.failed.push((path, format!("{e:#}"))),
        }
    }
    let gone = vanished(&known, root, &library);
    report.removed = gone.len();
    db.remove_files(&gone)?;
    sync_progress(db, root, &library.progress)?;
    Ok(report)
}

/// Per book on this share, the newer progress wins: the server's is stored
/// here, ours is sent to the server. One request per book that is newer
/// here, which is the books listened to since the last sync.
fn sync_progress(db: &Database, root: &str, theirs: &[RemoteProgress]) -> Result<()> {
    let prefix = format!("{root}/");
    let books = db.books()?;
    let on_share = books.iter().filter(|b| {
        b.chapters
            .first()
            .and_then(|c| c.path.to_str())
            .is_some_and(|p| p.starts_with(&prefix))
    });
    for book in on_share {
        let remote = theirs
            .iter()
            .find(|p| progress::holds(book, &ClientIds, p.book_file));
        if let Some(remote) = remote
            && progress::apply(db, book, &ClientIds, remote)?
        {
            continue;
        }
        let newer_here = remote.is_none_or(|r| book.last_played > r.last_played);
        if newer_here && book.last_played > 0 {
            push_book(root, book);
        }
    }
    Ok(())
}

fn push_book(root: &str, book: &Book) {
    let Some(progress) = progress::progress_of(book, &ClientIds) else {
        return;
    };
    if let Err(e) = push_progress(root, &progress) {
        log::warn!("cannot send the progress of {}: {e:#}", book.name);
    }
}

/// `POST <root>/progress`. Servers before 0.3 answer 404, which is fine.
pub fn push_progress(root: &str, progress: &RemoteProgress) -> Result<()> {
    let url = format!("{root}/progress");
    let body = serde_json::to_vec(progress)?;
    match agent()
        .post(&url)
        .header("Content-Type", "application/json")
        .send(&body[..])
    {
        Ok(_) | Err(ureq::Error::StatusCode(404)) => Ok(()),
        Err(e) => Err(explain(root, e)),
    }
}

/// Sends the progress of a book on a share from a short-lived thread, so
/// the UI never waits for the network. Books on local storage are skipped.
pub fn push_in_background(book: &Book) {
    let Some(root) = book
        .chapters
        .first()
        .and_then(|c| super::share_root(&c.path))
        .map(str::to_string)
    else {
        return;
    };
    let book = book.clone();
    let spawned = std::thread::Builder::new()
        .name("tome-progress".into())
        .spawn(move || push_book(&root, &book));
    if let Err(e) = spawned {
        log::warn!("cannot start sending progress: {e}");
    }
}

fn import(
    db: &Database,
    root: &str,
    file: &RemoteFile,
    covers: &mut HashMap<i64, Option<Vec<u8>>>,
) -> Result<()> {
    let cover = match covers.get(&file.book_id) {
        Some(cached) => cached.clone(),
        None => {
            let fetched = fetch_cover(root, file.book_id).unwrap_or_else(|e| {
                log::warn!("cover of {}: {e:#}", file.book);
                None
            });
            covers.insert(file.book_id, fetched.clone());
            fetched
        }
    };
    db.import_file(&file.imported(root, cover))?;
    Ok(())
}

/// Known files under `root` that the server no longer lists.
fn vanished(known: &HashMap<PathBuf, i64>, root: &str, library: &RemoteLibrary) -> Vec<PathBuf> {
    let prefix = format!("{root}/");
    let listed: Vec<String> = library.files.iter().map(|f| f.path(root)).collect();
    known
        .keys()
        .filter(|path| {
            path.to_str()
                .is_some_and(|p| p.starts_with(&prefix) && !listed.iter().any(|l| l == p))
        })
        .cloned()
        .collect()
}

/// Downloads `url` to `dest` through a temporary file, reporting
/// `(done, total)` bytes; `total` is 0 when unknown.
pub fn download(url: &str, dest: &Path, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    let root = super::share_root(Path::new(url)).unwrap_or(url);
    let response = stream_agent()
        .get(url)
        .call()
        .map_err(|e| explain(root, e))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let partial = dest.with_extension("part");
    let mut reader = response.into_body().into_reader();
    let written = copy_to(&mut reader, &partial, |done| progress(done, total));
    if let Err(e) = written {
        let _ = fs::remove_file(&partial);
        return Err(e);
    }
    fs::rename(&partial, dest).with_context(|| format!("cannot save {}", dest.display()))
}

fn copy_to(reader: &mut impl Read, path: &Path, mut progress: impl FnMut(u64)) -> Result<()> {
    let mut out =
        File::create(path).with_context(|| format!("cannot create {}", path.display()))?;
    let mut buffer = vec![0; COPY_BUFFER];
    let mut done = 0u64;
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e).context("the download broke off"),
        };
        out.write_all(&buffer[..read])?;
        done += read as u64;
        progress(done);
    }
    out.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::protocol::RemoteChapter;

    fn library(ids: &[i64]) -> RemoteLibrary {
        let files = ids
            .iter()
            .map(|id| RemoteFile {
                id: *id,
                extension: "mp3".into(),
                modified: 1,
                book_id: 1,
                book: "B".into(),
                author: "A".into(),
                reader: "R".into(),
                disc: 1,
                chapters: vec![RemoteChapter {
                    name: "c".into(),
                    number: 1,
                    start_ms: 0,
                    length_ms: 1000,
                }],
            })
            .collect();
        RemoteLibrary {
            version: VERSION,
            name: "srv".into(),
            files,
            progress: Vec::new(),
        }
    }

    #[test]
    fn only_unlisted_files_of_this_share_vanish() {
        let root = "http://h:7878/k/KEY";
        let known: HashMap<PathBuf, i64> = [
            (PathBuf::from(format!("{root}/file/1.mp3")), 1),
            (PathBuf::from(format!("{root}/file/2.mp3")), 1),
            (PathBuf::from("http://other:7878/k/X/file/2.mp3"), 1),
            (PathBuf::from("/home/me/Audiobooks/a.mp3"), 1),
        ]
        .into_iter()
        .collect();
        let gone = vanished(&known, root, &library(&[1]));
        assert_eq!(gone, [PathBuf::from(format!("{root}/file/2.mp3"))]);
    }
}
