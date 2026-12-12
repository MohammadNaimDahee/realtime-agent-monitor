//! Fixture-driven tests for the Cursor (hooks) and Aider (per-project markdown) adapters:
//! normalized output, idempotency through the store, and that the attention rules fire.

use fleetperch_adapters::aider::Aider;
use fleetperch_adapters::cursor::Cursor;
use fleetperch_adapters::Adapter;
use fleetperch_core::store::Store;
use fleetperch_core::{Batch, EventKind, SessionPatch, SessionStatus};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn kinds(b: &Batch) -> Vec<EventKind> {
    b.events.iter().map(|e| e.kind).collect()
}

// ---- Cursor (hooks only) ----

fn cursor_hooks() -> Batch {
    let text = std::fs::read_to_string(fixture("cursor/hooks.jsonl")).unwrap();
    let mut out = Batch::default();
    for (i, line) in text.lines().enumerate() {
        let Ok(p) = serde_json::from_str::<Value>(line) else {
            continue; // the hook client forwards only JSON payloads
        };
        out.extend(Cursor.handle_hook(&p, 1_000_000 + i as i64));
    }
    out
}

#[test]
fn cursor_hook_payloads() {
    use EventKind::*;
    let b = cursor_hooks();
    assert_eq!(
        kinds(&b),
        vec![
            SessionStart,
            Prompt,
            Thinking,
            FileEdit,
            CommandExec,
            McpCall,
            Error,
            AssistantMessage,
            Idle,
            Idle, // the same stop through Claude Code's hook: same id, stored once
            SessionEnd,
        ]
    );
    let stops: Vec<_> = b.events.iter().filter(|e| e.kind == Idle).collect();
    assert_eq!(stops[0].id, stops[1].id);
    let cmd = b.events.iter().find(|e| e.kind == CommandExec).unwrap();
    assert_eq!(
        cmd.payload["command"],
        "git push --force origin feature/config"
    );
    let edit = b.events.iter().find(|e| e.kind == FileEdit).unwrap();
    assert_eq!(edit.payload["path"], "/work/demo-repo/src/config.ts");
    assert_eq!(
        edit.payload["edits"][0]["new_string"],
        "export function loadConfig()"
    );
    let mcp = b.events.iter().find(|e| e.kind == McpCall).unwrap();
    assert_eq!(mcp.payload["input"]["title"], "Rename config loader");
    let first = |f: fn(&SessionPatch) -> Option<String>| b.sessions.iter().find_map(f);
    assert_eq!(first(|s| s.cwd.clone()).as_deref(), Some("/work/demo-repo"));
    assert_eq!(
        first(|s| s.model.clone()).as_deref(),
        Some("claude-sonnet-4-5")
    );
    assert_eq!(
        first(|s| s.agent_version.clone()).as_deref(),
        Some("3.13.25")
    );
    assert_eq!(
        first(|s| s.title.clone()).as_deref(),
        Some("Rename the config loader and push the branch")
    );
    assert!(
        !format!("{b:?}").contains("dev@example.com"),
        "email never stored"
    );
}

#[test]
fn cursor_reingest_is_noop_and_rules_fire() {
    let b = cursor_hooks();
    let mut store = Store::open_in_memory().unwrap();
    let first = store.ingest(b.clone(), 1_000_100).unwrap();
    assert_eq!(
        first.events.len(),
        b.events.len() - 1,
        "duplicate stop collapsed"
    );
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == "risky.force-push"));
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == "attention.error"));
    assert!(store.ingest(b, 1_000_100).unwrap().events.is_empty());
    let s = store
        .session("c0ffee00-0000-4000-8000-000000000001")
        .unwrap()
        .unwrap();
    assert_eq!(s.agent, "cursor");
    assert_eq!(s.status, SessionStatus::Ended);
}

// ---- Aider (per-project markdown history) ----

/// Parse the complete lines of a file the way the tailer does (the truncated last line waits),
/// with one `end_of_read` at the end.
fn parse_aider(path: &Path) -> Batch {
    let bytes = std::fs::read(path).unwrap();
    let last_nl = bytes.iter().rposition(|&b| b == b'\n').unwrap();
    let text = std::str::from_utf8(&bytes[..last_nl]).unwrap();
    let mut ctx = Value::Null;
    let mut out = Batch::default();
    for line in text.split('\n') {
        out.extend(Aider.parse_line(path, line, &mut ctx));
    }
    out.extend(Aider.end_of_read(path, &mut ctx));
    out
}

fn local_ms(s: &str) -> i64 {
    use chrono::TimeZone;
    let n = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap();
    chrono::Local
        .from_local_datetime(&n)
        .earliest()
        .unwrap()
        .timestamp_millis()
}

