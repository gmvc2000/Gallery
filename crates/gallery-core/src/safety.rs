use crate::db::{open_db, path_to_db_string, to_clean_abs_path};
use crate::metadata::{extract_file_meta, FileKind};
use rusqlite::{params, OptionalExtension};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run_trash_test(files: &[PathBuf]) -> Result<(), String> {
    if files.is_empty() {
        return Err("no files supplied to trash-test".to_string());
    }
    let clean_paths: Vec<PathBuf> = files.iter().map(|p| to_clean_abs_path(p)).collect();
    trash::delete_all(&clean_paths).map_err(|e| format!("trash::delete_all failed: {e}"))?;
    Ok(())
}

pub fn run_sibling_test(original_path: &Path, db_path: &Path) -> Result<PathBuf, String> {
    let orig_abs = to_clean_abs_path(original_path);
    if !orig_abs.exists() {
        return Err(format!("original file not found: {}", orig_abs.display()));
    }
    let conn = open_db(db_path)?;
    let orig_db_str = path_to_db_string(&orig_abs);

    // Ensure original row exists in media_items
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM media_items
             WHERE lower(replace(file_path, '\\', '/')) = lower(replace(?1, '\\', '/'))",
            params![orig_db_str],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("query original row failed: {e}"))?;

    let orig_id = match existing_id {
        Some(id) => id,
        None => {
            let meta = extract_file_meta(&orig_abs)
                .ok_or_else(|| format!("unsupported media file: {}", orig_abs.display()))?;
            let (mtype, still_p, vid_p) = match meta.kind {
                FileKind::Photo => ("photo", Some(orig_db_str.as_str()), None),
                FileKind::Video => ("video", None, Some(orig_db_str.as_str())),
            };
            conn.execute(
                "INSERT INTO media_items (
                    file_path, media_type, captured_at, date_source, file_size,
                    blake3_hash, still_path, video_path, thumb_path, parent_id
                ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, NULL, NULL)",
                params![
                    orig_db_str,
                    mtype,
                    meta.captured_at,
                    meta.date_source,
                    meta.file_size,
                    still_p,
                    vid_p,
                ],
            )
            .map_err(|e| format!("insert original row failed: {e}"))?;
            conn.last_insert_rowid()
        }
    };

    // Create sibling `<stem>_ai_edit.png` in the same folder without modifying the original
    let parent_dir = orig_abs
        .parent()
        .ok_or_else(|| "original file has no parent directory".to_string())?;
    let stem = orig_abs
        .file_stem()
        .ok_or_else(|| "original file has no stem".to_string())?
        .to_string_lossy();
    let sibling_abs = parent_dir.join(format!("{stem}_ai_edit.png"));

    let out = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&orig_abs)
        .args(["-frames:v", "1", "-vf", "hue=s=1.1"])
        .arg(&sibling_abs)
        .output()
        .map_err(|e| format!("failed to spawn ffmpeg for sibling edit: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ffmpeg sibling edit failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let sib_meta = extract_file_meta(&sibling_abs)
        .ok_or_else(|| "failed to extract sibling metadata".to_string())?;
    let sib_db_str = path_to_db_string(&sibling_abs);
    conn.execute(
        "INSERT INTO media_items (
            file_path, media_type, captured_at, date_source, file_size,
            blake3_hash, still_path, video_path, thumb_path, parent_id
        ) VALUES (?1, 'photo', ?2, ?3, ?4, NULL, ?1, NULL, NULL, ?5)
        ON CONFLICT(file_path) DO UPDATE SET
            captured_at = excluded.captured_at,
            date_source = excluded.date_source,
            file_size = excluded.file_size,
            parent_id = excluded.parent_id",
        params![
            sib_db_str,
            sib_meta.captured_at,
            sib_meta.date_source,
            sib_meta.file_size,
            orig_id,
        ],
    )
    .map_err(|e| format!("insert sibling row failed: {e}"))?;

    Ok(sibling_abs)
}
