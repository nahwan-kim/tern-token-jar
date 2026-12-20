use super::{
    Failure, Value, fields::bool_field, fields::object, fields::quantity, fields::rows, metric,
    num, report,
};

pub(super) fn copilot(value: &Value) -> Result<Value, Failure> {
    let mut credits = 0.0;
    let mut billed = 0.0;
    let mut found = false;
    for row in rows(value, "usageItems")? {
        let product = row
            .get("product")
            .and_then(Value::as_str)
            .ok_or(Failure::InvalidResponse)?;
        if !product.eq_ignore_ascii_case("copilot")
            && !product.eq_ignore_ascii_case("copilot ai credits")
        {
            continue;
        }
        if !matches!(
            row.get("unitType").and_then(Value::as_str),
            Some("credits" | "ai-credits")
        ) {
            return Err(Failure::InvalidResponse);
        }
        found = true;
        credits += quantity(row, "grossQuantity")?;
        billed += quantity(row, "netQuantity")?;
    }
    if !found {
        return Err(Failure::Unavailable);
    }
    report(vec![
        metric("이번 달 사용", credits, "크레딧", None)?,
        metric("할인 후 과금", billed, "크레딧", None)?,
    ])
}

pub(super) fn organization(id: &str, value: &Value) -> Result<Value, Failure> {
    match id {
        "xapi" | "xposts" => {
            let data = value.get("data").ok_or(Failure::InvalidResponse)?;
            if id == "xapi" {
                report(vec![
                    metric("사용 가능", quantity(data, "total_balance")?, "USD", None)?,
                    metric(
                        "선불 잔액",
                        num(data
                            .get("prepaid_balance")
                            .ok_or(Failure::InvalidResponse)?)?,
                        "USD",
                        None,
                    )?,
                    metric("무료 잔액", quantity(data, "free_balance")?, "USD", None)?,
                ])
            } else {
                let day = quantity(data, "cap_reset_day")?;
                if !(1.0..=31.0).contains(&day) || day.fract() != 0.0 {
                    return Err(Failure::InvalidResponse);
                }
                report(vec![
                    metric(
                        "이번 주기 조회",
                        quantity(data, "project_usage")?,
                        "건",
                        None,
                    )?,
                    metric("월간 한도", quantity(data, "project_cap")?, "건", None)?,
                    metric("매월 초기화", day, "일", None)?,
                ])
            }
        }
        "perplexity" => {
            if bool_field(object(value)?, "has_more")? {
                return Err(Failure::Partial);
            }
            let mut used = 0.0;
            for day in rows(value, "data")? {
                used += quantity(day, "count")?;
            }
            report(vec![metric(
                "이번 달 사용 · UTC 어제까지",
                used,
                "크레딧",
                None,
            )?])
        }
        "parallel" => {
            match value.get("will_invoice").and_then(Value::as_bool) {
                Some(false) => (),
                Some(true) => return Err(Failure::Unavailable),
                None => return Err(Failure::InvalidResponse),
            }
            report(vec![
                metric(
                    "선불 잔액",
                    num(value
                        .get("credit_balance_cents")
                        .ok_or(Failure::InvalidResponse)?)?
                        / 100.0,
                    "USD",
                    None,
                )?,
                metric(
                    "정산 대기",
                    quantity(value, "pending_debit_balance_cents")? / 100.0,
                    "USD",
                    None,
                )?,
            ])
        }
        _ => Err(Failure::InvalidConfig),
    }
}
