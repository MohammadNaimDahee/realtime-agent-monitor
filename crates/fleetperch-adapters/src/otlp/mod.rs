//! OpenTelemetry (OTLP) records into normalized events.
//!
//! The daemon decodes OTLP/HTTP requests (JSON here in [`decode`], protobuf in the binary) into
//! [`OtelRecord`]s; [`map`] turns them into a [`Batch`]. Known agent telemetry is mapped by event
//! name; any other agent is mapped through the OpenTelemetry GenAI semantic conventions.
//!
//! Sources (verified 2026-12-11):
//! - Claude Code: <https://code.claude.com/docs/en/monitoring-usage> (`event.name` holds the
//!   short name, e.g. `user_prompt`; documented as `claude_code.user_prompt`).
//! - Codex CLI: `codex-rs/otel` (`event.name` = `codex.*`; numbers often sent as strings).
//! - Gemini CLI: `packages/core/src/telemetry` (`event.name` = `gemini_cli.*`).
//! - GenAI semconv: `open-telemetry/semantic-conventions-genai` v0.1.0.
//!
//! Event IDs are deterministic (agent, session, upstream id or a hash of the record), so an
//! exporter's retry never creates duplicates.
//!
//! OTLP is unauthenticated input as far as content goes, so it only ever writes into sessions of
//! its own: session ids are namespaced as `otel:<agent>:<id>` ([`session_key`]), which no other
//! source uses. A session read from an agent's logs is never patched (title, model, ...) by OTLP.

pub mod decode;

use crate::util::{cap, one_line};
use fleetperch_core::{fnv64, parse_ts, Batch, Event, EventKind, SessionPatch, Usage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Settings key for [`OtlpPrefs`].
pub const PREFS_KEY: &str = "otlp";

/// Which kind of OTLP signal a record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    Log,
    Span,
}

/// One OTLP log record or span, flattened with its resource.
#[derive(Debug, Clone, PartialEq)]
pub struct OtelRecord {
    pub signal: Signal,
    /// Log `eventName` field, or the span name.
    pub event_name: String,
    /// Epoch milliseconds (0 when the record had none).
    pub ts: i64,
    pub end_ts: Option<i64>,
    pub attrs: Map<String, Value>,
    /// Shared by every record of one resource (not copied per record).
    pub resource: Arc<Map<String, Value>>,
    pub scope: Arc<str>,
    pub body: Value,
    pub trace_id: String,
    pub span_id: String,
    /// `Some(message)` when a span's status is ERROR.
    pub status_error: Option<String>,
}

impl OtelRecord {
    /// Attribute from the record, else from its resource.
    fn get(&self, key: &str) -> Option<&Value> {
        self.attrs
            .get(key)
            .or_else(|| self.resource.get(key))
            .filter(|v| !v.is_null())
    }

    fn str(&self, key: &str) -> Option<&str> {
        self.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    }

    /// A number that may arrive as a JSON number or a string (Codex sends strings).
    fn num(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) => s
                .trim()
                .parse::<i64>()
                .ok()
                .or_else(|| s.trim().parse::<f64>().ok().map(|f| f as i64)),
            _ => None,
        }
    }

    fn float(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Value::Bool(b) => Some(*b),
            Value::String(s) => match s.trim() {
                "true" | "True" | "1" => Some(true),
                "false" | "False" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    /// Attribute that may be a JSON object or a JSON string holding one.
    fn object(&self, key: &str) -> Value {
        match self.get(key) {
            Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| json!(s)),
            Some(v) => v.clone(),
            None => Value::Null,
        }
    }
}

/// Most records one OTLP request may hold.
pub const MAX_RECORDS: usize = 10_000;
/// Most decoded attribute, body and name bytes one OTLP request may hold (roughly: strings and
/// keys). Resource attributes count once per resource, as they are shared.
pub const MAX_DECODED_BYTES: usize = 16 * 1024 * 1024;

/// A request decoded to more than [`MAX_RECORDS`] or [`MAX_DECODED_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLarge;

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OTLP request decodes to too many records or bytes")
    }
}

impl std::error::Error for TooLarge {}

