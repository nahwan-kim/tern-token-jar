use super::{Failure, MAX_SAFE_INTEGER, Value, num};
use serde_json::Map;

pub(super) fn rows<'a>(value: &'a Value, field: &str) -> Result<&'a [Value], Failure> {
    let data = value
        .get(field)
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if data.is_empty() {
        return Err(Failure::Unavailable);
    }
    Ok(data)
}

pub(super) fn quantity(row: &Value, field: &str) -> Result<f64, Failure> {
    let n = num(row.get(field).ok_or(Failure::InvalidResponse)?)?;
    if n < 0.0 {
        return Err(Failure::InvalidResponse);
    }
    Ok(n)
}

pub(super) fn integer(value: &Value) -> Result<i64, Failure> {
    if let Some(number) = value.as_i64() {
        return Ok(number);
    }
    value
        .as_str()
        .ok_or(Failure::InvalidResponse)?
        .trim()
        .parse::<i64>()
        .map_err(|_| Failure::InvalidResponse)
}

pub(super) fn json_integer(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        _ => None,
    }
}

pub(super) fn integer_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number
            .as_f64()
            .filter(|number| number.is_finite() && number.fract() == 0.0),
        _ => None,
    }
}

pub(super) fn percent_remaining(used_percent: f64) -> f64 {
    (100.0 - used_percent).clamp(0.0, 100.0)
}

pub(super) fn safe_integer(value: f64) -> Result<f64, Failure> {
    if value.is_finite() && value.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(&value) {
        Ok(value)
    } else {
        Err(Failure::InvalidResponse)
    }
}

pub(super) fn object(value: &Value) -> Result<&Map<String, Value>, Failure> {
    value.as_object().ok_or(Failure::InvalidResponse)
}

pub(super) fn optional_number(map: &Map<String, Value>, key: &str) -> Result<Option<f64>, Failure> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => num(raw).map(Some),
    }
}

pub(super) fn required_number(map: &Map<String, Value>, key: &str) -> Result<f64, Failure> {
    optional_number(map, key)?.ok_or(Failure::InvalidResponse)
}

pub(super) fn nonnegative(value: f64) -> Result<f64, Failure> {
    if value.is_finite() && value >= 0.0 {
        Ok(value)
    } else {
        Err(Failure::InvalidResponse)
    }
}

pub(super) fn nonneg_field(map: &Map<String, Value>, key: &str) -> Result<f64, Failure> {
    nonnegative(required_number(map, key)?)
}

pub(super) fn optional_nonneg(map: &Map<String, Value>, key: &str) -> Result<Option<f64>, Failure> {
    optional_number(map, key)?.map(nonnegative).transpose()
}

pub(super) fn strict_number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|value| value.is_finite()),
        _ => None,
    }
}

pub(super) fn nonneg_number(value: &Value) -> Result<f64, Failure> {
    strict_number(value)
        .filter(|value| *value >= 0.0)
        .ok_or(Failure::InvalidResponse)
}

pub(super) fn nonneg_count(value: &Value) -> Result<f64, Failure> {
    let number = strict_number(value).ok_or(Failure::InvalidResponse)?;
    if number < 0.0 || number > MAX_SAFE_INTEGER || number.fract() != 0.0 {
        return Err(Failure::InvalidResponse);
    }
    Ok(number)
}

pub(super) fn optional_count(value: Option<&Value>) -> Result<Option<f64>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => nonneg_count(raw).map(Some),
    }
}

fn decimal_parts_valid(text: &str) -> bool {
    let mut dot = false;
    let mut before = 0_usize;
    let mut after = 0_usize;
    for byte in text.bytes() {
        if byte == b'.' && !dot {
            dot = true;
        } else if byte.is_ascii_digit() {
            if dot {
                after += 1;
            } else {
                before += 1;
            }
        } else {
            return false;
        }
    }
    before > 0 && (!dot || after > 0)
}

pub(super) fn decimal_string(value: &Value, signed: bool) -> Result<f64, Failure> {
    let text = value.as_str().ok_or(Failure::InvalidResponse)?;
    let body = match text.strip_prefix('-') {
        Some(rest) if signed => rest,
        Some(_) => return Err(Failure::InvalidResponse),
        None => text,
    };
    if !decimal_parts_valid(body) {
        return Err(Failure::InvalidResponse);
    }
    let amount = num(value)?;
    if !amount.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    Ok(amount)
}

pub(super) fn bool_field(object: &Map<String, Value>, key: &str) -> Result<bool, Failure> {
    object
        .get(key)
        .and_then(Value::as_bool)
        .ok_or(Failure::InvalidResponse)
}

pub(super) fn safe_nonneg_integer(value: &Value) -> Option<f64> {
    let number = strict_number(value)?;
    ((0.0..=MAX_SAFE_INTEGER).contains(&number) && number.fract() == 0.0).then_some(number)
}

pub(super) fn micros(value: Option<&Value>, signed: bool) -> Result<f64, Failure> {
    let raw = value.ok_or(Failure::InvalidResponse)?;
    let number = strict_number(raw).ok_or(Failure::InvalidResponse)?;
    if number.fract() != 0.0 || number.abs() > MAX_SAFE_INTEGER || (!signed && number < 0.0) {
        return Err(Failure::InvalidResponse);
    }
    Ok(number / 1_000_000.0)
}
