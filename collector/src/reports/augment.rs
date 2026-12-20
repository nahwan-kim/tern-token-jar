//! Auggie reports the current balance and either a monthly or explicit total.
use chrono::NaiveDate;

use super::{Metric, number};
use crate::Failure;

fn credits(text: &str) -> Result<f64, Failure> {
    let token = text
        .split_whitespace()
        .next_back()
        .ok_or(Failure::InvalidResponse)?;
    if token.contains('.') || (token.len() > 1 && token.starts_with('0')) {
        return Err(Failure::InvalidResponse);
    }
    number(token)
}

pub(super) fn parse(text: &str) -> Result<Vec<Metric>, Failure> {
    let mut remaining = None;
    let mut monthly = None;
    let mut explicit_total = None;
    let mut ends_on = None;
    for line in text.lines().map(str::trim) {
        if let Some((_, date)) = line.split_once("billing cycle (ends ") {
            ends_on = date
                .split_once(')')
                .and_then(|(s, _)| NaiveDate::parse_from_str(s, "%m/%d/%Y").ok());
        } else if let Some((usage, _)) = line.split_once(" credits used") {
            let (left, used) = usage
                .split_once(" remaining")
                .ok_or(Failure::InvalidResponse)?;
            let (consumed, limit) = used.rsplit_once('/').ok_or(Failure::InvalidResponse)?;
            let total = credits(limit)?;
            let balance = credits(left)?;
            if (balance + credits(consumed)? - total).abs() >= 1.0 {
                return Err(Failure::InvalidResponse);
            }
            remaining = Some(balance);
            explicit_total = Some(total);
        } else if let Some((left, _)) = line.split_once(" credits remaining") {
            remaining = Some(credits(left)?);
        } else if let Some((amount, unit)) = line.split_once(" credits") {
            if unit
                .trim_start()
                .strip_prefix('/')
                .is_some_and(|p| p.trim() == "month")
                || (amount.starts_with("Max Plan ") && unit.trim().is_empty())
            {
                monthly = Some(credits(amount)?);
            }
        }
    }
    if remaining.is_none() && monthly.is_none() && ends_on.is_none() {
        return Err(Failure::InvalidResponse);
    }
    let left = remaining.ok_or(Failure::Unavailable)?;
    let total = explicit_total.or(monthly).ok_or(Failure::Unavailable)?;
    Ok(vec![Metric::ratio("credits", left, total, ends_on)?])
}
