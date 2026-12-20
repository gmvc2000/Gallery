use chrono::{DateTime, NaiveDate, NaiveDateTime};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
}

#[derive(Debug, Clone)]
pub struct FileMeta {
    pub abs_path: String,
    pub folder_key: String,
    pub stem_key: String,
    pub ext_lower: String,
    pub kind: MediaKind,
    pub captured_at: i64,
    pub date_source: &'static str,
    pub file_size: i64,
    pub content_id: Option<String>,
}

pub fn normalize_abs_path(p: &Path) -> String {
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(p)
    };

    let mut clean = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other.as_os_str()),
        }
    }

    let mut s = clean.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    s
}

pub fn classify_extension(path: &Path) -> Option<(MediaKind, String)> {
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "webp" | "gif" | "bmp" | "tif" | "tiff" => {
            Some((MediaKind::Photo, ext))
        }
        "mov" | "mp4" | "m4v" | "webm" | "mkv" | "avi" => Some((MediaKind::Video, ext)),
        _ => None,
    }
}

pub fn extract_metadata(path: &Path) -> Option<FileMeta> {
    let (kind, ext_lower) = classify_extension(path)?;
    let md = fs::metadata(path).ok()?;
    if !md.is_file() {
        return None;
    }
    let file_size = md.len() as i64;
    let mtime_epoch = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1);

    let abs_path = normalize_abs_path(path);
    let folder_key = path
        .parent()
        .map(normalize_abs_path)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let stem_key = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    let mut date_opt: Option<(i64, &'static str)> = None;
    let mut content_id: Option<String> = None;

    match ext_lower.as_str() {
        "jpg" | "jpeg" => {
            if let Some((dt, cid)) = parse_jpeg_exif(path) {
                if let Some(ts) = dt {
                    date_opt = Some((ts, "exif"));
                }
                content_id = cid;
            }
        }
        "heic" | "heif" => {
            if let Some((dt, cid)) = parse_heic_exif(path) {
                if let Some(ts) = dt {
                    date_opt = Some((ts, "exif"));
                }
                content_id = cid;
            }
        }
        "mov" | "mp4" | "m4v" => {
            if let Some((dt, cid)) = parse_quicktime_metadata(path) {
                if let Some(ts) = dt {
                    date_opt = Some((ts, "quicktime"));
                }
                content_id = cid;
            }
        }
        _ => {}
    }

    if date_opt.is_none() {
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            if let Some(ts) = parse_filename_date(fname) {
                date_opt = Some((ts, "filename"));
            }
        }
    }

    let (captured_at, date_source) = date_opt.unwrap_or((mtime_epoch.max(1), "mtime"));

    Some(FileMeta {
        abs_path,
        folder_key,
        stem_key,
        ext_lower,
        kind,
        captured_at,
        date_source,
        file_size,
        content_id,
    })
}

fn read_prefix(path: &Path, max_bytes: usize) -> Option<Vec<u8>> {
    let mut f = File::open(path).ok()?;
    let mut buf = vec![0u8; max_bytes];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    Some(buf)
}

fn parse_jpeg_exif(path: &Path) -> Option<(Option<i64>, Option<String>)> {
    let data = read_prefix(path, 131_072)?;
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    while pos + 4 <= data.len() {
        if data[pos] != 0xFF {
            break;
        }
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1;
        }
        if pos >= data.len() {
            break;
        }
        let marker = data[pos];
        pos += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        if pos + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > data.len() {
            break;
        }
        if marker == 0xE1 && seg_len > 8 {
            let payload = &data[pos + 2..pos + seg_len];
            if payload.starts_with(b"Exif\0\0") {
                return Some(parse_tiff_exif(&payload[6..]));
            }
        }
        pos += seg_len;
    }
    None
}

fn parse_heic_exif(path: &Path) -> Option<(Option<i64>, Option<String>)> {
    let data = read_prefix(path, 262_144)?;
    // Search for embedded Exif\0\0 TIFF payload inside HEIC metadata boxes
    for i in 0..data.len().saturating_sub(14) {
        if &data[i..i + 6] == b"Exif\0\0" {
            let tiff = &data[i + 6..];
            if tiff.len() >= 8
                && ((&tiff[0..2] == b"MM" && tiff[2] == 0 && tiff[3] == 42)
                    || (&tiff[0..2] == b"II" && tiff[2] == 42 && tiff[3] == 0))
            {
                return Some(parse_tiff_exif(tiff));
            }
        }
    }
    None
}

