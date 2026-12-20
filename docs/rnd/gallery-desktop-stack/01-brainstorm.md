# Brainstorm: Gallery Desktop Stack & Media Pipeline

**Slug:** `gallery-desktop-stack`  
**Phase:** 1 — Brainstorm  
**Target workspace:** `C:\Users\costa\.gemini\antigravity\scratch\gallery` (new greenfield repository)

## Problem & Intent

- **Pain point:** Photos and videos are split across multiple local folders on Windows; Windows Photos misses scattered folders and splits exported iOS Live Photos into separate `.HEIC` and `.MOV` files.
- **Goal:** Build **Gallery**, a local-first desktop media gallery (Windows first, macOS later) that unifies scattered folders into one fast chronological timeline, reunites iOS Live Photos with audio, detects cross-folder duplicates, watches folders live, and supports full file management plus non-destructive Gemini AI image editing.
- **Why R&D first:** The desktop runtime and media decoding pipeline determine bundle footprint, memory under large libraries, and whether `.HEIC` and H.265 `.MOV` Live Photos actually play on vanilla Windows without paid OS codecs.

## Locked Decisions (From Prior Grill)

- **File management:** Full operations (delete, rename, move, edit) allowed; deletes default to OS Recycle Bin / Trash rather than permanent removal.
- **AI editing:** Non-destructive Gemini API image editing that saves output as a new sibling file linked to the original (`parent_id`), using a user-supplied API key stored securely.
- **Cross-folder deduplication:** Enabled automatically during indexing, surfacing recoverable space via user notification and a side-by-side review screen.
- **Live Photo interaction:** User-configurable playback modes, including desktop long press, hover-to-play, and auto-play on open, with audio support.
- **Folder synchronization:** Real-time background folder watching in addition to initial/manual scans.
- **Scalability:** Architected for large libraries (tens to hundreds of thousands of items) from day one via disk-backed thumbnail caching, SQLite WAL indexing, and virtualized scrolling.

## Scope: Goals, Non-Goals, Anti-Goals

- **Goals:**
  - Unified multi-folder timeline ordered via deterministic timestamp waterfall (`EXIF DateTimeOriginal` / QuickTime creation date -> filename date pattern -> filesystem `mtime`).
  - Out-of-the-box `.HEIC` still rendering and `.MOV` (including HEVC/H.265) + audio Live Photo playback on vanilla Windows without requiring Microsoft Store codec extensions.
  - Shared cross-platform core and UI portable to macOS after the Windows MVP.
- **Non-goals (for this R&D cycle):**
  - Cloud sync, mobile apps, or hosted multi-user backend services.
  - Final visual brand design, trademark clearance, or app-store submission packaging.
  - Implementing the full production app (belongs to `deliver` after ADR approval).
- **Anti-goals (failure conditions even if code runs):**
  - Destructive edits or permanent deletes that overwrite or lose original photos.
  - Black-box thumbnails or silent playback failures for iPhone `.HEIC`/`.MOV` exports on vanilla Windows.
  - UI stalls or unbounded RAM growth when scrolling large libraries or indexing new folders.

## Key Constraints & Assumptions (Override at Gate 1)

| Topic | Constraint / Default Assumption | Impact if Changed |
|---|---|---|
| Target repository | New git repo at `C:\Users\costa\.gemini\antigravity\scratch\gallery` | Changes where `docs/rnd/` and `docs/adr/` are stored |
| Vanilla Windows codecs | Must render `.HEIC` and play HEVC `.MOV` + audio without paid Microsoft Store extensions | Relaxing this removes the main WebView2/Chromium media risk |
| Platform order | Windows 11 desktop first; macOS portability verified in design and Spike | Dropping macOS would open Windows-only native stacks (WinUI 3) |
| Local build toolchains | Preflight found no `git`, `rustc`, `node`, `flutter`, or `.NET SDK` on PATH | Phase 3 PoC benchmarking requires installing `git` + shortlisted SDKs |
| Gemini AI editing | Excluded from local indexing/media benchmark; evaluated for key storage + sibling-file linkage in Spike | Adding live API latency tests would require an API key in Phase 3 |