/// Counts what one request decodes to, so a small (or compressed) body can't fan out into an
/// unbounded amount of memory.
#[derive(Debug, Default)]
pub struct Budget {
    records: usize,
    bytes: usize,
}

impl Budget {
    /// Charge one record (its own attributes, body and names).
    pub fn record(&mut self, r: &OtelRecord) -> Result<(), TooLarge> {
        self.records += 1;
        if self.records > MAX_RECORDS {
            return Err(TooLarge);
        }
        let own = map_size(&r.attrs)
            + value_size(&r.body)
            + r.event_name.len()
            + r.trace_id.len()
            + r.span_id.len()
            + r.status_error.as_ref().map_or(0, String::len);
        self.charge(own)
    }

    /// Charge a shared resource's attributes, once.
    pub fn resource(&mut self, m: &Map<String, Value>) -> Result<(), TooLarge> {
        self.charge(map_size(m))
    }

    fn charge(&mut self, n: usize) -> Result<(), TooLarge> {
        self.bytes = self.bytes.saturating_add(n);
        if self.bytes > MAX_DECODED_BYTES {
            Err(TooLarge)
        } else {
            Ok(())
        }
    }
}

/// Approximate heap bytes of a JSON value: string and key lengths, 8 per scalar.
fn value_size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(value_size).sum::<usize>() + 8,
        Value::Object(m) => map_size(m),
        _ => 8,
    }
}

fn map_size(m: &Map<String, Value>) -> usize {
    m.iter()
        .map(|(k, v)| k.len() + value_size(v))
        .sum::<usize>()
        + 8
}

/// The FleetPerch session id for an agent's OTLP session id. Namespaced so OTLP data can never
/// land in (or patch) a session another source created, nor another OTLP agent's session.
pub fn session_key(agent: &str, sid: &str) -> String {
    format!("otel:{agent}:{sid}")
}

/// Which agents' OTLP data to keep even though FleetPerch already reads their session logs.
/// Off by default: both sources describe the same work, with different event IDs. When kept, the
/// OTLP data goes into separate `otel:` sessions, without its token usage and "session ended"
/// events, which the session logs already count.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OtlpPrefs {
    /// Agent ids (`claude-code`, `codex`, `gemini`) whose OTLP data is accepted.
    pub include_tailed: BTreeSet<String>,
}

/// What [`map`] produced and what it left out.
#[derive(Debug, Default)]
pub struct Mapped {
    pub batch: Batch,
    /// Records from an agent whose logs are already read (see [`OtlpPrefs`]).
    pub dropped_tailed: usize,
    /// Records with no session id, or of a kind FleetPerch does not show.
    pub ignored: usize,
    /// Usage and end-of-session events from agents whose logs are also read: the logs already
    /// count them, so keeping both would double tokens, cost and "finished" alerts.
    pub skipped_counted: usize,
}

/// Map decoded records. `tailed` lists agents read from their logs; their OTLP data is dropped
/// unless `prefs` includes them. `now` stands in for records without a timestamp.
pub fn map(records: &[OtelRecord], prefs: &OtlpPrefs, tailed: &[&str], now: i64) -> Mapped {
    let mut out = Mapped::default();
    for r in records {
        let agent = agent_id(r);
        if tailed.contains(&agent.as_str()) && !prefs.include_tailed.contains(&agent) {
            out.dropped_tailed += 1;
            continue;
        }
        let Some(sid) = session_id(r) else {
            out.ignored += 1;
            continue;
        };
        let session = session_key(&agent, &sid);
        let name = event_name(r, &agent);
        let ts = timestamp(r, now);
        let cx = Cx {
            r,
            agent: &agent,
            sid: &sid,
            session: &session,
            name: &name,
            ts,
        };
        let mapped = match agent.as_str() {
            crate::claude_code::ID => claude_code(&cx),
            crate::codex::ID => codex(&cx),
            crate::gemini::ID => gemini(&cx),
            _ => genai(&cx),
        };
        let Some((event, patch)) = mapped else {
            out.ignored += 1;
            continue;
        };
        if tailed.contains(&agent.as_str())
            && matches!(
                event.kind,
                EventKind::Usage | EventKind::Idle | EventKind::SessionEnd
            )
        {
            out.skipped_counted += 1;
            continue;
        }
        let mut p = patch.unwrap_or_else(|| SessionPatch::new(&session, &agent));
        p.ts = Some(ts);
        if p.agent_version.is_none() {
            p.agent_version = r
                .str("app.version")
                .or_else(|| r.str("service.version"))
                .map(str::to_owned);
        }
        if p.model.is_none() {
            p.model = model(r).map(str::to_owned);
        }
        out.batch.sessions.push(p);
        out.batch.events.push(event);
    }
    out
}

