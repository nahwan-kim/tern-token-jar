use std::collections::HashSet;
use std::env;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines, Take};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::{Failure, profiles::Profile, quota};

// Keep the login fingerprint in memory. Account metadata never enters a card or preferences.
fn fingerprint(account: &Value, info: &Value) -> Option<String> {
    let user = account
        .get("userId")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| info.get("email").and_then(Value::as_str))?;
    if user.trim().is_empty() {
        return None;
    }
    let workspace = info
        .get("workspaceName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let plan = info
        .get("planType")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let digest = Sha256::new()
        .chain_update(user.trim().to_ascii_lowercase())
        .chain_update([0])
        .chain_update(workspace)
        .chain_update([0])
        .chain_update(plan)
        .finalize();
    Some(format!("{digest:x}"))
}

#[derive(Default)]
pub(super) struct Logins {
    seen: HashSet<String>,
    pub(super) current: Option<String>,
}

pub(super) fn executable() -> Result<PathBuf, Failure> {
    let path = env::var_os("PATH").ok_or(Failure::MissingCli)?;
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
        .ok_or(Failure::MissingCli)
}

struct Session {
    stdin: ChildStdin,
    lines: Lines<BufReader<Take<ChildStdout>>>,
}

impl Session {
    async fn send(&mut self, message: &Value) -> Result<(), Failure> {
        let mut bytes = serde_json::to_vec(message)?;
        bytes.push(b'\n');
        self.stdin.write_all(&bytes).await?;
        Ok(())
    }

    async fn request(&mut self, message: &Value) -> Result<Value, Failure> {
        self.send(message).await?;
        while let Some(line) = self.lines.next_line().await? {
            let mut reply: Value = serde_json::from_str(&line)?;
            if reply.get("id") != message.get("id") || reply.get("method").is_some() {
                continue;
            }
            if let Some(error) = reply.get("error") {
                return Err(match error.get("code").and_then(Value::as_i64) {
                    Some(401) => Failure::LoginRequired,
                    _ => Failure::Failed,
                });
            }
            return reply
                .get_mut("result")
                .filter(|v| v.is_object())
                .map(Value::take)
                .ok_or(Failure::InvalidResponse);
        }
        Err(Failure::Failed)
    }

    async fn read(mut self, logins: &mut Logins) -> Result<Value, Failure> {
        self.request(&json!({
            "id": 1, "method": "initialize",
            "params": {"clientInfo": {
                "name": "tern_token_jar", "title": "Token Jar for Tern",
                "version": env!("CARGO_PKG_VERSION")
            }}
        }))
        .await?;
        self.send(&json!({"method": "initialized"})).await?;
        let account = self
            .request(&json!({
                "id": 2, "method": "account/read", "params": {"refreshToken": false}
            }))
            .await?;
        match account.get("account") {
            Some(Value::Null) => return Err(Failure::LoginRequired),
            Some(info) => match info.get("type").and_then(Value::as_str) {
                Some("chatgpt") => {
                    logins.current = fingerprint(&account, info);
                    if logins
                        .current
                        .as_ref()
                        .is_some_and(|id| logins.seen.contains(id))
                    {
                        return Err(Failure::Duplicate);
                    }
                }
                Some(_) => return Err(Failure::UnsupportedAccount),
                None => return Err(Failure::InvalidResponse),
            },
            None => return Err(Failure::InvalidResponse),
        }
        let limits = self
            .request(&json!({
                "id": 3, "method": "account/rateLimits/read", "params": null
            }))
            .await?;
        let windows = quota::decode(&limits)?;
        let at = crate::now()?;
        Ok(json!({"status":"ok", "collected_at":at, "windows":windows,
            "codex_reset":reset_summary(&limits, at)}))
    }
}

fn integer(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

// The details can be partial. Only the account summary establishes the balance.
fn reset_summary(limits: &Value, at: u64) -> Option<Value> {
    let summary = limits.get("rateLimitResetCredits")?;
    let count = integer(
        summary
            .get("availableCount")
            .or_else(|| summary.get("available_count"))?,
    )?;
    let mut expiry = None;
    if count > 0 {
        for credit in summary
            .get("credits")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if credit
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(|s| s != "available")
            {
                continue;
            }
            let end = ["expiresAt", "expires_at", "resetsAt", "resetAt", "reset_at"]
                .iter()
                .find_map(|key| {
                    let raw = credit.get(*key)?;
                    integer(raw)
                        .map(|n| if n > 100_000_000_000 { n / 1000 } else { n })
                        .or_else(|| quota::reset_time(raw.as_str()?).ok())
                });
            if let Some(end) = end.filter(|&t| t > at && t <= 253_402_300_799) {
                expiry = Some(expiry.map_or(end, |previous: u64| previous.min(end)));
            }
        }
    }
    Some(json!({"left":count,"expires_at":expiry}))
}

pub(super) async fn collect(profile: &Profile, logins: &mut Logins) -> Result<Value, Failure> {
    logins.current = None;
    let program = executable()?;
    let cwd = tempfile::tempdir()?;
    let mut command = Command::new(program);
    crate::reports::strip_api_env(&mut command);
    for key in [
        "OPENAI_API_KEY",
        "OPENAI_ACCESS_TOKEN",
        "CODEX_API_KEY",
        "CODEX_ACCESS_TOKEN",
        "CODEX_AUTH",
        "CODEX_REFRESH_TOKEN_URL_OVERRIDE",
        "OPENAI_BASE_URL",
    ] {
        command.env_remove(key);
    }
    if profile.file_only {
        command.args(["-c", "cli_auth_credentials_store=\"file\""]);
    }
    let mut child = command
        .env("CODEX_HOME", &profile.path)
        .arg("app-server")
        .current_dir(cwd.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let session = Session {
        stdin: child.stdin.take().ok_or(Failure::Failed)?,
        lines: BufReader::new(child.stdout.take().ok_or(Failure::Failed)?.take(1_048_576)).lines(),
    };
    let result = timeout(Duration::from_secs(10), session.read(logins)).await;
    // Closing stdin requests a normal shutdown. Reap unresponsive servers too.
    if let Ok(status) = timeout(Duration::from_millis(500), child.wait()).await {
        if !status?.success() && matches!(result, Ok(Ok(_))) {
            return Err(Failure::Failed);
        }
    } else {
        child.kill().await?;
    }
    let reply = result.map_err(|_| Failure::TimedOut)??;
    if let Some(id) = &logins.current {
        logins.seen.insert(id.clone());
    }
    Ok(reply)
}
