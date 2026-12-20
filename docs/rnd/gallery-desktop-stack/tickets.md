# Delivery Tickets: Gallery Desktop Stack (ADR-0001)

**References:** [ADR-0001](../../adr/0001-gallery-desktop-stack.md) | [RFC](04-rfc.md) | [PoC](03-poc.md)

## Delivery Order

`T1` (Core Engine & SQLite WAL Indexer) -> `T2` (Two-Tier Media Decoder, Thumbnail Cache & RAM Bound) -> `T3` (Virtualized TimelineGrid & Live Photo Playback) -> `T4` (Live Folder Watcher & BLAKE3 Deduplication) -> `T5` (Non-Destructive File Manager & Undo) -> `T6` (Gemini AI Sibling Editing & Secure Key Storage) -> `T7` (macOS `osx-arm64` Packaging & LGPL Compliance)

---

### T1: Production `.NET 10` Avalonia Solution, SQLite WAL Catalog & Live Photo Indexer

- **Type / Label:** `feature`, `core-engine`
- **Depends on:** None
- **Problem & Context:** Establish the production `.NET 10` Avalonia 11 multi-project structure (`Gallery.Core`, `Gallery.Media`, `Gallery.Platform`, `Gallery.App`) with keyset-paginated SQLite WAL storage and deterministic multi-folder indexing proven in [ADR-0001](../../adr/0001-gallery-desktop-stack.md) and [RFC](04-rfc.md) Rollout Step 1.
- **Concrete Scope:**
  - Create solution layout separating UI (`Gallery.App`), pure-C# catalog (`Gallery.Core`), decoders (`Gallery.Media`), and OS adapters (`Gallery.Platform`).
  - Implement SQLite WAL repository (`PRAGMA journal_mode = WAL`, busy timeout, background writer queue) with keyset pagination ordered by `(captured_at DESC, id DESC)`.
  - Implement deterministic date waterfall (`EXIF DateTimeOriginal` / QuickTime `creation_time` -> filename regex -> filesystem `mtime`) and two-tier iOS Live Photo pairing (`MetadataExtractor` Apple MakerNote `0x0011` + QuickTime `com.apple.quicktime.content.identifier` -> folder+stem fallback), hiding paired `.MOV` rows from primary timeline queries.
- **Acceptance Criteria:**
  - Cold metadata indexing sustains `>= 1,000 files/sec` on the benchmark fixture corpus with `0` unhandled date-parse crashes.
  - Live Photo pairing achieves `100%` precision and `100%` recall with `0` leaked companion `.MOV` rows.
  - Zero synchronous SQLite queries execute on the Avalonia UI thread.

---

### T2: Two-Tier WebP Thumbnail Cache, Zero-Store Codec Pipeline & Working-Set Bound

- **Type / Label:** `feature`, `media-pipeline`, `performance`
- **Depends on:** `T1`
- **Problem & Context:** Gallery must render `.JPG`, `.PNG`, `.HEIC`, and `.MOV` (H.264 & HEVC) on vanilla Windows without Microsoft Store extensions while resolving the Avalonia PoC run 3 `319.65 MB` working-set spike documented in [03-poc.md](03-poc.md) and [RFC](04-rfc.md) Rollout Step 2.
- **Concrete Scope:**
  - Implement `IMediaDecoder` using `Magick.NET` (LGPL `libheif`/`libde265`) for stills and `LibVLC` (`VideoLAN.LibVLC.Windows` LGPL) for video first-frame extraction into a disk-backed `400px` WebP cache indexed in SQLite.
  - Move all thumbnail decoding and bitmap eviction off the UI thread with a bounded in-memory LRU cache (`Bitmap.Dispose()` synchronized safely off active bindings).
  - Profile and eliminate the run 3 RAM spike (verify Workstation GC, `Magick.NET` native memory limits, and Skia surface caching).
- **Acceptance Criteria:**
  - `100%` codec coverage across `.JPG`, `.PNG`, `.HEIC`, H.264 `.MOV`, and HEVC `.MOV` on vanilla Windows (zero Store extensions).
  - Full process-tree working set remains `<= 250 MB` idle and `<= 500 MB` active scroll across `5/5` consecutive runs on the `10,000`-row benchmark library.

---

### T3: Responsive Virtualized `TimelineGrid` & Airspace-Free Live Photo Playback

- **Type / Label:** `feature`, `ui`
- **Depends on:** `T1`, `T2`
- **Problem & Context:** Core Avalonia has no built-in `VirtualizingWrapPanel` (`ItemsRepeater` retired), and `LibVLCSharp.Avalonia` `VideoView` introduces HWND airspace limitations over Live Photo HUD overlays ([RFC](04-rfc.md) Rollout Step 3).
- **Concrete Scope:**
  - Build a reusable `TimelineGrid` control using `VirtualizingStackPanel` over dynamic responsive row chunks fed by keyset-paginated SQLite queries (`T1`).
  - Implement Live Photo playback using `LibVLC` `SetVideoCallbacks` -> Skia `WriteableBitmap` + `SetAudioCallbacks`/native audio output for seamless zero-airspace still-to-video crossfades, with a full-screen lightbox supporting all three user-configurable modes: Long Press (default), Hover-to-Play (with mute/unmute toggle), and Auto-play on Open.
  - Benchmark 4K HEVC playback on Skia callbacks vs. `VideoView` fallback for long videos.
