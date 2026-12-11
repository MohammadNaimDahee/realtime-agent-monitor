//! `fleetperch init` / `fleetperch uninstall`: add or remove agent hooks with consent.
//! Edits are merged (never overwrite), backed up, atomic, idempotent and fully reversible.

pub mod copilot;
pub mod cursor;
mod gemini;

use crate::paths;
use anyhow::{Context, Result};
use fleetperch_core::brand;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// Claude Code hook events FleetPerch listens to. Kept to lifecycle/attention events so that
/// no hook runs on every tool call (the transcript already covers tool activity).
const CLAUDE_EVENTS: &[&str] = &[
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "Notification",
    "Stop",
    "SubagentStop",
];

/// The permission-prompt hook. It returns at once unless the user turned on "Answer approvals
/// from the dashboard"; then it waits at most the chosen time (up to 300 s), so this timeout
/// only has to outlast that. No `onFailure`: a failure or timeout means "no decision", and
/// Claude Code shows its own prompt.
const PERMISSION_EVENT: &str = "PermissionRequest";
const PERMISSION_TIMEOUT_SECS: u32 = 330;

/// Claude Code's questions (`AskUserQuestion`) reach `PreToolUse` before they are shown. Only
/// that tool matches, so no hook runs on other tool calls. Same wait rules as permissions.
const QUESTION_EVENT: &str = "PreToolUse";
const QUESTION_MATCHER: &str = "AskUserQuestion";

/// The hooks that may wait for an answer from the dashboard: (event, matcher).
const PROMPT_HOOKS: &[(&str, &str)] =
    &[(PERMISSION_EVENT, "*"), (QUESTION_EVENT, QUESTION_MATCHER)];

fn permission_entry(command: &str) -> Value {
    prompt_entry(command, "*")
}

fn prompt_entry(command: &str, matcher: &str) -> Value {
    json!({
        "matcher": matcher,
        "hooks": [{
            "type": "command",
            "command": command,
            "timeout": PERMISSION_TIMEOUT_SECS,
            "statusMessage": format!("Also asking in {}", brand::NAME),
        }]
    })
}

/// Read-only: are our prompt hooks (permissions and questions) in Claude Code's user settings?
pub fn permission_hook_installed() -> bool {
    let Some(path) = claude_settings_path() else {
        return false;
    };
    let Ok(v) = read_json(&path) else {
        return false;
    };
    PROMPT_HOOKS.iter().all(|(ev, matcher)| {
        v.get("hooks")
            .and_then(|h| h.get(*ev))
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|e| {
                    is_ours(e) && e.get("matcher").and_then(Value::as_str) == Some(*matcher)
                })
            })
    })
}

/// Read-only state of our Claude Code hooks (for `fleetperch doctor`).
#[derive(Debug, PartialEq, Eq)]
pub enum HooksState {
    /// No Claude Code configuration directory.
    NoClaude,
    /// `settings.json` exists but is not valid JSON.
    Unreadable,
    NotInstalled,
    /// Installed, but this version would write them differently (`init` updates them).
    Outdated,
    Current,
}

pub fn hooks_state() -> HooksState {
    let Some(path) = claude_settings_path() else {
        return HooksState::NoClaude;
    };
    if !path.parent().is_some_and(Path::exists) {
        return HooksState::NoClaude;
    }
    let Ok(settings) = read_json(&path) else {
        return HooksState::Unreadable;
    };
    let ours = settings
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|h| {
            h.values()
                .filter_map(Value::as_array)
                .flatten()
                .any(is_ours)
        });
    if !ours {
        return HooksState::NotInstalled;
    }
    let Ok(exe) = hook_exe() else {
        return HooksState::Current;
    };
    let command = format!("\"{}\" hook claude-code", exe.display());
    if add_claude_hooks(settings.clone(), &command) == settings {
        HooksState::Current
    } else {
        HooksState::Outdated
    }
}

pub fn claude_settings_path() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".claude")))
        .map(|d| d.join("settings.json"))
}

/// The binary hooks should run: this one, by its canonical path, mapped to the
/// package manager's stable link (Homebrew `bin/`, Scoop `current/`) so hooks keep
/// working after `brew upgrade` or `scoop update` deletes the old version's directory.
fn hook_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("locating the fleetperch binary")?;
    Ok(paths::stable_exe(&exe.canonicalize().unwrap_or(exe)))
}

/// Say so once per `init` when the hooks would point at a `cargo build` output.
fn note_dev_build() {
    if let Ok(exe) = hook_exe() {
        if exe.components().any(|c| c.as_os_str() == "target") {
            eprintln!(
                "note: hooks will point at a development build ({}).",
                exe.display()
            );
        }
    }
}

fn hook_command() -> Result<String> {
    Ok(format!("\"{}\" hook claude-code", hook_exe()?.display()))
}

