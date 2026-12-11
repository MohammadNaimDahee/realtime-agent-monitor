//! OpenCode adapter.
//!
//! OpenCode keeps no session log to tail. Its data lives in a SQLite database
//! (`~/.local/share/opencode/opencode.db`), and live activity is published on its event bus.
//! FleetPerch gets both through one shape:
//!
//! - live: the FleetPerch plugin (`integrations/opencode-plugin/`) forwards selected bus events
//!   to `POST /api/hooks/opencode` as an envelope
//!   `{"source", "v", "ts", "session_id", "role"?, "model"?, "last_message_id"?, "event": {"type", "properties" | "data"}}`;
//! - history: the daemon reads `opencode.db` read-only and replays its rows as the same
//!   envelopes (see `fleetperch/src/opencode_import.rs`), so both paths produce the same
//!   deterministic event IDs and never duplicate each other.
//!
//! Event shapes observed 2026-12-11 (OpenCode 2.0.26; plugin SDK 1.3.x types, which match
//! the classic `message.*` / `session.*` bus events it still publishes). OpenCode 2's newer
//! "durable" session events (`session.text.ended`, `session.tool.called`, …) are not mapped
//! yet: they would duplicate the classic events. Unknown event types are ignored.

use crate::util::{cap, flatten_text, i, one_line, s};
use crate::Adapter;
use fleetperch_core::{question, Batch, Event, EventKind, SessionPatch, SessionStatus, Usage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const ID: &str = "opencode";

/// Name of the plugin directory under OpenCode's `plugins/` directory.
pub const PLUGIN_DIR: &str = "fleetperch";

#[derive(Default)]
pub struct OpenCode {
    /// Override of OpenCode's data directory, for tests.
    pub data: Option<PathBuf>,
}

impl OpenCode {
    /// OpenCode's database, if it exists.
    pub fn database(&self) -> Option<PathBuf> {
        let db = self.data.clone().or_else(data_dir)?.join("opencode.db");
        db.is_file().then_some(db)
    }
}

/// `$XDG_DATA_HOME/opencode`, else `~/.local/share/opencode` (OpenCode uses the XDG layout on
/// every platform, macOS and Windows included).
pub fn data_dir() -> Option<PathBuf> {
    xdg("XDG_DATA_HOME", &[".local", "share"]).map(|d| d.join("opencode"))
}

/// `$XDG_CONFIG_HOME/opencode`, else `~/.config/opencode`: where global plugins live.
pub fn config_dir() -> Option<PathBuf> {
    xdg("XDG_CONFIG_HOME", &[".config"]).map(|d| d.join("opencode"))
}

fn xdg(var: &str, fallback: &[&str]) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|h| fallback.iter().fold(h, |p, c| p.join(c))))
}

impl Adapter for OpenCode {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "OpenCode"
    }

    /// No log files: live events come from the plugin, history from the database.
    fn log_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn is_log_file(&self, _path: &Path) -> bool {
        false
    }

    fn parse_line(&self, _path: &Path, _line: &str, _ctx: &mut Value) -> Batch {
        Batch::default()
    }

    fn handle_hook(&self, payload: &Value, now: i64) -> Batch {
        normalize(payload, now)
    }

    fn detect(&self) -> bool {
        self.data
            .clone()
            .or_else(data_dir)
            .is_some_and(|d| d.exists())
            || config_dir().is_some_and(|d| d.exists())
            || dirs::home_dir().is_some_and(|h| h.join(".opencode").join("bin").exists())
    }
}

/// A plausible epoch-milliseconds value (2001..2286), else `None`.
fn ms(v: Option<&Value>) -> Option<i64> {
    let n = v.and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))?;
    (1_000_000_000_000..10_000_000_000_000)
        .contains(&n)
        .then_some(n)
}

/// OpenCode names new sessions "New session - <date>" until it generates a title.
fn is_placeholder_title(t: &str) -> bool {
    t.trim().is_empty() || t.starts_with("New session") || t.starts_with("Child session")
}

/// The bus event's fields: `properties` in the classic bus, `data` in OpenCode 2's envelopes.
fn props(ev: &Value) -> &Value {
    ev.get("properties")
        .or_else(|| ev.get("data"))
        .unwrap_or(&Value::Null)
}

/// Builds events for one session at one moment.
struct Out<'a> {
    sid: &'a str,
    ts: i64,
    batch: Batch,
}

