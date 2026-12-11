//! Pure text helpers for the terminal dashboard. Everything an agent wrote passes through
//! [`sanitize`] before it reaches the terminal: agent output is untrusted and may carry
//! escape sequences that would move the cursor, retitle the window or hide text.

use fleetperch_core::{Event, EventKind, Session, SessionStatus, Severity};

/// Strip ANSI/VT escape sequences, C0/C1 control characters and bidi overrides, and fold
/// whitespace runs (including newlines and tabs) into single spaces.
pub fn sanitize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut last_space = true;
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => skip_escape(&mut chars),
            // C1 CSI / OSC / DCS: same payload rules as their ESC forms.
            '\u{9b}' => skip_until_final(&mut chars),
            '\u{9d}' | '\u{90}' | '\u{9e}' | '\u{9f}' => skip_until_st(&mut chars),
            c if c.is_whitespace() => {
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            }
            c if c.is_control() || is_bidi_control(c) => {}
            c => {
                out.push(c);
                last_space = false;
            }
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => skip_until_final(chars),
        Some(']' | 'P' | '^' | '_' | 'X') => skip_until_st(chars),
        // Two-character sequences (ESC c, ESC 7, ...) and intermediates (ESC ( B).
        Some(c) if ('\x20'..='\x2f').contains(&c) => {
            chars.next();
        }
        _ => {}
    }
}

/// CSI: parameters and intermediates, ended by one byte in `@`..=`~`.
fn skip_until_final(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    for c in chars.by_ref() {
        if ('\x40'..='\x7e').contains(&c) {
            break;
        }
    }
}

/// OSC/DCS/PM/APC strings, ended by BEL, ST (ESC \) or C1 ST.
fn skip_until_st(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(c) = chars.next() {
        match c {
            '\x07' | '\u{9c}' => break,
            '\x1b' => {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                break;
            }
            _ => {}
        }
    }
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')
}

/// Cut to at most `max` characters, ending with `…` when something was cut.
pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// `950`, `12.3k`, `4.5M`, `1.2B`.
pub fn compact(n: i64) -> String {
    let abs = n.unsigned_abs() as f64;
    let sign = if n < 0 { "-" } else { "" };
    let (v, unit) = if abs >= 1e9 {
        (abs / 1e9, "B")
    } else if abs >= 1e6 {
        (abs / 1e6, "M")
    } else if abs >= 1e3 {
        (abs / 1e3, "k")
    } else {
        return n.to_string();
    };
    if v >= 100.0 {
        format!("{sign}{v:.0}{unit}")
    } else {
        format!("{sign}{v:.1}{unit}")
    }
}

/// Human duration from milliseconds: `45s`, `12m`, `3h05m`, `2d04h`.
pub fn duration(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match s {
        0..=59 => format!("{s}s"),
        60..=3599 => format!("{}m", s / 60),
        3600..=86_399 => format!("{}h{:02}m", s / 3600, (s % 3600) / 60),
        _ => format!("{}d{:02}h", s / 86_400, (s % 86_400) / 3600),
    }
}

/// Time a session has been running: until now while live, until its last event once ended.
pub fn session_elapsed(s: &Session, now_ms: i64) -> i64 {
    let end = if s.status == SessionStatus::Ended {
        s.last_event_at
    } else {
        now_ms
    };
    end - s.started_at
}

/// Every token the session processed, the same total the web dashboard shows.
pub fn session_tokens(s: &Session) -> i64 {
    s.tokens_in + s.cache_read + s.cache_write + s.tokens_out
}

/// Last path component of the working directory (`/a/b/proj` → `proj`), sanitized.
pub fn project_name(cwd: Option<&str>) -> String {
    let Some(cwd) = cwd else {
        return "-".into();
    };
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    let name = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let name = sanitize(name);
    if name.is_empty() {
        sanitize(cwd)
    } else {
        name
    }
}

/// Model id without the vendor prefix or a trailing release date:
/// `claude-opus-5-5-20261101` → `opus-5-5`. Other ids pass through.
pub fn short_model(model: Option<&str>) -> String {
    let Some(m) = model.map(sanitize).filter(|m| !m.is_empty()) else {
        return "-".into();
    };
    let m = m.strip_prefix("claude-").unwrap_or(&m);
    let m = match m.rsplit_once('-') {
        Some((head, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => m,
    };
    m.to_owned()
}

/// Paths inside the session's project, shown relative to it so the useful tail stays visible.
pub fn relative_to(text: &str, cwd: Option<&str>) -> String {
    match cwd.map(|c| c.trim_end_matches(['/', '\\'])) {
        Some(c) if !c.is_empty() => text
            .replace(&format!("{c}/"), "")
            .replace(&format!("{c}\\"), ""),
        _ => text.to_owned(),
    }
}

pub fn status_label(s: SessionStatus) -> &'static str {
    match s {
        SessionStatus::Working => "working",
        SessionStatus::Waiting => "waiting",
        SessionStatus::Idle => "idle",
        SessionStatus::Ended => "ended",
    }
}

pub fn severity_label(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "CRIT",
        Severity::High => "HIGH",
        Severity::Warn => "WARN",
        Severity::Info => "INFO",
        Severity::None => "-",
    }
}

