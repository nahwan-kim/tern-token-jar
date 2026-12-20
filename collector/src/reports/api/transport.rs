use super::{Failure, Spec, Value};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{Datelike, Utc};
use std::{env, time::Duration};
use ureq::http::HeaderValue;

fn configured(id: &str, suffix: &str, missing: Failure) -> Result<String, Failure> {
    let value = match env::var(format!("TOKEN_JAR_{}_{suffix}", id.to_ascii_uppercase())) {
        Ok(value) if !value.is_empty() => value,
        Ok(_) | Err(env::VarError::NotPresent) => return Err(missing),
        Err(env::VarError::NotUnicode(_)) => return Err(Failure::InvalidConfig),
    };
    if value.len() > 4096 || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Failure::InvalidConfig);
    }
    Ok(value)
}

fn credential(spec: &Spec, suffix: &str, prefix: &str) -> Result<HeaderValue, Failure> {
    let key = configured(spec.id, suffix, Failure::MissingKey)?;
    if spec.id == "qoder" && (!key.starts_with("pt-") || key.len() == 3) {
        return Err(Failure::InvalidConfig);
    }
    let key = if prefix == "Basic " {
        STANDARD.encode(format!("{key}:"))
    } else {
        key
    };
    let mut header =
        HeaderValue::from_str(&format!("{prefix}{key}")).map_err(|_| Failure::InvalidConfig)?;
    header.set_sensitive(true);
    Ok(header)
}

fn url(spec: &Spec) -> Result<String, Failure> {
    let now = Utc::now();
    let today = now.date_naive();
    let day = today.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let month_start = day - i64::from(today.day0()) * 86400;
    let pst_end = (now.timestamp() - 8 * 3600).div_euclid(86400) * 86400 + 8 * 3600;
    let mut url = spec
        .url
        .replace(
            "@instant@",
            &now.format("%Y-%m-%dT%H%%3A%M%%3A%SZ").to_string(),
        )
        .replace("@pstStart@", &(pst_end - 86400).to_string())
        .replace("@pstEnd@", &pst_end.to_string())
        .replace("@yesterday@", &(day - 86400).to_string())
        .replace("@date@", &today.to_string())
        .replace(
            "@tomorrow@",
            &today.succ_opt().ok_or(Failure::Failed)?.to_string(),
        )
        .replace("@month@", &today.format("%Y-%m-01").to_string())
        .replace("@month_start@", &month_start.to_string())
        .replace("@now@", &now.timestamp().to_string())
        .replace("@day@", &day.to_string());
    if url.contains("@account@") {
        let account = configured(spec.id, "ACCOUNT", Failure::MissingAccount)?;
        if account.len() > 128
            || !account
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(Failure::InvalidConfig);
        }
        url = url.replace("@account@", &account);
    }
    Ok(url)
}

const fn failure(error: &ureq::Error) -> Failure {
    match error {
        ureq::Error::Timeout(_) => Failure::TimedOut,
        ureq::Error::BodyExceedsLimit(_) => Failure::InvalidResponse,
        _ => Failure::Failed,
    }
}

pub(super) fn fetch(spec: &Spec) -> Result<Value, Failure> {
    let discover = spec.url.contains("@mode@");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(if discover { 8 } else { 12 })))
        .build()
        .into();
    if spec.id == "windsurfbilling" {
        // This one read-only RPC authenticates in its JSON body, never in a header.
        let key = configured(spec.id, "KEY", Failure::MissingKey)?;
        let body = serde_json::json!({"service_key": key}).to_string();
        let response = agent
            .post(spec.url)
            .header("Content-Type", "application/json")
            .send(body.as_bytes())
            .map_err(|err| failure(&err))?;
        return decode(response, spec.id, false);
    }
    let key = credential(spec, "KEY", spec.prefix)?;
    let target = url(spec)?;
    if spec.id == "qoder" {
        // Yesterday in Asia/Shanghai, with an exclusive midnight upper bound.
        let today = (Utc::now() + chrono::Duration::hours(8)).date_naive();
        let yesterday = today.pred_opt().ok_or(Failure::Failed)?;
        let start = format!("{yesterday}T00:00:00");
        let end = format!("{today}T00:00:00");
        let target = format!("{target}?start_at={start}&end_at={end}&limit=100");
        let data = request(&agent, spec, &target, key)?;
        if data.get("start_at").and_then(Value::as_str) != Some(start.as_str())
            || data.get("end_at").and_then(Value::as_str) != Some(end.as_str())
        {
            return Err(Failure::InvalidResponse);
        }
        return Ok(data);
    }
    if discover {
        let mode_data = request(
            &agent,
            spec,
            "https://api.langdock.com/billing/v1/mode",
            key.clone(),
        )?;
        let (mode, currency) = super::langdock::mode(&mode_data)?;
        if spec.id == "langdockseats" && currency != "EUR" {
            return Err(Failure::Unavailable);
        }
        let mut data = request(&agent, spec, &target.replace("@mode@", mode), key)?;
        let object = data.as_object_mut().ok_or(Failure::InvalidResponse)?;
        if object
            .get("currency")
            .is_some_and(|v| v.as_str() != Some(currency))
        {
            return Err(Failure::InvalidResponse);
        }
        object.insert("currency".into(), Value::from(currency));
        return Ok(data);
    }
    request(&agent, spec, &target, key)
}

fn request(
    agent: &ureq::Agent,
    spec: &Spec,
    target: &str,
    key: HeaderValue,
) -> Result<Value, Failure> {
    let csv = matches!(spec.id, "opencode" | "opencodemember");
    let mut request = agent
        .get(target)
        .header("Accept", if csv { "text/csv" } else { "application/json" })
        .header(spec.header, key);
    if spec.id == "claudeplatform" {
        request = request.header("anthropic-version", "2023-06-01");
    }
    if spec.id == "notion" {
        request = request.header("Notion-Version", "2026-12-01");
    }
    if spec.url.starts_with("https://api.github.com/") {
        request = request.header("X-GitHub-Api-Version", "2026-03-10");
    }
    if spec.id == "futureagi" {
        request = request.header("X-Secret-Key", credential(spec, "SECRET", "")?);
    }
    let response = request.call().map_err(|err| failure(&err))?;
    decode(response, spec.id, csv)
}

fn decode(
    mut response: ureq::http::Response<ureq::Body>,
    id: &str,
    csv: bool,
) -> Result<Value, Failure> {
    match response.status().as_u16() {
        200 => (),
        404 if id == "notion" => return Err(Failure::ApiDenied),
        401 | 403 => return Err(Failure::ApiDenied),
        429 => return Err(Failure::RateLimited),
        204 | 404 => return Err(Failure::Unavailable),
        408 | 500..=599 => return Err(Failure::ServiceBusy),
        _ => return Err(Failure::InvalidResponse),
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(1_048_576)
        .read_to_vec()
        .map_err(|err| failure(&err))?;
    if csv {
        return String::from_utf8(bytes)
            .map(Value::String)
            .map_err(|_| Failure::InvalidResponse);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidResponse)
}
