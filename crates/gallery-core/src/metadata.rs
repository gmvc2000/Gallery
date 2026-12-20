use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Photo,
    Video,
}

#[derive(Debug, Clone)]
pub struct FileMeta {
    pub kind: FileKind,
    pub captured_at: i64,
    pub date_source: &'static str,
    pub file_size: i64,
    pub content_id: Option<String>,
}

pub fn classify_extension(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "heic" | "heif" | "webp" => Some(FileKind::Photo),
        "mov" | "mp4" | "m4v" => Some(FileKind::Video),
        _ => None,
    }
}

pub fn is_live_still_ext(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => matches!(
            ext.to_ascii_lowercase().as_str(),
            "heic" | "heif" | "jpg" | "jpeg"
        ),
        None => false,
    }
}

pub fn is_mov_ext(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => ext.eq_ignore_ascii_case("mov"),
        None => false,
    }
}

/// Convert civil UTC date/time to Unix epoch seconds (Howard Hinnant algorithm).
pub fn ymd_hms_to_unix(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<i64> {
    if !(1970..=2100).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe as i64 - 719468;
    let secs = days * 86400 + (hour as i64) * 3600 + (minute as i64) * 60 + (second as i64);
    if secs > 0 {
        Some(secs)
    } else {
        None
    }
}

/// Parse EXIF DateTimeOriginal `"YYYY:MM:DD HH:MM:SS"` or ISO-8601 `"YYYY-MM-DDTHH:MM:SS..."`.
fn parse_datetime_str(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    if b.len() < 19 {
        return None;
    }
    let parse_n = |slice: &[u8]| -> Option<u32> {
        let mut v = 0u32;
        for &c in slice {
            if !c.is_ascii_digit() {
                return None;
            }
            v = v * 10 + (c - b'0') as u32;
        }
        Some(v)
    };
    let y = parse_n(&b[0..4])? as i32;
    let mo = parse_n(&b[5..7])?;
    let d = parse_n(&b[8..10])?;
    let h = parse_n(&b[11..13])?;
    let mi = parse_n(&b[14..16])?;
    let sec = parse_n(&b[17..19])?;
    ymd_hms_to_unix(y, mo, d, h, mi, sec)
}

/// Parse filename pattern `YYYYMMDD_HHMMSS` or `YYYYMMDD-HHMMSS`.
pub fn parse_filename_date(name: &str) -> Option<i64> {
    let b = name.as_bytes();
    if b.len() < 15 {
        return None;
    }
    for i in 0..=(b.len() - 15) {
        if (b[i + 8] == b'_' || b[i + 8] == b'-')
            && b[i..i + 8].iter().all(|c| c.is_ascii_digit())
            && b[i + 9..i + 15].iter().all(|c| c.is_ascii_digit())
        {
            // Avoid matching inside a longer digit run
            if i > 0 && b[i - 1].is_ascii_digit() {
                continue;
            }
            if i + 15 < b.len() && b[i + 15].is_ascii_digit() {
                continue;
            }
            let digits = |s: &[u8]| -> u32 {
                s.iter().fold(0u32, |acc, &c| acc * 10 + (c - b'0') as u32)
            };
            let y = digits(&b[i..i + 4]) as i32;
            let mo = digits(&b[i + 4..i + 6]);
            let d = digits(&b[i + 6..i + 8]);
            let h = digits(&b[i + 9..i + 11]);
            let mi = digits(&b[i + 11..i + 13]);
            let sec = digits(&b[i + 13..i + 15]);
            if let Some(ts) = ymd_hms_to_unix(y, mo, d, h, mi, sec) {
                return Some(ts);
            }
        }
    }
    None
}

#[derive(Default)]
struct ParsedMeta {
    captured_at: Option<i64>,
    content_id: Option<String>,
}

fn read_u16(buf: &[u8], off: usize, be: bool) -> Option<u16> {
    let s = buf.get(off..off + 2)?;
    Some(if be {
        u16::from_be_bytes([s[0], s[1]])
    } else {
        u16::from_le_bytes([s[0], s[1]])
    })
}

fn read_u32(buf: &[u8], off: usize, be: bool) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    Some(if be {
        u32::from_be_bytes([s[0], s[1], s[2], s[3]])
    } else {
        u32::from_le_bytes([s[0], s[1], s[2], s[3]])
    })
}

