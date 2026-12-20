use gallery_core::db::{count_media_items, open_db, query_timeline_slice, TimelineItem};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;
use tauri::State;

struct AppState {
    conn: Mutex<Connection>,
    total_count: i64,
    bench_scroll: bool,
    media_base_url: String,
    db_path: String,
}

#[derive(Serialize)]
struct AppConfig {
    total_count: i64,
    bench_scroll: bool,
    media_base_url: String,
    db_path: String,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn start_thumb_http_server() -> Result<String, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("failed to bind thumb HTTP server: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?
        .port();

    // Small bounded cache for local thumbnails (keeps WebView2 + backend memory tiny)
    let cache: Arc<RwLock<HashMap<String, Arc<Vec<u8>>>>> = Arc::new(RwLock::new(HashMap::new()));

    thread::spawn(move || {
        for stream_res in listener.incoming() {
            let Ok(mut stream) = stream_res else {
                continue;
            };
            let cache = Arc::clone(&cache);
            thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                let mut req_buf = Vec::with_capacity(1024);
                let mut chunk = [0u8; 1024];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(n) => {
                            req_buf.extend_from_slice(&chunk[..n]);
                            if req_buf.windows(4).any(|w| w == b"\r\n\r\n") || req_buf.len() >= 8192 {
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
                let target = first_line.split_whitespace().nth(1).unwrap_or("/");

                let Some(encoded_path) = target.strip_prefix("/thumb?p=") else {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return;
                };
                let file_path = percent_decode(encoded_path);

                let bytes_opt = {
                    let guard = cache.read().ok();
                    guard.and_then(|m| m.get(&file_path).cloned())
                };

                let data = match bytes_opt {
                    Some(b) => b,
                    None => match std::fs::read(&file_path) {
                        Ok(raw) => {
                            let arc = Arc::new(raw);
                            if let Ok(mut w) = cache.write() {
                                if w.len() > 64 {
                                    w.clear();
                                }
                                w.insert(file_path.clone(), Arc::clone(&arc));
                            }
                            arc
                        }
                        Err(_) => {
                            let _ = stream.write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            );
                            return;
                        }
                    },
                };

                let ctype = if file_path.to_ascii_lowercase().ends_with(".webp") {
                    "image/webp"
                } else if file_path.to_ascii_lowercase().ends_with(".png") {
                    "image/png"
                } else {
                    "image/jpeg"
                };

                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nCache-Control: public, max-age=3600\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&data);
                let _ = stream.flush();
            });
        }
    });

    Ok(format!("http://127.0.0.1:{port}"))
}

#[tauri::command]
fn get_app_config(state: State<'_, AppState>) -> AppConfig {
    AppConfig {
        total_count: state.total_count,
        bench_scroll: state.bench_scroll,
        media_base_url: state.media_base_url.clone(),
        db_path: state.db_path.clone(),
    }
}

#[tauri::command]
fn get_timeline_slice(
    state: State<'_, AppState>,
    offset: i64,
    limit: i64,
) -> Result<Vec<TimelineItem>, String> {
    let conn = state
        .conn
        .lock()
        .map_err(|_| "db mutex poisoned".to_string())?;
    query_timeline_slice(&conn, offset.max(0), limit.clamp(1, 200))
}

#[tauri::command]
fn notify_ui_ready() {
    println!("UI_READY");
    let _ = std::io::stdout().flush();
}

#[tauri::command]
fn notify_scroll_done(app: tauri::AppHandle) {
    println!("UI_SCROLL_DONE");
    let _ = std::io::stdout().flush();
    app.exit(0);
}

fn parse_cli_args() -> (PathBuf, bool) {
    let args: Vec<String> = std::env::args().collect();
    let mut db_path: Option<PathBuf> = None;
    let mut bench_scroll = false;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--db" {
            if let Some(v) = args.get(i + 1) {
                db_path = Some(PathBuf::from(v));
                i += 2;
                continue;
            }
        } else if args[i] == "--bench-scroll" {
            bench_scroll = true;
        }
        i += 1;
    }
    let db = db_path.unwrap_or_else(|| PathBuf::from("gallery.db"));
    (db, bench_scroll)
}

fn main() {
    let (db_path, bench_scroll) = parse_cli_args();
    let conn = open_db(&db_path).expect("failed to open gallery SQLite database");
    let total_count = count_media_items(&conn).unwrap_or(0);
    let media_base_url =
        start_thumb_http_server().expect("failed to start loopback thumbnail server");

    let state = AppState {
        conn: Mutex::new(conn),
        total_count,
        bench_scroll,
        media_base_url,
        db_path: db_path.to_string_lossy().into_owned(),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_app_config,
            get_timeline_slice,
            notify_ui_ready,
            notify_scroll_done
        ])
        .run(tauri::generate_context!())
        .expect("error while running Gallery Tauri v2 application");
}
