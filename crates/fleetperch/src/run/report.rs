//! Sends what `fleetperch run` observes to the daemon. Runs on its own thread, fed through a
//! bounded channel the I/O threads only `try_send` into: a slow or absent daemon never slows the
//! wrapped program, it only loses monitoring detail.

use super::capture::{first_line, OutputCapture};
use crate::paths;
use fleetperch_core::{brand, now_ms, Event, EventKind, SessionPatch, Severity};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How often gathered output becomes an event and pending events are sent.
pub const TICK: Duration = Duration::from_secs(1);
/// Events kept while the daemon is unreachable; the oldest go first beyond this.
const MAX_PENDING: usize = 500;
/// Events per request.
const MAX_PER_POST: usize = 200;
/// Child-process events per session, so a build spawning thousands of processes can't flood.
const MAX_PROCESS_EVENTS: u32 = 500;
const SUMMARY_CHARS: usize = 160;

/// What the I/O threads report.
#[derive(Debug)]
pub enum Msg {
    Output(Vec<u8>),
    Prompt(String),
    Process { pid: u32, command: String },
    Exit(ExitInfo),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitInfo {
    /// The code this wrapper exits with (128 + n for a signal, like a shell).
    pub code: i32,
    /// Signal name when the program was killed by one.
    pub signal: Option<String>,
}

/// The session one `fleetperch run` creates.
#[derive(Debug, Clone)]
pub struct RunSession {
    pub id: String,
    pub agent: String,
    pub cwd: Option<String>,
    pub git_branch: Option<String>,
    /// The command line, for the title (the store redacts it).
    pub command: String,
    /// The program's base name, for messages.
    pub program: String,
    pub started: i64,
}

impl RunSession {
    pub fn new(name: Option<&str>, argv: &[String], cwd: Option<&Path>) -> Self {
        let started = now_ms();
        let program = argv.first().map(String::as_str).unwrap_or("");
        let name = sanitize_name(name.unwrap_or_else(|| program_name(program)));
        Self {
            id: format!("run-{started}-{}", std::process::id()),
            agent: format!("run:{name}"),
            cwd: cwd.map(|p| p.to_string_lossy().into_owned()),
            git_branch: cwd.and_then(git_branch),
            command: command_line(argv),
            program: program_name(program).to_owned(),
            started,
        }
    }

    fn patch(&self) -> SessionPatch {
        SessionPatch {
            cwd: self.cwd.clone(),
            git_branch: self.git_branch.clone(),
            title: Some(self.command.clone()),
            ts: Some(self.started),
            ..SessionPatch::new(&self.id, &self.agent)
        }
    }
}

/// Builds the session's events with deterministic, increasing ids.
#[derive(Debug)]
pub struct Events {
    session: RunSession,
    next: u64,
    processes: u32,
}

impl Events {
    pub fn new(session: RunSession) -> Self {
        Self {
            session,
            next: 0,
            processes: 0,
        }
    }

    fn make(&mut self, ts: i64, kind: EventKind, summary: String, payload: Value) -> Event {
        let id = format!("{}:{}", self.session.id, self.next);
        self.next += 1;
        Event::new(
            id,
            &self.session.id,
            &self.session.agent,
            ts,
            kind,
            summary,
            payload,
        )
    }

    pub fn start(&mut self) -> Event {
        let s = &self.session;
        let payload = json!({ "command": s.command, "cwd": s.cwd, "wrapper": "run" });
        let summary = format!("Started {}", first_line(&s.command, SUMMARY_CHARS));
        self.make(s.started, EventKind::SessionStart, summary, payload)
    }

    pub fn output(&mut self, ts: i64, text: String) -> Event {
        let summary = first_line(&text, SUMMARY_CHARS);
        self.make(
            ts,
            EventKind::AssistantMessage,
            summary,
            json!({ "text": text }),
        )
    }

    pub fn prompt(&mut self, ts: i64, text: String) -> Event {
        let summary = first_line(&text, SUMMARY_CHARS);
        self.make(ts, EventKind::Prompt, summary, json!({ "text": text }))
    }

    /// `None` once the per-session cap is reached.
    pub fn process(&mut self, ts: i64, pid: u32, command: String) -> Option<Event> {
        if self.processes >= MAX_PROCESS_EVENTS {
            return None;
        }
        self.processes += 1;
        let summary = first_line(&command, SUMMARY_CHARS);
        let payload = json!({ "command": command, "pid": pid, "source": "process" });
        Some(self.make(ts, EventKind::CommandExec, summary, payload))
    }

