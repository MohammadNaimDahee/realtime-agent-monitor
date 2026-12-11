//! `fleetperch init` / `fleetperch uninstall`: add or remove agent hooks with consent.
//! Edits are merged (never overwrite), backed up, atomic, idempotent and fully reversible.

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

fn claude_settings_path() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|h| h.join(".claude")))
        .map(|d| d.join("settings.json"))
}

fn hook_command(agent: &str) -> Result<String> {
    let exe = std::env::current_exe().context("locating the fleetperch binary")?;
    let exe = exe.canonicalize().unwrap_or(exe);
    if exe.components().any(|c| c.as_os_str() == "target") {
        eprintln!(
            "note: hooks will point at a development build ({}).",
            exe.display()
        );
    }
    Ok(format!("\"{}\" hook {agent}", exe.display()))
}

/// Gemini CLI hook events FleetPerch listens to: lifecycle and attention only, so no hook runs
/// on every tool call (the chat recording already covers tool activity).
const GEMINI_EVENTS: &[&str] = &[
    "SessionStart",
    "SessionEnd",
    "BeforeAgent",
    "AfterAgent",
    "Notification",
];

/// Gemini CLI hook timeouts are in milliseconds. Our hook returns within a second or two even
/// when the daemon hangs (its own connect, write and read timeouts).
const GEMINI_TIMEOUT_MS: u32 = 5000;

/// `~/.gemini/settings.json` (or under `GEMINI_CLI_HOME`), when Gemini CLI looks installed.
fn gemini_settings_path() -> Option<PathBuf> {
    let dir = std::env::var_os("GEMINI_CLI_HOME")
        .map(PathBuf::from)
        .or_else(dirs::home_dir)?
        .join(".gemini");
    dir.exists().then(|| dir.join("settings.json"))
}

/// Pure transformation (tested): add our Gemini CLI hook entries, replacing earlier ones of ours.
pub fn add_gemini_hooks(mut settings: Value, command: &str) -> Value {
    if !settings.is_object() {
        settings = json!({});
    }
    let root = settings.as_object_mut().expect("object");
    let hooks = root.entry("hooks").or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks = hooks.as_object_mut().expect("object");
    for ev in GEMINI_EVENTS {
        let list = hooks.entry(*ev).or_insert_with(|| json!([]));
        if !list.is_array() {
            *list = json!([]);
        }
        let arr = list.as_array_mut().expect("array");
        arr.retain(|e| !is_ours(e));
        arr.push(gemini_entry(command));
    }
    settings
}

