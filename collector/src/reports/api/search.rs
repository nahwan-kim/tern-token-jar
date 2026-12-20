use super::{
    Failure, MAX_RESET, Value, dates::date_seconds, dates::reset_field, fields::nonneg_count,
    fields::nonneg_number, fields::object, fields::optional_count, fields::quantity,
    fields::strict_number, metric, num, report,
};

fn next_utc_midnight() -> Result<i64, Failure> {
    let today = chrono::Utc::now().date_naive();
    let tomorrow = today.succ_opt().ok_or(Failure::InvalidResponse)?;
    let midnight = tomorrow
        .and_hms_opt(0, 0, 0)
        .ok_or(Failure::InvalidResponse)?;
    let seconds = midnight.and_utc().timestamp();
    if !(1..=MAX_RESET).contains(&seconds) {
        return Err(Failure::InvalidResponse);
    }
    Ok(seconds)
}

pub(super) fn xkiro(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root.get("object").and_then(Value::as_str) != Some("usage") {
        return Err(Failure::InvalidResponse);
    }
    let mut items = Vec::new();
    if let Some(windows) = root.get("windows") {
        for w in windows.as_array().ok_or(Failure::InvalidResponse)? {
            let label = match w.get("window_sec").and_then(Value::as_i64) {
                Some(18000) => "5시간 남음",
                Some(604_800) => "주간 남음",
                Some(2_592_000) => "30일 남음",
                _ => "구독 잔여",
            };
            let used = quantity(w, "used_pct")?;
            items.push(metric(
                label,
                (100.0 - used).max(0.0),
                "%",
                reset_field(object(w)?, "resets_at")?,
            )?);
        }
    }
    if let Some(amount) = value.pointer("/wallet/available_usd") {
        items.push(metric("가용 잔액", num(amount)?, "USD", None)?);
    }
    let free = root
        .get("free_tokens")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let used = optional_count(free.get("used_today"))?;
    let limit = optional_count(free.get("limit_per_day"))?;
    let remaining = optional_count(free.get("remaining"))?;
    if used.is_none() && limit.is_none() && remaining.is_none() {
        return Err(Failure::InvalidResponse);
    }
    let reset = next_utc_midnight()?;
    if let Some(remaining) = remaining {
        items.push(metric("남은 무료 토큰", remaining, "토큰", Some(reset))?);
    }
    if let Some(limit) = limit {
        items.push(metric("일일 무료 한도", limit, "토큰", Some(reset))?);
    }
    if let Some(used) = used {
        items.push(metric("오늘 사용한 무료 토큰", used, "토큰", Some(reset))?);
    }
    report(items)
}

pub(super) fn tavily(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let account = root
        .get("account")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let key = root
        .get("key")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let plan_usage = nonneg_count(account.get("plan_usage").ok_or(Failure::InvalidResponse)?)?;
    let plan_limit = nonneg_count(account.get("plan_limit").ok_or(Failure::InvalidResponse)?)?;
    let key_usage = nonneg_count(key.get("usage").ok_or(Failure::InvalidResponse)?)?;
    let key_limit = match key.get("limit") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(nonneg_count(raw)?),
    };
    if let Some(plan) = account.get("current_plan").filter(|value| !value.is_null()) {
        let text = plan.as_str().ok_or(Failure::InvalidResponse)?.trim();
        if text.is_empty() || text.len() > 120 {
            return Err(Failure::InvalidResponse);
        }
    }
    let paygo_present = ["paygo_usage", "paygo_limit"]
        .iter()
        .any(|key| account.get(*key).is_some_and(|v| !v.is_null()));
    let paygo = if paygo_present {
        let usage = nonneg_count(account.get("paygo_usage").ok_or(Failure::InvalidResponse)?)?;
        let limit = match account.get("paygo_limit") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(nonneg_count(raw)?),
        };
        Some((usage, limit))
    } else {
        None
    };
    let mut items = Vec::new();
    items.push(metric(
        "플랜 잔여",
        (plan_limit - plan_usage).max(0.0),
        "크레딧",
        None,
    )?);
    items.push(metric("플랜 한도", plan_limit, "크레딧", None)?);
    items.push(metric("플랜 사용", plan_usage, "크레딧", None)?);
    if let Some(limit) = key_limit {
        items.push(metric(
            "API 키 잔여",
            (limit - key_usage).max(0.0),
            "크레딧",
            None,
        )?);
        items.push(metric("API 키 한도", limit, "크레딧", None)?);
    }
    items.push(metric("API 키 사용", key_usage, "크레딧", None)?);
    if let Some((usage, limit)) = paygo {
        if let Some(limit) = limit {
            items.push(metric(
                "종량제 잔여",
                (limit - usage).max(0.0),
                "크레딧",
                None,
            )?);
            items.push(metric("종량제 한도", limit, "크레딧", None)?);
        }
        items.push(metric("종량제 사용", usage, "크레딧", None)?);
    }
    report(items)
}

pub(super) fn linkup(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let balance = strict_number(object.get("balance").ok_or(Failure::InvalidResponse)?)
        .ok_or(Failure::InvalidResponse)?;
    report(vec![metric("크레딧 잔액", balance, "USD", None)?])
}

pub(super) fn exa(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let cost = nonneg_number(
        object
            .get("total_cost_usd")
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let period = object
        .get("period")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let start = date_seconds(
        period
            .get("start")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let end = date_seconds(
        period
            .get("end")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?,
    )?;
    if end <= start {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("이번 달 API 키 지출", cost, "USD", None)?])
}
