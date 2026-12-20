//! `JetBrains` AI quota XML options and monthly quota JSON parsing.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde_json::Value;

use super::{Quota, UNITS_PER_CREDIT, iso_reset};
use crate::Failure;

const MAX_XML: u64 = 1024 * 1024;

fn amount(value: Option<&Value>) -> Option<f64> {
    let number = match value? {
        Value::String(text) => text.parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn xml_topup(value: Option<&Value>) -> Option<f64> {
    let topup = value?.as_object()?;
    let maximum = amount(topup.get("maximum"))?;
    let available = amount(topup.get("available"))?;
    (maximum > 0.0 && available >= 0.0).then_some(available.min(maximum) / UNITS_PER_CREDIT)
}

fn xml_quota(raw: &str) -> Result<(f64, f64, Option<f64>), Failure> {
    let value: Value = serde_json::from_str(raw).map_err(|_| Failure::InvalidResponse)?;
    let object = value.as_object().ok_or(Failure::InvalidResponse)?;
    let tariff = object.get("tariffQuota").and_then(Value::as_object);
    let monthly = tariff.and_then(|quota| {
        let used = amount(quota.get("current"))?;
        let maximum = amount(quota.get("maximum"))?;
        (used >= 0.0 && maximum >= 0.0).then_some((used, maximum, quota))
    });
    let (used, maximum, available) = if let Some((used, maximum, quota)) = monthly {
        (used, maximum, amount(quota.get("available")))
    } else {
        let used = amount(object.get("current")).ok_or(Failure::InvalidResponse)?;
        let maximum = amount(object.get("maximum")).ok_or(Failure::InvalidResponse)?;
        (used, maximum, None)
    };
    if used < 0.0 || maximum <= 0.0 {
        return Err(Failure::InvalidResponse);
    }
    let remaining = available.map_or_else(
        || (maximum - used).max(0.0),
        |left| left.clamp(0.0, maximum),
    );
    Ok((remaining, maximum, xml_topup(object.get("topUpQuota"))))
}

fn xml_refill(raw: Option<&str>) -> Option<i64> {
    let value: Value = serde_json::from_str(raw?).ok()?;
    iso_reset(value.get("next")?.as_str()?)
}

fn xml_options(text: &str) -> Result<(String, Option<String>), Failure> {
    let parsing = roxmltree::ParsingOptions {
        allow_dtd: false,
        nodes_limit: 100_000,
    };
    let document = roxmltree::Document::parse_with_options(text, parsing)
        .map_err(|_| Failure::InvalidResponse)?;
    let component = document
        .descendants()
        .find(|node| {
            node.is_element()
                && node.tag_name().name() == "component"
                && node.attribute("name") == Some("AIAssistantQuotaManager2")
        })
        .ok_or(Failure::InvalidResponse)?;
    let option = |name: &str| {
        component
            .children()
            .filter(|node| {
                node.is_element()
                    && node.tag_name().name() == "option"
                    && node.attribute("name") == Some(name)
            })
            .find_map(|node| node.attribute("value").map(str::to_owned))
    };
    let quota = option("quotaInfo")
        .filter(|raw| !raw.is_empty())
        .ok_or(Failure::InvalidResponse)?;
    Ok((quota, option("nextRefill")))
}

pub(super) fn read_quota(home: &Path, path: &Path) -> Result<Quota, Failure> {
    super::super::local::check(home, path)?;
    let mut limited = File::open(path)?.take(MAX_XML + 1);
    let mut bytes = Vec::new();
    limited.read_to_end(&mut bytes)?;
    let limit = usize::try_from(MAX_XML).map_err(|_| Failure::InvalidResponse)?;
    if bytes.len() > limit {
        return Err(Failure::InvalidResponse);
    }
    let text = String::from_utf8(bytes).map_err(|_| Failure::InvalidResponse)?;
    let (raw_quota, raw_refill) = xml_options(&text)?;
    let (remaining, total, topup) = xml_quota(&raw_quota)?;
    Ok(Quota {
        remaining,
        total,
        topup,
        reset: xml_refill(raw_refill.as_deref()),
    })
}