impl Out<'_> {
    fn id(&self, key: &str) -> String {
        format!("oc:{}:{key}", self.sid)
    }

    fn push(&mut self, key: &str, kind: EventKind, summary: String, payload: Value) -> &mut Event {
        self.push_at(key, self.ts, kind, summary, payload)
    }

    fn push_at(
        &mut self,
        key: &str,
        ts: i64,
        kind: EventKind,
        summary: String,
        payload: Value,
    ) -> &mut Event {
        let id = self.id(key);
        self.batch
            .events
            .push(Event::new(id, self.sid, ID, ts, kind, summary, payload));
        let last = self.batch.events.len() - 1;
        &mut self.batch.events[last]
    }
}

/// Turn one forwarded bus event (or a replayed database row in the same envelope) into
/// normalized sessions and events. Never panics; unknown input gives an empty batch.
pub fn normalize(envelope: &Value, now: i64) -> Batch {
    let ev = envelope.get("event").unwrap_or(envelope);
    let ty = s(ev, "type").unwrap_or("");
    let p = props(ev);
    let ts = ms(envelope.get("ts"))
        .or_else(|| ms(ev.get("created")))
        .unwrap_or(now);

    let sid = match ty {
        "session.created" | "session.updated" | "session.deleted" => p
            .get("info")
            .and_then(|i| s(i, "id"))
            .or_else(|| s(p, "sessionID")),
        "message.part.updated" => p.get("part").and_then(|x| s(x, "sessionID")),
        "message.updated" => p.get("info").and_then(|x| s(x, "sessionID")),
        "form.created" => p.get("form").and_then(|f| s(f, "sessionID")),
        _ => None,
    }
    .or_else(|| s(p, "sessionID"))
    .or_else(|| s(envelope, "session_id"))
    .filter(|x| !x.is_empty());
    let Some(sid) = sid else {
        return Batch::default();
    };

    let mut patch = SessionPatch::new(sid, ID);
    patch.ts = Some(ts);
    if let Some(m) = s(envelope, "model").filter(|m| !m.is_empty()) {
        patch.model = Some(m.to_owned());
    }
    let mut out = Out {
        sid,
        ts,
        batch: Batch::default(),
    };

    match ty {
        "session.created" | "session.updated" => {
            let info = p.get("info").unwrap_or(p);
            session_info(info, &mut patch);
            if ty == "session.created" {
                let parent = s(info, "parentID");
                let created = ms(info.get("time").and_then(|t| t.get("created"))).unwrap_or(ts);
                out.push_at(
                    "start",
                    created,
                    EventKind::SessionStart,
                    if parent.is_some() {
                        "Subagent session started".to_owned()
                    } else {
                        "Session started".to_owned()
                    },
                    json!({ "parent_session": parent, "slug": info.get("slug") }),
                );
            }
        }
        "session.deleted" => {
            out.push(
                "end",
                EventKind::SessionEnd,
                "Session deleted".into(),
                json!({}),
            );
        }
        "session.status" => {
            patch.status = match p.get("status").and_then(|x| s(x, "type")) {
                Some("busy" | "retry") => Some(SessionStatus::Working),
                Some("idle") => Some(SessionStatus::Idle),
                _ => None,
            };
        }
        "session.idle" => {
            // Keyed by the turn's last assistant message, so the live event and a history
            // import of the same turn are one event.
            let key = match s(envelope, "last_message_id") {
                Some(m) => format!("idle:{m}"),
                None => format!("idle:{ts}"),
            };
            out.push(&key, EventKind::Idle, "Turn finished".into(), json!({}));
        }
        "session.error" => session_error(p, &mut out),
        "message.updated" => {
            if let Some(info) = p.get("info") {
                message_info(info, &mut patch);
            }
        }
        "message.part.updated" => {
            if let Some(part) = p.get("part") {
                part_event(part, envelope, &mut out, &mut patch);
            }
        }
        // OpenCode 1.x `permission.updated`, OpenCode 2 `permission.asked`.
        "permission.asked" | "permission.updated" => permission_asked(p, &mut out),
        "permission.replied" => {
            let id = s(p, "requestID")
                .or_else(|| s(p, "permissionID"))
                .unwrap_or("");
            let reply = s(p, "reply").or_else(|| s(p, "response")).unwrap_or("");
            let summary = match reply {
                "once" => "Allowed once",
                "always" => "Always allowed",
                "reject" => "Rejected",
                _ => "Permission answered",
            };
            out.push(
                &format!("perm-reply:{id}"),
                EventKind::ToolResult,
                summary.into(),
                json!({ "reply": reply, "is_error": reply == "reject" }),
            )
            .parent_id = Some(out.id(&format!("perm:{id}")));
        }
        "question.asked" => {
            let mut questions =
                question::normalize(p.get("questions").unwrap_or(&Value::Null), "question");
            // OpenCode marks multi-select questions with `multiple`.
            if let Some(raw) = p.get("questions").and_then(Value::as_array) {
                for (q, r) in questions.iter_mut().zip(raw) {
                    if r.get("multiple").and_then(Value::as_bool) == Some(true) {
                        q["multiSelect"] = json!(true);
                    }
                }
            }
            ask(&mut out, s(p, "id").unwrap_or(""), questions);
        }
        "form.created" => {
            let form = p.get("form").unwrap_or(&Value::Null);
            ask(&mut out, s(form, "id").unwrap_or(""), form_questions(form));
        }
        "question.replied" | "form.replied" => answered(
            &mut out,
            s(p, "requestID").or_else(|| s(p, "id")).unwrap_or(""),
            "Question answered",
        ),
        "question.rejected" | "form.cancelled" => answered(
            &mut out,
            s(p, "requestID").or_else(|| s(p, "id")).unwrap_or(""),
            "Question dismissed",
        ),
        _ => {}
    }

    let mut batch = out.batch;
    // Ignored events (a pending tool part, an unknown type) must not touch the session.
    let learned = patch.model.is_some()
        || patch.cwd.is_some()
        || patch.title.is_some()
        || patch.status.is_some()
        || patch.agent_version.is_some();
    if learned || !batch.events.is_empty() {
        batch.sessions.insert(0, patch);
    }
    batch
}

