use std::fs;
use std::path::Path;

use crate::{
    Failure, cli,
    profiles::{self, Profile},
};

pub(super) const FILE_STORE: &str = "AGY_CLI_FORCE_FILE_TOKEN_STORAGE";

#[cfg(target_os = "macos")]
async fn keychain_login() -> Result<bool, Failure> {
    use std::{process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};
    // No -w or -g: check existence only. Never capture attributes or credentials.
    let mut command = Command::new("/usr/bin/security");
    crate::reports::strip_api_env(&mut command);
    command
        .args(["find-generic-password", "-s", "gemini", "-a", "antigravity"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match timeout(Duration::from_secs(5), command.status())
        .await
        .map_err(|_| Failure::TimedOut)??
        .code()
    {
        Some(0) => Ok(true),
        Some(44) => Ok(false),
        _ => Err(Failure::Failed),
    }
}

fn file_login(home: &Path, path: &Path) -> Result<bool, Failure> {
    let marker = path
        .join(".gemini")
        .join("antigravity-cli")
        .join("antigravity-oauth-token");
    cli::login(home, path, cli::Marker::Required(&marker))
}

pub(super) async fn discover(home: &Path) -> Result<Vec<Profile>, Failure> {
    let mut profiles = Vec::new();
    #[cfg(target_os = "macos")]
    let file_only = std::env::var_os(FILE_STORE).as_deref() == Some(std::ffi::OsStr::new("1"));
    #[cfg(target_os = "macos")]
    let primary = if file_only {
        file_login(home, home)
    } else {
        keychain_login().await
    };
    #[cfg(not(target_os = "macos"))]
    let (file_only, primary) = (true, file_login(home, home));
    if !matches!(primary, Ok(false)) {
        let mut profile = profiles::source(home, None, true, file_only);
        profile.blocked = primary.err();
        profiles.push(profile);
    }
    let mut named = Vec::new();
    for entry in fs::read_dir(home)? {
        let path = entry?.path();
        if profiles::suffix(&path, ".agy-").is_some_and(|s| s.len() <= 64) {
            named.push(path);
        }
    }
    named.sort();
    for path in named {
        let login = file_login(home, &path);
        if matches!(login, Ok(false)) {
            continue;
        }
        let mut profile = profiles::source(&path, profiles::suffix(&path, ".agy-"), false, true);
        profile.blocked = login.err();
        profiles.push(profile);
    }
    Ok(profiles)
}
