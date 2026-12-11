//! Aggregated view of one session: what was asked, what the agent did, and what came of it.
//!
//! Built from the one-line event summaries plus a few payload fields (exit codes, error flags,
//! tool names, file paths, diff line counts). Full prompts, output and diffs are never part of
//! the summary; the dashboard loads a single event in full only when the user asks for it.

use crate::schema::Severity;
use crate::store::Store;
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_TURNS: usize = 200;
const MAX_ISSUES: usize = 50;
const MAX_FILES_PER_TURN: usize = 12;
const MAX_MESSAGES: usize = 500;

#[derive(Debug, Clone, Serialize)]
pub struct EventRef {
    pub id: String,
    pub ts: i64,
    pub kind: String,
    pub summary: String,
    pub severity: Severity,
}

#[derive(Debug, Default, Serialize)]
pub struct Turn {
    /// The prompt that opened the turn; `None` for activity before the first prompt.
    pub prompt: Option<EventRef>,
    pub start: i64,
    pub end: i64,
    pub commands: u32,
    pub failed: u32,
    pub edits: u32,
    pub tools: u32,
    pub errors: u32,
    pub flagged: u32,
    /// Files edited in this turn (unique, capped).
    pub files: Vec<String>,
    /// The agent's last message in the turn: usually its answer or report.
    pub outcome: Option<EventRef>,
    /// The agent signalled it was done (an idle event closed the turn).
    pub finished: bool,
    /// Tools the main agent used in this turn, most used first (subagents' tools are on their run).
    pub tool_usage: Vec<Count>,
}

#[derive(Debug, Serialize)]
pub struct FileStat {
    pub path: String,
    pub edits: u32,
    pub added: u32,
    pub removed: u32,
    pub created: bool,
    pub last_ts: i64,
}

#[derive(Debug, Serialize)]
pub struct Count {
    pub name: String,
    pub n: u32,
}

/// One run of a subagent inside a session (e.g. an `Explore` agent launched by the main agent).
#[derive(Debug, Default, Serialize)]
pub struct SubagentRun {
    /// Stable id of the run.
    pub id: String,
    /// Its type, e.g. `Explore`.
    pub name: String,
    /// What it was asked to do.
    pub description: Option<String>,
    /// Event id of the main agent's tool call that launched it.
    pub launch: Option<String>,
    /// The run that launched this one, when a subagent launched it (`None`: the main agent).
    pub parent: Option<String>,
    pub start: i64,
    pub end: i64,
    pub events: u32,
    pub commands: u32,
    pub failed: u32,
    pub edits: u32,
    pub tools: u32,
    pub errors: u32,
    pub flagged: u32,
    /// Files it edited (unique, capped).
    pub files: Vec<String>,
    /// Its last message: usually the report it handed back.
    pub outcome: Option<EventRef>,
    /// Tools it used, most used first.
    pub tool_usage: Vec<Count>,
}

