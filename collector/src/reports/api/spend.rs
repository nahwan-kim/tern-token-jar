use super::{Failure, Value, fields::bool_field, metric, num, report};

pub(super) fn openai(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or(Failure::InvalidResponse)?
    {
        return Err(Failure::Partial);
    }
    let buckets = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut cost = 0.0;
    let mut priced = false;
    for bucket in buckets {
        let results = bucket
            .as_object()
            .and_then(|bucket| bucket.get("results"))
            .and_then(Value::as_array)
            .ok_or(Failure::InvalidResponse)?;
        for result in results {
            priced = true;
            let item = result.as_object().ok_or(Failure::InvalidResponse)?;
            let amount = item
                .get("amount")
                .and_then(Value::as_object)
                .ok_or(Failure::InvalidResponse)?;
            let currency = amount
                .get("currency")
                .and_then(Value::as_str)
                .ok_or(Failure::InvalidResponse)?;
            if !currency.eq_ignore_ascii_case("usd") {
                return Err(Failure::InvalidResponse);
            }
            let value = num(amount.get("value").ok_or(Failure::InvalidResponse)?)?;
            cost += value;
        }
    }
    if !priced {
        return Err(Failure::Unavailable);
    }
    if !cost.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("오늘 비용 · UTC", cost, "USD", None)?])
}

pub(super) fn cursor(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let pagination = root
        .get("pagination")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let has_more = pagination
        .get("hasMore")
        .and_then(Value::as_bool)
        .ok_or(Failure::InvalidResponse)?;
    if has_more {
        return Err(Failure::Partial);
    }
    let items = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut cost = 0.0;
    let mut priced = false;
    for raw in items {
        let item = raw.as_object().ok_or(Failure::InvalidResponse)?;
        let category = item
            .get("chargeCategory")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        if category != "usage" {
            continue;
        }
        priced = true;
        let pricing = item
            .get("pricing")
            .and_then(Value::as_object)
            .ok_or(Failure::InvalidResponse)?;
        if pricing.get("currency").and_then(Value::as_str) != Some("USD") {
            return Err(Failure::InvalidResponse);
        }
        let amount = num(pricing.get("contracted").ok_or(Failure::InvalidResponse)?)?;
        cost += amount;
    }
    if !priced {
        return Err(Failure::Unavailable);
    }
    if !cost.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("오늘 사용 비용 · UTC", cost, "USD", None)?])
}

pub(super) fn factory(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let rows = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut credits = 0.0;
    if rows.is_empty() {
        return Err(Failure::Unavailable);
    }
    for raw in rows {
        let row = raw.as_object().ok_or(Failure::InvalidResponse)?;
        let billable = num(row.get("billable_tokens").ok_or(Failure::InvalidResponse)?)?;
        if billable < 0.0 || !billable.is_finite() {
            return Err(Failure::InvalidResponse);
        }
        credits += billable;
    }
    if !credits.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("오늘 사용 · UTC", credits, "크레딧", None)?])
}

pub(super) fn fireworks(value: &Value) -> Result<Value, Failure> {
    let rows = value
        .get("lineItems")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut sum = 0.0;
    if rows.is_empty() {
        return Err(Failure::Unavailable);
    }
    for row in rows {
        let cost = row.get("totalCost").ok_or(Failure::InvalidResponse)?;
        if cost.get("currencyCode").and_then(Value::as_str) != Some("USD") {
            return Err(Failure::Partial);
        }
        let units = num(cost.get("units").ok_or(Failure::InvalidResponse)?)?;
        let nanos = num(cost.get("nanos").ok_or(Failure::InvalidResponse)?)?;
        if units.fract() != 0.0 || nanos.fract() != 0.0 || nanos.abs() >= 1e9 {
            return Err(Failure::InvalidResponse);
        }
        sum += units + nanos / 1e9;
    }
    report(vec![metric("오늘 비용 · UTC", sum, "USD", None)?])
}
pub(super) fn claudeplatform(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    if bool_field(object, "has_more")? {
        return Err(Failure::Partial);
    }
    let buckets = object
        .get("data")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if buckets.is_empty() {
        return Err(Failure::Unavailable);
    }
    let mut cost = 0.0;
    let mut priced = false;
    for bucket in buckets {
        let results = bucket
            .as_object()
            .and_then(|bucket| bucket.get("results"))
            .and_then(Value::as_array)
            .ok_or(Failure::InvalidResponse)?;
        for result in results {
            priced = true;
            let item = result.as_object().ok_or(Failure::InvalidResponse)?;
            if item.get("currency").and_then(Value::as_str) != Some("USD") {
                return Err(Failure::InvalidResponse);
            }
            let raw = item.get("amount").ok_or(Failure::InvalidResponse)?;
            let cents = match raw {
                Value::String(_) | Value::Number(_) => num(raw)?,
                _ => return Err(Failure::InvalidResponse),
            };
            if cents < 0.0 {
                return Err(Failure::InvalidResponse);
            }
            cost += cents / 100.0;
        }
    }
    if !priced {
        return Err(Failure::Unavailable);
    }
    if !cost.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("이번 달 API 비용", cost, "USD", None)?])
}
