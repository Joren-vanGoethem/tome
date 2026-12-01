//! End to end on localhost: a share server over a real database, a client
//! database that syncs from it, streaming decode with a seek, a download,
//! and a wrong access key.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::client;
use super::server::{ShareConfig, ShareServer};
use crate::audio::{Decoder, sine_wav};
use crate::db::Database;
use crate::model::{ImportedChapter, ImportedFile};

const KEY: &str = "ABCD-EFGH";
/// Long enough (1.3 MB) to need several range requests.
const SECS: u32 = 15;

fn server_db(dir: &Path) -> (PathBuf, PathBuf) {
    let audio = sine_wav(dir, SECS);
    let db_path = dir.join("server.db");
    let db = Database::open(&db_path).unwrap();
    db.add_storage(dir, false).unwrap();
    db.import_file(&ImportedFile {
        path: audio.clone(),
        modified: 10,
        book_name: "Shared Book".into(),
        author: "Author".into(),
        reader: "Reader".into(),
        disc: 1,
        cover: None,
        chapters: vec![ImportedChapter {
            name: "Whole".into(),
            number: 1,
            start: Duration::ZERO,
            length: Duration::from_secs(u64::from(SECS)),
        }],
    })
    .unwrap();
    (db_path, audio)
}

fn start(db_path: PathBuf) -> ShareServer {
    let mut config = ShareConfig::new(db_path, KEY.into(), false);
    config.port = 0;
    config.discovery = false;
    ShareServer::start(config).unwrap()
}

#[test]
fn a_client_syncs_streams_and_downloads_a_shared_book() {
    let dir = tempfile::tempdir().unwrap();
    let (db_path, audio) = server_db(dir.path());
    let server = start(db_path);
    let root = super::share_url(&format!("127.0.0.1:{}", server.port()), "abcd-efgh");

    let phone = Database::open_in_memory().unwrap();
    phone.add_storage(Path::new(&root), true).unwrap();
    let report = client::sync(&phone, &root).unwrap();
    assert_eq!(report.imported.len(), 1);
    let books = phone.books().unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].name, "Shared Book");
    let remote = books[0].chapters[0].path.clone();
    assert!(super::is_remote(&remote));

    // A second sync changes nothing.
    assert!(client::sync(&phone, &root).unwrap().imported.is_empty());

    let mut decoder = Decoder::open(&remote).unwrap();
    assert!(decoder.next_chunk().unwrap().is_some());
    let landed = decoder.seek(Duration::from_secs(12)).unwrap();
    assert!(landed >= Duration::from_secs(11));
    assert!(decoder.next_chunk().unwrap().is_some());

    let copy = dir.path().join("copy.wav");
    client::download(remote.to_str().unwrap(), &copy, |_, _| {}).unwrap();
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        std::fs::read(&audio).unwrap()
    );
}

#[test]
fn a_wrong_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (db_path, _) = server_db(dir.path());
    let server = start(db_path);
    let root = super::share_url(&format!("127.0.0.1:{}", server.port()), "WRONG");
    let error = client::fetch_library(&root).unwrap_err();
    assert!(format!("{error:#}").contains("access key"), "{error:#}");
}
