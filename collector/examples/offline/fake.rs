use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

use serde_json::{Value, json};

use super::{Result, SECRET};

pub(super) fn create_profiles(home: &Path, dirs: &fs::DirBuilder) -> Result {
    let mut marker = fs::OpenOptions::new();
    marker.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        marker.mode(0o600);
    }
    for name in [
        ".codex",
        ".codex-alt",
        ".codex-stall",
        ".grok",
        ".grok-alt",
        ".grok-empty",
        ".grok-fail",
        ".grok-bad",
    ] {
        let dir = home.join(name);
        dirs.create(&dir)?;
        marker.open(dir.join("auth.json"))?;
    }
    for name in ["", ".agy-alt", ".agy-bad"] {
        let dir = home.join(name).join(".gemini").join("antigravity-cli");
        dirs.create(&dir)?;
        marker.open(dir.join("antigravity-oauth-token"))?;
    }
    Ok(())
}

fn rpc(profile: &str) -> Result {
    for method in [
        "initialize",
        "initialized",
        "account/read",
        "account/rateLimits/read",
    ] {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        let request: Value = serde_json::from_str(&line)?;
        assert_eq!(request.get("method").ok_or("method")?, method);
        let result = match method {
            "initialized" => continue,
            "account/read" => {
                json!({"account":{"type":"chatgpt","email":format!("{SECRET}{profile}")}})
            }
            "account/rateLimits/read" => json!({"rateLimits":{"primary":{
                "usedPercent":if profile == ".codex" {0} else {33}, "windowDurationMins":300
            }}}),
            _ => json!({}),
        };
        writeln!(
            io::stdout(),
            "{}",
            json!({"id":request.get("id").ok_or("id")?,"result":result})
        )?;
    }
    Ok(())
}

pub(super) fn respond(name: &str) -> Result {
    let args: Vec<_> = env::args().skip(1).collect();
    let dir = PathBuf::from(
        env::var_os(match name {
            "agy" => "HOME",
            "codex" => "CODEX_HOME",
            "grok" => "GROK_HOME",
            _ => return Err("unknown command".into()),
        })
        .ok_or("missing profile")?,
    );
    let profile = dir
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("missing name")?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join("called"))?;
    if profile.ends_with("-stall") {
        loop {
            std::thread::park();
        }
    }
    if profile.ends_with("-fail") {
        return Err(SECRET.into());
    }
    let reply = match name {
        "codex" => {
            if profile == ".codex" {
                assert_eq!(args, ["app-server"]);
            } else {
                assert_eq!(
                    args,
                    ["-c", "cli_auth_credentials_store=\"file\"", "app-server"]
                );
            }
            return rpc(profile);
        }
        "agy" => {
            let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
            assert_eq!(
                args,
                [
                    "--output-format",
                    "json",
                    "--log-file",
                    null,
                    "-p",
                    "/usage"
                ]
            );
            assert_eq!(env::var("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")?, "1");
            let turns = u8::from(profile == ".agy-bad");
            let fraction = (profile != ".agy-alt").then_some(0.0);
            json!({"status":"SUCCESS","num_turns":turns,"raw":SECRET,
            "command":{"name":"usage","data":{"groups":[{"buckets":[
                {"id":"gemini-5h","window":"5h","remaining_fraction":fraction}
            ]}]}}})
        }
        _ => {
            let socket = dir.join("leader.sock");
            assert_eq!(
                args,
                [
                    "usage",
                    "--json",
                    "--leader-socket",
                    socket.to_str().ok_or("socket")?
                ]
            );
            let used =
                (profile != ".grok-empty").then_some(if profile == ".grok" { 25 } else { 100 });
            let mut report = json!({"status":"ok","partialFailure":null,"usedPercent":used,
                "resetsAt":"2100-01-01T00:00:00Z","period":"weekly","raw":SECRET});
            if profile == ".grok-bad" {
                report
                    .as_object_mut()
                    .ok_or("object")?
                    .remove("partialFailure");
            }
            report
        }
    };
    writeln!(io::stdout(), "{reply}")?;
    Ok(())
}
