# Gallery Phase 3 R&D PoC — Electron + Rust `napi-rs` Worker Rationale

## 1. Architecture Overview

This proof of concept evaluates **Electron 35 (Chromium + Node.js) + a Rust `napi-rs` native worker (`gallery_native.node`) + a pure-LGPL FFmpeg sidecar** for Gallery's local-first photo/video library on vanilla Windows (zero Microsoft Store HEIF/HEVC extensions) and macOS.

| Layer | Implementation | Role |
|---|---|---|
| **Native Worker (`native/`)** | Rust (`cdylib`, `napi-rs` N-API v8, `rusqlite` bundled WAL, `rayon`, `blake3`, `notify`, `trash`, `walkdir`, `chrono`) | Parallel folder walk, pure-Rust EXIF (`DateTimeOriginal` + Apple MakerNote `0x0011`) and QuickTime ISO BMFF (`mvhd` + `meta/keys/ilst` `com.apple.quicktime.content.identifier`) parsing, Live Photo pairing, 2-stage size → partial/full BLAKE3 deduplication, real-time OS filesystem watching, OS Recycle Bin trashing, sibling AI edit creation, and cached SQLite WAL pagination (`queryTimelinePage`). |
| **Zero-Store Codec Pipeline (`src/codec.js`)** | Pure-LGPL `ffmpeg` / `ffprobe` sidecar + Node `http` loopback `127.0.0.1` HTTP `206` byte-range server | Decodes `.JPG`, `.PNG`, `.HEIC`, H.264 `.MOV`, and HEVC `.MOV` to `.webp` thumbnails without Microsoft Store extensions. Transcodes and caches iOS HEVC `.MOV` Live Photos to royalty-free **WebM (VP8 + Opus)** natively playable in unpatched Chromium/Electron with audio over authenticated loopback HTTP `206 Partial Content`. |
| **CLI Harness (`src/cli.js`)** | Node.js v26 calling `native/gallery_native.node` + `src/codec.js` | Exposes all benchmark contract subcommands (`index`, `thumbnails`, `playback-bench`, `dedup`, `watch`, `trash-test`, `sibling-test`). |
| **Desktop UI (`src/main.js`, `src/preload.js`, `src/renderer.*`)** | Electron 35 `BrowserWindow` (`contextIsolation: true`, `nodeIntegration: false`) + vanilla JS virtualized DOM grid | Loads the exact same `native/gallery_native.node` binary inside Electron's main process (no `electron-rebuild` needed thanks to Node-API ABI stability), wires `electron.shell.trashItem` for OS Recycle Bin safety, and renders a 10,000-row SQLite WAL library via a fixed-size recycled DOM pool (~42 tiles) with bounded page caching. |

---

## 2. Rust `napi-rs` Worker & Single-Binary Node/Electron Compatibility

- **ABI Stability:** Targeting Node-API v8 (`napi = { version = "2", features = ["napi8"] }`) produces a single native addon (`native/gallery_native.node`) that loads identically in **Node.js v26.15.1** and **Electron 35.7.5** without recompiling per Electron ABI (`electron-rebuild` is eliminated).
- **MinGW-w64 (`x86_64-pc-windows-gnu`) Linking Caveat:** On Windows, `napi-sys` already links `libloading` and dynamically resolves all `napi_*` symbols from the host executable (`node.exe` or `electron.exe`) at load time. However, `napi-build` v2.7's `setup()` assumes an MSYS2 `libnode.dll` exists when `target_env == "gnu"` and panics if absent. Guarding `napi_build::setup()` in `native/build.rs` for `!(target_os == "windows" && target_env == "gnu")` compiles cleanly with zero warnings and produces a self-contained `.node` DLL that loads in both Node.js and Electron.
- **Performance:** Parallel `rayon` metadata extraction + single-transaction SQLite WAL inserts index 1,000 corpus files in ~0.17–0.65 s (well above the `>= 1,000 files/sec` gate), 2-stage size + partial/full BLAKE3 dedup completes in ~0.06 s (vs `<= 5 s` gate) with 100% recall and 0 false positives, and `notify` incremental filesystem watching delivers ~47 ms p95 latency across creates, renames, and deletes (vs `<= 1,000 ms` gate).

---

## 3. Pure-LGPL FFmpeg Sidecar Codec Path

