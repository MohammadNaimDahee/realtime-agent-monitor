//! `fleetperch export` and `GET /api/sessions/{id}/export`: one session as Markdown or JSON.
//!
//! Events are read from the store, where secrets were already masked on the way in. Agent
//! content is untrusted: control characters and terminal escape codes are stripped, and code
//! fences are always longer than any backtick run inside them, so content can't break out of
//! its block.

use crate::paths;
use anyhow::{bail, Context, Result};
use fleetperch_core::store::{EventFilter, Store};
use fleetperch_core::{brand, Event, EventKind, Session};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;

/// Export format, shared by the CLI flag and the API's `?format=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    /// A readable Markdown timeline.
    #[value(alias = "markdown")]
    #[serde(alias = "markdown")]
    Md,
    /// The session and its events as JSON.
    Json,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Md => "md",
            Self::Json => "json",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Md => "text/markdown; charset=utf-8",
            Self::Json => "application/json",
        }
    }
}

#[derive(Debug, clap::Args)]
pub struct ExportArgs {
    /// Session ID (or a unique prefix of one).
    session: String,
    /// Output format (default: from the -o file's extension, else md).
    #[arg(long, value_enum)]
    format: Option<Format>,
    /// Write to this file instead of standard output.
    #[arg(long, short = 'o')]
    output: Option<PathBuf>,
}

/// Version of the JSON export layout. Bump when fields are renamed or removed.
const JSON_EXPORT_VERSION: u32 = 1;
/// Long tool output and diffs are cut to keep the Markdown readable (JSON keeps everything).
const MAX_BLOCK_CHARS: usize = 4_000;
const MAX_RESULT_CHARS: usize = 1_500;
const MAX_THINKING_CHARS: usize = 2_000;

/// A session and all its timeline events (token accounting excluded), oldest first.
pub fn load(store: &Store, id: &str) -> Result<Option<(Session, Vec<Event>)>> {
    let Some(session) = store.session(id)? else {
        return Ok(None);
    };
    let events = store.events_filtered(&EventFilter {
        session_id: id,
        limit: i64::MAX,
        ..Default::default()
    })?;
    Ok(Some((session, events)))
}

pub fn render(format: Format, session: &Session, events: &[Event]) -> Result<String> {
    match format {
        Format::Md => Ok(markdown(session, events)),
        Format::Json => json(session, events),
    }
}

/// `fleetperch-<session id>.<ext>`, with anything unusual in the ID replaced.
pub fn file_name(session_id: &str, format: Format) -> String {
    let id: String = session_id
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{}-{id}.{}", brand::BIN, format.extension())
}

pub fn json(session: &Session, events: &[Event]) -> Result<String> {
    let doc = json!({
        "exported_by": format!("{} {}", brand::NAME, env!("CARGO_PKG_VERSION")),
        "export_version": JSON_EXPORT_VERSION,
        "session": session,
        "events": events,
    });
    let mut s = serde_json::to_string_pretty(&doc)?;
    s.push('\n');
    Ok(s)
}

pub fn markdown(session: &Session, events: &[Event]) -> String {
    let mut out = String::new();
    let title = session
        .title
        .as_deref()
        .map(|t| one_line(&clean(t)))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| format!("Session {}", session.id));
    // `#` + escaped title: a title can't start a new block or inject a link.
    let _ = writeln!(out, "# {}\n", escape_inline(&title));

    let agent = agent_name(&session.agent);
    let mut meta: Vec<(&str, String)> = vec![(
        "Agent",
        match &session.agent_version {
            Some(v) => format!("{agent} {}", escape_inline(&clean(v))),
            None => agent,
        },
    )];
    if let Some(m) = &session.model {
        meta.push(("Model", escape_inline(&clean(m))));
    }
    if let Some(cwd) = &session.cwd {
        meta.push(("Project", code_span(cwd)));
    }
    if let Some(b) = &session.git_branch {
        meta.push(("Branch", code_span(b)));
    }
    meta.push(("Started", datetime(session.started_at)));
    meta.push(("Last activity", datetime(session.last_event_at)));
    meta.push(("Status", session.status.as_str().to_owned()));
    meta.push((
        "Tokens",
        format!(
            "{} in · {} out · {} cache read · {} cache write",
            session.tokens_in, session.tokens_out, session.cache_read, session.cache_write
        ),
    ));
    meta.push(("Session ID", code_span(&session.id)));
    for (k, v) in meta {
        let _ = writeln!(out, "- **{k}:** {v}");
    }
    let _ = writeln!(
        out,
        "\n_Exported by {} {}. Secrets were masked before they were stored._\n",
        brand::NAME,
        env!("CARGO_PKG_VERSION")
    );

    out.push_str("## Timeline\n");
    if events.is_empty() {
        out.push_str("\nNo events recorded.\n");
        return out;
    }
    let mut day = String::new();
    for e in events {
        let d = date(e.ts);
        if d != day {
            let _ = writeln!(out, "\n**{d}**");
            day = d;
        }
        out.push('\n');
        event_md(&mut out, e);
    }
    out
}

