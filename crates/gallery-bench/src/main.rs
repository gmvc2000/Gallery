use gallery_core::{dedup, indexer, media, safety, watcher};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn parse_flag(args: &[String], name: &str) -> Result<String, String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            if let Some(v) = args.get(i + 1) {
                return Ok(v.clone());
            }
            return Err(format!("missing value for flag {name}"));
        }
        i += 1;
    }
    Err(format!("missing required flag {name}"))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        return Err("usage: gallery-bench <index|thumbnails|playback-bench|dedup|watch|trash-test|sibling-test> [flags]".to_string());
    }
    let sub = args[1].as_str();
    let rest = &args[2..];

    match sub {
        "index" => {
            let corpus = PathBuf::from(parse_flag(rest, "--corpus")?);
            let db = PathBuf::from(parse_flag(rest, "--db")?);
            let count = indexer::run_index(&corpus, &db)?;
            println!("indexed {count} timeline rows");
        }
        "thumbnails" => {
            let corpus = PathBuf::from(parse_flag(rest, "--corpus")?);
            let manifest = PathBuf::from(parse_flag(rest, "--manifest")?);
            let out = PathBuf::from(parse_flag(rest, "--out")?);
            media::run_thumbnails(&corpus, &manifest, &out)?;
            println!("thumbnails generated");
        }
        "playback-bench" => {
            let still = PathBuf::from(parse_flag(rest, "--still")?);
            let video = PathBuf::from(parse_flag(rest, "--video")?);
            let cache = PathBuf::from(parse_flag(rest, "--cache")?);
            let trials: usize = parse_flag(rest, "--trials")?
                .parse()
                .map_err(|_| "invalid --trials integer".to_string())?;
            let result = media::run_playback_bench(&still, &video, &cache, trials)?;
            let line = serde_json::to_string(&result)
                .map_err(|e| format!("failed to serialize playback result: {e}"))?;
            println!("{line}");
        }
        "dedup" => {
            let corpus = PathBuf::from(parse_flag(rest, "--corpus")?);
            let db = PathBuf::from(parse_flag(rest, "--db")?);
            let out = PathBuf::from(parse_flag(rest, "--out")?);
            let groups = dedup::run_dedup(&corpus, &db, &out)?;
            println!("dedup found {groups} duplicate groups");
        }
        "watch" => {
            let dir = PathBuf::from(parse_flag(rest, "--dir")?);
            let db = PathBuf::from(parse_flag(rest, "--db")?);
            let ready = PathBuf::from(parse_flag(rest, "--ready-file")?);
            watcher::run_watch(&dir, &db, &ready)?;
        }
        "trash-test" => {
            let files_arg = parse_flag(rest, "--files")?;
            let files: Vec<PathBuf> = files_arg
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .collect();
            safety::run_trash_test(&files)?;
            println!("trashed {} files", files.len());
        }
        "sibling-test" => {
            let original = PathBuf::from(parse_flag(rest, "--original")?);
            let db = PathBuf::from(parse_flag(rest, "--db")?);
            let sib = safety::run_sibling_test(&original, &db)?;
            println!("created sibling {}", sib.display());
        }
        other => {
            return Err(format!("unknown subcommand: {other}"));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