/// The agent a record belongs to: known agents by event-name prefix or `service.name`,
/// anything else by its (sanitized) `service.name`.
pub fn agent_id(r: &OtelRecord) -> String {
    let name = r
        .str("event.name")
        .or(Some(r.event_name.as_str()))
        .unwrap_or("");
    let service = r.str("service.name").unwrap_or("");
    if name.starts_with("claude_code.") || service == "claude-code" {
        return crate::claude_code::ID.to_owned();
    }
    if name.starts_with("codex.") || service.starts_with("codex") {
        return crate::codex::ID.to_owned();
    }
    if name.starts_with("gemini_cli.") || service == "gemini-cli" {
        return crate::gemini::ID.to_owned();
    }
    let clean: String = service
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    let clean = clean.trim_matches('-');
    // The OpenTelemetry SDK's default when the app sets no name.
    if clean.is_empty() || clean.starts_with("unknown-service") {
        "otel".to_owned()
    } else {
        clean.to_owned()
    }
}

/// `session.id` (Claude Code, Gemini CLI), `conversation.id` (Codex), `gen_ai.conversation.id`
/// (GenAI semconv); spans without one are grouped by trace.
fn session_id(r: &OtelRecord) -> Option<String> {
    ["session.id", "conversation.id", "gen_ai.conversation.id"]
        .iter()
        .find_map(|k| r.str(k))
        .map(|s| one_line(s, 200))
        .or_else(|| {
            (r.signal == Signal::Span && !r.trace_id.is_empty())
                .then(|| format!("trace-{}", r.trace_id))
        })
}

/// The full event name. Claude Code's `event.name` attribute is the short form (`user_prompt`).
fn event_name(r: &OtelRecord, agent: &str) -> String {
    let raw = r
        .str("event.name")
        .map(str::to_owned)
        .or_else(|| {
            // Codex's appender fills `eventName` with a call-site label ("event file:line").
            (!r.event_name.is_empty() && !r.event_name.contains(' ')).then(|| r.event_name.clone())
        })
        .or_else(|| {
            r.body
                .as_str()
                .filter(|b| !b.contains(char::is_whitespace) && b.contains('.'))
                .map(str::to_owned)
        })
        .unwrap_or_default();
    if agent == crate::claude_code::ID && !raw.is_empty() && !raw.contains('.') {
        return format!("claude_code.{raw}");
    }
    raw
}

fn timestamp(r: &OtelRecord, now: i64) -> i64 {
    if r.ts > 0 {
        return r.ts;
    }
    r.str("event.timestamp").and_then(parse_ts).unwrap_or(now)
}

fn model(r: &OtelRecord) -> Option<&str> {
    ["model", "gen_ai.response.model", "gen_ai.request.model"]
        .iter()
        .find_map(|k| r.str(k))
}

/// Shared inputs of the per-agent mappers.
struct Cx<'a> {
    r: &'a OtelRecord,
    agent: &'a str,
    /// The agent's own session id (part of event ids).
    sid: &'a str,
    /// The namespaced FleetPerch session id ([`session_key`]).
    session: &'a str,
    name: &'a str,
    ts: i64,
}

type Out = Option<(Event, Option<SessionPatch>)>;

