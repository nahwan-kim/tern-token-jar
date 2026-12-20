use super::{
    Failure, Value, dates::reset_field, fields::nonneg_field, fields::object, metric, num, report,
};

pub(super) fn synthetic(value: &Value) -> Result<Value, Failure> {
    let data = object(value)?;
    let mut items = Vec::new();
    for (key, label) in [
        ("planWeeklyLimit", "주간 남음"),
        ("weeklyTokenLimit", "주간 남음"),
        ("rollingFiveHourLimit", "5시간 남음"),
        ("subscription", "구독 남음"),
    ] {
        if (key == "subscription" && !items.is_empty())
            || (key == "weeklyTokenLimit"
                && data.get("planWeeklyLimit").is_some_and(|v| !v.is_null()))
        {
            continue;
        }
        let Some(raw) = data.get(key).filter(|v| !v.is_null()) else {
            continue;
        };
        let lane = object(raw)?;
        let left = if let Some(n) = lane.get("percentRemaining").filter(|v| !v.is_null()) {
            num(n)?
        } else {
            let total = nonneg_field(lane, "limit")?;
            let used = nonneg_field(lane, "requests")?;
            super::super::percent((total - used).max(0.0), total)?
        };
        if !(0.0..=100.0).contains(&left) {
            return Err(Failure::InvalidResponse);
        }
        let reset = reset_field(lane, "nextRegenAt")?
            .or(reset_field(lane, "renewsAt")?)
            .or(reset_field(lane, "resetsAt")?);
        items.push(metric(label, left, "%", reset)?);
    }
    report(items)
}
