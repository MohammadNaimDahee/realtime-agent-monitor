//! GitHub Copilot CLI hooks. Copilot loads every `$COPILOT_HOME/hooks/*.json` (default
//! `~/.copilot/hooks/`) and runs all of them, so FleetPerch keeps its hooks in a file of its
//! own there instead of editing the user's `settings.json`: nothing of the user's is changed,
//! and `uninstall` removes exactly that file.
//!
//! Only lifecycle and attention hooks are installed. In particular no `preToolUse` (it runs on
//! every tool call, and Copilot denies the tool when that hook exits non-zero, e.g. after
//! FleetPerch was removed) and no `permissionRequest` (exit code 2 denies; the prompt itself
//! is already in the session log).

use super::{confirm, hook_exe, read_json, write_atomic};
use anyhow::Result;
use fleetperch_adapters::copilot::{copilot_home, ID};
use fleetperch_core::brand;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// (Copilot hook event, matcher). The notification matcher keeps background-task
/// notifications (shell or agent finished) from starting a process for nothing.
const EVENTS: &[(&str, Option<&str>)] = &[
    ("sessionStart", None),
    ("sessionEnd", None),
    ("userPromptSubmitted", None),
    ("agentStop", None),
    ("notification", Some("permission_prompt|elicitation_dialog")),
];

/// Copilot's default is 30 s; ours return in milliseconds, so a short cap is plenty.
const TIMEOUT_SECS: u32 = 5;

fn hooks_path() -> Option<PathBuf> {
    copilot_home().map(|h| h.join("hooks").join(format!("{}.json", brand::BIN)))
}

/// POSIX single-quoting: safe for any path, including spaces, `$` and quotes.
pub(super) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// PowerShell single-quoting (literal string; `'` doubles).
pub(super) fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Pure (tested): the whole hooks file for a given binary path.
pub fn hooks_config(exe: &Path) -> Value {
    let exe = exe.to_string_lossy();
    let mut hooks = Map::new();
    for (event, matcher) in EVENTS {
        let args = format!("hook {ID} --event {event}");
        let mut entry = json!({
            "type": "command",
            "bash": format!("{} {args}", sh_quote(&exe)),
            "powershell": format!("& {} {args}", ps_quote(&exe)),
            "timeoutSec": TIMEOUT_SECS,
        });
        if let Some(m) = matcher {
            entry["matcher"] = json!(m);
        }
        hooks.insert((*event).to_owned(), json!([entry]));
    }
    json!({ "version": 1, "hooks": hooks })
}

/// Whether a hooks file is FleetPerch's (so `uninstall` never deletes someone else's file).
fn is_ours(v: &Value) -> bool {
    let needle = format!(" hook {ID} ");
    v.get("hooks").and_then(Value::as_object).is_some_and(|h| {
        h.values()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|e| e.get("bash").and_then(Value::as_str))
            .any(|c| c.contains(&needle))
    })
}

pub fn install(yes: bool) -> Result<()> {
    let Some(path) = hooks_path() else {
        return Ok(());
    };
    // `<copilot home>/hooks/<file>`: no Copilot home means Copilot CLI isn't set up here.
    if !path
        .parent()
        .and_then(Path::parent)
        .is_some_and(Path::exists)
    {
        println!("GitHub Copilot CLI: not found, skipped.");
        return Ok(());
    }
    let after = hooks_config(&hook_exe()?);
    let existing = path.exists();
    if existing && read_json(&path).ok().as_ref() == Some(&after) {
        println!("GitHub Copilot CLI hooks are already installed.");
        return Ok(());
    }
    println!(
        "GitHub Copilot CLI: {} {} so {} can tell you right away when Copilot",
        if existing { "update" } else { "create" },
        path.display(),
        brand::NAME
    );
    println!("waits for your approval or finishes its turn. Copilot loads every file in that");
    println!(
        "folder; your own settings and hooks are not touched. Hooks used: {}.",
        EVENTS
            .iter()
            .map(|(e, _)| *e)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "They return immediately, never block or approve anything, and do nothing when {} is not running.\n",
        brand::NAME
    );
    println!("{}\n", serde_json::to_string_pretty(&after)?);
    if !yes && !confirm("Apply this change?") {
        println!("No changes made.");
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

/// For `doctor`: whether FleetPerch's Copilot hooks file is present and current.
pub enum HooksState {
    NoCopilot,
    NotInstalled,
    Current,
    Outdated,
}

pub fn hooks_state() -> HooksState {
    let Some(path) = hooks_path() else {
        return HooksState::NoCopilot;
    };
    if !path
        .parent()
        .and_then(Path::parent)
        .is_some_and(Path::exists)
    {
        return HooksState::NoCopilot;
    }
    match read_json(&path) {
        Ok(v) if is_ours(&v) => match hook_exe() {
            Ok(exe) if hooks_config(&exe) == v => HooksState::Current,
            _ => HooksState::Outdated,
        },
        _ => HooksState::NotInstalled,
    }
}

pub fn check() -> Result<()> {
    let Some(path) = hooks_path() else {
        return Ok(());
    };
    let Ok(before) = read_json(&path) else {
        return Ok(());
    };
    if !is_ours(&before) {
        return Ok(());
    }
    if hooks_config(&hook_exe()?) != before {
        println!(
            "This version changes {}'s GitHub Copilot CLI hooks. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        );
    } else {
        println!("GitHub Copilot CLI hooks are up to date.");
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
    let ours = read_json(&path).is_ok_and(|v| is_ours(&v));
    if !ours {
        println!(
            "{} was not written by {}; leaving it alone.",
            path.display(),
            brand::NAME
        );
        return Ok(());
    }
    if !yes && !confirm(&format!("Remove {}?", path.display())) {
        println!("No changes made.");
        return Ok(());
    }
    std::fs::remove_file(&path)?;
    println!("Removed {}.", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_quotes_paths_and_installs_only_safe_events() {
        let v = hooks_config(Path::new("/Users/o'neil/My Tools/fleetperch"));
        assert_eq!(v["version"], 1);
        let hooks = v["hooks"].as_object().unwrap();
        assert!(!hooks.contains_key("preToolUse"), "fail-closed hook");
        assert!(!hooks.contains_key("permissionRequest"), "exit 2 denies");
        let stop = &hooks["agentStop"][0];
        assert_eq!(
            stop["bash"],
            r#"'/Users/o'\''neil/My Tools/fleetperch' hook copilot --event agentStop"#
        );
        assert_eq!(
            stop["powershell"],
            "& '/Users/o''neil/My Tools/fleetperch' hook copilot --event agentStop"
        );
        assert_eq!(stop["timeoutSec"], 5);
        assert_eq!(
            hooks["notification"][0]["matcher"],
            "permission_prompt|elicitation_dialog"
        );
        assert!(is_ours(&v));
        assert!(!is_ours(
            &json!({ "version": 1, "hooks": { "agentStop": [{ "bash": "say done" }] } })
        ));
        assert!(!is_ours(&json!(null)));
    }
}
