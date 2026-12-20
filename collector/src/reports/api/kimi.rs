use super::{
    Failure, Value, dates::parse_timestamp, fields::json_integer, fields::percent_remaining,
    fields::strict_number, metric, report,
};

#[derive(Clone, Copy)]
struct KimiDetail {
    used: f64,
    limit: f64,

    reset: Option<i64>,
    count_window: i64,
}

fn kimi_count(value: &Value) -> Option<f64> {
    match value {
        Value::String(text) => {
            let text = text.trim();
            let digits = text.strip_prefix('-').unwrap_or(text);
            (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| text.parse::<f64>().ok())
                .flatten()
                .filter(|number| number.is_finite())
        }
        Value::Number(number) => number
            .as_f64()
            .filter(|number| number.is_finite() && number.fract() == 0.0),
        _ => None,
    }
}

fn kimi_detail(raw: &Value) -> Result<Option<KimiDetail>, Failure> {
    let object = raw.as_object().ok_or(Failure::InvalidResponse)?;
    let limit = object
        .get("limit")
        .and_then(kimi_count)
        .ok_or(Failure::InvalidResponse)?;
    if limit <= 0.0 || !limit.is_finite() {
        return Ok(None);
    }
    let used = object
        .get("used")
        .and_then(kimi_count)
        .filter(|used| *used >= 0.0);
    let remaining = object
        .get("remaining")
        .and_then(kimi_count)
        .filter(|remaining| *remaining >= 0.0 && *remaining <= limit);
    let mut reset = None;
    for key in ["resetTime", "resetAt", "reset_time", "reset_at"] {
        if let Some(value) = object.get(key) {
            if value.is_null() {
                continue;
            }
            reset = value.as_str().and_then(parse_timestamp);
            break;
        }
    }
    let used = used.or_else(|| remaining.map(|remaining| limit - remaining));
    let Some(used) = used else {
        return Ok(None);
    };
    Ok(Some(KimiDetail {
        used,
        limit,

        reset,
        count_window: 0,
    }))
}

fn kimi_pool(value: Option<&Value>) -> Result<Option<(f64, Option<i64>)>, Failure> {
    let Some(raw) = value else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let object = raw.as_object().ok_or(Failure::InvalidResponse)?;
    let reset = match object.get("reset_time") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => parse_timestamp(text),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let ratio = match object.get("used_ratio") {
        None | Some(Value::Null) => return Ok(None),
        Some(raw) => strict_number(raw).ok_or(Failure::InvalidResponse)?,
    };
    if !ratio.is_finite() || ratio < 0.0 {
        return Ok(None);
    }
    Ok(Some((ratio.min(1.0) * 100.0, reset)))
}

fn kimi_window(
    pool: Option<(f64, Option<i64>)>,
    detail: Option<KimiDetail>,
    minutes: i64,
) -> Option<(f64, Option<i64>)> {
    let detail_window = detail.map(|detail| {
        let used_percent = (detail.used / detail.limit * 100.0).clamp(0.0, 100.0);
        (used_percent, detail.reset, detail.count_window)
    });
    let single = match (pool, detail_window) {
        (Some(pair), None) => Some(pair),
        (None, Some((used, reset, window))) if window == minutes => Some((used, reset)),
        _ => None,
    };
    if let Some((used, reset)) = single {
        return Some((percent_remaining(used), reset));
    }
    let (Some((pool_used, pool_reset)), Some((detail_used, detail_reset, window))) =
        (pool, detail_window)
    else {
        return None;
    };
    let duration = Some(window);
    if duration != Some(minutes) || detail_used <= pool_used {
        return Some((percent_remaining(pool_used), pool_reset));
    }
    match (detail_reset, pool_reset) {
        (Some(detail_reset), Some(pool_reset)) if (detail_reset - pool_reset).abs() <= 2 => {
            Some((percent_remaining(detail_used), Some(detail_reset)))
        }
        _ => Some((percent_remaining(pool_used), pool_reset)),
    }
}

fn kimi_window_minutes(duration: i64, unit: &str) -> Option<i64> {
    if duration <= 0 {
        return None;
    }
    let multiplier = match unit {
        "TIME_UNIT_MINUTE" => 1,
        "TIME_UNIT_HOUR" => 60,
        "TIME_UNIT_DAY" => 24 * 60,
        _ => return None,
    };
    duration.checked_mul(multiplier)
}

pub(super) fn kimi(value: &Value) -> Result<Value, Failure> {
    let root = value.as_object().ok_or(Failure::InvalidResponse)?;
    let legacy_weekly = match root.get("usage") {
        None | Some(Value::Null) => None,
        Some(raw) => kimi_detail(raw)?.map(|mut detail| {
            detail.count_window = 7 * 24 * 60;
            detail
        }),
    };

    let limits = match root.get("limits") {
        None | Some(Value::Null) => None,
        Some(Value::Array(items)) => Some(items),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let mut first_detail = None;
    if let Some(items) = limits {
        let mut checked = false;
        for item in items {
            let object = item.as_object().ok_or(Failure::InvalidResponse)?;
            let window = object
                .get("window")
                .and_then(Value::as_object)
                .ok_or(Failure::InvalidResponse)?;
            let duration = window
                .get("duration")
                .and_then(json_integer)
                .ok_or(Failure::InvalidResponse)?;
            let unit = window
                .get("timeUnit")
                .and_then(Value::as_str)
                .ok_or(Failure::InvalidResponse)?;
            let detail = match object.get("detail") {
                Some(raw) => kimi_detail(raw)?,
                None => return Err(Failure::InvalidResponse),
            };
            if !checked && kimi_window_minutes(duration, unit) == Some(300) {
                first_detail = detail.map(|mut detail| {
                    detail.count_window = kimi_window_minutes(duration, unit).unwrap_or(0);
                    detail
                });
                checked = true;
            }
        }
    }

    let pools = match root.get("usages") {
        None | Some(Value::Null) => None,
        Some(Value::Object(object)) => Some(object),
        Some(_) => return Err(Failure::InvalidResponse),
    };
    let pool = |key: &str| pools.map_or(Ok(None), |object| kimi_pool(object.get(key)));
    let weekly_pool = pool("limit_7d")?;
    let session_pool = pool("limit_5h")?;
    let monthly_pool = pool("limit_month_total")?;

    let weekly = kimi_window(weekly_pool, legacy_weekly, 7 * 24 * 60);
    let session = kimi_window(session_pool, first_detail, 300);
    let monthly = monthly_pool.map(|(used, reset)| (percent_remaining(used), reset));

    let mut items = Vec::new();
    if let Some((remaining, reset)) = weekly {
        items.push(metric("주간 남음", remaining, "%", reset)?);
    }
    if let Some((remaining, reset)) = session {
        items.push(metric("5시간 남음", remaining, "%", reset)?);
    }
    if let Some((remaining, reset)) = monthly {
        items.push(metric("월간 남음", remaining, "%", reset)?);
    }
    if items.is_empty() {
        return Err(Failure::InvalidResponse);
    }
    report(items)
}
