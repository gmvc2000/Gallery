use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
pub struct ManifestEntry {
    pub kind: String,
    pub rel: String,
}

#[derive(Debug, Serialize)]
pub struct PlaybackBenchResult {
    pub trials_ms: Vec<f64>,
    pub audio_verified: bool,
    pub first_frame_verified: bool,
}

pub fn run_thumbnails(
    corpus_dir: &Path,
    manifest_path: &Path,
    out_dir: &Path,
) -> Result<(), String> {
    let raw = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("failed to read manifest {}: {e}", manifest_path.display()))?;
    // Strip UTF-8 BOM (Windows PowerShell 5.1 Set-Content -Encoding UTF8 emits BOM)
    let clean = raw.trim_start_matches('\u{feff}');
    let entries: Vec<ManifestEntry> =
        serde_json::from_str(clean).map_err(|e| format!("failed to parse manifest json: {e}"))?;

    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create out dir {}: {e}", out_dir.display()))?;

    thread::scope(|s| -> Result<(), String> {
        let mut handles = Vec::with_capacity(entries.len());
        for entry in &entries {
            let src = corpus_dir.join(entry.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            let dst = out_dir.join(format!("{}.webp", entry.kind));
            let kind = entry.kind.clone();
            handles.push(s.spawn(move || -> Result<(), String> {
                let output = Command::new("ffmpeg")
                    .args([
                        "-y",
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-i",
                    ])
                    .arg(&src)
                    .args([
                        "-frames:v",
                        "1",
                        "-vf",
                        "scale='min(320,iw)':-1",
                        "-c:v",
                        "libwebp",
                        "-quality",
                        "80",
                    ])
                    .arg(&dst)
                    .output()
                    .map_err(|e| format!("failed to spawn ffmpeg for {kind}: {e}"))?;

                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    return Err(format!(
                        "ffmpeg thumbnail failed for {} ({}): {}",
                        kind,
                        src.display(),
                        stderr.trim()
                    ));
                }
                Ok(())
            }));
        }
        for h in handles {
            h.join()
                .map_err(|_| "thumbnail worker thread panicked".to_string())??;
        }
        Ok(())
    })
}

/// Start a real loopback HTTP/1.1 `206 Partial Content` Range server serving in-memory cached media.
struct LoopbackMediaServer {
    port: u16,
    shutdown: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LoopbackMediaServer {
    fn start(video_bytes: Arc<Vec<u8>>, still_bytes: Arc<Vec<u8>>) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("failed to bind loopback HTTP server: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("set_nonblocking failed: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("local_addr failed: {e}"))?
            .port();
        let shutdown = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let v = Arc::clone(&video_bytes);
                        let s = Arc::clone(&still_bytes);
                        thread::spawn(move || {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                            let mut req_buf = Vec::with_capacity(1024);
                            let mut chunk = [0u8; 1024];
                            loop {
                                match stream.read(&mut chunk) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        req_buf.extend_from_slice(&chunk[..n]);
                                        if req_buf.windows(4).any(|w| w == b"\r\n\r\n")
                                            || req_buf.len() >= 8192
                                        {
                                            break;
                                        }
                                    }
                                    Err(_) => return,
                                }
                            }
                            if req_buf.is_empty() {
                                return;
                            }
                            let req = String::from_utf8_lossy(&req_buf);
                            let first_line = req.lines().next().unwrap_or("");
                            let mut parts = first_line.split_whitespace();
                            let method = parts.next().unwrap_or("GET");
                            let target = parts.next().unwrap_or("/");

                            let (data, ctype): (&[u8], &str) = if target.starts_with("/still.webp") {
                                (&s, "image/webp")
                            } else if target.starts_with("/live.mp4") {
                                (&v, "video/mp4")
                            } else {
                                let _ = stream.write_all(
                                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                                );
                                return;
                            };

                            let total = data.len();
                            let mut range_hdr: Option<&str> = None;
                            for line in req.lines().skip(1) {
                                if let Some((k, val)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("range") {
                                        range_hdr = Some(val.trim());
                                        break;
                                    }
                                }
                            }

                            if let Some(rh) = range_hdr {
                                if let Some(spec) = rh.strip_prefix("bytes=") {
                                    let (start_s, end_s) = spec.split_once('-').unwrap_or((spec, ""));
                                    let start: usize = start_s.parse().unwrap_or(0);
                                    let end: usize = if end_s.is_empty() {
                                        total.saturating_sub(1)
                                    } else {
                                        end_s
                                            .parse::<usize>()
                                            .unwrap_or(total.saturating_sub(1))
                                            .min(total.saturating_sub(1))
                                    };
                                    if start <= end && start < total {
                                        let slice = &data[start..=end];
                                        let hdr = format!(
                                            "HTTP/1.1 206 Partial Content\r\nContent-Type: {ctype}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                            slice.len()
                                        );
                                        let _ = stream.write_all(hdr.as_bytes());
                                        if method != "HEAD" {
                                            let _ = stream.write_all(slice);
                                        }
                                        let _ = stream.flush();
                                        return;
                                    }
                                }
                            }

                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nAccept-Ranges: bytes\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                            );
                            let _ = stream.write_all(hdr.as_bytes());
                            if method != "HEAD" {
                                let _ = stream.write_all(data);
                            }
                            let _ = stream.flush();
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            port,
            shutdown,
            handle: Some(handle),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{}", self.port, path)
    }
}

