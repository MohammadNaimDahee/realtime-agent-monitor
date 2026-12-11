//! Fixture-driven adapter tests: parse the anonymized sample logs and check the normalized output,
//! idempotency through the store, and that chunked reading equals whole reading.

use fleetperch_adapters::{claude_code::ClaudeCode, codex::Codex, copilot::Copilot, Adapter};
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

#[test]
fn claude_agent_team_messages_and_nested_runs() {
    let a = ClaudeCode::default();
    let main = fixture("claude-code/team/44444444-4444-4444-8444-444444444444.jsonl");
    let subs = fixture("claude-code/team/44444444-4444-4444-8444-444444444444/subagents");
    let mut b = parse_file(&a, &main);
    b.extend(parse_file(&a, &subs.join("agent-a1.jsonl")));
    b.extend(parse_file(&a, &subs.join("agent-b2.jsonl")));

    let send = b
        .events
        .iter()
        .find(|e| e.id == "cc:tool:toolu_M1")
        .unwrap();
    assert_eq!(send.kind, EventKind::ToolCall);
    assert_eq!(send.summary, "Message to a1: Also update docs");
    assert_eq!(send.payload["recipient"], "a1");
    let report = b
        .events
        .iter()
        .find(|e| e.kind == EventKind::Prompt && e.payload["peer_from"] == "a1")
        .unwrap();
    assert_eq!(report.payload["peer_handback"], true);
    assert_eq!(report.payload["peer_name"], "worker");
    // Messages from the coordinator (no sender run) are plain prompts of the run.
    assert!(b
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Prompt && e.payload.get("peer_from").is_none())
        .all(|e| e.payload.get("peer_handback").is_none()));

    let mut store = Store::open_in_memory().unwrap();
    store.ingest(b, 0).unwrap();
    let s = store
        .session_summary("44444444-4444-4444-8444-444444444444")
        .unwrap();
    let runs: Vec<_> = s
        .subagent_runs
        .iter()
        .map(|r| (r.id.as_str(), r.name.as_str(), r.parent.as_deref()))
        .collect();
    assert_eq!(
        runs,
        [("a1", "worker", None), ("b2", "checker", Some("a1"))],
        "b2 was launched by a1"
    );
    let msgs: Vec<_> = s
        .messages
        .iter()
        .map(|m| (m.from.as_deref(), m.to.as_deref(), m.handback))
        .collect();
    assert_eq!(
        msgs,
        [
            (None, Some("a1"), false),
            (Some("b2"), Some("a1"), false),
            (Some("a1"), None, true),
        ],
        "b2's message to a1 is listed once although both transcripts record it"
    );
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

const COPILOT_SID: &str = "33333333-3333-4333-8333-333333333333";

fn copilot() -> (Copilot, PathBuf) {
    let root = fixture("copilot/session-state");
    let path = root.join(COPILOT_SID).join("events.jsonl");
    (Copilot { root: Some(root) }, path)
}

#[test]
fn copilot_session_log() {
    let (a, path) = copilot();
    assert!(a.is_log_file(&path));
    let b = parse_file(&a, &path);
    use EventKind::*;
    assert_eq!(
        kinds(&b),
        vec![
            SessionStart,
            Prompt,
            Thinking,
            Usage,
            CommandExec,
            PermissionRequest,
            ToolResult,
            ToolResult,
            FileEdit,
            ToolResult,
            FileEdit,
            ToolResult,
            McpCall,
            ToolResult,
            PermissionRequest,
            ToolResult,
            SubagentStart,
            AssistantMessage,
            Usage,
            SubagentStop,
            ToolResult,
            CommandExec,
            ToolResult,
            Error,
            AssistantMessage,
            Usage,
            Usage,
            SessionEnd,
        ]
    );
    assert!(b.events.iter().all(|e| e.session_id == COPILOT_SID));
    assert!(b.events.iter().all(|e| e.agent == "copilot"));

    let cmd = &b.events[4];
    assert_eq!(cmd.payload["command"], "npm test -- cart");
    assert_eq!(cmd.id, format!("cp:{COPILOT_SID}:tool:call_test"));
    let perm = &b.events[5];
    assert_eq!(perm.summary, "Wants to run npm test -- cart");
    assert_eq!(perm.payload["command"], "npm test -- cart");
    assert_eq!(b.events[6].parent_id.as_deref(), Some(perm.id.as_str()));
    let result = &b.events[7];
    assert_eq!(result.parent_id.as_deref(), Some(cmd.id.as_str()));
    assert_eq!(result.payload["exit_code"], 1);

    let edit = &b.events[8];
    assert_eq!(edit.payload["path"], "/work/shop/src/cart.js");
    assert_eq!(edit.payload["edits"][0]["new_string"], "return sum(items);");
    assert_eq!(b.events[10].payload["create"], true);
    assert_eq!(b.events[12].summary, "github · list_issues");

    let ask = &b.events[14];
    assert_eq!(ask.summary, "Asks: Which total format? (Inline / Stacked)");
    assert_eq!(ask.payload["blocking"], true);
    assert_eq!(b.events[15].summary, "Question answered");
    assert_eq!(b.events[15].parent_id.as_deref(), Some(ask.id.as_str()));

    let sub_msg = &b.events[17];
    assert_eq!(sub_msg.payload["sidechain"], true);
    assert_eq!(b.events[19].summary, "Explore finished");

    // Output counted per message (40 + 30 + 120); shutdown adds input/cache and the rest.
    let usage: Vec<&Value> = b
        .events
        .iter()
        .filter(|e| e.kind == Usage)
        .map(|e| &e.payload)
        .collect();
    assert_eq!(usage[0]["output"], 40);
    let last = usage.last().unwrap();
    assert_eq!(last["input"], 4000);
    assert_eq!(last["output"], 40, "230 total minus 190 already counted");
    assert_eq!(last["cache_read"], 6000);
    assert_eq!(last["context"], 15000);
    assert_eq!(last["model"], "claude-sonnet-5");

    let first = |f: fn(&fleetperch_core::SessionPatch) -> Option<String>| {
        b.sessions.iter().filter_map(f).next()
    };
    assert_eq!(
        first(|s| s.git_branch.clone()).as_deref(),
        Some("feature/cart")
    );
    assert_eq!(first(|s| s.cwd.clone()).as_deref(), Some("/work/shop"));
    assert_eq!(
        first(|s| s.agent_version.clone()).as_deref(),
        Some("1.0.125")
    );
    assert_eq!(
        first(|s| s.title.clone()).as_deref(),
        Some("Add a cart total and run the tests")
    );
}

