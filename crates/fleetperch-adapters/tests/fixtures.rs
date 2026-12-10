//! Fixture-driven adapter tests: parse the anonymized sample logs and check the normalized output,
//! idempotency through the store, and that chunked reading equals whole reading.

use fleetperch_adapters::{claude_code::ClaudeCode, codex::Codex, Adapter};
use fleetperch_core::store::Store;
use fleetperch_core::{Batch, EventKind};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
}

fn parse_file(adapter: &dyn Adapter, path: &Path) -> Batch {
    let text = std::fs::read_to_string(path).unwrap();
    let mut ctx = Value::Null;
    let mut out = Batch::default();
    for line in text.lines() {
        out.extend(adapter.parse_line(path, line, &mut ctx));
    }
    out
}

fn kinds(b: &Batch) -> Vec<EventKind> {
    b.events.iter().map(|e| e.kind).collect()
}

#[test]
fn claude_code_transcript() {
    let path = fixture("claude-code/session.jsonl");
    let b = parse_file(&ClaudeCode::default(), &path);
    use EventKind::*;
    assert_eq!(
        kinds(&b),
        vec![
            Prompt,
            Usage,
            AssistantMessage,
            CommandExec,
            ToolResult,
            FileEdit,
            Usage,
            ToolResult,
            ToolCall,
            Usage,
            AssistantMessage,
            Usage,
            Idle
        ]
    );
    let prompt = &b.events[0];
    assert_eq!(
        prompt.summary, "Fix the failing test in parser.rs",
        "system-reminder stripped"
    );
    let cmd = b.events.iter().find(|e| e.kind == CommandExec).unwrap();
    assert_eq!(cmd.payload["command"], "cargo test -p parser");
    assert_eq!(cmd.id, "cc:tool:toolu_1");
    let res = b.events.iter().find(|e| e.kind == ToolResult).unwrap();
    assert_eq!(res.parent_id.as_deref(), Some("cc:tool:toolu_1"));
    assert_eq!(res.payload["is_error"], true);
    let read = b.events.iter().find(|e| e.kind == ToolCall).unwrap();
    assert_eq!(read.payload["sidechain"], true);
    // Usage counted once per message.id, not per line.
    assert_eq!(b.events.iter().filter(|e| e.kind == Usage).count(), 4);
    let model = b.sessions.iter().filter_map(|p| p.model.clone()).next();
    assert_eq!(model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(
        b.sessions
            .iter()
            .filter_map(|p| p.title.clone())
            .next()
            .as_deref(),
        Some("Fix the failing test in parser.rs")
    );
}

#[test]
fn codex_rollout() {
    let path =
        fixture("codex/rollout-2026-12-10T10-00-00-22222222-2222-4222-8222-222222222222.jsonl");
    let b = parse_file(&Codex::default(), &path);
    use EventKind::*;
    assert_eq!(
        kinds(&b),
        vec![
            SessionStart,
            Prompt,
            CommandExec,
            FileEdit,
            CommandExec,
            Usage,
            AssistantMessage,
            PermissionRequest,
            Idle
        ]
    );
    let sid = "22222222-2222-4222-8222-222222222222";
    assert!(b.events.iter().all(|e| e.session_id == sid));
    let cmd = &b.events[2];
    assert_eq!(cmd.payload["command"], "npm test -- login");
    assert_eq!(cmd.payload["exit_code"], 1);
    assert!(cmd.summary.ends_with("(exit 1)"));
    assert_eq!(b.events[3].payload["files"].as_array().unwrap().len(), 2);
    let usage = &b.events[5].payload;
    assert_eq!(usage["input"], 2000);
    assert_eq!(usage["cache_read"], 10000);
    assert_eq!(usage["model"], "gpt-6.1");
    let branch = b
        .sessions
        .iter()
        .filter_map(|p| p.git_branch.clone())
        .next();
    assert_eq!(branch.as_deref(), Some("feature/login"));
}

#[test]
fn reingest_is_noop_and_rules_fire() {
    let path =
        fixture("codex/rollout-2026-12-10T10-00-00-22222222-2222-4222-8222-222222222222.jsonl");
    let b = parse_file(&Codex::default(), &path);
    let mut store = Store::open_in_memory().unwrap();
    // Pretend "now" is right after the fixture so rules treat it as live.
    let now = fleetperch_core::parse_ts("2026-12-10T10:00:20.000Z").unwrap();
    let first = store.ingest(b.clone(), now).unwrap();
    assert!(first
        .attention
        .iter()
        .any(|a| a.rule_id == "risky.force-push"));
    assert!(first
        .attention
        .iter()
        .any(|a| a.rule_id == "attention.finished"));
    let second = store.ingest(b, now).unwrap();
    assert!(second.events.is_empty());
    let s = store
        .session("22222222-2222-4222-8222-222222222222")
        .unwrap()
        .unwrap();
    assert_eq!(s.agent, "codex");
    assert_eq!(s.model.as_deref(), Some("gpt-6.1"));
    assert_eq!(
        s.title.as_deref(),
        Some("Add a login form and run the tests")
    );
}

#[test]
fn claude_secret_read_is_flagged() {
    let path = fixture("claude-code/session.jsonl");
    let b = parse_file(&ClaudeCode::default(), &path);
    let mut store = Store::open_in_memory().unwrap();
    let now = fleetperch_core::parse_ts("2026-12-10T10:01:00.000Z").unwrap();
    let out = store.ingest(b, now).unwrap();
    assert!(out.attention.iter().any(|a| a.rule_id == "secrets.access"));
    let s = store
        .session("11111111-1111-4111-8111-111111111111")
        .unwrap()
        .unwrap();
    assert_eq!(s.tokens_out, 300 + 120 + 20 + 40);
    assert_eq!(s.status, fleetperch_core::SessionStatus::Idle);
    assert_eq!(
        s.title.as_deref(),
        Some("Fix failing parser test"),
        "ai-title replaces first-prompt title"
    );
}

#[test]
fn claude_hooks() {
    let a = ClaudeCode::default();
    let p: Value = serde_json::json!({
        "session_id": "s", "hook_event_name": "Notification",
        "message": "Claude needs your permission to use Bash", "cwd": "/x"
    });
    let b = a.handle_hook(&p, 1000);
    assert_eq!(kinds(&b), vec![EventKind::PermissionRequest]);
    let stop = a.handle_hook(
        &serde_json::json!({"session_id": "s", "hook_event_name": "Stop"}),
        1001,
    );
    assert!(stop.events.is_empty());
    assert_eq!(
        stop.sessions[0].status,
        Some(fleetperch_core::SessionStatus::Idle)
    );
}
