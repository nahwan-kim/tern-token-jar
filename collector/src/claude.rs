use std::collections::{HashMap, HashSet};
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{Failure, cli, emit, emit_result, now, profiles, quota};

// Deserialize only the quota fields. In particular, never retain session, workspace or transcript data.
#[derive(Deserialize)]
struct StatusLine {
    rate_limits: Option<Limits>,
}

#[derive(Default, Deserialize, Serialize)]
struct Limits {
    five_hour: Option<Usage>,
    seven_day: Option<Usage>,
}

#[derive(Deserialize, Serialize)]
struct Usage {
    used_percentage: f64,
    resets_at: Option<u64>,
}

#[derive(Deserialize, Serialize)]
struct Snapshot {
    received_at: u64,
    limits: Limits,
}

impl Limits {
    fn valid(&self) -> bool {
        [self.five_hour.as_ref(), self.seven_day.as_ref()]
            .into_iter()
            .flatten()
            .all(|w| {
                (0.0..=100.0).contains(&w.used_percentage)
                    && w.resets_at.is_none_or(|t| t <= 253_402_300_799)
            })
    }

    fn current(&self, at: u64) -> impl Iterator<Item = (&'static str, u32, &Usage)> {
        [
            ("five_hour", 300, self.five_hour.as_ref()),
            ("seven_day", 10080, self.seven_day.as_ref()),
        ]
        .into_iter()
        .filter_map(move |(slot, minutes, window)| {
            let w = window?;
            w.resets_at
                .is_none_or(|t| t > at)
                .then_some((slot, minutes, w))
        })
    }
}

fn home() -> io::Result<PathBuf> {
    env::home_dir()
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

fn directory(home: &Path, create: bool) -> io::Result<PathBuf> {
    let path = home.join(".tern-token-jar-claude");
    if create {
        #[cfg(unix)]
        let created = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path)
        };
        #[cfg(not(unix))]
        let created = fs::create_dir(&path);
        if let Err(error) = created {
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
    }
    let meta = fs::symlink_metadata(&path)?;
    if !meta.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != fs::metadata(home)?.uid() || meta.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(path)
}

fn label(id: &str) -> String {
    if id == "default" {
        "기본".into()
    } else {
        format!("설정 {:.6}", id.trim_start_matches('p'))
    }
}

fn config_path(path: &Path) -> io::Result<PathBuf> {
    if !path.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    match path.canonicalize() {
        Ok(resolved) => Ok(resolved),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(path.components().collect()),
        Err(e) => Err(e),
    }
}

pub(super) fn capture() -> io::Result<()> {
    const MAX: u64 = 1_048_576;
    let mut bytes = Vec::new();
    let mut input = io::stdin().take(MAX + 1);
    input.read_to_end(&mut bytes)?;
    if input.limit() == 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let line: StatusLine =
        serde_json::from_slice(&bytes).map_err(|_| io::ErrorKind::InvalidData)?;
    let limits = line.rate_limits.unwrap_or_default();
    if !limits.valid() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let home = home()?;
    let default = config_path(&home.join(".claude"))?;
    let config = env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(|value| config_path(Path::new(&value)))
        .transpose()?;
    let config = config.as_deref().unwrap_or(&default);
    let id = profiles::source(config, None, config == default, false).id;
    let snapshot = Snapshot {
        received_at: now()?,
        limits,
    };
    // A new session has no limits before its first response. Do not erase a sibling's report.
    let mut windows = snapshot.limits.current(snapshot.received_at).peekable();
    if windows.peek().is_none() {
        return writeln!(io::stdout().lock(), "Claude {} · 한도 대기 중", label(&id));
    }
    let dir = directory(&home, true)?;
    // Concurrent sessions publish one complete report per configuration, never a shared index.
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(&mut file, &snapshot)?;
    file.persist(dir.join(&id)).map_err(|error| error.error)?;
    let mut out = io::stdout().lock();
    write!(out, "Claude {}", label(&id))?;
    for (_, minutes, usage) in windows {
        let period = if minutes == 300 { "5시간" } else { "주간" };
        write!(out, " · {period} {}% 사용", usage.used_percentage)?;
    }
    writeln!(out)
}

