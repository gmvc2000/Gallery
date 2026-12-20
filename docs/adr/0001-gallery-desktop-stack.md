---
status: accepted
date: 2026-12-20
decision-makers: Autonomous end-to-end R&D execution (Blind Judge winner: Avalonia UI 20/25; overrideable via superseding ADR)
consulted: Independent Blind Judge subagent; parallel Spike research subagents
informed: Project owner
---

# Adopt Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET) for Gallery Desktop Stack

## Context and Problem Statement

- Gallery needs a local-first cross-platform desktop app (Windows 11 first, macOS portable) that indexes scattered photo/video folders, reunites iOS `.HEIC` + HEVC `.MOV` Live Photos with audio on vanilla Windows (zero paid Microsoft Store extensions), deduplicates across folders with BLAKE3, watches folders live, and supports non-destructive file management + Gemini AI sibling editing.
- Scope: Core desktop UI framework, local media decoding/playback pipeline, SQLite WAL indexing, deduplication, watching, and OS safety adapters. Out of scope: cloud sync, mobile apps, and final visual branding.

## Decision Drivers

- Multi-folder cold metadata indexing `>= 1,000 files/sec` with zero date-parse crashes.
- `100%` decode/thumbnail coverage across `.JPG`, `.PNG`, `.HEIC`, and `.MOV` (H.264 & HEVC) without Microsoft Store extensions.
- `100%` iOS Live Photo pairing precision and recall (`ContentIdentifier` + folder+stem) and `<= 250 ms` p95 warm playback latency with audio.
- Cross-folder BLAKE3 deduplication `<= 5 sec` (`100%` recall, `0` false positives) and live folder watch updates `<= 1,000 ms` p95.
- Full process-tree working set `<= 250 MB` idle and `<= 500 MB` active scroll over `10,000` virtualized items.
- `100%` OS Recycle Bin delete safety, `100%` original-preserving AI sibling edit integrity, and `>= 80%` shared cross-platform codebase.

## Considered Options

- **Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)**
- **Tauri v2 (Rust + WebView2 + LGPL FFmpeg sidecar)**
- **Electron (Chromium + Rust `napi-rs` + LGPL FFmpeg sidecar)**
- **Flutter Desktop (Dart + Rust FFI / `media_kit`)**, dropped at the spike: Findings #6, #7, #8 in [02-spike.md](../rnd/gallery-desktop-stack/02-spike.md)

## Decision Outcome

Chosen option: **"Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)"**, because:
- It won the independent Blind Judge evaluation (`20/25` vs. `18/25` for Tauri v2 and `16/25` for Electron) across [03-poc.md](../rnd/gallery-desktop-stack/03-poc.md).
- It was the only candidate to pass the `<= 250 MB` idle RAM target (`144.85–145.21 MB` idle and `179.29–179.35 MB` scroll in runs 1–2), whereas WebView2 (Tauri v2: `345.07–349.29 MB`) and Chromium (Electron: `324.02–400.63 MB`) exceeded `250 MB` in every run.
- In-process LGPL `LibVLC` and `Magick.NET` decode `.HEIC` and HEVC `.MOV` + audio natively at `91.93–97.27 ms` p95 with zero transcoding, zero external FFmpeg sidecar, and zero loopback HTTP server surface.

### Consequences

- **Good, because** a single `.NET 10` / C# stack (`99.92%` shared LOC) avoids multi-language IPC glue, delivers `6,359.63–6,742.34 files/sec` indexing, and uses `MetadataExtractor` out of the box for Apple `ContentIdentifier` Live Photo pairing.
- **Bad, because** core Avalonia lacks a built-in `VirtualizingWrapPanel` (requiring a maintained `VirtualizingStackPanel` row-chunk grid), `LibVLCSharp.Avalonia` `VideoView` has HWND airspace caveats for overlays (mitigated via Skia `WriteableBitmap` callbacks for Live Photos), and the run 3 `319.65 MB` working-set spike must be diagnosed and bounded in Rollout Step 2.
- **Bad, because** LGPL dynamic library bundling (`VideoLAN.LibVLC.*` + `Magick.NET` `libheif`/`libde265`) adds binary weight and requires keeping dynamic libraries user-replaceable with license notices.

### Confirmation