fn parse_apple_makernote(mn: &[u8]) -> Option<String> {
    // Apple iOS MakerNote format:
    // bytes 0..10: "Apple iOS\0"
    // bytes 10..12: 0x0001
    // bytes 12..14: "MM" (BE) or "II" (LE)
    // bytes 14..16: entry count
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
            let typ = read_u16(mn, entry_off + 2, be)?;
            let val_count = read_u32(mn, entry_off + 4, be)? as usize;
            if typ == 2 && val_count > 0 {
                let raw = if val_count <= 4 {
                    mn.get(entry_off + 8..entry_off + 8 + val_count)?
                } else {
                    let val_off = read_u32(mn, entry_off + 8, be)? as usize;
                    mn.get(val_off..val_off.checked_add(val_count)?)?
                };
                let s = String::from_utf8_lossy(raw)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn parse_tiff_exif(tiff: &[u8]) -> ParsedMeta {
    let mut out = ParsedMeta::default();
    if tiff.len() < 8 {
        return out;
    }
    let be = match &tiff[0..2] {
        b"MM" => true,
        b"II" => false,
        _ => return out,
    };
    if read_u16(tiff, 2, be) != Some(42) {
        return out;
    }
    let ifd0_off = match read_u32(tiff, 4, be) {
        Some(v) => v as usize,
        None => return out,
    };
    let ifd0_count = match read_u16(tiff, ifd0_off, be) {
        Some(v) => v as usize,
        None => return out,
    };

    let mut exif_ifd_off: Option<usize> = None;
    let mut fallback_dt: Option<i64> = None;

    for i in 0..ifd0_count {
        let e = ifd0_off + 2 + i * 12;
        if e + 12 > tiff.len() {
            break;
        }
        let tag = match read_u16(tiff, e, be) {
            Some(t) => t,
            None => break,
        };
        if tag == 0x8769 {
            let candidate = read_u32(tiff, e + 8, be).map(|v| v as usize);
            exif_ifd_off = match candidate {
                Some(off) if off < tiff.len() => Some(off),
                _ => {
                    // Resilience for non-standard encoders that write ExifIFD offset 2 bytes early
                    read_u32(tiff, e + 6, be)
                        .map(|v| v as usize)
                        .filter(|&off| off < tiff.len())
                }
            };
        } else if tag == 0x0132 {
            let cnt = read_u32(tiff, e + 4, be).unwrap_or(0) as usize;
            let off = read_u32(tiff, e + 8, be).unwrap_or(0) as usize;
            if cnt >= 19 {
                if let Some(raw) = tiff.get(off..off.saturating_add(cnt)) {
                    fallback_dt = parse_datetime_str(&String::from_utf8_lossy(raw));
                }
            }
        }
    }

    if let Some(exif_off) = exif_ifd_off {
        if let Some(exif_count) = read_u16(tiff, exif_off, be) {
            for i in 0..(exif_count as usize) {
                let e = exif_off + 2 + i * 12;
                if e + 12 > tiff.len() {
                    break;
                }
                let tag = match read_u16(tiff, e, be) {
                    Some(t) => t,
                    None => break,
                };
                if tag == 0x9003 {
                    // DateTimeOriginal
                    let cnt = read_u32(tiff, e + 4, be).unwrap_or(0) as usize;
                    let off = read_u32(tiff, e + 8, be).unwrap_or(0) as usize;
                    if cnt >= 19 {
                        if let Some(raw) = tiff.get(off..off.saturating_add(cnt)) {
                            out.captured_at = parse_datetime_str(&String::from_utf8_lossy(raw));
                        }
                    }
                } else if tag == 0x927C {
                    // MakerNote
                    let cnt = read_u32(tiff, e + 4, be).unwrap_or(0) as usize;
                    let off = read_u32(tiff, e + 8, be).unwrap_or(0) as usize;
                    if cnt >= 16 {
                        if let Some(mn) = tiff.get(off..off.saturating_add(cnt)) {
                            out.content_id = parse_apple_makernote(mn);
                        }
                    }
                }
            }
        }
    }

    if out.captured_at.is_none() {
        out.captured_at = fallback_dt;
    }
    if out.content_id.is_none() {
        let needle = b"Apple iOS\0";
        if let Some(idx) = tiff.windows(needle.len()).position(|w| w == needle) {
            out.content_id = parse_apple_makernote(&tiff[idx..]);
        }
    }
    out
}

fn parse_jpeg_meta(path: &Path) -> ParsedMeta {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(_) => return ParsedMeta::default(),
    };
    let mut stack_buf = [0u8; 8192];
    let n = match f.read(&mut stack_buf) {
        Ok(n) => n,
        Err(_) => return ParsedMeta::default(),
    };
    let mut owned: Vec<u8>;
    let data: &[u8] = if n == stack_buf.len() {
        owned = Vec::with_capacity(65_536);
        owned.extend_from_slice(&stack_buf);
        let mut tail = vec![0u8; 65_536 - stack_buf.len()];
        if let Ok(m) = f.read(&mut tail) {
            owned.extend_from_slice(&tail[..m]);
        }
        &owned
    } else {
        &stack_buf[..n]
    };
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return ParsedMeta::default();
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
        if marker == 0xDA || marker == 0xD9 {
            // SOS or EOI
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
        if marker == 0xE1 {
            let payload = &data[pos + 2..pos + seg_len];
            if payload.len() > 6 && &payload[0..6] == b"Exif\0\0" {
                return parse_tiff_exif(&payload[6..]);
            }
        }
        pos += seg_len;
    }
    ParsedMeta::default()
}

fn parse_heic_meta(path: &Path) -> ParsedMeta {
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(_) => return ParsedMeta::default(),
    };
    let mut stack_buf = [0u8; 16_384];
    let n = match f.read(&mut stack_buf) {
        Ok(n) => n,
        Err(_) => return ParsedMeta::default(),
    };
    let data = &stack_buf[..n];
    // Scan for embedded Exif\0\0 + TIFF header inside HEIC metadata item
    let needle = b"Exif\0\0";
    if let Some(idx) = data.windows(needle.len()).position(|w| w == needle) {
        let tiff = &data[idx + needle.len()..];
        if tiff.len() >= 8 && (&tiff[0..2] == b"MM" || &tiff[0..2] == b"II") {
            return parse_tiff_exif(tiff);
        }
    }
    ParsedMeta::default()
}

