//! Aider adapter.
//!
//! Source: `.aider.chat.history.md`, which Aider appends to in each repository (at the git
//! root, else in the folder Aider was started in). Its format (aider 0.86, `aider/io.py`):
//!
//! - `# aider chat started at YYYY-MM-DD HH:MM:SS` (local time) starts each run: a session.
//! - User input: every line written as `#### <line>  ` (two trailing spaces), preceded by a
//!   blank line. Commands (`/add`, `/run …`, `!cmd`) are logged the same way.
//! - Assistant reply: plain markdown, written once when the reply is complete, possibly
//!   starting with a reasoning block (`<thinking-content-…>` or `<think>`).
//! - Tool output, errors and answered confirmations: `> <text>  `. A multi-line message gets
//!   `> ` on its first line only and the two trailing spaces on its last line.
//! - `> Tokens: 2.3k sent, 1.1k cache write, 900 cache hit, 120 received. Cost: $0.01 message,
//!   $0.05 session.` once per model reply (`Cost:` may move to an unprefixed second line).
//! - `> Applied edit to <path>`, `> Commit <sha> <message>`, `> Running <command>`.
//!
//! Only the header carries a time. Events of older runs in the file are dated at their run's
//! start; events of the latest run at the file's modification time (when tailing live, that is
//! the moment Aider wrote them). When a file is first read, runs that started before the import
//! window are skipped (the history file of a long-used repository holds months of runs).
//!
//! The file lives in each repository, not under one root, so the daemon looks for it in known
//! project folders (see [`crate::Adapter::project_log_names`]). Aider has no hooks and does
//! not log a confirmation until it is answered, so "waiting for approval" is not visible; the
//! end of each reply is reported as "finished its turn".

use crate::util::{cap, one_line, MAX_TEXT};
use crate::Adapter;
use chrono::{Local, NaiveDateTime, TimeZone};
use fleetperch_core::{fnv64, now_ms, Batch, Event, EventKind, SessionPatch, Usage};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const ID: &str = "aider";
pub const HISTORY_FILE: &str = ".aider.chat.history.md";

const HEADER_PREFIX: &str = "# aider chat started at ";
/// A runaway block (corrupt file, a message without its closing line) is cut here.
const MAX_BLOCK_LINES: usize = 20_000;
/// A multi-line tool message longer than this is treated as having lost its last line.
const MAX_TOOL_LINES: usize = 200;
/// Pending SEARCH/REPLACE edits kept per reply, waiting for "Applied edit to …".
const MAX_PENDING_EDITS: usize = 50;

#[derive(Default)]
pub struct Aider;

