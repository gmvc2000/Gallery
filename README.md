# Gallery

Local-first cross-platform desktop photo and video gallery (Windows 11 first, macOS portable) designed to unify photos and videos scattered across multiple folders into a single chronological timeline—with native iOS Live Photo (`.HEIC` + HEVC `.MOV` with audio) support on vanilla Windows (zero Microsoft Store codec extensions), live folder watching, two-stage BLAKE3 cross-folder deduplication, Recycle Bin file management, and non-destructive Gemini AI sibling image editing.

## Architecture Decision (`ADR-0001`)

This repository contains the complete 5-phase R&D pipeline (Brainstorm -> Spike -> 3-Variant PoC Benchmarks -> Independent Blind Judge -> RFC -> MADR 4 ADR & Delivery Tickets):

| Artifact | Link |
|---|---|
| Phase 1 — Brainstorm | [docs/rnd/gallery-desktop-stack/01-brainstorm.md](docs/rnd/gallery-desktop-stack/01-brainstorm.md) |
| Phase 2 — Spike | [docs/rnd/gallery-desktop-stack/02-spike.md](docs/rnd/gallery-desktop-stack/02-spike.md) |
| Phase 3 — PoC & Blind Judge Scores | [docs/rnd/gallery-desktop-stack/03-poc.md](docs/rnd/gallery-desktop-stack/03-poc.md) |
| Phase 4 — RFC | [docs/rnd/gallery-desktop-stack/04-rfc.md](docs/rnd/gallery-desktop-stack/04-rfc.md) |
| Phase 5 — ADR-0001 | [docs/adr/0001-gallery-desktop-stack.md](docs/adr/0001-gallery-desktop-stack.md) |
| Delivery Tickets (`T1`–`T7`) | [docs/rnd/gallery-desktop-stack/tickets.md](docs/rnd/gallery-desktop-stack/tickets.md) |
| Benchmark Harness & Raw Outputs | [docs/rnd/gallery-desktop-stack/bench/](docs/rnd/gallery-desktop-stack/bench/) |

### PoC Benchmark Summary (Windows 11 x64, 3 Runs per Variant)

| Variant | Indexing (`>= 1k/s`) | Live Photo Latency (`<= 250 ms`) | Dedup (`<= 5 s`) | Watch p95 (`<= 1 s`) | Idle RAM (`<= 250 MB`) | Scroll RAM (`<= 500 MB`) | Blind Judge |
|---|---|---|---|---|---|---|---:|
| **Avalonia UI** (`poc/avalonia`) | `6,360–6,742 /s` | `91.93–97.27 ms` | `0.189–0.223 s` | `60.96–65.19 ms` | `144.85 / 145.21 / 319.65 MB` | `179.35 / 179.29 / 353.73 MB` | **20 / 25** |
| **Tauri v2** (`poc/tauri-v2`) | `20,435–22,796 /s` | `29.56–34.01 ms` | `0.057–0.060 s` | `50.11–53.09 ms` | `345.07–349.29 MB` | `435.82–440.42 MB` | **18 / 25** |
| **Electron** (`poc/electron`) | `10,567–13,339 /s` | `64.33–82.01 ms` | `0.060–0.072 s` | `54.10–58.44 ms` | `324.02–400.63 MB` | `363.02–440.64 MB` | **16 / 25** |

**Chosen Stack:** **Avalonia UI (.NET 10 / C# + Skia + LibVLC + Magick.NET)** (`ADR-0001`), with runnable PoC branches preserved on `poc/avalonia`, `poc/tauri-v2`, and `poc/electron`.