impl Cx<'_> {
    /// Deterministic id: the upstream id when there is one, else a hash of the whole record.
    fn id(&self, upstream: Option<&str>) -> String {
        let key = match upstream.filter(|u| !u.is_empty()) {
            Some(u) => u.to_owned(),
            None => {
                let mut h = format!(
                    "{}|{}|{}|{}",
                    self.name, self.ts, self.r.span_id, self.r.body
                );
                h.push_str(&Value::Object(self.r.attrs.clone()).to_string());
                format!("{:x}", fnv64(h.as_bytes()))
            }
        };
        format!("otel:{}:{}:{}:{key}", self.agent, self.sid, self.name)
    }

    fn event(&self, id: String, kind: EventKind, summary: String, mut payload: Value) -> Out {
        if let Some(o) = payload.as_object_mut() {
            o.insert("source".into(), json!("otlp"));
        }
        Some((
            Event::new(
                id,
                self.session,
                self.agent,
                self.ts,
                kind,
                summary,
                payload,
            ),
            None,
        ))
    }

    fn patch(&self) -> SessionPatch {
        SessionPatch::new(self.session, self.agent)
    }
}

/// Text an agent logged, unless it is a redaction placeholder.
fn real_text(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|t| {
        !t.is_empty() && !matches!(*t, "[REDACTED]" | "<REDACTED>" | "<redacted>" | "redacted")
    })
}

fn prompt(cx: &Cx, text: Option<&str>, upstream: Option<&str>) -> Out {
    let len = cx.r.num("prompt_length");
    let (summary, payload) = match real_text(text) {
        Some(t) => (one_line(t, 200), json!({ "text": cap(t) })),
        None => (
            match len {
                Some(n) => format!("Prompt ({n} characters, text not exported)"),
                None => "Prompt (text not exported)".to_owned(),
            },
            json!({ "length": len }),
        ),
    };
    let (event, _) = cx.event(cx.id(upstream), EventKind::Prompt, summary.clone(), payload)?;
    let mut p = cx.patch();
    if real_text(text).is_some() {
        p.title = Some(one_line(&summary, 120));
    }
    Some((event, Some(p)))
}

/// A finished tool call: shell commands become `command_exec`, the rest `tool_call`.
struct ToolRun<'a> {
    upstream: Option<&'a str>,
    tool: &'a str,
    command: Option<String>,
    input: Value,
    success: Option<bool>,
    error: Option<&'a str>,
    output: Option<&'a str>,
    duration_ms: Option<i64>,
}

fn tool(cx: &Cx, t: ToolRun) -> Out {
    let failed = t.success == Some(false);
    let mut payload = json!({
        "tool": t.tool,
        "input": t.input,
        "success": t.success,
        "duration_ms": t.duration_ms,
    });
    if let Some(e) = t.error.filter(|e| !e.is_empty()) {
        payload["error"] = json!(cap(e));
    }
    if let Some(o) = t.output.filter(|o| !o.is_empty()) {
        payload["output"] = json!(cap(o));
    }
    let suffix = if failed { " (failed)" } else { "" };
    match t.command.filter(|c| !c.trim().is_empty()) {
        Some(cmd) => {
            payload["command"] = json!(cap(&cmd));
            cx.event(
                cx.id(t.upstream),
                EventKind::CommandExec,
                format!("{}{suffix}", one_line(&cmd, 200)),
                payload,
            )
        }
        None => cx.event(
            cx.id(t.upstream),
            EventKind::ToolCall,
            format!("{}{suffix}", t.tool),
            payload,
        ),
    }
}

