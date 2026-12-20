use super::{
    Failure, MAX_RESET, MAX_SAFE_INTEGER, Value, fields::integer_f64, fields::quantity,
    fields::rows, metric, num, report,
};
use chrono::NaiveDateTime;

fn mimo_date(value: Option<&Value>) -> Result<Option<i64>, Failure> {
    let Some(raw) = value else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let text = raw.as_str().ok_or(Failure::InvalidResponse)?;
    if text.len() != 19 {
        return Err(Failure::InvalidResponse);
    }
    let date = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S")
        .map_err(|_| Failure::InvalidResponse)?;
    let seconds = date.and_utc().timestamp();
    if !(1..=MAX_RESET).contains(&seconds) {
        return Err(Failure::InvalidResponse);
    }
    Ok(Some(seconds))
}

pub(super) fn mimo(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root.get("object").and_then(Value::as_str) != Some("token_plan") {
        return Err(Failure::InvalidResponse);
    }
    let quota = root
        .get("quota")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let count = |key: &str| -> Result<f64, Failure> {
        quota
            .get(key)
            .and_then(integer_f64)
            .filter(|value| (0.0..=MAX_SAFE_INTEGER).contains(value))
            .ok_or(Failure::InvalidResponse)
    };
    let total = count("total_credits")?;
    let used = count("used_credits")?;
    let remaining = count("remaining_credits")?;
    if (remaining - (total - used).max(0.0)).abs() >= 1.0 {
        return Err(Failure::InvalidResponse);
    }
    let period = root
        .get("period")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let start = mimo_date(period.get("start_at"))?;
    let end = mimo_date(period.get("end_at"))?;
    match (start, end) {
        (Some(start), Some(end)) if end <= start => return Err(Failure::InvalidResponse),
        _ => {}
    }
    if total == 0.0 {
        return Err(Failure::Unavailable);
    }
    let remaining_percent = (remaining / total * 100.0).clamp(0.0, 100.0);
    report(vec![
        metric("토큰 플랜 남음", remaining_percent, "%", end)?,
        metric("남은 크레딧", remaining, "크레딧", None)?,
        metric("전체 한도", total, "크레딧", None)?,
    ])
}

fn currency(value: &Value) -> Result<&'static str, Failure> {
    match value.get("currency").and_then(Value::as_str) {
        Some("CNY") => Ok("CNY"),
        Some("USD") => Ok("USD"),
        _ => Err(Failure::InvalidResponse),
    }
}
pub(super) fn mimobalance(value: &Value) -> Result<Value, Failure> {
    let [row] = rows(value, "balance_infos")? else {
        return Err(Failure::InvalidResponse);
    };
    let unit = currency(row)?;
    let total = num(row.get("total_available").ok_or(Failure::InvalidResponse)?)?;
    let frozen = quantity(row, "frozen_balance")?;
    report(vec![
        metric("동결 제외 잔액", total - frozen, unit, None)?,
        metric("동결액", frozen, unit, None)?,
    ])
}
pub(super) fn mimobill(value: &Value) -> Result<Value, Failure> {
    let data = rows(value, "data")?;
    let unit = currency(data.first().ok_or(Failure::Unavailable)?)?;
    let mut sum = 0.0;
    for row in data {
        if currency(row)? != unit {
            return Err(Failure::Partial);
        }
        sum += quantity(row, "final_paid_amount")?;
    }
    report(vec![metric("이번 달 실결제", sum, unit, None)?])
}
pub(super) fn mimousage(value: &Value) -> Result<Value, Failure> {
    let mut sum = 0.0;
    for row in rows(value, "data")? {
        sum += quantity(row, "request_count")?;
    }
    report(vec![metric("이번 달 요청", sum, "건", None)?])
}