fn gemini_entry(command: &str) -> Value {
    json!({ "hooks": [{
        "type": "command",
        "name": brand::BIN,
        "command": command,
        "timeout": GEMINI_TIMEOUT_MS,
    }] })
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
/// Claude Code and Gemini CLI share this `hooks` layout.
pub fn remove_hooks(mut settings: Value) -> Value {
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
        let backup = path.with_extension(format!("json.{}-backup-{stamp}", brand::BIN));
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
    println!("Session logs are read automatically. Nothing to configure for:");
    for a in fleetperch_adapters::all() {
        println!(
            "  {} {}",
            if a.detect() { "✓" } else { "·" },
            a.display_name()
        );
    }
    println!();
    install_claude(yes)?;
    install_gemini(yes)
}

/// Gemini CLI: optional hooks for "waiting for approval", "finished" and session start/end.
/// Asked separately from Claude Code; skipped when Gemini CLI is not installed.
fn install_gemini(yes: bool) -> Result<()> {
    let Some(path) = gemini_settings_path() else {
        return Ok(());
    };
    let command = hook_command(fleetperch_adapters::gemini::ID)?;
    let before = read_json(&path)?;
    let after = add_gemini_hooks(before.clone(), &command);
    println!();
    if before == after {
        println!("Gemini CLI hooks are already installed.");
        return Ok(());
    }
    println!(
        "Gemini CLI: add hooks to {} so {} can tell you when Gemini waits for your",
        path.display(),
        brand::NAME
    );
    println!(
        "approval or finishes a turn. Hooks used: {}.",
        GEMINI_EVENTS.join(", ")
    );
    println!(
        "They return immediately and do nothing when {} is not running. Without them,\n\
         {} still shows Gemini CLI sessions from its chat recordings.\n",
        brand::NAME,
        brand::NAME
    );
    println!("Added to \"hooks\" (one entry per event):");
    println!(
        "{}\n",
        serde_json::to_string_pretty(&gemini_entry(&command))?
    );
    if !yes && !confirm("Apply this change to Gemini CLI's settings?") {
        println!("No changes made to Gemini CLI.");
        return Ok(());
    }
    write_atomic(&path, &after)?;
    println!("Done. Undo any time with `{} uninstall`.", brand::BIN);
    Ok(())
}

fn install_claude(yes: bool) -> Result<()> {
    let Some(path) = claude_settings_path() else {
        return Ok(());
    };
    let command = hook_command(fleetperch_adapters::claude_code::ID)?;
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
    let exe = std::env::current_exe().context("locating the fleetperch binary")?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let claude = format!(
        "\"{}\" hook {}",
        exe.display(),
        fleetperch_adapters::claude_code::ID
    );
    check_one("Claude Code", claude_settings_path(), |v| {
        add_claude_hooks(v, &claude)
    });
    let gemini = format!(
        "\"{}\" hook {}",
        exe.display(),
        fleetperch_adapters::gemini::ID
    );
    check_one("Gemini CLI", gemini_settings_path(), |v| {
        add_gemini_hooks(v, &gemini)
    });
    Ok(())
}

fn has_our_hooks(settings: &Value) -> bool {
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

/// Report whether one agent's installed hooks match what this version would write.
fn check_one(name: &str, path: Option<PathBuf>, add: impl Fn(Value) -> Value) {
    let Some(before) = path.and_then(|p| read_json(&p).ok()) else {
        return;
    };
    if !has_our_hooks(&before) {
        return;
    }
    if add(before.clone()) != before {
        println!(
            "This version changes {}'s {name} hooks. Run `{} init` to review and apply the change.",
            brand::NAME,
            brand::BIN
        );
    } else {
        println!("{name} hooks are up to date.");
    }
}

pub fn uninstall(yes: bool) -> Result<()> {
    let mut found = false;
    for path in [claude_settings_path(), gemini_settings_path()]
        .into_iter()
        .flatten()
    {
        let before = read_json(&path)?;
        let after = remove_hooks(before.clone());
        if before == after {
            continue;
        }
        found = true;
        if !yes
            && !confirm(&format!(
                "Remove {} hooks from {}?",
                brand::NAME,
                path.display()
            ))
        {
            println!("No changes made to {}.", path.display());
            continue;
        }
        write_atomic(&path, &after)?;
        println!("Removed from {}.", path.display());
    }
    if !found {
        println!("No {} hooks found.", brand::NAME);
    }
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
        assert_eq!(remove_hooks(added), user);
        let bare = json!({ "model": "opus" });
        assert_eq!(
            remove_hooks(add_claude_hooks(
                bare.clone(),
                "fleetperch hook claude-code"
            )),
            bare
        );
    }

    #[test]
    fn gemini_hooks_merge_and_round_trip() {
        let user = json!({
            "theme": "dark",
            "hooksConfig": { "enabled": true },
            "hooks": {
                "AfterAgent": [{ "hooks": [{ "type": "command", "command": "notify-me" }] }],
                "BeforeTool": [{ "matcher": "run_shell_command", "hooks": [{ "type": "command", "command": "guard.sh" }] }]
            }
        });
        let cmd = "\"/opt/bin/fleetperch\" hook gemini";
        let once = add_gemini_hooks(user.clone(), cmd);
        assert_eq!(add_gemini_hooks(once.clone(), cmd), once, "idempotent");
        let after = once["hooks"]["AfterAgent"].as_array().unwrap();
        assert_eq!(after.len(), 2, "user's own AfterAgent hook kept");
        assert_eq!(after[0]["hooks"][0]["command"], "notify-me");
        assert_eq!(after[1]["hooks"][0]["timeout"], GEMINI_TIMEOUT_MS);
        assert!(after[1].get("matcher").is_none());
        assert_eq!(once["hooks"]["BeforeTool"], user["hooks"]["BeforeTool"]);
        assert!(once["hooks"]["Notification"].is_array());
        assert!(has_our_hooks(&once) && !has_our_hooks(&user));
        assert_eq!(remove_hooks(once), user);
        // A user command that merely mentions "gemini" is not ours.
        let other = json!({ "hooks": { "AfterAgent": [{ "hooks": [{ "type": "command", "command": "log hook gemini" }] }] } });
        assert_eq!(remove_hooks(other.clone()), other);
    }
}