fn session_info(info: &Value, patch: &mut SessionPatch) {
    patch.cwd = s(info, "directory")
        .or_else(|| info.get("path").and_then(|x| s(x, "cwd")))
        .map(str::to_owned);
    patch.agent_version = s(info, "version").map(str::to_owned);
    if let Some(t) = s(info, "title").filter(|t| !is_placeholder_title(t)) {
        patch.title = Some(one_line(t, 120));
        patch.replace_title = true;
    }
}

fn message_info(info: &Value, patch: &mut SessionPatch) {
    let model = s(info, "modelID").or_else(|| info.get("model").and_then(|m| s(m, "modelID")));
    if let Some(m) = model {
        patch.model = Some(m.to_owned());
    }
    if let Some(cwd) = info.get("path").and_then(|x| s(x, "cwd")) {
        patch.cwd = Some(cwd.to_owned());
    }
}

fn session_error(p: &Value, out: &mut Out) {
    let err = p.get("error").unwrap_or(&Value::Null);
    let name = s(err, "name").unwrap_or("Error");
    // An interrupted turn is not an error; `session.idle` follows it.
    if name == "MessageAbortedError" {
        return;
    }
    let data = err.get("data").unwrap_or(&Value::Null);
    let message = s(data, "message").unwrap_or("OpenCode error");
    let ts = out.ts;
    out.push(
        &format!("error:{ts}"),
        EventKind::Error,
        one_line(&format!("{name}: {message}"), 200),
        json!({ "name": name, "text": cap(message), "status_code": data.get("statusCode") }),
    );
}

