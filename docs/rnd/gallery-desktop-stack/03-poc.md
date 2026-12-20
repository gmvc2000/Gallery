# PoC: Gallery Desktop Stack & Media Pipeline

| | |
|---|---|
| Brainstorm | [01-brainstorm.md](01-brainstorm.md) |
| Spike | [02-spike.md](02-spike.md) |
| Benchmark script | [bench/run-bench.ps1](bench/run-bench.ps1) |
| Adapter contract | [bench/CONTRACT.md](bench/CONTRACT.md) |
| Host environment | `AMD64/Windows-10.0.26300.0` (Windows 11 x64, local SSD, zero Store HEIF/HEVC extensions relied upon) |
| Runs per variant | `3` sequential runs (`run1`, `run2`, `run3`) |
| Skipped | None |

## Variant Rationales (Copied from PoCs)

- **Tauri v2 (`tauri-v2`):** [bench/tauri-v2-rationale.md](bench/tauri-v2-rationale.md) — Rust core (`rusqlite` WAL, `blake3`, `notify`, `trash`), pure-LGPL FFmpeg sidecar (`libopenh264` + `aac` cache) + loopback HTTP/1.1 `206` range server, Tauri v2 WebView2 UI.
- **Avalonia UI (`avalonia`):** [bench/avalonia-rationale.md](bench/avalonia-rationale.md) — Single-language `.NET 10` / C# Avalonia 11 Skia UI, in-process `Magick.NET` (LGPL `libheif`/`libde265`), in-process `LibVLCSharp` (`VideoLAN.LibVLC.Windows` LGPL), `MetadataExtractor`, `Microsoft.Data.Sqlite` WAL, `Blake3`.
- **Electron (`electron`):** [bench/electron-rationale.md](bench/electron-rationale.md) — Electron 35.7.5 Chromium UI + Rust `napi-rs` native worker (`rusqlite` WAL, `blake3`, `notify`, `trash`), pure-LGPL FFmpeg sidecar (WebM VP8+Opus cache) + bearer-authenticated loopback HTTP `206` range server.

## Comparison Table (Verbatim from `bench/`)

| Metric | Threshold | `tauri-v2` (run1 / run2 / run3) | `avalonia` (run1 / run2 / run3) | `electron` (run1 / run2 / run3) | Source |
|---|---|---|---|---|---|
| `index_throughput` | `>= 1,000 files/sec` | `22795.66` / `20435.06` / `21848.32` files/sec | `6359.63` / `6742.34` / `6602.74` files/sec | `10566.52` / `12748.58` / `13338.92` files/sec | [tauri-v2-run1.txt](bench/tauri-v2-run1.txt), [avalonia-run1.txt](bench/avalonia-run1.txt), [electron-run1.txt](bench/electron-run1.txt) (`run1`–`run3`) |
| `index_row_count` | `980 rows` (`0` leaked `.mov`) | `980` / `980` / `980` (`0` leaked) | `980` / `980` / `980` (`0` leaked) | `980` / `980` / `980` (`0` leaked) | `bench/*-run1.txt`..`run3.txt` |
| `codec_coverage` | `100%` | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `bench/*-run1.txt`..`run3.txt` |
| `live_photo_precision` | `100%` | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `bench/*-run1.txt`..`run3.txt` |
| `live_photo_recall` | `100%` | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `bench/*-run1.txt`..`run3.txt` |
| `live_photo_latency_p95` | `<= 250 ms` | `30.36` / `34.01` / `29.56` ms | `91.93` / `92.93` / `97.27` ms | `68.09` / `82.01` / `64.33` ms | `bench/*-run1.txt`..`run3.txt` |
| `live_photo_audio_verified` | `true` | `true` / `true` / `true` | `true` / `true` / `true` | `true` / `true` / `true` | `bench/*-run1.txt`..`run3.txt` |
| `dedup_runtime` | `<= 5 sec` (`100%` recall, `0` FP) | `0.06` / `0.0573` / `0.0583` sec (`100%`, `0` FP) | `0.196` / `0.189` / `0.2227` sec (`100%`, `0` FP) | `0.0596` / `0.0603` / `0.0716` sec (`100%`, `0` FP) | `bench/*-run1.txt`..`run3.txt` |
| `watch_latency_p95` | `<= 1,000 ms` | `53.09` / `50.11` / `52.05` ms | `60.96` / `65.19` / `61.06` ms | `54.3` / `54.1` / `58.44` ms | `bench/*-run1.txt`..`run3.txt` |
| `ram_idle` | `<= 250 MB` | `349.29` / `347.36` / `345.07` MB (FAIL) | `144.85` / `145.21` / `319.65` MB (2/3 PASS) | `400.63` / `324.26` / `324.02` MB (FAIL) | `bench/*-run1.txt`..`run3.txt` |
| `ram_scroll` | `<= 500 MB` | `440.42` / `438.44` / `435.82` MB | `179.35` / `179.29` / `353.73` MB | `440.64` / `363.05` / `363.02` MB | `bench/*-run1.txt`..`run3.txt` |
| `trash_safety` | `100%` | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `bench/*-run1.txt`..`run3.txt` |
| `sibling_edit_integrity` | `100%` | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `100` / `100` / `100` percent | `bench/*-run1.txt`..`run3.txt` |
| `shared_code_pct` | `>= 80%` | `100` percent (`2595` lines) | `99.92` percent (`2466` lines) | `100` percent (`2223` lines) | `bench/*-run1.txt`..`run3.txt` |

