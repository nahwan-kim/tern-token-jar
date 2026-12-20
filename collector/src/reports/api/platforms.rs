use super::{
    Failure, MAX_SAFE_INTEGER, Value, dates::optional_reset_number, dates::reset_field,
    fields::nonneg_field, fields::nonneg_number, fields::object, fields::optional_nonneg,
    fields::strict_number, metric, num, report,
};

pub(super) fn huggingface(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let usage = root
        .get("usage")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let inference = usage
        .get("inferenceProviders")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let used_nano = nonneg_field(inference, "usedNanoUsd")?;
    let included_nano = nonneg_field(inference, "includedNanoUsd")?;
    let limit_nano = optional_nonneg(inference, "limitNanoUsd")?;
    let requests = optional_nonneg(inference, "numRequests")?;
    if requests.is_some_and(|value| value.fract() != 0.0) {
        return Err(Failure::InvalidResponse);
    }
    let billable = (used_nano - included_nano).max(0.0) / 1e9;
    if !billable.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    let included = included_nano / 1e9;
    let mut items = vec![metric("이번 달 추론 비용 추정", billable, "USD", None)?];
    if included > 0.0 {
        items.push(metric("포함 추론 금액", included, "USD", None)?);
    }
    if let Some(limit_nano) = limit_nano.filter(|value| *value > 0.0) {
        items.push(metric("지출 한도", limit_nano / 1e9, "USD", None)?);
    }
    if let Some(requests) = requests {
        items.push(metric("요청 수", requests, "건", None)?);
    }
    report(items)
}

pub(super) fn huggingfacegpu(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let base = nonneg_field(root, "base")?;
    let current = nonneg_field(root, "current")?;
    let reset = reset_field(root, "resetsAt")?;
    let mut items = vec![
        metric("ZeroGPU 잔여", current, "초", reset)?,
        metric("ZeroGPU 한도", base, "초", None)?,
    ];
    if let Some(runs_value) = root.get("runs").filter(|value| !value.is_null()) {
        let runs = object(runs_value)?;
        let remaining = nonneg_field(runs, "remaining")?;
        let _ = nonneg_field(runs, "used")?;
        let _ = nonneg_field(runs, "limit")?;
        let runs_reset = reset_field(runs, "resetsAt")?;
        items.push(metric("실행 잔여", remaining, "건", runs_reset)?);
    }
    report(items)
}

pub(super) fn xai(value: &Value) -> Result<Value, Failure> {
    let root = object(value)?;
    let total = root
        .get("total")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let raw = total.get("val").ok_or(Failure::InvalidResponse)?;
    if !raw.is_string() && !raw.is_number() {
        return Err(Failure::InvalidResponse);
    }
    let cents = num(raw)?;
    if cents.fract() != 0.0 || cents.abs() > MAX_SAFE_INTEGER {
        return Err(Failure::InvalidResponse);
    }
    let balance = -cents / 100.0;
    if !balance.is_finite() {
        return Err(Failure::InvalidResponse);
    }
    let balance = if balance == 0.0 { 0.0 } else { balance };
    report(vec![metric("선불 잔액", balance, "USD", None)?])
}
pub(super) fn v0(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let billing_type = match object.get("billingType") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(raw.as_str().ok_or(Failure::InvalidResponse)?),
    };
    let data = object
        .get("data")
        .and_then(Value::as_object)
        .ok_or(Failure::InvalidResponse)?;
    let mut items = Vec::new();
    match billing_type {
        Some("token") => {
            let balance = data
                .get("balance")
                .and_then(Value::as_object)
                .ok_or(Failure::InvalidResponse)?;
            let total = nonneg_number(balance.get("total").ok_or(Failure::InvalidResponse)?)?;
            let remaining =
                strict_number(balance.get("remaining").ok_or(Failure::InvalidResponse)?)
                    .ok_or(Failure::InvalidResponse)?;
            let cycle = data
                .get("billingCycle")
                .and_then(Value::as_object)
                .ok_or(Failure::InvalidResponse)?;
            let reset = optional_reset_number(cycle.get("end"))?;
            let on_demand = match data.get("onDemand") {
                None | Some(Value::Null) => None,
                Some(raw) => {
                    let demand = raw.as_object().ok_or(Failure::InvalidResponse)?;
                    Some(
                        strict_number(demand.get("balance").ok_or(Failure::InvalidResponse)?)
                            .ok_or(Failure::InvalidResponse)?,
                    )
                }
            };
            items.push(metric("청구 잔여", remaining, "크레딧", reset)?);
            items.push(metric("청구 한도", total, "크레딧", None)?);
            if let Some(balance) = on_demand {
                items.push(metric("온디맨드 잔액", balance, "크레딧", None)?);
            }
        }
        Some("legacy") | None => {
            let limit = nonneg_number(data.get("limit").ok_or(Failure::InvalidResponse)?)?;
            let remaining = match data.get("remaining") {
                None | Some(Value::Null) => None,
                Some(raw) => Some(strict_number(raw).ok_or(Failure::InvalidResponse)?),
            };
            let reset = optional_reset_number(data.get("reset"))?;
            if let Some(remaining) = remaining {
                items.push(metric("청구 잔여", remaining, "크레딧", reset)?);
            }
            items.push(metric(
                "청구 한도",
                limit,
                "크레딧",
                if remaining.is_none() { reset } else { None },
            )?);
        }
        Some(_) => return Err(Failure::InvalidResponse),
    }
    report(items)
}

pub(super) fn hyper(value: &Value) -> Result<Value, Failure> {
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let balance = nonneg_number(object.get("balance").ok_or(Failure::InvalidResponse)?)?;
    report(vec![metric("하이퍼크레딧 잔액", balance, "HC", None)?])
}
