use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct TimelineItem {
    pub id: i64,
    pub file_path: String,
    pub media_type: String,
    pub captured_at: i64,
    pub date_source: String,
    pub file_size: i64,
    pub still_path: Option<String>,
    pub video_path: Option<String>,
    pub thumb_path: Option<String>,
    pub parent_id: Option<i64>,
}

/// Convert any path to a clean absolute path without Windows `\\?\` verbatim prefixes.
pub fn to_clean_abs_path(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };

    // Strip Windows extended-length prefix if present
    let s = abs.to_string_lossy();
    let stripped = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{}", rest))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        abs
    };

    let mut out = PathBuf::new();
    for comp in stripped.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn path_to_db_string(path: &Path) -> String {
    to_clean_abs_path(path).to_string_lossy().into_owned()
}

pub fn norm_key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

pub fn open_db(db_path: &Path) -> Result<Connection, String> {
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create db parent dir: {e}"))?;
        }
    }
    let conn = Connection::open(db_path).map_err(|e| format!("failed to open sqlite db: {e}"))?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA busy_timeout = 5000;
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
        CREATE INDEX IF NOT EXISTS idx_media_captured ON media_items (captured_at DESC, id DESC);
        ",
    )
    .map_err(|e| format!("failed to initialize sqlite schema: {e}"))?;
    Ok(conn)
}

pub fn count_media_items(conn: &Connection) -> Result<i64, String> {
    conn.query_row("SELECT COUNT(*) FROM media_items", [], |r| r.get(0))
        .map_err(|e| format!("failed to count media_items: {e}"))
}

pub fn query_timeline_slice(
    conn: &Connection,
    offset: i64,
    limit: i64,
) -> Result<Vec<TimelineItem>, String> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, file_path, media_type, captured_at, date_source, file_size, still_path, video_path, thumb_path, parent_id
             FROM media_items
             ORDER BY captured_at DESC, id DESC
             LIMIT ?1 OFFSET ?2",
        )
        .map_err(|e| format!("prepare timeline query failed: {e}"))?;
    let rows = stmt
        .query_map(params![limit, offset], |r| {
            Ok(TimelineItem {
                id: r.get(0)?,
                file_path: r.get(1)?,
                media_type: r.get(2)?,
                captured_at: r.get(3)?,
                date_source: r.get(4)?,
                file_size: r.get(5)?,
                still_path: r.get(6)?,
                video_path: r.get(7)?,
                thumb_path: r.get(8)?,
                parent_id: r.get(9)?,
            })
        })
        .map_err(|e| format!("query timeline failed: {e}"))?;

    let mut out = Vec::with_capacity(limit.max(0) as usize);
    for row in rows {
        out.push(row.map_err(|e| format!("row decode failed: {e}"))?);
    }
    Ok(out)
}