impl Adapter for Aider {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Aider"
    }

    /// No central log folder: history files are found in project folders.
    fn log_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    fn project_log_names(&self) -> &'static [&'static str] {
        &[HISTORY_FILE]
    }

    fn is_log_file(&self, path: &Path) -> bool {
        path.file_name().is_some_and(|n| n == HISTORY_FILE)
    }

    fn parse_line(&self, path: &Path, line: &str, ctx: &mut Value) -> Batch {
        let mut st = State::load(ctx, path);
        let mut out = Out::default();
        st.line(path, line, &mut out);
        st.store(ctx);
        out.finish()
    }

    fn end_of_read(&self, path: &Path, ctx: &mut Value) -> Batch {
        let mut st = State::load(ctx, path);
        let mut out = Out::default();
        st.end_of_read(path, &mut out);
        st.store(ctx);
        out.finish()
    }

    fn initial_context(&self, since: Option<i64>) -> Value {
        json!({ "since": since })
    }

    /// Installed when `aider` is on the PATH or Aider's home folder exists.
    fn detect(&self) -> bool {
        let home = dirs::home_dir();
        if home
            .as_ref()
            .is_some_and(|h| h.join(".aider").is_dir() || h.join(".aider.conf.yml").is_file())
        {
            return true;
        }
        let names: &[&str] = if cfg!(windows) {
            &["aider.exe", "aider.cmd", "aider"]
        } else {
            &["aider"]
        };
        std::env::var_os("PATH").is_some_and(|p| {
            std::env::split_paths(&p).any(|dir| names.iter().any(|n| dir.join(n).is_file()))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum BlockKind {
    Prompt,
    Assistant,
    /// A multi-line tool message waiting for its last line.
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Block {
    kind: BlockKind,
    /// Line number of the first line: the event id.
    start: u64,
    lines: Vec<String>,
    bytes: usize,
    /// Inside a ``` fence (assistant only): prefixes mean nothing there.
    #[serde(default)]
    fence: bool,
}

impl Block {
    /// As JSON, moving the lines instead of copying them (`serde_json::to_value` would copy
    /// every string): the open block is stored after every line.
    fn into_value(self) -> Value {
        json!({
            "kind": self.kind,
            "start": self.start,
            "lines": Value::Array(self.lines.into_iter().map(Value::String).collect()),
            "bytes": self.bytes,
            "fence": self.fence,
        })
    }

    fn new(kind: BlockKind, start: u64) -> Self {
        Self {
            kind,
            start,
            lines: Vec::new(),
            bytes: 0,
            fence: false,
        }
    }

    fn push(&mut self, line: &str) {
        if self.kind == BlockKind::Assistant && line.trim_start().starts_with("```") {
            self.fence = !self.fence;
        }
        // Keep the persisted context bounded; the text is capped on output anyway.
        if self.bytes <= MAX_TEXT {
            self.bytes += line.len() + 1;
            self.lines.push(line.to_owned());
        }
    }
}

/// Per-file parser state, persisted by the tailer between reads (as JSON). Missing fields take
/// their defaults (the initial context only carries `since`).
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Lines seen so far (line numbers make the event ids).
    line: u64,
    /// Hash of the file's canonical path (part of the session id).
    file: Option<String>,
    /// Start of the latest run in the file when it was first read: that run (and any later
    /// one) is dated by the file's modification time, older ones by their header.
    latest_header: i64,
    sid: Option<String>,
    header_ts: i64,
    last_ts: i64,
    #[serde(default)]
    live: bool,
    #[serde(default)]
    titled: bool,
    block: Option<Block>,
    /// Line number of the last line of a prompt already emitted (continuations are dropped).
    #[serde(default)]
    prompt_emitted_at: u64,
    /// The model replied; tool lines now belong to the end of the turn.
    #[serde(default)]
    post_reply: bool,
    /// A "finished its turn" is due at the end of this read.
    #[serde(default)]
    idle_due: bool,
    /// SEARCH/REPLACE edits of the last reply, by path, for "Applied edit to <path>".
    #[serde(default)]
    edits: BTreeMap<String, Vec<(String, String)>>,
    /// Start of the import window when the file was first read: older runs are skipped
    /// (except the latest one, which may still be going).
    #[serde(default)]
    since: Option<i64>,
}

/// What one call produces: events plus session metadata changes for the current session.
#[derive(Default)]
struct Out {
    events: Vec<Event>,
    patches: Vec<SessionPatch>,
}

impl Out {
    fn finish(self) -> Batch {
        Batch {
            sessions: self.patches,
            events: self.events,
        }
    }
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid regex"))
}

/// Epoch ms of a header's local time stamp.
fn header_ts(line: &str) -> Option<(i64, String)> {
    let raw = line.strip_prefix(HEADER_PREFIX)?.trim();
    let naive = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S").ok()?;
    let ts = Local
        .from_local_datetime(&naive)
        .earliest()?
        .timestamp_millis();
    Some((ts, naive.format("%Y%m%d%H%M%S").to_string()))
}

fn mtime_ms(path: &Path) -> Option<i64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    let d = m.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

/// The start of the last run recorded in the file (0 when unreadable).
fn latest_header_in(path: &Path) -> i64 {
    let Ok(f) = std::fs::File::open(path) else {
        return 0;
    };
    std::io::BufReader::new(f)
        .split(b'\n')
        .map_while(Result::ok)
        .filter(|l| l.starts_with(HEADER_PREFIX.as_bytes()))
        .filter_map(|l| {
            std::str::from_utf8(&l)
                .ok()
                .and_then(|s| header_ts(s.trim_end()))
        })
        .map(|(ts, _)| ts)
        .max()
        .unwrap_or(0)
}

/// The branch checked out in `dir` (`.git/HEAD`), if it is a plain repository.
fn git_branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(dir.join(".git").join("HEAD")).ok()?;
    head.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_owned)
}

/// "2.3k" → 2300, "1.2M" → 1 200 000, "567" → 567.
fn parse_count(s: &str) -> i64 {
    let s = s.trim().replace(',', "");
    let (num, mult) = match s.chars().last() {
        Some('k' | 'K') => (&s[..s.len() - 1], 1_000.0),
        Some('m' | 'M') => (&s[..s.len() - 1], 1_000_000.0),
        _ => (s.as_str(), 1.0),
    };
    num.parse::<f64>()
        .map(|n| (n * mult).round() as i64)
        .unwrap_or(0)
}

/// `Tokens: 12k sent, 3.4k cache write, 1.2k cache hit, 567 received. Cost: $0.02 message,
/// $0.10 session.` Aider reports `sent` as the whole prompt, cached parts included.
fn parse_tokens(text: &str) -> Option<(Usage, Option<f64>, Option<f64>)> {
    static PAIR: OnceLock<Regex> = OnceLock::new();
    static COST: OnceLock<Regex> = OnceLock::new();
    let body = text.strip_prefix("Tokens:")?;
    let mut sent = 0;
    let mut u = Usage::default();
    for c in re(
        &PAIR,
        r"([\d.,]+[kKmM]?)\s+(sent|received|cache write|cache hit)",
    )
    .captures_iter(body)
    {
        let n = parse_count(&c[1]);
        match &c[2] {
            "sent" => sent = n,
            "received" => u.output = n,
            "cache write" => u.cache_write = n,
            _ => u.cache_read = n,
        }
    }
    u.input = (sent - u.cache_read - u.cache_write).max(0);
    let costs = re(&COST, r"\$([\d.]+)\s+message,\s*\$([\d.]+)\s+session").captures(body);
    let message = costs.as_ref().and_then(|c| c[1].parse().ok());
    let session = costs.as_ref().and_then(|c| c[2].parse().ok());
    Some((u, message, session))
}

/// SEARCH/REPLACE blocks of a reply (`path`, fence, `<<<<<<< SEARCH` … `=======` …
/// `>>>>>>> REPLACE`), by path. Other edit formats yield nothing.
fn search_replace_edits(text: &str) -> BTreeMap<String, Vec<(String, String)>> {
    let mut out: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut candidate: Option<String> = None;
    let mut lines = text.lines();
    let mut count = 0;
    while let Some(line) = lines.next() {
        let t = line.trim();
        if t.starts_with("<<<<<<< SEARCH") {
            let (mut old, mut new) = (Vec::new(), Vec::new());
            let mut in_new = false;
            for l in lines.by_ref() {
                let lt = l.trim();
                if lt.starts_with(">>>>>>> REPLACE") {
                    break;
                }
                if !in_new && lt == "=======" {
                    in_new = true;
                    continue;
                }
                if in_new {
                    new.push(l);
                } else {
                    old.push(l);
                }
            }
            if let Some(p) = &candidate {
                if count < MAX_PENDING_EDITS {
                    count += 1;
                    out.entry(p.clone())
                        .or_default()
                        .push((cap(&old.join("\n")), cap(&new.join("\n"))));
                }
            }
        } else if !t.is_empty() && !t.starts_with("```") {
            candidate = Some(t.trim_matches('`').to_owned());
        }
    }
    out
}

/// A reply's leading reasoning block, if any: (reasoning, the rest).
fn split_reasoning(text: &str) -> (Option<String>, String) {
    static OPEN: OnceLock<Regex> = OnceLock::new();
    let open = re(
        &OPEN,
        r"^\s*<(thinking-content-[0-9a-f]+|think|thinking|reasoning)>",
    );
    let Some(c) = open.captures(text) else {
        return (None, text.to_owned());
    };
    let tag = &c[1];
    let after = &text[c.get(0).map_or(0, |m| m.end())..];
    match after.find(&format!("</{tag}>")) {
        Some(end) => {
            let reasoning = after[..end].trim().to_owned();
            let rest = after[end + tag.len() + 3..].trim().to_owned();
            ((!reasoning.is_empty()).then_some(reasoning), rest)
        }
        None => (None, text.to_owned()),
    }
}

/// Aider's error messages share the `> ` prefix with ordinary output; recognize the common ones.
fn is_error(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "litellm.",
        "Error:",
        "Error ",
        "Unable to ",
        "Failed to ",
        "API Error",
    ];
    PREFIXES.iter().any(|p| text.starts_with(p))
        || text.contains("did not conform to the edit format")
}

