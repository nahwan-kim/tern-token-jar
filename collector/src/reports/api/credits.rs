use super::{
    Failure, Value, dates::date_seconds, dates::optional_timestamp, fields::decimal_string,
    fields::nonneg_number, metric, report,
};

pub(super) fn futureagi(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root.get("status").and_then(Value::as_bool) != Some(true) {
        return Err(Failure::InvalidResponse);
    }
    let data = root
        .get("result")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let start = date_seconds(
        data.get("billing_period_start")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let end = date_seconds(
        data.get("billing_period_end")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?,
    )?;
    if end <= start {
        return Err(Failure::InvalidResponse);
    }
    let dimensions = data
        .get("dimensions")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if dimensions.is_empty() || dimensions.len() > 16 {
        return Err(Failure::InvalidResponse);
    }
    let cost = nonneg_number(
        data.get("total_estimated_cost")
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let mut seen: Vec<&str> = Vec::with_capacity(dimensions.len());
    let mut ai = None;
    let mut gateway = None;
    for entry in dimensions {
        let meter = entry.as_object().ok_or(Failure::InvalidResponse)?;
        let key = meter
            .get("key")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        if seen.contains(&key) {
            return Err(Failure::InvalidResponse);
        }
        if !meter.get("display_name").is_some_and(Value::is_string)
            || !meter.get("display_unit").is_some_and(Value::is_string)
        {
            return Err(Failure::InvalidResponse);
        }
        seen.push(key);
        let used = nonneg_number(meter.get("current_usage").ok_or(Failure::InvalidResponse)?)?;
        let allowance = nonneg_number(
            meter
                .get("free_allowance")
                .ok_or(Failure::InvalidResponse)?,
        )?;
        if key == "ai_credits" {
            ai = Some((used, allowance));
        } else if key == "gateway_requests" {
            gateway = Some((used, allowance));
        }
    }
    let mut items = Vec::new();
    if let Some((used, allowance)) = ai {
        items.push(metric("AI 크레딧 사용", used, "크레딧", Some(end))?);
        items.push(metric(
            "AI 크레딧 무료 한도",
            allowance,
            "크레딧",
            Some(end),
        )?);
    }
    if let Some((used, allowance)) = gateway {
        items.push(metric("게이트웨이 요청 사용", used, "건", Some(end))?);
        items.push(metric(
            "게이트웨이 요청 무료 한도",
            allowance,
            "건",
            Some(end),
        )?);
    }
    items.push(metric("예상 사용 비용", cost, "USD", None)?);
    report(items)
}

pub(super) fn devpass(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let plan = data
        .get("devPlan")
        .and_then(Value::as_str)
        .ok_or(Failure::InvalidResponse)?;
    if !matches!(plan, "none" | "lite" | "pro" | "max") {
        return Err(Failure::InvalidResponse);
    }
    let usage = decimal_string(data.get("usage").ok_or(Failure::InvalidResponse)?, false)?;
    let key_limit = match data.get("limit") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(decimal_string(raw, false)?),
    };
    let mut items = Vec::new();
    if plan != "none" {
        let used = decimal_string(
            data.get("devPlanCreditsUsed")
                .ok_or(Failure::InvalidResponse)?,
            false,
        )?;
        let limit = decimal_string(
            data.get("devPlanCreditsLimit")
                .ok_or(Failure::InvalidResponse)?,
            false,
        )?;
        let remaining = decimal_string(
            data.get("devPlanCreditsRemaining")
                .ok_or(Failure::InvalidResponse)?,
            false,
        )?;
        let weekly_used = decimal_string(
            data.get("devPlanPremiumCreditsUsed")
                .ok_or(Failure::InvalidResponse)?,
            false,
        )?;
        let weekly_limit = decimal_string(
            data.get("devPlanPremiumWeeklyLimit")
                .ok_or(Failure::InvalidResponse)?,
            false,
        )?;
        let weekly_reset = optional_timestamp(data.get("devPlanPremiumWeekResetsAt"))?;
        let daily_used = match data.get("devPlanDailyCreditsUsed") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(decimal_string(raw, false)?),
        };
        let daily_limit = match data.get("devPlanDailyLimit") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(decimal_string(raw, false)?),
        };
        let daily_reset = optional_timestamp(data.get("devPlanDayResetsAt"))?;
        items.push(metric("사이클 잔여", remaining, "USD", None)?);
        items.push(metric("사이클 한도", limit, "USD", None)?);
        items.push(metric("사이클 사용", used, "USD", None)?);
        if let Some(daily_used) = daily_used {
            items.push(metric("일일 사용", daily_used, "USD", daily_reset)?);
        }
        if let Some(daily_limit) = daily_limit {
            items.push(metric("일일 한도", daily_limit, "USD", None)?);
        }
        items.push(metric(
            "프리미엄 주간 사용",
            weekly_used,
            "USD",
            weekly_reset,
        )?);
        items.push(metric("프리미엄 주간 한도", weekly_limit, "USD", None)?);
    }
    items.push(metric("키 누적 사용", usage, "USD", None)?);
    if let Some(limit) = key_limit {
        items.push(metric("키 한도", limit, "USD", None)?);
    }
    report(items)
}

pub(super) fn atlascloud(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    if object.get("object").and_then(Value::as_str) != Some("balance")
        || object.get("scope").and_then(Value::as_str) != Some("account")
    {
        return Err(Failure::InvalidResponse);
    }
    let available = object
        .get("available")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    if available.get("currency").and_then(Value::as_str) != Some("usd") {
        return Err(Failure::InvalidResponse);
    }
    let balance = decimal_string(
        available.get("value").ok_or(Failure::InvalidResponse)?,
        true,
    )?;
    report(vec![metric("사용 가능 잔액", balance, "USD", None)?])
}

pub(super) fn vercel(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let balance = decimal_string(object.get("balance").ok_or(Failure::InvalidResponse)?, true)?;
    let spent = decimal_string(
        object.get("total_used").ok_or(Failure::InvalidResponse)?,
        false,
    )?;
    let mut items = vec![
        metric("팀 크레딧 잔액", balance, "USD", None)?,
        metric("누적 사용", spent, "USD", None)?,
    ];
    if let Some(raw) = object.get("token_pass").filter(|value| !value.is_null()) {
        let pass = raw.as_object().ok_or(Failure::InvalidResponse)?;
        let pass_reset = optional_timestamp(pass.get("resets_at"))?;
        let pass_remaining = match pass.get("remaining") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(decimal_string(raw, false)?),
        };
        if let Some(remaining) = pass_remaining {
            items.push(metric("Token Pass 잔여", remaining, "USD", pass_reset)?);
        }
        if let Some(raw_window) = pass.get("window").filter(|value| !value.is_null()) {
            let window = raw_window.as_object().ok_or(Failure::InvalidResponse)?;
            let limit =
                decimal_string(window.get("limit").ok_or(Failure::InvalidResponse)?, false)?;
            let used = decimal_string(window.get("used").ok_or(Failure::InvalidResponse)?, false)?;
            let window_reset = optional_timestamp(window.get("resets_at"))?;
            items.push(metric("Token Pass 5시간 사용", used, "USD", window_reset)?);
            items.push(metric("Token Pass 5시간 한도", limit, "USD", None)?);
        }
    }
    report(items)
}
