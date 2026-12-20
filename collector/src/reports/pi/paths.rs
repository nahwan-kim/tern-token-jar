//! Bounded discovery of default Pi and OMP session roots.
use super::super::local::directory;
use super::parse::{Header, Record, blank};
use crate::Failure;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

const HEADER_LINE: usize = 16 * 1024;

pub(super) struct Budget {
    pub(super) deadline: Instant,
    pub(super) found_transcript: bool,
    pub(super) dirs: usize,
    pub(super) lines: usize,
    pub(super) bytes: u64,
}

pub(super) enum Line {
    Eof,
    Read { terminated: bool },
    TooLong,
}

pub(super) const fn io_failure(kind: io::ErrorKind) -> Failure {
    match kind {
        io::ErrorKind::PermissionDenied => Failure::ProfilePermissions,
        io::ErrorKind::NotFound => Failure::MissingData,
        io::ErrorKind::TimedOut => Failure::TimedOut,
        _ => Failure::Failed,
    }
}

pub(super) fn line<R: BufRead>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
    limit: usize,
) -> io::Result<Line> {
    buffer.clear();
    let taken = u64::try_from(limit.saturating_add(1)).unwrap_or(u64::MAX);
    let read = reader.by_ref().take(taken).read_until(b'\n', buffer)?;
    if read == 0 {
        return Ok(Line::Eof);
    }
    if buffer.len() > limit {
        return Ok(Line::TooLong);
    }
    Ok(Line::Read {
        terminated: buffer.ends_with(b"\n"),
    })
}

fn child_dir(base: &Path, parts: &[&str]) -> Result<Option<PathBuf>, Failure> {
    let mut path = base.to_path_buf();
    for part in parts {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_failure(e.kind())),
            Ok(m) if !directory(&m) => return Err(Failure::ProfilePermissions),
            Ok(_) => {}
        }
    }
    Ok(Some(path))
}

fn recent(meta: &Metadata, cutoff: f64) -> bool {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .is_some_and(|d| d.as_secs_f64() > cutoff)
}

fn walk(
    dir: &Path,
    depth: usize,
    cutoff: f64,
    budget: &mut Budget,
    files: &mut Vec<PathBuf>,
    seen: &mut HashSet<PathBuf>,
) -> Result<(), Failure> {
    if Instant::now() >= budget.deadline {
        return Err(Failure::TimedOut);
    }
    if depth > super::MAX_DEPTH || budget.dirs >= super::MAX_DIRS {
        return Err(Failure::Failed);
    }
    budget.dirs += 1;
    if !directory(&dir.symlink_metadata().map_err(|e| io_failure(e.kind()))?) {
        return Err(Failure::ProfilePermissions);
    }
    let mut children = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_failure(e.kind()))? {
        if Instant::now() >= budget.deadline {
            return Err(Failure::TimedOut);
        }
        let entry = entry.map_err(|e| io_failure(e.kind()))?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type().map_err(|e| io_failure(e.kind()))?;
        if kind.is_symlink() {
            return Err(Failure::ProfilePermissions);
        }
        let path = entry.path();
        let jsonl = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
        if kind.is_dir() {
            if children.len() >= super::MAX_DIRS {
                return Err(Failure::Failed);
            }
            children.push(path);
        } else if kind.is_file() && jsonl {
            budget.found_transcript = true;
            if !recent(&entry.metadata().map_err(|e| io_failure(e.kind()))?, cutoff)
                || !seen.insert(path.clone())
            {
                continue;
            }
            if files.len() >= super::MAX_FILES {
                return Err(Failure::Failed);
            }
            files.push(path);
        }
    }
    children.sort();
    for child in children {
        walk(&child, depth + 1, cutoff, budget, files, seen)?;
    }
    Ok(())
}

pub(super) fn discover(
    home: &Path,
    cutoff: f64,
    budget: &mut Budget,
) -> Result<Vec<PathBuf>, Failure> {
    let mut roots = Vec::new();
    let fixed: [&[&str]; 3] = [
        &[".pi", "agent", "sessions"],
        &[".omp", "agent", "sessions"],
        &[".local", "share", "omp", "sessions"],
    ];
    for parts in fixed {
        if let Some(root) = child_dir(home, parts)? {
            roots.push(root);
        }
    }
    let profile_dirs: [&[&str]; 2] = [
        &[".omp", "profiles"],
        &[".local", "share", "omp", "profiles"],
    ];
    for parts in profile_dirs {
        let Some(base) = child_dir(home, parts)? else {
            continue;
        };
        let mut profiles = Vec::new();
        for entry in fs::read_dir(&base).map_err(|e| io_failure(e.kind()))? {
            if Instant::now() >= budget.deadline {
                return Err(Failure::TimedOut);
            }
            let entry = entry.map_err(|e| io_failure(e.kind()))?;
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let kind = entry.file_type().map_err(|e| io_failure(e.kind()))?;
            if kind.is_symlink() {
                return Err(Failure::ProfilePermissions);
            }
            if kind.is_dir() {
                if !directory(&entry.metadata().map_err(|e| io_failure(e.kind()))?) {
                    return Err(Failure::ProfilePermissions);
                }
                if profiles.len() >= super::MAX_PROFILES {
                    return Err(Failure::Failed);
                }
                profiles.push(entry.path());
            }
        }
        profiles.sort();
        let layouts: [&[&str]; 2] = [&["sessions"], &["agent", "sessions"]];
        for profile in profiles {
            for sub in layouts {
                if let Some(root) = child_dir(&profile, sub)? {
                    roots.push(root);
                }
            }
        }
    }
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        walk(&root, 0, cutoff, budget, &mut files, &mut seen)?;
    }
    if !budget.found_transcript {
        return Err(Failure::MissingData);
    }
    files.sort();
    Ok(files)
}

pub(super) fn read_header(home: &Path, path: &Path, deadline: Instant) -> Result<Header, Failure> {
    super::super::local::check(home, path)?;
    let mut reader = BufReader::new(fs::File::open(path).map_err(|e| io_failure(e.kind()))?);
    let mut buffer = Vec::new();
    for _ in 0..3 {
        if Instant::now() >= deadline {
            return Err(Failure::TimedOut);
        }
        match line(&mut reader, &mut buffer, HEADER_LINE).map_err(|e| io_failure(e.kind()))? {
            Line::Eof | Line::TooLong => break,
            Line::Read { terminated } => {
                if blank(&buffer) {
                    continue;
                }
                let record: Record<'_> = match serde_json::from_slice(&buffer) {
                    Ok(record) => record,
                    Err(e) if !terminated && e.is_eof() => break,
                    Err(_) => return Err(Failure::InvalidResponse),
                };
                match record.kind.as_deref() {
                    Some("title") => (),
                    Some("session") => {
                        return serde_json::from_slice(&buffer)
                            .map_err(|_| Failure::InvalidResponse);
                    }
                    _ => break,
                }
            }
        }
    }
    Ok(Header::default())
}
