import fs from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const mode = process.argv[2];

function normRel(p, corpusDir) {
  if (!p) return '';
  const abs = path.resolve(p);
  const base = path.resolve(corpusDir);
  if (abs.toLowerCase().startsWith(base.toLowerCase())) {
    return path.relative(base, abs).replaceAll('\\', '/').toLowerCase();
  }
  return p.replaceAll('\\', '/').toLowerCase();
}

if (mode === 'verify-index') {
  const dbPath = process.argv[3];
  const corpusDir = process.argv[4];
  const gtPath = process.argv[5];
  const gt = JSON.parse(fs.readFileSync(gtPath, 'utf8'));

  const db = new DatabaseSync(dbPath, { open: true });
  const rows = db.prepare('SELECT file_path, media_type, captured_at, date_source, still_path, video_path FROM media_items').all();
  const journalMode = db.prepare('PRAGMA journal_mode').get();
  db.close();

  const expectedSet = new Set(gt.live_pairs.map((p) => `${p.still.toLowerCase()}|${p.video.toLowerCase()}`));
  const foundPairs = rows
    .filter((r) => r.media_type === 'live_photo' && r.still_path && r.video_path)
    .map((r) => `${normRel(r.still_path, corpusDir)}|${normRel(r.video_path, corpusDir)}`);
  const foundSet = new Set(foundPairs);

  let tp = 0;
  for (const k of foundSet) {
    if (expectedSet.has(k)) tp++;
  }
  const precision = foundSet.size === 0 ? 0 : (tp / foundSet.size) * 100;
  const recall = expectedSet.size === 0 ? 0 : (tp / expectedSet.size) * 100;

  // Verify no paired .mov also appears as a standalone video row
  const pairedVideos = new Set(gt.live_pairs.map((p) => p.video.toLowerCase()));
  const leakedVideos = rows.filter((r) => r.media_type !== 'live_photo' && pairedVideos.has(normRel(r.file_path, corpusDir))).length;
  const missingDates = rows.filter((r) => !r.captured_at || r.captured_at <= 0).length;

  console.log(JSON.stringify({
    row_count: rows.length,
    expected_timeline_count: gt.expected_timeline_count,
    journal_mode: Object.values(journalMode)[0],
    tp,
    found_pairs: foundSet.size,
    expected_pairs: expectedSet.size,
    precision: Number(precision.toFixed(2)),
    recall: Number(recall.toFixed(2)),
    leaked_videos: leakedVideos,
    missing_dates: missingDates,
  }));
} else if (mode === 'verify-dedup') {
  const outPath = process.argv[3];
  const gtPath = process.argv[4];
  const gt = JSON.parse(fs.readFileSync(gtPath, 'utf8'));
  const found = JSON.parse(fs.readFileSync(outPath, 'utf8'));

  const normGroup = (g) => g.map((x) => x.replaceAll('\\', '/').toLowerCase()).sort().join('|');
  const expectedSet = new Set(gt.duplicate_groups.map(normGroup));
  const foundSet = new Set(found.map(normGroup));

  let tp = 0;
  let fp = 0;
  for (const g of foundSet) {
    if (expectedSet.has(g)) tp++;
    else fp++;
  }
  const recall = expectedSet.size === 0 ? 0 : (tp / expectedSet.size) * 100;
  console.log(JSON.stringify({
    expected_groups: expectedSet.size,
    found_groups: foundSet.size,
    tp,
    fp,
    recall: Number(recall.toFixed(2)),
  }));
} else if (mode === 'watch-check') {
  const dbPath = process.argv[3];
  const targetPath = process.argv[4];
  const expectExists = process.argv[5] === 'exists';
  if (!fs.existsSync(dbPath)) {
    console.log('0');
    process.exit(0);
  }
  try {
    const db = new DatabaseSync(dbPath, { open: true });
    const rows = db.prepare('SELECT file_path FROM media_items').all();
    db.close();
    const want = path.resolve(targetPath).replaceAll('\\', '/').toLowerCase();
    const present = rows.some((r) => path.resolve(r.file_path).replaceAll('\\', '/').toLowerCase() === want);
    console.log(present === expectExists ? '1' : '0');
  } catch {
    console.log('0');
  }
} else if (mode === 'verify-sibling') {
  const dbPath = process.argv[3];
  const origPath = process.argv[4];
  const db = new DatabaseSync(dbPath, { open: true });
  const rows = db.prepare('SELECT id, file_path, parent_id FROM media_items').all();
  db.close();
  const wantOrig = path.resolve(origPath).replaceAll('\\', '/').toLowerCase();
  const origRow = rows.find((r) => path.resolve(r.file_path).replaceAll('\\', '/').toLowerCase() === wantOrig);
  const sibRow = origRow ? rows.find((r) => r.parent_id === origRow.id) : null;
  console.log(JSON.stringify({
    orig_found: Boolean(origRow),
    sibling_found: Boolean(sibRow),
    sibling_path: sibRow ? sibRow.file_path : null,
  }));
} else {
  throw new Error(`Unknown mode: ${mode}`);
}