## Independent Blind Judge Scores (Pasted Unchanged)

| Variant | correctness | performance | simplicity | operability | extensibility | Total | Rationale (2 to 4 sentences, cites bench files) |
|---|---:|---:|---:|---:|---:|---:|---|
| tauri-v2 | 4 | 3 | 4 | 3 | 4 | 18 | Passes 8 of 9 criteria with the fastest indexing (`20,435–22,796 files/sec`), dedup (`0.057–0.060 s`), watch (`50.11–53.09 ms`), and cached playback (`29.56–34.01 ms`), plus verified UI execution (`bench/tauri-v2-run1.txt`, `bench/tauri-v2-run2.txt`, `bench/tauri-v2-run3.txt`, `bench/tauri-v2-runs.txt`). However, WebView2's multi-process tree consistently fails the `<= 250 MB` idle RAM target at `345.07–349.29 MB` (scroll passes at `435.82–440.42 MB`, matching the floor documented in `bench/tauri-v2-rationale.md`). Source inspection shows a clean, 100%-shared `gallery-core` crate and paginated zero-bundler UI, but operability is docked for relying on an external LGPL `ffmpeg` sidecar, an unauthenticated `/thumb?p=` loopback HTTP server with `Access-Control-Allow-Origin: *` and `csp: null`, and silent DB error drops in `watcher.rs`. |
| avalonia | 4 | 4 | 4 | 4 | 4 | 20 | Passes all functional criteria with authentic in-process `Magick.NET` and `LibVLC` decoding (`6,360–6,742 files/sec` indexing, `91.93–97.27 ms` playback, `60.96–65.19 ms` watch, `0.189–0.223 s` dedup) and verified UI execution (`bench/avalonia-run1.txt`, `bench/avalonia-run2.txt`, `bench/avalonia-run3.txt`, `bench/avalonia-runs.txt`). It is the only variant to clear the `<= 250 MB` idle RAM budget—achieving `144.85–145.21 MB` idle and `179.29–179.35 MB` scroll in runs 1–2—but an unexplained run 3 spike to `319.65 MB` idle (`353.73 MB` scroll) breaches the idle gate and keeps correctness and performance below 5. Single-language C# packaging avoids IPC and external sidecars on the happy path, though production extensibility and operability require addressing eager `List<PhotoTile>` loading, synchronous UI-thread thumbnail decode/eviction `Dispose()`, conditional macOS `LibVLC`/`NSFileManager` wiring, and the `VideoView` HWND airspace caveat (`bench/avalonia-rationale.md`). |
| electron | 3 | 3 | 3 | 3 | 4 | 16 | Hits strong Rust `napi-rs` worker throughput (`10,567–13,339 files/sec` indexing, `0.060–0.072 s` dedup, `54.1–58.44 ms` watch, `64.33–82.01 ms` playback) with verified UI execution (`bench/electron-run1.txt`, `bench/electron-run2.txt`, `bench/electron-run3.txt`, `bench/electron-runs.txt`). Like Tauri, Chromium fails the `<= 250 MB` idle RAM target across all three runs (`324.02–400.63 MB`, scroll `363.02–440.64 MB`), and source inspection reveals `create_sibling_edit` writes a hardcoded 1x1 PNG stub instead of transforming the original image. While its bearer-authenticated HTTP 206 server, `contextIsolation`, paginated SQLite queries, and wired `<video>` overlay give a clear path to production, multi-layer JS/Rust/`ffmpeg`/`ffprobe` glue, ~300 MB unpacked runtime, `file:///` thumbnail URLs, and Node v26/npm v11 Electron install quirks (`bench/electron-rationale.md`) weigh down simplicity and operability. |