fn discover() -> io::Result<Vec<(String, PathBuf)>> {
    let dir = match directory(&home()?, false) {
        Ok(dir) => dir,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if id == "default"
            || id
                .strip_prefix('p')
                .is_some_and(|s| s.len() == 24 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            entries.push((id, entry.path()));
        }
    }
    entries.sort();
    Ok(entries)
}

fn result(path: &Path) -> Result<Value, Failure> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err(Failure::InvalidResponse);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.mode() & 0o077 != 0 {
            return Err(Failure::ProfilePermissions);
        }
    }
    let data: Snapshot = serde_json::from_reader(File::open(path)?.take(4097))?;
    let at = now()?;
    if data.received_at > at || !data.limits.valid() {
        return Err(Failure::InvalidResponse);
    }
    let windows = windows(&data.limits, at)?;
    let status = if at - data.received_at >= 300 {
        "stale"
    } else {
        "ok"
    };
    Ok(json!({"status": status, "collected_at": data.received_at, "windows": windows}))
}

fn windows(limits: &Limits, at: u64) -> Result<Vec<Value>, Failure> {
    let windows: Vec<_> = limits.current(at).map(|(slot, minutes, usage)| json!({
        "group": "Claude", "slot": slot, "minutes": minutes, "used_percent": usage.used_percentage,
        "resets_at": usage.resets_at,
    })).collect();
    if windows.is_empty() {
        return Err(Failure::Unavailable);
    }
    Ok(windows)
}

// Read only the identity field from the validated settings file, never the credential store.
// An unknown identity is not evidence that two profiles share a login.
fn account_key(config: &Path) -> Option<(String, Option<String>)> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(rename = "oauthAccount")]
        account: Identity,
    }
    #[derive(Deserialize)]
    struct Identity {
        #[serde(rename = "accountUuid")]
        uuid: String,
        #[serde(rename = "organizationUuid")]
        organization: Option<String>,
    }

    const MAX: u64 = 16 * 1024 * 1024;
    let file = File::open(config).ok()?;
    if file.metadata().ok()?.len() > MAX {
        return None;
    }
    let settings: Settings = serde_json::from_reader(io::BufReader::new(file.take(MAX))).ok()?;
    let valid = |s: &str| !s.is_empty() && s.len() <= 128;
    let uuid = settings.account.uuid.trim();
    let org = settings.account.organization.as_deref().map(str::trim);
    if !valid(uuid) || org.is_some_and(|s| !valid(s)) {
        return None;
    }
    Some((uuid.to_owned(), org.map(str::to_owned)))
}

struct LiveProfile {
    profile: profiles::Profile,
    alternatives: Vec<profiles::Profile>,
}

// Account management needs every live folder by exact id, including blocked profiles
// and duplicate-identity siblings. It never uses the status-line snapshot fallback.
pub(super) fn discover_all(home: &Path) -> io::Result<Vec<profiles::Profile>> {
    let hidden = HashSet::new();
    let mut all = Vec::new();
    for group in live_profiles(home, &hidden)? {
        all.push(group.profile);
        all.extend(group.alternatives);
    }
    Ok(all)
}

