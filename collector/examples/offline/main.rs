//! Run against a freshly built collector. Copies of this executable act as native provider CLIs.
/// Native replacements for provider commands.
pub mod fake;

use serde_json::{Value, json};
use std::env::{self, consts::EXE_SUFFIX};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;
const SECRET: &str = "SYNTHETIC_PRIVATE_FIELD";

struct Fixture {
    home: PathBuf,
    collector: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn create(root: &Path) -> Result<Self> {
        #[cfg(not(windows))]
        let root = root.canonicalize()?;
        let home = root.join("primary");
        let bin = home.join(".local").join("bin");
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        dirs.create(&bin)?;
        let collector = bin.join(format!("collector{EXE_SUFFIX}"));
        fs::copy(
            env::args_os().nth(1).ok_or("pass the collector path")?,
            &collector,
        )?;
        for name in ["codex", "agy", "grok"] {
            fs::copy(env::current_exe()?, bin.join(format!("{name}{EXE_SUFFIX}")))?;
        }
        fake::create_profiles(&home, &dirs)?;
        Ok(Self {
            home,
            collector,
            bin,
        })
    }

    fn invoke(&self, service: &str, input: &Value, alternate: bool) -> Result<String> {
        for name in ["codex", "agy", "grok"] {
            let file = self.bin.join(format!("{name}{EXE_SUFFIX}"));
            assert!(fs::symlink_metadata(&file)?.is_file());
            assert_eq!(fs::read(file)?, fs::read(env::current_exe()?)?);
        }
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut sandbox = Command::new("/usr/bin/sandbox-exec");
            sandbox.arg("-D").arg(format!("BIN={}",self.bin.display())).args(["-p",
                "(version 1)(allow default)(deny network*)(deny process-exec)(allow process-exec (subpath (param \"BIN\")))"])
                .arg(&self.collector);
            sandbox
        };
        #[cfg(not(target_os = "macos"))]
        let mut cmd = Command::new(&self.collector);
        cmd.current_dir(&self.home)
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("PATH", &self.bin)
            .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1");
        for key in ["TMPDIR", "TEMP", "TMP"] {
            cmd.env(key, &self.home);
        }
        #[cfg(windows)]
        cmd.env("SystemRoot", env::var_os("SystemRoot").ok_or("SystemRoot")?);
        if service != "codex" {
            cmd.arg(service);
        }
        if alternate {
            cmd.env("CLAUDE_CONFIG_DIR", self.home.join("alternate"));
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        serde_json::to_writer(child.stdin.take().ok_or("stdin")?, input)?;
        let output = child.wait_with_output()?;
        let stdout = String::from_utf8(output.stdout)?;
        let stderr = String::from_utf8(output.stderr)?;
        assert!(!stdout.contains(SECRET) && !stderr.contains(SECRET));
        assert!(
            output.status.success() && stderr.is_empty(),
            "{service}: {stderr}"
        );
        Ok(stdout)
    }

    fn check(&self, service: &str, cases: &[(&str, &str, Value)]) -> Result {
        let text = self.invoke(service, &json!([]), false)?;
        let mut lines = text.lines();
        let header: Value = serde_json::from_str(lines.next().ok_or("header")?)?;
        assert_eq!(header.get("provider").ok_or("provider")?, service);
        let profiles = header
            .get("profiles")
            .ok_or("profiles")?
            .as_array()
            .ok_or("profiles")?;
        assert_eq!(profiles.len(), cases.len(), "{text}");
        let mut hidden = Vec::new();
        let mut calls = Vec::new();
        for (label, _, _) in cases {
            let profile = profiles
                .iter()
                .find(|p| {
                    if *label == "default" {
                        p["id"] == "default"
                    } else if service == "claude" {
                        p["id"] != "default"
                    } else {
                        p["label"] == *label
                    }
                })
                .ok_or("profile")?;
            let id = profile["id"].as_str().ok_or("profile id")?;
            hidden.push(id);
            if service != "claude" {
                let prefix = if service == "antigravity" {
                    "agy"
                } else {
                    service
                };
                let dir = if *label != "default" {
                    format!(".{prefix}-{label}")
                } else if prefix == "agy" {
                    String::new()
                } else {
                    format!(".{prefix}")
                };
                let call = self.home.join(dir).join("called");
                fs::remove_file(&call)?;
                calls.push(call);
            }
        }
        for (id, (_, status, percent)) in hidden.iter().zip(cases) {
            let row: Value = serde_json::from_str(lines.next().ok_or("missing result")?)?;
            assert_eq!(row.get("id").ok_or("id")?, *id, "{text}");
            assert_eq!(row.get("status").ok_or("status")?, *status, "{text}");
            if *status == "ok" {
                let [window] = row
                    .get("windows")
                    .ok_or("windows")?
                    .as_array()
                    .ok_or("windows")?
                    .as_slice()
                else {
                    return Err("window count".into());
                };
                let key = if matches!(service, "codex" | "claude") {
                    "used_percent"
                } else {
                    "remaining_percent"
                };
                assert_eq!(window.get(key), Some(percent));
                if service == "grok" {
                    assert_eq!(window["resets_at"], 4_102_444_800_u64);
                }
            } else {
                assert!(row.get("windows").is_none());
            }
        }
        assert!(lines.next().is_none());
        let suppressed: Value =
            serde_json::from_str(&self.invoke(service, &json!(hidden), false)?)?;
        assert_eq!(suppressed, header);
        for call in calls {
            assert!(!call.try_exists()?);
        }
        writeln!(
            io::stdout(),
            "{service}: {} profiles + hidden OK",
            cases.len()
        )?;
        Ok(())
    }
}

fn main() -> Result {
    let exe = env::current_exe()?;
    let name = exe.file_stem().and_then(|n| n.to_str()).ok_or("name")?;
    if matches!(name, "codex" | "grok" | "agy") {
        return fake::respond(name);
    }
    let root = tempfile::tempdir()?;
    let fixture = Fixture::create(root.path())?;
    for (alt, used) in [(false, 0), (true, 57)] {
        fixture.invoke(
            "claude-statusline",
            &json!({"raw":SECRET,"rate_limits":{"five_hour":{"used_percentage":used}}}),
            alt,
        )?;
    }
    fixture.invoke("claude-statusline", &json!({"raw":SECRET}), false)?;
    for entry in fs::read_dir(fixture.home.join(".tern-token-jar-claude"))? {
        assert!(!fs::read_to_string(entry?.path())?.contains(SECRET));
    }
    fixture.check(
        "claude",
        &[("default", "ok", json!(0.0)), ("alt", "ok", json!(57.0))],
    )?;
    fixture.check(
        "antigravity",
        &[
            ("default", "ok", json!(0.0)),
            ("alt", "ok", Value::Null),
            ("bad", "invalid_response", Value::Null),
        ],
    )?;
    fixture.check(
        "grok",
        &[
            ("default", "ok", json!(75.0)),
            ("alt", "ok", json!(0.0)),
            ("bad", "invalid_response", Value::Null),
            ("empty", "unavailable", Value::Null),
            ("fail", "failed", Value::Null),
        ],
    )?;
    fixture.check(
        "codex",
        &[
            ("default", "ok", json!(0.0)),
            ("alt", "ok", json!(33.0)),
            ("stall", "timed_out", Value::Null),
        ],
    )
}