## Runnable Proof (Copied from `bench/*-runs.txt`)

- **Tauri v2** ([bench/tauri-v2-runs.txt](bench/tauri-v2-runs.txt)):
  - Command: `target\release\gallery-ui.exe --db C:\Users\costa\.gemini\antigravity\scratch\gallery\docs\rnd\gallery-desktop-stack\bench\fixtures\seeded-10k.db --bench-scroll`
  - Exit code: `0` — Output: `UI_READY`, `UI_SCROLL_DONE`
- **Avalonia UI** ([bench/avalonia-runs.txt](bench/avalonia-runs.txt)):
  - Command: `bin\Release\net10.0\GalleryAvalonia.exe --db C:\Users\costa\.gemini\antigravity\scratch\gallery\docs\rnd\gallery-desktop-stack\bench\fixtures\seeded-10k.db --bench-scroll`
  - Exit code: `0` — Output: `UI_READY`, `UI_SCROLL_DONE`
- **Electron** ([bench/electron-runs.txt](bench/electron-runs.txt)):
  - Command: `node_modules\electron\dist\electron.exe . --db C:\Users\costa\.gemini\antigravity\scratch\gallery\docs\rnd\gallery-desktop-stack\bench\fixtures\seeded-10k.db --bench-scroll`
  - Exit code: `0` — Output: `UI_READY`, `UI_SCROLL_DONE`

## What Was Not Measured

- **macOS runtime execution:** All 9 benchmark runs executed on Windows 11 (`AMD64/Windows-10.0.26300.0`); macOS `osx-arm64` compilation, notarization, Keychain prompts, and `LibVLC`/`VideoView` Retina rendering remain `NOT MEASURED`.
- **Cold uncached 4K HDR Live Photo transcode latency:** `playback-bench` timed warm cached playback (`tauri-v2` and `electron`) vs. zero-transcode direct `LibVLC` load (`avalonia`) on a `320x240` HEVC `.MOV` fixture; cold first-play transcode on 4K 10-bit HDR iPhone clips is `NOT MEASURED`.
- **100,000+ row database and multi-hour RAM soak:** UI scrolling was measured over `10,000` seeded rows for `5` seconds; 100k+ row query tail latency and multi-hour GC/cache retention (including diagnosing Avalonia's run 3 `319.65 MB` working-set spike) are `NOT MEASURED`.
- **Packaged installer binary size & live Gemini API editing:** Final MSI/DMG bundle sizes and live Gemini API image-edit round-trip latency are `NOT MEASURED`.

## Deviations

- Portable user-local toolchains (`.tools/`: MinGit `2.56.1`, Node `v26.15.1`, `.NET 10.0.405`, Rust `1.100.1` `x86_64-pc-windows-gnu`, WinLibs MinGW-w64 `16.2.0`, pure-LGPL FFmpeg) were bootstrapped to run builds without Admin UAC elevation.
- `electron-runs.txt` was captured via redirected stdout (`Start-Process -RedirectStandardOutput`) because Windows GUI-subsystem `electron.exe` suppresses direct console stdout unless redirected.

## Recommendation

**Avalonia UI (`20/25` Blind Judge winner)** — the only candidate that cleared the `<= 250 MB` idle RAM target (`144.85–145.21 MB` in runs 1–2) while delivering zero-transcode, in-process LGPL `.HEIC` (`Magick.NET`) and HEVC `.MOV` (`LibVLC`) playback with zero external FFmpeg sidecar. (**Tauri v2** scored `18/25` with the fastest raw Rust backend if a future decision relaxes the idle RAM gate to `<= 400 MB` in exchange for a web UI.)
