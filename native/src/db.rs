use rusqlite::{Connection, Result};
use std::path::Path;

pub fn open_wal_db(db_path: &str) -> Result<Connection> {
    if let Some(parent) = Path::new(db_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;
         CREATE TABLE IF NOT EXISTS media_items (
           id INTEGER PRIMARY KEY AUTOINCREMENT,
           file_path TEXT NOT NULL UNIQUE,
           media_type TEXT NOT NULL,
           captured_at INTEGER NOT NULL,
           date_source TEXT NOT NULL,
           file_size INTEGER NOT NULL,
           blake3_hash TEXT,
           still_path TEXT,
           video_path TEXT,
           thumb_path TEXT,
           parent_id INTEGER
         );
         CREATE INDEX IF NOT EXISTS idx_media_captured ON media_items (captured_at DESC, id DESC);",
    )?;
    Ok(conn)
}
