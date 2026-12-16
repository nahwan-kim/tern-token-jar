use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    Failure,
    quota::{self, BalanceWindow},
};

#[derive(Deserialize)]
struct Group {
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    id: String,
    window: String,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

fn identifier(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl Bucket {
    fn limit(self) -> Result<BalanceWindow, Failure> {
        if !identifier(&self.id)
            || !identifier(&self.window)
            || self
                .remaining_fraction
                .is_some_and(|n| !(0.0..=1.0).contains(&n))
        {
            return Err(Failure::InvalidResponse);
        }
        let resets_at = self
            .reset_time
            .as_deref()
            .map(quota::reset_time)
            .transpose()?;
        let key = self
            .id
            .strip_suffix(&format!("-{}", self.window))
            .unwrap_or(&self.id);
        let group = match key {
            "gemini" => "Gemini".into(),
            "3p" => "Claude/GPT".into(),
            "gemini-argon-wtu" => "Argon".into(),
            _ => {
                let hash = format!("{:x}", Sha256::digest(key));
                format!("Group {hash:.12}")
            }
        };
        let minutes = match self.window.as_str() {
            "5h" => Some(300),
            "weekly" => Some(10080),
            "daily" => Some(1440),
            _ => None,
        };
        // Keep unknown bucket identifiers selectable without exposing response text.
        let hash = format!("{:x}", Sha256::digest(self.id));
        Ok(BalanceWindow {
            group,
            slot: format!("{hash:.16}"),
            minutes,
            remaining_percent: self.remaining_fraction.map(|n| n * 100.0),
            resets_at,
        })
    }
}

pub(super) fn decode(root: &Value) -> Result<Vec<BalanceWindow>, Failure> {
    if root["status"] != "SUCCESS" {
        return Err(if root["status"].is_string() {
            Failure::Failed
        } else {
            Failure::InvalidResponse
        });
    }
    let command = &root["command"];
    if root["num_turns"].as_u64() != Some(0) || command["name"] != "usage" {
        return Err(Failure::InvalidResponse);
    }
    let data = command
        .pointer("/data/groups")
        .ok_or(Failure::InvalidResponse)?;
    let groups = Vec::<Group>::deserialize(data)?;
    let mut limits = Vec::new();
    let mut seen = HashSet::new();
    for mut group in groups {
        group.buckets.sort_by_key(|b| match b.window.as_str() {
            "5h" => 0,
            "weekly" => 1,
            _ => 2,
        });
        for bucket in group.buckets {
            if !seen.insert(bucket.id.clone()) {
                return Err(Failure::InvalidResponse);
            }
            limits.push(bucket.limit()?);
        }
    }
    if limits.is_empty() {
        return Err(Failure::Unavailable);
    }
    Ok(limits)
}