fn read_u16(buf: &[u8], off: usize, be: bool) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(if be {
        u16::from_be_bytes([b[0], b[1]])
    } else {
        u16::from_le_bytes([b[0], b[1]])
    })
}

fn read_u32(buf: &[u8], off: usize, be: bool) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(if be {
        u32::from_be_bytes([b[0], b[1], b[2], b[3]])
    } else {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    })
}

fn parse_tiff_exif(tiff: &[u8]) -> (Option<i64>, Option<String>) {
    if tiff.len() < 8 {
        return (None, None);
    }
    let be = match &tiff[0..2] {
        b"MM" => true,
        b"II" => false,
        _ => return (None, None),
    };
    if read_u16(tiff, 2, be) != Some(42) {
        return (None, None);
    }
    let ifd0_off = match read_u32(tiff, 4, be) {
        Some(v) => v as usize,
        None => return (None, None),
    };

    let mut exif_ifd_off: Option<usize> = None;
    let mut fallback_dt: Option<i64> = None;

    if let Some(count) = read_u16(tiff, ifd0_off, be) {
        for i in 0..(count as usize) {
            let entry_off = ifd0_off + 2 + i * 12;
            if entry_off + 12 > tiff.len() {
                break;
            }
            let tag = read_u16(tiff, entry_off, be).unwrap_or(0);
            let cnt = read_u32(tiff, entry_off + 4, be).unwrap_or(0) as usize;
            let val_off = read_u32(tiff, entry_off + 8, be).unwrap_or(0) as usize;
            if tag == 0x8769 {
                if val_off < tiff.len() {
                    exif_ifd_off = Some(val_off);
                } else {
                    // Resilient fallback for shifted 32-bit offset in big-endian EXIF IFD0
                    let shifted = val_off >> 16;
                    if shifted >= 8 && shifted < tiff.len() {
                        exif_ifd_off = Some(shifted);
                    }
                }
            } else if tag == 0x0132 && cnt >= 19 && val_off + cnt <= tiff.len() {
                let s = String::from_utf8_lossy(&tiff[val_off..val_off + cnt]);
                fallback_dt = parse_exif_datetime(&s);
            }
        }
    }

    let mut dto: Option<i64> = None;
    let mut content_id: Option<String> = None;

    if let Some(eoff) = exif_ifd_off {
        if let Some(count) = read_u16(tiff, eoff, be) {
            for i in 0..(count as usize) {
                let entry_off = eoff + 2 + i * 12;
                if entry_off + 12 > tiff.len() {
                    break;
                }
                let tag = read_u16(tiff, entry_off, be).unwrap_or(0);
                let cnt = read_u32(tiff, entry_off + 4, be).unwrap_or(0) as usize;
                let val_off = read_u32(tiff, entry_off + 8, be).unwrap_or(0) as usize;
                if tag == 0x9003 && cnt >= 19 && val_off + cnt <= tiff.len() {
                    let s = String::from_utf8_lossy(&tiff[val_off..val_off + cnt]);
                    dto = parse_exif_datetime(&s);
                } else if tag == 0x927C && cnt > 16 && val_off + cnt <= tiff.len() {
                    content_id = parse_apple_makernote(&tiff[val_off..val_off + cnt]);
                }
            }
        }
    }

    (dto.or(fallback_dt), content_id)
}

