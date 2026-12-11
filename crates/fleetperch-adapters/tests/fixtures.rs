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
            AssistantMessage,
            PermissionRequest,
            ToolResult,
            Idle
        ]
    );
    // Questions: the async one is a message with `blocking: false`; the blocking one waits
    // and is cleared by its answer.
    let asked = |blocking: bool| {
        b.events
            .iter()
            .find(|e| e.payload.get("blocking") == Some(&serde_json::json!(blocking)))
            .expect("question event")
    };
    assert_eq!(asked(false).kind, AssistantMessage);
    assert_eq!(
        asked(false).payload["questions"][0]["options"][1]["label"],
        "Log in"
    );
    let ask = asked(true);
    assert_eq!(ask.kind, PermissionRequest);
    assert_eq!(
        ask.summary,
        "Asks: Which form style? (Inline (Recommended) / Stacked)"
    );
    assert_eq!(ask.payload["questions"][0]["id"], "q1");
    let answered = b
        .events
        .iter()
        .find(|e| e.kind == ToolResult)
        .expect("answer");
    assert_eq!(answered.parent_id.as_deref(), Some(ask.id.as_str()));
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

#[test]
fn claude_question_hooks_map_to_one_event() {
    use fleetperch_adapters::claude_code::ClaudeCode;
    let input = serde_json::json!({ "questions": [{ "question": "Which DB?", "header": "DB",
        "multiSelect": false, "options": [{ "label": "Postgres", "description": "relational" }, { "label": "SQLite" }] }] });
    let hook = |event: &str, now: i64| {
        ClaudeCode::default().handle_hook(
            &serde_json::json!({ "hook_event_name": event, "session_id": "s1",
                "tool_name": "AskUserQuestion", "tool_input": input }),
            now,
        )
    };
    let pre = hook("PreToolUse", 1_000);
    let perm = hook("PermissionRequest", 2_000);
    assert_eq!(pre.events.len(), 1);
    assert_eq!(pre.events[0].id, perm.events[0].id, "deduplicated by id");
    assert_eq!(pre.events[0].kind, EventKind::PermissionRequest);
    assert_eq!(pre.events[0].summary, "Asks: Which DB? (Postgres / SQLite)");
    assert_eq!(pre.events[0].payload["questions"][0]["header"], "DB");
}

/// The OpenCode fixture holds plugin envelopes, one per line, fed through the hook path.
fn opencode_batch() -> Batch {
    use fleetperch_adapters::opencode::OpenCode;
    let text = std::fs::read_to_string(fixture("opencode/events.jsonl")).unwrap();
    let a = OpenCode::default();
    let mut out = Batch::default();
    for line in text.lines() {
        // The daemon answers malformed bodies with 400 before reaching the adapter.
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            out.extend(a.handle_hook(&v, 1));
        }
    }
    out
}

#[test]
fn opencode_plugin_events() {
    let b = opencode_batch();
    use EventKind::*;
    assert_eq!(
        kinds(&b),
        vec![
            SessionStart,
            Prompt,
            Thinking,
            CommandExec,
            CommandExec,
            ToolResult,
            FileEdit,
            ToolResult,
            ToolCall,
            ToolResult,
            Usage,
            PermissionRequest,
            ToolResult,
            PermissionRequest,
            ToolResult,
            AssistantMessage,
            SubagentStart,
            Usage,
            Error,
            Idle
        ]
    );
    let sid = "ses_3f2a9c0e1ffeAbCdEf012345";
    assert!(b
        .events
        .iter()
        .all(|e| e.session_id == sid && e.agent == "opencode"));
    assert!(
        b.events.iter().all(|e| e.ts >= 1_765_447_200_000),
        "source timestamps used"
    );
    assert_eq!(
        b.events[1].summary,
        "Fix the failing login test and push the fix"
    );
    let cmd = &b.events[3];
    assert_eq!(cmd.id, "oc:ses_3f2a9c0e1ffeAbCdEf012345:tool:toolu_01");
    assert_eq!(cmd.payload["command"], "npm test -- login");
    let result = &b.events[5];
    assert_eq!(result.parent_id.as_deref(), Some(cmd.id.as_str()));
    assert_eq!(result.payload["exit_code"], 1);
    assert_eq!(result.payload["is_error"], true);
    assert!(result.summary.starts_with("exit 1: FAIL"));
    let edit = &b.events[6];
    assert_eq!(
        edit.payload["path"],
        "/home/dev/projects/demo-app/src/login.ts"
    );
    assert_eq!(edit.payload["edits"][0]["new_string"], "'Invalid password'");
    let usage = &b.events[10].payload;
    assert_eq!(usage["output"], 350, "reasoning counted as output");
    assert_eq!(usage["cache_read"], 9000);
    assert_eq!(usage["model"], "claude-sonnet-5");
    let perm = &b.events[11];
    assert_eq!(
        perm.summary,
        "Wants to use bash git push --force origin main"
    );
    assert_eq!(b.events[12].parent_id.as_deref(), Some(perm.id.as_str()));
    let ask = &b.events[13];
    assert_eq!(
        ask.summary,
        "Asks: Push to a branch instead? (Yes, new branch / No)"
    );
    assert_eq!(b.events[14].parent_id.as_deref(), Some(ask.id.as_str()));
    assert_eq!(
        b.events[15].summary,
        "Fixed the message and pushed it to a new branch."
    );
    assert_eq!(b.events[18].summary, "APIError: Overloaded");
    assert_eq!(
        b.events[19].id,
        "oc:ses_3f2a9c0e1ffeAbCdEf012345:idle:msg_c0d5a0003ffe01AsstMsg0002"
    );
    let title = b.sessions.iter().rev().find_map(|p| p.title.clone());
    assert_eq!(title.as_deref(), Some("Fix failing login test"));
    let model = b.sessions.iter().find_map(|p| p.model.clone());
    assert_eq!(model.as_deref(), Some("claude-sonnet-5"));
    let cwd = b.sessions.iter().find_map(|p| p.cwd.clone());
    assert_eq!(cwd.as_deref(), Some("/home/dev/projects/demo-app"));
}

#[test]
fn opencode_ingest_is_idempotent_and_raises_attention() {
    let b = opencode_batch();
    let mut store = Store::open_in_memory().unwrap();
    let now = 1_765_447_200_000 + 16_000;
    let first = store.ingest(b.clone(), now).unwrap();
    let rules: Vec<&str> = first.attention.iter().map(|a| a.rule_id.as_str()).collect();
    for rule in [
        "attention.waiting",
        "attention.question",
        "attention.error",
        "attention.finished",
    ] {
        assert!(rules.contains(&rule), "{rule} missing from {rules:?}");
    }
    // The permission and the question were answered: their items are resolved.
    for rule in ["attention.waiting", "attention.question"] {
        let a = first
            .attention
            .iter()
            .rev()
            .find(|a| a.rule_id == rule)
            .unwrap();
        assert_eq!(
            a.status,
            fleetperch_core::AttentionStatus::Resolved,
            "{rule}"
        );
    }
    // 20 events in the batch; the tool part seen running, then completed, is stored once.
    assert_eq!(first.events.len(), 19);
    let second = store.ingest(b, now).unwrap();
    assert!(second.events.is_empty());
    let s = store
        .session("ses_3f2a9c0e1ffeAbCdEf012345")
        .unwrap()
        .unwrap();
    assert_eq!(s.agent, "opencode");
    assert_eq!(s.title.as_deref(), Some("Fix failing login test"));
    assert_eq!(s.tokens_out, 350 + 80);
    assert_eq!(s.status, fleetperch_core::SessionStatus::Idle);
}
