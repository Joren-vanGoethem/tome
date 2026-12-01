use std::path::{Path, PathBuf};
use std::time::Duration;

use super::*;
use crate::model::{BookPosition, ImportedChapter, ImportedFile};

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

fn chapter(name: &str, number: u32, start: u64, length: u64) -> ImportedChapter {
    ImportedChapter {
        name: name.into(),
        number,
        start: secs(start),
        length: secs(length),
    }
}

fn file(path: &str, book: &str, chapters: Vec<ImportedChapter>) -> ImportedFile {
    ImportedFile {
        path: PathBuf::from(path),
        modified: 100,
        book_name: book.into(),
        author: "Author".into(),
        reader: "Reader".into(),
        disc: 1,
        cover: None,
        chapters,
    }
}

fn single(path: &str, book: &str, name: &str, number: u32, length: u64) -> ImportedFile {
    file(path, book, vec![chapter(name, number, 0, length)])
}

fn db() -> Database {
    Database::open_in_memory().expect("open db")
}

fn only_book(db: &Database) -> crate::model::Book {
    let mut books = db.books().expect("books");
    assert_eq!(books.len(), 1);
    books.remove(0)
}

fn names(db: &Database) -> Vec<String> {
    only_book(db).chapters.into_iter().map(|c| c.name).collect()
}

#[test]
fn files_join_one_book_case_insensitively() {
    let db = db();
    let a = db
        .import_file(&single("/lib/a.mp3", "My Book", "one", 1, 10))
        .unwrap();
    let b = db
        .import_file(&single("/lib/b.mp3", "my BOOK", "two", 2, 20))
        .unwrap();
    assert_eq!(a, b);
    let book = only_book(&db);
    assert_eq!(book.name, "my BOOK");
    assert_eq!(book.duration(), secs(30));
    assert_eq!(
        db.file_modified(Path::new("/lib/a.mp3")).unwrap(),
        Some(100)
    );
    assert_eq!(db.file_modified(Path::new("/lib/x.mp3")).unwrap(), None);
    assert_eq!(db.file_modifications().unwrap().len(), 2);
}

#[test]
fn chapters_order_by_disc_number_and_natural_name() {
    let db = db();
    let mut disc2 = single("/lib/d2.mp3", "B", "first of disc 2", 1, 5);
    disc2.disc = 2;
    db.import_file(&disc2).unwrap();
    db.import_file(&single("/lib/c10.mp3", "B", "Chapter 10", 0, 5))
        .unwrap();
    db.import_file(&single("/lib/c2.mp3", "B", "chapter 2", 0, 5))
        .unwrap();
    db.import_file(&single("/lib/n1.mp3", "B", "zzz", 1, 5))
        .unwrap();
    assert_eq!(
        names(&db),
        ["chapter 2", "Chapter 10", "zzz", "first of disc 2"]
    );
}

#[test]
fn reimport_preserves_progress() {
    let db = db();
    let m4b = file(
        "/lib/a.m4b",
        "B",
        vec![chapter("a", 1, 0, 10), chapter("b", 2, 10, 40)],
    );
    let id = db.import_file(&m4b).unwrap();
    let second = only_book(&db).chapters[1].clone();
    db.set_chapter_position(second.id, secs(22)).unwrap();
    db.set_book_position(id, BookPosition::Chapter(second.id))
        .unwrap();
    assert_eq!(only_book(&db).progress(), secs(22));

    db.import_file(&m4b).unwrap();
    let book = only_book(&db);
    assert_eq!(book.progress(), secs(22));
    assert_eq!(book.chapters[book.current_chapter_index()].name, "b");
}

#[test]
fn finished_and_unstarted_books_keep_their_state() {
    let db = db();
    let id = db
        .import_file(&single("/lib/a.mp3", "B", "a", 1, 10))
        .unwrap();
    db.import_file(&single("/lib/a.mp3", "B", "a", 1, 10))
        .unwrap();
    assert_eq!(only_book(&db).position, BookPosition::NotStarted);
    db.set_book_position(id, BookPosition::Finished).unwrap();
    db.import_file(&single("/lib/b.mp3", "B", "b", 2, 10))
        .unwrap();
    assert_eq!(only_book(&db).position, BookPosition::Finished);
}

