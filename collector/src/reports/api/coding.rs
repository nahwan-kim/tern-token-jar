use super::{Failure, Value, dates::iso_reset, dates::millis_reset, metric, num, report};

pub(super) fn factory_limits(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root
        .get("usesTokenRateLimitsBilling")
        .is_some_and(|v| v.as_bool().is_none())
    {
        return Err(Failure::InvalidResponse);
    }
    let limits = match root.get("limits") {
        None | Some(Value::Null) => return Err(Failure::Unavailable),
        Some(Value::Object(limits)) => limits,
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let mut items = Vec::new();
    for (pool_key, window_key, label) in [
        ("standard", "fiveHour", "Standard 5시간"),
        ("standard", "weekly", "Standard 주간"),
        ("standard", "monthly", "Standard 월간"),
        ("core", "fiveHour", "Core 5시간"),
        ("core", "weekly", "Core 주간"),
        ("core", "monthly", "Core 월간"),
    ] {
        let window = limits
            .get(pool_key)
            .and_then(Value::as_object)
            .and_then(|pool| pool.get(window_key))
            .and_then(Value::as_object)
            .ok_or(Failure::InvalidResponse)?;
        let used = num(window.get("usedPercent").ok_or(Failure::InvalidResponse)?)?;
        if !(0.0..=100.0).contains(&used) || used.fract() != 0.0 {
            return Err(Failure::InvalidResponse);
        }
        let reset = iso_reset(window.get("windowEnd"))?;
        items.push(metric(label, 100.0 - used, "%", reset)?);
    }
    report(items)
}

pub(super) fn opencode_go(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let usage = root
        .get("usage")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let mut items = Vec::new();
    for (key, label, required) in [
        ("rolling", "5시간", true),
        ("weekly", "주간", false),
        ("monthly", "월간", false),
    ] {
        let Some(raw) = usage.get(key) else {
            if required {
                return Err(Failure::InvalidResponse);
            }
            continue;
        };
        if raw.is_null() {
            if required {
                return Err(Failure::InvalidResponse);
            }
            continue;
        }
        let window = raw.as_object().ok_or(Failure::InvalidResponse)?;
        let used = num(window.get("percent").ok_or(Failure::InvalidResponse)?)?;
        if !(0.0..=100.0).contains(&used) {
            return Err(Failure::InvalidResponse);
        }
        let reset = iso_reset(window.get("resetsAt"))?;
        items.push(metric(label, 100.0 - used, "%", reset)?);
    }
    report(items)
}

pub(super) fn zai(value: &Value) -> Result<Value, Failure> {
    if let Some(code) = value.get("code") {
        match code.as_i64() {
            Some(200) => (),
            Some(401 | 403) => return Err(Failure::ApiDenied),
            Some(429) => return Err(Failure::RateLimited),
            Some(500) => return Err(Failure::Unavailable),
            _ => return Err(Failure::InvalidResponse),
        }
    }
    if value
        .get("success")
        .is_some_and(|x| x.as_bool() != Some(true))
    {
        return Err(Failure::InvalidResponse);
    }
    let limits = value
        .pointer("/data/limits")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut items = Vec::new();
    for row in limits {
        let label = match row
            .get("type")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?
        {
            "TIME_LIMIT" => "MCP 남음",
            "TOKENS_LIMIT" | "CREDIT_LIMIT" => match (
                row.get("unit").and_then(Value::as_i64),
                row.get("number").and_then(Value::as_i64),
            ) {
                (Some(3), Some(5)) => "5시간 남음",
                (Some(6), Some(1)) | (Some(1), Some(7)) => "주간 남음",
                (Some(1), Some(30)) => "30일 남음",
                _ => "할당량 남음",
            },
            _ => continue,
        };
        let pct = num(row.get("percentage").ok_or(Failure::InvalidResponse)?)?;
        if !(0.0..=100.0).contains(&pct) {
            return Err(Failure::InvalidResponse);
        }
        items.push(metric(
            label,
            100.0 - pct,
            "%",
            millis_reset(row.get("nextResetTime"))?,
        )?);
    }
    report(items)
}