fn parse_qt_meta_box(meta_payload: &[u8], out: &mut ParsedMeta) {
    // QuickTime `meta` may either start directly with child boxes (`hdlr`/`keys`/`ilst`)
    // or have a 4-byte FullBox version/flags prefix.
    let child_start = if meta_payload.len() >= 8
        && matches!(
            &meta_payload[4..8],
            b"hdlr" | b"keys" | b"ilst" | b"free" | b"mdta"
        ) {
        0usize
    } else if meta_payload.len() >= 12
        && matches!(
            &meta_payload[8..12],
            b"hdlr" | b"keys" | b"ilst" | b"free" | b"mdta"
        )
    {
        4usize
    } else {
        return;
    };

    let mut keys: Vec<String> = Vec::new();
    let mut ilst_slice: Option<&[u8]> = None;

    let mut pos = child_start;
    while pos + 8 <= meta_payload.len() {
        let sz = u32::from_be_bytes([
            meta_payload[pos],
            meta_payload[pos + 1],
            meta_payload[pos + 2],
            meta_payload[pos + 3],
        ]) as usize;
        if sz < 8 || pos + sz > meta_payload.len() {
            break;
        }
        let btype = &meta_payload[pos + 4..pos + 8];
        let body = &meta_payload[pos + 8..pos + sz];
        if btype == b"keys" && body.len() >= 8 {
            // version(1) + flags(3) + entry_count(4)
            let entry_count =
                u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as usize;
            let mut kpos = 8usize;
            for _ in 0..entry_count {
                if kpos + 8 > body.len() {
                    break;
                }
                let ksz = u32::from_be_bytes([
                    body[kpos],
                    body[kpos + 1],
                    body[kpos + 2],
                    body[kpos + 3],
                ]) as usize;
                if ksz < 8 || kpos + ksz > body.len() {
                    break;
                }
                let kname = String::from_utf8_lossy(&body[kpos + 8..kpos + ksz]).into_owned();
                keys.push(kname);
                kpos += ksz;
            }
        } else if btype == b"ilst" {
            ilst_slice = Some(body);
        }
        pos += sz;
    }

    if let Some(ilst) = ilst_slice {
        let mut ipos = 0usize;
        while ipos + 8 <= ilst.len() {
            let isz = u32::from_be_bytes([
                ilst[ipos],
                ilst[ipos + 1],
                ilst[ipos + 2],
                ilst[ipos + 3],
            ]) as usize;
            if isz < 8 || ipos + isz > ilst.len() {
                break;
            }
            let key_idx = u32::from_be_bytes([
                ilst[ipos + 4],
                ilst[ipos + 5],
                ilst[ipos + 6],
                ilst[ipos + 7],
            ]) as usize;
            let item_body = &ilst[ipos + 8..ipos + isz];
            if key_idx >= 1 && key_idx <= keys.len() {
                let key_name = &keys[key_idx - 1];
                // Find `data` child atom inside item_body
                let mut dpos = 0usize;
                while dpos + 8 <= item_body.len() {
                    let dsz = u32::from_be_bytes([
                        item_body[dpos],
                        item_body[dpos + 1],
                        item_body[dpos + 2],
                        item_body[dpos + 3],
                    ]) as usize;
                    if dsz < 16 || dpos + dsz > item_body.len() {
                        break;
                    }
                    if &item_body[dpos + 4..dpos + 8] == b"data" {
                        let val_bytes = &item_body[dpos + 16..dpos + dsz];
                        let val = String::from_utf8_lossy(val_bytes)
                            .trim_end_matches('\0')
                            .trim()
                            .to_string();
                        if key_name == "com.apple.quicktime.content.identifier" && !val.is_empty() {
                            out.content_id = Some(val);
                        } else if key_name == "com.apple.quicktime.creationdate" {
                            if let Some(ts) = parse_datetime_str(&val) {
                                out.captured_at = Some(ts);
                            }
                        }
                        break;
                    }
                    dpos += dsz;
                }
            }
            ipos += isz;
        }
    }
}