/// How one event shows in the timeline. `None` hides it (noise such as plain tool results).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelineLine {
    pub tag: &'static str,
    pub text: String,
    pub tone: Tone,
}

/// Colour intent, mapped to terminal colours by the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Prompt,
    Agent,
    Dim,
    Command,
    Ok,
    Failed,
    Edit,
    Tool,
    Ask,
}

pub fn timeline_line(e: &Event) -> Option<TimelineLine> {
    let summary = sanitize(&e.summary);
    let exit = e.payload.get("exit_code").and_then(|v| v.as_i64());
    let is_error = e
        .payload
        .get("is_error")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let (tag, text, tone) = match e.kind {
        EventKind::Prompt => ("you", summary, Tone::Prompt),
        EventKind::AssistantMessage => ("agent", summary, Tone::Agent),
        EventKind::Thinking => ("think", summary, Tone::Dim),
        EventKind::CommandExec => {
            let (text, tone) = with_outcome(summary, exit, is_error);
            ("$", text, tone)
        }
        EventKind::FileEdit => {
            let path = e
                .payload
                .get("path")
                .and_then(|v| v.as_str())
                .map(sanitize)
                .filter(|p| !p.is_empty());
            ("edit", path.unwrap_or(summary), Tone::Edit)
        }
        EventKind::ToolCall => ("tool", summary, Tone::Tool),
        EventKind::McpCall => ("mcp", summary, Tone::Tool),
        // Results are only interesting when they carry an outcome.
        EventKind::ToolResult => {
            if exit.is_none() && !is_error {
                return None;
            }
            let (text, tone) = with_outcome(summary, exit, is_error);
            ("  ↳", text, tone)
        }
        EventKind::PermissionRequest => ("ask", summary, Tone::Ask),
        EventKind::Error => ("error", summary, Tone::Failed),
        EventKind::SubagentStart => ("sub", summary, Tone::Tool),
        EventKind::SubagentStop => ("sub", summary, Tone::Dim),
        EventKind::SessionStart => ("start", summary, Tone::Dim),
        EventKind::SessionEnd => ("end", summary, Tone::Dim),
        EventKind::Idle => ("idle", summary, Tone::Dim),
        EventKind::Usage => return None,
    };
    Some(TimelineLine { tag, text, tone })
}

/// Append the outcome (`[exit 2]`, `[error]`) unless the summary already states it.
fn with_outcome(summary: String, exit: Option<i64>, is_error: bool) -> (String, Tone) {
    let (marker, tone) = match exit {
        Some(0) => ("exit 0".to_owned(), Tone::Ok),
        Some(c) => (format!("exit {c}"), Tone::Failed),
        None if is_error => ("error".to_owned(), Tone::Failed),
        None => return (summary, Tone::Command),
    };
    if summary.contains(&marker) {
        (summary, tone)
    } else {
        (format!("{summary}  [{marker}]"), tone)
    }
}

