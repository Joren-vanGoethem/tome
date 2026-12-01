//! Row → model mapping and the chapter order.

use std::cmp::Ordering;
use std::path::PathBuf;

use rusqlite::Row;

use super::from_ns;
use crate::model::{Book, BookPosition, Chapter};
use crate::timefmt::natural_cmp;

/// Columns read by [`book_from_row`]; append `WHERE …` as needed.
/// Corrections made in Tome win over the tags.
pub const BOOK_SELECT: &str = "SELECT id, name, COALESCE(author_edit, author), \
     COALESCE(reader_edit, reader), position, speed, last_played, offline, downloaded, hidden, \
     author_edit IS NOT NULL OR reader_edit IS NOT NULL FROM book";

/// Columns read by [`chapter_from_row`]; the file is aliased `f`, the track `t`.
pub const CHAPTER_SELECT: &str = "SELECT t.id, t.book_id, t.name, t.number, t.disc, tf.file_id, \
     f.path, tf.start_ns, t.length_ns, t.position_ns \
     FROM track t JOIN track_to_file tf ON tf.track_id = t.id JOIN file f ON f.id = tf.file_id";

/// A book without chapters; the caller attaches them.
pub fn book_from_row(row: &Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get(0)?,
        name: row.get(1)?,
        author: row.get(2)?,
        reader: row.get(3)?,
        position: BookPosition::from_db(row.get(4)?),
        speed: row.get::<_, f64>(5)? as f32,
        last_played: row.get(6)?,
        offline: row.get(7)?,
        downloaded: row.get(8)?,
        hidden: row.get(9)?,
        people_edited: row.get(10)?,
        chapters: Vec::new(),
    })
}

pub fn chapter_from_row(row: &Row<'_>) -> rusqlite::Result<Chapter> {
    Ok(Chapter {
        id: row.get(0)?,
        book_id: row.get(1)?,
        name: row.get(2)?,
        number: small_uint(row.get(3)?),
        disc: small_uint(row.get(4)?),
        file_id: row.get(5)?,
        path: PathBuf::from(row.get::<_, String>(6)?),
        start: from_ns(row.get(7)?),
        length: from_ns(row.get(8)?),
        position: from_ns(row.get(9)?),
    })
}

fn small_uint(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

/// Disc, number, natural name; start and id keep the order stable.
pub fn sort_chapters(chapters: &mut [Chapter]) {
    chapters.sort_by(chapter_order);
}

fn chapter_order(a: &Chapter, b: &Chapter) -> Ordering {
    a.disc
        .cmp(&b.disc)
        .then(a.number.cmp(&b.number))
        .then_with(|| natural_cmp(&a.name, &b.name))
        .then(a.start.cmp(&b.start))
        .then(a.id.cmp(&b.id))
}
