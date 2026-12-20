import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { DatabaseSync } from 'node:sqlite';

const benchDir = path.resolve(process.argv[2]);
const fixturesDir = path.join(benchDir, 'fixtures');
const corpusDir = path.join(fixturesDir, 'corpus');
const folderA = path.join(corpusDir, 'folder_a');
const folderB = path.join(corpusDir, 'folder_b');
const folderC = path.join(corpusDir, 'folder_c');

for (const d of [fixturesDir, corpusDir, folderA, folderB, folderC]) {
  fs.mkdirSync(d, { recursive: true });
}

// 1. Ensure base sample.heic exists (real ISO BMFF HEIC from strukturag/libheif)
const baseHeicPath = path.join(fixturesDir, 'base_sample.heic');
if (!fs.existsSync(baseHeicPath)) {
  const cached = path.join(benchDir, 'tmp', 'sample.heic');
  if (fs.existsSync(cached)) {
    fs.copyFileSync(cached, baseHeicPath);
  } else {
    execFileSync('curl.exe', [
      '-fsSL',
      '-o',
      baseHeicPath,
      'https://raw.githubusercontent.com/strukturag/libheif/master/examples/example.heic',
    ]);
  }
}
const baseHeic = fs.readFileSync(baseHeicPath);

// 2. Generate base JPG (64x64) and PNG (64x64) via LGPL ffmpeg
const baseJpgPath = path.join(fixturesDir, 'base_sample.jpg');
const basePngPath = path.join(fixturesDir, 'base_sample.png');
if (!fs.existsSync(baseJpgPath)) {
  execFileSync('ffmpeg', [
    '-y', '-hide_banner', '-loglevel', 'error',
    '-f', 'lavfi', '-i', 'testsrc=duration=1:size=320x240:rate=1',
    '-frames:v', '1', '-q:v', '5', baseJpgPath,
  ]);
}
if (!fs.existsSync(basePngPath)) {
  execFileSync('ffmpeg', [
    '-y', '-hide_banner', '-loglevel', 'error',
    '-f', 'lavfi', '-i', 'testsrc2=duration=1:size=320x240:rate=1',
    '-frames:v', '1', basePngPath,
  ]);
}
const baseJpg = fs.readFileSync(baseJpgPath);
const basePng = fs.readFileSync(basePngPath);