fn is_ours(entry: &Value) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hs| {
            hs.iter().any(|h| {
                h.get("command").and_then(Value::as_str).is_some_and(|c| {
                    c.contains(&format!("{} hook", brand::BIN))
                        || c.contains(" hook claude-code")
                        || (c.contains(brand::BIN) && c.ends_with(" hook gemini"))
                })
            })
        })
}

/// Pure transformation (tested): add our hook entries, replacing any previous ones of ours.
pub fn add_claude_hooks(mut settings: Value, command: &str) -> Value {
    if !settings.is_object() {
        settings = json!({});
    }
    let root = settings.as_object_mut().expect("object");
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks = hooks.as_object_mut().expect("object");
    for ev in CLAUDE_EVENTS {
        let list = hooks.entry(*ev).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let arr = list.as_array_mut().expect("array");
        arr.retain(|e| !is_ours(e));
        arr.push(json!({ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] }));
    }
    for (ev, matcher) in PROMPT_HOOKS {
        let list = hooks.entry(*ev).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let arr = list.as_array_mut().expect("array");
        arr.retain(|e| !is_ours(e));
        arr.push(prompt_entry(command, matcher));
    }
    settings
}

/// Pure transformation (tested): remove our hook entries and any containers left empty by that.
pub fn remove_claude_hooks(mut settings: Value) -> Value {
    if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        let mut empty = Vec::new();
        for (k, v) in hooks.iter_mut() {
            if let Some(arr) = v.as_array_mut() {
                let before = arr.len();
                arr.retain(|e| !is_ours(e));
                if arr.is_empty() && before > 0 {
                    empty.push(k.clone());
                }
            }
        }
        for k in empty {
            hooks.remove(&k);
        }
        if hooks.is_empty() {
            if let Some(o) = settings.as_object_mut() {
                o.remove("hooks");
            }
        }
    }
    settings
}

fn read_json(path: &Path) -> Result<Value> {
    match std::fs::read_to_string(path) {
        Ok(s) if s.trim().is_empty() => Ok(Value::Object(Map::new())),
        Ok(s) => serde_json::from_str(&s)
            .with_context(|| format!("{} is not valid JSON; not touching it", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Object(Map::new())),
        Err(e) => Err(e.into()),
    }
}

fn write_atomic(path: &Path, value: &Value) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        let stamp = chrono_stamp();
        // Never overwrite an earlier backup (an `init` and `uninstall` in the same second
        // would otherwise lose the copy of the original file).
        let backup = (0..)
            .map(|n| {
                let suffix = if n == 0 {
                    String::new()
                } else {
                    format!("-{n}")
                };
                path.with_extension(format!("json.{}-backup-{stamp}{suffix}", brand::BIN))
            })
            .find(|p| !p.exists())
            .context("no free backup file name")?;
        std::fs::copy(path, &backup)
            .with_context(|| format!("backing up to {}", backup.display()))?;
        println!("Backup: {}", backup.display());
    }
    let tmp = path.with_extension("json.tmp");
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn chrono_stamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs().to_string())
        .unwrap_or_default()
}

pub fn confirm(question: &str) -> bool {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}

pub fn install(yes: bool) -> Result<()> {
    println!("{} setup\n", brand::NAME);
    println!("Agents found on this machine:");
    for a in fleetperch_adapters::all() {
        println!(
            "  {} {}",
            if a.detect() { "✓" } else { "·" },
            a.display_name()
        );
    }
    println!("Session logs (Claude Code, Codex, Copilot CLI, Aider) and OpenCode's history are read automatically.");
    println!(
        "Hooks and plugins add real-time signals (Cursor is seen through hooks only); each change"
    );
    println!("below is shown and asked for first.\n");
    // Each agent's setup is independent: a problem with one must not stop the other.
    note_dev_build();
    let claude = install_claude(yes);
    println!();
    let copilot = copilot::install(yes);
    println!();
    let opencode = crate::opencode_plugin::install(yes);
    let gemini = gemini::install(yes);
    println!();
    let cursor = cursor::install(yes);
    claude.and(copilot).and(opencode).and(gemini).and(cursor)
}