impl State {
    fn load(ctx: &mut Value, path: &Path) -> Self {
        let mut st: State = serde_json::from_value(ctx.take()).unwrap_or_default();
        if st.file.is_none() {
            let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            st.file = Some(format!(
                "{:016x}",
                fnv64(canon.to_string_lossy().as_bytes())
            ));
            st.latest_header = latest_header_in(path);
        }
        st
    }

    fn store(mut self, ctx: &mut Value) {
        let block = self.block.take();
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let (Some(b), Some(o)) = (block, v.as_object_mut()) {
            o.insert("block".into(), b.into_value());
        }
        *ctx = v;
    }

    /// Time for the next event: monotonic within a run, never before its start.
    fn next_ts(&mut self, path: &Path) -> i64 {
        let base = if self.live {
            let seen = mtime_ms(path).unwrap_or(self.header_ts).min(now_ms());
            seen.max(self.last_ts)
        } else {
            // Older run: keep the order with millisecond steps from its start.
            self.last_ts + 1
        };
        self.last_ts = base.max(self.header_ts);
        self.last_ts
    }

    fn event(
        &mut self,
        path: &Path,
        id: String,
        kind: EventKind,
        summary: String,
        payload: Value,
        out: &mut Out,
    ) {
        let Some(sid) = self.sid.clone() else {
            return;
        };
        let ts = self.next_ts(path);
        out.events
            .push(Event::new(id, sid, ID, ts, kind, summary, payload));
    }