fn event_md(out: &mut String, e: &Event) {
    let t = time(e.ts);
    let p = &e.payload;
    let text = |key: &str| str_field(p, key).map(clean).unwrap_or_default();
    match e.kind {
        EventKind::Prompt => {
            let _ = writeln!(out, "### {t} · You\n");
            prose(out, &text("text"), &e.summary);
        }
        EventKind::AssistantMessage => {
            let who = if p.get("handback").and_then(Value::as_bool) == Some(true) {
                "Subagent report"
            } else {
                "Assistant"
            };
            let _ = writeln!(out, "### {t} · {who}\n");
            prose(out, &text("text"), &e.summary);
        }
        EventKind::Thinking => {
            let _ = writeln!(out, "### {t} · Thinking\n");
            let body = text("text");
            let body = if body.trim().is_empty() {
                clean(&e.summary)
            } else {
                body
            };
            for line in clip(&body, MAX_THINKING_CHARS).lines() {
                let _ = writeln!(out, "> {}", line);
            }
        }
        EventKind::CommandExec => {
            let _ = write!(out, "### {t} · Command");
            if let Some(code) = p.get("exit_code").and_then(Value::as_i64) {
                let _ = write!(out, " (exit {code})");
            }
            out.push_str("\n\n");
            let cmd = text("command");
            let cmd = if cmd.is_empty() {
                clean(&e.summary)
            } else {
                cmd
            };
            fenced(out, "sh", &clip(&cmd, MAX_BLOCK_CHARS));
            let output = text("output");
            if !output.trim().is_empty() {
                out.push_str("Output:\n\n");
                fenced(out, "text", &clip(&output, MAX_RESULT_CHARS));
            }
        }
        EventKind::FileEdit => file_edit_md(out, &t, e),
        EventKind::ToolCall | EventKind::McpCall => {
            let tool = str_field(p, "tool").unwrap_or("tool");
            let label = match str_field(p, "server") {
                Some(server) => format!("{server} / {tool}"),
                None => tool.to_owned(),
            };
            let _ = writeln!(out, "### {t} · Tool: {}\n", code_span(&label));
            match p.get("input") {
                Some(input) if !input.is_null() => {
                    let pretty = serde_json::to_string_pretty(input).unwrap_or_default();
                    fenced(out, "json", &clip(&clean(&pretty), MAX_BLOCK_CHARS));
                }
                _ => {
                    let _ = writeln!(out, "{}", escape_inline(&clean(&e.summary)));
                }
            }
        }
        EventKind::ToolResult => {
            let failed = p.get("is_error").and_then(Value::as_bool) == Some(true);
            let _ = writeln!(
                out,
                "{t} · **{}**\n",
                if failed { "Tool error" } else { "Tool result" }
            );
            let output = text("output");
            let output = if output.trim().is_empty() {
                clean(&e.summary)
            } else {
                output
            };
            fenced(out, "text", &clip(&output, MAX_RESULT_CHARS));
        }
        EventKind::Error => {
            let _ = writeln!(out, "### {t} · Error\n");
            let msg = [text("text"), text("message")]
                .into_iter()
                .find(|s| !s.trim().is_empty())
                .unwrap_or_else(|| clean(&e.summary));
            fenced(out, "text", &clip(&msg, MAX_BLOCK_CHARS));
        }
        EventKind::PermissionRequest => {
            let _ = writeln!(
                out,
                "### {t} · Waiting for approval\n\n{}",
                escape_inline(&one_line(&clean(&e.summary)))
            );
        }
        // Low-signal lifecycle events: one italic line each.
        EventKind::SessionStart
        | EventKind::SessionEnd
        | EventKind::Idle
        | EventKind::SubagentStart
        | EventKind::SubagentStop
        | EventKind::Usage => {
            let label = match e.kind {
                EventKind::SessionStart => "Session started",
                EventKind::SessionEnd => "Session ended",
                EventKind::Idle => "Finished its turn",
                EventKind::SubagentStart => "Subagent started",
                EventKind::SubagentStop => "Subagent finished",
                _ => "Usage",
            };
            let summary = one_line(&clean(&e.summary));
            if summary.is_empty() || summary == label {
                let _ = writeln!(out, "{t} · _{label}_");
            } else {
                let _ = writeln!(out, "{t} · _{label}:_ {}", escape_inline(&summary));
            }
        }
    }
}

