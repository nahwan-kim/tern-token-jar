use super::{
    Failure, Value, fields::micros, fields::nonneg_number, fields::safe_nonneg_integer, metric,
    num, report,
};

pub(super) fn siliconflow(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let code = root
        .get("code")
        .and_then(Value::as_i64)
        .ok_or(Failure::InvalidResponse)?;
    if code == 20092 {
        return Err(Failure::Unavailable);
    }
    if code == 30014 {
        return Err(Failure::ApiDenied);
    }
    if code != 20000 || root.get("status") != Some(&Value::Bool(true)) {
        return Err(Failure::InvalidResponse);
    }
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let total = num(data.get("totalBalance").ok_or(Failure::InvalidResponse)?)?;
    if !total.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    let mut items = vec![metric("잔액", total, "USD", None)?];
    for (key, label) in [("chargeBalance", "구매 잔액"), ("balance", "보너스 잔액")] {
        match data.get(key) {
            None | Some(Value::Null) => {}
            Some(raw) => {
                let amount = num(raw)?;
                if !amount.is_finite() {
                    return Err(Failure::InvalidResponse);
                }
                items.push(metric(label, amount, "USD", None)?);
            }
        }
    }
    if let Some(status) = data.get("status").filter(|v| !v.is_null()) {
        let text = status.as_str().ok_or(Failure::InvalidResponse)?;
        if text.is_empty()
            || text.len() > 32
            || !text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            return Err(Failure::InvalidResponse);
        }
    }
    report(items)
}

pub(super) fn tripo(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    if root.get("code").and_then(Value::as_i64) != Some(0) {
        return Err(Failure::InvalidResponse);
    }
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let balance = nonneg_number(data.get("balance").ok_or(Failure::InvalidResponse)?)?;
    let frozen = nonneg_number(data.get("frozen").ok_or(Failure::InvalidResponse)?)?;
    report(vec![
        metric("잔액", balance, "크레딧", None)?,
        metric("예약", frozen, "크레딧", None)?,
    ])
}

pub(super) fn trustedrouter(value: &Value) -> Result<Value, Failure> {
    let data = value
        .as_object()
        .and_then(|root| root.get("data"))
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let usage = micros(data.get("usage_microdollars"), false)?;
    let daily = micros(data.get("usage_daily_microdollars"), false)?;
    let weekly = micros(data.get("usage_weekly_microdollars"), false)?;
    let monthly = micros(data.get("usage_monthly_microdollars"), false)?;
    let optional = |key: &str| -> Result<Option<f64>, Failure> {
        match data.get(key) {
            None => Err(Failure::InvalidResponse),
            Some(Value::Null) => Ok(None),
            Some(raw) => Ok(Some(micros(Some(raw), false)?)),
        }
    };
    let limit = optional("limit_microdollars")?;
    let remaining = optional("limit_remaining_microdollars")?;
    if limit.is_some() != remaining.is_some() {
        return Err(Failure::InvalidResponse);
    }
    let mut items = Vec::new();
    if let (Some(limit), Some(remaining)) = (limit, remaining) {
        items.push(metric("남은 한도", remaining, "USD", None)?);
        items.push(metric("한도", limit, "USD", None)?);
    }
    items.push(metric("오늘 사용", daily, "USD", None)?);
    items.push(metric("이번 주 사용", weekly, "USD", None)?);
    items.push(metric("이번 달 사용", monthly, "USD", None)?);
    items.push(metric("누적 사용", usage, "USD", None)?);
    report(items)
}

pub(super) fn morse(value: &Value) -> Result<Value, Failure> {
    let key = value.as_object().ok_or(Failure::InvalidResponse)?;
    let balance = match key.get("account").and_then(Value::as_object) {
        Some(account) => match account.get("balance_micros") {
            None | Some(Value::Null) => None,
            Some(raw) => Some(micros(Some(raw), true)?),
        },
        None => None,
    };
    let key_limit = match key.get("spend_limit") {
        None | Some(Value::Null) => None,
        Some(raw) => {
            let limit_object = raw.as_object().ok_or(Failure::InvalidResponse)?;
            let limit = micros(limit_object.get("limit_micros"), false)?;
            let spent = micros(limit_object.get("spent_micros"), false)?;
            let remaining_object = key
                .get("spend_remaining")
                .and_then(Value::as_object)
                .ok_or(Failure::InvalidResponse)?;
            let remaining = micros(remaining_object.get("micros"), false)?;
            let resets = if limit_object.get("reset").and_then(Value::as_str) == Some("never") {
                None
            } else {
                limit_object
                    .get("resets_at")
                    .and_then(Value::as_str)
                    .and_then(|text| chrono::DateTime::parse_from_rfc3339(text).ok())
                    .map(|date| date.timestamp())
            };
            Some((limit, spent, remaining, resets))
        }
    };
    if balance.is_none() && key_limit.is_none() {
        return Err(Failure::InvalidResponse);
    }
    let mut items = Vec::new();
    if let Some(balance) = balance {
        items.push(metric("잔액", balance, "USD", None)?);
    }
    if let Some((limit, spent, remaining, resets)) = key_limit {
        items.push(metric("남은 한도", remaining, "USD", resets)?);
        items.push(metric("한도", limit, "USD", None)?);
        items.push(metric("사용액", spent, "USD", None)?);
    }
    report(items)
}

pub(super) fn meshy(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let balance = safe_nonneg_integer(object.get("balance").ok_or(Failure::InvalidResponse)?)
        .ok_or(Failure::InvalidResponse)?;
    report(vec![metric("잔액", balance, "크레딧", None)?])
}
