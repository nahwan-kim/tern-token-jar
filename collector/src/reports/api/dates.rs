use super::{Failure, MAX_RESET, MAX_RESET_F64, Value, fields::integer, fields::strict_number};
use chrono::DateTime;
use serde_json::Map;

pub(super) fn iso_reset(value: Option<&Value>) -> Result<Option<i64>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => {
            let text = raw.as_str().ok_or(Failure::InvalidResponse)?;
            let seconds = DateTime::parse_from_rfc3339(text)
                .map_err(|_| Failure::InvalidResponse)?
                .timestamp();
            if !(1..=MAX_RESET).contains(&seconds) {
                return Err(Failure::InvalidResponse);
            }
            Ok(Some(seconds))
        }
    }
}

pub(super) fn millis_reset(value: Option<&Value>) -> Result<Option<i64>, Failure> {
    let Some(raw) = value else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let millis = integer(raw)?;
    if millis <= 0 {
        return Ok(None);
    }
    let seconds = if millis > 1_000_000_000_000 {
        millis / 1000
    } else {
        millis
    };
    if !(1..=MAX_RESET).contains(&seconds) {
        return Err(Failure::InvalidResponse);
    }
    Ok(Some(seconds))
}

pub(super) fn parse_timestamp(text: &str) -> Option<i64> {
    let text = text.trim();
    let seconds = chrono::DateTime::parse_from_rfc3339(text)
        .map(|date| date.timestamp())
        .ok()
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f")
                .ok()
                .map(|date| date.and_utc().timestamp())
        })
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
                .ok()
                .map(|date| date.and_utc().timestamp())
        })?;
    (1..=MAX_RESET).contains(&seconds).then_some(seconds)
}

pub(super) fn reset_field(map: &Map<String, Value>, key: &str) -> Result<Option<i64>, Failure> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => parse_timestamp(text)
            .map(Some)
            .ok_or(Failure::InvalidResponse),
        Some(_) => Err(Failure::InvalidResponse),
    }
}

pub(super) fn date_seconds(text: &str) -> Result<i64, Failure> {
    let text = text.trim();
    let seconds = if let Ok(date) = chrono::DateTime::parse_from_rfc3339(text) {
        date.timestamp()
    } else if let Ok(date) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        let midnight = date.and_hms_opt(0, 0, 0).ok_or(Failure::InvalidResponse)?;
        midnight.and_utc().timestamp()
    } else if let Ok(date) = chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%S%.f") {
        date.and_utc().timestamp()
    } else {
        return Err(Failure::InvalidResponse);
    };
    if !(0..=MAX_RESET).contains(&seconds) {
        return Err(Failure::InvalidResponse);
    }
    Ok(seconds)
}

pub(super) fn optional_timestamp(value: Option<&Value>) -> Result<Option<i64>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => {
            let text = raw.as_str().ok_or(Failure::InvalidResponse)?;
            let seconds = date_seconds(text)?;
            if seconds <= 0 {
                return Err(Failure::InvalidResponse);
            }
            Ok(Some(seconds))
        }
    }
}

pub(super) fn optional_reset_number(value: Option<&Value>) -> Result<Option<i64>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => {
            let number = strict_number(raw).ok_or(Failure::InvalidResponse)?;
            if number <= 0.0 {
                return Ok(None);
            }
            if !number.is_finite() || number.fract() != 0.0 {
                return Err(Failure::InvalidResponse);
            }
            let number = if number >= 1_000_000_000_000.0 {
                (number / 1000.0).trunc()
            } else {
                number
            };
            if number > MAX_RESET_F64 {
                return Err(Failure::InvalidResponse);
            }
            let text = format!("{number:.0}");
            let seconds = text.parse::<i64>().map_err(|_| Failure::InvalidResponse)?;
            if !(1..=MAX_RESET).contains(&seconds) {
                return Err(Failure::InvalidResponse);
            }
            Ok(Some(seconds))
        }
    }
}
