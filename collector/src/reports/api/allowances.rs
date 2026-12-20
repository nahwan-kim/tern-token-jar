use super::{
    Failure, Value,
    dates::millis_reset,
    fields::{nonneg_count, rows},
    metric, report,
};

fn counted(value: &Value, field: &str) -> Result<f64, Failure> {
    nonneg_count(value.get(field).ok_or(Failure::InvalidResponse)?)
}
fn manus_status(value: &Value) -> Result<(), Failure> {
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(()),
        Some(false) => Err(Failure::Unavailable),
        None => Err(Failure::InvalidResponse),
    }
}
fn expiry(metric: &mut Value, ends: Option<&Value>) -> Result<(), Failure> {
    if let Some(end) = millis_reset(ends)? {
        metric
            .as_object_mut()
            .ok_or(Failure::InvalidResponse)?
            .insert("ends_at".into(), Value::from(end));
    }
    Ok(())
}

pub(super) fn manus(value: &Value) -> Result<Value, Failure> {
    manus_status(value)?;
    let mut total = metric(
        "사용 가능",
        counted(value, "total_credits")?,
        "크레딧",
        None,
    )?;
    expiry(&mut total, value.get("current_period_end"))?;
    let mut items = vec![total];
    if let Some(amount) = value.get("refresh_credits").filter(|v| !v.is_null()) {
        items.push(metric(
            "자동 충전 잔액",
            nonneg_count(amount)?,
            "크레딧",
            millis_reset(value.get("next_refresh_time"))?,
        )?);
    }
    report(items)
}
pub(super) fn manusteam(value: &Value) -> Result<Value, Failure> {
    manus_status(value)?;
    let mut sum = 0.0;
    for row in rows(value, "data")? {
        sum += counted(row, "credits")?;
    }
    report(vec![metric("이번 달 사용 · UTC", sum, "크레딧", None)?])
}
pub(super) fn stepfun(value: &Value) -> Result<Value, Failure> {
    if value.get("schema_version").and_then(Value::as_i64) != Some(1) {
        return Err(Failure::InvalidResponse);
    }
    let quota = value.get("quota").ok_or(Failure::InvalidResponse)?;
    if quota.get("state").and_then(Value::as_str) != Some("known") {
        return Err(Failure::Unavailable);
    }
    let mut items = Vec::new();
    for bucket in rows(quota, "credit_buckets")? {
        if bucket.get("type").and_then(Value::as_str) != Some("subscription") {
            continue;
        }
        let credit = |field: &str| {
            let amount = bucket
                .get(field)
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .ok_or(Failure::InvalidResponse)?;
            nonneg_count(&Value::from(amount))
        };
        let total = credit("total")?;
        let left = credit("remaining")?;
        let mut remaining = metric(
            "구독 남음",
            super::super::percent(left, total)?,
            "%",
            millis_reset(bucket.get("resets_at_ms"))?,
        )?;
        expiry(&mut remaining, bucket.get("expires_at_ms"))?;
        items.push(remaining);
        items.push(metric("잔여 크레딧", left, "크레딧", None)?);
        items.push(metric("구독 한도", total, "크레딧", None)?);
    }
    report(items)
}

// The official export includes names. Keep only the four aggregate columns, never CSV rows or errors.
#[derive(serde::Deserialize)]
struct Usage {
    requests: u64,
    input_tokens: u64,
    output_tokens: u64,
    cost_micro_cents: u64,
}
pub(super) fn opencode(value: &Value) -> Result<Value, Failure> {
    let csv = value.as_str().ok_or(Failure::InvalidResponse)?;
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(csv.as_bytes());
    let mut totals = [0u64; 4];
    let mut seen = false;
    for record in reader.deserialize::<Usage>() {
        let row = record.map_err(|_| Failure::InvalidResponse)?;
        for (sum, x) in totals.iter_mut().zip([
            row.cost_micro_cents,
            row.requests,
            row.input_tokens,
            row.output_tokens,
        ]) {
            *sum = sum.checked_add(x).ok_or(Failure::InvalidResponse)?;
        }
        seen = true;
    }
    if !seen {
        return Err(Failure::Unavailable);
    }
    let [cost, requests, input, output] = totals.map(Value::from);
    report(vec![
        metric(
            "7일 비용 · UTC",
            nonneg_count(&cost)? / 100_000_000.0,
            "USD",
            None,
        )?,
        metric("요청", nonneg_count(&requests)?, "건", None)?,
        metric("입력", nonneg_count(&input)?, "토큰", None)?,
        metric("출력", nonneg_count(&output)?, "토큰", None)?,
    ])
}
