//! Cursor hooks in `~/.cursor/hooks.json` (`{"version": 1, "hooks": {"<event>": [{…}]}}`).
//! FleetPerch's entries are merged into the user's file: their own hooks and other keys are kept,
//! the original is backed up, the write is atomic, and `uninstall` removes exactly our entries
//! (and the file itself if nothing else is left in it).
//!
//! Only hooks that cannot block are installed (see `fleetperch_adapters::cursor::HOOK_EVENTS`):
//! Cursor treats a malformed reply from a permission hook (`beforeShellExecution`, `preToolUse`,
//! …) as "deny", and FleetPerch must never get in the agent's way.

use super::quote::{ps_quote, sh_quote};
use super::{check_hooks_shape, confirm, hook_exe, read_json, write_atomic};
use anyhow::{Context, Result};
use fleetperch_adapters::cursor::{cursor_home, HOOK_EVENTS, ID};
use fleetperch_core::brand;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Our hooks return in milliseconds; this only caps a hung process.
const TIMEOUT_SECS: u32 = 5;

fn hooks_path() -> Option<PathBuf> {
    cursor_home().map(|h| h.join("hooks.json"))
}

/// The command Cursor runs: user hooks run from `~/.cursor`, so the path is absolute. Windows
/// runs hook commands through PowerShell.
pub fn hook_command(exe: &Path, windows: bool) -> String {
    let exe = exe.to_string_lossy();
    if windows {
        format!("& {} hook {ID}", ps_quote(&exe))
    } else {
        format!("{} hook {ID}", sh_quote(&exe))
    }
}

fn is_ours(entry: &Value) -> bool {
    entry
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(&format!(" hook {ID}")) && c.contains(brand::BIN))
}

/// Pure (tested): add our entries, replacing previous ones of ours, keeping everything else.
/// `Err` (and nothing to write) when the file is not in the documented shape.
pub fn add_hooks(mut config: Value, command: &str) -> Result<Value> {
    check_hooks_shape(&config, HOOK_EVENTS.iter().copied())?;
    let Some(root) = config.as_object_mut() else {
        return Ok(config);
    };
    root.entry("version").or_insert_with(|| json!(1));
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if let Some(hooks) = hooks.as_object_mut() {
        for event in HOOK_EVENTS {
            let list = hooks.entry(*event).or_insert_with(|| json!([]));
            if let Some(arr) = list.as_array_mut() {
                arr.retain(|e| !is_ours(e));
                arr.push(json!({ "command": command, "timeout": TIMEOUT_SECS }));
            }
        }
    }
    Ok(config)
}

/// Pure (tested): remove our entries and any event lists left empty by that. `None` means
/// nothing but `version` is left, so the file can be deleted.
pub fn remove_hooks(mut config: Value) -> Option<Value> {
    if let Some(hooks) = config.get_mut("hooks").and_then(Value::as_object_mut) {
        let mut emptied = Vec::new();
        for (k, v) in hooks.iter_mut() {
            if let Some(arr) = v.as_array_mut() {
                let before = arr.len();
                arr.retain(|e| !is_ours(e));
                if arr.is_empty() && before > 0 {
                    emptied.push(k.clone());
                }
            }
        }
        for k in emptied {
            hooks.remove(&k);
        }
        if hooks.is_empty() {
            if let Some(o) = config.as_object_mut() {
                o.remove("hooks");
            }
        }
    }
    let only_version = config
        .as_object()
        .is_some_and(|o| o.keys().all(|k| k == "version"));
    (!only_version).then_some(config)
}

fn has_ours(config: &Value) -> bool {
    config
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|h| {
            h.values()
                .filter_map(Value::as_array)
                .flatten()
                .any(is_ours)
        })
}

fn current_command() -> Result<String> {
    Ok(hook_command(&hook_exe()?, cfg!(windows)))
}

