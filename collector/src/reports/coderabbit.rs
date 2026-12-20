//! `CodeRabbit` reports counts, not a quota. Preserve calendar dates without a time zone.
use chrono::NaiveDate;
use serde_json::{Value, json};

use crate::Failure;

pub(super) fn parse(text: &str) -> Result<Value, Failure> {
    let mut count = None;
    let mut billing = None;
    let mut reset = None;
    for (key, value) in text.lines().filter_map(|line| line.split_once(':')) {
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "your reviews" => {
                if count.is_some() {
                    return Err(Failure::InvalidResponse);
                }
                count = Some(value.parse::<u32>().map_err(|_| Failure::InvalidResponse)?);
            }
            "usage billing" => {
                billing = match value.to_ascii_lowercase().as_str() {
                    "active" => Some(true),
                    "inactive" => Some(false),
                    _ => None,
                }
            }
            "period resets" => {
                reset = value
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<NaiveDate>().ok())
                    .map(|d| d.to_string());
            }
            _ => (),
        }
    }
    let count = count.ok_or_else(|| {
        if billing.is_some() || reset.is_some() {
            Failure::Unavailable
        } else {
            Failure::InvalidResponse
        }
    })?;
    Ok(json!({"windows": [], "reviews": count, "billing": billing, "ends_on": reset}))
}