#[test]
fn cover_is_kept_when_new_file_has_none() {
    let db = db();
    let mut with_cover = single("/lib/a.mp3", "B", "a", 1, 10);
    with_cover.cover = Some(vec![1, 2, 3]);
    let id = db.import_file(&with_cover).unwrap();
    db.import_file(&single("/lib/b.mp3", "B", "b", 2, 10))
        .unwrap();
    assert_eq!(db.book_cover(id).unwrap(), Some(vec![1, 2, 3]));
}

#[test]
fn file_moving_to_another_book_removes_the_empty_book() {
    let db = db();
    let old = db
        .import_file(&single("/lib/a.mp3", "Old", "a", 1, 10))
        .unwrap();
    db.set_last_played_book(Some(old)).unwrap();
    db.import_file(&single("/lib/a.mp3", "New", "a", 1, 10))
        .unwrap();
    assert_eq!(only_book(&db).name, "New");
    assert_eq!(db.last_played_book().unwrap(), None);
}

#[test]
fn remove_book_hides_when_files_exist_and_deletes_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("a.mp3");
    std::fs::write(&existing, b"x").unwrap();
    let db = db();
    let kept = db
        .import_file(&single(existing.to_str().unwrap(), "Kept", "a", 1, 10))
        .unwrap();
    let gone = db
        .import_file(&single("/missing/b.mp3", "Gone", "b", 1, 10))
        .unwrap();
    db.set_last_played_book(Some(gone)).unwrap();

    db.remove_book(kept).unwrap();
    db.remove_book(gone).unwrap();
    assert!(db.book(kept).unwrap().unwrap().hidden);
    assert_eq!(db.book(gone).unwrap(), None);
    assert_eq!(db.file_modified(Path::new("/missing/b.mp3")).unwrap(), None);
    assert_eq!(db.last_played_book().unwrap(), None);
}

#[test]
fn storages_default_and_removal() {
    let db = db();
    assert!(db.add_storage(Path::new("relative"), false).is_err());
    let first = db.add_storage(Path::new("/lib"), false).unwrap();
    let second = db.add_storage(Path::new("/lib2"), true).unwrap();
    db.import_file(&single("/lib/a.mp3", "A", "a", 1, 10))
        .unwrap();
    db.import_file(&single("/lib2/b.mp3", "B", "b", 1, 10))
        .unwrap();
    assert!(db.remove_storage(first).is_err());

    db.remove_storage(second).unwrap();
    assert_eq!(only_book(&db).name, "A");
    let storages = db.storages().unwrap();
    assert_eq!(storages.len(), 1);
    assert!(storages[0].default);

    let third = db.add_storage(Path::new("/other"), false).unwrap();
    db.set_default_storage(third).unwrap();
    db.set_storage_external(first, true).unwrap();
    let storages = db.storages().unwrap();
    assert!(!storages[0].default && storages[0].external);
    assert!(storages[1].default);
}

#[test]
fn rebase_replaces_only_the_prefix() {
    let db = db();
    let id = db.add_storage(Path::new("/a"), false).unwrap();
    db.import_file(&single("/a/x/a/y.mp3", "A", "y", 1, 10))
        .unwrap();
    db.import_file(&single("/ab/z.mp3", "Z", "z", 1, 10))
        .unwrap();
    db.rebase_storage(id, Path::new("/b/")).unwrap();
    let paths: Vec<PathBuf> = db
        .books()
        .unwrap()
        .into_iter()
        .map(|b| b.chapters[0].path.clone())
        .collect();
    assert!(paths.contains(&PathBuf::from("/b/x/a/y.mp3")));
    assert!(paths.contains(&PathBuf::from("/ab/z.mp3")));
    assert_eq!(db.storages().unwrap()[0].path, PathBuf::from("/b/"));
}

#[test]
fn relocate_renames_or_repoints() {
    let db = db();
    db.import_file(&single("/lib/a.mp3", "A", "a", 1, 10))
        .unwrap();
    db.import_file(&single("/lib/b.mp3", "A", "b", 2, 10))
        .unwrap();
    let chapters = only_book(&db).chapters;
    db.relocate_chapter(chapters[0].id, Path::new("/new/a.mp3"))
        .unwrap();
    assert_eq!(
        db.chapter(chapters[0].id).unwrap().unwrap().path,
        PathBuf::from("/new/a.mp3")
    );
    assert_eq!(db.file_modified(Path::new("/new/a.mp3")).unwrap(), Some(0));

    db.relocate_chapter(chapters[1].id, Path::new("/new/a.mp3"))
        .unwrap();
    let moved = db.chapter(chapters[1].id).unwrap().unwrap();
    assert_eq!(moved.file_id, chapters[0].file_id);
    assert_eq!(db.file_modified(Path::new("/lib/b.mp3")).unwrap(), None);
    assert!(db.relocate_chapter(9999, Path::new("/x")).is_err());
}