    fn id(&self, line: u64, suffix: &str) -> String {
        format!(
            "ad:{}:{line}{suffix}",
            self.sid.as_deref().unwrap_or_default()
        )
    }

    fn patch(&self, out: &mut Out) -> Option<usize> {
        let sid = self.sid.as_ref()?;
        if let Some(i) = out.patches.iter().position(|p| &p.id == sid) {
            return Some(i);
        }
        let mut p = SessionPatch::new(sid, ID);
        p.ts = Some(self.last_ts.max(self.header_ts));
        out.patches.push(p);
        Some(out.patches.len() - 1)
    }

    fn line(&mut self, path: &Path, raw: &str, out: &mut Out) {
        self.line += 1;
        let n = self.line;
        let line = raw.trim_end_matches(['\r', '\n']);

        if let Some((ts, stamp)) = header_ts(line.trim_end()) {
            self.flush(path, out);
            self.start_session(path, n, ts, &stamp, out);
            return;
        }
        if self.sid.is_none() {
            return; // before any run header: nothing to attribute it to
        }
        let hard_break = line.ends_with("  ");
        let is_prompt = line.starts_with("#### ") || line == "####";
        let is_tool = line.starts_with("> ") || line == ">";

        // The rest of a multi-line tool message.
        if matches!(&self.block, Some(b) if b.kind == BlockKind::Tool) {
            let ends_here = hard_break && !is_prompt && !is_tool;
            if ends_here || !(is_prompt || is_tool) {
                let full = self.block.as_mut().is_some_and(|b| {
                    b.push(line);
                    b.lines.len() >= MAX_TOOL_LINES
                });
                if ends_here || full {
                    self.flush(path, out);
                }
                return;
            }
            self.flush(path, out);
        }

        let in_reply = self
            .block
            .as_ref()
            .is_some_and(|b| b.kind == BlockKind::Assistant);
        let in_fence = self.block.as_ref().is_some_and(|b| b.fence);
        if in_reply && in_fence {
            self.append(line);
            return;
        }

        if is_prompt && (!in_reply || hard_break) {
            if self.prompt_emitted_at + 1 == n {
                // The rest of a prompt already emitted at the end of the last read.
                self.prompt_emitted_at = n;
                return;
            }
            if !matches!(&self.block, Some(b) if b.kind == BlockKind::Prompt) {
                self.flush(path, out);
                self.block = Some(Block::new(BlockKind::Prompt, n));
            }
            self.append(line);
            return;
        }
        // The usage report follows the reply directly and may wrap (no hard break on its first
        // line), so it is recognized by its text.
        if is_tool && (!in_reply || hard_break || line.starts_with("> Tokens: ")) {
            self.flush(path, out);
            if hard_break {
                self.tool_message(path, n, line, out);
            } else {
                let mut b = Block::new(BlockKind::Tool, n);
                b.push(line);
                self.block = Some(b);
            }
            return;
        }
        if line.trim().is_empty() {
            match self.block.as_ref().map(|b| b.kind) {
                Some(BlockKind::Prompt) => self.flush(path, out),
                Some(BlockKind::Assistant) => self.append(line),
                _ => {}
            }
            return;
        }
        if !in_reply {
            self.flush(path, out);
            self.block = Some(Block::new(BlockKind::Assistant, n));
            self.post_reply = false;
            self.idle_due = false;
        }
        self.append(line);
    }

