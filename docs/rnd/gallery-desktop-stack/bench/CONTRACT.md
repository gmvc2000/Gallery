# Gallery Phase 3 PoC Benchmark Adapter Contract

Every variant worktree MUST place a `bench-adapter.json` file at its root matching:

```json
{
  "variant": "<tauri-v2 | avalonia | electron>",
  "cli_cmd": "<relative path to exe or tool name e.g. node / dotnet>",
  "cli_base_args": ["...optional fixed args before subcommand..."],
  "ui_cmd": "<relative path to GUI exe or tool name>",
  "ui_base_args": ["...optional fixed args before --db..."],
  "source_dirs": ["src", "..."],
  "build_cmd": "<command that built the variant, recorded in runs proof>"
}
```

## Required SQLite Schema (`PRAGMA journal_mode = WAL`)

```sql
CREATE TABLE IF NOT EXISTS media_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  file_path TEXT NOT NULL UNIQUE,
  media_type TEXT NOT NULL,      -- 'photo' | 'video' | 'live_photo'
  captured_at INTEGER NOT NULL,  -- Unix epoch seconds
  date_source TEXT NOT NULL,     -- 'exif' | 'quicktime' | 'filename' | 'mtime'
  file_size INTEGER NOT NULL,
  blake3_hash TEXT,
  still_path TEXT,
  video_path TEXT,
  thumb_path TEXT,
  parent_id INTEGER
);
CREATE INDEX IF NOT EXISTS idx_media_captured ON media_items (captured_at DESC, id DESC);
```

All stored `file_path`, `still_path`, `video_path` values should be absolute paths (normalized with `/` or `\`; the verifier normalizes slashes and case on Windows).

## Required CLI Subcommands

1. `index --corpus <dir> --db <sqlite-path>`
   - Walk `<dir>` recursively, apply date waterfall (EXIF `DateTimeOriginal` / QuickTime `creation_time` -> filename `YYYYMMDD_HHMMSS` -> `mtime`).
   - Pair iOS Live Photos: match Apple `ContentIdentifier` (`AppleMakerNote 0x0011` + QuickTime `com.apple.quicktime.content.identifier`) first, then same-folder identical-stem `.heic`/`.jpg` + `.mov`.
   - Insert ONE `media_type='live_photo'` row per pair (`file_path` = still path, `still_path` = still path, `video_path` = mov path) and omit the paired `.mov` as a standalone row.
2. `thumbnails --corpus <dir> --manifest <json-path> --out <out-dir>`
   - `<json-path>` is a JSON array of `{ "kind": "...", "rel": "..." }`.
   - Decode each media file without Microsoft Store HEIF/HEVC extensions and write `<out-dir>/<kind>.webp` (or `.png`/`.jpg`).
3. `playback-bench --still <heic-path> --video <mov-path> --cache <cache-dir> --trials <N>`
   - Perform 1 warm-up + `N` timed warm playback-readiness trials of the HEVC `.MOV` Live Photo with audio using the variant's real zero-Store-codec pipeline.
   - Print a single JSON line to stdout: `{"trials_ms":[...],"audio_verified":true,"first_frame_verified":true}`.
4. `dedup --corpus <dir> --db <sqlite-path> --out <json-path>`
   - Perform 2-stage size filter -> partial BLAKE3 (first+last 64KB) -> full BLAKE3 across `<dir>`, persist `blake3_hash`, and write JSON array of duplicate groups (each group = sorted array of forward-slash paths relative to `<dir>`) to `<json-path>`.
5. `watch --dir <watch-dir> --db <sqlite-path> --ready-file <ready-path>`
   - Ensure schema in `<sqlite-path>` (WAL mode), begin real-time filesystem watching on `<watch-dir>`, write `"ready"` to `<ready-path>`, and incrementally insert/rename/delete rows in `media_items` until killed.
6. `trash-test --files <comma-separated-abs-paths>`
   - Move each listed file to the Windows Recycle Bin (never permanent unlink).
7. `sibling-test --original <abs-path> --db <sqlite-path>`
   - Ensure original row exists in `media_items`, create sibling file `<stem>_ai_edit.png` in the same folder without modifying the original, and insert sibling row with `parent_id` = original row `id`.

## Required GUI Mode

`ui_cmd [ui_base_args...] --db <seeded-10k.db> --bench-scroll`
- Opens the actual desktop GUI window rendering a virtualized timeline over the `10,000` rows in `<seeded-10k.db>`.
- Prints `UI_READY` on stdout once initial viewport renders.
- Remains idle for 4 seconds, then performs 5 seconds of continuous virtualized scrolling across the timeline, then prints `UI_SCROLL_DONE` and exits `0`.
