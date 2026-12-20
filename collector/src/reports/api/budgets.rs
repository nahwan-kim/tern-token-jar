use super::{
    Failure, Value, dates::parse_timestamp, fields::nonnegative, fields::object,
    fields::optional_number, fields::required_number, metric, num, report,
};

fn mistral_budget(raw: Option<&Value>) -> Option<(f64, Option<i64>)> {
    let map = raw?.as_object()?;
    let usage = num(map.get("usage_percentage")?).ok()?;
    let initial = num(map.get("initial_budget")?).ok()?;
    if !usage.is_finite() || usage < 0.0 || !initial.is_finite() || initial <= 0.0 {
        return None;
    }
    let reset = match map.get("reset_at") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => parse_timestamp(text),
        Some(_) => return None,
    };
    Some(((100.0 - usage).clamp(0.0, 100.0), reset))
}

pub(super) fn mistral(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let api = mistral_budget(root.get("api_budget"));
    let vibe = mistral_budget(root.get("vibe_budget"));
    if api.is_none() && vibe.is_none() {
        return Err(Failure::InvalidResponse);
    }
    let mut items = Vec::new();
    if let Some((remaining, reset)) = api {
        items.push(metric("API 예산 남음", remaining, "%", reset)?);
    }
    if let Some((remaining, reset)) = vibe {
        items.push(metric("Vibe 예산 남음", remaining, "%", reset)?);
    }
    report(items)
}

pub(super) fn deepseek(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    if root.get("is_available").and_then(Value::as_bool).is_none() {
        return Err(Failure::InvalidResponse);
    }
    let infos = root
        .get("balance_infos")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if infos.is_empty() {
        return Err(Failure::Unavailable);
    }
    let mut parsed = Vec::new();
    for info in infos {
        let entry = info.as_object().ok_or(Failure::InvalidResponse)?;
        let currency = entry
            .get("currency")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        let unit: &'static str = match currency {
            "USD" => "USD",
            "CNY" => "CNY",
            _ => return Err(Failure::InvalidResponse),
        };
        let total = nonnegative(num(entry
            .get("total_balance")
            .ok_or(Failure::InvalidResponse)?)?)?;
        let granted = nonnegative(num(entry
            .get("granted_balance")
            .ok_or(Failure::InvalidResponse)?)?)?;
        let topped = nonnegative(num(entry
            .get("topped_up_balance")
            .ok_or(Failure::InvalidResponse)?)?)?;
        parsed.push((unit, total, granted, topped));
    }
    let selected = parsed
        .iter()
        .find(|entry| entry.0 == "USD" && entry.1 > 0.0)
        .or_else(|| parsed.iter().find(|entry| entry.1 > 0.0))
        .or_else(|| parsed.iter().find(|entry| entry.0 == "USD"))
        .or_else(|| parsed.first())
        .ok_or(Failure::InvalidResponse)?;
    report(vec![
        metric("잔액", selected.1, selected.0, None)?,
        metric("충전 잔액", selected.3, selected.0, None)?,
        metric("지원금 잔액", selected.2, selected.0, None)?,
    ])
}

pub(super) fn deepinfra(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let stripe = required_number(root, "stripe_balance")?;
    let recent = nonnegative(required_number(root, "recent")?)?;
    let limit = match root.get("limit") {
        None => return Err(Failure::InvalidResponse),
        Some(Value::Null) => None,
        Some(raw) => {
            let value = num(raw)?;
            if !value.is_finite() {
                return Err(Failure::InvalidResponse);
            }
            Some(value)
        }
    };
    match root.get("suspended") {
        None | Some(Value::Null | Value::Bool(_)) => {}
        Some(_) => return Err(Failure::InvalidResponse),
    }
    match root.get("suspend_reason") {
        None | Some(Value::Null | Value::String(_)) => {}
        Some(_) => return Err(Failure::InvalidResponse),
    }
    let owed = stripe + recent;
    if !owed.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    let available = (-owed).max(0.0);
    let mut items = vec![metric("가용 잔액", available, "USD", None)?];
    if owed > 0.0 {
        items.push(metric("미결제 금액", owed, "USD", None)?);
    }
    items.push(metric("최근 사용액", recent, "USD", None)?);
    if let Some(limit) = limit.filter(|limit| *limit > 0.0) {
        items.push(metric("지출 한도", limit, "USD", None)?);
    }
    report(items)
}

pub(super) fn venice(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    if data
        .get("accessPermitted")
        .and_then(Value::as_bool)
        .is_none()
    {
        return Err(Failure::InvalidResponse);
    }
    let balances = data
        .get("balances")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let usd = optional_number(balances, "USD")?;
    let diem = optional_number(balances, "DIEM")?
        .map(nonnegative)
        .transpose()?;
    let bundled = optional_number(balances, "BUNDLED_CREDITS")?
        .map(nonnegative)
        .transpose()?;
    if usd.is_none() && diem.is_none() && bundled.is_none() {
        return Err(Failure::InvalidResponse);
    }
    match data.get("nextEpochBegins") {
        None | Some(Value::Null) => {}
        Some(Value::String(text)) if parse_timestamp(text).is_some() => {}
        Some(_) => return Err(Failure::InvalidResponse),
    }
    let mut items = Vec::new();
    if let Some(usd) = usd {
        items.push(metric("USD 잔액", usd, "USD", None)?);
    }
    if let Some(diem) = diem {
        items.push(metric("DIEM 잔액", diem, "DIEM", None)?);
    }
    if let Some(bundled) = bundled {
        items.push(metric("번들 크레딧", bundled, "USD", None)?);
    }
    report(items)
}
