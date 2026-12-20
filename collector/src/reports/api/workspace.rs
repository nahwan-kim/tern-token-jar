use super::{
    Failure, Value, fields::bool_field, fields::nonneg_number, fields::safe_nonneg_integer,
    fields::strict_number, metric, num, report,
};

pub(super) fn sailresearch(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    if object.get("object").and_then(Value::as_str) != Some("usage.summary") {
        return Err(Failure::InvalidResponse);
    }
    if !bool_field(object, "available")? {
        return Err(Failure::Unavailable);
    }
    if !bool_field(object, "has_metronome_customer")? {
        return Err(Failure::Unavailable);
    }
    let balance_unavailable = bool_field(object, "balance_unavailable")?;
    let spend_raw = object.get("period_spend").ok_or(Failure::InvalidResponse)?;
    let spend = strict_number(spend_raw).ok_or(Failure::InvalidResponse)? / 100.0;
    if spend < 0.0 {
        return Err(Failure::InvalidResponse);
    }
    let label = match object.get("effective_range").and_then(Value::as_str) {
        Some("1h") => "최근 1시간 지출",
        Some("6h") => "최근 6시간 지출",
        Some("24h") => "최근 24시간 지출",
        Some("7d") => "최근 7일 지출",
        Some("30d") => "최근 30일 지출",
        Some("period") => "청구 기간 지출",
        _ => return Err(Failure::InvalidResponse),
    };
    let mut items = Vec::new();
    if !balance_unavailable {
        let balance = object
            .get("balance")
            .and_then(strict_number)
            .ok_or(Failure::InvalidResponse)?
            / 100.0;
        items.push(metric("신용 잔액", balance, "USD", None)?);
    }
    items.push(metric(label, spend, "USD", None)?);
    report(items)
}

pub(super) fn sofya(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let mut balances = Vec::new();
    for (key, label) in [
        ("credits", "사용 가능 크레딧"),
        ("plan_credits", "플랜 크레딧"),
        ("purchased_credits", "구매 크레딧"),
    ] {
        match object.get(key) {
            None | Some(Value::Null) => {}
            Some(raw) => balances.push((label, nonneg_number(raw)?)),
        }
    }
    if balances.is_empty() {
        return Err(Failure::InvalidResponse);
    }
    let reset = match object.get("credits_reset_at") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(timestamp(raw.as_str().ok_or(Failure::InvalidResponse)?)?),
    };
    let mut items = Vec::new();
    for (index, (label, amount)) in balances.into_iter().enumerate() {
        items.push(metric(
            label,
            amount,
            "크레딧",
            if index == 0 { reset } else { None },
        )?);
    }
    report(items)
}

pub(super) fn fal(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let credits = object
        .get("credits")
        .and_then(Value::as_object)
        .ok_or(Failure::Unavailable)?;
    if credits.get("currency").and_then(Value::as_str) != Some("USD") {
        return Err(Failure::InvalidResponse);
    }
    let raw = credits
        .get("current_balance")
        .ok_or(Failure::InvalidResponse)?;
    let balance = num(raw)?;
    if !balance.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("크레딧 잔액", balance, "USD", None)?])
}

pub(super) fn flora(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    if object.get("currency").and_then(Value::as_str) != Some("USD") {
        return Err(Failure::InvalidResponse);
    }
    let available = nonneg_number(
        object
            .get("available_cost")
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let mut items = vec![metric("사용 가능", available, "USD", None)?];
    if let Some(limit) = object
        .get("member_limit")
        .filter(|_| object.get("balance_scope").and_then(Value::as_str) == Some("caller"))
        .and_then(|limit| limit.get("limit_cost"))
        .filter(|v| !v.is_null())
    {
        items.push(metric("구성원 한도", nonneg_number(limit)?, "USD", None)?);
    }
    if let Some(spend) = object
        .get("spend")
        .filter(|v| v.get("status").and_then(Value::as_str) == Some("available"))
    {
        let total = nonneg_number(spend.get("total_cost").ok_or(Failure::InvalidResponse)?)?;
        items.push(metric("이번 달 지출", total, "USD", None)?);
        if let Some(runs) = spend.get("classified_runs").and_then(safe_nonneg_integer) {
            items.push(metric("이번 달 실행", runs, "건", None)?);
        }
    }
    report(items)
}

pub(super) fn munito(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let periods = object
        .get("periods")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let mut day = None;
    let mut month = None;
    for raw in periods {
        let entry = raw.as_object().ok_or(Failure::InvalidResponse)?;
        let kind = match entry.get("period").and_then(Value::as_str) {
            Some(text) if text.trim() == "day" => "day",
            Some(text) if text.trim() == "month" => "month",
            _ => continue,
        };
        if let Some(stopped) = entry.get("stopped_until").filter(|v| !v.is_null()) {
            let text = stopped.as_str().ok_or(Failure::InvalidResponse)?;
            if !text.trim().is_empty() {
                timestamp(text.trim())?;
            }
        }
        let spent = num(entry.get("spent_usd").ok_or(Failure::InvalidResponse)?)?;
        if spent < 0.0 {
            return Err(Failure::InvalidResponse);
        }
        let optional = |key: &str| -> Result<Option<f64>, Failure> {
            match entry.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(raw) => {
                    let amount = num(raw)?;
                    if amount < 0.0 {
                        return Err(Failure::InvalidResponse);
                    }
                    Ok(Some(amount))
                }
            }
        };
        let limit = optional("limit_usd")?;
        optional("organization_limit_usd")?;
        optional("account_limit_usd")?;
        if kind == "day" && day.is_none() {
            day = Some((spent, limit));
        } else if kind == "month" && month.is_none() {
            month = Some((spent, limit));
        }
    }
    let mut items = Vec::new();
    if let Some((spent, limit)) = day {
        items.push(metric("오늘 지출", spent, "USD", None)?);
        if let Some(limit) = limit.filter(|limit| *limit > 0.0) {
            items.push(metric("오늘 한도", limit, "USD", None)?);
        }
    }
    if let Some((spent, limit)) = month {
        items.push(metric("이번 달 지출", spent, "USD", None)?);
        if let Some(limit) = limit.filter(|limit| *limit > 0.0) {
            items.push(metric("이번 달 한도", limit, "USD", None)?);
        }
    }
    report(items)
}
fn timestamp(text: &str) -> Result<i64, Failure> {
    chrono::DateTime::parse_from_rfc3339(text)
        .map(|date| date.timestamp())
        .map_err(|_| Failure::InvalidResponse)
}
