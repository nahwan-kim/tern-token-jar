use super::{
    Failure, MAX_RESET, Value, fields::nonnegative, fields::object, fields::required_number,
    fields::safe_integer, metric, num, report,
};

pub(super) fn groq(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    if root.get("status").and_then(Value::as_str) != Some("success") {
        return Err(Failure::InvalidResponse);
    }
    let data = root
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let result = data
        .get("result")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    let (mut requests, mut input, mut output, mut cache) = (None, None, None, None);
    for series in result {
        let item = series.as_object().ok_or(Failure::InvalidResponse)?;
        let labels = item
            .get("metric")
            .and_then(Value::as_object)
            .ok_or(Failure::InvalidResponse)?;
        let name = labels
            .get("__name__")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        let values = item
            .get("value")
            .and_then(Value::as_array)
            .ok_or(Failure::InvalidResponse)?;
        if values.len() != 2 {
            return Err(Failure::InvalidResponse);
        }
        let rate = nonnegative(num(values.get(1).ok_or(Failure::InvalidResponse)?)?)?;
        let target = match name {
            "model_project_id_status_code:requests:rate5m" => &mut requests,
            "model_project_id:tokens_in:rate5m" => &mut input,
            "model_project_id:tokens_out:rate5m" => &mut output,
            "model_project_id:prompt_cache_hits:rate5m" => &mut cache,
            _ => return Err(Failure::InvalidResponse),
        };
        *target = Some(target.unwrap_or(0.0) + rate);
    }
    let mut items = Vec::new();
    for (label, unit, rate) in [
        ("분당 요청", "건", requests),
        ("분당 입력", "토큰", input),
        ("분당 출력", "토큰", output),
        ("분당 캐시 적중", "건", cache),
    ] {
        if let Some(rate) = rate {
            items.push(metric(label, rate * 60.0, unit, None)?);
        }
    }
    report(items)
}

pub(super) fn deepgram(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let results = root
        .get("results")
        .and_then(Value::as_array)
        .ok_or(Failure::InvalidResponse)?;
    if results.is_empty() {
        return Err(Failure::Unavailable);
    }
    let mut hours = 0.0;
    let mut total_hours = 0.0;
    let mut agent_hours = 0.0;
    let mut tokens_in = 0.0;
    let mut tokens_out = 0.0;
    let mut tts = 0.0;
    let mut requests = 0.0;
    for raw in results {
        let row = raw.as_object().ok_or(Failure::InvalidResponse)?;
        hours += nonnegative(required_number(row, "hours")?)?;
        total_hours += nonnegative(required_number(row, "total_hours")?)?;
        agent_hours += nonnegative(required_number(row, "agent_hours")?)?;
        tokens_in += nonnegative(required_number(row, "tokens_in")?)?;
        tokens_out += nonnegative(required_number(row, "tokens_out")?)?;
        tts += nonnegative(required_number(row, "tts_characters")?)?;
        requests += nonnegative(required_number(row, "requests")?)?;
        if !(hours.is_finite()
            && total_hours.is_finite()
            && agent_hours.is_finite()
            && tokens_in.is_finite()
            && tokens_out.is_finite()
            && tts.is_finite()
            && requests.is_finite())
        {
            return Err(Failure::InvalidResponse);
        }
    }
    let mut items = vec![metric("요청", requests, "건", None)?];
    if hours > 0.0 || total_hours > 0.0 {
        items.push(metric("오디오 시간", hours, "시간", None)?);
        items.push(metric("청구 시간", total_hours, "시간", None)?);
    }
    if agent_hours > 0.0 {
        items.push(metric("에이전트 시간", agent_hours, "시간", None)?);
    }
    if tokens_in > 0.0 || tokens_out > 0.0 {
        items.push(metric("토큰", tokens_in + tokens_out, "토큰", None)?);
    }
    if tts > 0.0 {
        items.push(metric("TTS 문자", tts, "글자", None)?);
    }
    report(items)
}

fn soniox_month_reset(month: &str) -> Result<i64, Failure> {
    let date = chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d")
        .map_err(|_| Failure::InvalidResponse)?
        .checked_add_months(chrono::Months::new(1))
        .ok_or(Failure::InvalidResponse)?;
    let seconds = date
        .and_hms_opt(0, 0, 0)
        .ok_or(Failure::InvalidResponse)?
        .and_utc()
        .timestamp();
    if !(1..=MAX_RESET).contains(&seconds) {
        return Err(Failure::InvalidResponse);
    }
    Ok(seconds)
}

fn soniox_money(value: Option<&Value>) -> Result<Option<f64>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(raw) => nonnegative(num(raw)?).map(Some),
    }
}

pub(super) fn soniox(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let month = root
        .get("month")
        .and_then(Value::as_str)
        .ok_or(Failure::InvalidResponse)?;
    let reset = soniox_month_reset(month)?;
    let used = soniox_money(root.get("usage_usd"))?.ok_or(Failure::InvalidResponse)?;
    let budget = soniox_money(root.get("monthly_budget_usd"))?.ok_or(Failure::InvalidResponse)?;
    let remaining_reported = soniox_money(root.get("remaining_budget_usd"))?;
    match root.get("budget_exhausted") {
        None | Some(Value::Null | Value::Bool(_)) => {}
        Some(_) => return Err(Failure::InvalidResponse),
    }
    if budget > 0.0 {
        let remaining = remaining_reported.unwrap_or_else(|| (budget - used).max(0.0));
        let percent = (remaining / budget * 100.0).clamp(0.0, 100.0);
        return report(vec![
            metric("월 예산 남음", percent, "%", Some(reset))?,
            metric("월 예산 잔여", remaining, "USD", Some(reset))?,
            metric("월 예산 한도", budget, "USD", None)?,
            metric("이번 달 사용", used, "USD", None)?,
        ]);
    }
    report(vec![metric("이번 달 사용", used, "USD", None)?])
}

pub(super) fn poe(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let points = safe_integer(num(root
        .get("current_point_balance")
        .ok_or(Failure::InvalidResponse)?)?)?;
    report(vec![metric("포인트 잔액", points, "포인트", None)?])
}
