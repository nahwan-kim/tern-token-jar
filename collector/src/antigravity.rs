use crate::{
    Failure, agy_profiles::FILE_STORE, agy_usage, cli, profiles::Profile, quota::BalanceWindow,
};
use serde_json::Value;
use std::path::Path;

pub(super) async fn collect(
    program: &Path,
    profile: &Profile,
) -> Result<Vec<BalanceWindow>, Failure> {
    let output = cli::run(program, &profile.path, 4 * 1024 * 1024, None, |command| {
        let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
        command.args([
            "--output-format",
            "json",
            "--log-file",
            null,
            "-p",
            "/usage",
        ]);
        if profile.file_only {
            command.env(FILE_STORE, "1");
        }
    })
    .await?;
    let root = serde_json::from_slice::<Value>(&output.stdout);
    let success = output.status.success();
    if success && root.as_ref().is_ok_and(|v| v["status"] == "SUCCESS") {
        return agy_usage::decode(&root?);
    }
    if String::from_utf8_lossy(&output.stderr)
        .to_ascii_lowercase()
        .contains("authentication required")
        || root
            .as_ref()
            .ok()
            .and_then(|v| v["error"].as_str())
            .is_some_and(|msg| msg.to_ascii_lowercase().contains("authentication"))
    {
        return Err(Failure::LoginRequired);
    }
    if !success {
        return Err(Failure::Failed);
    }
    agy_usage::decode(&root?)
}
