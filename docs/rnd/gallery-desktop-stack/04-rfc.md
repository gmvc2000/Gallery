# RFC: Adopt Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET) for Gallery

| | |
|---|---|
| Status | approved (autonomous end-to-end execution per global `GEMINI.md` rule; Blind Judge winner `20/25`) |
| Spike | [02-spike.md](02-spike.md) |
| PoC | [03-poc.md](03-poc.md) |
| Skipped | None |

## Context

- Users with photos and videos scattered across Windows folders face missed media in Windows Photos and fragmented iOS Live Photos (split `.HEIC` + `.MOV` pairs).
- Gallery targets a local-first cross-platform desktop app (Windows 11 first, macOS portable) with zero Microsoft Store codec requirements, cross-folder BLAKE3 deduplication, live folder watching, OS Recycle Bin safety, and non-destructive Gemini AI sibling edits.
- This RFC selects the core desktop application framework and local media decoding/playback pipeline based on Phase 2 Spike citations and Phase 3 Blind Judge benchmark scores.

## Goals

- Sustain `>= 1,000 files/sec` cold metadata indexing across scattered folders with deterministic date waterfall and SQLite WAL persistence.
- Achieve `100%` thumbnail/decode coverage across `.JPG`, `.PNG`, `.HEIC`, and `.MOV` (H.264 & HEVC) on vanilla Windows with zero paid Store extensions.
- Achieve `100%` precision and `100%` recall on iOS Live Photo pairing (Apple `ContentIdentifier` metadata + folder+stem fallback) and `<= 250 ms` p95 warm Live Photo playback readiness with audio.
- Complete 2-stage BLAKE3 deduplication in `<= 5 sec` (`100%` recall, `0` false positives) and incremental live folder watch updates in `<= 1,000 ms` p95.
- Stay within `<= 250 MB` idle and `<= 500 MB` active scroll full process-tree working set over `10,000` virtualized rows, with `100%` Recycle Bin delete safety, `100%` original-preserving AI sibling edits, and `>= 80%` shared cross-platform code.

## Non-goals

- Cloud synchronization, hosted user accounts, or mobile companion clients.
- Final brand typography, marketing identity, or Microsoft Store / Mac App Store submission policies.
- Live Gemini API prompt design or billing/rate-limit UX beyond secure OS keychain storage and `parent_id` sibling linkage.

## Options

| Option | Spike total | Judge total | Key metric (from `bench/`) | Shortlisted? |
|---|---:|---:|---|---|
| Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET) | 14 | 20 | `ram_idle=144.85 / 145.21 / 319.65 MB`, `live_photo_latency_p95=91.93–97.27 ms` ([avalonia-run1.txt](bench/avalonia-run1.txt)–[run3](bench/avalonia-run3.txt)) | yes |
| Tauri v2 (Rust + WebView2 + LGPL FFmpeg sidecar) | 15 | 18 | `index_throughput=20435.06–22795.66 files/sec`, `ram_idle=345.07–349.29 MB` ([tauri-v2-run1.txt](bench/tauri-v2-run1.txt)–[run3](bench/tauri-v2-run3.txt)) | yes |
| Electron (Chromium + Rust `napi-rs` + LGPL FFmpeg sidecar) | 14 | 16 | `index_throughput=10566.52–13338.92 files/sec`, `ram_idle=324.02–400.63 MB` ([electron-run1.txt](bench/electron-run1.txt)–[run3](bench/electron-run3.txt)) | yes |
| Flutter Desktop (Dart + Rust FFI / `media_kit`) | 9 | `NOT MEASURED` | Dropped before PoC | no: Findings #6, #7, #8 in [02-spike.md](02-spike.md) |

### Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)

- **Good, because** it scored highest with the independent Blind Judge (`20/25`), was the only candidate to pass the `<= 250 MB` idle RAM target (`144.85–145.21 MB` in runs 1–2; scroll `179.29–179.35 MB`), and natively decodes `.HEIC` (`Magick.NET`) and HEVC `.MOV` + audio (`LibVLC` LGPL) in-process at `91.93–97.27 ms` with zero transcoding and zero external FFmpeg sidecar (`bench/avalonia-run1.txt`–`run3.txt`).
- **Good, because** a single C# codebase eliminates IPC serialization overhead, achieves `6,359.63–6,742.34 files/sec` indexing, `0.189–0.2227 sec` dedup, `60.96–65.19 ms` live watch p95, `100%` Live Photo pairing via `MetadataExtractor`, and `99.92%` shared cross-platform LOC (`bench/avalonia-run1.txt`).
- **Bad, because** run 3 hit a `319.65 MB` idle (`353.73 MB` scroll) working-set spike that needs profiling/GC tuning, and `LibVLCSharp.Avalonia`'s native `VideoView` introduces HWND airspace limitations for translucent HUD overlays (`bench/avalonia-rationale.md`).
- **Not measured:** macOS `osx-arm64` runtime, 4K HDR 10-bit decode throughput, final self-contained installer size, and multi-hour GC soak stability.