/// A message one agent of the session sent another: a teammate message, the main agent writing
/// to a running subagent, or a report delivered as a message. Launches and final reports are on
/// the runs themselves (`launch`, `outcome`), not here.
#[derive(Debug, Clone, Serialize)]
pub struct AgentMessage {
    /// The event that carries it (load it for the full text).
    pub id: String,
    pub ts: i64,
    /// Sender run id; `None` is the main agent.
    pub from: Option<String>,
    /// Recipient: a run id, or the name the sender used when it names no run; `None` is the
    /// main agent.
    pub to: Option<String>,
    pub summary: String,
    /// The sender's final report, delivered as a message.
    pub handback: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct SessionSummary {
    /// Event counts per kind.
    pub counts: BTreeMap<String, u32>,
    /// Oldest first; only the latest `MAX_TURNS` are kept (`turn_count` has the total).
    pub turns: Vec<Turn>,
    pub turn_count: u32,
    /// Most edited first.
    pub files: Vec<FileStat>,
    /// Tools the main agent used, most used first: shell, edits, reads, MCP tools, subagent
    /// launches. Each subagent run lists its own.
    pub tools: Vec<Count>,
    pub commands: u32,
    pub failed_commands: u32,
    /// Newest first: errors, permission requests, failed commands and flagged actions.
    pub issues: Vec<EventRef>,
    /// Subagent launches by the main agent.
    pub subagents: Vec<EventRef>,
    /// Subagent runs with their own activity, in start order.
    pub subagent_runs: Vec<SubagentRun>,
    /// Messages between the session's agents, oldest first (the latest `MAX_MESSAGES`).
    pub messages: Vec<AgentMessage>,
    pub outcome: Option<EventRef>,
    pub last_prompt: Option<EventRef>,
}

struct Row {
    r: EventRef,
    parent_id: Option<String>,
    exit_code: Option<i64>,
    is_error: bool,
    tool: Option<String>,
    server: Option<String>,
    system: bool,
    edit_payload: Option<String>,
    /// Set for activity inside a subagent run.
    run: Option<String>,
    sub_name: Option<String>,
    sub_desc: Option<String>,
    sub_launch: Option<String>,
    /// Recipient of an agent-to-agent message the event sends.
    recipient: Option<String>,
    /// Sender run of an agent-to-agent message the event receives.
    peer_from: Option<String>,
    peer_handback: bool,
}

impl Store {
    pub fn session_summary(&self, session_id: &str) -> Result<SessionSummary> {
        let mut stmt = self.conn().prepare_cached(
            "SELECT id, ts, kind, summary, severity, parent_id,
                    json_extract(payload, '$.exit_code'), json_extract(payload, '$.is_error'),
                    json_extract(payload, '$.tool'), json_extract(payload, '$.server'),
                    json_extract(payload, '$.system'),
                    CASE WHEN kind = 'file_edit' THEN payload END,
                    json_extract(payload, '$.subagent_run'), json_extract(payload, '$.subagent'),
                    json_extract(payload, '$.subagent_desc'), json_extract(payload, '$.subagent_launch'),
                    json_extract(payload, '$.recipient'), json_extract(payload, '$.peer_from'),
                    json_extract(payload, '$.peer_handback')
             FROM events WHERE session_id = ?1 AND kind != 'usage' ORDER BY ts, seq",
        )?;
        let rows = stmt.query_map(params![session_id], |r| {
            let sev: String = r.get(4)?;
            Ok(Row {
                r: EventRef {
                    id: r.get(0)?,
                    ts: r.get(1)?,
                    kind: r.get(2)?,
                    summary: r.get(3)?,
                    severity: Severity::parse(&sev),
                },
                parent_id: r.get(5)?,
                exit_code: r.get::<_, Option<i64>>(6).unwrap_or(None),
                is_error: r.get::<_, Option<i64>>(7).unwrap_or(None).unwrap_or(0) != 0,
                tool: r.get::<_, Option<String>>(8).unwrap_or(None),
                server: r.get::<_, Option<String>>(9).unwrap_or(None),
                system: r.get::<_, Option<i64>>(10).unwrap_or(None).unwrap_or(0) != 0,
                edit_payload: r.get(11)?,
                run: r.get::<_, Option<String>>(12).unwrap_or(None),
                sub_name: r.get::<_, Option<String>>(13).unwrap_or(None),
                sub_desc: r.get::<_, Option<String>>(14).unwrap_or(None),
                sub_launch: r.get::<_, Option<String>>(15).unwrap_or(None),
                recipient: r.get::<_, Option<String>>(16).unwrap_or(None),
                peer_from: r.get::<_, Option<String>>(17).unwrap_or(None),
                peer_handback: r.get::<_, Option<i64>>(18).unwrap_or(None).unwrap_or(0) != 0,
            })
        })?;
        let mut rows_vec = Vec::new();
        for row in rows {
            rows_vec.push(row?);
        }
        Ok(build(rows_vec))
    }
}

fn build(rows: Vec<Row>) -> SessionSummary {
    let mut out = SessionSummary::default();
    let mut turns: Vec<Turn> = Vec::new();
    let mut turn_files: Vec<HashSet<String>> = Vec::new();
    let mut files: HashMap<String, FileStat> = HashMap::new();
    let mut tools: HashMap<String, u32> = HashMap::new();
    // tool call id -> (turn index, is shell command, ref)
    let mut calls: HashMap<String, (usize, bool, EventRef)> = HashMap::new();
    let mut issues: Vec<EventRef> = Vec::new();
    let mut issue_ids: HashSet<String> = HashSet::new();
    let mut runs: Vec<SubagentRun> = Vec::new();
    let mut run_idx: HashMap<String, usize> = HashMap::new();
    let mut run_files: Vec<HashSet<String>> = Vec::new();
    let mut run_tools: Vec<HashMap<String, u32>> = Vec::new();
    let mut turn_tools: Vec<HashMap<String, u32>> = Vec::new();
    // Launch event id -> the run it was made in (`None`: the main agent).
    let mut launch_owner: HashMap<String, Option<String>> = HashMap::new();
    let mut messages: Vec<AgentMessage> = Vec::new();
    // Sent messages not yet seen arriving, per (sender, recipient), so one message that shows up
    // on both sides is listed once.
    let mut in_flight: HashMap<(Option<String>, Option<String>), u32> = HashMap::new();
    let mut push_issue = |r: &EventRef, issues: &mut Vec<EventRef>| {
        if issue_ids.insert(r.id.clone()) {
            issues.push(r.clone());
        }
    };

    for row in rows {
        let kind = row.r.kind.as_str();
        *out.counts.entry(kind.to_owned()).or_default() += 1;

        if kind == "subagent_start" {
            launch_owner.insert(row.r.id.clone(), row.run.clone());
        }
        if let Some(to) = row.recipient.as_ref().filter(|_| kind != "prompt") {
            *in_flight
                .entry((row.run.clone(), Some(to.clone())))
                .or_default() += 1;
            messages.push(AgentMessage {
                id: row.r.id.clone(),
                ts: row.r.ts,
                from: row.run.clone(),
                to: Some(to.clone()),
                summary: row.r.summary.clone(),
                handback: false,
            });
        } else if let Some(from) = row.peer_from.as_ref().filter(|_| kind == "prompt") {
            let key = (Some(from.clone()), row.run.clone());
            match in_flight.get_mut(&key).filter(|n| **n > 0) {
                Some(n) => *n -= 1,
                None => messages.push(AgentMessage {
                    id: row.r.id.clone(),
                    ts: row.r.ts,
                    from: Some(from.clone()),
                    to: row.run.clone(),
                    summary: row.r.summary.clone(),
                    handback: row.peer_handback,
                }),
            }
        }

        // Activity inside a subagent run is tallied on the run; its prompt does not open a turn.
        let ri = row.run.as_ref().map(|id| {
            *run_idx.entry(id.clone()).or_insert_with(|| {
                runs.push(SubagentRun {
                    id: id.clone(),
                    name: row
                        .sub_name
                        .clone()
                        .unwrap_or_else(|| "subagent".to_owned()),
                    start: row.r.ts,
                    ..Default::default()
                });
                run_files.push(HashSet::new());
                run_tools.push(HashMap::new());
                runs.len() - 1
            })
        });
        if let Some(ri) = ri {
            let run = &mut runs[ri];
            run.end = run.end.max(row.r.ts);
            if kind != "tool_result" {
                run.events += 1;
            }
            if run.description.is_none() {
                run.description.clone_from(&row.sub_desc);
            }
            if run.launch.is_none() {
                run.launch.clone_from(&row.sub_launch);
            }
            if let Some(n) = row.sub_name.as_deref().filter(|n| *n != "subagent") {
                n.clone_into(&mut run.name);
            }
            if row.r.severity >= Severity::Warn {
                run.flagged += 1;
            }
            match kind {
                "command_exec" => {
                    run.commands += 1;
                    if row.exit_code.is_some_and(|c| c != 0) {
                        run.failed += 1;
                    }
                }
                "tool_call" | "mcp_call" | "subagent_start" => run.tools += 1,
                "file_edit" => run.edits += 1,
                "error" => run.errors += 1,
                "tool_result" if row.is_error => run.errors += 1,
                "assistant_message" if !row.system && !row.r.summary.is_empty() => {
                    run.outcome = Some(row.r.clone());
                }
                _ => {}
            }
        }

        // A message from another agent (e.g. a subagent's report) is not the user asking: it does not
        // open a turn; it is listed in `messages`.
        let peer = row.peer_from.is_some();
        if (kind == "prompt" && ri.is_none() && !peer) || turns.is_empty() {
            turns.push(Turn {
                start: row.r.ts,
                ..Default::default()
            });
            turn_files.push(HashSet::new());
            turn_tools.push(HashMap::new());
        }
        let ti = turns.len() - 1;
        // Which tool this event used, for the per-agent tool lists.
        if let Some(name) = tool_name(kind, &row) {
            match ri {
                Some(ri) => *run_tools[ri].entry(name).or_default() += 1,
                None => {
                    *tools.entry(name.clone()).or_default() += 1;
                    *turn_tools[ti].entry(name).or_default() += 1;
                }
            }
        }
        let turn = &mut turns[ti];
        turn.end = turn.end.max(row.r.ts);

        if row.r.severity >= Severity::Warn {
            turn.flagged += 1;
            push_issue(&row.r, &mut issues);
        }

        match kind {
            "prompt" | "assistant_message" if ri.is_some() || peer => {}
            "prompt" => {
                turn.prompt = Some(row.r.clone());
                out.last_prompt = Some(row.r);
            }
            "assistant_message" if !row.system && !row.r.summary.is_empty() => {
                turn.outcome = Some(row.r.clone());
                out.outcome = Some(row.r);
            }
            "idle" => turn.finished = true,
            "command_exec" => {
                turn.commands += 1;
                out.commands += 1;
                if row.exit_code.is_some_and(|c| c != 0) {
                    turn.failed += 1;
                    out.failed_commands += 1;
                    push_issue(&row.r, &mut issues);
                } else {
                    calls.insert(row.r.id.clone(), (ti, true, row.r));
                }
            }
            "tool_call" | "mcp_call" | "subagent_start" => {
                turn.tools += 1;
                if kind == "subagent_start" {
                    out.subagents.push(row.r.clone());
                }
                calls.insert(row.r.id.clone(), (ti, false, row.r));
            }
            "file_edit" => {
                turn.edits += 1;
                calls.insert(row.r.id.clone(), (ti, false, row.r.clone()));
                let payload: Value = row
                    .edit_payload
                    .as_deref()
                    .and_then(|p| serde_json::from_str(p).ok())
                    .unwrap_or(Value::Null);
                for (path, added, removed, created) in edit_stats(&payload, &row.r.summary) {
                    if let Some(ri) = ri {
                        if run_files[ri].len() < MAX_FILES_PER_TURN
                            && run_files[ri].insert(path.clone())
                        {
                            runs[ri].files.push(path.clone());
                        }
                    }
                    if turn_files[ti].len() < MAX_FILES_PER_TURN
                        && turn_files[ti].insert(path.clone())
                    {
                        turn.files.push(path.clone());
                    }
                    let f = files.entry(path.clone()).or_insert(FileStat {
                        path,
                        edits: 0,
                        added: 0,
                        removed: 0,
                        created: false,
                        last_ts: 0,
                    });
                    f.edits += 1;
                    f.added += added;
                    f.removed += removed;
                    f.created |= created;
                    f.last_ts = f.last_ts.max(row.r.ts);
                }
            }
            "tool_result" if row.is_error => {
                if let Some((cti, is_cmd, call)) = row.parent_id.as_ref().and_then(|p| calls.get(p))
                {
                    let t = &mut turns[*cti];
                    if *is_cmd {
                        t.failed += 1;
                        out.failed_commands += 1;
                    } else {
                        t.errors += 1;
                    }
                    let mut r = call.clone();
                    r.summary = format!("{} → {}", r.summary, row.r.summary);
                    push_issue(&r, &mut issues);
                }
            }
            "error" => {
                turn.errors += 1;
                push_issue(&row.r, &mut issues);
            }
            "permission_request" => push_issue(&row.r, &mut issues),
            _ => {}
        }
    }

    // Runs without a description borrow it from the launch line ("Explore: find the …").
    for run in &mut runs {
        if run.description.is_none() {
            if let Some(l) = out
                .subagents
                .iter()
                .find(|l| Some(&l.id) == run.launch.as_ref())
            {
                let d = l
                    .summary
                    .split_once(": ")
                    .map_or(l.summary.as_str(), |x| x.1);
                run.description = Some(d.to_owned());
            }
        }
    }
    for run in &mut runs {
        run.parent = run
            .launch
            .as_ref()
            .and_then(|l| launch_owner.get(l).cloned().flatten())
            .filter(|p| *p != run.id);
    }
    let skip = messages.len().saturating_sub(MAX_MESSAGES);
    out.messages = messages.into_iter().skip(skip).collect();
    for (run, t) in runs.iter_mut().zip(run_tools) {
        run.tool_usage = sorted_counts(t);
    }
    for (turn, t) in turns.iter_mut().zip(turn_tools) {
        turn.tool_usage = sorted_counts(t);
    }
    out.subagent_runs = runs;

    out.turn_count = turns.iter().filter(|t| t.prompt.is_some()).count() as u32;
    let skip = turns.len().saturating_sub(MAX_TURNS);
    out.turns = turns.into_iter().skip(skip).collect();

    let mut files: Vec<FileStat> = files.into_values().collect();
    files.sort_by(|a, b| b.edits.cmp(&a.edits).then(b.last_ts.cmp(&a.last_ts)));
    out.files = files;

    out.tools = sorted_counts(tools);

    issues.sort_by_key(|a| std::cmp::Reverse(a.ts));
    issues.truncate(MAX_ISSUES);
    out.issues = issues;
    out
}

fn sorted_counts(m: HashMap<String, u32>) -> Vec<Count> {
    let mut v: Vec<Count> = m.into_iter().map(|(name, n)| Count { name, n }).collect();
    v.sort_by(|a, b| b.n.cmp(&a.n).then(a.name.cmp(&b.name)));
    v
}

/// The tool an event used, as shown in tool lists: the agent's own tool name where it has one
/// (`Bash`, `Edit`, `Read`, `apply_patch`, …), `server · tool` for MCP, `Subagent` for launches.
fn tool_name(kind: &str, row: &Row) -> Option<String> {
    let named = row.tool.as_deref().filter(|t| !t.is_empty());
    Some(match (kind, named, row.server.as_deref()) {
        ("subagent_start", _, _) => "Subagent".to_owned(),
        // Claude Code names MCP tools `mcp__<server>__<tool>`: keep just the tool.
        ("mcp_call", Some(t), Some(s)) if !s.is_empty() => {
            format!("{s} · {}", t.rsplit("__").next().unwrap_or(t))
        }
        ("tool_call" | "mcp_call" | "file_edit" | "command_exec", Some(t), _) => t.to_owned(),
        ("command_exec", None, _) => "Shell".to_owned(),
        ("file_edit", None, _) => "Edit".to_owned(),
        ("tool_call" | "mcp_call", None, _) => row
            .r
            .summary
            .split_whitespace()
            .next()
            .unwrap_or("tool")
            .to_owned(),
        _ => return None,
    })
}

/// (path, lines added, lines removed, created) for each file in a file_edit payload.
/// Handles Claude-style `edits` (old/new strings) and Codex-style `files` (unified diff or content).
fn edit_stats(p: &Value, fallback: &str) -> Vec<(String, u32, u32, bool)> {
    let lines = |s: Option<&str>| {
        s.map_or(0, |s| {
            if s.is_empty() {
                0
            } else {
                s.lines().count() as u32
            }
        })
    };
    if let Some(files) = p.get("files").and_then(Value::as_array) {
        return files
            .iter()
            .filter_map(|f| {
                let path = f.get("path").and_then(Value::as_str)?.to_owned();
                let created = f.get("change").and_then(Value::as_str) == Some("add");
                let (mut a, mut r) = (0, 0);
                if let Some(diff) = f.get("diff").and_then(Value::as_str) {
                    for l in diff.lines() {
                        if l.starts_with('+') && !l.starts_with("+++") {
                            a += 1;
                        } else if l.starts_with('-') && !l.starts_with("---") {
                            r += 1;
                        }
                    }
                } else {
                    a = lines(f.get("content").and_then(Value::as_str));
                }
                Some((path, a, r, created))
            })
            .collect();
    }
    let path = p
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_owned();
    let (mut a, mut r) = (0, 0);
    for e in p
        .get("edits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        r += lines(e.get("old_string").and_then(Value::as_str));
        a += lines(e.get("new_string").and_then(Value::as_str));
    }
    let created = p.get("create").and_then(Value::as_bool).unwrap_or(false);
    vec![(path, a, r, created)]
}

#[cfg(test)]
mod tests {
    use crate::schema::*;
    use crate::store::Store;
    use serde_json::json;