pub fn install(yes: bool) -> Result<()> {
    let Some(path) = hooks_path() else {
        return Ok(());
    };
    if !path.parent().is_some_and(Path::exists) {
        println!("Cursor: not found, skipped.");
        return Ok(());
    }
    let command = current_command()?;
    let before = read_json(&path)?;
    let after = add_hooks(before.clone(), &command).with_context(|| {
        format!(
            "{} is not in the shape Cursor documents, so it was left unchanged",
            path.display()
        )
    })?;
    if before == after {
        println!("Cursor hooks are already installed.");
        return Ok(());
    }
    println!(
        "Cursor: add hooks to {} so {} can show Cursor Agent sessions live",
        path.display(),
        brand::NAME
    );
    println!("(prompts, replies, shell commands, file edits, MCP calls) and tell you when it");
    println!(
        "finishes. Your own hooks in that file are kept. Hooks used: {}.",
        HOOK_EVENTS.join(", ")
    );
    println!(
        "None of them can block or approve anything; they return immediately and do nothing when {} is not running.\n",
        brand::NAME
    );
    println!("Added to each of those events:");
    println!(
        "{}\n",
        serde_json::to_string_pretty(&json!({ "command": command, "timeout": TIMEOUT_SECS }))?
    );
    if !yes && !confirm("Apply this change?") {
        println!("No changes made.");
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

/// For `doctor`.
pub enum HooksState {
    NoCursor,
    Unreadable,
    NotInstalled,
    Current,
    Outdated,
}

pub fn hooks_state() -> HooksState {
    let Some(path) = hooks_path() else {
        return HooksState::NoCursor;
    };
    if !path.parent().is_some_and(Path::exists) {
        return HooksState::NoCursor;
    }
    let Ok(v) = read_json(&path) else {
        return HooksState::Unreadable;
    };
    if !has_ours(&v) {
        return HooksState::NotInstalled;
    }
    match current_command() {
        Ok(cmd) if add_hooks(v.clone(), &cmd).ok().as_ref() == Some(&v) => HooksState::Current,
        _ => HooksState::Outdated,
    }
}

pub fn check() -> Result<()> {
    let Some(path) = hooks_path() else {
        return Ok(());
    };
    let Ok(before) = read_json(&path) else {
        return Ok(());
    };
    if !has_ours(&before) {
        return Ok(());
    }
    if add_hooks(before.clone(), &current_command()?).ok().as_ref() != Some(&before) {
        println!(
            "This version changes {}'s Cursor hooks. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        );
    } else {
        println!("Cursor hooks are up to date.");
    }
    Ok(())
}

pub fn uninstall(yes: bool) -> Result<()> {
    let Some(path) = hooks_path() else {
        return Ok(());
    };
    if !path.exists() {
        return Ok(());
    }
    let before = read_json(&path)?;
    if !has_ours(&before) {
        println!("No {} hooks found in {}.", brand::NAME, path.display());
        return Ok(());
    }
    if !yes
        && !confirm(&format!(
            "Remove {} hooks from {}?",
            brand::NAME,
            path.display()
        ))
    {
        println!("No changes made.");
        return Ok(());
    }
    match remove_hooks(before) {
        Some(after) => write_atomic(&path, &after)?,
        None => {
            // Only our hooks were in it: back it up like any other change, then remove it.
            write_atomic(&path, &json!({}))?;
            std::fs::remove_file(&path)?;
        }
    }
    println!("Removed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CMD: &str = "'/Users/o'\\''neil/bin/fleetperch' hook cursor";

    #[test]
    fn command_is_quoted_per_shell() {
        let exe = Path::new("/Users/o'neil/bin/fleetperch");
        assert_eq!(hook_command(exe, false), CMD);
        assert_eq!(
            hook_command(Path::new(r"C:\Program Files\fleetperch.exe"), true),
            r"& 'C:\Program Files\fleetperch.exe' hook cursor"
        );
    }

    #[test]
    fn merge_keeps_user_hooks_and_round_trips() {
        let user = json!({
            "version": 1,
            "hooks": {
                "stop": [{ "command": "./hooks/audit.sh" }],
                "beforeShellExecution": [{ "command": "./hooks/guard.sh", "matcher": "rm" }]
            }
        });
        let once = add_hooks(user.clone(), CMD).unwrap();
        assert_eq!(add_hooks(once.clone(), CMD).unwrap(), once, "idempotent");
        let stop = once["hooks"]["stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2);
        assert_eq!(stop[0]["command"], "./hooks/audit.sh");
        assert_eq!(stop[1]["command"], CMD);
        assert_eq!(
            once["hooks"]["beforeShellExecution"]
                .as_array()
                .unwrap()
                .len(),
            1,
            "never adds to permission hooks"
        );
        assert!(once["hooks"].get("preToolUse").is_none());
        assert_eq!(remove_hooks(once), Some(user));
    }

    #[test]
    fn a_file_we_created_is_removed_entirely() {
        let added = add_hooks(json!({}), CMD).unwrap();
        assert_eq!(added["version"], 1);
        assert!(has_ours(&added));
        assert_eq!(remove_hooks(added), None);
        // Updating the binary path replaces our entries instead of adding more.
        let moved = add_hooks(
            add_hooks(json!({}), CMD).unwrap(),
            "'/new/fleetperch' hook cursor",
        )
        .unwrap();
        assert_eq!(moved["hooks"]["stop"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn unexpected_shapes_are_refused() {
        assert!(add_hooks(json!({ "version": 1, "hooks": [] }), CMD).is_err());
        assert!(add_hooks(json!({ "hooks": { "stop": { "command": "x" } } }), CMD).is_err());
        assert!(add_hooks(json!([]), CMD).is_err());
    }
}