fn part_event(part: &Value, envelope: &Value, out: &mut Out, patch: &mut SessionPatch) {
    let Some(pid) = s(part, "id") else {
        return;
    };
    let time = part.get("time");
    let ended = time.and_then(|t| ms(t.get("end")));
    let ts = ended
        .or_else(|| time.and_then(|t| ms(t.get("start"))))
        .unwrap_or(out.ts);
    let key = format!("part:{pid}");
    match s(part, "type").unwrap_or("") {
        "text" => {
            if part.get("synthetic").and_then(Value::as_bool) == Some(true)
                || part.get("ignored").and_then(Value::as_bool) == Some(true)
            {
                return;
            }
            let text = s(part, "text").unwrap_or("").trim();
            if text.is_empty() {
                return;
            }
            // User text parts carry no `time`; assistant parts get `time.end` when complete.
            let is_user = match s(envelope, "role") {
                Some(r) => r == "user",
                None => time.is_none(),
            };
            if is_user {
                patch.title = Some(one_line(text, 120));
                out.push_at(
                    &key,
                    ts,
                    EventKind::Prompt,
                    one_line(text, 200),
                    json!({ "text": cap(text) }),
                );
            } else if ended.is_some() {
                out.push_at(
                    &key,
                    ts,
                    EventKind::AssistantMessage,
                    one_line(text, 200),
                    json!({ "text": cap(text) }),
                );
            }
        }
        "reasoning" => {
            let text = s(part, "text").unwrap_or("").trim();
            if ended.is_some() && !text.is_empty() {
                out.push_at(
                    &key,
                    ts,
                    EventKind::Thinking,
                    one_line(text, 200),
                    json!({ "text": cap(text) }),
                );
            }
        }
        "tool" => tool_part(part, out),
        "step-finish" => {
            let t = part.get("tokens").unwrap_or(&Value::Null);
            let cache = t.get("cache").unwrap_or(&Value::Null);
            let usage = Usage {
                input: i(t, "input"),
                // Reasoning tokens are billed as output.
                output: i(t, "output") + i(t, "reasoning"),
                cache_read: i(cache, "read"),
                cache_write: i(cache, "write"),
                context: i(t, "input") + i(cache, "read") + i(cache, "write"),
            };
            if usage == Usage::default() {
                return;
            }
            let mut payload = serde_json::to_value(usage).unwrap_or(Value::Null);
            payload["model"] = envelope.get("model").cloned().unwrap_or(Value::Null);
            payload["cost"] = part.get("cost").cloned().unwrap_or(Value::Null);
            out.push_at(
                &format!("usage:{pid}"),
                ts,
                EventKind::Usage,
                String::new(),
                payload,
            );
        }
        "compaction" => {
            out.push_at(
                &key,
                ts,
                EventKind::AssistantMessage,
                "Conversation compacted".into(),
                json!({ "text": "Context was compacted.", "system": true, "auto": part.get("auto") }),
            );
        }
        _ => {}
    }
}

/// A tool part: one call event (from `running` on) and one result event once it settles.
/// Both have stable IDs, so the several updates of one part collapse into two events.
fn tool_part(part: &Value, out: &mut Out) {
    let tool = s(part, "tool").unwrap_or("tool");
    let call_id = s(part, "callID").or_else(|| s(part, "id")).unwrap_or("");
    let state = part.get("state").unwrap_or(&Value::Null);
    let status = s(state, "status").unwrap_or("");
    // Questions are shown through `question.asked`; pending parts have no usable input yet.
    if tool == "question" || !matches!(status, "running" | "completed" | "error") {
        return;
    }
    let input = state.get("input").cloned().unwrap_or(Value::Null);
    let st_time = state.get("time");
    let start = st_time.and_then(|t| ms(t.get("start"))).unwrap_or(out.ts);
    let call_key = format!("tool:{call_id}");
    let (kind, summary, payload) = tool_call(tool, &input);
    out.push_at(&call_key, start, kind, summary, payload);

    if status == "running" {
        return;
    }
    let end = st_time.and_then(|t| ms(t.get("end"))).unwrap_or(out.ts);
    let meta = state.get("metadata").unwrap_or(&Value::Null);
    let is_error = status == "error";
    let text = if is_error {
        s(state, "error").unwrap_or("").to_owned()
    } else {
        state.get("output").map(flatten_text).unwrap_or_default()
    };
    let exit = meta.get("exit").and_then(Value::as_i64);
    let mut summary = if is_error {
        format!("Error: {}", one_line(&text, 160))
    } else if text.trim().is_empty() {
        s(state, "title")
            .map(|t| one_line(t, 160))
            .unwrap_or_default()
    } else {
        one_line(&text, 160)
    };
    if let Some(code) = exit.filter(|c| *c != 0) {
        summary = format!("exit {code}: {summary}");
    }
    let parent = out.id(&call_key);
    out.push_at(
        &format!("result:{call_id}"),
        end,
        EventKind::ToolResult,
        summary,
        json!({
            "tool": tool,
            "output": cap(&text),
            "is_error": is_error || exit.is_some_and(|c| c != 0),
            "exit_code": exit,
            "title": state.get("title"),
        }),
    )
    .parent_id = Some(parent);
}