fn parse_moov_children(moov: &[u8], out: &mut ParsedMeta) {
    const MAC_TO_UNIX_EPOCH: u64 = 2_082_844_800;
    let mut pos = 0usize;
    while pos + 8 <= moov.len() {
        let mut sz = u32::from_be_bytes([moov[pos], moov[pos + 1], moov[pos + 2], moov[pos + 3]])
            as usize;
        let btype = &moov[pos + 4..pos + 8];
        let mut hdr = 8usize;
        if sz == 1 {
            if pos + 16 > moov.len() {
                break;
            }
            let sz64 = u64::from_be_bytes([
                moov[pos + 8],
                moov[pos + 9],
                moov[pos + 10],
                moov[pos + 11],
                moov[pos + 12],
                moov[pos + 13],
                moov[pos + 14],
                moov[pos + 15],
            ]);
            sz = sz64 as usize;
            hdr = 16;
        } else if sz == 0 {
            sz = moov.len() - pos;
        }
        if sz < hdr || pos + sz > moov.len() {
            break;
        }
        let body = &moov[pos + hdr..pos + sz];
        if btype == b"mvhd" && body.len() >= 12 {
            let version = body[0];
            let mac_ts = if version == 0 {
                u32::from_be_bytes([body[4], body[5], body[6], body[7]]) as u64
            } else if version == 1 && body.len() >= 16 {
                u64::from_be_bytes([
                    body[4], body[5], body[6], body[7], body[8], body[9], body[10], body[11],
                ])
            } else {
                0
            };
            if mac_ts > MAC_TO_UNIX_EPOCH && out.captured_at.is_none() {
                out.captured_at = Some((mac_ts - MAC_TO_UNIX_EPOCH) as i64);
            }
        } else if btype == b"meta" {
            parse_qt_meta_box(body, out);
        } else if btype == b"udta" {
            parse_moov_children(body, out);
        }
        pos += sz;
    }
}

