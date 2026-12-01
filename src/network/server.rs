//! The share server (desktop only): serves the library, covers and audio
//! files over HTTP on [`PORT`] and answers discovery broadcasts on
//! [`DISCOVERY_PORT`]. Every HTTP path starts with `/k/<access key>`;
//! anything else is refused.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use tiny_http::{Header, Request, Response, Server, StatusCode};

use super::discovery::{Announcement, QUERY};
use super::progress::{self, RemoteProgress, ServerIds};
use super::protocol::{RemoteChapter, RemoteFile, RemoteLibrary, VERSION, extension_of};
use super::{DISCOVERY_PORT, PORT, normalize_key};
use crate::artwork;
use crate::db::Database;
use crate::model::Book;

/// Requests served at the same time (each worker streams one file).
const WORKERS: usize = 4;
/// Slows down guessing: a wrong key waits this long for its 403.
const WRONG_KEY_DELAY: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(500);
/// A progress report is a few hundred bytes of JSON.
const MAX_PROGRESS_BODY: u64 = 64 * 1024;

/// What the server needs; cloned into every worker.
#[derive(Debug, Clone)]
pub struct ShareConfig {
    pub db_path: PathBuf,
    pub key: String,
    pub prefer_external_cover: bool,
    /// [`PORT`] normally; 0 picks a free port (tests).
    pub port: u16,
    /// Answer discovery broadcasts (off in tests).
    pub discovery: bool,
}

impl ShareConfig {
    pub fn new(db_path: PathBuf, key: String, prefer_external_cover: bool) -> Self {
        Self {
            db_path,
            key,
            prefer_external_cover,
            port: PORT,
            discovery: true,
        }
    }
}

/// A running server; dropping it stops it.
pub struct ShareServer {
    http: Arc<Server>,
    stop: Arc<AtomicBool>,
    port: u16,
}

impl ShareServer {
    pub fn start(config: ShareConfig) -> Result<Self> {
        let http = Server::http((Ipv4Addr::UNSPECIFIED, config.port))
            .map_err(|e| anyhow!("cannot listen on port {}: {e}", config.port))?;
        let port = http.server_addr().to_ip().map_or(config.port, |a| a.port());
        let http = Arc::new(http);
        let stop = Arc::new(AtomicBool::new(false));
        let name = host_name();
        for index in 0..WORKERS {
            let (http, config, name) = (Arc::clone(&http), config.clone(), name.clone());
            thread::Builder::new()
                .name(format!("tome-share-{index}"))
                .spawn(move || serve(&http, &config, &name))
                .context("cannot start the share server")?;
        }
        if config.discovery {
            let (flag, announce) = (Arc::clone(&stop), name);
            thread::Builder::new()
                .name("tome-discovery".into())
                .spawn(move || answer_discovery(&announce, &flag))
                .context("cannot start discovery")?;
        }
        Ok(Self { http, stop, port })
    }

    /// The port the server listens on.
    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for ShareServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for _ in 0..WORKERS {
            self.http.unblock();
        }
    }
}

/// The machine's name, shown in the phone's server list.
pub fn host_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "Tome".to_string())
}

/// The LAN address other devices reach this machine on. Connecting a UDP
/// socket only picks the outgoing interface; nothing is sent.
pub fn local_address() -> Option<String> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

fn answer_discovery(name: &str, stop: &AtomicBool) {
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT)) {
        Ok(socket) => socket,
        Err(e) => return log::warn!("discovery unavailable: {e}"),
    };
    let _ = socket.set_read_timeout(Some(POLL));
    let reply = serde_json::to_vec(&Announcement {
        name: name.to_string(),
        port: PORT,
    })
    .unwrap_or_default();
    let mut buffer = [0u8; 64];
    while !stop.load(Ordering::Relaxed) {
        let Ok((size, from)) = socket.recv_from(&mut buffer) else {
            continue;
        };
        if &buffer[..size] == QUERY {
            let _ = socket.send_to(&reply, from);
        }
    }
}

fn serve(http: &Server, config: &ShareConfig, name: &str) {
    let db = match Database::open(&config.db_path) {
        Ok(db) => db,
        Err(e) => return log::error!("share server: {e:#}"),
    };
    while let Ok(request) = http.recv() {
        let url = request.url().to_string();
        if let Err(e) = route(&db, config, name, request) {
            log::warn!("share server: {url}: {e:#}");
        }
    }
}

fn route(db: &Database, config: &ShareConfig, name: &str, request: Request) -> Result<()> {
    let path = request.url().split('?').next().unwrap_or("").to_string();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let ["k", key, rest @ ..] = parts.as_slice() else {
        return respond_status(request, 404);
    };
    if normalize_key(key) != normalize_key(&config.key) {
        thread::sleep(WRONG_KEY_DELAY);
        return respond_status(request, 403);
    }
    match rest {
        ["library"] => respond_json(request, &library(db, name)?),
        ["cover", book] => cover(db, config, request, book),
        ["file", file] => send_file(db, request, file),
        ["progress"] => receive_progress(db, request),
        _ => respond_status(request, 404),
    }
}