/// The normalized call event for one OpenCode tool and its input.
fn tool_call(tool: &str, input: &Value) -> (EventKind, String, Value) {
    let path = s(input, "filePath").unwrap_or("");
    match tool {
        "bash" => {
            let cmd = s(input, "command").unwrap_or("");
            (
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({
                    "tool": tool,
                    "command": cmd,
                    "description": input.get("description"),
                    "cwd": input.get("workdir"),
                }),
            )
        }
        "edit" | "write" | "multiedit" => {
            let edits = match tool {
                "write" => {
                    json!([{ "old_string": "", "new_string": cap(s(input, "content").unwrap_or("")) }])
                }
                "multiedit" => Value::Array(
                    input
                        .get("edits")
                        .and_then(Value::as_array)
                        .map(|es| es.iter().map(edit_pair).collect())
                        .unwrap_or_default(),
                ),
                _ => json!([edit_pair(input)]),
            };
            (
                EventKind::FileEdit,
                format!("{} {path}", capitalize(tool)),
                json!({ "tool": tool, "path": path, "edits": edits, "create": tool == "write" }),
            )
        }
        "patch" | "apply_patch" => {
            let patch = s(input, "patchText")
                .or_else(|| s(input, "patch"))
                .unwrap_or("");
            let first = patch
                .lines()
                .find_map(|l| {
                    l.strip_prefix("*** Update File: ")
                        .or_else(|| l.strip_prefix("*** Add File: "))
                        .or_else(|| l.strip_prefix("*** Delete File: "))
                })
                .unwrap_or("")
                .trim();
            (
                EventKind::FileEdit,
                format!("Apply patch {first}").trim().to_owned(),
                json!({ "tool": tool, "path": first, "diff": cap(patch) }),
            )
        }
        "task" => {
            let kind = s(input, "subagent_type").unwrap_or("agent");
            let desc = s(input, "description").unwrap_or("");
            (
                EventKind::SubagentStart,
                format!("{kind}: {}", one_line(desc, 160)),
                json!({ "tool": tool, "input": input, "subagent": kind }),
            )
        }
        _ => {
            let hint = [path]
                .into_iter()
                .chain(
                    ["pattern", "url", "query", "path"]
                        .iter()
                        .filter_map(|k| s(input, k)),
                )
                .find(|h| !h.is_empty())
                .unwrap_or("");
            let summary = if hint.is_empty() {
                tool.to_owned()
            } else {
                format!("{tool} {}", one_line(hint, 160))
            };
            (
                EventKind::ToolCall,
                summary,
                json!({ "tool": tool, "input": input }),
            )
        }
    }
}

