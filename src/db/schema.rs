//! Tome's own schema, versioned through `PRAGMA user_version`.
//! Times are stored as integer nanoseconds.

use std::time::Duration;

use anyhow::{Result, bail};
use rusqlite::Connection;

/// Bump together with a migration step in [`migrate`].
pub const SCHEMA_VERSION: i64 = 2;

const BUSY_TIMEOUT: Duration = Duration::from_secs(15);
/// 32 MiB page cache (negative = KiB).
const CACHE_SIZE_KIB: i64 = -32_768;

const SCHEMA_V1: &str = "
CREATE TABLE storage (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    is_default  INTEGER NOT NULL DEFAULT 0,
    external    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE book (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    -- lower-cased name: books are keyed case-insensitively
    name_key    TEXT NOT NULL UNIQUE,
    author      TEXT NOT NULL,
    reader      TEXT NOT NULL,
    -- 0 = not started, -1 = finished, otherwise the current track id
    position    INTEGER NOT NULL DEFAULT 0,
    cover       BLOB,
    speed       REAL NOT NULL DEFAULT 1.0,
    last_played INTEGER NOT NULL DEFAULT 0,
    offline     INTEGER NOT NULL DEFAULT 0,
    downloaded  INTEGER NOT NULL DEFAULT 0,
    hidden      INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE file (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL UNIQUE,
    modified    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE track (
    id          INTEGER PRIMARY KEY,
    book_id     INTEGER NOT NULL REFERENCES book(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    number      INTEGER NOT NULL,
    disc        INTEGER NOT NULL,
    length_ns   INTEGER NOT NULL,
    -- absolute position inside the file
    position_ns INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX track_book ON track(book_id);
CREATE TABLE track_to_file (
    track_id    INTEGER PRIMARY KEY REFERENCES track(id) ON DELETE CASCADE,
    file_id     INTEGER NOT NULL REFERENCES file(id) ON DELETE CASCADE,
    start_ns    INTEGER NOT NULL
);
CREATE INDEX track_to_file_file ON track_to_file(file_id);
CREATE TABLE offline_cache (
    file_id     INTEGER PRIMARY KEY REFERENCES file(id) ON DELETE CASCADE,
    cached_file TEXT NOT NULL,
    copied      INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE app_state (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    last_played_book INTEGER REFERENCES book(id) ON DELETE SET NULL
);
INSERT INTO app_state (id, last_played_book) VALUES (1, NULL);
";

/// v2: author/reader corrected in Tome. NULL means "use the tags"; scans
/// only rewrite the tag columns, so corrections survive a rescan.
const SCHEMA_V2: &str = "
ALTER TABLE book ADD COLUMN author_edit TEXT;
ALTER TABLE book ADD COLUMN reader_edit TEXT;
";

#[cfg(test)]
pub const SCHEMA_V1_FOR_TESTS: &str = SCHEMA_V1;

/// Migration steps in order; step `i` brings the schema to version `i + 1`.
const MIGRATIONS: [&str; 2] = [SCHEMA_V1, SCHEMA_V2];

/// Connection pragmas and schema creation/migration.
pub fn prepare(conn: &Connection) -> Result<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "cache_size", CACHE_SIZE_KIB)?;
    let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    // Safe with WAL; avoids an fsync per imported file.
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        bail!("database schema version {version} is newer than supported {SCHEMA_VERSION}");
    }
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for step in &MIGRATIONS[usize::try_from(version)?..] {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}