fn file_edit_md(out: &mut String, t: &str, e: &Event) {
    let p = &e.payload;
    // Codex: `files: [{path, change, diff, content}]`.
    if let Some(files) = p.get("files").and_then(Value::as_array) {
        let _ = writeln!(out, "### {t} · Edited {} file(s)\n", files.len());
        for f in files {
            let path = str_field(f, "path").unwrap_or("?");
            let change = str_field(f, "change").unwrap_or("update");
            let _ = writeln!(out, "{} ({})\n", code_span(path), escape_inline(change));
            if let Some(diff) = str_field(f, "diff").or_else(|| str_field(f, "content")) {
                fenced(out, "diff", &clip(&clean(diff), MAX_BLOCK_CHARS));
            }
        }
        return;
    }
    // Claude Code: `path` + `edits: [{old_string, new_string}]`.
    let path = str_field(p, "path").unwrap_or("");
    let verb = if p.get("create").and_then(Value::as_bool) == Some(true) {
        "Wrote"
    } else {
        "Edited"
    };
    if path.is_empty() {
        let _ = writeln!(out, "### {t} · {verb} a file\n");
    } else {
        let _ = writeln!(out, "### {t} · {verb} {}\n", code_span(path));
    }
    let mut diff = String::new();
    for edit in p
        .get("edits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        for line in str_field(edit, "old_string").unwrap_or("").lines() {
            let _ = writeln!(diff, "-{line}");
        }
        for line in str_field(edit, "new_string").unwrap_or("").lines() {
            let _ = writeln!(diff, "+{line}");
        }
    }
    if diff.is_empty() {
        let _ = writeln!(out, "{}", escape_inline(&one_line(&clean(&e.summary))));
    } else {
        fenced(out, "diff", &clip(&clean(&diff), MAX_BLOCK_CHARS));
    }
}

/// Prompts and assistant messages are Markdown already: keep them as written.
fn prose(out: &mut String, text: &str, fallback: &str) {
    let body = if text.trim().is_empty() {
        clean(fallback)
    } else {
        text.to_owned()
    };
    out.push_str(body.trim_end());
    out.push('\n');
}

fn str_field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn agent_name(id: &str) -> String {
    fleetperch_adapters::all()
        .iter()
        .find(|a| a.id() == id)
        .map(|a| a.display_name().to_owned())
        .unwrap_or_else(|| escape_inline(&clean(id)))
}

fn datetime(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "--:--:--".into())
}

