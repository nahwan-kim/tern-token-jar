//! Kiro V2 reports plan consumption and bonus grants separately. The text bar
//! can disagree with the numeric pair, so do not infer a balance from its glyphs.
use super::{number, window, windows};
use crate::Failure;
use chrono::NaiveDate;
use serde_json::Value;

fn pair(text: &str, separator: &str) -> Result<(f64, f64), Failure> {
    let (prefix, total) = text
        .rsplit_once(separator)
        .ok_or(Failure::InvalidResponse)?;
    let used = number(
        prefix
            .split_whitespace()
            .next_back()
            .ok_or(Failure::InvalidResponse)?,
    )?;
    let total = number(total)?;
    if !total.is_finite() || !used.is_finite() || total <= 0.0 || used > total {
        return Err(Failure::InvalidResponse);
    }
    Ok((total - used, total))
}

pub(super) fn parse(text: &str) -> Result<Value, Failure> {
    let mut plan = None;
    let mut bonus = (0.0, 0.0);
    let mut grants = false;
    let mut recognized = false;
    let mut date = None;
    for line in text.lines() {
        let lower = line
            .trim_matches(|c: char| c.is_whitespace() || matches!(c, '┃' | '│'))
            .to_ascii_lowercase();
        if let Some((_, tail)) = lower.split_once("resets on ") {
            date = tail
                .split_whitespace()
                .next()
                .and_then(|s| s.trim_end_matches(')').parse::<NaiveDate>().ok());
        }
        if lower.starts_with("estimated usage")
            || lower.starts_with("plan: ")
            || lower.starts_with("monthly credits")
        {
            recognized = true;
            grants = false;
        }
        if let Some((prefix, _)) = lower.split_once(" covered in plan") {
            let values = prefix.rsplit_once('(').map_or(prefix, |(_, v)| v);
            if plan.is_some() {
                return Err(Failure::InvalidResponse);
            }
            plan = Some(pair(values, " of ")?);
            grants = false;
        } else {
            if lower.contains("bonus credits") {
                grants = true;
            }
            if grants {
                if let Some((prefix, _)) = lower.split_once(" credits used") {
                    let (left, limit) = pair(prefix, "/")?;
                    bonus.0 += left;
                    bonus.1 += limit;
                } else if !lower.contains("bonus credits") && !lower.trim().is_empty() {
                    grants = false;
                }
            }
        }
    }
    let mut result = Vec::new();
    if let Some((left, limit)) = plan {
        let mut monthly = window("monthly", left, limit, None)?;
        if let (Some(fields), Some(end)) = (monthly.as_object_mut(), date) {
            fields.insert("ends_on".into(), Value::String(end.to_string()));
        }
        result.push(monthly);
    }
    if bonus.1 > 0.0 {
        result.push(window("bonus", bonus.0, bonus.1, None)?);
    }
    if result.is_empty() && !recognized {
        return Err(Failure::InvalidResponse);
    }
    windows(result)
}