### Tauri v2 (Rust + WebView2 + LGPL FFmpeg sidecar)

- **Good, because** it delivered the fastest raw indexing (`20,435.06–22,795.66 files/sec`), BLAKE3 dedup (`0.0573–0.06 sec`), live watch (`50.11–53.09 ms`), and cached Live Photo readiness (`29.56–34.01 ms`), with a clean `100%`-shared Rust core (`bench/tauri-v2-run1.txt`–`run3.txt`).
- **Bad, because** Windows Edge WebView2's multi-process Chromium tree breached the `<= 250 MB` idle RAM gate in all three runs (`345.07–349.29 MB` idle, `435.82–440.42 MB` scroll), and vanilla-Windows HEVC `.MOV` playback requires shipping an external LGPL FFmpeg sidecar plus a hardened loopback HTTP range server (`bench/tauri-v2-rationale.md`).
- **Not measured:** Cold uncached 4K HEVC transcode latency, macOS WKWebView custom-scheme parity, and packaged MSI/DMG sizes.

### Electron (Chromium + Rust `napi-rs` + LGPL FFmpeg sidecar)

- **Good, because** `napi-rs` achieved `10,566.52–13,338.92 files/sec` indexing and `0.0596–0.0716 sec` dedup, paired with a bearer-authenticated loopback HTTP `206` server and mature Chromium rendering (`bench/electron-run1.txt`–`run3.txt`).
- **Bad, because** it scored lowest (`16/25`), breached idle RAM in all three runs (`324.02–400.63 MB`), adds dual-language JS/Rust/`ffmpeg` glue and heavy unpacked Electron runtime overhead, and exhibited Node v26/npm v11 Electron install friction (`bench/electron-rationale.md`).
- **Not measured:** macOS Universal code signing/notarization and `electron-libmpv` texture integration.

## Recommendation

**Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)**, selected via Blind Judge winner (`20/25`), because:
- It is the only candidate that cleared the `<= 250 MB` idle RAM gate (`144.85–145.21 MB` in runs 1–2; `179.29–179.35 MB` scroll) while keeping `6x+` margin on indexing (`6,359.63–6,742.34 files/sec`) and `2.5x+` margin on Live Photo latency (`91.93–97.27 ms`).
- In-process LGPL `LibVLC` + `Magick.NET` eliminates external FFmpeg transcoding, disk cache churn, and loopback HTTP server security surface for vanilla-Windows `.HEIC` and HEVC `.MOV` playback.
- A single `.NET 10` / C# architecture (`99.92%` shared LOC) simplifies build, debugging, and maintenance relative to multi-runtime web+native bridges.

## Trade-offs Accepted

| We give up | We get | Mitigation |
|---|---|---|
| Fastest raw Rust indexing (`20,435–22,796` vs `6,360–6,742 files/sec`) and web CSS/React ecosystem (`Tauri v2`) | Single-language C# codebase, lower baseline RAM (`144.85–145.21 MB` vs `345.07–349.29 MB`), and zero-transcode in-process HEVC `.MOV` playback | Keep SQLite WAL keyset pagination and async thumbnail pipelines strictly off the UI thread (`6,360–6,742 files/sec` measured in `bench/avalonia-run1.txt`–`run3.txt`). |
| First-party `VirtualizingWrapPanel` (absent in core Avalonia; `ItemsRepeater` retired) | Built-in `VirtualizingStackPanel` row-chunking proven across `10,000` rows in `bench/avalonia-run1.txt` | Encapsulate responsive row-chunk calculation (dynamic column count on window resize) inside a dedicated, unit-tested `TimelineGrid` control. |
| Airspace-free native video HUD overlays with `LibVLCSharp.Avalonia` `VideoView` | Hardware-accelerated, zero-transcode LGPL HEVC playback on vanilla Windows and macOS | Use `LibVLC` callback-to-`WriteableBitmap` Skia surface for short (`<= 3s`) Live Photo hover/long-press overlays (zero airspace, clean crossfade!) and reserve `VideoView` (or Skia frame surface) for full-screen video playback. |
| Zero-dependency OS Trash & Keychain wrappers (`Electron` first-party APIs) | Leaner non-Chromium runtime with no external sidecars | Isolate OS-specific adapters behind `IPlatformTrash` (Windows `SHFileOperation` / macOS `NSFileManager`) and `ISecretStore` (Windows Credential Manager / macOS Keychain). |