/// Remove terminal escape sequences (CSI, OSC) and control characters other than newline and
/// tab, so exported text can't rewrite a terminal or hide content.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.peek() {
                // CSI: ESC [ params… final byte in @..~
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC: ESC ] … terminated by BEL or ESC \
                Some(']') => {
                    chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            if chars.peek() == Some(&'\\') {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                // Two-character escapes (ESC c, ESC =, …).
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                }
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// At most `max` characters, with a note saying how much was left out.
fn clip(s: &str, max: usize) -> String {
    let total = s.chars().count();
    if total <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max).collect();
    let _ = write!(out, "\n… ({} more characters)", total - max);
    out
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Escape characters that would start Markdown or HTML syntax inside a line of text.
fn escape_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in one_line(s).chars() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '!' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

fn longest_backtick_run(s: &str) -> usize {
    let (mut best, mut cur) = (0, 0);
    for c in s.chars() {
        if c == '`' {
            cur += 1;
            best = best.max(cur);
        } else {
            cur = 0;
        }
    }
    best
}

/// Inline code that survives backticks in the content.
fn code_span(s: &str) -> String {
    let s = one_line(&clean(s));
    let ticks = "`".repeat(longest_backtick_run(&s) + 1);
    if s.starts_with('`') || s.ends_with('`') {
        format!("{ticks} {s} {ticks}")
    } else {
        format!("{ticks}{s}{ticks}")
    }
}

/// A fenced code block whose fence is longer than any backtick run in `body`.
fn fenced(out: &mut String, lang: &str, body: &str) {
    let fence = "`".repeat((longest_backtick_run(body) + 1).max(3));
    let _ = writeln!(
        out,
        "{fence}{lang}\n{}\n{fence}",
        body.trim_end_matches('\n')
    );
}

pub fn run(data_dir: Option<&PathBuf>, args: ExportArgs) -> Result<()> {
    let format = args.format.unwrap_or_else(|| {
        match args
            .output
            .as_ref()
            .and_then(|o| o.extension())
            .and_then(|e| e.to_str())
        {
            Some(e) if e.eq_ignore_ascii_case("json") => Format::Json,
            _ => Format::Md,
        }
    });
    let dir = paths::data_dir(data_dir)?;
    let db = dir.join("fleetperch.db");
    if !db.exists() {
        bail!(
            "no {} database at {}. Start {} first with `{} start`.",
            brand::NAME,
            db.display(),
            brand::NAME,
            brand::BIN
        );
    }
    let store = Store::open(&db)?;
    let id = resolve_id(&store, &args.session)?;
    let (session, events) = load(&store, &id)?.with_context(|| format!("no session {id}"))?;
    let text = render(format, &session, &events)?;
    match args.output {
        Some(path) => {
            write_private(&path, text.as_bytes())
                .with_context(|| format!("writing {}", path.display()))?;
            eprintln!(
                "Exported {} events of session {} to {}",
                events.len(),
                session.id,
                path.display()
            );
        }
        None => {
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(text.as_bytes())?;
            stdout.flush()?;
        }
    }
    Ok(())
}

/// The exact session ID, or the only recent session whose ID starts with `given`.
fn resolve_id(store: &Store, given: &str) -> Result<String> {
    let given = given.trim();
    if given.is_empty() {
        bail!(
            "give a session ID (see the dashboard or `{} status`)",
            brand::BIN
        );
    }
    if store.session(given)?.is_some() {
        return Ok(given.to_owned());
    }
    let matches: Vec<String> = store
        .sessions(10_000)?
        .into_iter()
        .map(|s| s.id)
        .filter(|id| id.starts_with(given))
        .collect();
    match matches.as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!("no session with ID {given}"),
        many => bail!(
            "{} sessions start with {given}; give more of the ID",
            many.len()
        ),
    }
}

