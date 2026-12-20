//! Amp reports free allowances, Agent dollars and Orb hours independently.
use chrono::NaiveDate;

use super::{Metric, number};
use crate::Failure;

pub(super) fn parse(text: &str) -> Result<Vec<Metric>, Failure> {
    let normalized = text.replace("**", "").to_ascii_lowercase();
    let mut free = None;
    let mut tier = Vec::new();
    let mut subscription = None;
    let mut signed_in = false;
    for line in normalized.lines().map(str::trim) {
        if let Some(tail) = line.strip_prefix("amp free:") {
            let tail = tail.trim();
            if tail.starts_with('$') {
                let (left, total) = dollars(tail, "/").ok_or(Failure::InvalidResponse)?;
                free = Some(Metric::ratio("free", left, total, None)?);
            } else if free.is_none() {
                let (value, _) = tail
                    .split_once("% remaining")
                    .ok_or(Failure::InvalidResponse)?;
                free = Some(Metric::ratio("free", number(value)?, 100.0, None)?);
            }
        } else if line.starts_with("amp ") && line.contains(" tier:") {
            let ends = period_end(line);
            let (_, suffix) = line
                .split_once("agent usage ")
                .ok_or(Failure::InvalidResponse)?;
            let (left, total) = dollars(suffix, " of ").ok_or(Failure::InvalidResponse)?;
            tier.push(Metric::ratio("agent", left, total, ends)?);
            // Unknown Orb units do not invalidate a usable Agent allowance.
            if let Some(orb) = orb_hours(line, ends) {
                tier.push(orb);
            }
        } else if line.starts_with("subscription ")
            || (line.starts_with("amp ") && line.contains(" subscription:"))
        {
            subscription = Some(line);
        } else if line.starts_with("signed in as ")
            || line.starts_with("individual credits:")
            || line.starts_with("workspace ")
            || line.contains("usage paid by your enterprise")
        {
            signed_in = true;
        }
    }
    if tier.is_empty() {
        if let Some(line) = subscription.filter(|s| s.contains("remaining")) {
            for (slot, label) in [("other", "% other usage"), ("orb", "% orb usage")] {
                if let Some((prefix, _)) = line.split_once(label) {
                    let token = prefix
                        .split_whitespace()
                        .next_back()
                        .ok_or(Failure::InvalidResponse)?;
                    tier.push(Metric::ratio(
                        slot,
                        number(token)?,
                        100.0,
                        period_end(line),
                    )?);
                }
            }
        }
    }
    if let Some(metric) = free {
        tier.insert(0, metric);
    }
    if tier.is_empty() {
        return Err(if signed_in {
            Failure::Unavailable
        } else {
            Failure::InvalidResponse
        });
    }
    Ok(tier)
}

fn dollars(text: &str, separator: &str) -> Option<(f64, f64)> {
    let (ratio, _) = text.split_once(" remaining")?;
    let (left, total) = ratio.split_once(separator)?;
    Some((
        number(left.strip_prefix('$')?).ok()?,
        number(total.trim().strip_prefix('$')?).ok()?,
    ))
}

fn orb_hours(text: &str, ends: Option<NaiveDate>) -> Option<Metric> {
    let (_, suffix) = text.split_once("orb usage ")?;
    let (left, suffix) = suffix.split_once("h of ")?;
    let (total, _) = suffix.split_once("h a1.small orb hours remaining")?;
    Metric::ratio("orb", number(left).ok()?, number(total).ok()?, ends).ok()
}

fn period_end(line: &str) -> Option<NaiveDate> {
    let (_, period) = line.split_once("period ")?;
    let (start, end) = period.split_once(" to ")?;
    let start = start.parse::<NaiveDate>().ok()?;
    let end = end
        .split_whitespace()
        .next()?
        .trim_end_matches(',')
        .parse()
        .ok()?;
    (end > start).then_some(end)
}
