use crate::db::{open_db, path_to_db_string, to_clean_abs_path};
use crate::metadata::{
    extract_file_meta_with_stat, is_live_still_ext, is_mov_ext, FileKind, FileMeta,
};
use rayon::prelude::*;
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

struct ScannedFile {
    abs_path: PathBuf,
    db_path: String,
    parent_lower: String,
    stem_lower: String,
    is_live_still: bool,
    is_mov: bool,
    meta: FileMeta,
}

pub fn run_index(corpus_dir: &Path, db_path: &Path) -> Result<usize, String> {
    let corpus_abs = to_clean_abs_path(corpus_dir);
    let mut entries: Vec<(PathBuf, i64, i64)> = Vec::with_capacity(2048);
    for entry in WalkDir::new(&corpus_abs).follow_links(false) {
        let entry = entry.map_err(|e| format!("walkdir error: {e}"))?;
        if entry.file_type().is_file() {
            let (sz, mtime) = entry
                .metadata()
                .map(|m| {
                    let mt = m
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(1);
                    (m.len() as i64, mt)
                })
                .unwrap_or((0, 1));
            entries.push((entry.into_path(), sz, mtime));
        }
    }

    // Parallel pure-Rust metadata extraction across all discovered files
    let scanned: Vec<ScannedFile> = entries
        .into_par_iter()
        .filter_map(|(p, sz, mtime)| {
            let meta = extract_file_meta_with_stat(&p, sz, mtime)?;
            let abs_path = to_clean_abs_path(&p);
            let db_path = path_to_db_string(&abs_path);
            let parent_lower = abs_path
                .parent()
                .map(|d| d.to_string_lossy().replace('\\', "/").to_lowercase())
                .unwrap_or_default();
            let stem_lower = abs_path
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let is_live_still = is_live_still_ext(&abs_path);
            let is_mov = is_mov_ext(&abs_path);
            Some(ScannedFile {
                abs_path,
                db_path,
                parent_lower,
                stem_lower,
                is_live_still,
                is_mov,
                meta,
            })
        })
        .collect();

    // Index pairing pass 1: Apple ContentIdentifier (EXIF Apple MakerNote 0x0011 <-> QuickTime com.apple.quicktime.content.identifier)
    let mut mov_by_cid: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, sf) in scanned.iter().enumerate() {
        if sf.is_mov {
            if let Some(cid) = &sf.meta.content_id {
                mov_by_cid
                    .entry(cid.to_ascii_lowercase())
                    .or_default()
                    .push(idx);
            }
        }
    }

    let mut paired_still_to_mov: HashMap<usize, usize> = HashMap::new();
    let mut paired_movs: HashSet<usize> = HashSet::new();

    for (idx, sf) in scanned.iter().enumerate() {
        if sf.meta.kind == FileKind::Photo {
            if let Some(cid) = &sf.meta.content_id {
                if let Some(cands) = mov_by_cid.get(&cid.to_ascii_lowercase()) {
                    // Prefer same-folder match first, otherwise any unpaired MOV with matching ContentIdentifier
                    let chosen = cands
                        .iter()
                        .copied()
                        .find(|&m| !paired_movs.contains(&m) && scanned[m].parent_lower == sf.parent_lower)
                        .or_else(|| cands.iter().copied().find(|&m| !paired_movs.contains(&m)));
                    if let Some(mov_idx) = chosen {
                        paired_still_to_mov.insert(idx, mov_idx);
                        paired_movs.insert(mov_idx);
                    }
                }
            }
        }
    }

    // Index pairing pass 2: Same-folder + identical-stem fallback (.heic/.heif/.jpg/.jpeg + .mov)
    let mut mov_by_folder_stem: HashMap<(String, String), usize> = HashMap::new();
    for (idx, sf) in scanned.iter().enumerate() {
        if sf.is_mov && !paired_movs.contains(&idx) {
            mov_by_folder_stem
                .entry((sf.parent_lower.clone(), sf.stem_lower.clone()))
                .or_insert(idx);
        }
    }

    for (idx, sf) in scanned.iter().enumerate() {
        if sf.is_live_still && !paired_still_to_mov.contains_key(&idx) {
            let key = (sf.parent_lower.clone(), sf.stem_lower.clone());
            if let Some(&mov_idx) = mov_by_folder_stem.get(&key) {
                if !paired_movs.contains(&mov_idx) {
                    paired_still_to_mov.insert(idx, mov_idx);
                    paired_movs.insert(mov_idx);
                }
            }
        }
    }

    // Persist into SQLite WAL database in a single transaction
    let mut conn = open_db(db_path)?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("failed to begin sqlite tx: {e}"))?;
    let mut inserted = 0usize;
    {
        let mut stmt = tx
            .prepare(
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
            )
            .map_err(|e| format!("prepare insert failed: {e}"))?;

        for (idx, sf) in scanned.iter().enumerate() {
            if paired_movs.contains(&idx) {
                // Paired Live Photo .mov is omitted as a standalone row
                continue;
            }
            if let Some(&mov_idx) = paired_still_to_mov.get(&idx) {
                let mov_sf = &scanned[mov_idx];
                stmt.execute(params![
                    sf.db_path,
                    "live_photo",
                    sf.meta.captured_at,
                    sf.meta.date_source,
                    sf.meta.file_size,
                    sf.db_path,
                    mov_sf.db_path,
                ])
                .map_err(|e| format!("insert live_photo failed: {e}"))?;
                inserted += 1;
            } else {
                let (mtype, still_p, vid_p) = match sf.meta.kind {
                    FileKind::Photo => ("photo", Some(sf.db_path.as_str()), None),
                    FileKind::Video => ("video", None, Some(sf.db_path.as_str())),
                };
                stmt.execute(params![
                    sf.db_path,
                    mtype,
                    sf.meta.captured_at,
                    sf.meta.date_source,
                    sf.meta.file_size,
                    still_p,
                    vid_p,
                ])
                .map_err(|e| format!("insert media item failed: {e}"))?;
                inserted += 1;
            }
            let _ = &sf.abs_path;
        }
    }
    tx.commit()
        .map_err(|e| format!("failed to commit index tx: {e}"))?;
    Ok(inserted)
}