/// Exports hold prompts and code, so the file is readable only by the user on Unix.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_core::SessionStatus;

    fn session() -> Session {
        Session {
            id: "abc-123".into(),
            agent: "claude-code".into(),
            agent_version: Some("2.1.0".into()),
            model: Some("claude-opus".into()),
            cwd: Some("/home/dev/proj".into()),
            git_branch: Some("main".into()),
            title: Some("Fix the *login* bug".into()),
            source_path: None,
            status: SessionStatus::Ended,
            started_at: 1_765_440_000_000,
            last_event_at: 1_765_440_060_000,
            event_count: 5,
            tokens_in: 100,
            tokens_out: 50,
            cache_read: 0,
            cache_write: 0,
            context_tokens: 0,
            open_attention: 0,
        }
    }

    fn ev(n: i64, kind: EventKind, summary: &str, payload: Value) -> Event {
        Event::new(
            format!("e{n}"),
            "abc-123",
            "claude-code",
            1_765_440_000_000 + n * 1000,
            kind,
            summary,
            payload,
        )
    }

    #[test]
    fn markdown_timeline() {
        let events = vec![
            ev(
                1,
                EventKind::Prompt,
                "fix it",
                json!({ "text": "Please fix the login bug." }),
            ),
            ev(
                2,
                EventKind::CommandExec,
                "ls",
                json!({ "command": "ls -la", "exit_code": 0, "output": "\u{1b}[31mred\u{1b}[0m file" }),
            ),
            ev(
                3,
                EventKind::FileEdit,
                "Edit src/a.rs",
                json!({ "tool": "Edit", "path": "src/a.rs", "edits": [{ "old_string": "let a = 1;", "new_string": "let a = 2;" }] }),
            ),
            ev(
                4,
                EventKind::ToolCall,
                "Read",
                json!({ "tool": "Read", "input": { "file_path": "x" } }),
            ),
            ev(5, EventKind::Error, "boom", json!({ "text": "API error" })),
            ev(
                6,
                EventKind::AssistantMessage,
                "done",
                json!({ "text": "Fixed it." }),
            ),
            ev(7, EventKind::Idle, "Finished its turn", json!({})),
        ];
        let md = markdown(&session(), &events);
        let expected = "\
# Fix the \\*login\\* bug

- **Agent:** Claude Code 2.1.0
- **Model:** claude-opus
- **Project:** `/home/dev/proj`
- **Branch:** `main`
- **Started:** 2025-12-11 08:00:00 UTC
- **Last activity:** 2025-12-11 08:01:00 UTC
- **Status:** ended
- **Tokens:** 100 in · 50 out · 0 cache read · 0 cache write
- **Session ID:** `abc-123`
";
        assert!(md.starts_with(expected), "{md}");
        for part in [
            "**2025-12-11**",
            "### 08:00:01 · You\n\nPlease fix the login bug.\n",
            "### 08:00:02 · Command (exit 0)\n\n```sh\nls -la\n```\nOutput:\n\n```text\nred file\n```",
            "### 08:00:03 · Edited `src/a.rs`\n\n```diff\n-let a = 1;\n+let a = 2;\n```",
            "### 08:00:04 · Tool: `Read`\n\n```json\n{\n  \"file_path\": \"x\"\n}\n```",
            "### 08:00:05 · Error\n\n```text\nAPI error\n```",
            "### 08:00:06 · Assistant\n\nFixed it.\n",
            "08:00:07 · _Finished its turn_",
        ] {
            assert!(md.contains(part), "missing {part:?} in:\n{md}");
        }
        assert!(!md.contains('\u{1b}'));
    }

    #[test]
    fn content_cannot_escape_its_code_block() {
        let events = vec![ev(
            1,
            EventKind::CommandExec,
            "x",
            json!({ "command": "echo ```\n# not a heading" }),
        )];
        let md = markdown(&session(), &events);
        assert!(
            md.contains("````sh\necho ```\n# not a heading\n````"),
            "{md}"
        );
    }

    #[test]
    fn codex_file_changes_and_long_output() {
        let long = "x".repeat(MAX_RESULT_CHARS + 10);
        let events = vec![
            ev(
                1,
                EventKind::FileEdit,
                "Edit a",
                json!({ "path": "a", "files": [{ "path": "a", "change": "update", "diff": "@@\n-a\n+b" }] }),
            ),
            ev(
                2,
                EventKind::ToolResult,
                "out",
                json!({ "output": long, "is_error": true }),
            ),
        ];
        let md = markdown(&session(), &events);
        assert!(
            md.contains(
                "### 08:00:01 · Edited 1 file(s)\n\n`a` (update)\n\n```diff\n@@\n-a\n+b\n```"
            ),
            "{md}"
        );
        assert!(md.contains("**Tool error**"));
        assert!(md.contains("… (10 more characters)"));
    }

    #[test]
    fn json_export_round_trips() {
        let events = vec![ev(1, EventKind::Prompt, "hi", json!({ "text": "hi" }))];
        let v: Value = serde_json::from_str(&json(&session(), &events).unwrap()).unwrap();
        assert_eq!(v["export_version"], 1);
        assert_eq!(v["session"]["id"], "abc-123");
        assert_eq!(v["events"][0]["kind"], "prompt");
    }

    #[test]
    fn helpers() {
        assert_eq!(clean("a\u{1b}]0;title\u{7}b\r\nc\u{0}d"), "ab\ncd");
        assert_eq!(code_span("a`b"), "``a`b``");
        assert_eq!(code_span("`x"), "`` `x ``");
        assert_eq!(escape_inline("<b>[x](y)"), "\\<b\\>\\[x\\](y)");
        assert_eq!(file_name("a/b c", Format::Json), "fleetperch-a_b_c.json");
    }

    #[test]
    fn loads_from_store_and_resolves_prefix() {
        let mut store = Store::open_in_memory().unwrap();
        let mut batch = fleetperch_core::Batch::default();
        batch.sessions.push(fleetperch_core::SessionPatch {
            id: "abc-123".into(),
            agent: "claude-code".into(),
            ..Default::default()
        });
        batch
            .events
            .push(ev(1, EventKind::Prompt, "hi", json!({ "text": "hi" })));
        store.ingest(batch, 1_765_440_000_000).unwrap();
        assert_eq!(resolve_id(&store, "abc").unwrap(), "abc-123");
        assert!(resolve_id(&store, "zzz").is_err());
        let (s, evs) = load(&store, "abc-123").unwrap().unwrap();
        assert_eq!(s.id, "abc-123");
        assert_eq!(evs.len(), 1);
        assert!(load(&store, "nope").unwrap().is_none());
    }
}
