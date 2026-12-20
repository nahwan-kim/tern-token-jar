//! Parser for targeted `JetBrains` AI quota and refill records in `idea.log`.

use chrono::{Local, NaiveDateTime, TimeZone};
use serde_json::Value;

use super::{Quota, UNITS_PER_CREDIT, iso_reset, iso_seconds};

pub(super) const QUOTA_MARKER: &str = "QuotaManager2Impl - New quota state is: ";
pub(super) const REFILL_MARKER: &str = "QuotaManager2Impl - New quota refill state is: ";
pub(super) const JUNIE_MARKER: &str =
    "AiaActivationTransmitter - Received message from junie: quota_update:";
pub(super) const DISABLED_ERROR: &str = "QuotaManager2Impl - New quota state is: Error(exception=com.intellij.ml.llm.core.AIAssistantForbiddenException";

fn record<'a>(line: &'a str, marker: &str) -> Option<(i64, &'a str)> {
    let timestamp = local_ms(line.get(..23)?)?;
    let (_, state) = line.split_once(marker)?;
    Some((timestamp, state))
}

fn local_ms(prefix: &str) -> Option<i64> {
    let (date, millis) = prefix.split_once(',')?;
    let naive = NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S").ok()?;
    let formatted = naive.format("%Y-%m-%d %H:%M:%S").to_string() == date;
    (formatted && millis.len() == 3 && millis.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(())?;
    let local = Local.from_local_datetime(&naive).single()?;
    local
        .timestamp()
        .checked_mul(1000)?
        .checked_add(millis.parse().ok()?)
}

fn digits(bytes: &[u8], start: usize) -> usize {
    let mut end = start;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    end
}

fn number(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut end = digits(bytes, 0);
    if end == 0 {
        return None;
    }
    if bytes.get(end).copied() == Some(b'.') {
        let fraction = digits(bytes, end + 1);
        if fraction == end + 1 {
            return None;
        }
        end = fraction;
    }
    if matches!(bytes.get(end).copied(), Some(b'e' | b'E')) {
        end += 1;
        if matches!(bytes.get(end).copied(), Some(b'+' | b'-')) {
            end += 1;
        }
        let exponent = digits(bytes, end);
        if exponent == end {
            return None;
        }
        end = exponent;
    }
    (end == bytes.len()).then_some(())?;
    text.parse::<f64>().ok().filter(|value| value.is_finite())
}

#[derive(Clone, Copy)]
struct Numbers {
    total: (f64, f64),
    tariff: (f64, f64, f64),
    topup: Option<(f64, f64, f64)>,
}

fn details<'a>(rest: &'a str, prefix: &str) -> Option<(f64, f64, f64, &'a str)> {
    let rest = rest.strip_prefix(prefix)?.strip_prefix("current=")?;
    let (current, rest) = rest.split_once(", maximum=")?;
    let (maximum, rest) = rest.split_once(", available=")?;
    let (available, rest) = rest.split_once(')')?;
    Some((number(current)?, number(maximum)?, number(available)?, rest))
}

fn tail_numbers(a: (&str, &str), until: &str, rest: &str, prefix: &str) -> Option<Numbers> {
    let (used, maximum, available, rest) = details(rest, prefix)?;
    let (topup, rest) = match rest.strip_prefix(", topUpQuota=") {
        Some(after) => {
            let (current, max, left, after) = details(after, prefix)?;
            (Some((current, max, left)), after)
        }
        None => (None, rest),
    };
    rest.is_empty().then_some(())?;
    iso_seconds(until)?;
    Some(Numbers {
        total: (number(a.0)?, number(a.1)?),
        tariff: (used, maximum, available),
        topup,
    })
}

fn legacy(state: &str) -> Option<Numbers> {
    let rest = state
        .strip_prefix("Available(current=")?
        .strip_suffix(')')?;
    let (total, rest) = rest.split_once(", maximum=")?;
    let (maximum, rest) = rest.split_once(", until=")?;
    let (until, rest) = rest.split_once(", tariffQuota=")?;
    tail_numbers((total, maximum), until, rest, "QuotaDetails(")
}

