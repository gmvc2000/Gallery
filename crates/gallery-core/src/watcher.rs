use crate::db::{open_db, path_to_db_string, to_clean_abs_path};
use crate::metadata::{extract_file_meta, FileKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::{params, Connection};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn upsert_path(conn: &Connection, path: &Path) {
    // Brief retry in case Windows Copy-Item has not finished flushing/releasing handle yet
    for attempt in 0..5 {
        if let Some(meta) = extract_file_meta(path) {
            let db_path = path_to_db_string(path);
            let (mtype, still_p, vid_p) = match meta.kind {
                FileKind::Photo => ("photo", Some(db_path.as_str()), None),
                FileKind::Video => ("video", None, Some(db_path.as_str())),
            };
            let _ = conn.execute(
                "INSERT INTO media_items (
                    file_path, media_type, captured_at, date_source, file_size,
                    blake3_hash, still_path, video_path, thumb_path, parent_id
                 ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, NULL, NULL)
                 ON CONFLICT(file_path) DO UPDATE SET
                    media_type = excluded.media_type,
                    captured_at = excluded.captured_at,
                    date_source = excluded.date_source,
                    file_size = excluded.file_size,
                    still_path = excluded.still_path,
                    video_path = excluded.video_path",
                params![
                    db_path,
                    mtype,
                    meta.captured_at,
                    meta.date_source,
                    meta.file_size,
                    still_p,
                    vid_p,
                ],
            );
            return;
        }
        if attempt < 4 && path.exists() {
            thread::sleep(Duration::from_millis(5));
        } else {
            return;
        }
    }
}

fn delete_path(conn: &Connection, path: &Path) {
    let db_path = path_to_db_string(path);
    let _ = conn.execute(
        "DELETE FROM media_items
         WHERE lower(replace(file_path, '\\', '/')) = lower(replace(?1, '\\', '/'))",
        params![db_path],
    );
}

fn handle_event(conn: &Connection, event: Event) {
    match event.kind {
        EventKind::Remove(_) => {
            for p in &event.paths {
                delete_path(conn, p);
            }
        }
        _ => {
            for p in &event.paths {
                if p.exists() && p.is_file() {
                    upsert_path(conn, p);
                } else if !p.exists() {
                    delete_path(conn, p);
                }
            }
        }
    }
}

pub fn run_watch(watch_dir: &Path, db_path: &Path, ready_file: &Path) -> Result<(), String> {
    let watch_abs = to_clean_abs_path(watch_dir);
    let conn = open_db(db_path)?;

    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    })
    .map_err(|e| format!("failed to create filesystem watcher: {e}"))?;

    watcher
        .watch(&watch_abs, RecursiveMode::Recursive)
        .map_err(|e| format!("failed to watch {}: {e}", watch_abs.display()))?;

    if let Some(parent) = ready_file.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create ready-file parent dir: {e}"))?;
        }
    }
    std::fs::write(ready_file, "ready")
        .map_err(|e| format!("failed to write ready file: {e}"))?;

    // Process real-time filesystem events until terminated
    for res in rx {
        if let Ok(event) = res {
            handle_event(&conn, event);
        }
    }
    Ok(())
}