fn live_profiles(home: &Path, hidden: &HashSet<String>) -> io::Result<Vec<LiveProfile>> {
    let default = home.join(".claude");
    let home_key = home.canonicalize()?;
    let mut siblings = Vec::new();
    for entry in fs::read_dir(home)? {
        let path = entry?.path();
        if profiles::suffix(&path, ".claude-").is_some() {
            siblings.push(path);
        }
    }
    siblings.sort();
    let mut found: Vec<LiveProfile> = Vec::new();
    let mut seen = HashSet::new();
    let mut accounts = HashMap::new();
    let configured = cli::configured_home(home, "CLAUDE_CONFIG_DIR");
    for path in std::iter::once(default.clone())
        .chain(configured)
        .chain(siblings)
    {
        let key = path.canonicalize().unwrap_or_else(|_| path.clone());
        if key == home_key || seen.contains(&key) {
            continue;
        }
        let primary = path == default;
        let config = if primary { home } else { &path }.join(".claude.json");
        let credentials = path.join(".credentials.json");
        // A dangling link is present and must go through the same marker checks.
        let missing = |path: &Path| {
            fs::symlink_metadata(path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        };
        let has_config = !missing(&config);
        if !has_config && missing(&credentials) {
            continue;
        }
        let mut identity = None;
        let login =
            cli::login(home, &path, cli::Marker::KeyringAllowed(&credentials)).and_then(|valid| {
                if !valid || !has_config {
                    return Ok(valid);
                }
                if !cli::login(home, &path, cli::Marker::Config(&config))? {
                    return Ok(false);
                }
                identity = account_key(&config);
                Ok(true)
            });
        if matches!(login, Ok(false)) {
            continue;
        }
        let name = profiles::suffix(&key, ".claude-").filter(|_| key.parent() == Some(&home_key));
        let mut profile = profiles::source(&key, name, primary, false);
        seen.insert(key);
        profile.path = path;
        profile.blocked = login.err();
        // Hidden directories remain manageable but cannot claim a visible login.
        if let Some(id) = identity.filter(|_| !hidden.contains(&profile.id)) {
            let index = *accounts.entry(id).or_insert(found.len());
            if let Some(existing) = found.get_mut(index) {
                existing.alternatives.push(profile);
                continue;
            }
        }
        found.push(LiveProfile {
            profile,
            alternatives: Vec::new(),
        });
    }
    Ok(found)
}

#[derive(Deserialize)]
struct PlanWindow {
    utilization: Option<f64>,
    percent: Option<f64>,
    utilization_precise: Option<f64>,
    percent_precise: Option<f64>,
    resets_at: Option<String>,
}

fn plan_window(value: &Value) -> Result<Option<Usage>, Failure> {
    let raw = PlanWindow::deserialize(value)?;
    let precise = raw.utilization_precise.or(raw.percent_precise);
    let Some(used) = raw.utilization.or(raw.percent).or(precise) else {
        return Ok(None);
    };
    let used_percentage = if used >= 100.0 {
        used
    } else {
        precise.unwrap_or(used)
    };
    if !(0.0..=100.0).contains(&used) || !(0.0..=100.0).contains(&used_percentage) {
        return Err(Failure::InvalidResponse);
    }
    Ok(Some(Usage {
        used_percentage,
        resets_at: raw
            .resets_at
            .as_deref()
            .map(quota::reset_time)
            .transpose()?,
    }))
}

fn nonempty(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

// Never pass a server-supplied display name or scope key to the widget.
fn scope_label(scope: &str) -> String {
    match scope.to_ascii_lowercase().as_str() {
        "fable" => "Fable".into(),
        "opus" => "Opus".into(),
        "sonnet" => "Sonnet".into(),
        "haiku" => "Haiku".into(),
        "cowork" => "Cowork".into(),
        "oauth_apps" => "OAuth Apps".into(),
        other => {
            let hash = format!("{:x}", Sha256::digest(other));
            format!("Group {hash:.12}")
        }
    }
}

fn plan_windows(plan: &Value, at: u64) -> Result<Vec<Value>, Failure> {
    let fields = plan.as_object().ok_or(Failure::InvalidResponse)?;
    let mut windows = Vec::new();
    let mut seen = HashSet::new();
    let mut invalid = false;
    let mut add = |group: &str, slot: &str, minutes: Option<u32>, value: &Value| {
        if value.is_null() {
            return;
        }
        let key = (group.to_owned(), slot.to_owned());
        if seen.contains(&key) {
            return;
        }
        // A malformed optional meter must not discard unrelated valid quotas.
        let usage = match plan_window(value) {
            Ok(Some(usage)) => usage,
            Ok(None) => return,
            Err(_) => {
                invalid = true;
                return;
            }
        };
        if usage.resets_at.is_none_or(|t| t > at) {
            seen.insert(key);
            let rank = match (group, slot) {
                ("Claude", "five_hour") => 0,
                ("Claude", "seven_day") => 1,
                _ => 2,
            };
            windows.push((
                rank,
                json!({
                    "group": group, "slot": slot, "minutes": minutes,
                    "used_percent": usage.used_percentage, "resets_at": usage.resets_at,
                }),
            ));
        }
    };

    // Keep the original preference keys. get_usage can report the same window
    // in both formats, including an unused scoped limit with is_active=false.
    for (slot, minutes) in [("five_hour", 300), ("seven_day", 10080)] {
        if let Some(value) = fields.get(slot) {
            add("Claude", slot, Some(minutes), value);
        }
    }
    let entries = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    for entry in entries("limits") {
        let (slot, minutes) = match entry.get("group").and_then(Value::as_str) {
            Some("weekly") => ("seven_day", 10080),
            Some("session" | "five_hour") => ("five_hour", 300),
            _ => match entry.get("kind").and_then(Value::as_str) {
                Some("weekly_all" | "weekly_scoped") => ("seven_day", 10080),
                Some("five_hour" | "session") => ("five_hour", 300),
                _ => continue,
            },
        };
        let scope = ["/scope_key", "/scope/model/display_name", "/scope/model/id"]
            .into_iter()
            .find_map(|path| nonempty(entry.pointer(path)?.as_str()?));
        if scope.is_none() && entry.get("kind").and_then(Value::as_str) == Some("weekly_scoped") {
            continue;
        }
        let group = scope.map_or_else(|| "Claude".to_owned(), scope_label);
        add(&group, slot, Some(minutes), entry);
    }
    for entry in entries("model_scoped") {
        if let Some(model) = entry
            .get("display_name")
            .and_then(Value::as_str)
            .and_then(nonempty)
        {
            add(&scope_label(model), "seven_day", Some(10080), entry);
        }
    }
    for (key, value) in fields {
        if let Some(scope) = key
            .strip_prefix("seven_day_")
            .and_then(nonempty)
            .filter(|_| value.is_object())
        {
            add(&scope_label(scope), "seven_day", Some(10080), value);
        }
    }
    if let Some(extra) = fields
        .get("extra_usage")
        .filter(|v| v.get("is_enabled") == Some(&Value::Bool(true)))
    {
        add("Claude", "extra_usage", None, extra);
    }
    if windows.is_empty() {
        return Err(if invalid {
            Failure::InvalidResponse
        } else {
            Failure::Unavailable
        });
    }
    windows.sort_by_key(|(rank, _)| *rank);
    Ok(windows.into_iter().map(|(_, window)| window).collect())
}

// A missing or gated offer does not establish a zero balance. Keep this optional
// so a change in the promotion schema cannot invalidate the regular quotas.
fn reset_credits(plan: &Value, at: u64) -> Option<Vec<Value>> {
    #[derive(Deserialize)]
    struct Offer {
        eligible: Option<bool>,
        grants: Vec<Grant>,
    }
    #[derive(Deserialize)]
    struct Grant {
        id: String,
        resets_left: u32,
        ends_at: Option<String>,
        clears: Option<Vec<String>>,
    }

    let offer = Offer::deserialize(plan.get("cedar_ember")?).ok()?;
    if offer.grants.is_empty() && offer.eligible != Some(true) {
        return None;
    }
    let mut ids = HashSet::new();
    let mut credits = Vec::new();
    for grant in offer.grants {
        if grant.id.trim().is_empty() || !ids.insert(grant.id) {
            return None;
        }
        let expiry = grant
            .ends_at
            .as_deref()
            .map(quota::reset_time)
            .transpose()
            .ok()?;
        if grant.resets_left == 0 || expiry.is_some_and(|end| end <= at) {
            continue;
        }
        let fable = grant.clears.is_some_and(|kinds| {
            !kinds.is_empty() && !kinds.iter().any(|kind| kind == "seven_day")
        });
        credits.push(json!({"left":grant.resets_left,"expires_at":expiry,"fable":fable}));
    }
    Some(credits)
}

fn decode(bytes: &[u8]) -> Result<Value, Failure> {
    for event in serde_json::Deserializer::from_slice(bytes).into_iter::<Value>() {
        let event = event?;
        if event.get("type").and_then(Value::as_str) != Some("control_response")
            || event
                .pointer("/response/request_id")
                .and_then(Value::as_str)
                != Some("quota")
        {
            continue;
        }
        let data = event
            .pointer("/response/response")
            .ok_or(Failure::InvalidResponse)?;
        if event.pointer("/response/subtype").and_then(Value::as_str) != Some("success")
            || data
                .pointer("/session/total_cost_usd")
                .and_then(Value::as_f64)
                != Some(0.0)
        {
            return Err(Failure::InvalidResponse);
        }
        match data.get("rate_limits_available").and_then(Value::as_bool) {
            Some(false) => return Err(Failure::LoginRequired),
            None => return Err(Failure::InvalidResponse),
            Some(true) => {}
        }
        let plan = data
            .get("rate_limits")
            .filter(|v| !v.is_null())
            .ok_or(Failure::Failed)?;
        let at = now()?;
        let credits = reset_credits(plan, at);
        let windows = plan_windows(plan, at)?;
        return Ok(
            json!({"status":"ok", "collected_at":at, "windows":windows, "reset_credits":credits}),
        );
    }
    Err(Failure::InvalidResponse)
}

async fn usage(program: &Path, home: &Path, profile: &profiles::Profile) -> Result<Value, Failure> {
    // SDK control request only: no user turn, local transcript scan or project hooks.
    const REQUEST: &[u8] = br#"{"type":"control_request","request_id":"quota","request":{"subtype":"get_usage","skip_behaviors":true}}
"#;
    let output = cli::run(program, home, 1024 * 1024, Some(REQUEST), |command| {
        command
            .args([
                "--safe-mode",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "-p",
            ])
            .env("DISABLE_TELEMETRY", "1")
            .env("DISABLE_ERROR_REPORTING", "1")
            .env("DISABLE_AUTOUPDATER", "1");
        #[cfg(target_os = "macos")]
        command.env("PATH", "/usr/bin:/bin");
        if profile.id != "default" {
            command.env("CLAUDE_CONFIG_DIR", &profile.path);
        }
    })
    .await?;
    if !output.status.success() {
        return Err(Failure::Failed);
    }
    decode(&output.stdout)
}

pub(super) async fn query(hidden: &HashSet<String>) -> io::Result<()> {
    let Some(home) = cli::home() else {
        return emit(&json!({"status":"discovery_failed"}));
    };
    let Some(program) = cli::executable(&home, "claude") else {
        return read(hidden);
    };
    let Ok(groups) = live_profiles(&home, hidden) else {
        return emit(&json!({"status":"discovery_failed"}));
    };
    if groups.is_empty() {
        return read(hidden);
    }
    let profiles: Vec<_> = groups.iter().map(|group| &group.profile).collect();
    emit(&json!({"provider":"claude", "profiles":profiles, "live":true}))?;
    let tools = Arc::new((program, home));
    let jobs = groups
        .into_iter()
        .filter(|group| !hidden.contains(&group.profile.id))
        .map(|group| {
            let tools = Arc::clone(&tools);
            async move {
                let (program, home) = &*tools;
                let LiveProfile {
                    mut profile,
                    alternatives,
                } = group;
                if let Some(error) = profile.blocked.take() {
                    return (profile.id, Err(error));
                }
                // Bound the whole account below the widget's 20-second per-result deadline.
                let result = tokio::time::timeout(Duration::from_secs(18), async {
                    let mut result = usage(program, home, &profile).await;
                    for alternate in alternatives {
                        if result.is_ok() {
                            break;
                        }
                        result = usage(program, home, &alternate).await;
                    }
                    result
                })
                .await
                .unwrap_or(Err(Failure::TimedOut));
                (profile.id, result)
            }
        });
    cli::ordered(jobs, |(id, result)| emit_result(&id, None, result)).await
}

fn read(hidden: &HashSet<String>) -> io::Result<()> {
    let Ok(entries) = discover() else {
        return emit(&json!({"status":"discovery_failed"}));
    };
    let profiles: Vec<_> = entries
        .iter()
        .map(|(id, _)| json!({"id":id, "label":label(id), "active":false}))
        .collect();
    if entries.is_empty() {
        return emit(&json!({"provider":"claude", "profiles":[], "status":"awaiting_statusline"}));
    }
    emit(&json!({"provider":"claude", "profiles":profiles}))?;
    for (id, path) in entries {
        if hidden.contains(&id) {
            continue;
        }
        emit_result(&id, None, result(&path))?;
    }
    Ok(())
}
