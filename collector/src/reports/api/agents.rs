use super::{
    Failure, Value,
    dates::iso_reset,
    fields::{bool_field, nonneg_count, nonneg_number, object, safe_integer},
    metric, report,
};
use std::collections::HashSet;

pub(super) fn notion(data: &Value) -> Result<Value, Failure> {
    if data["object"] != "agent_insights"
        || data["id"] != "notion_ai"
        || data["agent_type"] != "notion_ai"
        || data["status"] != "active"
    {
        return Err(Failure::InvalidResponse);
    }
    // The member limit does not describe the selected session-start window.
    report(vec![metric(
        "어제 시작 · UTC",
        nonneg_number(&data["total_credits_used"])?,
        "크레딧",
        None,
    )?])
}

pub(super) fn qoder(data: &Value) -> Result<Value, Failure> {
    if data["type"] != "identity_usage.list" {
        return Err(Failure::InvalidResponse);
    }
    // A continuation would put the last identity ID into a URL. Never show a subtotal.
    if bool_field(object(data)?, "has_more")? {
        return Err(Failure::Partial);
    }
    let rows = data["data"].as_array().ok_or(Failure::InvalidResponse)?;
    if rows.len() > 100
        || data.get("first_id") != Some(rows.first().map_or(&Value::Null, |r| &r["identity_id"]))
        || data.get("last_id") != Some(rows.last().map_or(&Value::Null, |r| &r["identity_id"]))
    {
        return Err(Failure::InvalidResponse);
    }
    let mut seen = HashSet::new();
    let mut hundredths = 0.0;
    for row in rows {
        let id = row["identity_id"]
            .as_str()
            .ok_or(Failure::InvalidResponse)?;
        if row["type"] != "identity_usage" || id.is_empty() || !seen.insert(id) {
            return Err(Failure::InvalidResponse);
        }
        // Each identity's published credits are truncated to two decimal places.
        let credits = nonneg_number(&row["credits"])?;
        let scaled = (credits * 100.0).round();
        if (scaled / 100.0 - credits).abs() > f64::EPSILON {
            return Err(Failure::InvalidResponse);
        }
        hundredths = safe_integer(hundredths + scaled)?;
    }
    report(vec![metric(
        "어제 집계 · UTC+8",
        hundredths / 100.0,
        "크레딧",
        None,
    )?])
}

pub(super) fn windsurf(data: &Value) -> Result<Value, Failure> {
    let start = iso_reset(data.get("billingCycleStart"))?.ok_or(Failure::InvalidResponse)?;
    let end = iso_reset(data.get("billingCycleEnd"))?.ok_or(Failure::InvalidResponse)?;
    // The server owns cycle rollover; the host clock may be ahead or behind.
    if start >= end {
        return Err(Failure::InvalidResponse);
    }
    report(vec![
        metric(
            "추가 사용",
            nonneg_count(&data["addOnCreditsUsed"])?,
            "크레딧",
            Some(end),
        )?,
        metric(
            "이번 주기 추가 배정",
            nonneg_count(&data["addOnCreditsAvailable"])?,
            "크레딧",
            None,
        )?,
        metric(
            "좌석당 프롬프트",
            nonneg_count(&data["promptCreditsPerSeat"])?,
            "크레딧",
            None,
        )?,
        metric("팀 좌석", nonneg_count(&data["numSeats"])?, "석", None)?,
    ])
}