    fn ev(id: &str, ts: i64, kind: EventKind, summary: &str, payload: serde_json::Value) -> Event {
        Event::new(id, "s1", "test", ts, kind, summary, payload)
    }

    #[test]
    fn summarizes_turns_files_and_issues() {
        let mut st = Store::open_in_memory().unwrap();
        let mut res = ev(
            "r1",
            4,
            EventKind::ToolResult,
            "Error: boom",
            json!({"is_error": true}),
        );
        res.parent_id = Some("c1".into());
        let b = Batch {
            sessions: vec![SessionPatch::new("s1", "test")],
            events: vec![
                ev("p1", 1, EventKind::Prompt, "fix the build", json!({})),
                ev(
                    "t1",
                    2,
                    EventKind::ToolCall,
                    "Read main.rs",
                    json!({"tool": "Read"}),
                ),
                ev(
                    "c1",
                    3,
                    EventKind::CommandExec,
                    "cargo build",
                    json!({"command": "cargo build"}),
                ),
                res,
                ev(
                    "e1",
                    5,
                    EventKind::FileEdit,
                    "src/main.rs",
                    json!({"path": "src/main.rs", "edits": [{"old_string": "a\nb", "new_string": "a\nb\nc"}]}),
                ),
                ev("m1", 6, EventKind::AssistantMessage, "Fixed it.", json!({})),
                ev("i1", 7, EventKind::Idle, "Finished", json!({})),
                ev("p2", 8, EventKind::Prompt, "now add tests", json!({})),
                ev(
                    "e2",
                    9,
                    EventKind::FileEdit,
                    "patch",
                    json!({"path": "t.rs", "files": [{"path": "t.rs", "change": "add", "content": "x\ny"}]}),
                ),
                ev(
                    "c2",
                    10,
                    EventKind::CommandExec,
                    "cargo test",
                    json!({"exit_code": 101}),
                ),
            ],
        };
        st.ingest(b, 0).unwrap();
        let s = st.session_summary("s1").unwrap();

        assert_eq!(s.turn_count, 2);
        let t1 = &s.turns[0];
        assert_eq!(t1.prompt.as_ref().unwrap().summary, "fix the build");
        assert_eq!((t1.commands, t1.failed, t1.edits, t1.tools), (1, 1, 1, 1));
        assert!(t1.finished);
        assert_eq!(t1.outcome.as_ref().unwrap().summary, "Fixed it.");
        assert_eq!(t1.files, ["src/main.rs"]);
        assert_eq!(s.turns[1].failed, 1);

        assert_eq!((s.commands, s.failed_commands), (2, 2));
        let main = s.files.iter().find(|f| f.path == "src/main.rs").unwrap();
        assert_eq!((main.added, main.removed, main.created), (3, 2, false));
        let t = s.files.iter().find(|f| f.path == "t.rs").unwrap();
        assert_eq!((t.added, t.created), (2, true));
        let tools: Vec<_> = s.tools.iter().map(|c| (c.name.as_str(), c.n)).collect();
        assert_eq!(
            tools,
            [("Edit", 2), ("Shell", 2), ("Read", 1)],
            "edits and commands are tools too"
        );
        assert_eq!(s.issues.len(), 2, "two failed commands");
        assert_eq!(s.issues[0].id, "c2", "newest first");
        assert!(s.issues[1].summary.contains("Error: boom"));
        assert_eq!(s.outcome.unwrap().summary, "Fixed it.");
        assert_eq!(s.last_prompt.unwrap().summary, "now add tests");
    }

