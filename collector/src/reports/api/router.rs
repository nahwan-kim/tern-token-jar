use super::{
    Failure, MAX_RESET, Value, fields::integer_f64, fields::json_integer, fields::nonneg_number,
    fields::nonnegative, fields::object, fields::percent_remaining, fields::strict_number, metric,
    report,
};
use serde_json::Map;

fn openrouter_optional_number(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<f64>, Failure> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => strict_number(raw).map(Some).ok_or(Failure::InvalidResponse),
    }
}

pub(super) fn openrouter_key(value: &Value) -> Result<Value, Failure> {
    let data = object(value.get("data").ok_or(Failure::InvalidResponse)?)?;
    let read = |key: &str| openrouter_optional_number(data, key);
    let limit = read("limit")?.map(nonnegative).transpose()?;
    let left = read("limit_remaining")?;
    let period = match data.get("limit_reset").and_then(Value::as_str) {
        Some("daily") => "일일 한도",
        Some("weekly") => "주간 한도",
        Some("monthly") => "월간 한도",
        _ => "키 한도",
    };
    let mut items = Vec::new();
    if let Some(left) = left {
        if let Some(limit) = limit.filter(|n| *n > 0.0) {
            items.push(metric(
                "한도 남음",
                super::super::percent(left.clamp(0.0, limit), limit)?,
                "%",
                None,
            )?);
        }
        items.push(metric("남은 한도", left, "USD", None)?);
    }
    if let Some(limit) = limit {
        items.push(metric(period, limit, "USD", None)?);
    }
    for (key, label) in [
        ("usage_monthly", "이번 달 사용"),
        ("usage_daily", "오늘 사용"),
        ("usage_weekly", "이번 주 사용"),
        ("usage", "누적 사용"),
    ] {
        if let Some(amount) = read(key)? {
            items.push(metric(label, nonnegative(amount)?, "USD", None)?);
        }
    }
    report(items)
}
pub(super) fn openrouter_credits(value: &Value) -> Result<Value, Failure> {
    let data = value
        .as_object()
        .and_then(|root| root.get("data"))
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let total = nonneg_number(data.get("total_credits").ok_or(Failure::InvalidResponse)?)?;
    let used = nonneg_number(data.get("total_usage").ok_or(Failure::InvalidResponse)?)?;
    report(vec![
        metric("잔액", total - used, "USD", None)?,
        metric("사용액", used, "USD", None)?,
        metric("총 크레딧", total, "USD", None)?,
    ])
}
pub(super) fn moonshot(value: &Value, currency: &'static str) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let code = root
        .get("code")
        .and_then(json_integer)
        .ok_or(Failure::InvalidResponse)?;
    if root.get("scode").and_then(Value::as_str).is_none() {
        return Err(Failure::InvalidResponse);
    }
    let status = root
        .get("status")
        .and_then(Value::as_bool)
        .ok_or(Failure::InvalidResponse)?;
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let number = |key: &str| -> Result<f64, Failure> {
        data.get(key)
            .and_then(strict_number)
            .ok_or(Failure::InvalidResponse)
    };
    let available = number("available_balance")?;
    let cash = number("cash_balance")?;
    let voucher = number("voucher_balance")?;
    if code != 0 || !status {
        return Err(Failure::InvalidResponse);
    }
    report(vec![
        metric("사용 가능 잔액", available, currency, None)?,
        metric("현금 잔액", cash, currency, None)?,
        metric("바우처 잔액", voucher, currency, None)?,
    ])
}
pub(super) fn elevenlabs(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let required = |key: &str| -> Result<f64, Failure> {
        root.get(key)
            .and_then(integer_f64)
            .ok_or(Failure::InvalidResponse)
    };
    let optional = |key: &str| -> Result<Option<f64>, Failure> {
        match root.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(raw) => integer_f64(raw).map(Some).ok_or(Failure::InvalidResponse),
        }
    };
    let character_count = required("character_count")?;
    let character_limit = required("character_limit")?;
    if character_count < 0.0 || character_limit < 0.0 {
        return Err(Failure::InvalidResponse);
    }
    let voice_used = optional("voice_slots_used")?;
    let voice_limit = optional("voice_limit")?;
    let pro_used = optional("professional_voice_slots_used")?;
    let pro_limit = optional("professional_voice_limit")?;
    let reset_raw = match root.get("next_character_count_reset_unix") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(json_integer(raw).ok_or(Failure::InvalidResponse)?),
    };
    for key in ["tier", "status"] {
        match root.get(key) {
            None | Some(Value::Null | Value::String(_)) => (),
            Some(_) => return Err(Failure::InvalidResponse),
        }
    }
    if let Some(overage) = root.get("current_overage").filter(|value| !value.is_null()) {
        let object = overage.as_object().ok_or(Failure::InvalidResponse)?;
        for key in ["amount", "currency"] {
            match object.get(key) {
                None | Some(Value::Null | Value::String(_)) => (),
                Some(_) => return Err(Failure::InvalidResponse),
            }
        }
    }
    if voice_used.is_some_and(|value| value < 0.0)
        || voice_limit.is_some_and(|value| value < 0.0)
        || pro_used.is_some_and(|value| value < 0.0)
        || pro_limit.is_some_and(|value| value < 0.0)
    {
        return Err(Failure::InvalidResponse);
    }
    let reset = reset_raw.filter(|value| (1..=MAX_RESET).contains(value));
    let remaining = if character_limit > 0.0 {
        percent_remaining((character_count / character_limit * 100.0).clamp(0.0, 100.0))
    } else {
        return report(vec![metric("사용 문자", character_count, "글자", reset)?]);
    };
    let mut items = vec![
        metric("문자 남음", remaining, "%", reset)?,
        metric("문자 한도", character_limit, "글자", None)?,
    ];
    if let Some((used, limit)) = voice_used
        .zip(voice_limit)
        .filter(|(_, limit)| *limit > 0.0)
    {
        let remaining = percent_remaining((used / limit * 100.0).clamp(0.0, 100.0));
        items.push(metric("음성 슬롯 남음", remaining, "%", None)?);
    }
    if let Some((used, limit)) = pro_used.zip(pro_limit).filter(|(_, limit)| *limit > 0.0) {
        let remaining = percent_remaining((used / limit * 100.0).clamp(0.0, 100.0));
        items.push(metric("전문 음성 남음", remaining, "%", None)?);
    }
    report(items)
}