- **Zero Store Dependencies:** Stock Windows lacks HEIF/HEVC decoders unless users install paid Microsoft Store extensions, and stock Electron/Chromium omits proprietary HEVC/AAC codecs. Invoking a pure-LGPL FFmpeg build (`libwebp`, `libvpx`, `libopus`, built-in LGPL HEVC decoder; no `--enable-gpl` / `libx264` / `libx265`) achieves **100% codec coverage** across `.jpg`, `.png`, `.heic`, H.264 `.mov`, and HEVC `.mov`.
- **Live Photo Playback Path:** On first access (warm-up), the paired HEVC `.MOV` is transcoded to a cached royalty-free **WebM (VP8 + Opus)** file alongside a `.webp` still poster. Playback serves the cached WebM over an ephemeral `127.0.0.1` loopback HTTP server with per-session random bearer token and full `206 Partial Content` range support, matching Chromium `<video>` streaming semantics. Warm playback-readiness latency measured **~61–81 ms p95** (vs `<= 250 ms` gate) with both decoded first video frame and audio stream verified.
- **Tradeoff:** Shipping an LGPL FFmpeg binary adds ~40–60 MB to the installer footprint (on top of Electron's ~110 MB compressed / ~300 MB unpacked Chromium runtime) and incurs a one-time ~150–250 ms warm-up transcode per Live Photo clip before caching.

---

## 4. Chromium RAM Observations (10,000-Row Virtualized Timeline)

Measured across the full Electron 35 Windows process tree (`Get-CimInstance Win32_Process` WorkingSetSize sum) over `seeded-10k.db` during `--bench-scroll` (4 s idle + 5 s continuous scroll):

| Process | Observed Idle Working Set |
|---|---|
| `browser-main` (Electron + Node + `gallery_native.node` SQLite WAL) | ~96.9 MB |
| `gpu-process` (Chromium ANGLE / D3D11 compositor) | ~91.1 MB |
| `renderer` (Blink + V8 + 42 recycled DOM tile nodes) | ~83.8 MB |
| `utility` (Chromium Network Service) | ~49.4 MB |
| **Total Idle RAM** | **~321–334 MB** (exceeds `<= 250 MB` idle target) |
| **Peak Active Scroll RAM (10k rows)** | **~374 MB** (passes `<= 500 MB` scroll target; +40 MB delta) |

**Key Takeaway:** Even with zero frontend framework overhead (pure vanilla HTML/CSS/JS) and strict DOM node recycling (~42 tile elements total), Electron's multi-process Chromium architecture establishes an irreducible **~320–335 MB idle working set floor** on Windows — roughly **70–85 MB above Gallery's `<= 250 MB` idle RAM target**. Conversely, once running, virtualized rendering scales smoothly across 10,000 rows with only ~40 MB additional working set during rapid scrolling.

---

## 5. macOS Universal Packaging Notes

- **Shared Code:** Nearly 100% of both the JS/Electron UI layer and the Rust `napi-rs` native worker is cross-platform (`rusqlite`, `blake3`, `walkdir`, `notify` using FSEvents on macOS / `ReadDirectoryChangesW` on Windows, `trash` using Finder Trash on macOS / `IFileOperation` on Windows, and `electron.shell.trashItem`).
- **Universal `.app` Bundle:** Production macOS distribution would build `gallery_native.node` for both `aarch64-apple-darwin` and `x86_64-apple-darwin` (combined via `lipo` or selected via `@napi-rs/cli` arch loader), bundle matching LGPL `ffmpeg`/`ffprobe` binaries in `Contents/Resources/`, merge the Electron app via `@electron/universal` / `electron-builder`, and sign + notarize with Apple Hardened Runtime entitlements (`com.apple.security.cs.allow-jit` for V8, `com.apple.security.files.user-selected.read-write` if sandboxed).
- **Codec Advantage on macOS:** While the LGPL FFmpeg WebM cache works identically on macOS, a macOS build could optionally bypass transcoding via AVFoundation/VideoToolbox if native hardware decode is desired, though keeping one unified pipeline maximizes cross-platform parity.

---

## 6. Caveats Observed During PoC Build & Verification

1. **Idle RAM Floor (> 250 MB):** Electron 35's 4-process Chromium tree consumes ~321–334 MB idle on Windows even for a minimal vanilla DOM renderer, missing the `<= 250 MB` idle RAM target.
2. **Electron Installer Script Quirk on Node v26 / npm v11:** `npm` v11's `allowScripts` blocks Electron's `postinstall` script by default, and running `node_modules/electron/install.js` directly under Node v26.15.1 exited prematurely mid-`extract-zip` stream after downloading and checksum-verifying `electron-v35.7.5-win32-x64.zip` to the Electron cache. Extracting the checksum-verified zip into `node_modules/electron/dist` and writing `path.txt` resolved this cleanly (production CI should pin Node LTS 22/24 or use `ELECTRON_OVERRIDE_DIST_PATH`).
3. **Resilient EXIF Parsing:** The metadata parser handles both standard TIFF/EXIF IFD0 `ExifOffset` (`0x8769`) pointers and shifted big-endian 32-bit offsets, plus both plain-container QuickTime `.mov` `meta` boxes and 4-byte FullBox ISO BMFF `.mp4` `meta` boxes.
4. **PowerShell UTF-8 BOMs:** `src/codec.js` strips leading `\uFEFF` BOM bytes when parsing JSON manifests generated by Windows PowerShell 5.1 (`Set-Content -Encoding UTF8`).