    #[test]
    fn subagent_runs_are_tallied_apart_from_turns() {
        let mut st = Store::open_in_memory().unwrap();
        let sub = |extra: serde_json::Value| {
            let mut p =
                json!({"subagent": "Explore", "subagent_run": "r1", "subagent_launch": "l1"});
            p.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            p
        };
        let b = Batch {
            sessions: vec![SessionPatch::new("s1", "test")],
            events: vec![
                ev("p1", 1, EventKind::Prompt, "find the parser", json!({})),
                ev(
                    "l1",
                    2,
                    EventKind::SubagentStart,
                    "Explore: Find the parser",
                    json!({"subagent": "Explore"}),
                ),
                ev(
                    "sp",
                    3,
                    EventKind::Prompt,
                    "Find the parser",
                    sub(json!({})),
                ),
                ev(
                    "sc",
                    4,
                    EventKind::CommandExec,
                    "rg parser",
                    sub(json!({"exit_code": 1})),
                ),
                ev(
                    "se",
                    5,
                    EventKind::FileEdit,
                    "notes.md",
                    sub(json!({"path": "notes.md", "edits": []})),
                ),
                ev(
                    "sm",
                    6,
                    EventKind::AssistantMessage,
                    "It is in src/parse.rs",
                    sub(json!({})),
                ),
                ev("m1", 7, EventKind::AssistantMessage, "Found it.", json!({})),
            ],
        };
        st.ingest(b, 0).unwrap();
        let s = st.session_summary("s1").unwrap();
        assert_eq!(s.turn_count, 1, "a subagent's prompt does not open a turn");
        assert_eq!(s.outcome.unwrap().summary, "Found it.");
        assert_eq!(s.subagent_runs.len(), 1);
        let r = &s.subagent_runs[0];
        assert_eq!(
            (r.name.as_str(), r.launch.as_deref()),
            ("Explore", Some("l1"))
        );
        assert_eq!(
            r.description.as_deref(),
            Some("Find the parser"),
            "taken from the launch line"
        );
        assert_eq!((r.events, r.commands, r.failed, r.edits), (4, 1, 1, 1));
        assert_eq!(r.files, ["notes.md"]);
        assert_eq!(r.outcome.as_ref().unwrap().summary, "It is in src/parse.rs");
        let names =
            |v: &[crate::summary::Count]| v.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&r.tool_usage),
            ["Edit", "Shell"],
            "the run lists its own tools"
        );
        assert_eq!(
            names(&s.tools),
            ["Subagent"],
            "the main agent's tools exclude the run's"
        );
        assert_eq!(names(&s.turns[0].tool_usage), ["Subagent"]);
        assert_eq!((r.start, r.end), (3, 6));
        let only = st
            .events_filtered(&crate::store::EventFilter {
                session_id: "s1",
                limit: 10,
                subagent_run: Some("r1"),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(only.len(), 4);
    }

    #[test]
    fn nested_runs_and_agent_messages() {
        let mut st = Store::open_in_memory().unwrap();
        let in_run = |run: &str, launch: &str, extra: serde_json::Value| {
            let mut p =
                json!({"subagent": "worker", "subagent_run": run, "subagent_launch": launch});
            p.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            p
        };
        let b = Batch {
            sessions: vec![SessionPatch::new("s1", "test")],
            events: vec![
                ev("p1", 1, EventKind::Prompt, "split the work", json!({})),
                ev(
                    "la",
                    2,
                    EventKind::SubagentStart,
                    "worker: part A",
                    json!({}),
                ),
                ev(
                    "a1",
                    3,
                    EventKind::Prompt,
                    "part A",
                    in_run("A", "la", json!({})),
                ),
                // Run A launches run B: B's parent is A, not the main agent.
                ev(
                    "lb",
                    4,
                    EventKind::SubagentStart,
                    "worker: part B",
                    in_run("A", "la", json!({})),
                ),
                ev(
                    "b1",
                    5,
                    EventKind::Prompt,
                    "part B",
                    in_run("B", "lb", json!({})),
                ),
                // The main agent writes to A.
                ev(
                    "m1",
                    6,
                    EventKind::ToolCall,
                    "Message to A: hurry",
                    json!({"tool": "SendMessage", "recipient": "A"}),
                ),
                // B writes to A and A receives it: listed once, as the send.
                ev(
                    "m2",
                    7,
                    EventKind::ToolCall,
                    "Message to A: found it",
                    in_run("B", "lb", json!({"tool": "SendMessage", "recipient": "A"})),
                ),
                ev(
                    "a2",
                    8,
                    EventKind::Prompt,
                    "found it",
                    in_run("A", "la", json!({"peer_from": "B"})),
                ),
                // B messages a teammate by name.
                ev(
                    "m3",
                    9,
                    EventKind::ToolCall,
                    "Message to reviewer: done",
                    in_run(
                        "B",
                        "lb",
                        json!({"tool": "SendMessage", "recipient": "reviewer"}),
                    ),
                ),
                // A's report arrives at the main agent as a peer message.
                ev(
                    "h1",
                    10,
                    EventKind::Prompt,
                    "A is done",
                    json!({"peer_from": "A", "peer_handback": true}),
                ),
            ],
        };
        st.ingest(b, 0).unwrap();
        let s = st.session_summary("s1").unwrap();
        let parent = |id: &str| {
            s.subagent_runs
                .iter()
                .find(|r| r.id == id)
                .unwrap()
                .parent
                .clone()
        };
        assert_eq!(s.turn_count, 1, "a report from a run does not open a turn");
        assert_eq!(s.last_prompt.as_ref().unwrap().id, "p1");
        assert_eq!(parent("A"), None, "launched by the main agent");
        assert_eq!(parent("B").as_deref(), Some("A"));
        let m: Vec<_> = s
            .messages
            .iter()
            .map(|m| {
                (
                    m.id.as_str(),
                    m.from.as_deref(),
                    m.to.as_deref(),
                    m.handback,
                )
            })
            .collect();
        assert_eq!(
            m,
            [
                ("m1", None, Some("A"), false),
                ("m2", Some("B"), Some("A"), false),
                ("m3", Some("B"), Some("reviewer"), false),
                ("h1", Some("A"), None, true),
            ]
        );
    }

    #[test]
    fn light_events_drop_payload_but_keep_flags() {
        let mut st = Store::open_in_memory().unwrap();
        let b = Batch {
            sessions: vec![SessionPatch::new("s1", "test")],
            events: vec![ev(
                "c1",
                1,
                EventKind::CommandExec,
                "ls",
                json!({"command": "ls", "output": "secret-ish output", "exit_code": 2}),
            )],
        };
        st.ingest(b, 0).unwrap();
        let light = st
            .events_filtered(&crate::store::EventFilter {
                session_id: "s1",
                limit: 10,
                light: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(light[0].payload["exit_code"], 2);
        assert!(light[0].payload.get("output").is_none());
        let (full, _) = st.event("c1").unwrap().unwrap();
        assert_eq!(full.payload["output"], "secret-ish output");
    }
}
