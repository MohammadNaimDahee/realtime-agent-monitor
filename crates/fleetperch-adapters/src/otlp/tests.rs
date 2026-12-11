use super::*;
use fleetperch_core::store::Store;

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/otlp")
        .join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

const TAILED: &[&str] = &["claude-code", "codex", "gemini"];

fn all_agents() -> OtlpPrefs {
    OtlpPrefs {
        include_tailed: TAILED.iter().map(|s| (*s).to_owned()).collect(),
    }
}

fn kinds(m: &Mapped) -> Vec<EventKind> {
    m.batch.events.iter().map(|e| e.kind).collect()
}

#[test]
fn tailed_agents_are_off_by_default() {
    let recs = decode::logs(&fixture("claude-code-logs.json"));
    let m = map(&recs, &OtlpPrefs::default(), TAILED, 0);
    assert!(m.batch.is_empty());
    assert_eq!(m.dropped_tailed, recs.len());
    // Enabled for one agent only.
    let prefs = OtlpPrefs {
        include_tailed: ["claude-code".to_owned()].into(),
    };
    assert!(!map(&recs, &prefs, TAILED, 0).batch.is_empty());
    let codex = decode::logs(&fixture("codex-logs.json"));
    assert!(map(&codex, &prefs, TAILED, 0).batch.is_empty());
}

#[test]
fn claude_code_logs() {
    let recs = decode::logs(&fixture("claude-code-logs.json"));
    let m = map(&recs, &all_agents(), TAILED, 0);
    assert_eq!(
        kinds(&m),
        [EventKind::Prompt, EventKind::CommandExec, EventKind::Usage]
    );
    assert_eq!(m.ignored, 1, "tool_decision is not shown");
    let e = &m.batch.events;
    assert!(e.iter().all(
        |e| e.agent == "claude-code" && e.session_id == "aaaaaaaa-0000-4000-8000-000000000001"
    ));
    assert_eq!(e[0].summary, "Add a test for the parser");
    assert_eq!(e[0].ts, 1_765_360_800_000);
    assert_eq!(e[1].payload["command"], "cargo test -p parser");
    assert_eq!(e[1].summary, "cargo test -p parser (failed)");
    assert_eq!(
        e[1].id,
        "otel:claude-code:aaaaaaaa-0000-4000-8000-000000000001:claude_code.tool_result:toolu_01"
    );
    assert_eq!(e[2].payload["input"], 12);
    assert_eq!(e[2].payload["cache_read"], 20000);
    assert_eq!(e[2].payload["cache_write"], 1500);
    assert_eq!(e[2].payload["cost_usd"], 0.0123);
    assert_eq!(e[2].payload["model"], "claude-opus-5-5");
    let s = &m.batch.sessions[0];
    assert_eq!(s.agent_version.as_deref(), Some("2.1.345"));
    assert_eq!(s.title.as_deref(), Some("Add a test for the parser"));
}

#[test]
fn codex_logs() {
    let recs = decode::logs(&fixture("codex-logs.json"));
    let m = map(&recs, &all_agents(), TAILED, 0);
    assert_eq!(
        kinds(&m),
        [
            EventKind::SessionStart,
            EventKind::Prompt,
            EventKind::CommandExec,
            EventKind::Usage
        ]
    );
    let e = &m.batch.events;
    assert!(e.iter().all(|e| e.agent == "codex"));
    assert_eq!(e[1].summary, "Prompt (31 characters, text not exported)");
    assert_eq!(
        e[1].payload.get("text"),
        None,
        "redaction placeholder is not text"
    );
    assert!(m.batch.sessions[1].title.is_none());
    assert_eq!(e[2].payload["command"], "npm test");
    assert_eq!(e[2].payload["duration_ms"], 812);
    assert_eq!(e[2].payload["success"], true);
    assert_eq!(e[3].payload["input"], 1000);
    assert_eq!(e[3].payload["cache_read"], 4000);
    assert_eq!(e[3].payload["context"], 5000);
    assert_eq!(m.batch.sessions[0].model.as_deref(), Some("gpt-6-codex"));
}