#[test]
fn book_setters_roundtrip() {
    let db = db();
    let id = db
        .import_file(&single("/lib/a.mp3", "A", "a", 1, 10))
        .unwrap();
    db.set_book_speed(id, 1.5).unwrap();
    db.set_last_played(id, 42).unwrap();
    db.set_book_offline(id, true).unwrap();
    db.set_book_downloaded(id, true).unwrap();
    let book = db.book(id).unwrap().unwrap();
    assert_eq!(
        (book.speed, book.last_played, book.offline, book.downloaded),
        (1.5, 42, true, true)
    );
}

#[test]
fn clean_books_resets_dangling_positions() {
    let db = db();
    let id = db
        .import_file(&single("/lib/a.mp3", "A", "a", 1, 10))
        .unwrap();
    db.set_book_position(id, BookPosition::Chapter(777))
        .unwrap();
    db.clean_books().unwrap();
    assert_eq!(only_book(&db).position, BookPosition::NotStarted);
}

#[test]
fn offline_entries_lifecycle() {
    let db = db();
    let id = db
        .import_file(&file(
            "/ext/a.m4b",
            "A",
            vec![chapter("1", 1, 0, 5), chapter("2", 2, 5, 5)],
        ))
        .unwrap();
    db.import_file(&single("/ext/b.mp3", "A", "b", 3, 5))
        .unwrap();
    let entries = db.create_offline_entries(id).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].cached_file.len(), 32);
    assert_eq!(db.create_offline_entries(id).unwrap(), entries);
    assert!(!db.book_fully_copied(id).unwrap());
    for entry in &entries {
        db.mark_offline_copied(entry.file_id, true).unwrap();
    }
    assert!(db.book_fully_copied(id).unwrap());
    assert!(
        db.offline_entry_for_file(entries[0].file_id)
            .unwrap()
            .unwrap()
            .copied
    );
    assert_eq!(
        db.offline_entries_under(Path::new("/ext")).unwrap().len(),
        2
    );

    db.set_book_offline(id, true).unwrap();
    db.import_file(&single("/ext/b.mp3", "A", "b", 3, 5))
        .unwrap();
    assert!(!db.book_fully_copied(id).unwrap());

    assert_eq!(db.delete_offline_entries(id).unwrap().len(), 2);
    assert!(db.offline_entries(id).unwrap().is_empty());
}

#[test]
fn opening_a_file_twice_keeps_the_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tome.db");
    Database::open(&path)
        .unwrap()
        .add_storage(Path::new("/lib"), false)
        .unwrap();
    assert_eq!(Database::open(&path).unwrap().storages().unwrap().len(), 1);
}

#[test]
fn corrected_people_survive_a_rescan_until_reset() {
    let db = db();
    let id = db
        .import_file(&single("/lib/a.mp3", "Book", "one", 1, 10))
        .unwrap();
    db.set_book_people(id, "  J. R. R. Tolkien ", "").unwrap();
    db.import_file(&single("/lib/a.mp3", "Book", "one", 1, 10))
        .unwrap();
    let book = only_book(&db);
    assert_eq!(
        (book.author.as_str(), book.reader.as_str()),
        ("J. R. R. Tolkien", crate::model::UNKNOWN_PERSON)
    );
    assert!(book.people_edited);
    db.reset_book_people(id).unwrap();
    let book = only_book(&db);
    assert_eq!(
        (book.author.as_str(), book.reader.as_str()),
        ("Author", "Reader")
    );
    assert!(!book.people_edited);
}

#[test]
fn a_version_1_database_gains_the_correction_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v1.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(super::schema::SCHEMA_V1_FOR_TESTS)
            .unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO book (name, name_key, author, reader) VALUES ('B', 'b', 'A', 'R')",
            [],
        )
        .unwrap();
    }
    let db = Database::open(&path).unwrap();
    db.set_book_people(1, "New", "Voice").unwrap();
    let version: i64 = db
        .conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, super::schema::SCHEMA_VERSION);
}
