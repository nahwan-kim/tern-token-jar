//! Run an allowlisted read-only command with the existing isolated CLI transport.
use super::{alibaba, amp, augment, coderabbit, googleaiultra, higgsfield, kiro};
use crate::{Failure, cli};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Output;

fn plain_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut clean = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' && chars.next_if_eq(&'[').is_some() {
            chars.by_ref().find(|c| ('@'..='~').contains(c));
        } else {
            clean.push(ch);
        }
    }
    clean
}

fn report(provider: &str, output: &Output) -> Result<Value, Failure> {
    let stdout = plain_text(&output.stdout);
    let stderr = plain_text(&output.stderr);
    let clean = if stdout.trim().is_empty() {
        &stderr
    } else {
        &stdout
    };
    let parse = || {
        if !output.status.success() {
            if provider == "googleaiultra"
                && matches!(googleaiultra::parse(clean), Err(Failure::Unavailable))
            {
                return Err(Failure::Unavailable);
            }
            return Err(Failure::Failed);
        }
        let windows = match provider {
            "amp" => amp::parse(clean)?,
            "augment" => augment::parse(clean)?,
            "coderabbit" => return coderabbit::parse(clean),
            "kiro" => return kiro::parse(clean),
            "alibaba" => return alibaba::parse(clean),
            "googleaiultra" => return googleaiultra::parse(clean),
            "higgsfield" => return higgsfield::parse(clean),
            _ => return Err(Failure::InvalidResponse),
        };
        Ok(json!({"windows": windows}))
    };
    parse().map_err(|error| {
        let message = format!("{stdout}\n{stderr}").to_ascii_lowercase();
        if [
            "not signed in",
            "not logged in",
            "not authenticated",
            "unauthenticated",
            "login required",
            "please sign in",
            "please log in",
            "authentication failed",
            "authentication required",
            "unauthorized",
            "no session found",
            "auggie login",
            "amp login",
            "coderabbit auth login",
            "kiro-cli login",
            "bl auth login",
            "higgsfield auth login",
            "session expired",
            "no credential is configured",
        ]
        .iter()
        .any(|s| message.contains(s))
        {
            Failure::LoginRequired
        } else if provider == "higgsfield" && message.contains("no workspace selected") {
            Failure::UnsupportedAccount
        } else {
            error
        }
    })
}

fn executable(home: &Path, name: &str) -> Option<PathBuf> {
    let amp = home
        .join(".amp/bin")
        .join(if cfg!(windows) { "amp.exe" } else { "amp" });
    if name == "amp" && amp.is_file() {
        return Some(amp);
    }
    #[cfg(windows)]
    if matches!(name, "auggie" | "higgsfield") {
        let entry = if name == "auggie" {
            "@augmentcode/auggie/augment.mjs"
        } else {
            "@higgsfield/cli/bin/higgsfield.js"
        };
        let path = home.join("AppData/Roaming/npm/node_modules").join(entry);
        if path.is_file() {
            return Some(path);
        }
    }
    cli::executable(home, name)
}

pub(super) async fn collect(provider: &str, home: &Path) -> Result<Value, Failure> {
    let name = match provider {
        "augment" => "auggie",
        "kiro" => "kiro-cli",
        "alibaba" => "bl",
        "googleaiultra" => "hermes",
        "amp" | "coderabbit" | "higgsfield" => provider,
        _ => return Err(Failure::InvalidResponse),
    };
    let path = executable(home, name).ok_or(Failure::MissingCli)?;
    let program = path.as_path();
    // Unix npm installs use a symlink. Windows already supplies a regular, non-verbatim path.
    #[cfg(not(windows))]
    let resolved = matches!(provider, "augment" | "higgsfield" | "alibaba")
        .then(|| program.canonicalize())
        .transpose()?;
    #[cfg(not(windows))]
    let entry = resolved.as_deref();
    #[cfg(windows)]
    let entry = matches!(provider, "augment" | "higgsfield").then_some(program);
    let script = entry.filter(|file| {
        file.extension()
            .is_some_and(|ext| ext == "mjs" || ext == "js")
    });
    let node = if script.is_some() {
        Some(cli::executable(home, "node").ok_or(Failure::MissingCli)?)
    } else {
        None
    };
    let invoke = |args: &'static [&'static str]| {
        cli::run(
            node.as_deref().unwrap_or(program),
            home,
            128 * 1024,
            None,
            move |cmd| {
                if let Some(file) = script {
                    cmd.arg(file);
                }
                if provider == "coderabbit" {
                    cmd.env("CODERABBIT_CLI_DISABLE_AUTO_UPDATE", "true");
                }
                cmd.args(args);
            },
        )
    };
    let output = if provider == "augment" {
        // Only Auggie 0.x documents this subcommand. Do not send it as a chat prompt on 1.x.
        let version = invoke(&["--version"]).await?;
        if !version.status.success() {
            return Err(Failure::Failed);
        }
        let version_text = plain_text(&version.stdout);
        let mut majors = version_text.split_whitespace().filter_map(|word| {
            let (major, rest) = word.trim_start_matches('v').split_once('.')?;
            rest.split('.').next()?.parse::<u32>().ok()?;
            major.parse::<u32>().ok()
        });
        match (majors.next(), majors.next()) {
            (Some(0), None) => (),
            (Some(_), None) => return Err(Failure::UnsupportedAccount),
            _ => return Err(Failure::InvalidResponse),
        }
        invoke(&["account", "status"]).await?
    } else {
        let args: &[&str] = match provider {
            // V3 may send slash commands to a model. Never retry without the explicit harness.
            "kiro" => &["chat", "--no-interactive", "/usage", "--v2"],
            "alibaba" => &["usage", "token-plan", "--output", "json"],
            "googleaiultra" => &["usage", "--provider", "google-ai-ultra", "--json"],
            "higgsfield" => &["account", "status", "--json"],
            _ => &["usage"],
        };
        invoke(args).await?
    };
    report(provider, &output)
}
