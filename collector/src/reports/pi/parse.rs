//! Project only usage counters from transcript records; discard prompts and replies.
use crate::Failure;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, value::RawValue};
use sha2::{Digest, Sha256};

type Slot = Option<Option<Value>>;

#[derive(Deserialize)]
pub(super) struct Record<'a> {
    #[serde(rename = "type")]
    pub(super) kind: Option<String>,
    pub(super) id: Option<Value>,
    pub(super) timestamp: Option<Value>,
    #[serde(borrow)]
    message: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct Message<'a> {
    role: Option<String>,
    timestamp: Option<Value>,
    #[serde(borrow)]
    usage: Option<&'a RawValue>,
}

impl Record<'_> {
    pub(super) fn assistant_usage(&self) -> Result<Option<(f64, Usage)>, Failure> {
        let Some(raw) = self
            .message
            .filter(|_| self.kind.as_deref() == Some("message"))
        else {
            return Ok(None);
        };
        let message: Message<'_> =
            serde_json::from_str(raw.get()).map_err(|_| Failure::InvalidResponse)?;
        if message.role.as_deref() != Some("assistant") {
            return Ok(None);
        }
        let Some(raw) = message.usage else {
            return Ok(None);
        };
        let usage: Usage = serde_json::from_str(raw.get()).map_err(|_| Failure::InvalidResponse)?;
        if !usage.any() {
            return Ok(None);
        }
        let time = message
            .timestamp
            .as_ref()
            .and_then(timestamp)
            .or_else(|| self.timestamp.as_ref().and_then(timestamp))
            .ok_or(Failure::InvalidResponse)?;
        Ok(Some((time, usage)))
    }
}

#[derive(Default, Deserialize)]
pub(super) struct Usage {
    #[serde(
        default,
        deserialize_with = "present",
        alias = "inputTokens",
        alias = "input_tokens",
        alias = "promptTokens",
        alias = "prompt_tokens"
    )]
    input: Slot,
    #[serde(
        rename = "cacheRead",
        default,
        deserialize_with = "present",
        alias = "cacheReadTokens",
        alias = "cache_read",
        alias = "cache_read_tokens",
        alias = "cacheReadInputTokens",
        alias = "cache_read_input_tokens"
    )]
    read: Slot,
    #[serde(
        rename = "cacheWrite",
        default,
        deserialize_with = "present",
        alias = "cacheWriteTokens",
        alias = "cache_write",
        alias = "cache_write_tokens",
        alias = "cacheCreationTokens",
        alias = "cache_creation_tokens",
        alias = "cacheCreationInputTokens",
        alias = "cache_creation_input_tokens"
    )]
    write: Slot,
    #[serde(
        default,
        deserialize_with = "present",
        alias = "outputTokens",
        alias = "output_tokens",
        alias = "completionTokens",
        alias = "completion_tokens"
    )]
    output: Slot,
    #[serde(
        rename = "totalTokens",
        default,
        deserialize_with = "present",
        alias = "total_tokens",
        alias = "tokenCount",
        alias = "token_count",
        alias = "tokens"
    )]
    total: Slot,
}

#[derive(Default, Deserialize)]
pub(super) struct Header {
    pub(super) id: Option<String>,
    #[serde(rename = "branchOf")]
    pub(super) branch: Option<String>,
    #[serde(rename = "parentSession")]
    pub(super) parent: Option<String>,
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Slot, D::Error> {
    Option::<Value>::deserialize(d).map(Some)
}

pub(super) fn clean(value: Option<String>) -> Option<String> {
    let text = value?.trim().to_owned();
    (!text.is_empty() && text.len() <= 1024).then_some(text)
}

pub(super) fn blank(bytes: &[u8]) -> bool {
    bytes.iter().all(u8::is_ascii_whitespace)
}

fn count(slot: &Slot) -> Result<u64, Failure> {
    let value = match slot {
        None => return Ok(0),
        Some(None) => return Err(Failure::InvalidResponse),
        Some(Some(v)) => v,
    };
    let integer = value
        .as_u64()
        .or_else(|| value.as_str()?.parse::<u64>().ok());
    if let Some(n) = integer {
        return (n <= super::MAX_TOKEN)
            .then_some(n)
            .ok_or(Failure::InvalidResponse);
    }
    // Float-encoded counters must still be exact, non-negative integers in Luau.
    let n = value
        .as_f64()
        .or_else(|| value.as_str()?.parse::<f64>().ok())
        .filter(|n| (0.0..9_007_199_254_740_992.0).contains(n) && n.fract() == 0.0)
        .ok_or(Failure::InvalidResponse)?;
    format!("{n:.0}")
        .parse()
        .map_err(|_| Failure::InvalidResponse)
}

impl Usage {
    pub(super) const fn any(&self) -> bool {
        self.input.is_some()
            || self.read.is_some()
            || self.write.is_some()
            || self.output.is_some()
            || self.total.is_some()
    }

    pub(super) fn tokens(&self) -> Result<u64, Failure> {
        let input = count(&self.input)?;
        let read = count(&self.read)?;
        let write = count(&self.write)?;
        let output = count(&self.output)?;
        let total = count(&self.total)?;
        let derived = input
            .checked_add(read)
            .and_then(|n| n.checked_add(write))
            .and_then(|n| n.checked_add(output))
            .ok_or(Failure::InvalidResponse)?;
        let total = derived.max(total);
        (total <= super::MAX_TOKEN)
            .then_some(total)
            .ok_or(Failure::InvalidResponse)
    }
}

fn numeric_time(raw: f64) -> Option<f64> {
    raw.is_finite().then_some(if raw > 1_000_000_000_000.0 {
        raw / 1000.0
    } else {
        raw
    })
}

pub(super) fn timestamp(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64().and_then(numeric_time),
        Value::String(text) => {
            let text = text.trim();
            text.parse::<f64>().ok().and_then(numeric_time).or_else(|| {
                chrono::DateTime::parse_from_rfc3339(text)
                    .ok()
                    .and_then(|d| {
                        serde_json::Number::from(d.timestamp_millis())
                            .as_f64()
                            .map(|ms| ms / 1000.0)
                    })
            })
        }
        _ => None,
    }
}

pub(super) fn entry_key(
    id: Option<&str>,
    root: &[u8; 32],
    timestamp: f64,
    usage: &Usage,
    tokens: u64,
) -> Result<[u8; 32], Failure> {
    let id = id
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 1024);
    if let Some(id) = id {
        return Ok(super::digest(&[root, b"id", id.as_bytes()]));
    }
    let mut h = Sha256::new();
    h.update(root);
    h.update(b"entry");
    h.update(timestamp.to_bits().to_le_bytes());
    for value in [
        count(&usage.input)?,
        count(&usage.read)?,
        count(&usage.write)?,
        count(&usage.output)?,
        tokens,
    ] {
        h.update(value.to_le_bytes());
    }
    Ok(h.finalize().into())
}