    fn append(&mut self, line: &str) {
        if let Some(b) = self.block.as_mut() {
            b.push(line);
            if b.lines.len() >= MAX_BLOCK_LINES {
                b.fence = false;
            }
        }
    }

    fn start_session(&mut self, path: &Path, n: u64, ts: i64, stamp: &str, out: &mut Out) {
        if self.sid.is_some() {
            let end = self.id(0, ":end");
            self.event(
                path,
                end,
                EventKind::SessionEnd,
                "Session ended".into(),
                json!({}),
                out,
            );
        }
        if self.since.is_some_and(|s| ts < s) && ts < self.latest_header {
            // Before the import window: nothing of this run is recorded (lines are still
            // counted, so later ids don't change).
            self.sid = None;
            self.block = None;
            return;
        }
        let file = self.file.clone().unwrap_or_default();
        self.sid = Some(format!("aider-{file}-{stamp}"));
        self.header_ts = ts;
        self.last_ts = ts;
        self.live = ts >= self.latest_header;
        self.titled = false;
        self.post_reply = false;
        self.idle_due = false;
        self.prompt_emitted_at = 0;
        self.edits.clear();
        let dir = path.parent().map(Path::to_path_buf);
        if let Some(i) = self.patch(out) {
            let p = &mut out.patches[i];
            p.ts = Some(ts);
            p.cwd = dir.as_ref().map(|d| d.to_string_lossy().into_owned());
            p.git_branch = dir.as_deref().and_then(git_branch);
            p.source_path = Some(path.to_string_lossy().into_owned());
        }
        let id = self.id(n, "");
        // The run's start is its header time, also for a live run.
        let sid = self.sid.clone().unwrap_or_default();
        out.events.push(Event::new(
            id,
            sid,
            ID,
            ts,
            EventKind::SessionStart,
            "Aider started",
            json!({}),
        ));
    }

    fn flush(&mut self, path: &Path, out: &mut Out) {
        let Some(b) = self.block.take() else {
            return;
        };
        match b.kind {
            BlockKind::Prompt => self.prompt(path, &b, out),
            BlockKind::Assistant => self.reply(path, &b, out),
            BlockKind::Tool => {
                let text = b.lines.join("\n");
                self.tool_message(path, b.start, &text, out);
            }
        }
    }

