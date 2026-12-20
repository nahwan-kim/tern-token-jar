//! Fixed-origin, read-only APIs. Never serialize a response body or transport error.
mod agents;
mod allowances;
mod budgets;
mod catalog;
mod coding;
mod credits;
mod dates;
mod fields;
mod gateways;
mod kimi;
mod langdock;
mod media;
mod mimo;
mod minimax;
mod ollama;
mod organizations;
mod platforms;
mod router;
mod search;
mod spend;
mod synthetic;
mod teams;
mod transport;
mod usage;
mod workspace;
use crate::{Failure, emit, emit_reply, now};
use serde_json::{Value, json};
use std::io;
const MAX_RESET: i64 = 253_402_300_799;
const MAX_RESET_F64: f64 = 253_402_300_799.0;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

pub(super) struct Spec {
    id: &'static str,
    url: &'static str,
    header: &'static str,
    prefix: &'static str,
    parse: fn(&Value) -> Result<Value, Failure>,
}
pub(super) fn find(id: &str) -> Option<&'static Spec> {
    catalog::SERVICES.iter().find(|spec| spec.id == id)
}

fn num(value: &Value) -> Result<f64, Failure> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
        .ok_or(Failure::InvalidResponse)
}

fn metric(
    label: &'static str,
    value: f64,
    unit: &'static str,
    reset: Option<i64>,
) -> Result<Value, Failure> {
    if !value.is_finite() || reset.is_some_and(|t| !(1..=253_402_300_799).contains(&t)) {
        return Err(Failure::InvalidResponse);
    }
    Ok(json!({"label":label, "value":value, "unit":unit, "resets_at":reset}))
}

fn report(items: Vec<Value>) -> Result<Value, Failure> {
    if items.is_empty() {
        return Err(Failure::Unavailable);
    }
    if items.len() > 12 {
        return Err(Failure::InvalidResponse);
    }
    let mut result = json!({"windows":[]});
    result
        .as_object_mut()
        .ok_or(Failure::InvalidResponse)?
        .insert("metrics".into(), Value::Array(items));
    Ok(result)
}

pub(super) fn query(spec: &Spec, hidden: bool) -> io::Result<()> {
    emit(&json!({"provider":spec.id,"profiles":[{"id":"default","label":"API","active":true}]}))?;
    if hidden {
        return Ok(());
    }
    let reply = match transport::fetch(spec).and_then(|body| (spec.parse)(&body)) {
        Ok(mut data) => {
            let fields = data.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
            fields.insert("status".into(), json!("ok"));
            fields.insert("collected_at".into(), json!(now()?));
            data
        }
        Err(error) => serde_json::to_value(error)?,
    };
    emit_reply("default", None, reply)
}