fn respond_status(request: Request, code: u16) -> Result<()> {
    request.respond(Response::empty(StatusCode(code)))?;
    Ok(())
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn respond_json(request: Request, library: &RemoteLibrary) -> Result<()> {
    let body = serde_json::to_vec(library)?;
    let response =
        Response::from_data(body).with_header(header("Content-Type", "application/json"));
    request.respond(response)?;
    Ok(())
}

/// Visible books as files with their chapters, in book order.
fn library(db: &Database, name: &str) -> Result<RemoteLibrary> {
    let modified = db.file_modifications()?;
    let books = db.books()?;
    let visible: Vec<&Book> = books.iter().filter(|b| !b.hidden).collect();
    let files = visible
        .iter()
        .flat_map(|book| book_files(book, &modified))
        .collect();
    let progress = visible
        .iter()
        .filter_map(|book| progress::progress_of(book, &ServerIds))
        .collect();
    Ok(RemoteLibrary {
        version: VERSION,
        name: name.to_string(),
        files,
        progress,
    })
}

/// `POST …/progress`: a client's progress, stored when newer than ours.
fn receive_progress(db: &Database, mut request: Request) -> Result<()> {
    let mut body = Vec::new();
    request
        .as_reader()
        .take(MAX_PROGRESS_BODY)
        .read_to_end(&mut body)?;
    let Ok(progress) = serde_json::from_slice::<RemoteProgress>(&body) else {
        return respond_status(request, 400);
    };
    let books = db.books()?;
    let book = books
        .iter()
        .find(|b| progress::holds(b, &ServerIds, progress.book_file));
    let Some(book) = book else {
        return respond_status(request, 404);
    };
    progress::apply(db, book, &ServerIds, &progress)?;
    respond_status(request, 204)
}

/// A book's chapters grouped by file, files in first-chapter order.
fn book_files(book: &Book, modified: &std::collections::HashMap<PathBuf, i64>) -> Vec<RemoteFile> {
    let mut by_file: BTreeMap<usize, RemoteFile> = BTreeMap::new();
    let mut order: Vec<i64> = Vec::new();
    for chapter in &book.chapters {
        let index = match order.iter().position(|id| *id == chapter.file_id) {
            Some(index) => index,
            None => {
                order.push(chapter.file_id);
                order.len() - 1
            }
        };
        let file = by_file.entry(index).or_insert_with(|| RemoteFile {
            id: chapter.file_id,
            extension: extension_of(&chapter.path),
            modified: modified.get(&chapter.path).copied().unwrap_or(0),
            book_id: book.id,
            book: book.name.clone(),
            author: book.author.clone(),
            reader: book.reader.clone(),
            disc: chapter.disc,
            chapters: Vec::new(),
        });
        file.chapters.push(RemoteChapter {
            name: chapter.name.clone(),
            number: chapter.number,
            start_ms: chapter.start.as_millis() as u64,
            length_ms: chapter.length.as_millis() as u64,
        });
    }
    by_file.into_values().collect()
}

fn cover(db: &Database, config: &ShareConfig, request: Request, book: &str) -> Result<()> {
    let book = book.parse().ok().and_then(|id| db.book(id).ok().flatten());
    let bytes = book.and_then(|b| artwork::cover_bytes(db, &b, config.prefer_external_cover));
    let Some(bytes) = bytes else {
        return respond_status(request, 404);
    };
    request.respond(Response::from_data(bytes))?;
    Ok(())
}

fn content_type(extension: &str) -> &'static str {
    match extension {
        "mp3" => "audio/mpeg",
        "m4a" | "m4b" | "mp4" => "audio/mp4",
        "flac" => "audio/flac",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` as an inclusive range in `len`.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?.split(',').next()?;
    let (start, end) = spec.split_once('-')?;
    let last = len.checked_sub(1)?;
    let range = match (start.trim(), end.trim()) {
        ("", suffix) => (len.saturating_sub(suffix.parse().ok()?), last),
        (start, "") => (start.parse().ok()?, last),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(last)),
    };
    (range.0 <= range.1).then_some(range)
}

fn send_file(db: &Database, request: Request, file: &str) -> Result<()> {
    let path = super::protocol::parse_file_id(file).and_then(|id| db.file_path(id).ok().flatten());
    let Some(path) = path else {
        return respond_status(request, 404);
    };
    let Ok(mut handle) = File::open(&path) else {
        return respond_status(request, 404);
    };
    let len = handle.metadata()?.len();
    let kind = header("Content-Type", content_type(&extension_of(&path)));
    let range = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| h.value.as_str().to_string());
    let Some(range) = range else {
        let response = Response::new(
            StatusCode(200),
            vec![kind],
            handle,
            Some(len as usize),
            None,
        );
        request.respond(response.with_header(header("Accept-Ranges", "bytes")))?;
        return Ok(());
    };
    let Some((start, end)) = parse_range(&range, len) else {
        let unsatisfiable = Response::empty(StatusCode(416))
            .with_header(header("Content-Range", &format!("bytes */{len}")));
        request.respond(unsatisfiable)?;
        return Ok(());
    };
    handle.seek(SeekFrom::Start(start))?;
    let size = end - start + 1;
    let headers = vec![
        kind,
        header("Content-Range", &format!("bytes {start}-{end}/{len}")),
        header("Accept-Ranges", "bytes"),
    ];
    let body = handle.take(size);
    let response = Response::new(StatusCode(206), headers, body, Some(size as usize), None);
    request.respond(response)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_cover_the_three_forms() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }
}