fn usage(cx: &Cx, upstream: Option<&str>, u: Usage, extra: Value) -> Out {
    if u == Usage::default() {
        return None;
    }
    let mut payload = serde_json::to_value(u).unwrap_or(Value::Null);
    payload["model"] = model(cx.r).map_or(Value::Null, |m| json!(m));
    if let (Some(o), Some(e)) = (payload.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    cx.event(cx.id(upstream), EventKind::Usage, String::new(), payload)
}

fn error(cx: &Cx, message: &str, upstream: Option<&str>) -> Out {
    let message = if message.trim().is_empty() {
        "API error"
    } else {
        message
    };
    cx.event(
        cx.id(upstream),
        EventKind::Error,
        one_line(message, 200),
        json!({ "text": cap(message), "status_code": cx.r.get("status_code") }),
    )
}

fn claude_code(cx: &Cx) -> Out {
    let r = cx.r;
    match cx.name {
        "claude_code.user_prompt" => prompt(
            cx,
            r.str("prompt").or_else(|| r.str("prompt_text")),
            r.str("message.uuid").or_else(|| r.str("prompt.id")),
        ),
        "claude_code.assistant_response" => {
            let text = real_text(r.str("response"))?;
            cx.event(
                cx.id(r.str("message.uuid").or_else(|| r.str("request_id"))),
                EventKind::AssistantMessage,
                one_line(text, 200),
                json!({ "text": cap(text) }),
            )
        }
        "claude_code.tool_result" => {
            let params = r.object("tool_parameters");
            let command = params
                .get("full_command")
                .or_else(|| params.get("bash_command"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            tool(
                cx,
                ToolRun {
                    upstream: r.str("tool_use_id"),
                    tool: r.str("tool_name").unwrap_or("tool"),
                    command,
                    input: match r.object("tool_input") {
                        Value::Null => params,
                        v => v,
                    },
                    success: r.bool("success"),
                    error: r.str("error"),
                    output: None,
                    duration_ms: r.num("duration_ms"),
                },
            )
        }
        "claude_code.api_request" => usage(
            cx,
            r.str("request_id"),
            Usage {
                // Claude Code's input_tokens excludes cache reads and writes.
                input: r.num("input_tokens").unwrap_or(0),
                output: r.num("output_tokens").unwrap_or(0),
                cache_read: r.num("cache_read_tokens").unwrap_or(0),
                cache_write: r.num("cache_creation_tokens").unwrap_or(0),
                context: 0,
            },
            json!({ "cost_usd": r.float("cost_usd") }),
        ),
        "claude_code.api_error" => error(cx, r.str("error").unwrap_or(""), r.str("request_id")),
        _ => None,
    }
}

/// Codex tools that run shell commands.
const CODEX_SHELL_TOOLS: &[&str] = &["shell", "local_shell", "exec_command", "container.exec"];

fn codex(cx: &Cx) -> Out {
    let r = cx.r;
    match cx.name {
        "codex.conversation_starts" => {
            let (event, _) = cx.event(
                cx.id(Some("start")),
                EventKind::SessionStart,
                "Session started".into(),
                json!({ "provider": r.get("provider_name"), "approval_policy": r.get("approval_policy"), "sandbox_policy": r.get("sandbox_policy") }),
            )?;
            Some((event, Some(cx.patch())))
        }
        "codex.user_prompt" => prompt(cx, r.str("prompt"), None),
        "codex.tool_result" => {
            let name = r.str("tool_name").unwrap_or("tool");
            let args = r.object("arguments");
            let command = CODEX_SHELL_TOOLS
                .contains(&name)
                .then(|| codex_command(&args))
                .flatten();
            tool(
                cx,
                ToolRun {
                    upstream: r.str("call_id"),
                    tool: name,
                    command,
                    input: args,
                    success: r.bool("success"),
                    error: None,
                    output: r.str("output"),
                    duration_ms: r.num("duration_ms"),
                },
            )
        }
        "codex.sse_event" if r.str("event.kind") == Some("response.completed") => {
            let input = r.num("input_token_count").unwrap_or(0);
            let cached = r.num("cached_token_count").unwrap_or(0);
            usage(
                cx,
                None,
                Usage {
                    // Codex reports input including cached tokens; split them.
                    input: (input - cached).max(0),
                    output: r.num("output_token_count").unwrap_or(0),
                    cache_read: cached,
                    cache_write: r.num("cache_write_token_count").unwrap_or(0),
                    context: input,
                },
                json!({}),
            )
        }
        "codex.api_request" | "codex.sse_event" => {
            let msg = r.str("error.message")?;
            error(cx, msg, None)
        }
        _ => None,
    }
}

/// The command line in a Codex shell tool's arguments (`{"command": [..] | ".."}`).
fn codex_command(args: &Value) -> Option<String> {
    match args.get("command").or_else(|| args.get("cmd"))? {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => {
            let argv: Vec<&str> = parts.iter().filter_map(Value::as_str).collect();
            // `bash -lc "<script>"`: show the script.
            if argv.len() >= 3 && argv[1].starts_with('-') && argv[1].contains('c') {
                Some(argv[2..].join(" "))
            } else {
                Some(argv.join(" "))
            }
        }
        _ => None,
    }
}

fn gemini(cx: &Cx) -> Out {
    let r = cx.r;
    match cx.name {
        "gemini_cli.config" => {
            let (event, _) = cx.event(
                cx.id(Some("start")),
                EventKind::SessionStart,
                "Session started".into(),
                json!({ "approval_mode": r.get("approval_mode"), "sandbox_enabled": r.get("sandbox_enabled") }),
            )?;
            Some((event, Some(cx.patch())))
        }
        "gemini_cli.user_prompt" => prompt(cx, r.str("prompt"), r.str("prompt_id")),
        "gemini_cli.tool_call" => {
            let name = r.str("function_name").unwrap_or("tool");
            let args = r.object("function_args");
            let command = (name == crate::gemini::SHELL_TOOL)
                .then(|| {
                    args.get("command")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .flatten();
            tool(
                cx,
                ToolRun {
                    // No call id in Gemini's telemetry: the record hash keeps retries idempotent.
                    upstream: None,
                    tool: name,
                    command,
                    input: args,
                    success: r.bool("success"),
                    error: r.str("error").or_else(|| r.str("error.message")),
                    output: None,
                    duration_ms: r.num("duration_ms"),
                },
            )
        }
        "gemini_cli.api_response" => {
            let input = r.num("input_token_count").unwrap_or(0);
            let cached = r.num("cached_content_token_count").unwrap_or(0);
            usage(
                cx,
                None,
                Usage {
                    input: (input - cached).max(0),
                    // Thinking tokens are billed as output.
                    output: r.num("output_token_count").unwrap_or(0)
                        + r.num("thoughts_token_count").unwrap_or(0),
                    cache_read: cached,
                    cache_write: 0,
                    context: input,
                },
                json!({}),
            )
        }
        "gemini_cli.api_error" => error(cx, r.str("error.message").unwrap_or(""), None),
        "gemini_cli.conversation_finished" => cx.event(
            cx.id(Some("end")),
            EventKind::SessionEnd,
            "Session ended".into(),
            json!({ "turns": r.get("turnCount") }),
        ),
        _ => None,
    }
}

/// Any other agent, through the OpenTelemetry GenAI semantic conventions.
fn genai(cx: &Cx) -> Out {
    let r = cx.r;
    let op = r.str("gen_ai.operation.name").unwrap_or("");
    let is_details = cx.name == "gen_ai.client.inference.operation.details";
    if op == "execute_tool" {
        let name = r.str("gen_ai.tool.name").unwrap_or("tool");
        let failed = r.status_error.is_some() || r.str("error.type").is_some();
        return tool(
            cx,
            ToolRun {
                upstream: r
                    .str("gen_ai.tool.call.id")
                    .or((!r.span_id.is_empty()).then_some(r.span_id.as_str())),
                tool: name,
                command: None,
                input: r.object("gen_ai.tool.call.arguments"),
                success: Some(!failed),
                error: r.status_error.as_deref().or_else(|| r.str("error.type")),
                output: r.str("gen_ai.tool.call.result"),
                duration_ms: r.end_ts.map(|e| e - r.ts),
            },
        );
    }
    let inference = is_details
        || matches!(
            op,
            "chat" | "generate_content" | "text_completion" | "fetch_response"
        );
    if !inference {
        return None;
    }
    let upstream = r
        .str("gen_ai.response.id")
        .or((!r.span_id.is_empty()).then_some(r.span_id.as_str()));
    if let Some(err) = r.status_error.as_deref().or_else(|| r.str("error.type")) {
        return error(cx, err, upstream);
    }
    let input = r.num("gen_ai.usage.input_tokens").unwrap_or(0);
    let cache_read = r.num("gen_ai.usage.cache_read.input_tokens").unwrap_or(0);
    usage(
        cx,
        upstream,
        Usage {
            // The conventions count cached tokens inside input_tokens.
            input: (input - cache_read).max(0),
            output: r.num("gen_ai.usage.output_tokens").unwrap_or(0),
            cache_read,
            cache_write: r
                .num("gen_ai.usage.cache_write.input_tokens")
                .or_else(|| r.num("gen_ai.usage.cache_creation.input_tokens"))
                .unwrap_or(0),
            context: input,
        },
        json!({}),
    )
}

#[cfg(test)]
mod tests;
