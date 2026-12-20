//! Only the Cloud billing API. Mode discovery selects one of two literal path components.
use super::{
    Failure, Value,
    dates::iso_reset,
    fields::{nonneg_count, nonneg_number},
    metric, report,
};

pub(super) fn mode(body: &Value) -> Result<(&'static str, &'static str), Failure> {
    match (
        body.get("mode").and_then(Value::as_str),
        body.get("currency").and_then(Value::as_str),
    ) {
        (Some("ai-models-included"), Some("EUR")) => Ok(("ai-models-included", "EUR")),
        (Some("bring-your-own-keys"), Some("USD")) => Ok(("bring-your-own-keys", "USD")),
        _ => Err(Failure::InvalidResponse),
    }
}
fn budget(
    value: &Value,
    amount: &str,
    path: &str,
    end: Option<&Value>,
    label: &'static str,
) -> Result<Value, Failure> {
    let unit = match value.get("currency").and_then(Value::as_str) {
        Some("USD") => "USD",
        Some("EUR") => "EUR",
        _ => return Err(Failure::InvalidResponse),
    };
    let raw = value.get(amount).ok_or(Failure::InvalidResponse)?;
    if raw.is_null() {
        return Err(Failure::Unavailable);
    }
    let spend = nonneg_number(raw)?;
    let cap = value.pointer(path).ok_or(Failure::InvalidResponse)?;
    let mut items = vec![metric(label, spend, unit, iso_reset(end)?)?];
    match cap.get("type").and_then(Value::as_str) {
        Some("limited") => items.push(metric(
            "기간 한도",
            nonneg_number(cap.get("amount").ok_or(Failure::InvalidResponse)?)?,
            unit,
            None,
        )?),
        Some("unlimited") => (),
        _ => return Err(Failure::InvalidResponse),
    }
    report(items)
}
pub(super) fn langdock(value: &Value) -> Result<Value, Failure> {
    if value.get("currency").and_then(Value::as_str) == Some("USD") {
        budget(
            value,
            "usagePeriodSpend",
            "/workspaceUsageLimit",
            value.pointer("/usagePeriod/end"),
            "기간 지출",
        )
    } else {
        budget(
            value,
            "extraUsagePeriodSpend",
            "/workspaceExtraUsageLimit",
            value.pointer("/extraUsagePeriod/end"),
            "기간 추가 지출",
        )
    }
}
pub(super) fn langdockagent(value: &Value) -> Result<Value, Failure> {
    budget(value, "budgetPeriodSpend", "/budget", None, "에이전트 지출")
}
pub(super) fn langdockuser(value: &Value) -> Result<Value, Failure> {
    let path = if value.get("currency").and_then(Value::as_str) == Some("USD") {
        "/extraUsageBudget"
    } else {
        "/extraUsageLimit/effective"
    };
    budget(value, "extraUsagePeriodSpend", path, None, "멤버 추가 지출")
}
pub(super) fn langdockseats(value: &Value) -> Result<Value, Failure> {
    let mut items = Vec::new();
    for (key, free, paid) in [
        ("business", "기본 잔여", "기본 구독"),
        ("business_max", "Max 잔여", "Max 구독"),
    ] {
        let plan = value.get(key).ok_or(Failure::InvalidResponse)?;
        let count = |k: &str| nonneg_count(plan.get(k).ok_or(Failure::InvalidResponse)?);
        items.push(metric(free, count("free")?, "석", None)?);
        items.push(metric(paid, count("paid")?, "석", None)?);
    }
    report(items)
}
