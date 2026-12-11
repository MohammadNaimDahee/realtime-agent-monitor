//! Gemini CLI hooks: optional "waiting for approval", "finished" and session start/end
//! signals. Merged into `~/.gemini/settings.json` (or under `GEMINI_CLI_HOME`) with the same
//! consent, backup and atomic write as Claude Code's hooks; skipped when Gemini CLI is absent.
//! Without them, Gemini CLI sessions still show up from its chat recordings.

use super::{confirm, hook_exe, is_ours, read_json, remove_claude_hooks, write_atomic};
use anyhow::Result;
use fleetperch_core::brand;
use serde_json::{json, Value};
use std::path::PathBuf;

/// Lifecycle and attention only, so no hook runs on every tool call (the chat recording
/// already covers tool activity).
const EVENTS: &[&str] = &[
    "SessionStart",
    "SessionEnd",
    "BeforeAgent",
    "AfterAgent",
    "Notification",
];

/// Gemini CLI hook timeouts are in milliseconds. Our hook returns within a second or two even
/// when the daemon hangs (its own connect, write and read timeouts).
const TIMEOUT_MS: u32 = 5000;

fn settings_path() -> Option<PathBuf> {
    let dir = std::env::var_os("GEMINI_CLI_HOME")
        .map(PathBuf::from)
        .or_else(dirs::home_dir)?
        .join(".gemini");
    dir.exists().then(|| dir.join("settings.json"))
}

fn command() -> Result<String> {
    Ok(format!(
        "\"{}\" hook {}",
        hook_exe()?.display(),
        fleetperch_adapters::gemini::ID
    ))
}

fn entry(command: &str) -> Value {
    json!({ "hooks": [{
        "type": "command",
        "name": brand::BIN,
        "command": command,
        "timeout": TIMEOUT_MS,
    }] })
}

/// Pure (tested): add our entries, replacing earlier ones of ours; the user's stay.
pub fn add_hooks(mut settings: Value, command: &str) -> Value {
    if !settings.is_object() {
        settings = json!({});
    }
    let Some(root) = settings.as_object_mut() else {
        return settings;
    };
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    if let Some(hooks) = hooks.as_object_mut() {
        for ev in EVENTS {
            let list = hooks.entry(*ev).or_insert_with(|| json!([]));
            if !list.is_array() {
                *list = json!([]);
            }
            if let Some(arr) = list.as_array_mut() {
                arr.retain(|e| !is_ours(e));
                arr.push(entry(command));
            }
        }
    }
    settings
}

fn has_ours(settings: &Value) -> bool {
    settings
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|h| {
            h.values()
                .filter_map(Value::as_array)
                .flatten()
                .any(is_ours)
        })
}

pub fn install(yes: bool) -> Result<()> {
    let Some(path) = settings_path() else {
        return Ok(());
    };
    let command = command()?;
    let before = read_json(&path)?;
    let after = add_hooks(before.clone(), &command);
    println!();
    if before == after {
        println!("Gemini CLI hooks are already installed.");
        return Ok(());
    }
    println!(
        "Gemini CLI: add hooks to {} so {} can tell you when Gemini waits for your\n\
         approval or finishes a turn. Hooks used: {}.\n\
         They return immediately and do nothing when {} is not running. Without them,\n\
         {} still shows Gemini CLI sessions from its chat recordings.\n",
        path.display(),
        brand::NAME,
        EVENTS.join(", "),
        brand::NAME,
        brand::NAME
    );
    println!("Added to \"hooks\" (one entry per event):");
    println!("{}\n", serde_json::to_string_pretty(&entry(&command))?);
    if !yes && !confirm("Apply this change to Gemini CLI's settings?") {
        println!("No changes made to Gemini CLI.");
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

/// After an update: say whether installed hooks differ from what this version writes.
pub fn check() -> Result<()> {
    let Some(before) = settings_path().and_then(|p| read_json(&p).ok()) else {
        return Ok(());
    };
    if !has_ours(&before) {
        return Ok(());
    }
    if add_hooks(before.clone(), &command()?) != before {
        println!(
            "This version changes {}'s Gemini CLI hooks. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        );
    } else {
        println!("Gemini CLI hooks are up to date.");
    }
    Ok(())
}

pub fn uninstall(yes: bool) -> Result<()> {
    let Some(path) = settings_path() else {
        return Ok(());
    };
    let before = read_json(&path)?;
    let after = remove_claude_hooks(before.clone());
    if before == after {
        return Ok(());
    }
    if !yes
        && !confirm(&format!(
            "Remove {} hooks from {}?",
            brand::NAME,
            path.display()
        ))
    {
        println!("No changes made to {}.", path.display());
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Removed from {}.", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_round_trip() {
        let user = json!({
            "theme": "dark",
            "hooksConfig": { "enabled": true },
            "hooks": {
                "AfterAgent": [{ "hooks": [{ "type": "command", "command": "notify-me" }] }],
                "BeforeTool": [{ "matcher": "run_shell_command", "hooks": [{ "type": "command", "command": "guard.sh" }] }]
            }
        });
        let cmd = "\"/opt/bin/fleetperch\" hook gemini";
        let once = add_hooks(user.clone(), cmd);
        assert_eq!(add_hooks(once.clone(), cmd), once, "idempotent");
        let after = once["hooks"]["AfterAgent"].as_array().unwrap();
        assert_eq!(after.len(), 2, "user's own AfterAgent hook kept");
        assert_eq!(after[0]["hooks"][0]["command"], "notify-me");
        assert_eq!(after[1]["hooks"][0]["timeout"], TIMEOUT_MS);
        assert_eq!(once["hooks"]["BeforeTool"], user["hooks"]["BeforeTool"]);
        assert!(has_ours(&once) && !has_ours(&user));
        assert_eq!(remove_claude_hooks(once), user);
        // A user command that merely mentions "gemini" is not ours.
        let other = json!({ "hooks": { "AfterAgent": [{ "hooks": [{ "type": "command", "command": "log hook gemini" }] }] } });
        assert_eq!(remove_claude_hooks(other.clone()), other);
    }
}
