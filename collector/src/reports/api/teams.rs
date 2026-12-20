use super::{Failure, Value, fields::quantity, fields::rows, metric, num, report};

pub(super) fn cline(value: &Value) -> Result<Value, Failure> {
    report(vec![metric(
        "잔액",
        num(value.get("balance").ok_or(Failure::InvalidResponse)?)?,
        "크레딧",
        None,
    )?])
}
pub(super) fn kilo(value: &Value) -> Result<Value, Failure> {
    let data = value
        .pointer("/result/data")
        .ok_or(Failure::InvalidResponse)?;
    report(vec![
        metric(
            "이번 달 비용",
            quantity(data, "costMicrodollars")? / 1e6,
            "USD",
            None,
        )?,
        metric("요청 수", quantity(data, "requestCount")?, "건", None)?,
        metric("전체 토큰", quantity(data, "totalTokens")?, "토큰", None)?,
    ])
}
pub(super) fn devin(value: &Value) -> Result<Value, Failure> {
    let total = quantity(value, "total_acus")?;
    let days = rows(value, "consumption_by_date")?;
    if days.len() != 1 {
        return Err(Failure::Partial);
    }
    report(vec![metric("어제 사용 · PST", total, "ACU", None)?])
}
pub(super) fn devinlocal(value: &Value) -> Result<Value, Failure> {
    match value.pointer("/pagination/next_page_cursor") {
        Some(Value::String(_)) => return Err(Failure::Partial),
        Some(Value::Null) => (),
        _ => return Err(Failure::InvalidResponse),
    }
    let [row] = rows(value, "data")? else {
        return Err(Failure::Partial);
    };
    let data = row.get("consumption").ok_or(Failure::InvalidResponse)?;
    let mut items = match value
        .pointer("/metadata/billing_strategy")
        .and_then(Value::as_str)
    {
        Some("ACU") => vec![metric(
            "이번 달 사용",
            quantity(data, "billed_acus")?,
            "ACU",
            None,
        )?],
        Some("CREDITS") => vec![
            metric(
                "이번 달 프롬프트",
                quantity(data, "prompt_credits")?,
                "크레딧",
                None,
            )?,
            metric("추가 사용", quantity(data, "flex_credits")?, "크레딧", None)?,
        ],
        Some("DOLLARS") => {
            let tokens = row.get("tokens").ok_or(Failure::Unavailable)?;
            let input = quantity(tokens, "input_tokens")?
                + quantity(tokens, "cache_read_tokens")?
                + quantity(tokens, "cache_write_tokens")?;
            vec![
                metric("이번 달 입력", input, "토큰", None)?,
                metric(
                    "이번 달 출력",
                    quantity(tokens, "output_tokens")?,
                    "토큰",
                    None,
                )?,
            ]
        }
        _ => return Err(Failure::InvalidResponse),
    };
    items.push(metric(
        "청구 이벤트",
        quantity(data, "message_count")?,
        "건",
        None,
    )?);
    report(items)
}