#[test]
fn copilot_reingest_is_noop_and_rules_fire() {
    let (a, path) = copilot();
    let b = parse_file(&a, &path);
    let mut store = Store::open_in_memory().unwrap();
    let now = fleetperch_core::parse_ts("2026-12-11T10:00:21.000Z").unwrap();
    let first = store.ingest(b.clone(), now).unwrap();
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == "risky.force-push"));
    assert!(first
        .attention
        .iter()
        .any(|x| x.rule_id == fleetperch_core::question::QUESTION_RULE));
    let second = store.ingest(b, now).unwrap();
    assert!(second.events.is_empty());
    let s = store.session(COPILOT_SID).unwrap().unwrap();
    assert_eq!(s.agent, "copilot");
    assert_eq!(s.tokens_out, 230);
    assert_eq!(s.cache_read, 6000);
    assert_eq!(s.status, fleetperch_core::SessionStatus::Ended);
}

#[test]
fn copilot_hooks() {
    let (a, _) = copilot();
    let hook = |event: &str, extra: Value| {
        let mut p = serde_json::json!({ "sessionId": "s1", "timestamp": 1_000, "cwd": "/w",
            "hook_event_name": event });
        if let (Some(o), Some(x)) = (p.as_object_mut(), extra.as_object()) {
            o.extend(x.clone());
        }
        a.handle_hook(&p, 5_000)
    };
    let stop = hook("agentStop", serde_json::json!({ "stopReason": "end_turn" }));
    assert_eq!(kinds(&stop), vec![EventKind::Idle]);
    assert_eq!(stop.events[0].ts, 1_000, "uses Copilot's timestamp");
    assert_eq!(
        stop.events[0].id,
        hook("agentStop", serde_json::json!({})).events[0].id,
        "deterministic"
    );

    // The permission prompt itself comes from the session log; the hook marks "waiting".
    let perm = hook(
        "Notification",
        serde_json::json!({ "notification_type": "permission_prompt", "message": "Run npm?" }),
    );
    assert!(perm.events.is_empty());
    assert_eq!(
        perm.sessions[0].status,
        Some(fleetperch_core::SessionStatus::Waiting)
    );
    let ask = hook(
        "Notification",
        serde_json::json!({ "notification_type": "elicitation_dialog", "message": "Pick one" }),
    );
    // Same for questions: `ask_user` in the log carries the question and its choices.
    assert!(ask.events.is_empty(), "no duplicate inbox item");
    assert_eq!(
        ask.sessions[0].status,
        Some(fleetperch_core::SessionStatus::Waiting)
    );
    let bg = hook(
        "Notification",
        serde_json::json!({ "notification_type": "agent_idle", "message": "bg" }),
    );
    assert!(bg.events.is_empty());

    let end = hook("sessionEnd", serde_json::json!({ "reason": "user_exit" }));
    assert!(end.events.is_empty(), "the log records the end");
    assert_eq!(
        end.sessions[0].status,
        Some(fleetperch_core::SessionStatus::Ended)
    );
    assert!(a.handle_hook(&serde_json::json!({}), 1).is_empty());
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