// Helper: Build valid EXIF APP1 segment (big-endian TIFF) with DateTimeOriginal and optional Apple MakerNote tag 0x0011
function buildExifApp1(dateTimeStr, appleContentId = null) {
  const dtBuf = Buffer.from(dateTimeStr + '\0', 'ascii'); // 20 bytes: "YYYY:MM:DD HH:MM:SS\0"

  // Build Apple MakerNote binary payload if requested:
  // Header: "Apple iOS\0" (10 bytes) + 0x0001 (2 bytes) + "MM" (2 bytes) -> 14 bytes header
  // Followed by standard big-endian IFD with 1 entry: tag 0x0011, type 2 (ASCII), count, offset relative to start of MakerNote!
  // Wait: MetadataExtractor's AppleMakernoteDirectory reads offsets relative to the start of the MakerNote payload (after "Apple iOS\0\0\x01" + "MM" = 14 bytes header, TIFF base = makerNoteStart + 0 in Apple format).
  // Specifically, in Apple iOS MakerNote: bytes 0..9 = "Apple iOS\0", bytes 10..11 = 0x0001, bytes 12..13 = "MM", bytes 14..15 = entry count (1),
  // bytes 16..27 = entry (tag=0x0011, type=2 ASCII, count=len, valueOffset=32), bytes 28..31 = nextIFD(0), bytes 32.. = ASCII string!
  let makerNoteBuf = null;
  if (appleContentId) {
    const cidBuf = Buffer.from(appleContentId + '\0', 'ascii');
    makerNoteBuf = Buffer.alloc(32 + cidBuf.length);
    Buffer.from('Apple iOS\0', 'ascii').copy(makerNoteBuf, 0);
    makerNoteBuf.writeUInt16BE(0x0001, 10);
    Buffer.from('MM', 'ascii').copy(makerNoteBuf, 12);
    makerNoteBuf.writeUInt16BE(1, 14); // 1 IFD entry
    makerNoteBuf.writeUInt16BE(0x0011, 16); // Tag 0x0011 ContentIdentifier
    makerNoteBuf.writeUInt16BE(2, 18); // ASCII
    makerNoteBuf.writeUInt32BE(cidBuf.length, 20);
    makerNoteBuf.writeUInt32BE(32, 24); // offset from MakerNote start
    makerNoteBuf.writeUInt32BE(0, 28); // next IFD
    cidBuf.copy(makerNoteBuf, 32);
  }

  // TIFF Header (8 bytes) + IFD0 (2 + 12 + 4 = 18 bytes) => ExifIFD starts at offset 26
  // ExifIFD has 1 or 2 entries: 0x9003 (DateTimeOriginal), optional 0x927C (MakerNote)
  const exifEntries = makerNoteBuf ? 2 : 1;
  const exifIfdOffset = 26;
  const exifIfdSize = 2 + exifEntries * 12 + 4;
  const dtOffset = exifIfdOffset + exifIfdSize;
  const mnOffset = dtOffset + dtBuf.length;
  const tiffLen = mnOffset + (makerNoteBuf ? makerNoteBuf.length : 0);

  const tiff = Buffer.alloc(tiffLen);
  Buffer.from('MM', 'ascii').copy(tiff, 0); // Big-endian
  tiff.writeUInt16BE(42, 2);
  tiff.writeUInt32BE(8, 4); // IFD0 offset

  // IFD0: 1 entry -> ExifOffset (0x8769)
  tiff.writeUInt16BE(1, 8);
  tiff.writeUInt16BE(0x8769, 10);
  tiff.writeUInt16BE(4, 12); // LONG
  tiff.writeUInt32BE(1, 14);
  tiff.writeUInt32BE(exifIfdOffset, 16);
  tiff.writeUInt32BE(0, 20); // next IFD0 = 0

  // ExifIFD
  let pos = exifIfdOffset;
  tiff.writeUInt16BE(exifEntries, pos); pos += 2;

  // Entry 1: DateTimeOriginal (0x9003)
  tiff.writeUInt16BE(0x9003, pos); pos += 2;
  tiff.writeUInt16BE(2, pos); pos += 2; // ASCII
  tiff.writeUInt32BE(dtBuf.length, pos); pos += 4;
  tiff.writeUInt32BE(dtOffset, pos); pos += 4;

  if (makerNoteBuf) {
    // Entry 2: MakerNote (0x927C)
    tiff.writeUInt16BE(0x927c, pos); pos += 2;
    tiff.writeUInt16BE(7, pos); pos += 2; // UNDEFINED
    tiff.writeUInt32BE(makerNoteBuf.length, pos); pos += 4;
    tiff.writeUInt32BE(mnOffset, pos); pos += 4;
  }
  tiff.writeUInt32BE(0, pos); // next IFD

  dtBuf.copy(tiff, dtOffset);
  if (makerNoteBuf) {
    makerNoteBuf.copy(tiff, mnOffset);
  }

  const exifHeader = Buffer.from('Exif\0\0', 'ascii');
  const payloadLen = 2 + exifHeader.length + tiff.length;
  const app1 = Buffer.alloc(2 + payloadLen);
  app1[0] = 0xff;
  app1[1] = 0xe1;
  app1.writeUInt16BE(payloadLen, 2);
  exifHeader.copy(app1, 4);
  tiff.copy(app1, 4 + exifHeader.length);
  return app1;
}

function makeJpg(saltStr, exifDate = null, appleCid = null) {
  // baseJpg starts with FF D8 (SOI). Insert APP1 + COM (FF FE) immediately after SOI.
  const comData = Buffer.from(`GALLERY_SALT_${saltStr}`, 'ascii');
  const com = Buffer.alloc(4 + comData.length);
  com[0] = 0xff; com[1] = 0xfe;
  com.writeUInt16BE(2 + comData.length, 2);
  comData.copy(com, 4);

  const parts = [baseJpg.subarray(0, 2)];
  if (exifDate) parts.push(buildExifApp1(exifDate, appleCid));
  parts.push(com);
  parts.push(baseJpg.subarray(2));
  return Buffer.concat(parts);
}

// Helper: Insert a valid PNG tEXt chunk before IEND so each PNG has a unique hash
function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (c ^ 0xffffffff) >>> 0;
}
function makePng(saltStr) {
  // IEND chunk is always last 12 bytes
  const head = basePng.subarray(0, basePng.length - 12);
  const iend = basePng.subarray(basePng.length - 12);
  const data = Buffer.from(`Comment\0${saltStr}`, 'ascii');
  const typeAndData = Buffer.concat([Buffer.from('tEXt', 'ascii'), data]);
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(typeAndData), 0);
  return Buffer.concat([head, lenBuf, typeAndData, crcBuf, iend]);
}