fn jbai(state: &str) -> Option<Numbers> {
    let rest = state
        .strip_prefix("Available(quota=JbaiQuota(license=")?
        .strip_suffix("))")?;
    let (license, rest) = rest.split_once(", current=")?;
    (!license
        .bytes()
        .any(|byte| matches!(byte, b',' | b'(' | b')')))
    .then_some(())?;
    let (total, rest) = rest.split_once(", maximum=")?;
    let (maximum, rest) = rest.split_once(", quotaID=JbaiQuotaId(")?;
    let (quota_id, rest) = rest.split_once(')')?;
    (!quota_id.contains('(')).then_some(())?;
    let (until, rest) = rest
        .strip_prefix(", until=")?
        .split_once(", tariffQuota=")?;
    tail_numbers((total, maximum), until, rest, "Details(")
}

fn quota(numbers: Numbers) -> Option<Quota> {
    let Numbers {
        total: (total_used, total_max),
        tariff: (used, maximum, available),
        topup,
    } = numbers;
    let valid = |value: f64| value.is_finite() && value >= 0.0;
    let all = valid(total_used) && valid(total_max) && valid(used) && valid(maximum);
    (all && valid(available) && maximum > 0.0).then_some(())?;
    let topup = match topup {
        Some((current, max, left)) if valid(current) && valid(max) && valid(left) => {
            (max > 0.0).then_some(left.min(max) / UNITS_PER_CREDIT)
        }
        Some(_) => return None,
        None => None,
    };
    Some(Quota {
        remaining: available.clamp(0.0, maximum),
        total: maximum,
        topup,
        reset: None,
    })
}

pub(super) fn parse_quota_line(line: &str) -> Option<(i64, Quota)> {
    let (timestamp_ms, state) = record(line, QUOTA_MARKER)?;
    Some((timestamp_ms, quota(legacy(state).or_else(|| jbai(state))?)?))
}

fn token(text: &str) -> bool {
    !text.is_empty()
        && !text
            .bytes()
            .any(|byte| matches!(byte, b',' | b')') || byte.is_ascii_whitespace())
}

pub(super) fn parse_refill_line(line: &str) -> Option<i64> {
    let (_, state) = record(line, REFILL_MARKER)?;
    if let Some(rest) = state.strip_prefix("Known(next=") {
        let (next, rest) = rest.split_once(", tariff=QuotaRefillInfoTariff(amount=")?;
        let (amount, rest) = rest.split_once(", duration=")?;
        let (duration, rest) = rest.split_once("))")?;
        (rest.is_empty() && token(duration) && number(amount).is_some_and(|v| v >= 0.0))
            .then_some(())?;
        return iso_reset(next);
    }
    let rest = state.strip_prefix("Known(refill=JbaiQuotaRefill(tariff=JbaiQuotaTariff(amount=")?;
    let (amount, rest) = rest.split_once(", period=")?;
    let (period, rest) = rest.split_once("), next=")?;
    let (next, rest) = rest.split_once(", last=")?;
    let (last, rest) = rest.split_once("))")?;
    (rest.is_empty() && token(period) && token(last) && number(amount).is_some_and(|v| v >= 0.0))
        .then_some(())?;
    iso_reset(next)
}

fn amount(value: &Value) -> Option<f64> {
    match value {
        Value::String(text) => text.parse().ok(),
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

fn detail(value: &Value, key: &str) -> Option<f64> {
    amount(value.get(key)?.get("amount")?)
}

pub(super) fn parse_junie_line(line: &str) -> Option<(i64, Quota)> {
    let (timestamp_ms, state) = record(line, JUNIE_MARKER)?;
    let value: Value = serde_json::from_str(state).ok()?;
    let until = value.get("until")?.as_f64()?;
    let tariff = value.get("tariffQuota")?;
    let used = detail(tariff, "current")?;
    let maximum = detail(tariff, "maximum")?;
    let available = detail(tariff, "available")?;
    let valid = |number: f64| number.is_finite() && number >= 0.0;
    (valid(until) && valid(used) && valid(maximum) && valid(available) && maximum > 0.0)
        .then_some(())?;
    let topup = match value.get("topUpQuota") {
        None | Some(Value::Null) => None,
        Some(top) => {
            let current = detail(top, "current")?;
            let max = detail(top, "maximum")?;
            let left = detail(top, "available")?;
            (valid(current) && max.is_finite() && max > 0.0 && left.is_finite() && left >= 0.0)
                .then_some(left.min(max) / UNITS_PER_CREDIT)
        }
    };
    Some((
        timestamp_ms,
        Quota {
            remaining: available.clamp(0.0, maximum),
            total: maximum,
            topup,
            reset: None,
        },
    ))
}
