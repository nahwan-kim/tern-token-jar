use std::collections::VecDeque;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;
use std::{env, fs, io};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::Failure;

pub(super) fn home() -> Option<PathBuf> {
    let path = std::env::home_dir().filter(|p| p.is_absolute())?;
    // Windows canonicalization would inject a verbatim prefix into the CLI environment.
    #[cfg(windows)]
    return Some(path);
    #[cfg(not(windows))]
    path.canonicalize().ok()
}

pub(super) fn executable(home: &Path, name: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    let name = format!("{name}.exe");
    #[cfg(windows)]
    let candidates = std::iter::once(home.join(".local").join("bin").join(&name)).chain(
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(&name)),
    );
    #[cfg(not(windows))]
    let candidates = [
        home.join(".local/bin").join(name),
        Path::new("/opt/homebrew/bin").join(name),
        Path::new("/usr/local/bin").join(name),
        Path::new("/usr/bin").join(name),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

pub(super) fn configured_home(home: &Path, variable: &str) -> Option<PathBuf> {
    let path = env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())?;
    // Resolve only the host's HOME alias. Check every other component without following links.
    let relative = env::home_dir().and_then(|base| path.strip_prefix(base).ok());
    let normalized = relative.map_or_else(|| path.clone(), |p| home.join(p));
    Some(normalized.components().collect())
}

#[derive(Clone, Copy)]
pub(super) enum Marker<'a> {
    Required(&'a Path),
    KeyringAllowed(&'a Path),
    Config(&'a Path),
}

// Only inspect metadata. Reject links at every component, including the marker itself.
fn signed_in(home: &Path, dir: &Path, policy: Marker<'_>) -> io::Result<bool> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let marker = match policy {
        Marker::Required(path) | Marker::KeyringAllowed(path) | Marker::Config(path) => path,
    };
    #[cfg(unix)]
    let owner = fs::metadata(home)?.uid();
    #[cfg(unix)]
    let mut unsafe_permissions = false;
    if dir
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Ok(false);
    }
    // Trust HOME itself. Outside HOME, check every ancestor including the volume root.
    let under_home = dir.starts_with(home);
    let paths: Vec<_> = marker
        .ancestors()
        .take_while(|p| !under_home || *p != home)
        .collect();
    for current in paths.into_iter().rev() {
        let meta = match fs::symlink_metadata(current) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if current == marker && matches!(policy, Marker::KeyringAllowed(_)) {
                    break;
                }
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        let last = current == marker;
        if !(if last { meta.is_file() } else { meta.is_dir() }) {
            return Ok(false);
        }
        #[cfg(unix)]
        {
            let system_parent = !under_home && !current.starts_with(dir) && meta.uid() == 0;
            unsafe_permissions |= (meta.uid() != owner && !system_parent)
                || meta.mode() & 0o022 != 0
                || (last && meta.nlink() != 1)
                || (last && !matches!(policy, Marker::Config(_)) && meta.mode() & 0o077 != 0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Ok(false);
            }
        }
    }
    #[cfg(unix)]
    if unsafe_permissions {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(true)
}

pub(super) fn login(home: &Path, dir: &Path, marker: Marker<'_>) -> Result<bool, Failure> {
    signed_in(home, dir, marker).map_err(|error| match error.kind() {
        io::ErrorKind::PermissionDenied => Failure::ProfilePermissions,
        _ => Failure::Failed,
    })
}

async fn drain(
    stream: impl AsyncRead + Unpin,
    bytes: &mut Vec<u8>,
    cap: u64,
) -> Result<(), Failure> {
    let mut bounded = stream.take(cap + 1);
    bounded.read_to_end(bytes).await?;
    if bounded.limit() == 0 {
        return Err(Failure::InvalidResponse);
    }
    Ok(())
}

// Accounts are independent, so one slow CLI must not delay the next. Bound the number of
// simultaneous CLI processes, and report in the discovered order.
pub(super) async fn ordered<F>(
    jobs: impl IntoIterator<Item = F>,
    mut report: impl FnMut(F::Output) -> io::Result<()>,
) -> io::Result<()>
where
    F: Future<Output: Send + 'static> + Send + 'static,
{
    const LIMIT: usize = 4;
    let mut jobs = jobs.into_iter();
    let mut running = VecDeque::new();
    loop {
        while running.len() < LIMIT {
            let Some(job) = jobs.next() else { break };
            running.push_back(tokio::spawn(job));
        }
        let Some(next) = running.pop_front() else {
            return Ok(());
        };
        report(next.await?)?;
    }
}

pub(super) async fn run(
    program: &Path,
    home: &Path,
    cap: u64,
    input: Option<&[u8]>,
    configure: impl FnOnce(&mut Command),
) -> Result<Output, Failure> {
    let cwd = tempfile::tempdir()?;
    let mut command = Command::new(program);
    // Never inherit provider credentials, project settings, browser openers or prompt input.
    command
        .current_dir(cwd.path())
        .env_clear()
        .env("HOME", home)
        .env("PATH", cwd.path())
        .env("PWD", cwd.path())
        .env("TMPDIR", cwd.path())
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .env("LANG", "en_US.UTF-8")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in ["USER", "LOGNAME"] {
        if let Some(value) = env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(windows)]
    {
        command
            .env("USERPROFILE", home)
            .env("TEMP", cwd.path())
            .env("TMP", cwd.path());
        if let Some(root) = env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
    }
    configure(&mut command);
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or(Failure::Failed)?;
    let stderr = child.stderr.take().ok_or(Failure::Failed)?;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let result = timeout(Duration::from_secs(15), async {
        if let Some(bytes) = input {
            let mut stdin = child.stdin.take().ok_or(Failure::Failed)?;
            stdin.write_all(bytes).await?;
        }
        tokio::try_join!(drain(stdout, &mut out, cap), drain(stderr, &mut err, cap))?;
        child.wait().await.map_err(Failure::from)
    })
    .await
    .map_err(|_| Failure::TimedOut)
    .and_then(std::convert::identity);
    if let Err(failure) = result {
        // The process can already have exited on overflow. Preserve the read error.
        if child.try_wait()?.is_none() && child.kill().await.is_err() && child.try_wait()?.is_none()
        {
            return Err(Failure::Failed);
        }
        return Err(failure);
    }
    Ok(Output {
        status: result?,
        stdout: out,
        stderr: err,
    })
}