fn edit_pair(e: &Value) -> Value {
    json!({
        "old_string": cap(s(e, "oldString").unwrap_or("")),
        "new_string": cap(s(e, "newString").unwrap_or("")),
    })
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn permission_asked(p: &Value, out: &mut Out) {
    let Some(id) = s(p, "id") else {
        return;
    };
    // OpenCode 2: `action` + `resources`; SDK v2: `permission` + `patterns`; 1.x: `type` + `pattern`.
    let action = s(p, "action")
        .or_else(|| s(p, "permission"))
        .or_else(|| s(p, "type"))
        .unwrap_or("a tool");
    let targets: Vec<String> = ["resources", "patterns", "pattern"]
        .iter()
        .find_map(|k| p.get(*k))
        .map(|v| match v {
            Value::String(x) => vec![x.clone()],
            Value::Array(xs) => xs
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    let title = s(p, "message")
        .or_else(|| s(p, "title"))
        .filter(|t| !t.trim().is_empty());
    let summary = match title {
        Some(t) => one_line(t, 200),
        None => format!(
            "Wants to use {action} {}",
            one_line(&targets.join(", "), 160)
        )
        .trim()
        .to_owned(),
    };
    // Metadata can hold a whole diff; keep it only when small.
    let meta = p
        .get("metadata")
        .filter(|m| m.to_string().len() <= 16 * 1024)
        .cloned();
    let call = p
        .get("source")
        .or_else(|| p.get("tool"))
        .and_then(|x| s(x, "id").or_else(|| s(x, "callID")))
        .or_else(|| s(p, "callID"));
    out.push(
        &format!("perm:{id}"),
        EventKind::PermissionRequest,
        summary,
        json!({ "tool": action, "patterns": targets, "metadata": meta, "call_id": call }),
    );
}

fn ask(out: &mut Out, id: &str, questions: Vec<Value>) {
    let summary = if questions.is_empty() {
        "Asking you a question".to_owned()
    } else {
        format!("Asks: {}", one_line(&question::digest(&questions), 190))
    };
    out.push(
        &format!("ask:{id}"),
        EventKind::PermissionRequest,
        summary,
        json!({ "questions": questions, "blocking": true, "answer_in": "terminal" }),
    );
}

fn answered(out: &mut Out, id: &str, summary: &str) {
    let parent = out.id(&format!("ask:{id}"));
    out.push(
        &format!("ask-reply:{id}"),
        EventKind::ToolResult,
        summary.into(),
        json!({ "tool": "question" }),
    )
    .parent_id = Some(parent);
}

/// OpenCode 2 forms: each field becomes a question; option `label`s are the choices.
fn form_questions(form: &Value) -> Vec<Value> {
    let fields = form
        .get("fields")
        .and_then(Value::as_array)
        .map(|fs| {
            fs.iter()
                .filter(|f| s(f, "type") != Some("external"))
                .map(|f| {
                    let text = s(f, "title")
                        .or_else(|| s(f, "description"))
                        .or_else(|| s(f, "key"))
                        .unwrap_or("");
                    json!({
                        "question": text,
                        "header": s(f, "key"),
                        "options": f.get("options").cloned().unwrap_or(json!([])),
                        "multiSelect": s(f, "type") == Some("multiselect"),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut qs = question::normalize(&Value::Array(fields), "question");
    if qs.is_empty() {
        if let Some(t) = s(form, "title").filter(|t| !t.trim().is_empty()) {
            qs = question::normalize(&json!([{ "question": t }]), "question");
        }
    }
    qs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(event: Value) -> Value {
        json!({ "source": "test", "v": 1, "ts": 1_765_000_000_000_i64, "event": event })
    }

    #[test]
    fn junk_never_panics() {
        for v in [
            json!(null),
            json!("x"),
            json!([]),
            json!({ "event": 3 }),
            json!({ "event": { "type": "message.part.updated", "properties": { "part": 1 } } }),
            json!({ "event": { "type": "permission.asked", "properties": { "sessionID": "s" } } }),
            json!({ "event": { "type": "session.error", "properties": { "sessionID": "s", "error": "x" } } }),
        ] {
            let _ = normalize(&v, 1);
        }
    }

    #[test]
    fn pending_and_running_tool_updates_collapse() {
        let part = |status: &str| {
            env(
                json!({ "type": "message.part.updated", "properties": { "part": {
                "id": "prt_1", "sessionID": "ses_a", "messageID": "msg_1", "type": "tool",
                "callID": "call_1", "tool": "bash",
                "state": { "status": status, "input": { "command": "ls" },
                    "output": "a\nb", "metadata": { "exit": 0 },
                    "time": { "start": 1_765_000_000_100_i64, "end": 1_765_000_000_200_i64 } } } } }),
            )
        };
        assert!(normalize(&part("pending"), 1).events.is_empty());
        let running = normalize(&part("running"), 1);
        assert_eq!(running.events.len(), 1);
        assert_eq!(running.events[0].kind, EventKind::CommandExec);
        let done = normalize(&part("completed"), 1);
        assert_eq!(done.events.len(), 2);
        assert_eq!(done.events[0].id, running.events[0].id);
        assert_eq!(done.events[1].kind, EventKind::ToolResult);
        assert_eq!(
            done.events[1].parent_id.as_deref(),
            Some("oc:ses_a:tool:call_1")
        );
        assert_eq!(done.events[1].ts, 1_765_000_000_200);
    }

    #[test]
    fn opencode2_envelope_uses_data_and_action_resources() {
        let b = normalize(
            &env(
                json!({ "id": "evt_1", "type": "permission.asked", "created": 1_765_000_000_500_i64,
                "data": { "id": "per_1", "sessionID": "ses_b", "action": "bash",
                    "resources": ["rm -rf build"], "source": { "type": "tool", "messageID": "m", "id": "call_9" } } }),
            ),
            1,
        );
        let e = &b.events[0];
        assert_eq!(e.kind, EventKind::PermissionRequest);
        assert_eq!(e.summary, "Wants to use bash rm -rf build");
        assert_eq!(e.payload["call_id"], "call_9");
        assert_eq!(e.session_id, "ses_b");
    }

    #[test]
    fn placeholder_titles_are_not_authoritative() {
        let mk = |title: &str| {
            normalize(
                &env(json!({ "type": "session.updated", "properties": { "info": {
                    "id": "ses_c", "directory": "/w/p", "title": title, "version": "2.0.26",
                    "time": { "created": 1_765_000_000_000_i64, "updated": 1_765_000_000_000_i64 } } } })),
                1,
            )
        };
        let p = &mk("New session - 2026-12-11T10:00:00.000Z").sessions[0];
        assert_eq!(p.title, None);
        assert_eq!(p.cwd.as_deref(), Some("/w/p"));
        let p = &mk("Fix the parser").sessions[0];
        assert_eq!(p.title.as_deref(), Some("Fix the parser"));
        assert!(p.replace_title);
    }
}
