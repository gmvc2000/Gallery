use crate::db::{open_db, path_to_db_string, to_clean_abs_path};
use rayon::prelude::*;
use rusqlite::params;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const PARTIAL_WINDOW: u64 = 65_536;

fn partial_blake3(path: &Path, size: u64) -> Result<(String, bool), String> {
    let mut f = File::open(path).map_err(|e| format!("open {} failed: {e}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    if size <= PARTIAL_WINDOW * 2 {
        let mut buf = vec![0u8; size as usize];
        f.read_exact(&mut buf)
            .map_err(|e| format!("read {} failed: {e}", path.display()))?;
        hasher.update(&buf);
        return Ok((hasher.finalize().to_hex().to_string(), true));
    }
    let mut head = vec![0u8; PARTIAL_WINDOW as usize];
    f.read_exact(&mut head)
        .map_err(|e| format!("read head {} failed: {e}", path.display()))?;
    hasher.update(&head);

    f.seek(SeekFrom::End(-(PARTIAL_WINDOW as i64)))
        .map_err(|e| format!("seek tail {} failed: {e}", path.display()))?;
    let mut tail = vec![0u8; PARTIAL_WINDOW as usize];
    f.read_exact(&mut tail)
        .map_err(|e| format!("read tail {} failed: {e}", path.display()))?;
    hasher.update(&tail);

    Ok((hasher.finalize().to_hex().to_string(), false))
}

fn full_blake3(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("open {} failed: {e}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("read {} failed: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

pub fn run_dedup(
    corpus_dir: &Path,
    db_path: &Path,
    out_json_path: &Path,
) -> Result<usize, String> {
    let corpus_abs = to_clean_abs_path(corpus_dir);

    // Stage 1: Group all files by exact file size
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for entry in WalkDir::new(&corpus_abs).follow_links(false) {
        let entry = entry.map_err(|e| format!("walkdir error: {e}"))?;
        if entry.file_type().is_file() {
            let sz = entry
                .metadata()
                .map_err(|e| format!("metadata error: {e}"))?
                .len();
            by_size.entry(sz).or_default().push(entry.into_path());
        }
    }

    let size_candidates: Vec<(PathBuf, u64)> = by_size
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .flat_map(|(sz, paths)| paths.into_iter().map(move |p| (p, sz)))
        .collect();

    // Stage 2: Partial BLAKE3 (first 64KB + last 64KB) in parallel
    let partial_results: Vec<Result<(PathBuf, u64, String, bool), String>> = size_candidates
        .into_par_iter()
        .map(|(p, sz)| {
            let (h, is_full) = partial_blake3(&p, sz)?;
            Ok((p, sz, h, is_full))
        })
        .collect();

    let mut by_partial: HashMap<(u64, String), Vec<(PathBuf, Option<String>)>> = HashMap::new();
    for res in partial_results {
        let (p, sz, h, is_full) = res?;
        let full_opt = if is_full { Some(h.clone()) } else { None };
        by_partial.entry((sz, h)).or_default().push((p, full_opt));
    }

    let full_candidates: Vec<(PathBuf, Option<String>)> = by_partial
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .flat_map(|(_, v)| v.into_iter())
        .collect();

    // Stage 3: Full BLAKE3 in parallel (reusing hash for files <= 128KB already fully hashed)
    let full_results: Vec<Result<(PathBuf, String), String>> = full_candidates
        .into_par_iter()
        .map(|(p, maybe_full)| {
            let h = match maybe_full {
                Some(existing) => existing,
                None => full_blake3(&p)?,
            };
            Ok((p, h))
        })
        .collect();

    let mut by_full: HashMap<String, Vec<PathBuf>> = HashMap::new();
    let mut persisted_hashes: Vec<(String, String)> = Vec::new();
    for res in full_results {
        let (p, h) = res?;
        let abs = to_clean_abs_path(&p);
        persisted_hashes.push((path_to_db_string(&abs), h.clone()));
        by_full.entry(h).or_default().push(abs);
    }

    // Persist computed BLAKE3 hashes into SQLite WAL DB
    let mut conn = open_db(db_path)?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("failed to begin dedup tx: {e}"))?;
    {
        let mut stmt = tx
            .prepare(
                "UPDATE media_items SET blake3_hash = ?1
                 WHERE lower(replace(file_path, '\\', '/')) = lower(replace(?2, '\\', '/'))",
            )
            .map_err(|e| format!("prepare dedup update failed: {e}"))?;
        for (db_path_str, hash) in &persisted_hashes {
            stmt.execute(params![hash, db_path_str])
                .map_err(|e| format!("dedup hash update failed: {e}"))?;
        }
    }
    tx.commit()
        .map_err(|e| format!("failed to commit dedup tx: {e}"))?;

    // Build sorted relative forward-slash duplicate groups
    let mut groups: Vec<Vec<String>> = by_full
        .into_values()
        .filter(|g| g.len() > 1)
        .map(|paths| {
            let mut rels: Vec<String> = paths
                .into_iter()
                .map(|abs| {
                    abs.strip_prefix(&corpus_abs)
                        .unwrap_or(&abs)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            rels.sort();
            rels
        })
        .collect();
    groups.sort();

    if let Some(parent) = out_json_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create dedup output parent dir: {e}"))?;
        }
    }
    let json = serde_json::to_string_pretty(&groups)
        .map_err(|e| format!("failed to serialize dedup groups: {e}"))?;
    std::fs::write(out_json_path, json)
        .map_err(|e| format!("failed to write {}: {e}", out_json_path.display()))?;

    Ok(groups.len())
}
