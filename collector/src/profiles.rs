use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{Failure, cli};

#[derive(Serialize)]
pub(super) struct Profile {
    pub(super) id: String,
    pub(super) label: String,
    active: bool,
    #[serde(skip)]
    pub(super) path: PathBuf,
    #[serde(skip)]
    pub(super) file_only: bool,
    #[serde(skip)]
    pub(super) blocked: Option<Failure>,
}

pub(super) fn suffix<'a>(path: &'a Path, prefix: &str) -> Option<&'a str> {
    let name = path.file_name()?.to_str()?.strip_prefix(prefix)?;
    (!name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')))
    .then_some(name)
}

pub(super) fn source(path: &Path, name: Option<&str>, primary: bool, file_only: bool) -> Profile {
    let digest = format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()));
    let label = if primary {
        "기본".into()
    } else if let Some(name) = name {
        if name.len() <= 12 {
            name.into()
        } else {
            format!("{name:.7}·{digest:.4}")
        }
    } else {
        format!("지정 {digest:.4}")
    };
    Profile {
        id: if primary {
            "default".into()
        } else {
            format!("p{digest:.24}")
        },
        label,
        active: primary,
        path: path.to_owned(),
        file_only,
        blocked: None,
    }
}

pub(super) fn discover() -> Result<Vec<Profile>, Failure> {
    let home = cli::home().ok_or(Failure::Failed)?;
    let home_key = home.canonicalize().unwrap_or_else(|_| home.clone());
    let default = home.join(".codex");
    let configured = cli::configured_home(&home, "CODEX_HOME");
    let mut siblings = Vec::new();
    for entry in fs::read_dir(&home)? {
        let path = entry?.path();
        if suffix(&path, ".codex-").is_some() {
            siblings.push(path);
        }
    }
    siblings.sort();
    let mut seen = HashSet::new();
    let mut profiles = Vec::new();
    let paths = std::iter::once(default.clone())
        .chain(configured.clone())
        .chain(siblings);
    for path in paths {
        let primary = path == default;
        let selected = configured.as_ref() == Some(&path);
        let marker = path.join("auth.json");
        let policy = if primary || selected {
            cli::Marker::KeyringAllowed(&marker)
        } else {
            cli::Marker::Required(&marker)
        };
        let login = cli::login(&home, &path, policy);
        if matches!(login, Ok(false)) {
            continue;
        }
        // Keep Windows verbatim paths out of CODEX_HOME, but retain canonical preference keys.
        let (key, parent) = path
            .canonicalize()
            .map_or_else(|_| (path.clone(), &home), |resolved| (resolved, &home_key));
        if !seen.insert(key.clone()) {
            continue;
        }
        let name = suffix(&key, ".codex-").filter(|_| key.parent() == Some(parent));
        let mut profile = source(&key, name, primary, !primary && !selected);
        profile.path = path;
        profile.blocked = login.err();
        profile.active = selected;
        profiles.push(profile);
    }
    if !profiles.iter().any(|p| p.active) {
        if let Some(primary) = profiles.iter_mut().find(|p| p.path == default) {
            primary.active = true;
        }
    }
    Ok(profiles)
}