    /// `session_end`, preceded by an `error` when the program failed.
    pub fn exit(&mut self, ts: i64, info: &ExitInfo) -> Vec<Event> {
        let how = match &info.signal {
            Some(sig) => format!("killed by signal {sig}"),
            None => format!("exited with code {}", info.code),
        };
        let mut out = Vec::new();
        if info.code != 0 {
            let text = format!("{} {how}", self.session.program);
            out.push(
                self.make(
                    ts,
                    EventKind::Error,
                    text.clone(),
                    json!({ "text": text, "exit_code": info.code, "signal": info.signal }),
                )
                .with_severity(Severity::Warn),
            );
        }
        let summary = format!("Ended: {how}");
        out.push(self.make(
            ts,
            EventKind::SessionEnd,
            summary,
            json!({ "exit_code": info.code, "signal": info.signal }),
        ));
        out
    }
}

/// Where and how to reach the daemon.
#[derive(Debug, Clone)]
struct Endpoint {
    port: u16,
    token: String,
}

fn endpoint(dir: &Path) -> Option<Endpoint> {
    let info = paths::read_daemon_info(dir)?;
    let token = std::fs::read_to_string(dir.join("token")).ok()?;
    Some(Endpoint {
        port: info.port,
        token: token.trim().to_owned(),
    })
}

/// POST one JSON body; `Ok(())` only for a 2xx answer.
fn post(ep: &Endpoint, path: &str, body: &[u8]) -> anyhow::Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(300))?;
    stream.set_write_timeout(Some(Duration::from_millis(1000)))?;
    stream.set_read_timeout(Some(Duration::from_millis(1500)))?;
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{hdr}: {token}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        port = ep.port,
        hdr = brand::TOKEN_HEADER,
        token = ep.token,
        len = body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    let mut status = [0u8; 12];
    stream.read_exact(&mut status)?;
    // "HTTP/1.1 2xx"
    if status.starts_with(b"HTTP/1.") && status[9] == b'2' {
        Ok(())
    } else {
        anyhow::bail!(
            "daemon answered {}",
            String::from_utf8_lossy(&status[9..]).trim()
        )
    }
}

/// The reporter loop: gather, cut chunks every [`TICK`], send, and finish on `Exit`.
pub fn report(data_dir: PathBuf, session: RunSession, rx: Receiver<Msg>) {
    let patch = session.patch();
    let mut events = Events::new(session);
    let mut out = OutputCapture::default();
    let mut pending: VecDeque<Event> = VecDeque::new();
    pending.push_back(events.start());
    let mut ep = endpoint(&data_dir);
    let mut next_tick = Instant::now() + TICK;
    loop {
        let wait = next_tick.saturating_duration_since(Instant::now());
        let msg = rx.recv_timeout(wait);
        let now = now_ms();
        match msg {
            Ok(Msg::Output(bytes)) => {
                out.feed(&bytes, now);
                if out.is_full() {
                    cut(&mut out, &mut events, &mut pending, false);
                }
                continue;
            }
            Ok(Msg::Prompt(text)) => {
                // Output before the Enter belongs before the prompt.
                cut(&mut out, &mut events, &mut pending, true);
                pending.push_back(events.prompt(now, text));
                continue;
            }
            Ok(Msg::Process { pid, command }) => {
                pending.extend(events.process(now, pid, command));
                continue;
            }
            Ok(Msg::Exit(info)) => {
                cut(&mut out, &mut events, &mut pending, true);
                pending.extend(events.exit(now, &info));
                flush(&data_dir, &mut ep, &patch, &mut pending);
                return;
            }
            Err(RecvTimeoutError::Disconnected) => {
                cut(&mut out, &mut events, &mut pending, true);
                flush(&data_dir, &mut ep, &patch, &mut pending);
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        next_tick = Instant::now() + TICK;
        cut(&mut out, &mut events, &mut pending, false);
        flush(&data_dir, &mut ep, &patch, &mut pending);
    }
}

fn cut(out: &mut OutputCapture, events: &mut Events, pending: &mut VecDeque<Event>, all: bool) {
    let ts = out.first_ts.unwrap_or_else(now_ms);
    if let Some(text) = out.take(all) {
        pending.push_back(events.output(ts, text));
    }
}

/// Send pending events (with the session patch, so the session exists even if the daemon
/// started after the program). Keeps them for the next tick when the daemon is unreachable.
fn flush(
    dir: &Path,
    ep: &mut Option<Endpoint>,
    patch: &SessionPatch,
    pending: &mut VecDeque<Event>,
) {
    while pending.len() > MAX_PENDING {
        pending.pop_front();
    }
    while !pending.is_empty() {
        if ep.is_none() {
            *ep = endpoint(dir);
        }
        let Some(target) = ep.as_ref() else {
            return; // daemon not running: try again next tick
        };
        let n = pending.len().min(MAX_PER_POST);
        let batch: Vec<&Event> = pending.iter().take(n).collect();
        let body = json!({ "sessions": [patch], "events": batch });
        let Ok(bytes) = serde_json::to_vec(&body) else {
            pending.drain(..n);
            continue;
        };
        if let Err(e) = post(target, "/api/ingest", &bytes) {
            debug(&format!("send failed: {e:#}"));
            // The daemon may have restarted on another port: re-read it next time.
            *ep = None;
            return;
        }
        pending.drain(..n);
    }
}

pub fn debug(msg: &str) {
    if std::env::var_os("FLEETPERCH_DEBUG").is_some() {
        eprintln!("{} run: {msg}\r", brand::BIN);
    }
}

/// `/usr/bin/aider` → `aider`, `C:\x\codex.exe` → `codex`.
pub fn program_name(program: &str) -> &str {
    let first = program.split_whitespace().next().unwrap_or(program);
    let base = first.rsplit(['/', '\\']).next().unwrap_or(first);
    base.strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".EXE"))
        .unwrap_or(base)
}

