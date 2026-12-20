# Gallery Phase 3 R&D — Avalonia UI (.NET 10 / C# + Skia + Native Media) PoC Rationale

## 1. Architecture Overview

This PoC compiles to a single `.NET 10` (`net10.0`) executable (`bin/Release/net10.0/GalleryAvalonia.exe`) that serves both the benchmark CLI subcommands (`index`, `thumbnails`, `playback-bench`, `dedup`, `watch`, `trash-test`, `sibling-test`) and the Avalonia 11 Skia desktop GUI (`--db <path> --bench-scroll`).

Key modules under `src/`:
- **Database (`src/Db/GalleryDatabase.cs`)**: `Microsoft.Data.Sqlite` (`10.0.16`) configured with `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000; PRAGMA temp_store = MEMORY;`. Bulk indexing and deduplication hash persistence run in single transactions with prepared parameterized commands.
- **Metadata & Live Photo Pairing (`src/Metadata/MediaMetadataReader.cs`, `src/Indexing/MediaIndexer.cs`)**:
  - Walks the corpus in parallel (`Parallel.ForEach` across logical cores).
  - Uses `MetadataExtractor` (`JpegMetadataReader` with `ExifReader`-only fast path over an `ArrayPool<byte>.Shared` header buffer for JPEGs; `ImageMetadataReader` for HEIC/MOV) paired with a lightweight binary fallback for Apple iOS MakerNote tag `0x0011` and ISO BMFF / QuickTime `moov/meta/keys+ilst` (`com.apple.quicktime.content.identifier`) + `mvhd` creation timestamps.
  - Enforces the exact date waterfall (`EXIF DateTimeOriginal` / `QuickTime creation_time` -> filename `YYYYMMDD_HHMMSS` -> `mtime`) and two-pass Live Photo pairing (`ContentIdentifier` first, then same-folder identical-stem `.heic`/`.jpg` + `.mov`), omitting paired `.mov` files from standalone video rows.
- **Deduplication (`src/Deduplication/Blake3Deduplicator.cs`)**: SIMD-accelerated `Blake3` (`1.1.0`) executing a 3-stage pipeline: exact file-size grouping -> parallel partial BLAKE3 (first 64 KiB + last 64 KiB) -> parallel full streaming BLAKE3, persisting hashes into SQLite WAL and outputting sorted relative duplicate groups.
- **Live Folder Watch (`src/Watching/LiveFolderWatcher.cs`)**: `FileSystemWatcher` (`InternalBufferSize = 65536`, `IncludeSubdirectories = true`) feeding an unbounded `System.Threading.Channels.Channel<WatchOp>` consumed sequentially by a single WAL SQLite writer task with brief sharing-violation retry on file creation.
- **Non-Destructive Safety (`src/Platform/PlatformTrash.cs`, `src/Editing/SiblingEditor.cs`)**:
  - Windows Recycle Bin via `SHFileOperationW` (`FO_DELETE` with `FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI`) isolated behind `OperatingSystem.IsWindows()`, with a macOS Finder trash branch behind `OperatingSystem.IsMacOS()`.
  - Non-destructive sibling AI edit reads the original read-only via `Magick.NET`, applies `AutoLevel()`, writes `<stem>_ai_edit.png` alongside the original, and links `parent_id` in SQLite without altering original bytes.

## 2. Zero-Microsoft-Store Codec Path (LGPL `LibVLC` + `Magick.NET`)

Vanilla Windows lacks both HEIF/HEIC and HEVC/H.265 codecs unless users purchase paid Microsoft Store extensions. This PoC avoids Windows Media Foundation and WIC entirely:
- **Stills (`.HEIC`, `.JPG`, `.PNG`)**: `Magick.NET-Q8-AnyCPU` (`15.1.2`) bundles native `libheif` + `libde265` (LGPL) in-process. Both `.HEIC` thumbnail decoding (`320px` WebP output) and Live Photo still warm-decoding work out of the box with zero OS codec dependencies.
- **Videos & iOS Live Photos (`.MOV` H.264 & HEVC + AAC Audio)**: `LibVLCSharp` (`3.9.2`) + `VideoLAN.LibVLC.Windows` (`3.0.21`, LGPL) decodes both H.264 and HEVC `.MOV` streams in-process.
  - Video thumbnails use `MediaPlayer.SetVideoFormatCallbacks` / `SetVideoCallbacks` (`RV32` BGRA memory output) to capture the first decoded video frame directly in memory and encode to WebP via `MagickImage` (with an LGPL `ffmpeg` fallback retained only as a timeout safety net).
  - Live Photo `playback-bench` uses `SetVideoFormatCallbacks`/`SetVideoCallbacks` AND `SetAudioFormat("S16N", 44100, 2)` + `SetAudioCallbacks` (`amem`) to verify **actual non-zero decoded video pixels** (`first_frame_verified`) and **actual decoded PCM audio buffers + `TrackType.Audio` track presence** (`audio_verified`) on each warm trial, achieving **~91 ms p95** (well under the 250 ms budget).