## Candidate Approaches

| Name | One-line idea | Main risk |
|---|---|---|
| Tauri v2 (Rust + React/TS) | Rust backend handles multi-threaded scanning, SQLite WAL, EXIF/QuickTime parsing, HEIC/video thumbnailing, Live Photo pairing, BLAKE3 dedup, and `notify` watching behind a virtualized React/TS WebView UI. | WebView2 on vanilla Windows lacks built-in HEVC `.MOV` playback without remuxing/transcoding or OS codecs; bundling C libs (`libheif`/FFmpeg) complicates Windows MSVC + macOS builds. |
| Flutter Desktop (Dart + Rust FFI / libmpv) | GPU-rendered Impeller/Skia desktop UI in Dart paired with a Rust core (via FFI) for indexing/EXIF/dedup and `libmpv` for native `.MOV`/HEVC Live Photo playback across Windows and macOS. | Dual-language toolchain (Dart + Rust/C++) raises build and debugging complexity; native desktop ergonomics (menus, drag-and-drop, dialogs) depend on third-party plugins. |
| Electron (TypeScript + Rust N-API Worker) | Bundled Chromium + Node.js UI paired with a native Rust worker (`napi-rs`) for scanning, SQLite WAL, HEIC decoding, and BLAKE3 dedup, giving one uniform web engine across Windows and macOS. | Bundling Chromium increases installer size and baseline memory footprint; stock Chromium still lacks out-of-the-box HEVC `.MOV` decoding on vanilla Windows without transcoding or custom builds. |
| Avalonia UI (.NET/C# + Skia + Native Media) | Compiled cross-platform desktop UI using Skia GPU rendering, SQLite WAL, BLAKE3/EXIF indexing, and `LibVLC`/FFmpeg/`libheif` for native HEIC and `.MOV`/HEVC playback without a WebView layer. | Smaller open-source photo-gallery ecosystem than web/Rust stacks and heavier self-contained macOS distribution bundles with native media libraries. |

## Success Criteria

| Criterion | Measurement Method | Pass Threshold (Target) |
|---|---|---|
| Multi-folder indexing throughput | Metadata-only scan (walk + EXIF/filename/mtime date waterfall + SQLite WAL insert) on local SSD corpus | `>= 1,000 files/sec` and `0` unhandled date-parse crashes |
| Vanilla Windows codec coverage | Thumbnail + full decode across `.JPG`, `.PNG`, `.HEIC`, and `.MOV` (H.264 & HEVC) without Store extensions | `100%` of test fixtures decode and render |
| Live Photo pairing accuracy | Automated pairing check across matching `ContentIdentifier` metadata and folder+stem fixtures | `100%` precision, `100%` recall; paired `.MOV` hidden from timeline count |
| Live Photo playback latency | Trigger-to-first-rendered-frame time with working audio on cached Live Photo fixture | `<= 250 ms` p95 with verified audio output |
| Cross-folder deduplication | Two-stage size + partial/full BLAKE3 scan on 1,000-file mixed corpus with planted cross-folder duplicates | `100%` exact duplicate recall, `0` false positives, runtime `<= 5 sec` |
| Live folder watch responsiveness | Time from file create/rename/delete in a watched directory to SQLite index update (no full rescan) | `<= 1,000 ms` p95 |
| Memory footprint | Process-tree working set at idle and during sustained scroll over a 10,000-item synthetic library | `<= 250 MB` idle; `<= 500 MB` active scroll |
| Non-destructive safety | Automated delete and AI-sibling creation test | `100%` deletes routed to OS Trash; `100%` originals byte-identical after sibling edit |
| Cross-platform portability | Spike verification of macOS build path and shared core/UI surface | `>= 80%` shared code; `0` Windows-only locks in core indexing/media pipeline |
