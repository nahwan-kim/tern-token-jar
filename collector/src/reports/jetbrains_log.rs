//! Bounded tail reader for `JetBrains` quota and refill records in `idea.log`.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use super::Quota;
use super::jetbrains_log_parse::{
    DISABLED_ERROR, JUNIE_MARKER, QUOTA_MARKER, REFILL_MARKER, parse_junie_line, parse_quota_line,
    parse_refill_line,
};

const TAIL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) timestamp_ms: i64,
    pub(super) quota: Quota,
}

pub(super) fn log_path(home: &Path, base: &Path) -> Option<PathBuf> {
    let ide = base.file_name()?.to_str()?;
    let vendor = base.parent()?.file_name()?.to_str()?;
    matches!(vendor, "JetBrains" | "Google").then_some(())?;
    let standard = super::config_roots(home)
        .into_iter()
        .any(|(name, root)| name == vendor && root.join(ide).as_path() == base);
    standard.then_some(())?;
    let mut path = if cfg!(target_os = "macos") {
        home.join("Library/Logs")
    } else if cfg!(windows) {
        home.join("AppData/Local")
    } else {
        home.join(".cache")
    };
    path.push(vendor);
    path.push(ide);
    if !cfg!(target_os = "macos") {
        path.push("log");
    }
    path.push("idea.log");
    Some(path)
}

pub(super) fn latest(home: &Path, path: &Path) -> Option<Entry> {
    super::super::local::check(home, path).ok()?;
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let count = size.min(TAIL_BYTES);
    let offset = size.checked_sub(count)?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut data = vec![0_u8; usize::try_from(count).ok()?];
    file.read_exact(&mut data).ok()?;
    (data.last() == Some(&b'\n')).then_some(())?;
    let content = if offset > 0 {
        let newline = data.iter().position(|byte| *byte == b'\n')?;
        data.get(newline + 1..)?
    } else {
        data.as_slice()
    };
    latest_entry(std::str::from_utf8(content).ok()?)
}

fn latest_entry(content: &str) -> Option<Entry> {
    let mut quota = None;
    let mut refill = None;
    let mut found_refill = false;
    for line in content.lines().rev() {
        if line.is_empty() || line.contains(DISABLED_ERROR) {
            continue;
        }
        let legacy = line.contains(QUOTA_MARKER);
        if legacy || line.contains(JUNIE_MARKER) {
            let parsed = if legacy {
                parse_quota_line(line)
            } else {
                parse_junie_line(line)
            };
            let Some(parsed) = parsed else { break };
            if quota.is_none() {
                quota = Some(parsed);
            }
        } else if !found_refill && line.contains(REFILL_MARKER) {
            found_refill = true;
            refill = parse_refill_line(line);
        }
        if quota.is_some() && found_refill {
            break;
        }
    }
    let (timestamp_ms, mut quota) = quota?;
    quota.reset = refill;
    Some(Entry {
        timestamp_ms,
        quota,
    })
}
