use super::{Failure, Value, dates::millis_reset, fields::rows, metric, num, report};

fn percent_value(value: &Value) -> Result<f64, Failure> {
    match value {
        Value::Number(_) => num(value),
        Value::String(text) => {
            let text = text.trim();
            let text = text.strip_suffix('%').unwrap_or(text).trim();
            text.parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or(Failure::InvalidResponse)
        }
        _ => Err(Failure::InvalidResponse),
    }
}

pub(super) fn minimax(value: &Value) -> Result<Value, Failure> {
    if let Some(base) = value.get("base_resp") {
        match base.get("status_code").and_then(Value::as_i64) {
            Some(0) => (),
            Some(1003 | 1004 | 1016) => return Err(Failure::ApiDenied),
            Some(1002) => return Err(Failure::RateLimited),
            Some(_) => return Err(Failure::Unavailable),
            None => return Err(Failure::InvalidResponse),
        }
    }
    let models = value
        .get("model_remains")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let item = models
        .iter()
        .find(|x| x.get("model_name").and_then(Value::as_str) == Some("general"))
        .ok_or(Failure::Unavailable)?;
    let mut metrics = Vec::new();
    for (label, period, end) in [
        ("5시간 남음", "interval", "end_time"),
        ("주간 남음", "weekly", "weekly_end_time"),
    ] {
        let Some(status) = item.get(format!("current_{period}_status")) else {
            continue;
        };
        let remaining = match status.as_i64() {
            Some(3) => continue,
            Some(2) => 0.0,
            Some(1) => {
                let read = |k: &str| {
                    percent_value(
                        item.get(format!("current_{period}_{k}_percent"))
                            .ok_or(Failure::InvalidResponse)?,
                    )
                };
                let total = read("total")?;
                super::super::percent(total - read("used")?, total)?
            }
            _ => return Err(Failure::InvalidResponse),
        };
        metrics.push(metric(label, remaining, "%", millis_reset(item.get(end))?)?);
    }
    report(metrics)
}
pub(super) fn minimax_balance(value: &Value, currency: &'static str) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let actual_currency = root
        .get("currency")
        .and_then(Value::as_str)
        .ok_or(Failure::InvalidResponse)?;
    if !actual_currency.eq_ignore_ascii_case(currency) {
        return Err(Failure::InvalidResponse);
    }
    let balance = num(root
        .get("available_amount")
        .ok_or(Failure::InvalidResponse)?)?;
    if !balance.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    report(vec![metric("가용 잔액", balance, currency, None)?])
}

pub(super) fn minimax_cost(value: &Value, currency: &'static str) -> Result<Value, Failure> {
    if value
        .get("has_more")
        .and_then(Value::as_bool)
        .ok_or(Failure::InvalidResponse)?
    {
        return Err(Failure::Partial);
    }
    let [day] = rows(value, "data")? else {
        return Err(Failure::InvalidResponse);
    };
    let results = day
        .get("results")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if results.is_empty() {
        return Err(Failure::Unavailable);
    }
    let mut sum = 0.0;
    for row in results {
        if row.pointer("/amount/currency").and_then(Value::as_str) != Some(currency) {
            return Err(Failure::InvalidResponse);
        }
        sum += num(row
            .pointer("/amount/actual_amount")
            .ok_or(Failure::InvalidResponse)?)?;
    }
    report(vec![metric("어제 실결제 · UTC", sum, currency, None)?])
}
