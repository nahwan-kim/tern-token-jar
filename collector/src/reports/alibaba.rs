//! Alibaba Token Plan reports Personal/Solo rolling usage from the official `bl` CLI.
use serde_json::{Map, Value};

use super::{window, windows};
use crate::Failure;

const MAX_TEXT_BYTES: usize = 128 * 1024;
const MAX_EMBED_DEPTH: usize = 8;
const MAX_EMBED_NODES: usize = 4096;
const MAX_RESET: i64 = 253_402_300_799;
const USAGE_KEYS: [&str; 3] = [
    "per5HourPercentage",
    "per1WeekPercentage",
    "per1MonthPercentage",
];

fn expand(value: Value, depth: usize, budget: &mut usize) -> Value {
    if depth == 0 || *budget == 0 {
        return value;
    }
    *budget -= 1;
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                    return expand(parsed, depth - 1, budget);
                }
            }
            Value::String(text)
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| expand(item, depth - 1, budget))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, expand(value, depth - 1, budget)))
                .collect(),
        ),
        other => other,
    }
}

fn usage_object(value: &Value) -> Option<&Map<String, Value>> {
    let mut stack = vec![value];
    while let Some(current) = stack.pop() {
        match current {
            Value::Object(fields) => {
                if USAGE_KEYS.iter().any(|key| fields.contains_key(*key)) {
                    return Some(fields);
                }
                stack.extend(fields.values());
            }
            Value::Array(items) => stack.extend(items),
            _ => (),
        }
    }
    None
}

fn reset_at(value: Option<&Value>) -> Option<i64> {
    let milliseconds = value?.as_i64()?;
    if milliseconds <= 0 {
        return None;
    }
    let seconds = milliseconds / 1000;
    (1..=MAX_RESET).contains(&seconds).then_some(seconds)
}

fn push_window(
    items: &mut Vec<Value>,
    usage: &Map<String, Value>,
    slot: &'static str,
    ratio_key: &str,
    reset_key: &str,
) -> Result<(), Failure> {
    let Some(value) = usage.get(ratio_key).filter(|v| !v.is_null()) else {
        return Ok(());
    };
    let used = value
        .as_f64()
        .filter(|v| (0.0..=1.0).contains(v))
        .ok_or(Failure::InvalidResponse)?;
    let reset = reset_at(usage.get(reset_key));
    items.push(window(slot, used.mul_add(-100.0, 100.0), 100.0, reset)?);
    Ok(())
}

pub(super) fn parse(text: &str) -> Result<Value, Failure> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(Failure::InvalidResponse);
    }
    let raw: Value = serde_json::from_str(text).map_err(|_| Failure::InvalidResponse)?;
    if !raw.is_object() {
        return Err(Failure::InvalidResponse);
    }
    let mut budget = MAX_EMBED_NODES;
    let expanded = expand(raw, MAX_EMBED_DEPTH, &mut budget);
    let usage = usage_object(&expanded).ok_or(Failure::InvalidResponse)?;
    let mut items = Vec::with_capacity(3);
    push_window(
        &mut items,
        usage,
        "five_hour",
        "per5HourPercentage",
        "per5HourResetTime",
    )?;
    push_window(
        &mut items,
        usage,
        "weekly",
        "per1WeekPercentage",
        "per1WeekResetTime",
    )?;
    push_window(
        &mut items,
        usage,
        "monthly",
        "per1MonthPercentage",
        "per1MonthResetTime",
    )?;
    if items.is_empty() {
        return Err(Failure::InvalidResponse);
    }
    windows(items)
}
