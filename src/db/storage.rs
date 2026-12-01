//! Library folders.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Row, params};

use super::{Database, UNDER_PREFIX, path_text, prefix_params, prune_orphans};
use crate::model::{Storage, StorageId};

const STORAGE_SELECT: &str = "SELECT id, path, is_default, external FROM storage";

fn storage_from_row(row: &Row<'_>) -> rusqlite::Result<Storage> {
    Ok(Storage {
        id: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        default: row.get(2)?,
        external: row.get(3)?,
    })
}

fn require_absolute(path: &Path) -> Result<()> {
    if !path.is_absolute() && !crate::network::is_remote(path) {
        bail!("storage path must be absolute: {}", path.display());
    }
    Ok(())
}

impl Database {
    pub fn storages(&self) -> Result<Vec<Storage>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{STORAGE_SELECT} ORDER BY id"))?;
        let rows = stmt.query_map([], storage_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn storage(&self, id: StorageId) -> Result<Storage> {
        let sql = format!("{STORAGE_SELECT} WHERE id = ?1");
        let storage = self
            .conn
            .query_row(&sql, [id], storage_from_row)
            .optional()?;
        let Some(storage) = storage else {
            bail!("unknown storage {id}");
        };
        Ok(storage)
    }

    /// Rejects relative paths. The first storage becomes the default.
    pub fn add_storage(&self, path: &Path, external: bool) -> Result<StorageId> {
        require_absolute(path)?;
        self.conn.execute(
            "INSERT INTO storage (path, is_default, external)
             VALUES (?1, NOT EXISTS (SELECT 1 FROM storage), ?2)",
            params![path_text(path)?, external],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Deletes every chapter whose file lives under the storage, then the
    /// storage. Refuses to remove the default storage.
    ///
    /// Offline-cache rows of those files go with them (cascade); use
    /// `offline::remove_storage` to delete the cached files as well.
    pub fn remove_storage(&self, id: StorageId) -> Result<()> {
        let storage = self.storage(id)?;
        if storage.default {
            bail!("the default storage cannot be removed");
        }
        let (exact, prefix) = prefix_params(&storage.path)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            &format!(
                "DELETE FROM track WHERE id IN (SELECT tf.track_id FROM track_to_file tf
                 JOIN file f ON f.id = tf.file_id WHERE {UNDER_PREFIX})"
            ),
            params![exact, prefix],
        )?;
        prune_orphans(&tx)?;
        tx.execute("DELETE FROM storage WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_default_storage(&self, id: StorageId) -> Result<()> {
        self.storage(id)?;
        self.conn
            .execute("UPDATE storage SET is_default = (id = ?1)", [id])?;
        Ok(())
    }

    pub fn set_storage_external(&self, id: StorageId, external: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE storage SET external = ?1 WHERE id = ?2",
            params![external, id],
        )?;
        Ok(())
    }

    /// With the intended prefix-only replacement.
    pub fn rebase_storage(&self, id: StorageId, new_path: &Path) -> Result<()> {
        require_absolute(new_path)?;
        let old = self.storage(id)?;
        let (exact, prefix) = prefix_params(&old.path)?;
        let old_base = exact.trim_end_matches('/').to_string();
        let new_text = path_text(new_path)?;
        let new_base = new_text.trim_end_matches('/');
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            &format!(
                "UPDATE file AS f SET path = ?3 || substr(f.path, length(?4) + 1)
                 WHERE {UNDER_PREFIX}"
            ),
            params![exact, prefix, new_base, old_base],
        )?;
        tx.execute(
            "UPDATE storage SET path = ?1 WHERE id = ?2",
            params![new_text, id],
        )?;
        tx.commit()?;
        Ok(())
    }
}
