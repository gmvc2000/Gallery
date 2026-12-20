# Spike: Can a cross-platform Windows-first desktop stack render HEIC stills and play iOS HEVC MOV Live Photos with audio on vanilla Windows (zero Store codecs) while meeting Gallery's indexing, memory, dedup, and non-destructive safety criteria?

| | |
|---|---|
| Idea | [01-brainstorm.md](01-brainstorm.md) |
| Decision this unblocks | Core desktop application framework and local media decoding/playback pipeline for Gallery |
| Timebox | 2h, started 2026-12-20 |
| Skipped | None |

## Exit Criteria

- [x] The question is answered with cited evidence, or marked partial at the timebox.
- [x] A shortlist of at most 3 approaches, each with a reason to stay.
- [x] Every dropped approach has the one finding that dropped it.
- [x] A benchmark plan that follows `benchmark-rubric.md`.

## Candidates

| Approach | From brainstorm row | Researched by |
|---|---|---|
| Tauri v2 (Rust + React/TS) | Row 1 | `research` subagent (Tauri v2 Media Researcher) |
| Flutter Desktop (Dart + Rust FFI / libmpv) | Row 2 | `research` subagent (Flutter Desktop Media Researcher) |
| Electron (TypeScript + Rust N-API Worker) | Row 3 | `research` subagent (Electron Native Media Researcher) |
| Avalonia UI (.NET/C# + Skia + Native Media) | Row 4 | `research` subagent (Avalonia Desktop Media Researcher) |

## Existing Implementations

Production-ready open source evaluated before hand-rolled architecture, per approach.

| Approach | Project | Maturity (version, last release, license) | Fits because | Does not fit because |
|---|---|---|---|---|
| Tauri v2 | [Lap](https://github.com/julyx10/lap) | Pre-1.0 active (`v0.4.2`, GPL-3.0) | Validates Tauri + Rust + SQLite + `libheif`/`libde265` + FFmpeg sidecar + Apple Live Photo HEIC+MOV pairing on local folders. | Copyleft GPL-3.0, Vue 3 frontend rather than React/TS, pre-1.0, relies on platform codecs/remuxing + `mpv` fallbacks. |
| Tauri v2 | [Spacedrive](https://github.com/spacedriveapp/spacedrive) | `v0.4.3` (2025-03-24) / `v2.0.0-alpha.2`, Apache-2.0 | Uses Rust + Tauri v2 + React/TS with local indexing and media views. | Architected as a cross-device VDFS rather than a focused photo gallery; lacks Live Photo `ContentIdentifier` pairing and vanilla-Windows HEVC playback. |
| Tauri v2 | [Mochi](https://github.com/NandySun/mochi) | Pre-1.0 active (`v0.4.0`, MIT + LGPL-2.1+ `libmpv`) | Demonstrates Tauri v2 + React + `libmpv` local desktop playback bypassing WebView2 codec gaps. | Built for movies/TV catalog browsing, not EXIF/HEIC photo indexing, Live Photos, or BLAKE3 dedup. |
| Flutter Desktop | [Ente Photos](https://github.com/ente/ente) / [Immich](https://github.com/immich-app/immich) | Production active 2026 releases, AGPL-3.0 | Both validate Flutter mobile photo timelines and metadata UX. | **None found for local-first Flutter Desktop:** Ente's desktop app uses Electron ([photos-desktop](https://github.com/ente/photos-desktop/releases)) and Immich uses Web UI; both are cloud/server-first and AGPL-3.0. |
| Flutter Desktop | [Aves](https://github.com/deckerst/aves) / [Foto](https://github.com/nbonamy/foto) | Aves `v1.15.x` (BSD-3-Clause); Foto early commits | Local Flutter galleries with strong metadata/justified grid patterns. | Aves is Android-only; Foto is macOS-only; neither provides a Windows 11 + macOS HEIC/HEVC Live Photo SQLite gallery. |
| Electron | [Tropy](https://github.com/tropy/tropy) | Production (`v1.17.3`, Jan 21, 2026, AGPL-3.0) | Actively maintained cross-platform Electron local photo manager with metadata DB. | Specialized for archival research templates; AGPL-3.0; lacks live folder watching, BLAKE3 dedup, and iOS Live Photo HEVC `.MOV` playback. |
| Electron | [Picturama](https://github.com/picturama/picturama) / [Allusion](https://github.com/allusion-app/Allusion) | Picturama `v1.3.0` (MIT, low velocity); Allusion `v1.0.0-rc.10` (Feb 2023, GPL-3.0) | Validates local-first Electron + SQLite / watched-folder photo browsing. | Stalled or aging codebases lacking vanilla-Windows HEIC/HEVC Live Photo playback, `ContentIdentifier` pairing, and Rust `napi-rs` workers. |
| Avalonia UI | [ImageGlass v10](https://github.com/d2phap/ImageGlass) | Production (v10 GA Aug 2026, v10.0.4/v10.0.5, GPLv3 / Commercial) | Rewritten to Avalonia UI for Windows + macOS with HEIC decoding, thumbnail caching, and Motion/Live Photo playback. | Folder-scoped viewer rather than a multi-folder SQLite catalog with BLAKE3 dedup; GPLv3 Classic gates file watching/HDR behind paid Pro. |
| Avalonia UI | [PicView](https://github.com/Ruben2776/PicView) | Production (`v5.3.0`, Dec 1, 2026, GPLv3) | Avalonia UI + .NET NativeAOT on Windows and macOS with HEIC rendering and embedded Motion/Live Photo playback. | Single-folder viewer without persistent multi-folder SQLite indexing, BLAKE3 dedup, or paired `.HEIC`+`.MOV` `ContentIdentifier` matching; GPLv3. |

## Findings

At least four findings per approach; every claim cites a verified source URL.

| # | Approach | Finding | Evidence |
|---|---|---|---|
| 1 | Tauri v2 | Windows WebView2 cannot natively render `.HEIC` in `<img>` tags even with OS extensions installed, requiring Rust-side decoding (`libheif-rs` + dynamically linked LGPL-3.0 `libheif`/`libde265` via `vcpkg`) into cached JPEG/WebP thumbnails. | [WebView2Feedback#1530](https://github.com/MicrosoftEdge/WebView2Feedback/issues/1530), [libheif-rs](https://github.com/Cykooz/libheif-rs) |
| 2 | Tauri v2 | Vanilla Windows 11 WebView2 cannot play HEVC/H.265 `.MOV` Live Photos without Microsoft Store HEVC extensions, so Tauri apps must either transcode/remux via an LGPL-2.1+ FFmpeg sidecar (avoiding `--enable-gpl` encoders like `libx264`/`libx265`) into a WebView-playable format or embed `libmpv`. | [julyx10/lap](https://github.com/julyx10/lap), [FFmpeg Legal](https://ffmpeg.org/legal.html) |
| 3 | Tauri v2 | Tauri's default `asset://` protocol has documented video streaming and memory-spike issues on Windows WebView2, making `register_asynchronous_uri_scheme_protocol` with bounded `206 Partial Content` slices or a loopback `127.0.0.1` HTTP range server necessary for video scrubbing. | [tauri#6375](https://github.com/tauri-apps/tauri/issues/6375), [tauri#4133](https://github.com/tauri-apps/tauri/issues/4133) |
| 4 | Tauri v2 | Mature Rust crates cover SQLite WAL (`rusqlite`), `blake3`, live watching (`notify`), OS Trash (`trash`), OS key storage (`keyring`), and pure-Rust HEIC/MOV parsing (`nom-exif`), though direct extraction of Apple MakerNote tag `0x0011` and QuickTime `com.apple.quicktime.content.identifier` needs PoC validation. | [rusqlite](https://crates.io/crates/rusqlite), [blake3](https://crates.io/crates/blake3), [notify](https://crates.io/crates/notify), [trash](https://crates.io/crates/trash), [nom-exif](https://github.com/mindeng/nom-exif) |
| 5 | Flutter Desktop | `media_kit` (`^1.2.6`) bundles LGPLv3+ `libmpv` and FFmpeg with Direct3D textures on Windows to play HEVC `.MOV` + audio without Store codecs, and `flutter_rust_bridge` (`v2.13.0`) streams `Vec<u8>` thumbnails and SQLite queries from Rust to Dart. | [media-kit](https://github.com/media-kit/media-kit), [pub.dev/media_kit](https://pub.dev/packages/media_kit), [flutter_rust_bridge releases](https://github.com/fzyzcjy/flutter_rust_bridge/releases) |
| 6 | Flutter Desktop | Flutter 3.47 (Aug 2026) made Impeller the default desktop renderer on Windows (with Skia opt-out planned for removal), surfacing external GPU texture black-screen regressions with `media_kit` and Windows WIC image decoding bugs (`flutter#197771`). | [Flutter Impeller Docs](https://docs.flutter.dev/perf/impeller), [media-kit issues](https://github.com/media-kit/media-kit/issues), [flutter#197771](https://github.com/flutter/flutter/issues/197771) |
| 7 | Flutter Desktop | Flutter lacks out-of-the-box `.HEIC` decoding on Windows (`flutter#20522`), retains full-res bitmaps in `ImageCache` causing Windows scroll/resize RAM spikes (`flutter#191050`), and relies on non-native Flutter-drawn context menus on Windows (`super_context_menu`). | [flutter#20522](https://github.com/flutter/flutter/issues/20522), [flutter#191050](https://github.com/flutter/flutter/issues/191050), [super_context_menu](https://pub.dev/packages/super_context_menu) |
| 8 | Flutter Desktop | No production open-source local-first photo gallery ships on Flutter Desktop; both major Flutter-mobile photo ecosystems (Ente Photos and Immich) chose Electron or Web UI for desktop instead. | [ente/photos-desktop](https://github.com/ente/photos-desktop/releases), [immich-app/immich](https://github.com/immich-app/immich) |
| 9 | Electron | Stock Electron binaries omit `.HEIC` image decoding and software HEVC `.MOV` decoding on vanilla Windows 11 without Microsoft Store extensions (`electron#27943`, `#41815`), and `sharp` prebuilds also exclude HEIC/HEVC. | [electron#27943](https://github.com/electron/electron/issues/27943), [electron#41815](https://github.com/electron/electron/issues/41815), [sharp HEIF docs](https://sharp.pixelplumbing.com/api-output#heif) |
| 10 | Electron | Playing HEVC `.MOV` Live Photos on vanilla Windows in Electron requires bundling either `libmpv` (`electron-libmpv`) or an LGPL FFmpeg transcode/remux sidecar (avoiding custom-patched Chromium maintenance). | [electron-libmpv](https://github.com/REVENGE977/electron-libmpv), [electron-media-patch](https://github.com/5rahim/electron-media-patch) |
| 11 | Electron | Rust `napi-rs` provides a Node-API ABI-stable native worker across Electron upgrades with built-in macOS universal (`x64`+`arm64`) binary tooling, replacing fragile V8 C++ addon rebuilds for SQLite WAL, BLAKE3, watching, and HEIC decoding. | [napi-rs](https://napi.rs/) |
| 12 | Electron | Electron includes first-party `shell.trashItem` and `safeStorage` (Windows DPAPI / macOS Keychain) plus `@electron/universal` packaging, at the cost of bundling Chromium + Node.js binaries and deep macOS code-signing/notarization of unpacked native libs. | [Electron shell](https://www.electronjs.org/docs/latest/api/shell), [Electron safeStorage](https://www.electronjs.org/docs/latest/api/safe-storage), [@electron/universal](https://github.com/electron/universal), [Electron code-signing](https://www.electronjs.org/docs/latest/tutorial/code-signing), [Electron releases](https://github.com/electron/electron/releases) |
| 13 | Avalonia UI | `LibVLCSharp` (LGPL-3.0) with `VideoLAN.LibVLC.Windows` (LGPL-2.1-or-later) and `VideoLAN.LibVLC.Mac` (including `osx-arm64`) decodes HEVC `.MOV` + audio natively on vanilla Windows and macOS without Store extensions. | [LibVLCSharp](https://github.com/videolan/libvlcsharp), [VideoLAN.LibVLC.Windows](https://www.nuget.org/packages/VideoLAN.LibVLC.Windows) |
| 14 | Avalonia UI | `LibVLCSharp.Avalonia`'s native `VideoView` introduces airspace overlay limits and macOS Retina flicker, whereas zero-airspace `LibMpv.Avalonia` depends on OpenGL/ANGLE on Windows and deprecated OpenGL (not Metal) on macOS, and CPU-blitted `FFmpegVideoPlayer.Avalonia` increases CPU/memory copy cost. | [LibVLCSharp](https://github.com/videolan/libvlcsharp), [LibMpv-OpenGL](https://github.com/mysteryx93/LibMpv-OpenGL), [FFmpegVideoPlayer.Avalonia](https://github.com/jojomondag/FFmpegVideoPlayer.Avalonia) |
| 15 | Avalonia UI | `Magick.NET` (Apache-2.0 wrapper + LGPL-3.0 `libheif`/`libde265`) decodes `.HEIC` without Store codecs; `MetadataExtractor` parses Apple MakerNote tag `0x0011` and QuickTime `com.apple.quicktime.content.identifier` natively; `Microsoft.Data.Sqlite` supports WAL (sync under the hood, requires background thread offload) and `Blake3.NET` provides SIMD hashing. | [Magick.NET](https://github.com/dlemstra/Magick.NET), [metadata-extractor-dotnet](https://github.com/drewnoakes/metadata-extractor-dotnet), [Microsoft.Data.Sqlite Async](https://learn.microsoft.com/en-us/dotnet/standard/data/sqlite/async), [Blake3.NET](https://github.com/xoofx/Blake3.NET) |
| 16 | Avalonia UI | Core Avalonia has no built-in `VirtualizingWrapPanel` and retired `Avalonia.Controls.ItemsRepeater`; `.NET`'s `FileSystemWatcher` has a 4 KB–64 KB internal buffer cap prone to overflow during bulk imports, and OS Trash / secret storage require platform-specific glue or third-party packages. | [AvaloniaUI/Avalonia](https://github.com/AvaloniaUI/Avalonia), [FileSystemWatcher.InternalBufferSize](https://learn.microsoft.com/en-us/dotnet/api/system.io.filesystemwatcher.internalbuffersize), [Devlooped.CredentialManager](https://www.nuget.org/packages/Devlooped.CredentialManager) |

## Risks

| Approach | Risk | Likelihood | Impact | How the PoC tests it |
|---|---|---|---|---|
| Tauri v2 | Live Photo HEVC `.MOV` transcode latency exceeds `250 ms` or drops audio on vanilla Windows 11 | high | high | Run LGPL FFmpeg sidecar transcode-to-cached WebM/MP4 + loopback HTTP Range server on HEVC `.MOV` Live Photo fixtures and measure warm trigger-to-first-frame latency and audio verification. |
| Tauri v2 | `nom-exif` misses Apple MakerNote `0x0011` or QuickTime `ContentIdentifier` on real iOS pairs | med | med | Execute pairing harness across fixtures with matching `ContentIdentifier` metadata (different filenames) and matching folder+stem fallback; verify 100% precision/recall. |
| Tauri v2 | Windows MSVC `vcpkg` build/DLL packaging fragility for `libheif-rs` + `libde265` | med | med | Build release binary on Windows MSVC, load `.HEIC` fixtures cleanly via bundled dynamic DLLs, and audit `ffmpeg -buildconf` for zero GPL flags. |
| Electron | Chromium + `napi-rs` + media worker exceeds `250 MB` idle / `500 MB` active scroll RAM thresholds | high | high | Measure full process-tree working set (main + renderer + GPU + utility processes) at idle and during sustained scroll over 10,000 synthetic library items. |
| Electron | HEVC `.MOV` Live Photo playback via `electron-libmpv` or FFmpeg sidecar fails or lags on vanilla Windows | high | high | Run identical vanilla-Windows Live Photo playback benchmark measuring trigger-to-first-frame latency and audio presence without OS HEVC extensions. |
| Avalonia UI | `LibVLCSharp` airspace / overlay clipping vs. `LibMpv` OpenGL macOS deprecation breaks Live Photo UX | high | high | Render Live Photo still + video overlay with HUD controls on Windows 11, measure trigger-to-frame latency, and document macOS rendering-path parity. |
| Avalonia UI | Missing first-party `VirtualizingWrapPanel` / retired `ItemsRepeater` degrades 10,000-item grid scrolling or RAM | high | med | Benchmark scrolling a 10,000-row virtualized grid in Avalonia and capture working-set RAM and scroll stability. |
| Avalonia UI | `FileSystemWatcher` 64 KB buffer overflow during bulk drops causes missed index events | med | med | Drop a burst of files into a watched folder and verify index latency (`<= 1,000 ms` p95) and overflow recovery. |
| Flutter Desktop | Flutter 3.47+ Windows Impeller breaks `media_kit` GPU textures (black screen) as Skia fallback is removed | high | high | Dropped before PoC (Finding #6); would require disabling Impeller, which Flutter plans to remove. |

## Scored Shortlist

Scale: `1` (worst) to `5` (best) per column derived strictly from findings above (`Operational cost`: 5 = lowest build/packaging/licensing burden; `Risk`: 5 = lowest technical risk). Keep at most 3.

| Approach | Fit to success criteria | Maturity | Operational cost | Risk | Total | Keep? Why |
|---|---|---|---|---|---|---|
| Tauri v2 (Rust + React/TS) | 4 | 4 | 4 | 3 | 15 | **keep:** Proven local-gallery precedent (`lap`), native Rust core for indexing/dedup/watching, strong React virtualized grid; PoC tests FFmpeg sidecar latency & loopback streaming. |
| Avalonia UI (.NET/C# + Skia + Native Media) | 4 | 4 | 3 | 3 | 14 | **keep:** Proven Windows+macOS image viewers (`ImageGlass v10`, `PicView`), zero-transcode LGPL `LibVLC` HEVC playback, built-in `ContentIdentifier` parsing; PoC tests video overlay airspace & virtualized grid. |
| Electron (TypeScript + Rust N-API Worker) | 4 | 4 | 3 | 3 | 14 | **keep:** Uniform Chromium rendering, ABI-stable `napi-rs` Rust worker, first-party Trash & secret storage; PoC directly benchmarks Chromium RAM vs. WebView2 (Tauri) and Skia (Avalonia). |
| Flutter Desktop (Dart + Rust FFI / libmpv) | 3 | 2 | 2 | 2 | 9 | **drop:** Dropped on Findings #6, #7, and #8 — Flutter 3.47 Windows Impeller `media_kit` external-texture black-screen regressions while Skia opt-out is being removed, zero production Flutter Desktop photo galleries (Ente/Immich both avoided it), and 3-language Dart+Rust+C++ toolchain overhead. |

## Benchmark Plan

Per `benchmark-rubric.md` § Benchmark Plan.

| Field | Value |
|---|---|
| Script | `docs/rnd/gallery-desktop-stack/bench/run-bench.ps1` |
| Invocation | `powershell -ExecutionPolicy Bypass -File docs/rnd/gallery-desktop-stack/bench/run-bench.ps1 <variant-path>` |
| Runs per variant | `3` |
| Fixture / load | Shared deterministic corpus in `docs/rnd/gallery-desktop-stack/bench/fixtures/`: `1,000` mixed local files across `3` nested folders (`.JPG`, `.PNG`, `.HEIC`, `.MOV` H.264 & HEVC with AAC audio, `20` paired Live Photos testing both `ContentIdentifier` metadata and folder+stem fallback, and `50` planted exact cross-folder duplicates), plus a `10,000`-row seeded SQLite timeline for virtualized scroll RAM tests and `10` live watch create/rename/delete events. |
| Environment | Windows 11 `x86_64` developer host with local SSD; vanilla codec constraint enforced (variants must decode `.HEIC` and HEVC `.MOV` via bundled LGPL decoders without relying on Windows Media Foundation Store extensions). Differs from production: synthetic/seeded local corpus on a single Windows host rather than heterogeneous user HDDs/GPUs and macOS hardware. |

Output contract enforced by `run-bench.ps1`:
- First line: `variant=<name> run=<N> date=<ISO> host=<arch/os>`
- Every metric printed on its own line as `metric=value unit` (or `metric=NOT MEASURED` if unmeasurable).
- Full unedited stdout + stderr redirected to `docs/rnd/gallery-desktop-stack/bench/<variant>-run<N>.txt`.
- Runnable proof command and output captured to `docs/rnd/gallery-desktop-stack/bench/<variant>-runs.txt`.

| Metric | Unit | How measured | Pass threshold (from success criteria) |
|---|---|---|---|
| `index_throughput` | `files/sec` | Cold metadata-only scan (walk + EXIF/filename/mtime waterfall + SQLite WAL commit) over `1,000`-file corpus | `>= 1,000 files/sec` and `0` unhandled crashes |
| `codec_coverage` | `percent` | Automated decode/thumbnail verification across `.JPG`, `.PNG`, `.HEIC`, and `.MOV` (H.264 & HEVC) without Store extensions | `100%` |
| `live_photo_precision` | `percent` | Paired Live Photo precision across `ContentIdentifier` and folder+stem fixtures (paired `.MOV` excluded from timeline count) | `100%` |
| `live_photo_recall` | `percent` | Paired Live Photo recall across `ContentIdentifier` and folder+stem fixtures | `100%` |
| `live_photo_latency_p95` | `ms` | Trigger-to-first-rendered-frame p95 across cached Live Photo playback runs with verified non-silent audio track | `<= 250 ms` |
| `dedup_runtime` | `sec` | Two-stage size + partial/full BLAKE3 dedup scan across `1,000`-file multi-folder corpus with `50` exact duplicates | `<= 5 sec` (`100%` recall, `0` false positives) |
| `watch_latency_p95` | `ms` | File create/rename/delete in watched directory to SQLite row update p95 (incremental, zero full rescan) | `<= 1,000 ms` |
| `ram_idle` | `MB` | Full process-tree working set settled after app launch on `10,000`-row library | `<= 250 MB` |
| `ram_scroll` | `MB` | Peak full process-tree working set during sustained virtualized scroll across `10,000`-row library | `<= 500 MB` |
| `trash_safety` | `percent` | Delete test verifying files move to Windows Recycle Bin instead of permanent unlink | `100%` |
| `sibling_edit_integrity` | `percent` | Mock AI-edit sibling save verifying original file SHA-256 unchanged and `parent_id` linked in SQLite | `100%` |
| `shared_code_pct` | `percent` | Static line-count ratio of platform-agnostic core+UI code to total PoC LOC, with documented macOS build path | `>= 80%` (`0` Windows-only core locks) |

## Answer

**Yes — three viable cross-platform stacks can meet vanilla-Windows `.HEIC` and HEVC `.MOV` Live Photo requirements without Microsoft Store extensions, with distinct trade-offs to benchmark in Phase 3**, because Findings #1–#4 (Tauri v2 + Rust + `libheif-rs` + LGPL FFmpeg sidecar), Findings #9–#12 (Electron + `napi-rs` + `libmpv`/FFmpeg), and Findings #13–#16 (Avalonia UI + LGPL `LibVLC` + `Magick.NET` + `MetadataExtractor`) establish working zero-Store-codec paths, while Findings #6–#8 drop Flutter Desktop due to Windows Impeller `media_kit` texture regressions and lack of desktop photo gallery precedent.

## Status

| Date | Status | Note |
|---|---|---|
| 2026-12-20 | ready for Gate 2 | All 4 parallel research reports merged; 3-approach shortlist and benchmark plan completed |
