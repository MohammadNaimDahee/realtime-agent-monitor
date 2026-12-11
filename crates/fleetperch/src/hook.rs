//! `fleetperch hook <agent>`: invoked by an agent's hook system with a JSON payload on stdin.
//! Must be fast and must never break the agent: it always exits 0. It prints nothing, except
//! for a permission prompt the user answered in the dashboard: then it prints that decision.
//! A permission prompt may wait (only when the user turned dashboard approvals on); every
//! failure, timeout or missing daemon prints nothing, so the agent asks in the terminal.
//!
//! Cursor is the exception to "prints nothing": it expects a JSON reply on stdout, so its hooks
//! always get the pass-through reply for their event (`{"continue":true}` or `{}`), whether or
//! not the daemon is running (for a permission hook, which FleetPerch never installs, it exits 1
//! instead: Cursor's fail-open path). Cursor also runs Claude Code's hooks with Cursor payloads;
//! those are recognized by `cursor_version` and recorded as Cursor.

use crate::paths;
use fleetperch_adapters::cursor;
use fleetperch_core::brand;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const MAX_PAYLOAD: u64 = 4 * 1024 * 1024;
/// Longer than the longest dashboard wait (300 s), shorter than the hook's own timeout (330 s).
const PROMPT_READ_TIMEOUT: Duration = Duration::from_secs(320);
const MAX_RESPONSE: u64 = 64 * 1024;

pub fn run(agent: &str, event: Option<&str>, data_dir: Option<&std::path::PathBuf>) {
    let mut body = Vec::new();
    let read = std::io::stdin().take(MAX_PAYLOAD).read_to_end(&mut body);
    let parsed = serde_json::from_slice::<serde_json::Value>(&body).ok();
    let is_cursor = agent == cursor::ID || parsed.as_ref().is_some_and(cursor::is_cursor_payload);
    let agent = if is_cursor { cursor::ID } else { agent };
    let result = match read {
        Ok(_) => try_run(agent, event, data_dir, body, !is_cursor),
        Err(e) => Err(e.into()),
    };
    if let Err(e) = result {
        // Never surface errors to the agent; log only when debugging.
        if std::env::var_os("FLEETPERCH_DEBUG").is_some() {
            eprintln!("{} hook: {e:#}", brand::BIN);
        }
    }
    if is_cursor {
        let name = parsed
            .as_ref()
            .and_then(|v| v.get("hook_event_name"))
            .and_then(|e| e.as_str())
            .unwrap_or_default();
        match cursor::hook_reply(name) {
            cursor::HookReply::Print(reply) => {
                let mut out = std::io::stdout().lock();
                let _ = out.write_all(reply.as_bytes());
                let _ = out.flush();
            }
            // Exit 1 (not 2): Cursor's documented "hook failed, let the action through".
            cursor::HookReply::FailOpen => std::process::exit(1),
        }
    } else if agent == fleetperch_adapters::gemini::ID {
        // Gemini CLI parses a hook's stdout as JSON: an empty object means "no opinion".
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"{}");
        let _ = out.flush();
    }
}

/// `answerable`: whether a prompt may be held for a dashboard decision (never for Cursor,
/// whose reply is fixed).
fn try_run(
    agent: &str,
    event: Option<&str>,
    data_dir: Option<&std::path::PathBuf>,
    mut body: Vec<u8>,
    answerable: bool,
) -> anyhow::Result<()> {
    let dir = paths::data_dir(data_dir)?;
    let Some(info) = paths::read_daemon_info(&dir) else {
        return Ok(()); // daemon not running: nothing to do
    };
    if let Some(event) = event {
        body = with_event_name(&body, event)?;
    }
    let token = std::fs::read_to_string(dir.join("token"))?
        .trim()
        .to_owned();
    if !agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        anyhow::bail!("invalid agent id");
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(300))?;
    stream.set_write_timeout(Some(Duration::from_millis(500)))?;
    // Only Claude Code's prompts can be answered from the dashboard (never Cursor's, even
    // when Cursor runs Claude Code's hooks).
    let is_prompt = answerable
        && agent == fleetperch_adapters::claude_code::ID
        && serde_json::from_slice::<serde_json::Value>(&body)
            .ok()
            .is_some_and(|v| waits_for_answer(&v));
    stream.set_read_timeout(Some(if is_prompt {
        PROMPT_READ_TIMEOUT
    } else {
        Duration::from_millis(1500)
    }))?;
    let head = format!(
        "POST /api/hooks/{agent} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{hdr}: {token}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        port = info.port,
        hdr = brand::TOKEN_HEADER,
        len = body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    if !is_prompt {
        // Wait briefly for the response so the event is stored before the agent moves on.
        let mut sink = [0u8; 256];
        let _ = stream.read(&mut sink);
        return Ok(());
    }
    let mut resp = Vec::new();
    stream.take(MAX_RESPONSE).read_to_end(&mut resp)?;
    if let Some(decision) = decision_from_response(&resp) {
        let mut out = std::io::stdout().lock();
        out.write_all(decision.as_bytes())?;
        out.flush()?;
    }
    Ok(())
}

