//! SQLite persistence. Synchronous by design: the daemon owns one `Store` behind a mutex
//! and calls it from `spawn_blocking`, so the async runtime never blocks on disk.

use crate::redact;
use crate::rules::RulesEngine;
use crate::schema::*;
use crate::scope::{Scope, ScopeKind};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;

/// Rules only raise attention for events this recent; importing history must not flood the inbox.
pub const LIVE_WINDOW_MS: i64 = 30 * 60 * 1000;

const MIGRATIONS: &[&str] = &[
    // 1: initial schema
    r#"
    CREATE TABLE sessions (
        id             TEXT PRIMARY KEY,
        agent          TEXT NOT NULL,
        agent_version  TEXT,
        model          TEXT,
        cwd            TEXT,
        git_branch     TEXT,
        title          TEXT,
        source_path    TEXT,
        status         TEXT NOT NULL DEFAULT 'working',
        started_at     INTEGER NOT NULL,
        last_event_at  INTEGER NOT NULL,
        event_count    INTEGER NOT NULL DEFAULT 0,
        tokens_in      INTEGER NOT NULL DEFAULT 0,
        tokens_out     INTEGER NOT NULL DEFAULT 0,
        cache_read     INTEGER NOT NULL DEFAULT 0,
        cache_write    INTEGER NOT NULL DEFAULT 0,
        context_tokens INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX sessions_last ON sessions(last_event_at DESC);

    CREATE TABLE events (
        seq        INTEGER PRIMARY KEY AUTOINCREMENT,
        id         TEXT NOT NULL UNIQUE,
        session_id TEXT NOT NULL,
        agent      TEXT NOT NULL,
        parent_id  TEXT,
        ts         INTEGER NOT NULL,
        kind       TEXT NOT NULL,
        summary    TEXT NOT NULL,
        payload    TEXT NOT NULL,
        severity   TEXT NOT NULL DEFAULT 'none'
    );
    CREATE INDEX events_session ON events(session_id, ts, seq);
    CREATE INDEX events_kind_ts ON events(kind, ts);

    CREATE VIRTUAL TABLE events_fts USING fts5(summary, body, tokenize = 'unicode61');

    CREATE TABLE attention (
        id           TEXT PRIMARY KEY,
        session_id   TEXT NOT NULL,
        event_id     TEXT NOT NULL,
        agent        TEXT NOT NULL,
        rule_id      TEXT NOT NULL,
        severity     TEXT NOT NULL,
        title        TEXT NOT NULL,
        detail       TEXT NOT NULL,
        ts           INTEGER NOT NULL,
        status       TEXT NOT NULL DEFAULT 'open',
        auto_resolve INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX attention_open ON attention(status, ts DESC);
    CREATE INDEX attention_session ON attention(session_id, status);

    CREATE TABLE tail_state (
        path       TEXT PRIMARY KEY,
        adapter    TEXT NOT NULL,
        offset     INTEGER NOT NULL,
        ctx        TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    "#,
    // 2: time-range scans for the activity chart and the global feed
    r#"
    CREATE INDEX events_ts ON events(ts);
    "#,
    // 3: user settings (which agents to monitor, …), JSON values by key
    r#"
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
];

const SCOPE_KEY: &str = "monitor.scope";

/// Everything that changed because of one `ingest` call; the daemon broadcasts it.
#[derive(Debug, Default)]
pub struct IngestOutcome {
    pub events: Vec<Event>,
    pub sessions: Vec<Session>,
    pub attention: Vec<Attention>,
}

impl IngestOutcome {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.sessions.is_empty() && self.attention.is_empty()
    }
}

pub struct Store {
    conn: Connection,
    rules: RulesEngine,
    scope: Scope,
    /// Raise "run /compact" when a live session's context passes this many tokens (0: off).
    context_alert: i64,
}

/// Settings key for [`Store::context_alert`].
pub const CONTEXT_ALERT_KEY: &str = "context.alert";
/// Default "run /compact" threshold, in tokens.
pub const CONTEXT_ALERT_DEFAULT: i64 = 200_000;
/// Rule id of the "context is large" inbox item.
pub const CONTEXT_RULE: &str = "context.large";

#[derive(Debug, Clone, serde::Serialize)]
pub struct SearchHit {
    pub event: Event,
    pub snippet: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct UsageRow {
    pub day: String,
    pub agent: String,
    pub model: String,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

/// Sessions in the project folder ?1 or below it (no LIKE: paths may contain % or _).
const IN_PROJECT: &str = "(cwd = ?1 OR substr(cwd, 1, length(?1) + 1) IN (?1 || '/', ?1 || '\\'))";

/// What was recorded inside one project folder.
#[derive(Debug, Default, serde::Serialize)]
pub struct ProjectActivity {
    /// (agent, sessions, events)
    pub agents: Vec<(String, i64, i64)>,
    /// (agent, subagent, events)
    pub subagents: Vec<(String, String, i64)>,
}

/// Values the settings page can scope, with how much was recorded for each.
#[derive(Debug, Default, serde::Serialize)]
pub struct ScopeOptions {
    /// (agent, subagent, events)
    pub subagents: Vec<(String, String, i64)>,
    pub projects: Vec<ProjectOption>,
    /// (agent, model, sessions, events)
    pub models: Vec<(String, String, i64, i64)>,
}

#[derive(Debug, serde::Serialize)]
pub struct ProjectOption {
    pub path: String,
    pub sessions: i64,
    pub events: i64,
    pub agents: Vec<String>,
    pub last: i64,
}

/// Small flags kept in "light" event lists instead of the full payload.
const LIGHT_PAYLOAD: &str = "json_object(
    'exit_code', json_extract(payload, '$.exit_code'),
    'is_error', json_extract(payload, '$.is_error'),
    'tool', json_extract(payload, '$.tool'),
    'path', json_extract(payload, '$.path'),
    'system', json_extract(payload, '$.system'),
    'subagent', json_extract(payload, '$.subagent'),
    'subagent_run', json_extract(payload, '$.subagent_run'),
    'light', 1)";

#[derive(Debug, Default)]
pub struct EventFilter<'a> {
    pub session_id: &'a str,
    pub before_seq: Option<i64>,
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
    pub limit: i64,
    pub light: bool,
    /// Only activity inside this subagent run.
    pub subagent_run: Option<&'a str>,
}

/// Event counts per time bucket, agent and kind (for the activity charts).
#[derive(Debug, Clone, serde::Serialize)]
pub struct ActivityRow {
    /// Bucket start, epoch milliseconds.
    pub t: i64,
    pub agent: String,
    pub kind: String,
    pub n: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        Self::init(conn)
    }

    /// A second, read-only connection for long reads (exports), so they don't hold the
    /// daemon's writer while hooks and tailers wait. WAL lets it read alongside the writer.
    /// No migrations: the daemon's own connection has already run them.
    pub fn open_reader(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {} read-only", path.display()))?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn,
            rules: RulesEngine::new(),
            scope: Scope::default(),
            context_alert: CONTEXT_ALERT_DEFAULT,
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut s = Self {
            conn,
            rules: RulesEngine::new(),
            scope: Scope::default(),
            context_alert: CONTEXT_ALERT_DEFAULT,
        };
        s.migrate()?;
        s.scope = s.load_scope()?;
        if let Some(v) = s.setting::<i64>(CONTEXT_ALERT_KEY)? {
            s.context_alert = v.max(0);
        }
        Ok(s)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: i64 = self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)
                .with_context(|| format!("migration {}", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Persist a batch: redact, upsert sessions, insert new events (idempotent), run rules.
    pub fn ingest(&mut self, mut batch: Batch, now: i64) -> Result<IngestOutcome> {
        if self.scope != Scope::default() {
            self.apply_scope(&mut batch)?;
        }
        let mut out = IngestOutcome::default();
        let mut touched: Vec<String> = Vec::new();
        let tx = self.conn.transaction()?;

        for p in &batch.sessions {
            upsert_session(&tx, p, now)?;
            touched.push(p.id.clone());
        }

        for ev in batch.events.iter_mut() {
            ev.summary = redact::redact_str(&ev.summary);
            redact::redact_value(&mut ev.payload);
            ensure_session(&tx, &ev.session_id, &ev.agent, ev.ts, ev.ts)?;

            let inserted = tx.execute(
                "INSERT OR IGNORE INTO events (id, session_id, agent, parent_id, ts, kind, summary, payload, severity)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    ev.id,
                    ev.session_id,
                    ev.agent,
                    ev.parent_id,
                    ev.ts,
                    ev.kind.as_str(),
                    ev.summary,
                    ev.payload.to_string(),
                    ev.severity.as_str()
                ],
            )?;
            if inserted == 0 {
                continue; // already seen: idempotent re-ingest
            }
            ev.seq = tx.last_insert_rowid();
            let ctx_before = if ev.kind == EventKind::Usage && self.context_alert > 0 {
                tx.query_row(
                    "SELECT context_tokens FROM sessions WHERE id = ?1",
                    [&ev.session_id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()?
            } else {
                None
            };
            apply_event_to_session(&tx, ev)?;
            if let Some(before) = ctx_before {
                let after: i64 = tx.query_row(
                    "SELECT context_tokens FROM sessions WHERE id = ?1",
                    [&ev.session_id],
                    |r| r.get(0),
                )?;
                out.attention.extend(context_alert(
                    &tx,
                    ev,
                    before,
                    after,
                    self.context_alert,
                    ev.ts >= now - LIVE_WINDOW_MS,
                )?);
            }
            if ev.kind != EventKind::Usage {
                tx.execute(
                    "INSERT INTO events_fts (rowid, summary, body) VALUES (?1, ?2, ?3)",
                    params![ev.seq, ev.summary, searchable_text(&ev.payload)],
                )?;
            }

            // Fresh activity resolves "waiting"/"finished" items for this session.
            if !matches!(
                ev.kind,
                EventKind::Usage | EventKind::Idle | EventKind::PermissionRequest
            ) {
                let mut stmt = tx.prepare_cached(
                    "UPDATE attention SET status = 'resolved'
                     WHERE session_id = ?1 AND status = 'open' AND ts <= ?2
                       AND (auto_resolve = 1 OR (?3 AND rule_id = ?4))
                     RETURNING id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve",
                )?;
                // A new prompt also answers questions the agent posted without waiting.
                let is_prompt = ev.kind == EventKind::Prompt;
                let resolved = stmt
                    .query_map(
                        params![
                            ev.session_id,
                            ev.ts,
                            is_prompt,
                            crate::question::ASYNC_QUESTION_RULE
                        ],
                        attention_from_row,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                out.attention.extend(resolved);
            }

            // Rules run on every new event (keeps loop state coherent) but only raise
            // attention for live events.
            let hits = self.rules.evaluate(ev);
            if ev.ts >= now - LIVE_WINDOW_MS {
                for (i, h) in hits.into_iter().enumerate() {
                    if h.severity > ev.severity {
                        ev.severity = h.severity;
                        tx.execute(
                            "UPDATE events SET severity = ?1 WHERE seq = ?2",
                            params![ev.severity.as_str(), ev.seq],
                        )?;
                    }
                    let a = Attention {
                        id: format!("{}#{}:{}", ev.id, h.rule_id, i),
                        session_id: ev.session_id.clone(),
                        event_id: ev.id.clone(),
                        agent: ev.agent.clone(),
                        rule_id: h.rule_id.to_owned(),
                        severity: h.severity,
                        title: h.title,
                        detail: redact::redact_str(&h.detail),
                        ts: ev.ts,
                        status: AttentionStatus::Open,
                        auto_resolve: h.auto_resolve,
                    };
                    let n = tx.execute(
                        "INSERT OR IGNORE INTO attention (id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', ?10)",
                        params![a.id, a.session_id, a.event_id, a.agent, a.rule_id, a.severity.as_str(), a.title, a.detail, a.ts, a.auto_resolve],
                    )?;
                    if n == 1 {
                        out.attention.push(a);
                    }
                }
            }
            touched.push(ev.session_id.clone());
            out.events.push(ev.clone());
        }
        tx.commit()?;

        touched.sort();
        touched.dedup();
        for id in touched {
            if let Some(s) = self.session(&id)? {
                out.sessions.push(s);
            }
        }
        Ok(out)
    }

    /// Subagent launches per session: (session id, launches, last launch time).
    pub fn subagent_counts(&self) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT session_id, COUNT(*), MAX(ts) FROM events WHERE kind = 'subagent_start' GROUP BY session_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn sessions(&self, limit: i64) -> Result<Vec<Session>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "{SESSION_SELECT} ORDER BY s.last_event_at DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit], session_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn session(&self, id: &str) -> Result<Option<Session>> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("{SESSION_SELECT} WHERE s.id = ?1"))?;
        Ok(stmt.query_row([id], session_from_row).optional()?)
    }

    /// Events of a session in order. `before_seq` pages backwards; returns ascending order.
    pub fn events(
        &self,
        session_id: &str,
        before_seq: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Event>> {
        self.events_filtered(&EventFilter {
            session_id,
            before_seq,
            limit,
            ..Default::default()
        })
    }

    /// Events of a session, ascending. With `light`, the payload is replaced by a few small
    /// flags (exit code, error, tool, path), so lists never carry full prompts, output or diffs;
    /// `event` loads one event in full on demand.
    pub fn events_filtered(&self, f: &EventFilter) -> Result<Vec<Event>> {
        let payload = if f.light { LIGHT_PAYLOAD } else { "payload" };
        let sql = format!(
            "SELECT seq, id, session_id, agent, parent_id, ts, kind, summary, {payload}, severity FROM events
             WHERE session_id = ?1 AND kind != 'usage' AND seq < ?2 AND ts >= ?3 AND ts <= ?4
               AND (?6 IS NULL OR json_extract(payload, '$.subagent_run') = ?6)
             ORDER BY ts DESC, seq DESC LIMIT ?5"
        );
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let mut v = stmt
            .query_map(
                params![
                    f.session_id,
                    f.before_seq.unwrap_or(i64::MAX),
                    f.from_ts.unwrap_or(i64::MIN),
                    f.to_ts.unwrap_or(i64::MAX),
                    f.limit,
                    f.subagent_run
                ],
                event_from_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        v.reverse();
        Ok(v)
    }

    /// One event in full, plus the tool result answering it (if any).
    pub fn event(&self, id: &str) -> Result<Option<(Event, Option<Event>)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, id, session_id, agent, parent_id, ts, kind, summary, payload, severity FROM events WHERE id = ?1",
        )?;
        let Some(ev) = stmt.query_row([id], event_from_row).optional()? else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, id, session_id, agent, parent_id, ts, kind, summary, payload, severity FROM events
             WHERE parent_id = ?1 AND kind = 'tool_result' ORDER BY seq LIMIT 1",
        )?;
        let result = stmt.query_row([id], event_from_row).optional()?;
        Ok(Some((ev, result)))
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn attention(&self, status: Option<AttentionStatus>, limit: i64) -> Result<Vec<Attention>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve
             FROM attention WHERE (?1 IS NULL OR status = ?1) ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![status.map(|s| s.as_str()), limit],
            attention_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_attention_status(
        &self,
        id: &str,
        status: AttentionStatus,
    ) -> Result<Option<Attention>> {
        let mut stmt = self.conn.prepare_cached(
            "UPDATE attention SET status = ?2 WHERE id = ?1
             RETURNING id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve",
        )?;
        Ok(stmt
            .query_row(params![id, status.as_str()], attention_from_row)
            .optional()?)
    }

    /// Dismiss all open items (optionally for one session).
    pub fn dismiss_all(&self, session_id: Option<&str>) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE attention SET status = 'dismissed' WHERE status = 'open' AND (?1 IS NULL OR session_id = ?1)",
            params![session_id],
        )?)
    }

    pub fn search(&self, query: &str, limit: i64) -> Result<Vec<SearchHit>> {
        let fts_query = to_fts_query(query);
        if fts_query.is_empty() {
            return Ok(vec![]);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.seq, e.id, e.session_id, e.agent, e.parent_id, e.ts, e.kind, e.summary, e.payload, e.severity,
                    snippet(events_fts, -1, '«', '»', '…', 16)
             FROM events_fts JOIN events e ON e.seq = events_fts.rowid
             WHERE events_fts MATCH ?1 ORDER BY e.ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, limit], |r| {
            Ok(SearchHit {
                event: event_from_row(r)?,
                snippet: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Daily token usage per agent and model, newest first.
    pub fn usage(&self, days: i64, now: i64) -> Result<Vec<UsageRow>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT date(e.ts / 1000, 'unixepoch', 'localtime') AS day, e.agent,
                    COALESCE(json_extract(e.payload, '$.model'), s.model, 'unknown') AS model,
                    SUM(COALESCE(json_extract(e.payload, '$.input'), 0)),
                    SUM(COALESCE(json_extract(e.payload, '$.output'), 0)),
                    SUM(COALESCE(json_extract(e.payload, '$.cache_read'), 0)),
                    SUM(COALESCE(json_extract(e.payload, '$.cache_write'), 0))
             FROM events e LEFT JOIN sessions s ON s.id = e.session_id
             WHERE e.kind = 'usage' AND e.ts >= ?1
             GROUP BY day, e.agent, model ORDER BY day DESC",
        )?;
        let since = now - days * 86_400_000;
        let rows = stmt.query_map([since], |r| {
            Ok(UsageRow {
                day: r.get(0)?,
                agent: r.get(1)?,
                model: r.get(2)?,
                input: r.get(3)?,
                output: r.get(4)?,
                cache_read: r.get(5)?,
                cache_write: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Event counts since `since`, bucketed by `bucket_ms`. Usage records are excluded.
    pub fn activity(&self, since: i64, bucket_ms: i64) -> Result<Vec<ActivityRow>> {
        let bucket = bucket_ms.max(1000);
        let mut stmt = self.conn.prepare_cached(
            "SELECT (ts / ?2) * ?2 AS t, agent, kind, COUNT(*) FROM events
             WHERE ts >= ?1 AND kind != 'usage'
             GROUP BY t, agent, kind ORDER BY t",
        )?;
        let rows = stmt.query_map(params![since, bucket], |r| {
            Ok(ActivityRow {
                t: r.get(0)?,
                agent: r.get(1)?,
                kind: r.get(2)?,
                n: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Newest events across all sessions (the global live feed), newest first.
    /// Tool results, thinking and usage records are left out: the feed shows actions.
    pub fn recent_events(&self, limit: i64) -> Result<Vec<Event>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT seq, id, session_id, agent, parent_id, ts, kind, summary, payload, severity FROM events
             WHERE kind NOT IN ('usage', 'tool_result', 'thinking')
             ORDER BY ts DESC, seq DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], event_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- "run /compact" reminder ----

    pub fn context_alert(&self) -> i64 {
        self.context_alert
    }

    /// Set the threshold in tokens (0 turns the reminder off).
    pub fn set_context_alert(&mut self, tokens: i64) -> Result<()> {
        let v = tokens.max(0);
        self.set_setting(CONTEXT_ALERT_KEY, &v)?;
        self.context_alert = v;
        Ok(())
    }

    // ---- plain settings (JSON values in the settings table) ----

    /// A setting stored with [`Store::set_setting`]; `None` when unset or unreadable.
    pub fn setting<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(v.and_then(|v| serde_json::from_str(&v).ok()))
    }

    pub fn set_setting<T: serde::Serialize>(&mut self, key: &str, value: &T) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    // ---- monitoring scope ----

    fn load_scope(&self) -> Result<Scope> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [SCOPE_KEY],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default())
    }

    /// What the user wants monitored.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Include or exclude one value and persist the result.
    pub fn set_scope(&mut self, kind: ScopeKind, value: &str, monitored: bool) -> Result<Scope> {
        let mut next = self.scope.clone();
        next.set(kind, value, monitored);
        self.save_scope(next)
    }

    /// Switch an agent or subagent off (or back on) inside one project folder, and persist.
    pub fn set_project_scope(
        &mut self,
        project: &str,
        kind: ScopeKind,
        value: &str,
        monitored: bool,
    ) -> Result<Scope> {
        let mut next = self.scope.clone();
        next.set_in_project(project, kind, value, monitored);
        self.save_scope(next)
    }

    fn save_scope(&mut self, next: Scope) -> Result<Scope> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![SCOPE_KEY, serde_json::to_string(&next)?],
        )?;
        self.scope = next;
        Ok(self.scope.clone())
    }

    /// Agents and subagents recorded in one project folder (and its subfolders):
    /// (agent, sessions, events) and (agent, subagent, events).
    pub fn project_activity(&self, project: &str) -> Result<ProjectActivity> {
        let project = crate::scope::normalize_dir(project);
        let mut out = ProjectActivity::default();
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT agent, COUNT(*), COALESCE(SUM(event_count), 0) FROM sessions
             WHERE {IN_PROJECT} GROUP BY agent ORDER BY COUNT(*) DESC"
        ))?;
        out.agents = stmt
            .query_map([&project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT e.agent, json_extract(e.payload, '$.subagent') AS sa, COUNT(*) FROM events e
             WHERE e.session_id IN (SELECT id FROM sessions WHERE {IN_PROJECT})
               AND e.kind != 'usage' AND sa IS NOT NULL
             GROUP BY e.agent, sa ORDER BY COUNT(*) DESC"
        ))?;
        out.subagents = stmt
            .query_map([&project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// Permanently delete what one agent or subagent recorded inside one project folder.
    pub fn purge_in_project(
        &mut self,
        project: &str,
        kind: ScopeKind,
        value: &str,
    ) -> Result<(usize, usize)> {
        let project = crate::scope::normalize_dir(project);
        match kind {
            ScopeKind::Agent => {
                let ids: Vec<String> = {
                    let mut st = self.conn.prepare(&format!(
                        "SELECT id FROM sessions WHERE agent = ?2 AND {IN_PROJECT}"
                    ))?;
                    let v = st
                        .query_map(params![project, value], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    v
                };
                self.purge_sessions(&ids)
            }
            ScopeKind::Subagent => {
                let (agent, name) = value.split_once('/').unwrap_or(("", value));
                let filter = format!(
                    "agent = ?2 AND json_extract(payload, '$.subagent') = ?3
                     AND session_id IN (SELECT id FROM sessions WHERE {IN_PROJECT})"
                );
                self.purge_events_where(&filter, params![project, agent, name])
            }
            _ => Ok((0, 0)),
        }
    }

    /// Delete the events matching `filter` (with their search entries and attention items) and
    /// recount the sessions they belonged to.
    fn purge_events_where(
        &mut self,
        filter: &str,
        p: impl rusqlite::Params + Clone,
    ) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "DELETE FROM events_fts WHERE rowid IN (SELECT seq FROM events WHERE {filter})"
            ),
            p.clone(),
        )?;
        tx.execute(
            &format!(
                "DELETE FROM attention WHERE event_id IN (SELECT id FROM events WHERE {filter})"
            ),
            p.clone(),
        )?;
        let sessions: Vec<String> = {
            let mut st = tx.prepare(&format!(
                "SELECT DISTINCT session_id FROM events WHERE {filter}"
            ))?;
            let v = st
                .query_map(p.clone(), |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            v
        };
        let n = tx.execute(&format!("DELETE FROM events WHERE {filter}"), p)?;
        for sid in &sessions {
            tx.execute(
                "UPDATE sessions SET event_count =
                    (SELECT COUNT(*) FROM events WHERE session_id = ?1 AND kind != 'usage')
                 WHERE id = ?1",
                [sid],
            )?;
        }
        tx.commit()?;
        Ok((0, n))
    }

    /// Drop everything in `batch` that is out of scope. A session's project and model come from
    /// its stored row overlaid with this batch's patches, so a session is judged on everything
    /// known about it so far.
    fn apply_scope(&self, batch: &mut Batch) -> Result<()> {
        let mut facts: HashMap<String, (String, Option<String>, Option<String>)> = HashMap::new();
        let ids: BTreeSet<&str> = batch
            .sessions
            .iter()
            .map(|p| p.id.as_str())
            .chain(batch.events.iter().map(|e| e.session_id.as_str()))
            .collect();
        {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT agent, cwd, model FROM sessions WHERE id = ?1")?;
            for id in ids {
                if let Some(f) = stmt
                    .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .optional()?
                {
                    facts.insert(id.to_owned(), f);
                }
            }
        }
        for p in &batch.sessions {
            let f = facts
                .entry(p.id.clone())
                .or_insert_with(|| (p.agent.clone(), None, None));
            if p.cwd.is_some() {
                f.1.clone_from(&p.cwd);
            }
            if p.model.is_some() {
                f.2.clone_from(&p.model);
            }
        }
        let scope = &self.scope;
        let on = |id: &str, agent: &str| match facts.get(id) {
            Some((a, cwd, model)) => scope.session_on(id, a, cwd.as_deref(), model.as_deref()),
            None => scope.session_on(id, agent, None, None),
        };
        batch.sessions.retain(|p| on(&p.id, &p.agent));
        batch.events.retain(|e| {
            let cwd = facts.get(&e.session_id).and_then(|f| f.1.as_deref());
            on(&e.session_id, &e.agent)
                && e.payload
                    .get("subagent")
                    .and_then(Value::as_str)
                    .is_none_or(|n| scope.subagent_on_in(&e.agent, n, cwd))
        });
        Ok(())
    }

    /// What can be scoped, with counts: subagents, projects and models seen in recorded data.
    pub fn scope_options(&self) -> Result<ScopeOptions> {
        let mut out = ScopeOptions::default();
        let mut stmt = self.conn.prepare_cached(
            "SELECT agent, json_extract(payload, '$.subagent') AS sa, COUNT(*) FROM events
             WHERE sa IS NOT NULL AND kind != 'usage' GROUP BY agent, sa ORDER BY COUNT(*) DESC",
        )?;
        out.subagents = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT cwd, COUNT(*), COALESCE(SUM(event_count), 0), group_concat(DISTINCT agent), MAX(last_event_at)
             FROM sessions WHERE cwd IS NOT NULL AND cwd != '' GROUP BY cwd ORDER BY MAX(last_event_at) DESC",
        )?;
        out.projects = stmt
            .query_map([], |r| {
                Ok(ProjectOption {
                    path: r.get(0)?,
                    sessions: r.get(1)?,
                    events: r.get(2)?,
                    agents: r
                        .get::<_, Option<String>>(3)?
                        .unwrap_or_default()
                        .split(',')
                        .map(str::to_owned)
                        .collect(),
                    last: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT agent, model, COUNT(*), COALESCE(SUM(event_count), 0) FROM sessions
             WHERE model IS NOT NULL AND model != '' GROUP BY agent, model ORDER BY COUNT(*) DESC",
        )?;
        out.models = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(out)
    }

    /// Permanently delete what was recorded for one scope entry. Returns (sessions, events) removed.
    pub fn purge(&mut self, kind: ScopeKind, value: &str) -> Result<(usize, usize)> {
        match kind {
            ScopeKind::Subagent => {
                let (agent, name) = value.split_once('/').unwrap_or(("", value));
                self.purge_events_where(
                    "agent = ?1 AND json_extract(payload, '$.subagent') = ?2",
                    params![agent, name],
                )
            }
            _ => {
                let sql = match kind {
                    ScopeKind::Agent => "SELECT id FROM sessions WHERE agent = ?1",
                    ScopeKind::Session => "SELECT id FROM sessions WHERE id = ?1",
                    ScopeKind::Model => "SELECT id FROM sessions WHERE model = ?1",
                    // The folder itself or anything inside it (no LIKE: paths may contain % or _).
                    _ => {
                        "SELECT id FROM sessions WHERE cwd = ?1
                          OR substr(cwd, 1, length(?1) + 1) IN (?1 || '/', ?1 || '\\')"
                    }
                };
                let value = if kind == ScopeKind::Project {
                    value.trim_end_matches(['/', '\\'])
                } else {
                    value
                };
                let ids: Vec<String> = {
                    let mut st = self.conn.prepare(sql)?;
                    let v = st
                        .query_map([value], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    v
                };
                self.purge_sessions(&ids)
            }
        }
    }

    /// Delete sessions with their events, search index entries and attention items.
    fn purge_sessions(&mut self, ids: &[String]) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;
        let mut events = 0;
        for id in ids {
            tx.execute(
                "DELETE FROM events_fts WHERE rowid IN (SELECT seq FROM events WHERE session_id = ?1)",
                [id],
            )?;
            events += tx.execute("DELETE FROM events WHERE session_id = ?1", [id])?;
            tx.execute("DELETE FROM attention WHERE session_id = ?1", [id])?;
            tx.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok((ids.len(), events))
    }

    /// Sessions and events stored per agent (for the settings page).
    pub fn agent_counts(&self) -> Result<Vec<(String, i64, i64)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT agent, COUNT(*), COALESCE(SUM(event_count), 0) FROM sessions GROUP BY agent",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Distinct working folders of recorded sessions, most recently active first.
    pub fn session_cwds(&self, limit: i64) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT cwd FROM sessions WHERE cwd IS NOT NULL AND cwd != ''
             GROUP BY cwd ORDER BY MAX(last_event_at) DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- tailer state ----

    pub fn tail_state(&self, path: &str) -> Result<Option<(u64, Value)>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT offset, ctx FROM tail_state WHERE path = ?1")?;
        let r = stmt
            .query_row([path], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        Ok(r.map(|(o, c)| {
            (
                o.max(0) as u64,
                serde_json::from_str(&c).unwrap_or(Value::Null),
            )
        }))
    }

    pub fn set_tail_state(
        &self,
        path: &str,
        adapter: &str,
        offset: u64,
        ctx: &Value,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tail_state (path, adapter, offset, ctx, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET offset = excluded.offset, ctx = excluded.ctx, updated_at = excluded.updated_at",
            params![path, adapter, offset as i64, ctx.to_string(), now],
        )?;
        Ok(())
    }
}

const SESSION_SELECT: &str = "SELECT s.id, s.agent, s.agent_version, s.model, s.cwd, s.git_branch, s.title, s.source_path,
        s.status, s.started_at, s.last_event_at, s.event_count, s.tokens_in, s.tokens_out, s.cache_read, s.cache_write,
        s.context_tokens,
        (SELECT COUNT(*) FROM attention a WHERE a.session_id = s.id AND a.status = 'open')
    FROM sessions s";

/// Create the session row if missing. `last` is 0 when the creating record has no timestamp,
/// so undated metadata (e.g. a title record) never makes an old session look recently active.
fn ensure_session(tx: &Connection, id: &str, agent: &str, started: i64, last: i64) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO sessions (id, agent, started_at, last_event_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, agent, started, last],
    )?;
    Ok(())
}

fn upsert_session(tx: &Connection, p: &SessionPatch, now: i64) -> Result<()> {
    let ts = p.ts.unwrap_or(now);
    ensure_session(tx, &p.id, &p.agent, ts, p.ts.unwrap_or(0))?;
    tx.execute(
        "UPDATE sessions SET
            agent_version = COALESCE(?2, agent_version),
            model         = COALESCE(?3, model),
            cwd           = COALESCE(?4, cwd),
            git_branch    = COALESCE(?5, git_branch),
            title         = CASE WHEN ?9 AND ?6 IS NOT NULL THEN ?6 ELSE COALESCE(title, ?6) END,
            source_path   = COALESCE(?7, source_path),
            started_at    = CASE WHEN ?10 THEN MIN(started_at, ?8) ELSE started_at END
         WHERE id = ?1",
        params![
            p.id,
            p.agent_version,
            p.model,
            p.cwd,
            p.git_branch,
            p.title
                .as_deref()
                .map(|t| crate::truncate_chars(&redact::redact_str(t), 120)),
            p.source_path,
            ts,
            p.replace_title,
            p.ts.is_some()
        ],
    )?;
    if let Some(status) = p.status {
        // Explicit status (hooks) applies only if it is not older than what we know.
        tx.execute(
            "UPDATE sessions SET status = ?2, last_event_at = MAX(last_event_at, ?3) WHERE id = ?1 AND last_event_at <= ?3",
            params![p.id, status.as_str(), ts],
        )?;
    }
    Ok(())
}

/// A live session's context crossed the threshold: raise "run /compact". When it falls back
/// under half of it (the session compacted), resolve the open reminder.
fn context_alert(
    tx: &Connection,
    ev: &Event,
    before: i64,
    after: i64,
    threshold: i64,
    live: bool,
) -> Result<Vec<Attention>> {
    if live && before < threshold && after >= threshold {
        let a = Attention {
            id: format!("{}#{CONTEXT_RULE}:0", ev.id),
            session_id: ev.session_id.clone(),
            event_id: ev.id.clone(),
            agent: ev.agent.clone(),
            rule_id: CONTEXT_RULE.to_owned(),
            severity: Severity::Warn,
            title: "Context is large: run /compact".into(),
            detail: format!(
                "{}K tokens in context. Compacting now keeps the agent focused and cheaper.",
                after / 1000
            ),
            ts: ev.ts,
            status: AttentionStatus::Open,
            auto_resolve: false,
        };
        let n = tx.execute(
            "INSERT OR IGNORE INTO attention (id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'open', 0)",
            params![a.id, a.session_id, a.event_id, a.agent, a.rule_id, a.severity.as_str(), a.title, a.detail, a.ts],
        )?;
        return Ok(if n == 1 { vec![a] } else { vec![] });
    }
    if before >= threshold / 2 && after < threshold / 2 {
        let mut stmt = tx.prepare_cached(
            "UPDATE attention SET status = 'resolved'
             WHERE session_id = ?1 AND rule_id = ?2 AND status = 'open'
             RETURNING id, session_id, event_id, agent, rule_id, severity, title, detail, ts, status, auto_resolve",
        )?;
        let rows = stmt
            .query_map(params![ev.session_id, CONTEXT_RULE], attention_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(rows);
    }
    Ok(vec![])
}

fn apply_event_to_session(tx: &Connection, ev: &Event) -> Result<()> {
    if ev.kind == EventKind::Usage {
        let u: Usage = serde_json::from_value(ev.payload.clone()).unwrap_or_default();
        tx.execute(
            "UPDATE sessions SET tokens_in = tokens_in + ?2, tokens_out = tokens_out + ?3,
                cache_read = cache_read + ?4, cache_write = cache_write + ?5,
                context_tokens = CASE WHEN ?6 > 0 AND ?7 >= last_event_at THEN ?6 ELSE context_tokens END
             WHERE id = ?1",
            params![ev.session_id, u.input, u.output, u.cache_read, u.cache_write, u.context, ev.ts],
        )?;
        return Ok(());
    }
    let status = ev.kind.implied_status().map(|s| s.as_str());
    tx.execute(
        "UPDATE sessions SET
            event_count   = event_count + 1,
            started_at    = MIN(started_at, ?2),
            status        = CASE WHEN ?2 >= last_event_at AND ?3 IS NOT NULL THEN ?3 ELSE status END,
            last_event_at = MAX(last_event_at, ?2)
         WHERE id = ?1",
        params![ev.session_id, ev.ts, status],
    )?;
    Ok(())
}

/// Flatten string leaves of the payload for full-text indexing (bounded).
fn searchable_text(v: &Value) -> String {
    fn walk(v: &Value, out: &mut String) {
        if out.len() > 32_000 {
            return;
        }
        match v {
            Value::String(s) => {
                out.push_str(s);
                out.push('\n');
            }
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut s = String::new();
    walk(v, &mut s);
    s
}

/// Turn free text into a safe FTS5 query: every term quoted, prefix-matched.
fn to_fts_query(q: &str) -> String {
    q.split_whitespace()
        .map(|t| t.replace('"', ""))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn event_from_row(r: &Row) -> rusqlite::Result<Event> {
    let kind: String = r.get(6)?;
    let payload: String = r.get(8)?;
    let severity: String = r.get(9)?;
    Ok(Event {
        seq: r.get(0)?,
        id: r.get(1)?,
        session_id: r.get(2)?,
        agent: r.get(3)?,
        parent_id: r.get(4)?,
        ts: r.get(5)?,
        kind: EventKind::parse(&kind).unwrap_or(EventKind::ToolCall),
        summary: r.get(7)?,
        payload: serde_json::from_str(&payload).unwrap_or(Value::Null),
        severity: Severity::parse(&severity),
    })
}

fn session_from_row(r: &Row) -> rusqlite::Result<Session> {
    let status: String = r.get(8)?;
    Ok(Session {
        id: r.get(0)?,
        agent: r.get(1)?,
        agent_version: r.get(2)?,
        model: r.get(3)?,
        cwd: r.get(4)?,
        git_branch: r.get(5)?,
        title: r.get(6)?,
        source_path: r.get(7)?,
        status: SessionStatus::parse(&status),
        started_at: r.get(9)?,
        last_event_at: r.get(10)?,
        event_count: r.get(11)?,
        tokens_in: r.get(12)?,
        tokens_out: r.get(13)?,
        cache_read: r.get(14)?,
        cache_write: r.get(15)?,
        context_tokens: r.get(16)?,
        open_attention: r.get(17)?,
    })
}

fn attention_from_row(r: &Row) -> rusqlite::Result<Attention> {
    let severity: String = r.get(5)?;
    let status: String = r.get(9)?;
    Ok(Attention {
        id: r.get(0)?,
        session_id: r.get(1)?,
        event_id: r.get(2)?,
        agent: r.get(3)?,
        rule_id: r.get(4)?,
        severity: Severity::parse(&severity),
        title: r.get(6)?,
        detail: r.get(7)?,
        ts: r.get(8)?,
        status: AttentionStatus::parse(&status),
        auto_resolve: r.get(10)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(id: &str, ts: i64, kind: EventKind, summary: &str, payload: Value) -> Event {
        Event::new(id, "s1", "test", ts, kind, summary, payload)
    }

    #[test]
    fn scope_filters_ingest_and_purge_removes_data() {
        let mut st = Store::open_in_memory().unwrap();
        let mut p1 = SessionPatch::new("s1", "test");
        p1.cwd = Some("/work/secret/app".into());
        let mut p2 = SessionPatch::new("s2", "test");
        p2.cwd = Some("/work/open".into());
        p2.model = Some("small".into());
        st.set_scope(ScopeKind::Project, "/work/secret", false)
            .unwrap();
        st.set_scope(ScopeKind::Subagent, "test/Explore", false)
            .unwrap();
        let b = Batch {
            sessions: vec![p1, p2],
            events: vec![
                ev("a", 1, EventKind::Prompt, "needle in secret", json!({})),
                Event::new(
                    "b",
                    "s2",
                    "test",
                    2,
                    EventKind::Prompt,
                    "needle open",
                    json!({}),
                ),
                Event::new(
                    "c",
                    "s2",
                    "test",
                    3,
                    EventKind::AssistantMessage,
                    "explored",
                    json!({"subagent": "Explore"}),
                ),
                Event::new(
                    "d",
                    "s2",
                    "test",
                    4,
                    EventKind::AssistantMessage,
                    "planned",
                    json!({"subagent": "Plan"}),
                ),
            ],
        };
        let o = st.ingest(b, 0).unwrap();
        let ids: Vec<_> = o.events.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["b", "d"], "excluded project and subagent dropped");
        assert!(st.session("s1").unwrap().is_none());

        // Scope persists across reopen of the same connection state.
        assert!(st.load_scope().unwrap().project_excluded("/work/secret/x"));

        // Muting stops new events for that session only.
        st.set_scope(ScopeKind::Session, "s2", false).unwrap();
        let o = st
            .ingest(
                Batch {
                    sessions: vec![],
                    events: vec![Event::new(
                        "e",
                        "s2",
                        "test",
                        5,
                        EventKind::Prompt,
                        "later",
                        json!({}),
                    )],
                },
                0,
            )
            .unwrap();
        assert!(o.events.is_empty());
        st.set_scope(ScopeKind::Session, "s2", true).unwrap();

        // Options and purge
        let opts = st.scope_options().unwrap();
        assert_eq!(
            opts.subagents,
            vec![("test".to_owned(), "Plan".to_owned(), 1)]
        );
        assert_eq!(opts.models[0].1, "small");
        assert_eq!(st.purge(ScopeKind::Subagent, "test/Plan").unwrap(), (0, 1));
        assert_eq!(st.session("s2").unwrap().unwrap().event_count, 1);
        assert_eq!(st.purge(ScopeKind::Project, "/work/open/").unwrap().0, 1);
        assert!(st.session("s2").unwrap().is_none());
        assert!(
            st.search("needle", 10).unwrap().is_empty(),
            "search index purged too"
        );
    }

    #[test]
    fn activity_buckets_and_recent_feed() {
        let mut st = Store::open_in_memory().unwrap();
        let t0 = 3_600_000 * 1000; // bucket-aligned
        let b = Batch {
            sessions: vec![SessionPatch::new("s1", "test")],
            events: vec![
                ev("p", t0, EventKind::Prompt, "go", json!({})),
                ev("c1", t0 + 10, EventKind::CommandExec, "ls", json!({})),
                ev(
                    "c2",
                    t0 + 3_600_000,
                    EventKind::CommandExec,
                    "ls",
                    json!({}),
                ),
                ev("r", t0 + 3_600_001, EventKind::ToolResult, "ok", json!({})),
                ev(
                    "u",
                    t0 + 3_600_002,
                    EventKind::Usage,
                    "",
                    json!({"input": 1}),
                ),
            ],
        };
        st.ingest(b, t0).unwrap();
        let rows = st.activity(t0, 3_600_000).unwrap();
        let n = |t: i64, k: &str| {
            rows.iter()
                .find(|r| r.t == t && r.kind == k)
                .map(|r| r.n)
                .unwrap_or(0)
        };
        assert_eq!(n(t0, "prompt"), 1);
        assert_eq!(n(t0, "command_exec"), 1);
        assert_eq!(n(t0 + 3_600_000, "command_exec"), 1);
        assert!(rows.iter().all(|r| r.kind != "usage"));

        let feed = st.recent_events(10).unwrap();
        let ids: Vec<_> = feed.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["c2", "c1", "p"], "newest first, no results or usage");
    }

    #[test]
    fn ingest_is_idempotent_and_updates_session() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 1_000_000_000;
        let mut p = SessionPatch::new("s1", "test");
        p.model = Some("m".into());
        p.title = Some("fix the bug".into());
        let b = Batch {
            sessions: vec![p],
            events: vec![
                ev(
                    "a",
                    now,
                    EventKind::Prompt,
                    "fix the bug",
                    json!({"text": "fix the bug"}),
                ),
                ev(
                    "b",
                    now + 1,
                    EventKind::CommandExec,
                    "cargo test",
                    json!({"command": "cargo test"}),
                ),
                ev(
                    "u",
                    now + 2,
                    EventKind::Usage,
                    "",
                    json!({"input": 10, "output": 5, "context": 100}),
                ),
            ],
        };
        let o1 = st.ingest(b.clone(), now).unwrap();
        assert_eq!(o1.events.len(), 3);
        let o2 = st.ingest(b, now).unwrap();
        assert!(o2.events.is_empty(), "re-ingest must be a no-op");

        let s = st.session("s1").unwrap().unwrap();
        assert_eq!(s.event_count, 2);
        assert_eq!(s.tokens_in, 10);
        assert_eq!(s.tokens_out, 5);
        assert_eq!(s.context_tokens, 100);
        assert_eq!(s.title.as_deref(), Some("fix the bug"));
        assert_eq!(
            st.events("s1", None, 100).unwrap().len(),
            2,
            "usage hidden from timeline"
        );
    }

    #[test]
    fn undated_patch_does_not_make_history_look_live() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 10_000_000_000;
        let old = now - 86_400_000;
        let mut title = SessionPatch::new("s1", "test");
        title.title = Some("t".into());
        title.replace_title = true;
        st.ingest(
            Batch {
                sessions: vec![title],
                events: vec![
                    ev("a", old, EventKind::Prompt, "p", json!({})),
                    ev("b", old + 1, EventKind::Idle, "done", json!({})),
                ],
            },
            now,
        )
        .unwrap();
        let s = st.session("s1").unwrap().unwrap();
        assert_eq!(s.last_event_at, old + 1);
        assert_eq!(s.started_at, old);
        assert_eq!(s.status, SessionStatus::Idle);
    }

    #[test]
    fn redacts_before_storing_and_searches() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 1_000_000_000;
        st.ingest(
            Batch {
                sessions: vec![],
                events: vec![ev(
                    "a",
                    now,
                    EventKind::CommandExec,
                    "export OPENAI_API_KEY=sk-abcdefghijklmnopqrstuvwxyz123",
                    json!({"command": "export OPENAI_API_KEY=sk-abcdefghijklmnopqrstuvwxyz123 && deploy"}),
                )],
            },
            now,
        )
        .unwrap();
        let e = &st.events("s1", None, 10).unwrap()[0];
        assert!(!e.summary.contains("sk-abc"));
        assert!(!e.payload.to_string().contains("sk-abc"));
        assert_eq!(st.search("deploy", 10).unwrap().len(), 1);
        assert!(st.search("sk-abcdefghij", 10).unwrap().is_empty());
        assert!(st.search("\"unbalanced", 10).is_ok());
    }

    #[test]
    fn questions_raise_their_own_alerts_and_clear() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 10_000_000_000;
        let q = json!([{ "question": "Which DB?", "options": [{ "label": "Postgres" }] }]);
        let one = |st: &mut Store, e: Event| {
            st.ingest(
                Batch {
                    sessions: vec![],
                    events: vec![e],
                },
                now,
            )
            .unwrap()
        };
        let o = one(
            &mut st,
            ev(
                "a",
                now,
                EventKind::AssistantMessage,
                "Asks: Which DB?",
                json!({ "questions": q, "blocking": false }),
            ),
        );
        assert_eq!(o.attention[0].rule_id, crate::question::ASYNC_QUESTION_RULE);
        assert_eq!(o.attention[0].severity, Severity::High);
        assert_eq!(o.attention[0].detail, "Which DB? (Postgres)");
        // The agent keeps working: the async question stays open...
        let o = one(
            &mut st,
            ev("t", now + 1, EventKind::ToolResult, "ok", json!({})),
        );
        assert!(o.attention.is_empty());
        // ...until the user's next prompt.
        let o = one(
            &mut st,
            ev("p", now + 2, EventKind::Prompt, "Postgres", json!({})),
        );
        assert_eq!(o.attention[0].status, AttentionStatus::Resolved);

        let o = one(
            &mut st,
            ev(
                "b",
                now + 3,
                EventKind::PermissionRequest,
                "Asks: Which DB?",
                json!({ "questions": q, "blocking": true }),
            ),
        );
        assert_eq!(o.attention[0].rule_id, crate::question::QUESTION_RULE);
        assert_eq!(o.attention[0].severity, Severity::High);
        assert_eq!(o.attention[0].title, "Asking you a question");
    }

    #[test]
    fn attention_live_only_and_auto_resolves() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 10_000_000_000;
        // Old history: no attention.
        st.ingest(
            Batch {
                sessions: vec![],
                events: vec![ev(
                    "old",
                    now - LIVE_WINDOW_MS - 1,
                    EventKind::PermissionRequest,
                    "Bash",
                    json!({}),
                )],
            },
            now,
        )
        .unwrap();
        assert!(st
            .attention(Some(AttentionStatus::Open), 10)
            .unwrap()
            .is_empty());

        let o = st
            .ingest(
                Batch {
                    sessions: vec![],
                    events: vec![ev(
                        "p",
                        now,
                        EventKind::PermissionRequest,
                        "Bash: rm x",
                        json!({}),
                    )],
                },
                now,
            )
            .unwrap();
        assert_eq!(o.attention.len(), 1);
        assert_eq!(
            st.session("s1").unwrap().unwrap().status,
            SessionStatus::Waiting
        );

        let o = st
            .ingest(
                Batch {
                    sessions: vec![],
                    events: vec![ev("r", now + 5, EventKind::ToolResult, "ok", json!({}))],
                },
                now,
            )
            .unwrap();
        assert_eq!(o.attention[0].status, AttentionStatus::Resolved);
        assert_eq!(
            st.session("s1").unwrap().unwrap().status,
            SessionStatus::Working
        );
    }

    #[test]
    fn risky_command_raises_critical() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 1_000_000_000;
        let o = st
            .ingest(
                Batch {
                    sessions: vec![],
                    events: vec![ev(
                        "x",
                        now,
                        EventKind::CommandExec,
                        "rm -rf ~",
                        json!({"command": "rm -rf ~"}),
                    )],
                },
                now,
            )
            .unwrap();
        assert_eq!(o.attention[0].severity, Severity::Critical);
        assert_eq!(o.events[0].severity, Severity::Critical);
    }

    #[test]
    fn reader_connection_sees_the_writers_events() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("fleetperch.db");
        let mut w = Store::open(&db).unwrap();
        let ev = Event::new("e1", "s1", "codex", 1, EventKind::Prompt, "hi", json!({}));
        w.ingest(
            Batch {
                sessions: vec![],
                events: vec![ev],
            },
            1,
        )
        .unwrap();
        let r = Store::open_reader(&db).unwrap();
        let got = r
            .events_filtered(&EventFilter {
                session_id: "s1",
                limit: i64::MAX,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(got.len(), 1);
        // It is read-only.
        assert!(r.conn.execute("DELETE FROM events", []).is_err());
    }

    #[test]
    fn two_live_sessions_editing_one_file_raise_a_warning() {
        let mut st = Store::open_in_memory().unwrap();
        let now = 1_000_000_000;
        let edit = |id: &str, session: &str, agent: &str, ts: i64| {
            Event::new(
                id,
                session,
                agent,
                ts,
                EventKind::FileEdit,
                "Edit /repo/a.rs",
                json!({ "tool": "Edit", "path": "/repo/a.rs" }),
            )
        };
        let batch = |events| Batch {
            sessions: vec![],
            events,
        };
        let first = st
            .ingest(
                // s2 is already running when s1 edits: the two sessions overlap.
                batch(vec![
                    Event::new(
                        "p2",
                        "s2",
                        "codex",
                        now - 120_000,
                        EventKind::Prompt,
                        "go",
                        json!({}),
                    ),
                    edit("e1", "s1", "claude_code", now - 60_000),
                ]),
                now,
            )
            .unwrap();
        assert!(first.attention.is_empty());
        let second = st
            .ingest(batch(vec![edit("e2", "s2", "codex", now)]), now)
            .unwrap();
        let hit: Vec<_> = second
            .attention
            .iter()
            .filter(|a| a.rule_id == crate::rules::FILE_CONFLICT_RULE)
            .collect();
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].severity, Severity::Warn);
        assert_eq!(hit[0].session_id, "s2");
        // Re-reading the same events (a restart, or hook + log) adds nothing.
        let again = st
            .ingest(batch(vec![edit("e2", "s2", "codex", now)]), now)
            .unwrap();
        assert!(again.attention.is_empty());
        let open = st.attention(Some(AttentionStatus::Open), 100).unwrap();
        assert_eq!(
            open.iter()
                .filter(|a| a.rule_id == crate::rules::FILE_CONFLICT_RULE)
                .count(),
            1
        );
    }

    #[test]
    fn settings_round_trip_and_survive_bad_json() {
        let mut st = Store::open_in_memory().unwrap();
        assert_eq!(st.setting::<serde_json::Value>("k").unwrap(), None);
        st.set_setting("k", &serde_json::json!({ "a": 1 })).unwrap();
        st.set_setting("k", &serde_json::json!({ "a": 2 })).unwrap();
        assert_eq!(
            st.setting::<serde_json::Value>("k").unwrap(),
            Some(serde_json::json!({ "a": 2 }))
        );
        assert_eq!(st.setting::<u32>("k").unwrap(), None);
    }

    #[test]
    fn context_reminder_fires_once_on_crossing_and_clears_after_compact() {
        let mut st = Store::open_in_memory().unwrap();
        st.set_context_alert(1000).unwrap();
        let now = 10_000_000;
        let usage = |id: &str, ts: i64, ctx: i64| {
            ev(
                id,
                ts,
                EventKind::Usage,
                "",
                json!({ "output": 1, "context": ctx }),
            )
        };
        let mut b = Batch::default();
        b.events.push(usage("u1", now - 3, 600));
        b.events.push(usage("u2", now - 2, 1200));
        b.events.push(usage("u3", now - 1, 1500));
        let out = st.ingest(b, now).unwrap();
        let raised: Vec<_> = out
            .attention
            .iter()
            .filter(|a| a.rule_id == CONTEXT_RULE)
            .collect();
        assert_eq!(raised.len(), 1, "once per crossing");
        assert_eq!(raised[0].event_id, "u2");

        // After /compact the context falls under half the threshold: the reminder resolves.
        let mut b = Batch::default();
        b.events.push(usage("u4", now, 300));
        let out = st.ingest(b, now).unwrap();
        assert!(out
            .attention
            .iter()
            .any(|a| a.rule_id == CONTEXT_RULE && a.status == AttentionStatus::Resolved));

        // Off: nothing is raised.
        st.set_context_alert(0).unwrap();
        let mut b = Batch::default();
        b.events.push(usage("u5", now + 1, 5000));
        assert!(st.ingest(b, now + 1).unwrap().attention.is_empty());

        // History (outside the live window) never raises it.
        st.set_context_alert(1000).unwrap();
        let mut b = Batch::default();
        b.events
            .push(ev("v1", 1, EventKind::Usage, "", json!({ "context": 10 })));
        b.events.push(ev(
            "v2",
            2,
            EventKind::Usage,
            "",
            json!({ "context": 9000 }),
        ));
        let out = st.ingest(b, now).unwrap();
        assert!(out
            .attention
            .iter()
            .all(|a| a.rule_id != CONTEXT_RULE || a.ts > 2));
    }
}
