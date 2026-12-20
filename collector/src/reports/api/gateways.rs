use super::{
    Failure, Value, dates::reset_field, fields::micros, fields::nonneg_count, fields::nonneg_field,
    fields::nonnegative, fields::object, fields::optional_nonneg, fields::optional_number,
    fields::required_number, metric, num, report,
};
use serde_json::Map;

pub(super) fn chutes(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    match root.get("subscription").and_then(Value::as_bool) {
        Some(true) => (),
        Some(false) => return Err(Failure::Unavailable),
        None => return Err(Failure::InvalidResponse),
    }
    let mut items = Vec::new();
    for (key, label) in [("four_hour", "4시간 남음"), ("monthly", "월간 남음")] {
        let window = object(root.get(key).ok_or(Failure::InvalidResponse)?)?;
        if key == "monthly" && window.get("uncapped") == Some(&Value::Bool(true)) {
            continue;
        }
        let left = nonneg_field(window, "remaining")?;
        let cap = nonneg_field(window, "cap")?;
        items.push(metric(
            label,
            super::super::percent(left, cap)?,
            "%",
            reset_field(window, "reset_at")?,
        )?);
    }
    report(items)
}

pub(super) fn chutesquotas(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    if root.get("quota").and_then(Value::as_str) == Some("unlimited") {
        return Err(Failure::Unavailable);
    }
    let cap = nonneg_field(root, "quota")?;
    let used = nonneg_field(root, "used")?;
    report(vec![metric(
        "선택한 Chute 잔여",
        super::super::percent((cap - used).max(0.0), cap)?,
        "%",
        None,
    )?])
}

pub(super) fn neuralwatt(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let mut items = Vec::new();
    if let Some(sub) = root.get("subscription").filter(|v| !v.is_null()) {
        let sub = object(sub)?;
        if let Some(left) = optional_nonneg(sub, "kwh_remaining")? {
            items.push(metric(
                "구독 전력 잔여",
                left,
                "kWh",
                reset_field(sub, "current_period_end")?,
            )?);
        }
    }
    if let Some(balance) = value.pointer("/balance/credits_remaining_usd") {
        items.push(metric("선불 잔액", num(balance)?, "USD", None)?);
    }
    if let Some(allowance) = value
        .pointer("/key/allowance/remaining_usd")
        .filter(|v| !v.is_null())
    {
        items.push(metric("키 할당 잔액", num(allowance)?, "USD", None)?);
    }
    if let Some(cost) = value.pointer("/usage/current_month/cost_usd") {
        items.push(metric(
            "이번 달 사용액",
            nonnegative(num(cost)?)?,
            "USD",
            None,
        )?);
    }
    report(items)
}

fn monthly_reset(value: Option<&Value>) -> Option<i64> {
    let month = value?.as_str()?.rsplit('/').next()?;
    let date = chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").ok()?;
    Some(
        date.checked_add_months(chrono::Months::new(1))?
            .and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .timestamp(),
    )
}
pub(super) fn clawrouter(value: &Value) -> Result<Value, Failure> {
    let mut items = Vec::new();
    if let Some(budget) = object(value)?.get("budget").filter(|v| !v.is_null()) {
        if budget
            .get("configured")
            .and_then(Value::as_bool)
            .ok_or(Failure::InvalidResponse)?
        {
            let limit = micros(budget.get("limitMicros"), false)?;
            let spent = micros(budget.get("spentMicros"), false)?;
            let left = if let Some(v) = budget.get("remainingMicros").filter(|v| !v.is_null()) {
                micros(Some(v), true)?
            } else {
                limit - spent
            };
            items.push(metric(
                "월간 예산 잔여",
                left,
                "USD",
                monthly_reset(budget.get("windowKey")),
            )?);
            items.push(metric("월간 한도", limit, "USD", None)?);
            items.push(metric("월간 지출", spent, "USD", None)?);
        }
    }
    if let Some(summary) = value.pointer("/usage/summary") {
        if let Some(cost) = summary.get("actualCostMicros") {
            items.push(metric(
                "이번 달 실제 비용",
                micros(Some(cost), false)?,
                "USD",
                None,
            )?);
        }
        for (key, label, unit) in [
            ("requestCount", "요청 수", "건"),
            ("totalTokens", "토큰 수", "토큰"),
        ] {
            if let Some(n) = summary.get(key) {
                items.push(metric(label, nonneg_count(n)?, unit, None)?);
            }
        }
    }
    report(items)
}
fn envelope_data(value: &Value) -> Result<&Map<String, Value>, Failure> {
    let root = object(value)?;
    if root.get("success").and_then(Value::as_bool) != Some(true) {
        return Err(Failure::InvalidResponse);
    }
    root.get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)
}

fn zenmux_window(data: &Map<String, Value>, key: &str) -> Result<(f64, Option<i64>), Failure> {
    let quota = data
        .get(key)
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    for field in [
        "usage_percentage",
        "max_flows",
        "used_flows",
        "remaining_flows",
    ] {
        let value = required_number(quota, field)?;
        if !value.is_finite() {
            return Err(Failure::InvalidResponse);
        }
    }
    let used = required_number(quota, "usage_percentage")?;
    let remaining = super::super::percent(1.0 - used, 1.0)?;
    let reset = reset_field(quota, "resets_at")?;
    Ok((remaining, reset))
}

pub(super) fn zenmux(value: &Value) -> Result<Value, Failure> {
    let data = envelope_data(value)?;
    let plan = data
        .get("plan")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    if plan.get("tier").and_then(Value::as_str).is_none() {
        return Err(Failure::InvalidResponse);
    }
    if data.get("account_status").and_then(Value::as_str).is_none() {
        return Err(Failure::InvalidResponse);
    }
    let (five, five_reset) = zenmux_window(data, "quota_5_hour")?;
    let (seven, seven_reset) = zenmux_window(data, "quota_7_day")?;
    report(vec![
        metric("5시간 남음", five, "%", five_reset)?,
        metric("7일 남음", seven, "%", seven_reset)?,
    ])
}

pub(super) fn zenmuxpayg(value: &Value) -> Result<Value, Failure> {
    let data = envelope_data(value)?;
    let currency = data
        .get("currency")
        .and_then(Value::as_str)
        .ok_or(Failure::InvalidResponse)?;
    if !currency.trim().eq_ignore_ascii_case("usd") {
        return Err(Failure::InvalidResponse);
    }
    let total = required_number(data, "total_credits")?;
    if !total.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    for field in ["top_up_credits", "bonus_credits"] {
        if let Some(value) = optional_number(data, field)? {
            if !value.is_finite() {
                return Err(Failure::InvalidResponse);
            }
        }
    }
    report(vec![metric("PAYG 잔액", total, "USD", None)?])
}

pub(super) fn aiand(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let balance_raw = root.get("balance").ok_or(Failure::InvalidResponse)?;
    if !balance_raw.is_string() && !balance_raw.is_number() {
        return Err(Failure::InvalidResponse);
    }
    let balance = num(balance_raw)?;
    if !balance.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    let currency = root
        .get("currency")
        .and_then(Value::as_str)
        .ok_or(Failure::InvalidResponse)?
        .trim()
        .to_ascii_uppercase();
    let unit = match currency.as_str() {
        "USD" => "USD",
        "JPY" => "JPY",
        _ => return Err(Failure::InvalidResponse),
    };
    report(vec![metric("선불 잔액", balance, unit, None)?])
}