// Helper: Append a valid ISO BMFF 'free' box to baseHeic so every HEIC is valid and uniquely hashed
function makeHeic(saltStr) {
  const payload = Buffer.from(`SALT_${saltStr}`, 'ascii');
  const box = Buffer.alloc(8 + payload.length);
  box.writeUInt32BE(box.length, 0);
  Buffer.from('free', 'ascii').copy(box, 4);
  payload.copy(box, 8);
  return Buffer.concat([baseHeic, box]);
}

// Helper: Generate base H.264 MOV and base HEVC MOV (and per-ContentIdentifier HEVC MOV)
const baseH264MovPath = path.join(fixturesDir, 'base_h264.mov');
const baseHevcMovPath = path.join(fixturesDir, 'base_hevc.mov');
if (!fs.existsSync(baseH264MovPath)) {
  execFileSync('ffmpeg', [
    '-y', '-hide_banner', '-loglevel', 'error',
    '-f', 'lavfi', '-i', 'testsrc=duration=1.5:size=320x240:rate=24',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=1.5',
    '-c:v', 'libopenh264', '-c:a', 'aac',
    '-metadata', 'creation_time=2025-05-01T10:00:00Z',
    baseH264MovPath,
  ]);
}
if (!fs.existsSync(baseHevcMovPath)) {
  execFileSync('ffmpeg', [
    '-y', '-hide_banner', '-loglevel', 'error',
    '-f', 'lavfi', '-i', 'testsrc=duration=1.5:size=320x240:rate=24',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=1.5',
    '-c:v', 'libkvazaar', '-c:a', 'aac',
    '-metadata', 'creation_time=2025-06-01T12:00:00Z',
    baseHevcMovPath,
  ]);
}
const baseH264Mov = fs.readFileSync(baseH264MovPath);
const baseHevcMov = fs.readFileSync(baseHevcMovPath);

function makeMovCopy(baseBuf, saltStr) {
  const payload = Buffer.from(`SALT_${saltStr}`, 'ascii');
  const box = Buffer.alloc(8 + payload.length);
  box.writeUInt32BE(box.length, 0);
  Buffer.from('free', 'ascii').copy(box, 4);
  payload.copy(box, 8);
  return Buffer.concat([baseBuf, box]);
}

function makeTaggedHevcMov(destPath, contentId, creationIso) {
  // Stream-copy from baseHevcMov with QuickTime com.apple.quicktime.content.identifier metadata tag (fast, ~30ms)
  execFileSync('ffmpeg', [
    '-y', '-hide_banner', '-loglevel', 'error',
    '-i', baseHevcMovPath,
    '-c', 'copy',
    '-movflags', 'use_metadata_tags',
    '-metadata', `com.apple.quicktime.content.identifier=${contentId}`,
    '-metadata', `creation_time=${creationIso}`,
    destPath,
  ]);
}

// Clean corpus folders first for exact determinism
for (const d of [folderA, folderB, folderC]) {
  for (const f of fs.readdirSync(d)) fs.unlinkSync(path.join(d, f));
}

const livePairs = [];
const dupGroups = [];

// === FOLDER A (350 files) ===
// 300 EXIF-dated JPGs
const folderASources = [];
for (let i = 1; i <= 300; i++) {
  const name = `EXIF_${String(i).padStart(4, '0')}.jpg`;
  const day = String((i % 28) + 1).padStart(2, '0');
  const hr = String(i % 24).padStart(2, '0');
  const min = String(i % 60).padStart(2, '0');
  const dt = `2024:07:${day} ${hr}:${min}:15`;
  const p = path.join(folderA, name);
  fs.writeFileSync(p, makeJpg(`FA_EXIF_${i}`, dt));
  folderASources.push(p);
}
// 10 standalone HEICs
for (let i = 1; i <= 10; i++) {
  const p = path.join(folderA, `HEIC_A_${String(i).padStart(2, '0')}.heic`);
  fs.writeFileSync(p, makeHeic(`FA_HEIC_${i}`));
}
// 5 standalone H.264 MOVs
for (let i = 1; i <= 5; i++) {
  const p = path.join(folderA, `VID_H264_${String(i).padStart(2, '0')}.mov`);
  fs.writeFileSync(p, makeMovCopy(baseH264Mov, `FA_H264_${i}`));
}
// 10 folder+stem Live Photo pairs (20 files)
for (let i = 1; i <= 10; i++) {
  const stem = `LIVE_STEM_${String(i).padStart(2, '0')}`;
  const stillP = path.join(folderA, `${stem}.heic`);
  const movP = path.join(folderA, `${stem}.mov`);
  fs.writeFileSync(stillP, makeHeic(`FA_LIVESTEM_${i}`));
  fs.writeFileSync(movP, makeMovCopy(baseHevcMov, `FA_LIVESTEM_MOV_${i}`));
  livePairs.push({
    still: `folder_a/${stem}.heic`,
    video: `folder_a/${stem}.mov`,
    mode: 'folder_stem',
  });
}

