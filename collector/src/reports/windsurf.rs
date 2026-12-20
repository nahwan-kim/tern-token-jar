//! Windsurf local plan cache reports.
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::Failure;

const KEY: &str = "windsurf.settings.cachedPlanInfo";
const SELECT: &str = concat!(
    "SELECT CASE WHEN typeof(value) IN ('text', 'blob') ",
    "AND length(CAST(value AS BLOB)) <= ?2 ",
    "THEN substr(CAST(value AS BLOB), 1, ?2) END ",
    "FROM ItemTable WHERE key = ?1 LIMIT 1"
);
const MAX_VALUE_BYTES: i64 = 256 * 1024;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuotaUsage {
    daily_remaining_percent: Option<f64>,
    daily_reset_at_unix: Option<i64>,
    weekly_remaining_percent: Option<f64>,
    weekly_reset_at_unix: Option<i64>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    messages: Option<u32>,
    used_messages: Option<u32>,
    remaining_messages: Option<u32>,
    flow_actions: Option<u32>,
    used_flow_actions: Option<u32>,
    remaining_flow_actions: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedPlanInfo {
    quota_usage: Option<QuotaUsage>,
    usage: Option<Usage>,
}

pub(super) fn read(home: &Path, _now: i64) -> Result<Value, Failure> {
    let path = state_path(home);
    let connection = super::local::database(home, &path)?;
    if !super::local::has_table(&connection, "ItemTable")? {
        return Err(Failure::InvalidResponse);
    }
    let raw: Option<Vec<u8>> =
        connection.query_row(SELECT, rusqlite::params![KEY, MAX_VALUE_BYTES], |row| {
            row.get(0)
        })?;
    let bytes = raw.ok_or(Failure::InvalidResponse)?;
    report(parse_blob(&bytes)?)
}

fn state_path(home: &Path) -> PathBuf {
    let parts: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Library",
            "Application Support",
            "Windsurf",
            "User",
            "globalStorage",
            "state.vscdb",
        ]
    } else if cfg!(windows) {
        &[
            "AppData",
            "Roaming",
            "Windsurf",
            "User",
            "globalStorage",
            "state.vscdb",
        ]
    } else {
        &[
            ".config",
            "Windsurf",
            "User",
            "globalStorage",
            "state.vscdb",
        ]
    };
    let mut path = home.to_path_buf();
    for &part in parts {
        path.push(part);
    }
    path
}

fn parse_blob(bytes: &[u8]) -> Result<CachedPlanInfo, Failure> {
    let utf8 = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| parse_json(text).ok());
    if let Some(info) = utf8 {
        return Ok(info);
    }
    let text = decode_utf16le(bytes).ok_or(Failure::InvalidResponse)?;
    parse_json(&text)
}

fn decode_utf16le(bytes: &[u8]) -> Option<String> {
    let pairs = bytes.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return None;
    }
    let mut units = Vec::with_capacity(bytes.len() / 2);
    for pair in pairs {
        let [low, high] = pair else {
            return None;
        };
        units.push(u16::from_le_bytes([*low, *high]));
    }
    String::from_utf16(&units).ok()
}

fn parse_json(text: &str) -> Result<CachedPlanInfo, Failure> {
    let clean = text.trim_matches(|ch: char| ch.is_control() || ch == '\u{feff}');
    serde_json::from_str(clean).map_err(|_| Failure::InvalidResponse)
}

fn count_window(
    slot: &'static str,
    total: Option<u32>,
    used: Option<u32>,
    remaining: Option<u32>,
) -> Result<Option<Value>, Failure> {
    let Some(total) = total else {
        return Ok(None);
    };
    if total == 0 {
        if used.unwrap_or(0) > 0 || remaining.unwrap_or(0) > 0 {
            return Err(Failure::InvalidResponse);
        }
        return Ok(None);
    }
    let left = match (used, remaining) {
        (Some(consumed), Some(available)) => {
            if consumed.checked_add(available) != Some(total) {
                return Err(Failure::InvalidResponse);
            }
            total - consumed
        }
        (Some(consumed), None) => {
            if consumed > total {
                return Err(Failure::InvalidResponse);
            }
            total - consumed
        }
        (None, Some(available)) => {
            if available > total {
                return Err(Failure::InvalidResponse);
            }
            available
        }
        (None, None) => return Ok(None),
    };
    super::window(slot, f64::from(left), f64::from(total), None).map(Some)
}

fn report(info: CachedPlanInfo) -> Result<Value, Failure> {
    let CachedPlanInfo { quota_usage, usage } = info;
    let quota = quota_usage.unwrap_or_default();
    let usage = usage.unwrap_or_default();
    let mut items = Vec::with_capacity(2);
    if let Some(remaining) = quota.daily_remaining_percent {
        items.push(super::window(
            "daily",
            remaining,
            100.0,
            quota.daily_reset_at_unix.filter(|reset| *reset > 0),
        )?);
    } else if let Some(window) = count_window(
        "messages",
        usage.messages,
        usage.used_messages,
        usage.remaining_messages,
    )? {
        items.push(window);
    }
    if let Some(remaining) = quota.weekly_remaining_percent {
        items.push(super::window(
            "weekly",
            remaining,
            100.0,
            quota.weekly_reset_at_unix.filter(|reset| *reset > 0),
        )?);
    } else if let Some(window) = count_window(
        "actions",
        usage.flow_actions,
        usage.used_flow_actions,
        usage.remaining_flow_actions,
    )? {
        items.push(window);
    }
    super::windows(items)
}
