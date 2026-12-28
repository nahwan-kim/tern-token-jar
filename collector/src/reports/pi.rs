//! Rolling 24-hour assistant tokens from local Pi and OMP transcripts.
mod parse;
mod paths;

use crate::Failure;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// The deadline bounds the work and stays below the widget's 20 seconds. The counts only stop a
// runaway tree: agents keep every session directory and append hundreds of megabytes a day.
const TIME_LIMIT: Duration = Duration::from_secs(10);
const MAX_LINE: usize = 16 * 1024 * 1024;
const MAX_FILE: u64 = 1024 * 1024 * 1024;
const MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 16_384;
const MAX_DIRS: usize = 65_536;
const MAX_DEPTH: usize = 8;
const MAX_LINES: usize = 4_000_000;
const MAX_PROFILES: usize = 64;
const WINDOW: f64 = 86_400.0;
const MAX_TOKEN: u64 = 9_007_199_254_740_991;

struct SessionFile {
    path: PathBuf,
    root: [u8; 32],
}

fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for part in parts {
        h.update(part);
        h.update([0]);
    }
    h.finalize().into()
}

fn parent_key(raw: &str, paths: &HashMap<PathBuf, String>) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.contains(['/', '\\'])
        || Path::new(raw)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
    {
        if let Some(id) = paths.get(Path::new(raw)) {
            return Some(id.clone());
        }
        let name = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
        let stem = Path::new(name).file_stem()?.to_str()?;
        let tail = stem.split_once('_').map_or(stem, |(_, id)| id);
        return parse::clean(Some(tail.to_owned()));
    }
    parse::clean(Some(raw.to_owned()))
}

fn lineage(session: &str, parents: &HashMap<String, Option<String>>) -> String {
    let mut current = session.to_owned();
    let mut visited = HashSet::new();
    while visited.len() < 64 && visited.insert(current.clone()) {
        let Some(Some(parent)) = parents.get(&current) else {
            break;
        };
        if parent == &current {
            break;
        }
        current.clone_from(parent);
    }
    current
}

fn sessions(
    home: &Path,
    paths: &[PathBuf],
    budget: &paths::Budget,
) -> Result<Vec<SessionFile>, Failure> {
    let mut path_ids = HashMap::new();
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let mut headers = Vec::with_capacity(paths.len());
    for path in paths {
        let header = paths::read_header(home, path, budget.deadline)?;
        let id = parse::clean(header.id).unwrap_or_else(|| {
            let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
            format!("file:{hash:x}")
        });
        path_ids.insert(path.clone(), id.clone());
        parents.entry(id.clone()).or_default();
        headers.push((id, header.branch, header.parent));
    }
    for (id, branch, parent) in headers {
        let key =
            parse::clean(branch).or_else(|| parent.and_then(|raw| parent_key(&raw, &path_ids)));
        if let Some(key) = key {
            let slot = parents.entry(id).or_default();
            if slot.is_none() {
                *slot = Some(key);
            }
        }
    }
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let Some(id) = path_ids.get(path) else {
            continue;
        };
        let root = lineage(id, &parents);
        files.push(SessionFile {
            path: path.clone(),
            root: digest(&[root.as_bytes()]),
        });
    }
    Ok(files)
}

fn scan(
    home: &Path,
    file: &SessionFile,
    cutoff: f64,
    now: f64,
    budget: &mut paths::Budget,
) -> Result<HashMap<[u8; 32], u64>, Failure> {
    super::local::check(home, &file.path)?;
    let input = File::open(&file.path).map_err(|e| paths::io_failure(e.kind()))?;
    let meta = input.metadata().map_err(|e| paths::io_failure(e.kind()))?;
    if !meta.is_file() {
        return Err(Failure::ProfilePermissions);
    }
    if meta.len() > MAX_FILE {
        return Err(Failure::Failed);
    }
    budget.bytes = budget
        .bytes
        .checked_add(meta.len())
        .filter(|&n| n <= MAX_BYTES)
        .ok_or(Failure::Failed)?;
    let mut reader = BufReader::new(input.take(meta.len()));
    let mut buffer = Vec::new();
    let mut entries = HashMap::new();
    loop {
        if Instant::now() >= budget.deadline {
            return Err(Failure::TimedOut);
        }
        if budget.lines >= MAX_LINES {
            return Err(Failure::Failed);
        }
        budget.lines += 1;
        match paths::line(&mut reader, &mut buffer, MAX_LINE)
            .map_err(|e| paths::io_failure(e.kind()))?
        {
            paths::Line::Eof => break,
            paths::Line::TooLong => return Err(Failure::InvalidResponse),
            paths::Line::Read { terminated } => {
                if parse::blank(&buffer) {
                    continue;
                }
                let record: parse::Record<'_> = match serde_json::from_slice(&buffer) {
                    Ok(record) => record,
                    Err(e) if !terminated && e.is_eof() => break,
                    Err(_) => return Err(Failure::InvalidResponse),
                };
                let Some((timestamp, usage)) = record.assistant_usage()? else {
                    continue;
                };
                if timestamp <= cutoff || timestamp > now {
                    continue;
                }
                let tokens = usage.tokens()?;
                let id = record.id.as_ref().and_then(Value::as_str);
                let key = parse::entry_key(id, &file.root, timestamp, &usage, tokens)?;
                entries.insert(key, tokens);
            }
        }
    }
    Ok(entries)
}

pub(super) fn read(home: &Path, now_ms: i64) -> Result<Value, Failure> {
    let now = serde_json::Number::from(now_ms)
        .as_f64()
        .ok_or(Failure::InvalidResponse)?
        / 1000.0;
    let cutoff = now - WINDOW;
    let mut budget = paths::Budget {
        deadline: Instant::now() + TIME_LIMIT,
        found_transcript: false,
        dirs: 0,
        lines: 0,
        bytes: 0,
    };
    let paths = paths::discover(home, cutoff, &mut budget)?;
    let files = sessions(home, &paths, &budget)?;
    let mut seen = HashSet::new();
    let mut total = 0_u64;
    for file in &files {
        for (key, tokens) in scan(home, file, cutoff, now, &mut budget)? {
            if seen.insert(key) {
                total = total
                    .checked_add(tokens)
                    .filter(|&n| n <= MAX_TOKEN)
                    .ok_or(Failure::InvalidResponse)?;
            }
        }
    }
    if seen.is_empty() {
        return Err(Failure::Unavailable);
    }
    let amount = serde_json::Number::from(total)
        .as_f64()
        .ok_or(Failure::InvalidResponse)?;
    super::amount("tokens24", amount)
}
