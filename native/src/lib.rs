mod db;
mod metadata;

use napi::bindgen_prelude::*;
use napi_derive::napi;
use notify::event::{ModifyKind, RenameMode};
use notify::{Config, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rayon::prelude::*;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::Mutex;
use std::time::Duration;
use walkdir::WalkDir;

use crate::db::open_wal_db;
use crate::metadata::{extract_metadata, normalize_abs_path, FileMeta, MediaKind};

static UI_DB_CONN: Mutex<Option<(String, Connection)>> = Mutex::new(None);

#[napi(object)]
pub struct IndexSummary {
    pub total_files: u32,
    pub inserted_rows: u32,
    pub live_pairs: u32,
}

#[napi(object)]
pub struct DedupSummary {
    pub scanned_files: u32,
    pub size_candidates: u32,
    pub partial_candidates: u32,
    pub duplicate_groups: u32,
}

#[napi(object)]
pub struct SiblingResult {
    pub orig_id: i64,
    pub sibling_id: i64,
    pub sibling_path: String,
}

#[napi(object)]
pub struct MediaRow {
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

#[napi]
pub fn index_corpus(corpus_dir: String, db_path: String) -> Result<IndexSummary> {
    let paths: Vec<PathBuf> = WalkDir::new(&corpus_dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect();

    let metas: Vec<FileMeta> = paths
        .par_iter()
        .filter_map(|p| extract_metadata(p))
        .collect();

    let total_files = metas.len() as u32;

    // Split stills vs videos for Live Photo pairing
    let mut photos: Vec<usize> = Vec::new();
    let mut videos: Vec<usize> = Vec::new();
    for (idx, m) in metas.iter().enumerate() {
        match m.kind {
            MediaKind::Photo => photos.push(idx),
            MediaKind::Video => videos.push(idx),
        }
    }

    let mut paired_photos: HashSet<usize> = HashSet::new();
    let mut paired_videos: HashSet<usize> = HashSet::new();
    let mut live_pairs: Vec<(usize, usize)> = Vec::new();

    // Pass 1: Match Apple ContentIdentifier (MakerNote 0x0011 <-> QuickTime com.apple.quicktime.content.identifier)
    let mut video_by_cid: HashMap<String, Vec<usize>> = HashMap::new();
    for &vi in &videos {
        if metas[vi].ext_lower == "mov" {
            if let Some(ref cid) = metas[vi].content_id {
                video_by_cid
                    .entry(cid.to_ascii_lowercase())
                    .or_default()
                    .push(vi);
            }
        }
    }

    for &pi in &photos {
        if let Some(ref cid) = metas[pi].content_id {
            let key = cid.to_ascii_lowercase();
            if let Some(vlist) = video_by_cid.get(&key) {
                // Prefer same-folder match first, otherwise first unpaired video with same ContentIdentifier
                let chosen = vlist
                    .iter()
                    .copied()
                    .find(|&vi| !paired_videos.contains(&vi) && metas[vi].folder_key == metas[pi].folder_key)
                    .or_else(|| vlist.iter().copied().find(|&vi| !paired_videos.contains(&vi)));
                if let Some(vi) = chosen {
                    paired_photos.insert(pi);
                    paired_videos.insert(vi);
                    live_pairs.push((pi, vi));
                }
            }
        }
    }

    // Pass 2: Same-folder identical-stem pairing for .heic/.heif/.jpg/.jpeg + .mov
    let mut video_by_folder_stem: HashMap<(String, String), usize> = HashMap::new();
    for &vi in &videos {
        if !paired_videos.contains(&vi) && metas[vi].ext_lower == "mov" {
            video_by_folder_stem
                .entry((metas[vi].folder_key.clone(), metas[vi].stem_key.clone()))
                .or_insert(vi);
        }
    }

    for &pi in &photos {
        if paired_photos.contains(&pi) {
            continue;
        }
        if matches!(metas[pi].ext_lower.as_str(), "heic" | "heif" | "jpg" | "jpeg") {
            let key = (metas[pi].folder_key.clone(), metas[pi].stem_key.clone());
            if let Some(&vi) = video_by_folder_stem.get(&key) {
                if !paired_videos.contains(&vi) {
                    paired_photos.insert(pi);
                    paired_videos.insert(vi);
                    live_pairs.push((pi, vi));
                }
            }
        }
    }

    let mut conn = open_wal_db(&db_path)
        .map_err(|e| Error::from_reason(format!("Failed to open SQLite DB: {e}")))?;

    let tx = conn
        .transaction()
        .map_err(|e| Error::from_reason(format!("Transaction start failed: {e}")))?;

    let mut inserted_rows: u32 = 0;
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT OR REPLACE INTO media_items
                 (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, NULL, NULL)",
            )
            .map_err(|e| Error::from_reason(format!("Prepare insert failed: {e}")))?;

        // Insert Live Photo pairs (one row per pair; paired .mov omitted as standalone)
        for &(pi, vi) in &live_pairs {
            let p = &metas[pi];
            let v = &metas[vi];
            stmt.execute(params![
                p.abs_path,
                "live_photo",
                p.captured_at,
                p.date_source,
                p.file_size,
                p.abs_path,
                v.abs_path,
            ])
            .map_err(|e| Error::from_reason(format!("Insert live_photo failed: {e}")))?;
            inserted_rows += 1;
        }

        // Insert unpaired photos
        for &pi in &photos {
            if paired_photos.contains(&pi) {
                continue;
            }
            let p = &metas[pi];
            stmt.execute(params![
                p.abs_path,
                "photo",
                p.captured_at,
                p.date_source,
                p.file_size,
                p.abs_path,
                Option::<String>::None,
            ])
            .map_err(|e| Error::from_reason(format!("Insert photo failed: {e}")))?;
            inserted_rows += 1;
        }

        // Insert unpaired videos
        for &vi in &videos {
            if paired_videos.contains(&vi) {
                continue;
            }
            let v = &metas[vi];
            stmt.execute(params![
                v.abs_path,
                "video",
                v.captured_at,
                v.date_source,
                v.file_size,
                Option::<String>::None,
                v.abs_path,
            ])
            .map_err(|e| Error::from_reason(format!("Insert video failed: {e}")))?;
            inserted_rows += 1;
        }
    }

    tx.commit()
        .map_err(|e| Error::from_reason(format!("Commit failed: {e}")))?;

    Ok(IndexSummary {
        total_files,
        inserted_rows,
        live_pairs: live_pairs.len() as u32,
    })
}

fn partial_blake3(path: &Path, size: u64) -> std::io::Result<String> {
    const CHUNK: usize = 65_536;
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    if size <= (CHUNK * 2) as u64 {
        let mut buf = Vec::with_capacity(size as usize);
        f.read_to_end(&mut buf)?;
        hasher.update(&buf);
    } else {
        let mut buf = vec![0u8; CHUNK];
        f.read_exact(&mut buf)?;
        hasher.update(&buf);
        f.seek(SeekFrom::End(-(CHUNK as i64)))?;
        f.read_exact(&mut buf)?;
        hasher.update(&buf);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn full_blake3(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[napi]
pub fn dedup_corpus(
    corpus_dir: String,
    db_path: String,
    out_json_path: String,
) -> Result<DedupSummary> {
    let corpus_root = PathBuf::from(&corpus_dir);
    let corpus_norm = normalize_abs_path(&corpus_root);
    let corpus_prefix = if corpus_norm.ends_with('/') {
        corpus_norm.clone()
    } else {
        format!("{corpus_norm}/")
    };

    // Stage 1: Walk files and group by exact file size
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut scanned_files: u32 = 0;

    for entry in WalkDir::new(&corpus_root).into_iter().filter_map(|e| e.ok()) {
        if entry.file_type().is_file() {
            if let Ok(md) = entry.metadata() {
                scanned_files += 1;
                by_size.entry(md.len()).or_default().push(entry.into_path());
            }
        }
    }

    let size_candidates: Vec<(PathBuf, u64)> = by_size
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .flat_map(|(sz, paths)| paths.into_iter().map(move |p| (p, sz)))
        .collect();
    let size_cand_count = size_candidates.len() as u32;

    // Stage 2a: Parallel partial BLAKE3 (first 64KB + last 64KB)
    let partials: Vec<(PathBuf, u64, String)> = size_candidates
        .par_iter()
        .filter_map(|(p, sz)| {
            partial_blake3(p, *sz)
                .ok()
                .map(|h| (p.clone(), *sz, h))
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    for (p, sz, ph) in partials {
        by_partial.entry((sz, ph)).or_default().push(p);
    }

    let partial_candidates: Vec<PathBuf> = by_partial
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .flat_map(|(_, paths)| paths)
        .collect();
    let partial_cand_count = partial_candidates.len() as u32;

    // Stage 2b: Parallel full BLAKE3
    let full_hashes: Vec<(String, String, String)> = partial_candidates
        .par_iter()
        .filter_map(|p| {
            let hash = full_blake3(p).ok()?;
            let abs = normalize_abs_path(p);
            let rel = if abs
                .to_ascii_lowercase()
                .starts_with(&corpus_prefix.to_ascii_lowercase())
            {
                abs[corpus_prefix.len()..].to_string()
            } else {
                p.strip_prefix(&corpus_root)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| abs.clone())
            };
            Some((abs, rel, hash))
        })
        .collect();

    // Persist blake3_hash to SQLite
    let mut conn = open_wal_db(&db_path)
        .map_err(|e| Error::from_reason(format!("Open DB for dedup failed: {e}")))?;
    {
        let tx = conn
            .transaction()
            .map_err(|e| Error::from_reason(format!("Dedup tx failed: {e}")))?;
        {
            let mut stmt = tx
                .prepare_cached("UPDATE media_items SET blake3_hash = ?1 WHERE file_path = ?2")
                .map_err(|e| Error::from_reason(format!("Prepare dedup update failed: {e}")))?;
            for (abs, _, hash) in &full_hashes {
                let _ = stmt.execute(params![hash, abs]);
            }
        }
        tx.commit()
            .map_err(|e| Error::from_reason(format!("Dedup commit failed: {e}")))?;
    }

    let mut by_full: HashMap<String, Vec<String>> = HashMap::new();
    for (_, rel, hash) in full_hashes {
        by_full.entry(hash).or_default().push(rel);
    }

    let mut groups: Vec<Vec<String>> = by_full
        .into_values()
        .filter(|g| g.len() >= 2)
        .map(|mut g| {
            g.sort();
            g
        })
        .collect();
    groups.sort();

    if let Some(parent) = Path::new(&out_json_path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    let json = serde_json::to_string_pretty(&groups)
        .map_err(|e| Error::from_reason(format!("JSON serialize failed: {e}")))?;
    fs::write(&out_json_path, json)
        .map_err(|e| Error::from_reason(format!("Write dedup JSON failed: {e}")))?;

    Ok(DedupSummary {
        scanned_files,
        size_candidates: size_cand_count,
        partial_candidates: partial_cand_count,
        duplicate_groups: groups.len() as u32,
    })
}

fn upsert_single_path(conn: &Connection, path: &Path) {
    // Brief retry in case Copy-Item has not yet released the file handle
    let mut meta = extract_metadata(path);
    if meta.is_none() && path.exists() {
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(10));
            meta = extract_metadata(path);
            if meta.is_some() {
                break;
            }
        }
    }
    if let Some(m) = meta {
        let (mtype, still_p, video_p) = match m.kind {
            MediaKind::Photo => ("photo", Some(m.abs_path.as_str()), None),
            MediaKind::Video => ("video", None, Some(m.abs_path.as_str())),
        };
        let _ = conn.execute(
            "INSERT OR REPLACE INTO media_items
             (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, NULL, NULL)",
            params![
                m.abs_path,
                mtype,
                m.captured_at,
                m.date_source,
                m.file_size,
                still_p,
                video_p
            ],
        );
    }
}

fn delete_single_path(conn: &Connection, path: &Path) {
    let norm = normalize_abs_path(path);
    let _ = conn.execute(
        "DELETE FROM media_items WHERE file_path = ?1 OR LOWER(REPLACE(file_path, '\\', '/')) = LOWER(?1)",
        params![norm],
    );
}

#[napi]
pub fn watch_directory(watch_dir: String, db_path: String, ready_file: String) -> Result<()> {
    let conn = open_wal_db(&db_path)
        .map_err(|e| Error::from_reason(format!("Open watch DB failed: {e}")))?;

    let (tx, rx) = channel();
    let mut watcher = RecommendedWatcher::new(
        move |res| {
            let _ = tx.send(res);
        },
        Config::default(),
    )
    .map_err(|e| Error::from_reason(format!("Watcher init failed: {e}")))?;

    watcher
        .watch(Path::new(&watch_dir), RecursiveMode::Recursive)
        .map_err(|e| Error::from_reason(format!("Watcher watch failed: {e}")))?;

    if let Some(parent) = Path::new(&ready_file).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    fs::write(&ready_file, "ready")
        .map_err(|e| Error::from_reason(format!("Write ready file failed: {e}")))?;

    while let Ok(evt_res) = rx.recv() {
        if let Ok(evt) = evt_res {
            match evt.kind {
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)) if evt.paths.len() >= 2 => {
                    delete_single_path(&conn, &evt.paths[0]);
                    if evt.paths[1].exists() {
                        upsert_single_path(&conn, &evt.paths[1]);
                    }
                }
                EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                    for p in &evt.paths {
                        if !p.exists() {
                            delete_single_path(&conn, p);
                        }
                    }
                }
                _ => {
                    for p in &evt.paths {
                        if p.exists() && p.is_file() {
                            upsert_single_path(&conn, p);
                        } else if !p.exists() {
                            delete_single_path(&conn, p);
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

#[napi]
pub fn trash_files(paths: Vec<String>) -> Result<u32> {
    let valid: Vec<PathBuf> = paths
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    let count = valid.len() as u32;
    trash::delete_all(&valid)
        .map_err(|e| Error::from_reason(format!("Recycle Bin trash failed: {e}")))?;
    Ok(count)
}

// Valid minimal 1x1 RGB PNG (no external codec dependency needed for sibling edit creation)
const MINIMAL_VALID_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
    0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, // IHDR length + type
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, // 1x1
    0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE, // 8-bit RGB + CRC
    0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, // IDAT
    0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00,
    0x18, 0xDD, 0x8D, 0xB0, // IDAT CRC
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, // IEND
    0xAE, 0x42, 0x60, 0x82, // IEND CRC
];

#[napi]
pub fn create_sibling_edit(orig_path: String, db_path: String) -> Result<SiblingResult> {
    let orig = PathBuf::from(&orig_path);
    if !orig.exists() {
        return Err(Error::from_reason(format!(
            "Original file not found: {orig_path}"
        )));
    }
    let conn = open_wal_db(&db_path)
        .map_err(|e| Error::from_reason(format!("Open DB failed: {e}")))?;

    let orig_norm = normalize_abs_path(&orig);

    // Ensure original row exists in media_items without touching original file bytes
    let existing_id: Option<i64> = conn
        .query_row(
            "SELECT id FROM media_items WHERE file_path = ?1 OR LOWER(REPLACE(file_path, '\\', '/')) = LOWER(?1) LIMIT 1",
            params![orig_norm],
            |row| row.get(0),
        )
        .ok();

    let orig_id = if let Some(id) = existing_id {
        id
    } else {
        let meta = extract_metadata(&orig)
            .ok_or_else(|| Error::from_reason("Failed to extract original metadata"))?;
        conn.execute(
            "INSERT INTO media_items (file_path, media_type, captured_at, date_source, file_size, still_path)
             VALUES (?1, 'photo', ?2, ?3, ?4, ?1)",
            params![meta.abs_path, meta.captured_at, meta.date_source, meta.file_size],
        )
        .map_err(|e| Error::from_reason(format!("Insert original failed: {e}")))?;
        conn.last_insert_rowid()
    };

    let stem = orig
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());
    let parent_dir = orig
        .parent()
        .ok_or_else(|| Error::from_reason("Original path has no parent directory"))?;
    let sibling_file = parent_dir.join(format!("{stem}_ai_edit.png"));
    fs::write(&sibling_file, MINIMAL_VALID_PNG)
        .map_err(|e| Error::from_reason(format!("Write sibling edit failed: {e}")))?;

    let sib_meta = extract_metadata(&sibling_file)
        .ok_or_else(|| Error::from_reason("Failed to read sibling metadata"))?;

    conn.execute(
        "INSERT OR REPLACE INTO media_items
         (file_path, media_type, captured_at, date_source, file_size, still_path, parent_id)
         VALUES (?1, 'photo', ?2, ?3, ?4, ?1, ?5)",
        params![
            sib_meta.abs_path,
            sib_meta.captured_at,
            sib_meta.date_source,
            sib_meta.file_size,
            orig_id
        ],
    )
    .map_err(|e| Error::from_reason(format!("Insert sibling row failed: {e}")))?;
    let sibling_id = conn.last_insert_rowid();

    Ok(SiblingResult {
        orig_id,
        sibling_id,
        sibling_path: sib_meta.abs_path,
    })
}

fn with_ui_conn<T, F>(db_path: &str, f: F) -> Result<T>
where
    F: FnOnce(&Connection) -> rusqlite::Result<T>,
{
    let mut guard = UI_DB_CONN
        .lock()
        .map_err(|_| Error::from_reason("UI DB mutex poisoned"))?;
    let need_open = match guard.as_ref() {
        Some((p, _)) => p != db_path,
        None => true,
    };
    if need_open {
        let conn = Connection::open(db_path)
            .map_err(|e| Error::from_reason(format!("Failed to open timeline DB: {e}")))?;
        let _ = conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA cache_size = -16000;");
        *guard = Some((db_path.to_string(), conn));
    }
    let (_, conn) = guard.as_ref().unwrap();
    f(conn).map_err(|e| Error::from_reason(format!("SQLite query failed: {e}")))
}

#[napi]
pub fn get_timeline_count(db_path: String) -> Result<u32> {
    with_ui_conn(&db_path, |conn| {
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM media_items", [], |r| r.get(0))?;
        Ok(count.max(0) as u32)
    })
}

#[napi]
pub fn query_timeline_page(db_path: String, offset: u32, limit: u32) -> Result<Vec<MediaRow>> {
    with_ui_conn(&db_path, |conn| {
        let mut stmt = conn.prepare_cached(
            "SELECT id, file_path, media_type, captured_at, date_source, file_size,
                    still_path, video_path, thumb_path, parent_id
             FROM media_items
             ORDER BY captured_at DESC, id DESC
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit as i64, offset as i64], |r| {
            Ok(MediaRow {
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
        })?;
        let mut out = Vec::with_capacity(limit as usize);
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    })
}