impl Drop for LoopbackMediaServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn verify_stream_first_frame_and_audio(url: &str) -> Result<(bool, bool), String> {
    // End-to-end verification over HTTP Range loopback:
    // Decode 1 video frame (rawvideo -> pipe) and 1 audio packet (s16le -> pipe) via pure-LGPL ffmpeg.
    let v_out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-seekable",
            "1",
            "-i",
            url,
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("failed to spawn ffmpeg video verify: {e}"))?;

    let a_out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-seekable",
            "1",
            "-i",
            url,
            "-map",
            "0:a:0",
            "-t",
            "0.1",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("failed to spawn ffmpeg audio verify: {e}"))?;

    let first_frame_ok = v_out.status.success() && !v_out.stdout.is_empty();
    let audio_ok = a_out.status.success() && !a_out.stdout.is_empty();
    Ok((first_frame_ok, audio_ok))
}

fn verify_single_pass_over_http(url: &str) -> Result<(bool, bool), String> {
    // Single-process LGPL ffmpeg decode of BOTH first video frame AND initial audio samples
    // directly over the loopback HTTP 206 Range endpoint (fast, avoids double process spawn).
    let out = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-seekable",
            "1",
            "-i",
            url,
            "-map",
            "0:v:0",
            "-frames:v",
            "1",
            "-f",
            "null",
            "-",
            "-map",
            "0:a:0",
            "-frames:a",
            "2",
            "-f",
            "null",
            "-",
        ])
        .output()
        .map_err(|e| format!("failed to spawn ffmpeg single-pass verify: {e}"))?;
    let ok = out.status.success();
    Ok((ok, ok))
}

pub fn run_playback_bench(
    still_path: &Path,
    video_path: &Path,
    cache_dir: &Path,
    trials: usize,
) -> Result<PlaybackBenchResult, String> {
    std::fs::create_dir_all(cache_dir)
        .map_err(|e| format!("failed to create cache dir: {e}"))?;

    let vmeta = std::fs::metadata(video_path)
        .map_err(|e| format!("video not found {}: {e}", video_path.display()))?;
    let mtime = vmeta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let key_input = format!("{}|{}|{}", video_path.display(), vmeta.len(), mtime);
    let key_hex = &blake3::hash(key_input.as_bytes()).to_hex()[..16];

    let cached_still = cache_dir.join(format!("{key_hex}_still.webp"));
    let cached_mp4 = cache_dir.join(format!("{key_hex}_live.mp4"));

    // Warm-up: decode HEIC still to WebP + transcode HEVC MOV to WebView2-native LGPL OpenH264+AAC faststart MP4
    if !cached_still.exists() {
        let out = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(still_path)
            .args(["-frames:v", "1", "-c:v", "libwebp", "-quality", "85"])
            .arg(&cached_still)
            .output()
            .map_err(|e| format!("ffmpeg still decode failed: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "ffmpeg still decode error: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }

    if !cached_mp4.exists() {
        let out = Command::new("ffmpeg")
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(video_path)
            .args([
                "-c:v",
                "libopenh264",
                "-b:v",
                "1000k",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                "-movflags",
                "+faststart",
            ])
            .arg(&cached_mp4)
            .output()
            .map_err(|e| format!("ffmpeg live transcode failed: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "ffmpeg live transcode error: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }

    let video_bytes = Arc::new(
        std::fs::read(&cached_mp4)
            .map_err(|e| format!("failed to read cached mp4: {e}"))?,
    );
    let still_bytes = Arc::new(
        std::fs::read(&cached_still)
            .map_err(|e| format!("failed to read cached still: {e}"))?,
    );

    let server = LoopbackMediaServer::start(video_bytes, still_bytes)?;
    let mp4_url = server.url("/live.mp4");

    // Warm-up check: verify non-empty raw RGB first frame + non-empty PCM audio samples over HTTP Range loopback
    let (warm_frame_ok, warm_audio_ok) = verify_stream_first_frame_and_audio(&mp4_url)?;
    let mut first_frame_verified = warm_frame_ok;
    let mut audio_verified = warm_audio_ok;

    // Timed warm trials
    let mut trials_ms = Vec::with_capacity(trials);
    for _ in 0..trials {
        let t0 = Instant::now();
        let (f_ok, a_ok) = verify_single_pass_over_http(&mp4_url)?;
        let elapsed_ms = (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
        first_frame_verified &= f_ok;
        audio_verified &= a_ok;
        trials_ms.push(elapsed_ms);
    }

    Ok(PlaybackBenchResult {
        trials_ms,
        audio_verified,
        first_frame_verified,
    })
}