/// Add `hook_event_name` to a payload that lacks it (Copilot CLI's camelCase payloads don't
/// name their event, so the hook command passes it as `--event`). An existing name wins.
fn with_event_name(body: &[u8], event: &str) -> anyhow::Result<Vec<u8>> {
    if event.is_empty() || !event.chars().all(|c| c.is_ascii_alphanumeric()) {
        anyhow::bail!("invalid event name");
    }
    let mut v: serde_json::Value = serde_json::from_slice(body)?;
    let Some(obj) = v.as_object_mut() else {
        anyhow::bail!("hook payload is not a JSON object");
    };
    obj.entry("hook_event_name")
        .or_insert_with(|| serde_json::Value::String(event.to_owned()));
    Ok(serde_json::to_vec(&v)?)
}

/// Prompts the dashboard may answer: permission prompts, and Claude Code's questions (which
/// reach the `PreToolUse` hook before they are shown).
fn waits_for_answer(v: &serde_json::Value) -> bool {
    match v.get("hook_event_name").and_then(|e| e.as_str()) {
        Some("PermissionRequest") => true,
        Some("PreToolUse") => {
            v.get("tool_name").and_then(|t| t.as_str()) == Some(crate::approvals::ASK_TOOL)
        }
        _ => false,
    }
}

/// The decision JSON in a `200 OK` response from the daemon, if it holds one.
fn decision_from_response(resp: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(resp).ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(body.trim()).ok()?;
    let out = v.get("hookSpecificOutput")?;
    if out.get("decision").is_none() && out.get("permissionDecision").is_none() {
        return None;
    }
    serde_json::to_string(&v).ok()
}

#[cfg(test)]
mod tests {
    use super::decision_from_response;

    #[test]
    fn prints_only_a_real_decision() {
        let ok = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\r\n{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"allow\"}}}";
        assert!(decision_from_response(ok).unwrap().contains("\"allow\""));
        assert_eq!(
            decision_from_response(b"HTTP/1.1 204 No Content\r\n\r\n"),
            None
        );
        assert_eq!(
            decision_from_response(b"HTTP/1.1 200 OK\r\n\r\n{\"ok\":true}"),
            None
        );
        assert_eq!(decision_from_response(b"garbage"), None);
        let answer = b"HTTP/1.1 200 OK\r\n\r\n{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"permissionDecision\":\"allow\",\"updatedInput\":{}}}";
        assert!(decision_from_response(answer).is_some());
    }

    #[test]
    fn event_name_is_added_but_never_overrides() {
        let out = super::with_event_name(br#"{"sessionId":"s"}"#, "agentStop").unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["hook_event_name"], "agentStop");
        let out = super::with_event_name(br#"{"hook_event_name":"Notification"}"#, "notification")
            .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["hook_event_name"], "Notification");
        assert!(super::with_event_name(b"{}", "a b").is_err());
        assert!(super::with_event_name(b"[]", "agentStop").is_err());
        assert!(super::with_event_name(b"nope", "agentStop").is_err());
    }

    #[test]
    fn waits_only_for_prompts_and_questions() {
        use serde_json::json;
        assert!(super::waits_for_answer(
            &json!({ "hook_event_name": "PermissionRequest" })
        ));
        assert!(super::waits_for_answer(
            &json!({ "hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion" })
        ));
        assert!(!super::waits_for_answer(
            &json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash" })
        ));
        assert!(!super::waits_for_answer(
            &json!({ "hook_event_name": "Stop" })
        ));
    }
}
