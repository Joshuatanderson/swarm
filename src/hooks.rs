use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

// ── Hook script ───────────────────────────────────────────────────────────────

/// The `SessionStart` hook script written to disk.
///
/// When Claude fires `SessionStart`, this script:
///   1. Reads the JSON payload from stdin.
///   2. If `SESHAT_READY_PIPE` is set and points to a FIFO, writes the JSON
///      to it — unblocking `ReadySignal::wait()` in the parent process.
///   3. Exits 0 (non-blocking hook; Claude continues immediately).
///
/// When `SESHAT_READY_PIPE` is absent (normal Claude sessions not managed by
/// seshat-swarm), the script is a no-op.
const HOOK_SCRIPT: &str = r#"#!/bin/sh
# Seshat-swarm SessionStart hook.
# When SESHAT_READY_PIPE is set, writes the session JSON to the named pipe,
# unblocking ReadySignal::wait() in the parent seshat-swarm process.
# When SESHAT_READY_PIPE is absent (normal Claude sessions), this is a no-op.
read -r json
pipe="${SESHAT_READY_PIPE:-}"
if [ -n "$pipe" ] && [ -p "$pipe" ]; then
    printf '%s\n' "$json" >"$pipe"
fi
exit 0
"#;

// ── Paths ─────────────────────────────────────────────────────────────────────

fn config_dir() -> Result<PathBuf> {
    // Use ~/.claude rather than ~/Library/Application Support/seshat-swarm so
    // the hook script path never contains spaces — spaces cause silent failures
    // when Claude Code shells out to execute the command.
    dirs::home_dir()
        .context("cannot determine home directory")
        .map(|h| h.join(".claude"))
}

fn settings_path() -> Result<PathBuf> {
    dirs::home_dir()
        .context("cannot determine home directory")
        .map(|h| h.join(".claude").join("settings.json"))
}

// ── Public API ────────────────────────────────────────────────────────────────

/// Install the `SessionStart` hook into `~/.claude/settings.json`.
///
/// Safe to call multiple times — idempotent.  Existing settings are preserved.
pub fn install() -> Result<()> {
    let script_path = write_hook_script()?;
    update_settings(&script_path)?;
    Ok(())
}

// ── Internals ─────────────────────────────────────────────────────────────────

fn write_hook_script() -> Result<PathBuf> {
    let dir = config_dir()?;
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("create config dir: {}", dir.display()))?;

    let path = dir.join("seshat-hook.sh");
    std::fs::write(&path, HOOK_SCRIPT)
        .with_context(|| format!("write hook script: {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .context("chmod hook script")?;
    }

    println!("Hook script written to {}", path.display());
    Ok(path)
}

fn update_settings(script_path: &Path) -> Result<()> {
    let path = settings_path()?;

    let mut settings: serde_json::Value = if path.exists() {
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("read {}", path.display()))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("parse {}", path.display()))?
    } else {
        serde_json::json!({})
    };

    let cmd = script_path
        .to_str()
        .context("non-UTF8 script path")?
        .to_owned();

    // Idempotency check — skip if our command is already listed.
    if hook_already_installed(&settings, &cmd) {
        println!("SessionStart hook already present in {}", path.display());
        return Ok(());
    }

    // Append our entry to hooks.SessionStart (create the path if absent).
    // `matcher` is required — an empty string matches all SessionStart events
    // (startup, resume, clear, compact).
    let entry = serde_json::json!({
        "matcher": "",
        "hooks": [{ "type": "command", "command": cmd }]
    });

    settings
        .as_object_mut()
        .context("settings.json root is not a JSON object")?
        .entry("hooks")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("hooks is not a JSON object")?
        .entry("SessionStart")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .context("SessionStart is not a JSON array")?
        .push(entry);

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }

    let content =
        serde_json::to_string_pretty(&settings).context("serialize settings.json")?;
    std::fs::write(&path, content)
        .with_context(|| format!("write {}", path.display()))?;

    println!("Updated {}", path.display());
    Ok(())
}

fn hook_already_installed(settings: &serde_json::Value, cmd: &str) -> bool {
    settings
        .pointer("/hooks/SessionStart")
        .and_then(|v| v.as_array())
        .map(|groups| {
            groups.iter().any(|group| {
                // Require both the correct command AND the matcher field —
                // an entry missing matcher is malformed and should be replaced.
                let has_matcher = group.get("matcher").is_some();
                let has_command = group
                    .pointer("/hooks/0/command")
                    .and_then(|v| v.as_str())
                    .map(|c| c == cmd)
                    .unwrap_or(false);
                has_matcher && has_command
            })
        })
        .unwrap_or(false)
}