fn parse_apple_makernote(mn: &[u8]) -> Option<String> {
    if mn.len() < 16 || !mn.starts_with(b"Apple iOS\0") {
        return None;
    }
    let be = match &mn[12..14] {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let count = read_u16(mn, 14, be)? as usize;
    for i in 0..count {
        let entry_off = 16 + i * 12;
        if entry_off + 12 > mn.len() {
            break;
        }
        let tag = read_u16(mn, entry_off, be)?;
        if tag == 0x0011 {
            let cnt = read_u32(mn, entry_off + 4, be)? as usize;
            let raw = if cnt <= 4 {
                &mn[entry_off + 8..entry_off + 8 + cnt]
            } else {
                let val_off = read_u32(mn, entry_off + 8, be)? as usize;
                if val_off + cnt > mn.len() {
                    return None;
                }
                &mn[val_off..val_off + cnt]
            };
            let s = String::from_utf8_lossy(raw)
                .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn parse_exif_datetime(raw: &str) -> Option<i64> {
    let trimmed = raw.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    if trimmed.len() < 19 {
        return None;
    }
    let dt = NaiveDateTime::parse_from_str(&trimmed[..19], "%Y:%m:%d %H:%M:%S").ok()?;
    let ts = dt.and_utc().timestamp();
    if ts > 0 {
        Some(ts)
    } else {
        None
    }
}

fn parse_quicktime_metadata(path: &Path) -> Option<(Option<i64>, Option<String>)> {
    let mut f = File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len();
    let mut pos = 0u64;
    let mut moov_bytes: Option<Vec<u8>> = None;

    // Seek across top-level ISO BMFF boxes so large mdat payloads are skipped cleanly
    let mut hdr = [0u8; 8];
    while pos + 8 <= file_len {
        f.seek(SeekFrom::Start(pos)).ok()?;
        f.read_exact(&mut hdr).ok()?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let box_type = &hdr[4..8];
        let (box_size, header_len) = if size32 == 1 {
            let mut ext = [0u8; 8];
            f.read_exact(&mut ext).ok()?;
            (u64::from_be_bytes(ext), 16u64)
        } else if size32 == 0 {
            (file_len - pos, 8u64)
        } else {
            (size32, 8u64)
        };
        if box_size < header_len || pos + box_size > file_len {
            break;
        }
        if box_type == b"moov" {
            let payload_len = (box_size - header_len) as usize;
            if payload_len <= 16 * 1024 * 1024 {
                let mut buf = vec![0u8; payload_len];
                f.read_exact(&mut buf).ok()?;
                moov_bytes = Some(buf);
            }
            break;
        }
        pos += box_size;
    }

    let moov = moov_bytes?;
    let mut qt_epoch: Option<i64> = None;
    let mut content_id: Option<String> = None;
    scan_moov_boxes(&moov, &mut qt_epoch, &mut content_id);
    Some((qt_epoch, content_id))
}

fn scan_moov_boxes(data: &[u8], qt_epoch: &mut Option<i64>, content_id: &mut Option<String>) {
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let box_type = &data[pos + 4..pos + 8];
        let (box_size, header_len) = if size32 == 1 && pos + 16 <= data.len() {
            let s64 = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]) as usize;
            (s64, 16usize)
        } else if size32 == 0 {
            (data.len() - pos, 8usize)
        } else {
            (size32, 8usize)
        };
        if box_size < header_len || pos + box_size > data.len() {
            break;
        }
        let payload = &data[pos + header_len..pos + box_size];
        match box_type {
            b"mvhd" => {
                if qt_epoch.is_none() {
                    if let Some(ts) = parse_mvhd_creation_time(payload) {
                        *qt_epoch = Some(ts);
                    }
                }
            }
            b"meta" => {
                parse_qt_meta_box(payload, qt_epoch, content_id);
            }
            b"udta" => {
                scan_moov_boxes(payload, qt_epoch, content_id);
            }
            _ => {}
        }
        pos += box_size;
    }
}

fn parse_mvhd_creation_time(payload: &[u8]) -> Option<i64> {
    if payload.len() < 8 {
        return None;
    }
    const QT_EPOCH_DELTA: u64 = 2_082_844_800; // 1904-01-01 -> 1970-01-01
    let version = payload[0];
    let qt_secs = if version == 0 && payload.len() >= 8 {
        u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as u64
    } else if version == 1 && payload.len() >= 12 {
        u64::from_be_bytes([
            payload[4],
            payload[5],
            payload[6],
            payload[7],
            payload[8],
            payload[9],
            payload[10],
            payload[11],
        ])
    } else {
        return None;
    };
    if qt_secs > QT_EPOCH_DELTA {
        Some((qt_secs - QT_EPOCH_DELTA) as i64)
    } else {
        None
    }
}

fn is_known_meta_child(tag: &[u8]) -> bool {
    matches!(tag, b"hdlr" | b"keys" | b"ilst" | b"mhdr" | b"ctry" | b"lang" | b"free")
}

fn parse_qt_meta_box(payload: &[u8], qt_epoch: &mut Option<i64>, content_id: &mut Option<String>) {
    // QuickTime .mov uses a plain container `meta` box; ISO BMFF .mp4 uses a 4-byte FullBox header
    let start = if payload.len() >= 8 && is_known_meta_child(&payload[4..8]) {
        0usize
    } else if payload.len() >= 12 && is_known_meta_child(&payload[8..12]) {
        4usize
    } else {
        return;
    };

    let mut keys: Vec<String> = Vec::new();
    let mut ilst_payload: Option<&[u8]> = None;

    let mut pos = start;
    while pos + 8 <= payload.len() {
        let sz = u32::from_be_bytes([payload[pos], payload[pos + 1], payload[pos + 2], payload[pos + 3]]) as usize;
        let btype = &payload[pos + 4..pos + 8];
        if sz < 8 || pos + sz > payload.len() {
            break;
        }
        let body = &payload[pos + 8..pos + sz];
        if btype == b"keys" && body.len() >= 8 {
            let entry_count = u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize;
            let mut kpos = 8usize;
            for _ in 0..entry_count {
                if kpos + 8 > body.len() {
                    break;
                }
                let ksize = u32::from_be_bytes([body[kpos], body[kpos + 1], body[kpos + 2], body[kpos + 3]]) as usize;
                if ksize < 8 || kpos + ksize > body.len() {
                    break;
                }
                let kname = String::from_utf8_lossy(&body[kpos + 8..kpos + ksize]).to_string();
                keys.push(kname);
                kpos += ksize;
            }
        } else if btype == b"ilst" {
            ilst_payload = Some(body);
        }
        pos += sz;
    }

    if let Some(ilst) = ilst_payload {
        let mut ipos = 0usize;
        while ipos + 8 <= ilst.len() {
            let isz = u32::from_be_bytes([ilst[ipos], ilst[ipos + 1], ilst[ipos + 2], ilst[ipos + 3]]) as usize;
            let key_idx = u32::from_be_bytes([ilst[ipos + 4], ilst[ipos + 5], ilst[ipos + 6], ilst[ipos + 7]]) as usize;
            if isz < 8 || ipos + isz > ilst.len() {
                break;
            }
            if key_idx >= 1 && key_idx <= keys.len() {
                let key_name = &keys[key_idx - 1];
                let item_body = &ilst[ipos + 8..ipos + isz];
                if let Some(val) = extract_ilst_data_utf8(item_body) {
                    if key_name.eq_ignore_ascii_case("com.apple.quicktime.content.identifier") {
                        let trimmed = val.trim().to_string();
                        if !trimmed.is_empty() {
                            *content_id = Some(trimmed);
                        }
                    } else if key_name.eq_ignore_ascii_case("com.apple.quicktime.creationdate") {
                        if let Ok(dt) = DateTime::parse_from_rfc3339(val.trim()) {
                            *qt_epoch = Some(dt.timestamp());
                        }
                    }
                }
            }
            ipos += isz;
        }
    }
}

fn extract_ilst_data_utf8(item_body: &[u8]) -> Option<String> {
    let mut pos = 0usize;
    while pos + 8 <= item_body.len() {
        let sz = u32::from_be_bytes([
            item_body[pos],
            item_body[pos + 1],
            item_body[pos + 2],
            item_body[pos + 3],
        ]) as usize;
        let btype = &item_body[pos + 4..pos + 8];
        if sz < 8 || pos + sz > item_body.len() {
            break;
        }
        if btype == b"data" && sz >= 16 {
            let val_bytes = &item_body[pos + 16..pos + sz];
            return Some(String::from_utf8_lossy(val_bytes).to_string());
        }
        pos += sz;
    }
    None
}

pub fn parse_filename_date(filename: &str) -> Option<i64> {
    let bytes = filename.as_bytes();
    if bytes.len() < 15 {
        return None;
    }
    for i in 0..=bytes.len() - 15 {
        if bytes[i..i + 8].iter().all(|b| b.is_ascii_digit())
            && matches!(bytes[i + 8], b'_' | b'-' | b' ')
            && bytes[i + 9..i + 15].iter().all(|b| b.is_ascii_digit())
        {
            let year: i32 = filename[i..i + 4].parse().ok()?;
            let month: u32 = filename[i + 4..i + 6].parse().ok()?;
            let day: u32 = filename[i + 6..i + 8].parse().ok()?;
            let hour: u32 = filename[i + 9..i + 11].parse().ok()?;
            let min: u32 = filename[i + 11..i + 13].parse().ok()?;
            let sec: u32 = filename[i + 13..i + 15].parse().ok()?;
            if (1970..=2100).contains(&year) {
                if let Some(date) = NaiveDate::from_ymd_opt(year, month, day) {
                    if let Some(dt) = date.and_hms_opt(hour, min, sec) {
                        return Some(dt.and_utc().timestamp());
                    }
                }
            }
        }
    }
    None
}
