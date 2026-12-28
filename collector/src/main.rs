//! One host refresh. Only normalized quota data goes to stdout.

/// Interactive account login and logout on a terminal.
pub mod account;
/// Discovery of existing Antigravity sign-ins.
pub mod agy_profiles;
/// Zero-turn Antigravity quota decoding.
pub mod agy_usage;
/// Transport for the official Antigravity CLI.
pub mod antigravity;
/// Claude Code plan limits and local status line snapshots.
pub mod claude;
/// Shared, bounded quota commands.
pub mod cli;
/// Transport for the official Codex app-server.
pub mod codex;
/// Grok Build plan usage via the official CLI.
pub mod grok;
/// Local Codex home discovery without reading credentials.
pub mod profiles;
/// Conversion of rate-limit buckets to widget windows.
pub mod quota;
/// Active-account and device-local usage reports.
pub mod reports;

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum Failure {
    MissingKey,
    MissingAccount,
    InvalidConfig,
    ApiDenied,
    RateLimited,
    ServiceBusy,
    Partial,
    Duplicate,
    MissingCli,
    MissingData,
    LoginRequired,
    ProfilePermissions,
    UnsupportedAccount,
    Unavailable,
    InvalidResponse,
    TimedOut,
    Failed,
}

impl From<io::Error> for Failure {
    fn from(_: io::Error) -> Self {
        Self::Failed
    }
}

impl From<serde_json::Error> for Failure {
    fn from(_: serde_json::Error) -> Self {
        Self::InvalidResponse
    }
}

fn emit(value: &Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, value)?;
    writeln!(out)?;
    out.flush()
}

fn balance(windows: &[quota::BalanceWindow]) -> Result<Value, Failure> {
    Ok(json!({"status": "ok", "collected_at": now()?, "windows": windows}))
}

fn emit_result(id: &str, owner: Option<&str>, result: Result<Value, Failure>) -> io::Result<()> {
    emit_reply(id, owner, result.or_else(serde_json::to_value)?)
}

fn emit_reply(id: &str, owner: Option<&str>, mut reply: Value) -> io::Result<()> {
    let fields = reply.as_object_mut().ok_or(io::ErrorKind::InvalidData)?;
    fields.insert("id".into(), json!(id));
    fields.insert("owner".into(), json!(owner));
    emit(&reply)
}

enum Source {
    Codex,
    Antigravity(PathBuf),
    Grok { program: PathBuf, home: PathBuf },
}

async fn run(provider: &str, hidden: &HashSet<String>) -> io::Result<()> {
    if provider == "claude" {
        return claude::query(hidden).await;
    }
    if reports::supports(provider) {
        return reports::query(provider, hidden).await;
    }
    let missing = || emit(&json!({"provider":provider, "profiles":[], "status":"missing_cli"}));
    let (source, discovered) = if provider == "codex" {
        (Source::Codex, profiles::discover())
    } else {
        let Some(home) = cli::home() else {
            return emit(&json!({"status":"discovery_failed"}));
        };
        if provider == "grok" {
            let Some(program) = cli::executable(&home, "grok") else {
                return missing();
            };
            let profiles = grok::discover(&home);
            (Source::Grok { program, home }, profiles)
        } else {
            let Some(program) = cli::executable(&home, "agy") else {
                return missing();
            };
            (
                Source::Antigravity(program),
                agy_profiles::discover(&home).await,
            )
        }
    };
    let Ok(profiles) = discovered else {
        return emit(&json!({"status": "discovery_failed"}));
    };
    if profiles.is_empty() {
        if matches!(source, Source::Codex) && codex::executable().is_err() {
            return missing();
        }
        return emit(&json!({"provider": provider, "profiles": [], "status": "login_required"}));
    }
    emit(&json!({"provider": provider, "profiles": profiles}))?;
    let source = Arc::new(source);
    let jobs = profiles
        .into_iter()
        .filter(|p| !hidden.contains(&p.id))
        .map(|mut profile| {
            let source = Arc::clone(&source);
            async move {
                let mut owner = None;
                let result = match (profile.blocked.take(), &*source) {
                    (Some(error), _) => Err(error),
                    (None, Source::Codex) => codex::collect(&profile, &mut owner).await,
                    (None, Source::Antigravity(program)) => antigravity::collect(program, &profile)
                        .await
                        .and_then(|windows| balance(&windows)),
                    (None, Source::Grok { program, home }) => {
                        grok::collect(program, home, &profile)
                            .await
                            .and_then(|windows| balance(&windows))
                    }
                };
                (profile.id, owner, result)
            }
        });
    // The first successful profile keeps a login. Later copies of it are duplicates.
    let mut logins = HashSet::new();
    cli::ordered(jobs, |(id, owner, mut result)| {
        if let Some(login) = &owner {
            if logins.contains(login) {
                result = Err(Failure::Duplicate);
            } else if result.is_ok() {
                logins.insert(login.clone());
            }
        }
        emit_result(&id, owner.as_deref(), result)
    })
    .await
}

fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

fn main() -> io::Result<()> {
    // The original no-argument invocation remains Codex. Never accept a path from a window.
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref().and_then(std::ffi::OsStr::to_str) == Some("account") {
        let rest: Vec<_> = args.collect();
        let code = account::run(&rest);
        if code == 0 {
            return Ok(());
        }
        std::process::exit(code);
    }
    if args.next().is_some() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let name = match command.as_deref().map(std::ffi::OsStr::to_str) {
        None => "codex",
        Some(Some(provider @ ("grok" | "antigravity" | "claude" | "claude-statusline"))) => {
            provider
        }
        Some(Some(provider)) if reports::supports(provider) => provider,
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    if name == "claude-statusline" {
        return claude::capture();
    }
    let hidden = serde_json::from_reader(io::stdin().take(1_048_576))
        .map_err(|_| io::ErrorKind::InvalidInput)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(run(name, &hidden))
}