- **Acceptance Criteria:**
  - Smooth virtualized scroll and window-resize reflow across `10,000+` items without unbounded RAM growth.
  - Warm Live Photo playback reaches first rendered video frame with active audio in `<= 250 ms` p95 with zero HUD clipping/airspace defects.
  - All 3 Live Photo playback modes work and persist in user settings.

---

### T4: Real-Time Folder Watcher & Two-Stage BLAKE3 Cross-Folder Deduplication

- **Type / Label:** `feature`, `core-engine`
- **Depends on:** `T1`
- **Problem & Context:** Users drop new photos across multiple watched folders and want instant timeline updates plus automated detection of cross-folder duplicate copies ([RFC](04-rfc.md) Rollout Step 4).
- **Concrete Scope:**
  - Implement multi-folder `FileSystemWatcher` service (`InternalBufferSize = 65536`, debounced create/rename/delete events, incremental SQLite WAL updates, and automatic scoped rescan on `InternalBufferOverflowException`).
  - Implement background 2-stage deduplication (`file_size` grouping -> partial `64 KB` head+tail `Blake3` -> full `Blake3`) storing hashes in SQLite.
  - Add a subtle recoverable-space notification toast and a dedicated Duplicates review screen with side-by-side path/metadata comparison.
- **Acceptance Criteria:**
  - Incremental create/rename/delete events update SQLite in `<= 1,000 ms` p95 with zero full-folder rescans during normal operation; overflow triggers automatic recovery.
  - Deduplication completes in `<= 5 sec` on the `1,000`-file corpus with `100%` recall and `0` false positives.
  - Toast reports accurate duplicate count and recoverable bytes; review screen lists all duplicate groups accurately.

---

### T5: Non-Destructive File Manager (`IPlatformTrash`, Rename, Move & Undo)

- **Type / Label:** `feature`, `platform`
- **Depends on:** `T1`, `T3`, `T4`
- **Problem & Context:** Users need full photo/video file management without risking irreversible accidental data loss ([RFC](04-rfc.md) Rollout Step 5).
- **Concrete Scope:**
  - Implement `IPlatformTrash` routing Windows deletes to the Recycle Bin (`SHFileOperation` / `FOF_ALLOWUNDO`) and moving both `.HEIC` + `.MOV` atomically when deleting a paired Live Photo.
  - Implement rename and move operations with an in-app session Undo stack and atomic SQLite catalog updates.
- **Acceptance Criteria:**
  - `100%` of delete operations move files to the OS Recycle Bin (never permanent unlink), including paired Live Photo companion files.
  - Rename and move operations update SQLite immediately and cleanly revert on Undo.

---

### T6: Non-Destructive Gemini AI Sibling Editing & OS Keychain Storage

- **Type / Label:** `feature`, `ai-integration`
- **Depends on:** `T1`, `T3`, `T5`
- **Problem & Context:** Users want prompt-driven Gemini AI image editing that never overwrites originals and stores user-supplied API keys securely ([RFC](04-rfc.md) Rollout Step 5).
- **Concrete Scope:**
  - Implement `ISecretStore` backed by Windows Credential Manager (and macOS Keychain stub for `T7`) for user-supplied Gemini API keys.
  - Add an "Edit with AI" flow that sends the selected photo + user prompt to the Gemini image editing API, saves output as `<stem>_ai_edit_<n>.png` in the same folder, links it via `parent_id` in SQLite, and lets users flip between Original and AI versions in the lightbox.
- **Acceptance Criteria:**
  - `100%` of originals remain byte-identical (verified by SHA-256) after AI edit creation.
  - Sibling files persist on disk and link to the original row via `parent_id`; API key never writes in plaintext to disk, logs, or SQLite.

---

### T7: macOS `osx-arm64` Portability, Packaging & LGPL Compliance Audit

- **Type / Label:** `infra`, `cross-platform`
- **Depends on:** `T2`, `T3`, `T5`, `T6`
- **Problem & Context:** Validate the secondary macOS platform target, native `NSFileManager` Trash / Keychain adapters, and LGPL dynamic library distribution rules ([ADR-0001](../../adr/0001-gallery-desktop-stack.md), [RFC](04-rfc.md) Rollout Step 6).
- **Concrete Scope:**
  - Wire conditional `VideoLAN.LibVLC.Mac` (`osx-arm64`), macOS `NSFileManager.trashItemAtURL` (`IPlatformTrash`), and macOS Keychain (`ISecretStore`).
  - Configure self-contained single-architecture publish profiles (`win-x64`, `osx-arm64`) keeping LGPL dynamic libraries (`libvlc`, `libheif`, `libde265`) dynamically linked and bundled with third-party license notices.
  - Verify signed/notarized `.app`/`.dmg` startup, `.HEIC` rendering, HEVC `.MOV` Live Photo playback, and Keychain persistence on Apple Silicon hardware.
- **Acceptance Criteria:**
  - Shared cross-platform codebase remains `>= 80%` with zero Windows-only references in `Gallery.Core` or `Gallery.Media`.
  - Clean `win-x64` and `osx-arm64` release builds pass LGPL dynamic-linking and third-party notice verification.