fn install_claude(yes: bool) -> Result<()> {
    let Some(path) = claude_settings_path() else {
        return Ok(());
    };
    let command = hook_command()?;
    let before = read_json(&path)?;
    let after = add_claude_hooks(before.clone(), &command);
    if before == after {
        println!("Claude Code hooks are already installed.");
        return Ok(());
    }
    println!(
        "Claude Code: add hooks to {} so {} can tell you when Claude",
        path.display(),
        brand::NAME
    );
    println!(
        "waits for your approval or finishes. Hooks used: {}.",
        CLAUDE_EVENTS.join(", ")
    );
    println!(
        "They return immediately and do nothing when {} is not running.\n",
        brand::NAME
    );
    println!("Added to \"hooks\" (one entry per event):");
    println!(
        "{}\n",
        serde_json::to_string_pretty(
            &json!({ "hooks": [{ "type": "command", "command": command, "timeout": 5 }] })
        )?
    );
    println!(
        "Plus a {PERMISSION_EVENT} hook, so you can answer permission prompts from the dashboard.\n\
         It does nothing until you turn that on in Settings. When on, it waits for your answer\n\
         up to the time you chose, then Claude Code asks in the terminal as usual. It never\n\
         allows anything by itself:"
    );
    println!(
        "{}\n",
        serde_json::to_string_pretty(&json!({ PERMISSION_EVENT: [permission_entry(&command)] }))?
    );
    println!(
        "Plus a {QUESTION_EVENT} hook for {QUESTION_MATCHER} only, so Claude's questions show up in\n\
         {name} with their options, and you can answer them there when dashboard answers are on.\n\
         Otherwise it returns at once and Claude asks in the terminal:",
        name = brand::NAME
    );
    println!(
        "{}\n",
        serde_json::to_string_pretty(
            &json!({ QUESTION_EVENT: [prompt_entry(&command, QUESTION_MATCHER)] })
        )?
    );
    if !yes && !confirm("Apply this change?") {
        println!("No changes made.");
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

/// After an update: if the user installed our hooks and this version would write them
/// differently, say so. Never changes anything (that stays `init`, with consent).
pub fn check() -> Result<()> {
    let claude = check_claude();
    let copilot = copilot::check();
    let opencode = crate::opencode_plugin::check();
    let gemini = gemini::check();
    let cursor = cursor::check();
    claude.and(copilot).and(opencode).and(gemini).and(cursor)
}

fn check_claude() -> Result<()> {
    let Some(path) = claude_settings_path() else {
        return Ok(());
    };
    let Ok(before) = read_json(&path) else {
        return Ok(());
    };
    let ours = before
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(|h| {
            h.values()
                .filter_map(Value::as_array)
                .flatten()
                .any(is_ours)
        });
    if !ours {
        return Ok(());
    }
    let command = format!("\"{}\" hook claude-code", hook_exe()?.display());
    if add_claude_hooks(before.clone(), &command) != before {
        println!(
            "This version changes {}'s Claude Code hooks. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        );
    } else {
        println!("Claude Code hooks are up to date.");
    }
    Ok(())
}

pub fn uninstall(yes: bool) -> Result<()> {
    let claude = uninstall_claude(yes);
    let copilot = copilot::uninstall(yes);
    let opencode = crate::opencode_plugin::uninstall(yes);
    let gemini = gemini::uninstall(yes);
    let cursor = cursor::uninstall(yes);
    claude.and(copilot).and(opencode).and(gemini).and(cursor)
}

fn uninstall_claude(yes: bool) -> Result<()> {
    let Some(path) = claude_settings_path() else {
        return Ok(());
    };
    let before = read_json(&path)?;
    let after = remove_claude_hooks(before.clone());
    if before == after {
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
    write_atomic(&path, &after)?;
    println!("Removed.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_preserves_user_settings_and_is_idempotent() {
        let user = json!({
            "model": "opus",
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] }
        });
        let cmd = "\"/usr/local/bin/fleetperch\" hook claude-code";
        let once = add_claude_hooks(user.clone(), cmd);
        let twice = add_claude_hooks(once.clone(), cmd);
        assert_eq!(once, twice);
        assert_eq!(once["model"], "opus");
        let stop = once["hooks"]["Stop"].as_array().unwrap();
        assert_eq!(stop.len(), 2, "user's own Stop hook kept");
        assert_eq!(stop[0]["hooks"][0]["command"], "say done");
        let perm = once["hooks"]["PermissionRequest"].as_array().unwrap();
        assert_eq!(perm.len(), 1);
        assert_eq!(perm[0]["matcher"], "*");
        assert!(
            perm[0]["hooks"][0].get("onFailure").is_none(),
            "failure must not deny"
        );
        let pre = once["hooks"]["PreToolUse"].as_array().unwrap();
        assert_eq!(pre.len(), 1);
        assert_eq!(pre[0]["matcher"], "AskUserQuestion");
        // Keys keep their original order (serde_json preserve_order).
        assert_eq!(once.as_object().unwrap().keys().next().unwrap(), "model");
    }

    #[test]
    fn remove_restores_original() {
        let user = json!({
            "model": "opus",
            "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] }
        });
        let added = add_claude_hooks(user.clone(), "\"/x/fleetperch\" hook claude-code");
        assert_eq!(remove_claude_hooks(added), user);
        let bare = json!({ "model": "opus" });
        assert_eq!(
            remove_claude_hooks(add_claude_hooks(
                bare.clone(),
                "fleetperch hook claude-code"
            )),
            bare
        );
    }
}
