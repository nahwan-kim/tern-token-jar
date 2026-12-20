use super::{
    Failure, Value, dates::iso_reset, fields::integer_f64, fields::strict_number, metric, report,
};

fn decimal_text(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let mut parts = digits.split('.');
    let whole = parts.next().unwrap_or("");
    let fraction = parts.next();
    if parts.next().is_some()
        || whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    fraction.is_none_or(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn ollama_amount(value: Option<&Value>) -> Result<f64, Failure> {
    let raw = value.ok_or(Failure::InvalidResponse)?;
    match raw {
        Value::Number(number) => number
            .as_f64()
            .filter(|value| value.is_finite())
            .ok_or(Failure::InvalidResponse),
        Value::String(text) => {
            let text = text.trim();
            if !decimal_text(text) {
                return Err(Failure::InvalidResponse);
            }
            text.parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or(Failure::InvalidResponse)
        }
        _ => Err(Failure::InvalidResponse),
    }
}

fn ollama_legacy(raw: &Value) -> Result<(f64, Option<i64>), Failure> {
    let object = raw.as_object().ok_or(Failure::InvalidResponse)?;
    let remaining = ollama_amount(object.get("remaining_percent"))?;
    if !(0.0..=100.0).contains(&remaining) {
        return Err(Failure::InvalidResponse);
    }
    let reset = iso_reset(object.get("resets_at"))?;
    Ok((remaining, reset))
}

pub(super) fn ollama_balance(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let mut quota = Vec::new();
    if let Some(included) = root.get("included").filter(|value| !value.is_null()) {
        let object = included.as_object().ok_or(Failure::InvalidResponse)?;
        let session = object.get("session").filter(|value| !value.is_null());
        let weekly = object.get("weekly").filter(|value| !value.is_null());
        if session.is_some() || weekly.is_some() {
            if let Some(raw) = session {
                let (remaining, reset) = ollama_legacy(raw)?;
                quota.push(metric("5시간 남음", remaining, "%", reset)?);
            }
            if let Some(raw) = weekly {
                let (remaining, reset) = ollama_legacy(raw)?;
                quota.push(metric("주간 남음", remaining, "%", reset)?);
            }
        } else {
            let allowance = ollama_amount(object.get("allowance_usd"))?;
            let balance = ollama_amount(object.get("balance_usd"))?;
            if allowance < 0.0 {
                return Err(Failure::InvalidResponse);
            }
            let used = (allowance - balance).max(0.0);
            if !used.is_finite() {
                return Err(Failure::InvalidResponse);
            }
            let reset = match object.get("period") {
                None | Some(Value::Null) => None,
                Some(raw) => {
                    let period = raw.as_object().ok_or(Failure::InvalidResponse)?;
                    iso_reset(period.get("until"))?
                }
            };
            if allowance > 0.0 {
                let used_percent = (used / allowance * 100.0).min(100.0);
                quota.push(metric("월간 남음", 100.0 - used_percent, "%", reset)?);
            }
            quota.push(metric("월간 잔여", balance, "USD", None)?);
        }
    }
    if let Some(purchased) = root.get("purchased").filter(|value| !value.is_null()) {
        let object = purchased.as_object().ok_or(Failure::InvalidResponse)?;
        let balance = ollama_amount(object.get("balance_usd"))?;
        quota.push(metric("구매 크레딧", balance, "USD", None)?);
    }
    if quota.is_empty() {
        return Err(Failure::InvalidResponse);
    }
    report(quota)
}

pub(super) fn ollama_usage(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    match root.get("range") {
        None | Some(Value::Null) => (),
        Some(range) if range.as_str() == Some("30d") => (),
        Some(_) => return Err(Failure::InvalidResponse),
    }
    let totals = root
        .get("totals")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let requests = totals
        .get("request_count")
        .and_then(integer_f64)
        .filter(|value| *value >= 0.0)
        .ok_or(Failure::InvalidResponse)?;
    let optional_count = |key: &str| -> Result<Option<f64>, Failure> {
        match totals.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(raw) => integer_f64(raw)
                .filter(|value| *value >= 0.0)
                .map(Some)
                .ok_or(Failure::InvalidResponse),
        }
    };
    let usage_usd = match totals.get("usage_usd") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(
            strict_number(raw)
                .filter(|value| *value >= 0.0)
                .ok_or(Failure::InvalidResponse)?,
        ),
    };
    let input = optional_count("input_tokens")?;
    let output = optional_count("output_tokens")?;
    let cached = optional_count("cached_input_tokens")?;
    let mut items = Vec::new();
    if let Some(cost) = usage_usd {
        items.push(metric("30일 비용", cost, "USD", None)?);
    }
    items.push(metric("30일 요청", requests, "건", None)?);
    if let Some(value) = input {
        items.push(metric("입력 토큰", value, "토큰", None)?);
    }
    if let Some(value) = output {
        items.push(metric("출력 토큰", value, "토큰", None)?);
    }
    if let Some(value) = cached {
        items.push(metric("캐시 입력", value, "토큰", None)?);
    }
    report(items)
}