## Rollout

| Step | Scope | Reversible by | Done when |
|---|---|---|---|
| 1 | Production `.NET 10` Avalonia solution skeleton, SQLite WAL repository with keyset pagination `(captured_at DESC, id DESC)`, and deterministic date waterfall + `ContentIdentifier` Live Photo indexer | Deleting branch / swapping UI layer while keeping SQLite schema | Indexing benchmark `>= 1,000 files/sec`, `100%` Live Photo precision/recall, zero UI-thread DB calls |
| 2 | Disk-backed two-tier WebP thumbnail cache (`Magick.NET` + `LibVLC` frame extraction) with bounded LRU memory cache & async UI decoding | Swapping decoder adapter behind `IMediaDecoder` | `100%` codec coverage across `.JPG`/`.PNG`/`.HEIC`/`.MOV` (H.264 & HEVC) and idle/scroll RAM consistently `<= 250 MB` / `<= 500 MB` across 5 consecutive runs (fixing run 3 spike) |
| 3 | Responsive virtualized `TimelineGrid` (`VirtualizingStackPanel` row chunking) + Live Photo interactive playback modes (long press, hover, auto-play) using airspace-free Skia frame surface | Feature flag between Skia callback surface and `VideoView` | Smooth 10k+ row scroll with window resize reflow, `<= 250 ms` Live Photo trigger-to-frame with audio, zero HUD airspace clipping |
| 4 | Real-time `FileSystemWatcher` incremental sync (64 KB buffer + overflow rescan fallback) + 2-stage BLAKE3 cross-folder deduplication + notification toast & review screen | Disabling watcher/dedup background worker | Watch latency `<= 1,000 ms` p95, `100%` dedup recall / `0` FP, recoverable-space toast & side-by-side Trash action verified |
| 5 | Full non-destructive file operations (`IPlatformTrash`, rename/move with undo stack) + Gemini AI sibling editing (`ISecretStore` + `parent_id` linked sibling output + original/AI toggle) | Disabling AI plugin module | `100%` Recycle Bin routing, `100%` byte-identical originals after AI edits, encrypted OS key storage verified |
| 6 | macOS `osx-arm64` build & packaging verification (`VideoLAN.LibVLC.Mac`, `NSFileManager` Trash, macOS Keychain, LGPL dynamic library layout & notarization) | Keeping Windows-only release artifact until macOS passes | Clean `osx-arm64` app bundle verified on macOS hardware with LGPL notices |

## Open Questions

| Question | Owner | Needed before |
|---|---|---|
| What caused Avalonia's run 3 working-set jump (`145 MB` -> `319.65 MB`) — Windows working-set trimming variance, `.NET` Server vs. Workstation GC, or `Magick.NET`/Skia bitmap disposal timing? | Core Eng | Rollout Step 2 |
| Does `LibVLC` `SetVideoCallbacks` -> Skia `WriteableBitmap` sustain 60fps at 4K HEVC on mid-range Windows laptops, or do full-length 4K videos need `VideoView` while Live Photos use Skia callbacks? | Media Eng | Rollout Step 3 |
| Should commercial/store distribution pursue MPEG-LA/HEVC patent licensing review for bundled `libde265`/FFmpeg HEVC software decoders, or ship as personal/open-source desktop tooling? | Product Owner | Public distribution (never blocks MVP) |

## Review Log

| Round | Date | Feedback | Change |
|---|---|---|---|
| 1 | 2026-12-20 | Autonomous end-to-end execution enabled via user global `GEMINI.md` rule; Blind Judge winner (`avalonia`, `20/25`) selected with `tauri-v2` (`18/25`) documented as runner-up. | Finalized RFC with all Blind Judge hardening findings folded into Trade-offs and Rollout Steps 1–6. |
