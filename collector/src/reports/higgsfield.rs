//! Higgsfield reports the selected workspace's plan credits without a percentage.

use serde_json::Value;

use crate::Failure;

pub(super) fn parse(text: &str) -> Result<Value, Failure> {
    let report: Value = serde_json::from_str(text).map_err(|_| Failure::InvalidResponse)?;
    let fields = report.as_object().ok_or(Failure::InvalidResponse)?;
    let credits = fields
        .get("credits")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
        .ok_or(Failure::InvalidResponse)?;
    super::amount("credits", credits)
}