/// Local wall-clock time `HH:MM:SS` for an epoch-ms timestamp.
pub fn clock(ts_ms: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ts_ms) {
        chrono::LocalResult::Single(t) | chrono::LocalResult::Ambiguous(t, _) => {
            t.format("%H:%M:%S").to_string()
        }
        chrono::LocalResult::None => "--:--:--".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(kind: EventKind, summary: &str, payload: serde_json::Value) -> Event {
        Event {
            id: "e".into(),
            session_id: "s".into(),
            agent: "claude_code".into(),
            parent_id: None,
            ts: 0,
            kind,
            summary: summary.into(),
            payload,
            severity: Severity::None,
            seq: 0,
        }
    }

    fn session(status: SessionStatus) -> Session {
        Session {
            id: "s".into(),
            agent: "codex".into(),
            agent_version: None,
            model: None,
            cwd: None,
            git_branch: None,
            title: None,
            source_path: None,
            status,
            started_at: 1_000,
            last_event_at: 61_000,
            event_count: 0,
            tokens_in: 1_000,
            tokens_out: 200,
            cache_read: 30_000,
            cache_write: 0,
            context_tokens: 0,
            open_attention: 0,
        }
    }

    #[test]
    fn sanitize_strips_escapes_and_controls() {
        assert_eq!(sanitize("\x1b[31mred\x1b[0m text"), "red text");
        assert_eq!(sanitize("a\x1b]0;evil title\x07b"), "ab");
        assert_eq!(
            sanitize("a\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\"),
            "alink"
        );
        assert_eq!(sanitize("x\x1bcy"), "xy");
        assert_eq!(sanitize("x\x1b(By"), "xy");
        assert_eq!(sanitize("bell\x07 back\x08space"), "bell backspace");
        assert_eq!(sanitize("c1\u{9b}2Jgone"), "c1gone");
        assert_eq!(sanitize("rtl\u{202e}txt"), "rtltxt");
        assert_eq!(sanitize("  multi\n\tline \r\n end  "), "multi line end");
        assert_eq!(sanitize("unterminated\x1b[12"), "unterminated");
        assert_eq!(sanitize("ünïcödé ✓"), "ünïcödé ✓");
    }

    #[test]
    fn truncate_counts_chars() {
        assert_eq!(truncate("hello", 5), "hello");
        assert_eq!(truncate("hello!", 5), "hell…");
        assert_eq!(truncate("ééééé", 3), "éé…");
        assert_eq!(truncate("x", 0), "");
    }

    #[test]
    fn compact_numbers() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(950), "950");
        assert_eq!(compact(12_345), "12.3k");
        assert_eq!(compact(4_500_000), "4.5M");
        assert_eq!(compact(250_000), "250k");
        assert_eq!(compact(1_200_000_000), "1.2B");
        assert_eq!(compact(-2_000), "-2.0k");
    }

    #[test]
    fn durations() {
        assert_eq!(duration(-5), "0s");
        assert_eq!(duration(45_000), "45s");
        assert_eq!(duration(12 * 60_000 + 59_000), "12m");
        assert_eq!(duration(3 * 3_600_000 + 5 * 60_000), "3h05m");
        assert_eq!(duration(2 * 86_400_000 + 4 * 3_600_000), "2d04h");
    }

    #[test]
    fn elapsed_stops_when_session_ends() {
        assert_eq!(
            session_elapsed(&session(SessionStatus::Ended), 999_999),
            60_000
        );
        assert_eq!(
            session_elapsed(&session(SessionStatus::Working), 11_000),
            10_000
        );
        assert_eq!(session_tokens(&session(SessionStatus::Idle)), 31_200);
    }

    #[test]
    fn short_models() {
        assert_eq!(short_model(Some("claude-opus-5-5")), "opus-5-5");
        assert_eq!(
            short_model(Some("claude-sonnet-4-5-20250929")),
            "sonnet-4-5"
        );
        assert_eq!(short_model(Some("gpt-6.1-codex")), "gpt-6.1-codex");
        assert_eq!(short_model(Some("")), "-");
        assert_eq!(short_model(None), "-");
    }

    #[test]
    fn paths_relative_to_project() {
        assert_eq!(
            relative_to("Read /w/app/src/main.rs", Some("/w/app")),
            "Read src/main.rs"
        );
        assert_eq!(
            relative_to("/w/application/x", Some("/w/app")),
            "/w/application/x"
        );
        assert_eq!(relative_to(r"C:\w\app\src", Some(r"C:\w\app\")), "src");
        assert_eq!(relative_to("/etc/hosts", None), "/etc/hosts");
    }

    #[test]
    fn project_names() {
        assert_eq!(project_name(Some("/home/u/code/app")), "app");
        assert_eq!(project_name(Some("/home/u/code/app/")), "app");
        assert_eq!(project_name(Some(r"C:\work\proj")), "proj");
        assert_eq!(project_name(Some("/")), "/");
        assert_eq!(project_name(None), "-");
        assert_eq!(project_name(Some("/x/\x1b[2Jevil")), "evil");
    }

    #[test]
    fn timeline_commands_show_exit_codes() {
        let ok = timeline_line(&event(
            EventKind::CommandExec,
            "cargo test",
            json!({"exit_code": 0}),
        ));
        assert_eq!(
            ok,
            Some(TimelineLine {
                tag: "$",
                text: "cargo test  [exit 0]".into(),
                tone: Tone::Ok
            })
        );
        let bad = timeline_line(&event(
            EventKind::CommandExec,
            "make",
            json!({"exit_code": 2}),
        ))
        .map(|l| (l.text, l.tone));
        assert_eq!(bad, Some(("make  [exit 2]".into(), Tone::Failed)));
        let stated = timeline_line(&event(
            EventKind::CommandExec,
            "npm test (exit 1)",
            json!({"exit_code": 1}),
        ))
        .map(|l| (l.text, l.tone));
        assert_eq!(stated, Some(("npm test (exit 1)".into(), Tone::Failed)));
        let running = timeline_line(&event(EventKind::CommandExec, "ls", json!({})))
            .map(|l| (l.text, l.tone));
        assert_eq!(running, Some(("ls".into(), Tone::Command)));
    }

    #[test]
    fn timeline_hides_noise_and_prefers_edit_paths() {
        assert_eq!(
            timeline_line(&event(EventKind::ToolResult, "ok", json!({}))),
            None
        );
        assert_eq!(timeline_line(&event(EventKind::Usage, "", json!({}))), None);
        let failed = timeline_line(&event(
            EventKind::ToolResult,
            "boom",
            json!({"is_error": true}),
        ));
        assert_eq!(failed.map(|l| l.tone), Some(Tone::Failed));
        let edit = timeline_line(&event(
            EventKind::FileEdit,
            "Edit",
            json!({"path": "src/main.rs"}),
        ));
        assert_eq!(
            edit.map(|l| (l.tag, l.text)),
            Some(("edit", "src/main.rs".into()))
        );
        let prompt = timeline_line(&event(EventKind::Prompt, "fix\x1b[2J it", json!({})));
        assert_eq!(prompt.map(|l| l.text), Some("fix it".into()));
    }
}
