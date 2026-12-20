//! `JetBrains` AI local IDE quota XML with a fresher matching IDE log when safe.

#[path = "jetbrains_log.rs"]
mod jetbrains_log;
#[path = "jetbrains_log_parse.rs"]
mod jetbrains_log_parse;
#[path = "jetbrains_xml.rs"]
mod jetbrains_xml;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::{Value, json};

use crate::Failure;

const QUOTA_FILE: &str = "AIAssistantQuotaManager2.xml";
const UNITS_PER_CREDIT: f64 = 100_000.0;
const MAX_RESET: i64 = 253_402_300_799;
const IDES: &str = "IntelliJIdea PyCharm WebStorm GoLand CLion DataGrip RubyMine Rider PhpStorm AppCode Fleet AndroidStudio RustRover Aqua DataSpell";

#[derive(Clone, Copy)]
struct Quota {
    remaining: f64,
    total: f64,
    topup: Option<f64>,
    reset: Option<i64>,
}

struct Candidate {
    base: PathBuf,
    quota: PathBuf,
    modified: Option<i64>,
}

fn iso_seconds(text: &str) -> Option<i64> {
    let date = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    Some(date.timestamp())
}

fn iso_reset(text: &str) -> Option<i64> {
    iso_seconds(text).filter(|time| (1..=MAX_RESET).contains(time))
}

fn config_roots(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let roots: &'static [(&'static str, &'static [&'static str])] = if cfg!(target_os = "macos") {
        &[
            (
                "JetBrains",
                &["Library", "Application Support", "JetBrains"],
            ),
            ("Google", &["Library", "Application Support", "Google"]),
        ]
    } else if cfg!(windows) {
        &[
            ("JetBrains", &["AppData", "Roaming", "JetBrains"]),
            ("Google", &["AppData", "Roaming", "Google"]),
        ]
    } else {
        &[
            ("JetBrains", &[".config", "JetBrains"]),
            ("JetBrains", &[".local", "share", "JetBrains"]),
            ("Google", &[".config", "Google"]),
        ]
    };
    roots
        .iter()
        .map(|&(vendor, parts)| {
            let path = parts
                .iter()
                .copied()
                .fold(home.to_path_buf(), |path, part| path.join(part));
            (vendor, path)
        })
        .collect()
}

fn real_dir(home: &Path, dir: &Path) -> bool {
    dir.starts_with(home)
        && dir
            .ancestors()
            .take_while(|path| *path != home)
            .all(|path| fs::symlink_metadata(path).is_ok_and(|meta| super::local::directory(&meta)))
}

fn recognized(name: &str) -> bool {
    IDES.split_whitespace().any(|prefix| {
        name.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

fn ide_bases(home: &Path) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    for (_, root) in config_roots(home) {
        if !real_dir(home, &root) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let recognized_entry = entry
                .file_name()
                .into_string()
                .is_ok_and(|name| recognized(&name));
            let usable = entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() || kind.is_symlink());
            if recognized_entry && usable {
                bases.push(entry.path());
            }
        }
    }
    bases.sort();
    bases
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = fs::symlink_metadata(path).ok()?.modified().ok()?;
    match modified.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i64::try_from(elapsed.as_millis()).ok(),
        Err(error) => i64::try_from(error.duration().as_millis())
            .ok()?
            .checked_neg(),
    }
}

fn latest_candidate(candidates: Vec<Candidate>) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    for candidate in candidates {
        let replace =
            best.as_ref()
                .is_none_or(|current| match (current.modified, candidate.modified) {
                    (None, Some(_)) => true,
                    (Some(old), Some(new)) => new > old,
                    _ => false,
                });
        if replace {
            best = Some(candidate);
        }
    }
    best
}

fn report(quota: Quota) -> Result<Value, Failure> {
    let window = super::window("monthly", quota.remaining, quota.total, quota.reset)?;
    let mut report = super::windows(vec![window])?;
    if let Some(credits) = quota
        .topup
        .filter(|value| value.is_finite() && *value >= 0.0)
    {
        report
            .as_object_mut()
            .ok_or(Failure::InvalidResponse)?
            .insert("topup_credits".into(), json!(credits));
    }
    Ok(report)
}

pub(super) fn read(home: &Path, _now: i64) -> Result<Value, Failure> {
    let bases = ide_bases(home);
    let mut candidates = Vec::new();
    let mut error = None;
    for base in &bases {
        let quota = base.join("options").join(QUOTA_FILE);
        match super::local::check(home, &quota) {
            Ok(()) => {
                let modified = modified_ms(&quota);
                candidates.push(Candidate {
                    base: base.clone(),
                    quota,
                    modified,
                });
            }
            Err(Failure::MissingData) => {}
            Err(failure) => {
                if error.is_none() {
                    error = Some(failure);
                }
            }
        }
    }
    if let Some(candidate) = latest_candidate(candidates) {
        let log = jetbrains_log::log_path(home, &candidate.base)
            .and_then(|path| jetbrains_log::latest(home, &path));
        if let (Some(entry), Some(modified)) = (log.as_ref(), candidate.modified) {
            if entry.timestamp_ms > modified {
                return report(entry.quota);
            }
        }
        match jetbrains_xml::read_quota(home, &candidate.quota) {
            Ok(quota) => return report(quota),
            Err(failure) => {
                if let Some(entry) = log {
                    return report(entry.quota);
                }
                return Err(failure);
            }
        }
    }
    let mut latest: Option<jetbrains_log::Entry> = None;
    for base in &bases {
        let Some(path) = jetbrains_log::log_path(home, base) else {
            continue;
        };
        let Some(entry) = jetbrains_log::latest(home, &path) else {
            continue;
        };
        if latest
            .as_ref()
            .is_none_or(|current| entry.timestamp_ms > current.timestamp_ms)
        {
            latest = Some(entry);
        }
    }
    latest.map_or_else(
        || Err(error.unwrap_or(Failure::MissingData)),
        |entry| report(entry.quota),
    )
}