/// Agent names go into ids and URLs: keep `[A-Za-z0-9._-]`, at most 40 characters.
pub fn sanitize_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .take(40)
        .collect();
    let s = s.trim_matches('-');
    if s.is_empty() {
        "program".to_owned()
    } else {
        s.to_owned()
    }
}

/// Shell-like rendering of argv (quotes only what needs it), for display.
pub fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            let plain = !a.is_empty()
                && a.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./=:,@%+".contains(c));
            if plain {
                a.clone()
            } else {
                format!("'{}'", a.replace('\'', r"'\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The checked-out branch (or short commit) of the repository containing `dir`, read from
/// `.git` directly so no process is spawned.
pub fn git_branch(dir: &Path) -> Option<String> {
    let dot_git = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|p| p.exists())?;
    let git_dir = if dot_git.is_file() {
        // Worktrees and submodules: ".git" is a file pointing at the real directory.
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let target = text.trim().strip_prefix("gitdir:")?.trim();
        let p = PathBuf::from(target);
        if p.is_absolute() {
            p
        } else {
            dot_git.parent()?.join(p)
        }
    } else {
        dot_git
    };
    branch_from_head(&std::fs::read_to_string(git_dir.join("HEAD")).ok()?)
}

fn branch_from_head(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(r) = head.strip_prefix("ref:") {
        let r = r.trim();
        return Some(r.strip_prefix("refs/heads/").unwrap_or(r).to_owned());
    }
    (head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit())).then(|| head[..7].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> RunSession {
        RunSession {
            id: "run-1-2".into(),
            agent: "run:aider".into(),
            cwd: Some("/w".into()),
            git_branch: None,
            command: "aider --model x".into(),
            program: "aider".into(),
            started: 100,
        }
    }

    #[test]
    fn names_come_from_the_program() {
        assert_eq!(program_name("/usr/local/bin/aider"), "aider");
        assert_eq!(program_name(r"C:\tools\codex.exe"), "codex");
        assert_eq!(program_name("bash -c 'x'"), "bash");
        assert_eq!(sanitize_name("my agent/v2"), "my-agent-v2");
        assert_eq!(sanitize_name("///"), "program");
        assert_eq!(sanitize_name(&"a".repeat(80)).len(), 40);
    }

    #[test]
    fn command_line_quotes_only_when_needed() {
        let argv = ["bash", "-c", "echo hi; exit 3", "it's"].map(String::from);
        assert_eq!(
            command_line(&argv),
            r#"bash -c 'echo hi; exit 3' 'it'\''s'"#
        );
    }

    #[test]
    fn branch_from_head_file() {
        assert_eq!(
            branch_from_head("ref: refs/heads/feat/x\n").as_deref(),
            Some("feat/x")
        );
        assert_eq!(
            branch_from_head("0123456789abcdef0123\n").as_deref(),
            Some("0123456")
        );
        assert_eq!(branch_from_head("garbage"), None);
    }

    #[test]
    fn events_have_deterministic_ids_and_end_with_the_exit() {
        let mut ev = Events::new(session());
        let start = ev.start();
        assert_eq!(start.id, "run-1-2:0");
        assert_eq!(start.kind, EventKind::SessionStart);
        assert_eq!(start.agent, "run:aider");
        assert_eq!(ev.output(5, "hi\nthere".into()).summary, "hi");
        let end = ev.exit(
            9,
            &ExitInfo {
                code: 3,
                signal: None,
            },
        );
        assert_eq!(end.len(), 2);
        assert_eq!(end[0].kind, EventKind::Error);
        assert_eq!(end[0].summary, "aider exited with code 3");
        assert_eq!(end[1].kind, EventKind::SessionEnd);
        assert_eq!(end[1].payload["exit_code"], 3);
        assert_eq!(end[1].id, "run-1-2:3");
        let ok = ev.exit(
            9,
            &ExitInfo {
                code: 0,
                signal: None,
            },
        );
        assert_eq!(ok.len(), 1);
    }

    #[test]
    fn process_events_are_capped() {
        let mut ev = Events::new(session());
        for i in 0..MAX_PROCESS_EVENTS {
            assert!(ev.process(1, i, "ls".into()).is_some());
        }
        assert!(ev.process(1, 0, "ls".into()).is_none());
    }

    #[test]
    fn unreachable_daemon_keeps_events_for_later() {
        let dir = std::env::temp_dir().join(format!("fp-run-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mut ep = None;
        let mut pending: VecDeque<Event> = (0..MAX_PENDING + 10)
            .map(|i| {
                Event::new(
                    format!("e{i}"),
                    "s",
                    "run:x",
                    1,
                    EventKind::Prompt,
                    "p",
                    Value::Null,
                )
            })
            .collect();
        flush(&dir, &mut ep, &session().patch(), &mut pending);
        assert_eq!(pending.len(), MAX_PENDING);
        assert_eq!(pending.front().map(|e| e.id.as_str()), Some("e10"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
