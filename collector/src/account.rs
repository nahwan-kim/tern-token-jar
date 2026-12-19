//! Interactive account changes run in a separate Tern tab, never on the quota stream.
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

use crate::{
    agy_profiles, claude, cli, codex, grok,
    profiles::{self, Profile},
};

type Result<T, E = &'static str> = std::result::Result<T, E>;

fn ask(prompt: &str) -> Result<String> {
    let mut out = io::stdout().lock();
    write!(out, "{prompt}")
        .and_then(|()| out.flush())
        .map_err(|_| "화면에 안내를 표시할 수 없습니다.")?;
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(256)
        .read_line(&mut line)
        .map_err(|_| "입력을 읽지 못했습니다.")?;
    Ok(line.trim_end_matches(['\r', '\n']).to_owned())
}

fn find(home: &Path, provider: &str, id: &str) -> Result<Profile> {
    let profiles = match provider {
        "codex" => profiles::discover(),
        "claude" => claude::discover_all(home).map_err(crate::Failure::from),
        "grok" => grok::discover(home),
        "antigravity" => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| "계정 조회를 시작하지 못했습니다.")?
            .block_on(agy_profiles::discover(home)),
        _ => return Err("지원하지 않는 서비스입니다."),
    }
    .map_err(|_| "계정 목록을 불러오지 못했습니다.")?;
    profiles
        .into_iter()
        .find(|p| p.id == id && p.blocked.is_none())
        .ok_or("계정이 없거나 접근할 수 없습니다. 위젯을 새로고침하세요.")
}

fn create(home: &Path, cli_name: &str, title: &str) -> Result<Profile> {
    let prompt = format!(
        "{title}  /  계정 추가\n\n위젯에 표시할 이름을 입력하세요. 예: work\n영문·숫자·_·- 1～12자  › "
    );
    let name = ask(&prompt)?;
    if !(1..=12).contains(&name.len())
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err("이름은 영문·숫자·_·-만 사용해 1～12자로 입력하세요.");
    }
    let path = home.join(format!(".{cli_name}-{name}"));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&path).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => {
            "같은 이름의 폴더가 있습니다. 다른 이름으로 다시 추가하세요."
        }
        _ => "계정 폴더를 만들지 못했습니다. 홈 폴더 권한을 확인하세요.",
    })?;
    Ok(profiles::source(&path, Some(&name), false, true))
}

fn confirm(home: &Path, provider: &str, title: &str, id: &str) -> Result<Profile> {
    let profile = find(home, provider, id)?;
    let prompt = format!(
        "{title}  /  계정 제거\n\n대상  {}  ·  {}\n이 컴퓨터의 공식 CLI에서도 로그아웃됩니다. 계정과 폴더는 삭제하지 않습니다.\n\n로그아웃하려면 yes를 입력하세요. 그 외에는 취소됩니다.  › ",
        profile.label,
        profile.path.to_string_lossy().escape_debug()
    );
    if ask(&prompt)? != "yes" {
        return Err("계정 제거를 취소했습니다.");
    }
    // Re-resolve the opaque ID after the user has spent time at the prompt.
    let current = find(home, provider, id)?;
    if current.path != profile.path || current.file_only != profile.file_only {
        return Err("로그인 설정이 바뀌었습니다. 계정을 다시 선택하세요.");
    }
    Ok(current)
}

fn interactive_command(
    program: &Path,
    cwd: &Path,
    home: &Path,
    provider: &str,
    profile: &Profile,
) -> Command {
    // Keep terminal/browser integration, but no inherited API keys or account overrides.
    let mut command = Command::new(program);
    command.current_dir(cwd).env_clear();
    for key in [
        "PATH",
        "TERM",
        "USER",
        "LOGNAME",
        "LANG",
        "TMPDIR",
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "XDG_RUNTIME_DIR",
        "SystemRoot",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "COMSPEC",
        "PATHEXT",
    ] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    let base: &Path = if provider == "antigravity" {
        &profile.path
    } else {
        home
    };
    command.env("HOME", base);
    #[cfg(target_os = "linux")]
    if base != home && env::var_os("XAUTHORITY").is_none() && home.join(".Xauthority").is_file() {
        command.env("XAUTHORITY", home.join(".Xauthority"));
    }
    #[cfg(windows)]
    command.env("USERPROFILE", base);
    match provider {
        "codex" => {
            command.env("CODEX_HOME", &profile.path);
            if profile.file_only {
                command.args(["-c", "cli_auth_credentials_store=\"file\""]);
            }
        }
        "claude" => {
            command.arg("auth");
            if profile.id != "default" {
                command.env("CLAUDE_CONFIG_DIR", &profile.path);
            }
        }
        "grok" => {
            command.env("GROK_HOME", &profile.path);
        }
        "antigravity" if profile.file_only => {
            command.env(agy_profiles::FILE_STORE, "1");
        }
        _ => {}
    }
    command
}

fn run_cli(
    program: &Path,
    home: &Path,
    provider: &str,
    profile: &Profile,
    action: &str,
) -> io::Result<bool> {
    let cwd = tempfile::tempdir()?;
    let command = interactive_command(program, cwd.path(), home, provider, profile);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut child = tokio::process::Command::from(command).arg(action).spawn()?;
            // The foreground CLI receives Ctrl-C too. Wait for its cleanup before notifying Tern.
            let status = tokio::select! {
                result = child.wait() => result,
                _ = tokio::signal::ctrl_c() => child.wait().await,
            }?;
            Ok(status.success())
        })
}

fn execute(args: &[OsString]) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("계정 변경은 대화형 터미널에서만 가능합니다.");
    }
    let Some(provider) = args.first().and_then(|v| v.to_str()) else {
        return Err("서비스 이름이 필요합니다.");
    };
    let (title, name) = match provider {
        "codex" => ("Codex", "codex"),
        "claude" => ("Claude", "claude"),
        "antigravity" => ("Antigravity", "agy"),
        "grok" => ("Grok", "grok"),
        _ => return Err("지원하지 않는 서비스입니다."),
    };
    let home = cli::home().ok_or("홈 폴더를 찾지 못했습니다.")?;
    let program = if provider == "codex" {
        codex::executable().ok()
    } else {
        cli::executable(&home, name)
    }
    .ok_or("공식 CLI를 찾지 못했습니다. 설치 경로를 확인하세요.")?;
    let (action, profile) = match args {
        [_, verb] if verb == "add" => ("login", create(&home, name, title)?),
        [_, verb, id] if verb == "remove" => (
            "logout",
            confirm(
                &home,
                provider,
                title,
                id.to_str().ok_or("잘못된 계정입니다.")?,
            )?,
        ),
        _ => return Err("계정 변경 요청을 확인하세요."),
    };
    if matches!(
        run_cli(&program, &home, provider, &profile, action),
        Ok(true)
    ) {
        return Ok(());
    }
    if action == "login" {
        // Only a new, still empty directory can be removed. Preserve CLI-owned files.
        if let Err(error) = fs::remove_dir(&profile.path) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err("로그인하지 못했습니다. 새 폴더는 그대로 두었습니다.");
            }
        }
        return Err("로그인을 완료하지 못했습니다.");
    }
    Err("로그아웃을 완료하지 못했습니다.")
}

pub(super) fn run(args: &[OsString]) -> i32 {
    match execute(args) {
        Ok(()) => 0,
        Err(message) => {
            if writeln!(io::stderr(), "{message}").is_err() {
                return 2;
            }
            1
        }
    }
}