// === FOLDER B (350 files) ===
// 300 filename-dated PNGs
const folderBSources = [];
for (let i = 1; i <= 300; i++) {
  const day = String((i % 28) + 1).padStart(2, '0');
  const hr = String(i % 24).padStart(2, '0');
  const min = String(i % 60).padStart(2, '0');
  const sec = String((i * 7) % 60).padStart(2, '0');
  const name = `IMG_202504${day}_${hr}${min}${sec}_${String(i).padStart(3, '0')}.png`;
  const p = path.join(folderB, name);
  fs.writeFileSync(p, makePng(`FB_PNG_${i}`));
  folderBSources.push(p);
}
// 10 standalone HEICs
for (let i = 1; i <= 10; i++) {
  const p = path.join(folderB, `HEIC_B_${String(i).padStart(2, '0')}.heic`);
  fs.writeFileSync(p, makeHeic(`FB_HEIC_${i}`));
}
// 5 standalone HEVC MOVs
for (let i = 1; i <= 5; i++) {
  const p = path.join(folderB, `VID_HEVC_${String(i).padStart(2, '0')}.mov`);
  fs.writeFileSync(p, makeMovCopy(baseHevcMov, `FB_HEVC_${i}`));
}
// 10 Apple ContentIdentifier-linked Live Photo pairs with DIFFERENT stems (20 files)
for (let i = 1; i <= 10; i++) {
  const cid = `A1B2C3D4-0000-4000-8000-00000000${String(i).padStart(4, '0')}`;
  const stillName = `APPLE_STILL_${String(i).padStart(2, '0')}.jpg`;
  const movName = `APPLE_CLIP_${String(i).padStart(2, '0')}.mov`;
  const stillP = path.join(folderB, stillName);
  const movP = path.join(folderB, movName);
  const dt = `2025:08:${String(i).padStart(2, '0')} 14:30:00`;
  fs.writeFileSync(stillP, makeJpg(`FB_APPLELIVE_${i}`, dt, cid));
  makeTaggedHevcMov(movP, cid, `2025-08-${String(i).padStart(2, '0')}T14:30:00Z`);
  livePairs.push({
    still: `folder_b/${stillName}`,
    video: `folder_b/${movName}`,
    mode: 'content_identifier',
    content_id: cid,
  });
}

// === FOLDER C (300 files) ===
// 280 mtime-only JPGs
const folderCSources = [];
for (let i = 1; i <= 280; i++) {
  const name = `PHOTO_${String(i).padStart(4, '0')}.jpg`;
  const p = path.join(folderC, name);
  fs.writeFileSync(p, makeJpg(`FC_MTIME_${i}`));
  const ts = new Date(Date.UTC(2023, 5, (i % 28) + 1, i % 24, i % 60, 0));
  fs.utimesSync(p, ts, ts);
  folderCSources.push(p);
}

// === 50 PLANTED EXACT CROSS-FOLDER DUPLICATES ===
// 15 copies of folder_b PNGs placed in folder_a
for (let i = 0; i < 15; i++) {
  const src = folderBSources[i];
  const dst = path.join(folderA, `DUP_FROM_B_${String(i + 1).padStart(2, '0')}.png`);
  fs.copyFileSync(src, dst);
  dupGroups.push([
    path.relative(corpusDir, src).replaceAll('\\', '/'),
    path.relative(corpusDir, dst).replaceAll('\\', '/'),
  ].sort());
}
// 15 copies of folder_c JPGs placed in folder_b
for (let i = 0; i < 15; i++) {
  const src = folderCSources[i];
  const dst = path.join(folderB, `DUP_FROM_C_${String(i + 1).padStart(2, '0')}.jpg`);
  fs.copyFileSync(src, dst);
  dupGroups.push([
    path.relative(corpusDir, src).replaceAll('\\', '/'),
    path.relative(corpusDir, dst).replaceAll('\\', '/'),
  ].sort());
}
// 20 copies of folder_a JPGs placed in folder_c
for (let i = 0; i < 20; i++) {
  const src = folderASources[i];
  const dst = path.join(folderC, `DUP_FROM_A_${String(i + 1).padStart(2, '0')}.jpg`);
  fs.copyFileSync(src, dst);
  dupGroups.push([
    path.relative(corpusDir, src).replaceAll('\\', '/'),
    path.relative(corpusDir, dst).replaceAll('\\', '/'),
  ].sort());
}

