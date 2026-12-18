use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::{
    Failure, cli,
    profiles::{self, Profile},
    quota::{self, BalanceWindow},
};

// A profile is a Grok home, not an inferred user or team inside its credential store.
pub(super) fn discover(home: &Path) -> Result<Vec<Profile>, Failure> {
    let default = home.join(".grok");
    let mut paths = vec![default.clone()];
    for entry in fs::read_dir(home)? {
        let path = entry?.path();
        if profiles::suffix(&path, ".grok-").is_some_and(|s| s.len() <= 64) {
            paths.push(path);
        }
    }
    // Prefer the known profile name when GROK_HOME is another spelling of that directory.
    paths.sort();
    if let Some(path) = cli::configured_home(home, "GROK_HOME") {
        paths.push(path);
    }
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for path in paths {
        let login = cli::login(home, &path, cli::Marker::Required(&path.join("auth.json")));
        if matches!(login, Ok(false)) {
            continue;
        }
        // Use the resolved directory for deduplication, not for the CLI's Windows path.
        let key = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !seen.insert(key.clone()) {
            continue;
        }
        let name = profiles::suffix(&path, ".grok-").filter(|_| path.parent() == Some(home));
        let mut profile = profiles::source(&key, name, path == default, true);
        profile.path = path;
        profile.blocked = login.err();
        result.push(profile);
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    status: String,
    // Only an explicit null confirms that this is a complete plan report.
    partial_failure: Value,
    used_percent: Option<f64>,
    period: Option<String>,
    resets_at: Option<String>,
}

fn decode(bytes: &[u8]) -> Result<Vec<BalanceWindow>, Failure> {
    let usage: Usage = serde_json::from_slice(bytes)?;
    if usage.status != "ok" || !usage.partial_failure.is_null() {
        return Err(Failure::Unavailable);
    }
    let used = usage.used_percent.ok_or(Failure::Unavailable)?;
    if !(0.0..=100.0).contains(&used) {
        return Err(Failure::InvalidResponse);
    }
    let resets_at = usage
        .resets_at
        .as_deref()
        .map(quota::reset_time)
        .transpose()?;
    if let Some(reset) = resets_at {
        if reset <= crate::now()? {
            return Err(Failure::Unavailable);
        }
    }
    let weekly = usage
        .period
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case("weekly"));
    Ok(vec![BalanceWindow {
        group: "Grok".into(),
        slot: "plan".into(),
        minutes: weekly.then_some(10080),
        remaining_percent: Some(100.0 - used),
        resets_at,
    }])
}

pub(super) async fn collect(
    program: &Path,
    home: &Path,
    profile: &Profile,
) -> Result<Vec<BalanceWindow>, Failure> {
    // With no session ID this is the plan limit, never a transcript or per-turn cost report.
    let output = cli::run(program, home, 128 * 1024, None, |command| {
        command
            .args(["usage", "--json", "--leader-socket"])
            .arg(profile.path.join("leader.sock"))
            .env("GROK_HOME", &profile.path)
            .env("GROK_DISABLE_AUTOUPDATER", "1");
    })
    .await?;
    if output.status.success() {
        return decode(&output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
    if error.contains("not logged in")
        || error.contains("authentication required")
        || error.contains("grok login")
    {
        return Err(Failure::LoginRequired);
    }
    // The CLI can decline a plan report and direct the user to interactive /usage instead.
    if error.contains("`grok usage` can't show your plan's usage here") {
        return Err(Failure::Unavailable);
    }
    Err(Failure::Failed)
}