#[test]
fn gemini_cli_logs() {
    let recs = decode::logs(&fixture("gemini-cli-logs.json"));
    let m = map(&recs, &all_agents(), TAILED, 0);
    assert_eq!(
        kinds(&m),
        [
            EventKind::SessionStart,
            EventKind::Prompt,
            EventKind::CommandExec,
            EventKind::Usage,
            EventKind::Error
        ]
    );
    let e = &m.batch.events;
    assert!(e.iter().all(|e| e.agent == "gemini"));
    assert_eq!(e[2].payload["command"], "ls src");
    assert_eq!(e[3].payload["input"], 2000);
    assert_eq!(e[3].payload["output"], 150);
    assert_eq!(e[4].summary, "quota exceeded");
}

#[test]
fn unknown_agent_through_genai_conventions() {
    let recs = decode::traces(&fixture("genai-traces.json"));
    let m = map(&recs, &OtlpPrefs::default(), TAILED, 0);
    assert_eq!(kinds(&m), [EventKind::Usage, EventKind::ToolCall]);
    assert_eq!(m.ignored, 1, "a span with no GenAI meaning");
    let e = &m.batch.events;
    assert!(e
        .iter()
        .all(|e| e.agent == "my-agent" && e.session_id == "conv-1"));
    assert_eq!(e[0].payload["input"], 500);
    assert_eq!(e[0].payload["cache_read"], 300);
    assert_eq!(e[0].payload["model"], "demo-model");
    assert_eq!(e[1].summary, "get_weather (failed)");
    assert_eq!(e[1].payload["input"]["city"], "Paris");
    assert_eq!(e[1].payload["error"], "upstream timed out");
    assert_eq!(e[1].payload["duration_ms"], 250);
}

#[test]
fn retries_are_idempotent_and_records_without_session_are_ignored() {
    let recs = decode::logs(&fixture("gemini-cli-logs.json"));
    let mut st = Store::open_in_memory().unwrap();
    let first = map(&recs, &all_agents(), TAILED, 0).batch;
    let n = st.ingest(first, 0).unwrap().events.len();
    assert_eq!(n, 5);
    // The exporter retries the same request.
    let again = map(&recs, &all_agents(), TAILED, 0).batch;
    assert!(st.ingest(again, 0).unwrap().events.is_empty());
    let s = st
        .session("cccccccc-0000-4000-8000-000000000003")
        .unwrap()
        .unwrap();
    assert_eq!(s.tokens_in, 2000);

    let orphan = OtelRecord {
        signal: Signal::Log,
        event_name: "gemini_cli.user_prompt".into(),
        ts: 1,
        end_ts: None,
        attrs: Map::new(),
        resource: Map::new(),
        scope: String::new(),
        body: Value::Null,
        trace_id: String::new(),
        span_id: String::new(),
        status_error: None,
    };
    let m = map(&[orphan], &all_agents(), TAILED, 0);
    assert!(m.batch.is_empty());
    assert_eq!(m.ignored, 1);
}

#[test]
fn agent_ids_from_service_name() {
    let rec = |service: &str| OtelRecord {
        signal: Signal::Log,
        event_name: String::new(),
        ts: 0,
        end_ts: None,
        attrs: Map::new(),
        resource: [("service.name".to_owned(), json!(service))]
            .into_iter()
            .collect(),
        scope: String::new(),
        body: Value::Null,
        trace_id: String::new(),
        span_id: String::new(),
        status_error: None,
    };
    assert_eq!(agent_id(&rec("gemini-cli")), "gemini");
    assert_eq!(agent_id(&rec("codex_cli_rs")), "codex");
    assert_eq!(agent_id(&rec("claude-code")), "claude-code");
    assert_eq!(agent_id(&rec("Acme Agent/2")), "acme-agent-2");
    assert_eq!(agent_id(&rec("unknown_service:node")), "otel");
    assert_eq!(agent_id(&rec("")), "otel");
}
