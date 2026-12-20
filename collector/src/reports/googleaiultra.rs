//! Google AI Ultra reports one shared monthly allowance through Hermes Agent.

use serde_json::Value;

use crate::Failure;

const SIGN_IN: [&str; 8] = [
    "not logged in",
    "not signed in",
    "unauthenticated",
    "authentication required",
    "login required",
    "please log in",
    "please sign in",
    "no credential is configured",
];

fn signed_out(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    SIGN_IN.iter().any(|marker| message.contains(marker))
}

pub(super) fn parse(text: &str) -> Result<Value, Failure> {
    let report: Value = serde_json::from_str(text).map_err(|_| Failure::InvalidResponse)?;
    let fields = report.as_object().ok_or(Failure::InvalidResponse)?;
    let error = match fields.get("error") {
        None | Some(Value::Null) => None,
        Some(Value::String(message)) => Some(message.as_str()),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let unavailable = match fields.get("unavailable_reason") {
        None | Some(Value::Null) => None,
        Some(Value::String(message)) => Some(message.as_str()),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    if let Some(message) = error.or(unavailable) {
        return Err(if signed_out(message) {
            Failure::LoginRequired
        } else {
            Failure::Unavailable
        });
    }
    if fields.get("provider").and_then(Value::as_str) != Some("google-ai-ultra")
        || fields.get("source").and_then(Value::as_str) != Some("google")
    {
        return Err(Failure::InvalidResponse);
    }
    let fetched = fields
        .get("fetched_at")
        .and_then(Value::as_str)
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .map(|date| date.timestamp())
        .ok_or(Failure::InvalidResponse)?;
    let now = i64::try_from(crate::now()?).map_err(|_| Failure::InvalidResponse)?;
    if fetched > now {
        return Err(Failure::InvalidResponse);
    }
    let entries = fields
        .get("windows")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut monthly = None;
    for window in entries {
        let entry = window.as_object().ok_or(Failure::InvalidResponse)?;
        let label = entry
            .get("label")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        match entry.get("used_percent") {
            None | Some(Value::Null) => (),
            Some(value) if value.as_f64().is_some() => (),
            Some(_) => return Err(Failure::InvalidResponse),
        }
        if entry
            .get("resets_at")
            .is_some_and(|value| !value.is_null() && !value.is_string())
        {
            return Err(Failure::InvalidResponse);
        }
        if label == "Monthly allowance" && monthly.replace(entry).is_some() {
            return Err(Failure::InvalidResponse);
        }
    }
    let monthly = monthly.ok_or(Failure::InvalidResponse)?;
    let used = monthly
        .get("used_percent")
        .and_then(Value::as_f64)
        .filter(|value| (0.0..=100.0).contains(value))
        .ok_or(Failure::InvalidResponse)?;
    let reset = match monthly.get("resets_at") {
        Some(Value::String(raw)) => {
            let stamp = chrono::DateTime::parse_from_rfc3339(raw)
                .map_err(|_| Failure::InvalidResponse)?
                .timestamp();
            if stamp <= now {
                return Err(Failure::Unavailable);
            }
            Some(stamp)
        }
        None | Some(Value::Null) => None,
        Some(_) => return Err(Failure::InvalidResponse),
    };
    super::windows(vec![super::window("monthly", 100.0 - used, 100.0, reset)?])
}
