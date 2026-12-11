//! Gemini CLI hooks: optional "waiting for approval", "finished" and session start/end
//! signals. Merged into `~/.gemini/settings.json` (or under `GEMINI_CLI_HOME`) with the same
//! consent, backup and atomic write as Claude Code's hooks; skipped when Gemini CLI is absent.
//! Without them, Gemini CLI sessions still show up from its chat recordings.

use super::{
    check_hooks_shape, confirm, hook_exe, is_ours, put_hook, read_json, remove_claude_hooks,
    write_atomic,
};
use anyhow::{Context, Result};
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

/// Gemini CLI runs hook commands through the platform shell: the path is quoted for it.
fn command() -> Result<String> {
    Ok(super::quote::shell_command(
        &hook_exe()?,
        &format!("hook {}", fleetperch_adapters::gemini::ID),
        cfg!(windows),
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

/// Pure (tested): add our entries, replacing earlier ones of ours; the user's stay. `Err` (and
/// nothing to write) when the settings are not in the documented shape.
pub fn add_hooks(mut settings: Value, command: &str) -> Result<Value> {
    check_hooks_shape(&settings, EVENTS.iter().copied())?;
    let Some(root) = settings.as_object_mut() else {
        return Ok(settings);
    };
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if let Some(hooks) = hooks.as_object_mut() {
        for ev in EVENTS {
            put_hook(hooks, ev, entry(command));
        }
    }
    Ok(settings)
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
    let after = add_hooks(before.clone(), &command).with_context(|| {
        format!(
            "{} is not in the shape Gemini CLI documents, so it was left unchanged",
            path.display()
        )
    })?;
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
    if add_hooks(before.clone(), &command()?).ok().as_ref() != Some(&before) {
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
        let once = add_hooks(user.clone(), cmd).unwrap();
        assert_eq!(add_hooks(once.clone(), cmd).unwrap(), once, "idempotent");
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

    #[test]
    fn unexpected_shapes_are_refused() {
        let cmd = "'/opt/bin/fleetperch' hook gemini";
        assert!(add_hooks(json!({ "hooks": [] }), cmd).is_err());
        assert!(add_hooks(json!({ "hooks": { "AfterAgent": {} } }), cmd).is_err());
        assert!(add_hooks(json!("x"), cmd).is_err());
        // The old quoting is still ours: replaced, not duplicated, and removable.
        let old = add_hooks(json!({}), "\"/opt/bin/fleetperch\" hook gemini").unwrap();
        let new = add_hooks(old.clone(), cmd).unwrap();
        assert_eq!(new["hooks"]["AfterAgent"].as_array().unwrap().len(), 1);
        assert_eq!(remove_claude_hooks(old), json!({}));
    }
}
