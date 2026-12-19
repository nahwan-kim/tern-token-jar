use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Failure;

#[derive(Serialize)]
pub(super) struct BalanceWindow {
    pub(super) group: String,
    pub(super) slot: String,
    pub(super) minutes: Option<u32>,
    pub(super) remaining_percent: Option<f64>,
    pub(super) resets_at: Option<u64>,
}

pub(super) fn reset_time(text: &str) -> Result<u64, Failure> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .and_then(|date| u64::try_from(date.timestamp()).ok())
        .filter(|t| *t <= 253_402_300_799)
        .ok_or(Failure::InvalidResponse)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Percent {
    Number(f64),
    Text(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawWindow {
    used_percent: Percent,
    window_duration_mins: Option<NonZeroU32>,
    resets_at: Option<u64>,
}

#[derive(Serialize)]
pub(super) struct Window {
    group: String,
    slot: &'static str,
    used_percent: f64,
    minutes: Option<NonZeroU32>,
    resets_at: Option<u64>,
}

// Do not forward arbitrary server-provided names to attached windows.
fn label(id: &str) -> String {
    match id {
        "codex" => "Codex".into(),
        "codex_other" => "Codex Other".into(),
        "codex_spark" => "Spark".into(),
        _ => {
            let digest = format!("{:x}", Sha256::digest(id));
            format!("Group {digest:.12}")
        }
    }
}

fn append(
    windows: &mut Vec<Window>,
    id: &str,
    bucket: &Value,
    fallback: Option<&Value>,
) -> Result<(), Failure> {
    let fields = bucket.as_object().ok_or(Failure::InvalidResponse)?;
    for slot in ["primary", "secondary"] {
        let Some(value) = fields
            .get(slot)
            .filter(|v| !v.is_null())
            .or_else(|| fallback?.get(slot).filter(|v| !v.is_null()))
        else {
            continue;
        };
        let raw = RawWindow::deserialize(value)?;
        let used_percent = match raw.used_percent {
            Percent::Number(value) => value,
            Percent::Text(text) => text.parse().map_err(|_| Failure::InvalidResponse)?,
        };
        if !(0.0..=100.0).contains(&used_percent)
            || raw.resets_at.is_some_and(|t| t > 253_402_300_799)
        {
            return Err(Failure::InvalidResponse);
        }
        windows.push(Window {
            group: label(id),
            slot,
            used_percent,
            minutes: raw.window_duration_mins,
            resets_at: raw.resets_at,
        });
    }
    Ok(())
}

pub(super) fn decode(result: &Value) -> Result<Vec<Window>, Failure> {
    let mut windows = Vec::new();
    let keyed = match result.get("rateLimitsByLimitId") {
        None | Some(Value::Null) => None,
        Some(Value::Object(groups)) => Some(groups),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    // Prefer the keyed values, filling any omitted slots from the default bucket.
    let mut default = match result.get("rateLimits") {
        None | Some(Value::Null) => None,
        Some(bucket @ Value::Object(_)) => Some(bucket),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let default_id = match default.and_then(|v| v.get("limitId")) {
        None | Some(Value::Null) => "codex",
        Some(Value::String(id)) if !id.trim().is_empty() => id.as_str(),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    if let Some(groups) = keyed {
        for (id, bucket) in groups {
            if id.trim().is_empty() {
                return Err(Failure::InvalidResponse);
            }
            let fallback = if id == default_id {
                default.take()
            } else {
                None
            };
            append(&mut windows, id, bucket, fallback)?;
        }
    }
    if let Some(bucket) = default {
        append(&mut windows, default_id, bucket, None)?;
    } else if keyed.is_none() {
        return Err(Failure::InvalidResponse);
    }
    if windows.is_empty() {
        return Err(Failure::Unavailable);
    }
    windows.sort_by_key(|window| window.group != "Codex");
    Ok(windows)
}