// Verify total file count = 1,000
function listRelFiles(dir, base = dir) {
  let out = [];
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) out = out.concat(listRelFiles(full, base));
    else out.push(path.relative(base, full).replaceAll('\\', '/'));
  }
  return out;
}
const allFiles = listRelFiles(corpusDir);
if (allFiles.length !== 1000) {
  throw new Error(`Expected 1000 corpus files, got ${allFiles.length}`);
}

// Verify exact ground-truth duplicates via SHA-256
const hashMap = new Map();
for (const rel of allFiles) {
  const h = crypto.createHash('sha256').update(fs.readFileSync(path.join(corpusDir, rel))).digest('hex');
  if (!hashMap.has(h)) hashMap.set(h, []);
  hashMap.get(h).push(rel);
}
const verifiedDupGroups = [...hashMap.values()].filter((g) => g.length > 1).map((g) => g.sort()).sort();
if (verifiedDupGroups.length !== 50) {
  throw new Error(`Expected 50 exact duplicate groups, got ${verifiedDupGroups.length}`);
}

// Write ground-truth.json
const groundTruth = {
  total_files: allFiles.length,
  expected_timeline_count: allFiles.length - livePairs.length,
  live_pairs: livePairs,
  duplicate_groups: verifiedDupGroups,
  codec_samples: [
    { kind: 'jpg', rel: 'folder_a/EXIF_0001.jpg' },
    { kind: 'png', rel: 'folder_b/' + path.basename(folderBSources[0]) },
    { kind: 'heic', rel: 'folder_a/HEIC_A_01.heic' },
    { kind: 'mov_h264', rel: 'folder_a/VID_H264_01.mov' },
    { kind: 'mov_hevc', rel: 'folder_b/VID_HEVC_01.mov' },
  ],
  live_playback_sample: {
    still: 'folder_a/LIVE_STEM_01.heic',
    video: 'folder_a/LIVE_STEM_01.mov',
  },
};
fs.writeFileSync(path.join(fixturesDir, 'ground-truth.json'), JSON.stringify(groundTruth, null, 2));

// Seed 10,000-row SQLite DB (WAL mode) for virtualized timeline scroll RAM benchmarks
const seededDbPath = path.join(fixturesDir, 'seeded-10k.db');
for (const suf of ['', '-wal', '-shm']) {
  if (fs.existsSync(seededDbPath + suf)) fs.unlinkSync(seededDbPath + suf);
}
// Create 10 cached WebP thumbnails shared across the 10k rows
const seedThumbDir = path.join(fixturesDir, 'seeded-thumbs');
fs.mkdirSync(seedThumbDir, { recursive: true });
const thumbPaths = [];
for (let i = 0; i < 10; i++) {
  const tp = path.join(seedThumbDir, `thumb_${i}.webp`);
  if (!fs.existsSync(tp)) {
    execFileSync('ffmpeg', [
      '-y', '-hide_banner', '-loglevel', 'error',
      '-i', baseJpgPath, '-vf', `hue=h=${i * 36},scale=240:-1`, tp,
    ]);
  }
  thumbPaths.push(tp);
}

const db = new DatabaseSync(seededDbPath);
db.exec(`
  PRAGMA journal_mode = WAL;
  CREATE TABLE media_items (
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
  CREATE INDEX idx_media_captured ON media_items (captured_at DESC, id DESC);
`);
const ins = db.prepare(`
  INSERT INTO media_items (file_path, media_type, captured_at, date_source, file_size, blake3_hash, still_path, video_path, thumb_path, parent_id)
  VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)
`);
db.exec('BEGIN');
const baseEpoch = 1700000000;
for (let i = 1; i <= 10000; i++) {
  const fp = `C:/SyntheticLibrary/Folder_${i % 20}/IMG_${String(i).padStart(5, '0')}.jpg`;
  const mtype = i % 25 === 0 ? 'live_photo' : (i % 15 === 0 ? 'video' : 'photo');
  ins.run(fp, mtype, baseEpoch + i * 60, 'exif', 150000 + (i % 50000), null, fp, mtype === 'live_photo' ? fp.replace('.jpg', '.mov') : null, thumbPaths[i % 10]);
}
db.exec('COMMIT');
db.close();

console.log(`Fixtures generated OK: ${allFiles.length} files, ${livePairs.length} Live Photo pairs, ${verifiedDupGroups.length} dup groups, 10000 seeded rows.`);