#[test]
fn aider_chat_history() {
    use EventKind::*;
    let path = fixture("aider/.aider.chat.history.md");
    let b = parse_aider(&path);
    assert_eq!(
        kinds(&b),
        vec![
            SessionStart,
            Prompt,
            AssistantMessage,
            Usage,
            FileEdit,
            ToolCall, // commit
            SessionEnd,
            SessionStart,
            Prompt,
            Thinking,
            AssistantMessage,
            Usage,
            CommandExec, // Running pytest -q
            ToolCall,    // /add
            CommandExec, // !cat …
            Error,
        ]
    );
    let sids: std::collections::BTreeSet<_> = b.events.iter().map(|e| &e.session_id).collect();
    assert_eq!(sids.len(), 2, "one session per run");
    assert!(b.events.iter().all(|e| e.session_id.starts_with("aider-")));

    let prompts: Vec<_> = b.events.iter().filter(|e| e.kind == Prompt).collect();
    assert_eq!(prompts[0].payload["text"], "Add a greet function to app.py");
    assert_eq!(
        prompts[1].payload["text"],
        "Run the tests and fix what fails.\nKeep the change small."
    );
    let replies: Vec<_> = b
        .events
        .iter()
        .filter(|e| e.kind == AssistantMessage)
        .collect();
    let second = replies[1].payload["text"].as_str().unwrap();
    assert!(second.contains("#### not a prompt: inside a code fence"));
    assert!(!second.contains("<think>"));
    assert!(
        replies[0].payload["text"]
            .as_str()
            .unwrap()
            .contains("main`.\n\napp.py"),
        "paragraph breaks kept"
    );
    let think = b.events.iter().find(|e| e.kind == Thinking).unwrap();
    assert_eq!(think.payload["text"], "The tests should run first.");

    let edit = b.events.iter().find(|e| e.kind == FileEdit).unwrap();
    assert_eq!(edit.payload["relative_path"], "app.py");
    // Compare path components so `\` on Windows matches too.
    assert!(std::path::Path::new(edit.payload["path"].as_str().unwrap())
        .ends_with(std::path::Path::new("aider").join("app.py")));
    assert_eq!(edit.payload["edits"][0]["old_string"], "def main():");

    let usage: Vec<_> = b.events.iter().filter(|e| e.kind == Usage).collect();
    assert_eq!(usage[0].payload["input"], 2300);
    assert_eq!(usage[0].payload["output"], 120);
    assert_eq!(usage[1].payload["input"], 12_000 - 3_400 - 1_200);
    assert_eq!(usage[1].payload["cache_write"], 3_400);
    assert_eq!(usage[1].payload["cache_read"], 1_200);
    assert_eq!(usage[1].payload["cost_usd"], 0.02, "Cost on its own line");

    let cmds: Vec<_> = b.events.iter().filter(|e| e.kind == CommandExec).collect();
    assert_eq!(cmds[0].payload["command"], "pytest -q");
    assert_eq!(cmds[1].payload["command"], "cat ~/.aws/credentials");

    // Older runs are dated by their header; times only move forward within a run.
    let header = local_ms("2026-12-09 14:00:00");
    assert_eq!(b.events[0].ts, header);
    assert!(b.events[1..7]
        .iter()
        .all(|e| e.ts > header && e.ts < header + 1_000));
    assert!(b.events[7].ts >= local_ms("2026-12-10 09:30:00"));
    assert!(b.events.windows(2).skip(7).all(|w| w[0].ts <= w[1].ts));

    let models: Vec<_> = b.sessions.iter().filter_map(|s| s.model.clone()).collect();
    assert_eq!(models, ["anthropic/claude-sonnet-4-5", "openai/o4-mini"]);
    assert!(b
        .sessions
        .iter()
        .any(|s| s.agent_version.as_deref() == Some("0.86.2")));
    assert!(b
        .sessions
        .iter()
        .any(|s| s.title.as_deref() == Some("Add a greet function to app.py")));
    let cwd = b.sessions.iter().find_map(|s| s.cwd.clone()).unwrap();
    assert!(cwd.ends_with("aider"));
}

#[test]
fn aider_turn_end_is_reported_when_the_writes_stop() {
    let dir = std::env::temp_dir().join(format!("fp-aider-idle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(".aider.chat.history.md");
    std::fs::write(&path, "").unwrap();
    let mut ctx = Value::Null;
    let mut read = |lines: &[&str]| {
        let mut b = Batch::default();
        for l in lines {
            b.extend(Aider.parse_line(&path, l, &mut ctx));
        }
        b.extend(Aider.end_of_read(&path, &mut ctx));
        b
    };
    let start = read(&[
        "",
        "# aider chat started at 2026-12-11 08:00:00",
        "",
        "#### Fix it  ",
    ]);
    assert_eq!(
        kinds(&start),
        [EventKind::SessionStart, EventKind::Prompt],
        "the prompt shows before the reply arrives"
    );
    let reply = read(&["", "Done."]);
    assert!(reply.events.is_empty(), "a reply waits for its end");
    let usage = read(&["", "> Tokens: 1k sent, 10 received.  "]);
    assert_eq!(
        kinds(&usage),
        [
            EventKind::AssistantMessage,
            EventKind::Usage,
            EventKind::Idle
        ]
    );
    let commit = read(&["> Commit 1234abc fix: it  "]);
    assert_eq!(
        kinds(&commit),
        [EventKind::ToolCall, EventKind::Idle],
        "finished again after the trailing commit"
    );
    assert!(read(&[]).events.is_empty(), "reported once");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn aider_reingest_is_noop_and_rules_fire() {
    let b = parse_aider(&fixture("aider/.aider.chat.history.md"));
    let mut store = Store::open_in_memory().unwrap();
    // "Now" just after the latest event, so its rules count as live.
    let now = b.events.iter().map(|e| e.ts).max().unwrap() + 1;
    let first = store.ingest(b.clone(), now).unwrap();
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == "secrets.access"));
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == "attention.error"));
    assert!(store.ingest(b.clone(), now).unwrap().events.is_empty());
    let s = store.session(&b.events[0].session_id).unwrap().unwrap();
    assert_eq!(s.agent, "aider");
    assert_eq!(s.tokens_in, 2300);
    assert_eq!(s.tokens_out, 120);
    assert_eq!(s.status, SessionStatus::Ended);
}