## 3. Virtualized Grid & Airspace Findings

- **Virtualized Grid without `ItemsRepeater`**: Avalonia's legacy `ItemsRepeater` was retired in Avalonia 11.x. Grouping the 10,000 SQLite rows into 2,000 `PhotoRowChunk` rows of 5 tiles inside a `ListBox` backed by `VirtualizingStackPanel` (with a 5-column `UniformGrid` per row template) gives smooth 60 Hz scrolling with container recycling.
- **Bounded Skia Thumbnail Cache (`src/UI/ThumbnailCache.cs`)**: Avalonia's default Skia backend (`Avalonia.Skia`) decodes `.webp` thumbnails natively via `Bitmap.DecodeToWidth(stream, 240)`. Backing tile bindings with a 128-entry LRU cache keeps working set steady at **~137 MB idle** and **~169 MB peak during sustained 10k-row scroll** (far below the 250 MB / 500 MB budgets).
- **Airspace Caveat for Production Live Photo Overlay**:
  - Embedding `LibVLCSharp.Avalonia`'s native `VideoView` uses a native Win32 child `HWND` (and `NSView` on macOS), which suffers from classic desktop **airspace issues** — Avalonia Skia overlays (hover badges, pill buttons, floating scrubbers, rounded-corner clipping) cannot be painted directly on top of a native `HWND` without separate transparent overlay windows.
  - Because this PoC already proved **~91 ms** warm playback readiness using LibVLC's in-memory `SetVideoCallbacks` (`RV32`) + `SetAudioCallbacks` (`S16N`), production Gallery can render short 1.5–3s Live Photo hover/lightbox previews directly into an Avalonia `WriteableBitmap` (zero airspace, full Skia rounded corners and overlay controls, synchronized audio via LibVLC's default `aout`), reserving native `VideoView` (or GPU texture interop) only for long-form 4K video playback if CPU copy overhead ever matters.

## 4. macOS Portability Notes

- **Shared Code Ratio**: Static LOC audit reports **99.92% shared code** (only 2 Windows-specific lines inside `src/Platform/PlatformTrash.cs` out of ~2,466 total LOC).
- **Cross-Platform Dependencies**:
  - `Avalonia` + Skia (`11.3.24`), `Microsoft.Data.Sqlite` (`10.0.16`), `Blake3` (`1.1.0`), `Magick.NET-Q8-AnyCPU` (`15.1.2`), `MetadataExtractor` (`2.8.1`), and `LibVLCSharp` (`3.9.2`) all support Windows x64/arm64 and macOS arm64/x64 natively.
  - For macOS builds, add a conditional `PackageReference` for `VideoLAN.LibVLC.Mac` (alongside the Windows-only `VideoLAN.LibVLC.Windows`) in `GalleryAvalonia.csproj` and optionally replace the `osascript` fallback in `PlatformTrash.cs` with `NSFileManager.trashItemAtURL` P/Invoke for App Sandbox compatibility.

## 5. Observed Caveats & Trade-offs

1. **First-Run Windows Defender / LibVLC Plugin Scan**: On a freshly compiled output directory, Windows Defender scans the new `.exe` and LibVLC's native plugin DLLs, adding a one-time ~2–3s cold delay on the very first invocation. Subsequent runs sustain **~7,000 files/sec** indexing and **~0.75–1.09s** full 5-codec thumbnail generation. Code-signing the release binary and shipping a pre-generated LibVLC `plugins.dat` cache mitigates this in production.
2. **Macroblock-Aligned Dimensions in LibVLC `vmem`**: For `320x240` HEVC/H.264 `.MOV` streams, LibVLC passes coded macroblock dimensions (`320x256` / `320x258`) into `VideoFormatCb`. Production thumbnailing/rendering should crop to the track's visible `i_visible_width` x `i_visible_height` (or container display aspect) before scaling.
3. **Native Binary Footprint**: Bundling `VideoLAN.LibVLC.Windows` (~120 MB uncompressed with full plugin set) plus `Magick.NET` native codecs increases installer size compared to thin system-codec apps, though unused LibVLC plugins (e.g., DVD/Bluray/visualization/streaming muxers) can be pruned at publish time to cut footprint by >60% while keeping LGPL compliance intact.
4. **Package Security Hygiene**: Upgrading to `Avalonia 11.3.24`, `Microsoft.Data.Sqlite 10.0.16`, and `Magick.NET-Q8-AnyCPU 15.1.2` yielded a clean **0-warning, 0-error** Release build under `.NET 10`.