- Automated CI regression benchmark using `docs/rnd/gallery-desktop-stack/bench/run-bench.ps1` enforcing `index_throughput >= 1,000 files/sec`, `codec_coverage = 100%`, `live_photo_precision/recall = 100%`, `live_photo_latency_p95 <= 250 ms`, `ram_idle <= 250 MB` across 5 consecutive runs, and `trash_safety = 100%`.
- Code review check ensuring all SQLite queries use keyset pagination off the UI thread, all thumbnails decode asynchronously with explicit bitmap disposal, and Windows/macOS OS APIs stay behind `IPlatformTrash` / `ISecretStore`.

## Pros and Cons of the Options

### Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)

- **Good, because** `ram_idle=144.85 / 145.21 MB` (runs 1–2), `ram_scroll=179.35 / 179.29 MB`, `index_throughput=6359.63–6742.34 files/sec`, `live_photo_latency_p95=91.93–97.27 ms` with zero transcoding, `shared_code_pct=99.92%` ([avalonia-run1.txt](../rnd/gallery-desktop-stack/bench/avalonia-run1.txt), [avalonia-run2.txt](../rnd/gallery-desktop-stack/bench/avalonia-run2.txt)).
- **Neutral, because** indexing (`0.148–0.157 s`) and dedup (`0.189–0.223 s`) are slower than Rust but still beat thresholds by `6x` and `22x` respectively ([avalonia-run3.txt](../rnd/gallery-desktop-stack/bench/avalonia-run3.txt)).
- **Bad, because** `ram_idle=319.65 MB` / `ram_scroll=353.73 MB` occurred in run 3 ([avalonia-run3.txt](../rnd/gallery-desktop-stack/bench/avalonia-run3.txt)), and `VideoView` airspace plus custom row-chunk virtualization require explicit engineering ([avalonia-rationale.md](../rnd/gallery-desktop-stack/bench/avalonia-rationale.md)).

### Tauri v2 (Rust + WebView2 + LGPL FFmpeg sidecar)

- **Good, because** `index_throughput=20435.06–22795.66 files/sec`, `dedup_runtime=0.0573–0.06 sec`, `watch_latency_p95=50.11–53.09 ms`, `live_photo_latency_p95=29.56–34.01 ms`, `shared_code_pct=100%` ([tauri-v2-run1.txt](../rnd/gallery-desktop-stack/bench/tauri-v2-run1.txt)–[run3](../rnd/gallery-desktop-stack/bench/tauri-v2-run3.txt)).
- **Neutral, because** `ram_scroll=435.82–440.42 MB` stayed under the `500 MB` active scroll cap.
- **Bad, because** WebView2's multi-process tree failed `<= 250 MB` idle RAM on all runs (`ram_idle=345.07–349.29 MB`) and requires an external LGPL FFmpeg sidecar + hardened loopback HTTP range server ([tauri-v2-rationale.md](../rnd/gallery-desktop-stack/bench/tauri-v2-rationale.md)).

### Electron (Chromium + Rust `napi-rs` + LGPL FFmpeg sidecar)

- **Good, because** `index_throughput=10566.52–13338.92 files/sec`, `dedup_runtime=0.0596–0.0716 sec`, `watch_latency_p95=54.1–58.44 ms`, and mature first-party OS APIs ([electron-run1.txt](../rnd/gallery-desktop-stack/bench/electron-run1.txt)–[run3](../rnd/gallery-desktop-stack/bench/electron-run3.txt)).
- **Bad, because** Chromium failed `<= 250 MB` idle RAM on all runs (`ram_idle=324.02–400.63 MB`), adds dual-language JS/Rust/FFmpeg glue and heavy unpacked bundle overhead, and scored lowest (`16/25`) ([electron-rationale.md](../rnd/gallery-desktop-stack/bench/electron-rationale.md)).

## More Information

| | |
|---|---|
| RFC | [04-rfc.md](../rnd/gallery-desktop-stack/04-rfc.md) |
| PoC and judge scores | [03-poc.md](../rnd/gallery-desktop-stack/03-poc.md) |
| Raw benchmark output | [bench/](../rnd/gallery-desktop-stack/bench/) |
| Skipped phases | None |
| Revisit when | If macOS `osx-arm64` `LibVLC` / Skia Live Photo rendering fails 60fps targets, or if product priority shifts to preferring React/Web UI over the `<= 250 MB` idle RAM budget (in which case supersede with **Tauri v2**, runner-up at `18/25`). |