fn parse_quicktime_meta(path: &Path) -> ParsedMeta {
    let mut out = ParsedMeta::default();
    let mut f = match File::open(path) {
        Ok(f) => f,
        Err(_) => return out,
    };
    let file_len = match f.metadata() {
        Ok(m) => m.len(),
        Err(_) => return out,
    };
    let mut pos = 0u64;
    let mut hdr = [0u8; 8];
    while pos + 8 <= file_len {
        if f.seek(SeekFrom::Start(pos)).is_err() {
            break;
        }
        if f.read_exact(&mut hdr).is_err() {
            break;
        }
        let sz32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let btype = &hdr[4..8];
        let (box_size, header_len) = if sz32 == 1 {
            let mut ext = [0u8; 8];
            if f.read_exact(&mut ext).is_err() {
                break;
            }
            (u64::from_be_bytes(ext), 16u64)
        } else if sz32 == 0 {
            (file_len - pos, 8u64)
        } else {
            (sz32, 8u64)
        };
        if box_size < header_len || pos + box_size > file_len {
            break;
        }
        if btype == b"moov" {
            let body_len = (box_size - header_len).min(16 * 1024 * 1024) as usize;
            let mut moov = vec![0u8; body_len];
            if f.read_exact(&mut moov).is_ok() {
                parse_moov_children(&moov, &mut out);
            }
            break;
        }
        pos += box_size;
    }
    out
}

pub fn extract_file_meta_with_stat(path: &Path, file_size: i64, mtime: i64) -> Option<FileMeta> {
    let kind = classify_extension(path)?;

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let parsed = match ext.as_str() {
        "jpg" | "jpeg" => parse_jpeg_meta(path),
        "heic" | "heif" => parse_heic_meta(path),
        "mov" | "mp4" | "m4v" => parse_quicktime_meta(path),
        _ => ParsedMeta::default(),
    };

    let (captured_at, date_source) = if let Some(ts) = parsed.captured_at {
        let src = if kind == FileKind::Video {
            "quicktime"
        } else {
            "exif"
        };
        (ts, src)
    } else if let Some(ts) = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(parse_filename_date)
    {
        (ts, "filename")
    } else {
        (mtime.max(1), "mtime")
    };

    Some(FileMeta {
        kind,
        captured_at,
        date_source,
        file_size,
        content_id: parsed.content_id,
    })
}

pub fn extract_file_meta(path: &Path) -> Option<FileMeta> {
    let fs_meta = std::fs::metadata(path).ok()?;
    let file_size = fs_meta.len() as i64;
    let mtime = fs_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1);
    extract_file_meta_with_stat(path, file_size, mtime)
}
