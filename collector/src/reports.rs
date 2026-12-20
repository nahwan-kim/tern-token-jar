//! One report per active CLI login, device-local source or opt-in API.
mod alibaba;
mod amp;
mod api;
mod augment;
mod coderabbit;
mod command;
mod googleaiultra;
mod higgsfield;
mod jetbrains;
mod kiro;
mod local;
mod opencodego;
mod pi;
mod windsurf;

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{Value, json};

use crate::{Failure, cli, emit, emit_reply, now};

pub(super) fn strip_api_env(command: &mut tokio::process::Command) {
    for key in std::env::vars_os().map(|(key, _)| key) {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("TOKEN_JAR_")
        {
            command.env_remove(key);
        }
    }
}

fn number(text: &str) -> Result<f64, Failure> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let integer = match text.trim().split_once('.') {
        Some((part, fraction)) if digits(fraction) => part,
        _ => text.trim(),
    };
    let mut groups = integer.split(',');
    let first = groups.next().ok_or(Failure::InvalidResponse)?;
    if !digits(first)
        || (integer.contains(',') && first.len() > 3)
        || groups.any(|part| part.len() != 3 || !digits(part))
    {
        return Err(Failure::InvalidResponse);
    }
    text.trim()
        .replace(',', "")
        .parse()
        .map_err(|_| Failure::InvalidResponse)
}

#[derive(Serialize)]
struct Metric {
    group: &'static str,
    slot: &'static str,
    remaining_percent: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    credits: Option<f64>,
    ends_on: Option<String>,
}

impl Metric {
    fn ratio(
        slot: &'static str,
        remaining: f64,
        total: f64,
        ends_on: Option<NaiveDate>,
    ) -> Result<Self, Failure> {
        Ok(Self {
            group: if slot == "credits" { "Augment" } else { "Amp" },
            slot,
            remaining_percent: percent(remaining, total)?,
            credits: (slot == "credits").then_some(remaining),
            ends_on: ends_on.map(|date| date.to_string()),
        })
    }
}

fn percent(remaining: f64, total: f64) -> Result<f64, Failure> {
    if !total.is_finite() || total <= 0.0 || !(0.0..=total).contains(&remaining) {
        return Err(Failure::InvalidResponse);
    }
    Ok(remaining / total * 100.0)
}

fn window(
    slot: &'static str,
    remaining: f64,
    total: f64,
    reset: Option<i64>,
) -> Result<Value, Failure> {
    if reset.is_some_and(|t| !(1..=253_402_300_799).contains(&t)) {
        return Err(Failure::InvalidResponse);
    }
    Ok(
        json!({"group":"", "slot":slot, "remaining_percent":percent(remaining,total)?, "resets_at":reset}),
    )
}

fn windows(items: Vec<Value>) -> Result<Value, Failure> {
    if items.is_empty() {
        return Err(Failure::Unavailable);
    }
    Ok(Value::Object(serde_json::Map::from_iter([(
        "windows".into(),
        Value::Array(items),
    )])))
}

fn amount(unit: &'static str, value: f64) -> Result<Value, Failure> {
    if !value.is_finite() || value < 0.0 {
        return Err(Failure::InvalidResponse);
    }
    Ok(json!({"windows":[], "amount":value,"unit":unit}))
}

pub(super) fn supports(provider: &str) -> bool {
    api::find(provider).is_some()
        || matches!(
            provider,
            "amp"
                | "augment"
                | "coderabbit"
                | "kiro"
                | "alibaba"
                | "googleaiultra"
                | "higgsfield"
                | "jetbrains"
                | "windsurf"
                | "opencodego"
                | "pi"
        )
}

pub(super) async fn query(provider: &str, hidden: &HashSet<String>) -> io::Result<()> {
    if let Some(endpoint) = api::find(provider) {
        return api::query(endpoint, hidden.contains("default"));
    }
    let Some(home) = cli::home() else {
        return emit(&json!({"status":"discovery_failed"}));
    };
    let reader: Option<local::Reader> = match provider {
        "jetbrains" => Some(jetbrains::read),
        "windsurf" => Some(windsurf::read),
        "opencodego" => Some(opencodego::read),
        "pi" => Some(pi::read),
        _ => None,
    };
    let label = if reader.is_some() {
        "이 기기"
    } else {
        "현재 계정"
    };
    let list = || {
        emit(
            &json!({"provider":provider,"profiles":[{"id":"default","label":label,"active":true}]}),
        )
    };
    if hidden.contains("default") {
        return list();
    }
    let result = if let Some(read) = reader {
        read(&home, chrono::Utc::now().timestamp_millis())
    } else {
        tokio::time::timeout(Duration::from_secs(17), command::collect(provider, &home))
            .await
            .unwrap_or(Err(Failure::TimedOut))
    };
    match result {
        Ok(mut data) => {
            let fields = data.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
            fields.insert("status".into(), json!("ok"));
            fields.insert("collected_at".into(), json!(now()?));
            list()?;
            emit_reply("default", None, data)
        }
        Err(error) => {
            let mut reply = serde_json::to_value(error)?;
            let fields = reply.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
            fields.insert("provider".into(), json!(provider));
            fields.insert("profiles".into(), json!([]));
            emit(&reply)
        }
    }
}
