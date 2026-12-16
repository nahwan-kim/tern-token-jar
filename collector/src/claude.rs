use std::collections::HashSet;
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Failure, emit, emit_reply, now, profiles};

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
    let windows: Vec<_> = data.limits.current(at).map(|(slot, minutes, usage)| json!({
        "group": "Claude", "slot": slot, "minutes": minutes, "used_percent": usage.used_percentage,
        "resets_at": usage.resets_at,
    })).collect();
    if windows.is_empty() {
        return Err(Failure::Unavailable);
    }
    let status = if at - data.received_at >= 300 {
        "stale"
    } else {
        "ok"
    };
    Ok(json!({"status": status, "collected_at": data.received_at, "windows": windows}))
}

pub(super) fn read(hidden: &HashSet<String>) -> io::Result<()> {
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
        let reply = match result(&path) {
            Ok(reply) => reply,
            Err(error) => serde_json::to_value(error)?,
        };
        emit_reply(&id, None, reply)?;
    }
    Ok(())
}