    fn prompt(&mut self, path: &Path, b: &Block, out: &mut Out) {
        self.prompt_emitted_at = b.start + b.lines.len() as u64 - 1;
        self.post_reply = false;
        self.idle_due = false;
        self.edits.clear();
        let text = b
            .lines
            .iter()
            .map(|l| {
                l.strip_prefix("####")
                    .unwrap_or(l)
                    .trim_start_matches(' ')
                    .trim_end()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let text = text.trim();
        if text.is_empty() || text == "<blank>" {
            return;
        }
        let id = self.id(b.start, "");
        let (word, rest) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(w, r)| (w, r.trim()));
        if let Some(cmd) = text.strip_prefix('!') {
            let cmd = cmd.trim();
            return self.event(
                path,
                id,
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({ "tool": "run", "command": cmd, "by_user": true }),
                out,
            );
        }
        match word {
            "/run" | "/test" if !rest.is_empty() => self.event(
                path,
                id,
                EventKind::CommandExec,
                one_line(rest, 200),
                json!({ "tool": &word[1..], "command": rest, "by_user": true }),
                out,
            ),
            "/ask" | "/code" | "/architect" | "/context" if !rest.is_empty() => {
                self.user_prompt(path, id, rest, Some(&word[1..]), out)
            }
            w if w.starts_with('/') => self.event(
                path,
                id,
                EventKind::ToolCall,
                one_line(text, 200),
                json!({ "tool": w, "input": { "args": rest } }),
                out,
            ),
            _ => self.user_prompt(path, id, text, None, out),
        }
    }

    fn user_prompt(
        &mut self,
        path: &Path,
        id: String,
        text: &str,
        mode: Option<&str>,
        out: &mut Out,
    ) {
        if !self.titled {
            self.titled = true;
            if let Some(i) = self.patch(out) {
                out.patches[i].title = Some(one_line(text, 120));
            }
        }
        self.event(
            path,
            id,
            EventKind::Prompt,
            one_line(text, 200),
            json!({ "text": cap(text), "mode": mode }),
            out,
        );
    }

    fn reply(&mut self, path: &Path, b: &Block, out: &mut Out) {
        let mut text = b.lines.join("\n");
        if b.bytes > MAX_TEXT {
            text.push_str("\n… [truncated]");
        }
        let (reasoning, answer) = split_reasoning(text.trim());
        if let Some(r) = reasoning {
            let id = self.id(b.start, ":think");
            self.event(
                path,
                id,
                EventKind::Thinking,
                one_line(&r, 200),
                json!({ "text": cap(&r) }),
                out,
            );
        }
        if answer.is_empty() {
            return;
        }
        self.edits = search_replace_edits(&answer);
        let id = self.id(b.start, "");
        self.event(
            path,
            id,
            EventKind::AssistantMessage,
            one_line(&answer, 200),
            json!({ "text": cap(&answer) }),
            out,
        );
    }

    fn tool_message(&mut self, path: &Path, n: u64, raw: &str, out: &mut Out) {
        static VERSION: OnceLock<Regex> = OnceLock::new();
        static MODEL: OnceLock<Regex> = OnceLock::new();
        static COMMIT: OnceLock<Regex> = OnceLock::new();
        let text = raw.strip_prefix('>').unwrap_or(raw).trim();
        // Everything after the model's reply (usage, edits, commits, commands it suggested)
        // is the end of the turn; "finished" is reported once the writes stop.
        if self.post_reply {
            self.idle_due = true;
        }
        if let Some(c) = re(&VERSION, r"^Aider v(\S+)").captures(text) {
            if let Some(i) = self.patch(out) {
                out.patches[i].agent_version = Some(c[1].to_owned());
            }
            return;
        }
        if let Some(c) = re(&MODEL, r"^(?:Main model|Model): (\S+)").captures(text) {
            if let Some(i) = self.patch(out) {
                out.patches[i].model = Some(c[1].to_owned());
            }
            return;
        }
        if let Some((usage, message, session)) = parse_tokens(text) {
            self.post_reply = true;
            self.idle_due = true;
            let mut p = serde_json::to_value(usage).unwrap_or(Value::Null);
            p["cost_usd"] = json!(message);
            p["session_cost_usd"] = json!(session);
            let id = self.id(n, ":usage");
            return self.event(path, id, EventKind::Usage, String::new(), p, out);
        }
        let id = self.id(n, "");
        if let Some(rel) = text.strip_prefix("Applied edit to ") {
            let rel = rel.trim();
            let abs = path
                .parent()
                .map(|d| d.join(rel).to_string_lossy().into_owned())
                .unwrap_or_else(|| rel.to_owned());
            let edits: Vec<Value> = self
                .edits
                .remove(rel)
                .unwrap_or_default()
                .into_iter()
                .map(|(o, n)| json!({ "old_string": o, "new_string": n }))
                .collect();
            return self.event(
                path,
                id,
                EventKind::FileEdit,
                format!("Edit {rel}"),
                json!({ "tool": "edit", "path": abs, "relative_path": rel, "edits": edits }),
                out,
            );
        }
        if let Some(c) = re(&COMMIT, r"^Commit ([0-9a-f]{7,40}) (.*)$").captures(text) {
            return self.event(
                path,
                id,
                EventKind::ToolCall,
                format!("Commit {}: {}", &c[1], one_line(&c[2], 160)),
                json!({ "tool": "git commit", "input": { "hash": &c[1], "message": &c[2] } }),
                out,
            );
        }
        if let Some(cmd) = text.strip_prefix("Running ") {
            let cmd = cmd.trim();
            return self.event(
                path,
                id,
                EventKind::CommandExec,
                one_line(cmd, 200),
                json!({ "tool": "run", "command": cmd, "by_user": false }),
                out,
            );
        }
        if is_error(text) {
            self.event(
                path,
                id,
                EventKind::Error,
                one_line(text, 200),
                json!({ "text": cap(text) }),
                out,
            );
        }
    }

    /// The tailer finished one read. Aider writes each prompt in one go, so a prompt seen now is
    /// complete; and if the turn's tail has been written, the turn is over.
    fn end_of_read(&mut self, path: &Path, out: &mut Out) {
        if matches!(&self.block, Some(b) if b.kind == BlockKind::Prompt) {
            self.flush(path, out);
        }
        if self.idle_due && self.block.is_none() {
            self.idle_due = false;
            let id = self.id(self.line, ":idle");
            self.event(
                path,
                id,
                EventKind::Idle,
                "Finished its turn".into(),
                json!({}),
                out,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_costs() {
        assert_eq!(parse_count("2.3k"), 2300);
        assert_eq!(parse_count("12k"), 12_000);
        assert_eq!(parse_count("1.5M"), 1_500_000);
        assert_eq!(parse_count("567"), 567);
        assert_eq!(parse_count("x"), 0);
        let (u, m, s) = parse_tokens(
            "Tokens: 12k sent, 3.4k cache write, 1.2k cache hit, 567 received.\nCost: $0.02 message, $0.10 session.",
        )
        .unwrap();
        assert_eq!(
            (u.input, u.cache_write, u.cache_read, u.output),
            (7400, 3400, 1200, 567)
        );
        assert_eq!((m, s), (Some(0.02), Some(0.10)));
        let (u, m, _) = parse_tokens("Tokens: 900 sent, 40 received.").unwrap();
        assert_eq!((u.input, u.output, m), (900, 40, None));
        assert!(parse_tokens("Token stuff").is_none());
    }

    #[test]
    fn reasoning_is_split_off() {
        let (r, rest) = split_reasoning("<think>\nhmm\n</think>\n\nAnswer.");
        assert_eq!(r.as_deref(), Some("hmm"));
        assert_eq!(rest, "Answer.");
        let (r, rest) = split_reasoning("<think>never closed");
        assert_eq!(r, None);
        assert_eq!(rest, "<think>never closed");
        assert_eq!(split_reasoning("plain").0, None);
    }

    #[test]
    fn search_replace_blocks_by_path() {
        let text = "Change it:\n\nsrc/a.py\n```python\n<<<<<<< SEARCH\nold\n=======\nnew\n>>>>>>> REPLACE\n```\n";
        let e = search_replace_edits(text);
        assert_eq!(e["src/a.py"], vec![("old".to_owned(), "new".to_owned())]);
        assert!(search_replace_edits("<<<<<<< SEARCH\nunterminated").is_empty());
    }

    #[test]
    fn header_time_is_local() {
        let (ts, stamp) = header_ts("# aider chat started at 2026-12-10 09:30:00").unwrap();
        assert_eq!(stamp, "20261210093000");
        assert!(ts > 1_700_000_000_000);
        assert!(header_ts("# aider chat started at soon").is_none());
    }

    #[test]
    fn stored_block_round_trips() {
        let mut b = Block::new(BlockKind::Assistant, 7);
        b.push("```rust");
        b.push("let x = 1;");
        let st = State {
            block: Some(b),
            line: 9,
            ..State::default()
        };
        let mut ctx = Value::Null;
        st.store(&mut ctx);
        let back: State = serde_json::from_value(ctx).unwrap();
        let b = back.block.unwrap();
        assert_eq!(b.kind, BlockKind::Assistant);
        assert_eq!((b.start, b.fence, b.lines.len()), (7, true, 2));
        assert_eq!(b.bytes, "```rust".len() + "let x = 1;".len() + 2);
        assert_eq!(back.line, 9);
    }

    #[test]
    fn runs_before_the_import_window_are_skipped_on_first_read() {
        let dir = std::env::temp_dir().join(format!("fp-aider-window-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(HISTORY_FILE);
        let text = "# aider chat started at 2020-01-01 10:00:00\n\n#### old prompt  \n\nold reply\n\n# aider chat started at 2026-12-10 09:30:00\n\n#### new prompt  \n\nnew reply\n";
        std::fs::write(&path, text).unwrap();
        let since = header_ts("# aider chat started at 2026-01-01 00:00:00")
            .unwrap()
            .0;
        let a = Aider;
        let mut ctx = a.initial_context(Some(since));
        let mut events = Vec::new();
        for l in text.lines() {
            events.extend(a.parse_line(&path, l, &mut ctx).events);
        }
        events.extend(a.end_of_read(&path, &mut ctx).events);
        let ids: Vec<_> = events
            .iter()
            .map(|e| (e.session_id.clone(), e.summary.clone()))
            .collect();
        assert!(
            events
                .iter()
                .all(|e| e.session_id.ends_with("20261210093000")),
            "{ids:?}"
        );
        assert!(events.iter().any(|e| e.summary == "new prompt"));
        assert!(!events.iter().any(|e| e.summary.contains("old")));
        // Without a window, both runs are read.
        let mut ctx = a.initial_context(None);
        let mut sessions = std::collections::BTreeSet::new();
        for l in text.lines() {
            for e in a.parse_line(&path, l, &mut ctx).events {
                sessions.insert(e.session_id);
            }
        }
        assert_eq!(sessions.len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn garbage_never_panics() {
        let a = Aider;
        let path = Path::new("/nonexistent/.aider.chat.history.md");
        let mut ctx = json!("not an object");
        for l in [
            "",
            "#### ",
            "> ",
            ">",
            "```",
            "# aider chat started at 2026-12-10 09:30:00",
            "> Tokens: k sent, M received.",
            "> Applied edit to   ",
            "<<<<<<< SEARCH",
            "\u{0}\u{7f}",
            "#### <blank>  ",
        ] {
            let _ = a.parse_line(path, l, &mut ctx);
            let _ = a.end_of_read(path, &mut ctx);
        }
    }
}
