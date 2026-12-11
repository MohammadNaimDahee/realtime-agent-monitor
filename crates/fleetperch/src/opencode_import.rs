//! OpenCode history, read from its database (`opencode.db`) strictly read-only.
//!
//! Rows are replayed through the OpenCode adapter as the same envelopes the plugin sends live,
//! so an imported part and the live event for it get one ID and never show twice. The database
//! is opened with `SQLITE_OPEN_READ_ONLY` and `query_only`; FleetPerch never writes to it.
//! Tables read (observed in OpenCode 2.0.26): `session`, `message`, `part`, each with a JSON
//! `data` column for messages and parts. A schema change makes the import fail with a warning.

use anyhow::{Context, Result};
use fleetperch_adapters::opencode;
use fleetperch_core::store::{IngestOutcome, Store};
use fleetperch_core::{now_ms, Batch};
use rusqlite::{params, Connection, OpenFlags};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// A turn that ended this recently may still be running: the live plugin reports its end.
const LIVE_MARGIN_MS: i64 = 120_000;

pub struct ImportStats {
    pub sessions: usize,
    pub outcome: IngestOutcome,
}

fn open(db: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("opening {} read-only", db.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    conn.pragma_update(None, "query_only", true)?;
    Ok(conn)
}

/// Import sessions updated since `since_ms` into the store.
pub fn import(store: &Mutex<Store>, db: &Path, since_ms: i64) -> Result<ImportStats> {
    let conn = open(db)?;
    let now = now_ms();
    let mut sessions = conn.prepare(
        "SELECT id, parent_id, slug, directory, title, version, time_created, time_updated
         FROM session WHERE time_updated >= ?1 ORDER BY time_updated",
    )?;
    let mut rows = Vec::new();
    let mut query = sessions.query(params![since_ms])?;
    while let Some(r) = query.next()? {
        // A row with unexpected types is skipped, not fatal.
        let Some(id) = text(r, 0) else { continue };
        rows.push(json!({
            "id": id,
            "parentID": text(r, 1),
            "slug": text(r, 2),
            "directory": text(r, 3),
            "title": text(r, 4),
            "version": text(r, 5),
            "time": { "created": int(r, 6), "updated": int(r, 7) },
        }));
    }
    drop(query);

    let mut stats = ImportStats {
        sessions: 0,
        outcome: IngestOutcome::default(),
    };
    for info in rows {
        let batch = match session_batch(&conn, &info, now) {
            Ok(b) => b,
            Err(e) => {
                tracing::debug!("OpenCode session {} skipped: {e:#}", info["id"]);
                continue;
            }
        };
        stats.sessions += 1;
        let out = crate::tailer::lock(store).ingest(batch, now)?;
        stats.outcome.events.extend(out.events);
        stats.outcome.attention.extend(out.attention);
        stats.outcome.sessions.extend(out.sessions);
    }
    Ok(stats)
}

struct Msg {
    role: String,
    model: Option<String>,
}

/// Envelopes for one session, in order, normalized into one batch.
fn session_batch(conn: &Connection, info: &Value, now: i64) -> Result<Batch> {
    let sid = info["id"].as_str().unwrap_or_default();
    let created = info["time"]["created"].as_i64().unwrap_or(now);
    let mut envelopes = vec![envelope(
        sid,
        created,
        json!({ "type": "session.created", "properties": { "sessionID": sid, "info": info } }),
        &[],
    )];

    let mut messages: HashMap<String, Msg> = HashMap::new();
    // The newest assistant message of each user turn (by parent), finished or not.
    let mut turn_end: HashMap<String, TurnEnd> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT id, time_created, data FROM message WHERE session_id = ?1 ORDER BY time_created, id",
    )?;
    let mut rows = stmt.query(params![sid])?;
    while let Some(r) = rows.next()? {
        let (Some(id), Some(ts), Some(mut data)) =
            (text(r, 0), int(r, 1), text(r, 2).as_deref().and_then(parse))
        else {
            continue;
        };
        data["id"] = json!(id);
        data["sessionID"] = json!(sid);
        let role = data["role"].as_str().unwrap_or_default().to_owned();
        let model = data["modelID"]
            .as_str()
            .or_else(|| data["model"]["modelID"].as_str())
            .map(str::to_owned);
        if role == "assistant" {
            if let Some(parent) = data["parentID"].as_str() {
                // OpenCode writes one assistant message per step; a step that ended in tool
                // calls is followed by another, so the turn is not finished there.
                let done = data["time"]["completed"]
                    .as_i64()
                    .filter(|_| data["finish"].as_str() != Some("tool-calls"));
                let newer = turn_end.get(parent).is_none_or(|e| ts >= e.ts);
                if newer {
                    turn_end.insert(
                        parent.to_owned(),
                        TurnEnd {
                            ts,
                            id: id.clone(),
                            done,
                        },
                    );
                }
            }
        }
        envelopes.push(envelope(
            sid,
            ts,
            json!({ "type": "message.updated", "properties": { "sessionID": sid, "info": data } }),
            &[("role", json!(role)), ("model", json!(model))],
        ));
        messages.insert(id, Msg { role, model });
    }

    let mut stmt = conn.prepare(
        "SELECT id, message_id, time_created, data FROM part WHERE session_id = ?1 ORDER BY time_created, id",
    )?;
    let mut rows = stmt.query(params![sid])?;
    while let Some(r) = rows.next()? {
        let (Some(id), Some(message_id), Some(ts), Some(mut part)) = (
            text(r, 0),
            text(r, 1),
            int(r, 2),
            text(r, 3).as_deref().and_then(parse),
        ) else {
            continue;
        };
        part["id"] = json!(id);
        part["sessionID"] = json!(sid);
        part["messageID"] = json!(message_id);
        let mut extra = Vec::new();
        if let Some(m) = messages.get(&message_id) {
            extra.push(("role", json!(m.role)));
            extra.push(("model", json!(m.model)));
        }
        envelopes.push(envelope(
            sid,
            ts,
            json!({ "type": "message.part.updated", "properties": { "sessionID": sid, "part": part } }),
            &extra,
        ));
    }

    for end in turn_end.into_values() {
        if let Some(done) = end.done.filter(|d| *d < now - LIVE_MARGIN_MS) {
            envelopes.push(envelope(
                sid,
                done,
                json!({ "type": "session.idle", "properties": { "sessionID": sid } }),
                &[("last_message_id", json!(end.id))],
            ));
        }
    }

    let mut batch = Batch::default();
    for e in &envelopes {
        batch.extend(opencode::normalize(e, now));
    }
    batch.events.sort_by_key(|e| e.ts);
    Ok(batch)
}

struct TurnEnd {
    ts: i64,
    id: String,
    /// When the turn finished; `None` while it is still running.
    done: Option<i64>,
}

/// A text column, or `None` when it is NULL or of another type.
fn text(r: &rusqlite::Row, i: usize) -> Option<String> {
    r.get::<_, Option<String>>(i).ok().flatten()
}

/// An integer column (a REAL is truncated), or `None`.
fn int(r: &rusqlite::Row, i: usize) -> Option<i64> {
    match r.get::<_, rusqlite::types::Value>(i).ok()? {
        rusqlite::types::Value::Integer(n) => Some(n),
        rusqlite::types::Value::Real(f) => Some(f as i64),
        _ => None,
    }
}

fn parse(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(Value::is_object)
}

fn envelope(sid: &str, ts: i64, event: Value, extra: &[(&str, Value)]) -> Value {
    let mut e =
        json!({ "source": "opencode-db", "v": 1, "ts": ts, "session_id": sid, "event": event });
    for (k, v) in extra {
        if !v.is_null() {
            e[*k] = v.clone();
        }
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a small database with OpenCode's table layout (only the columns read).
    fn fixture_db(path: &Path, t0: i64) {
        let c = Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, project_id TEXT, parent_id TEXT, slug TEXT NOT NULL,
               directory TEXT NOT NULL, title TEXT NOT NULL, version TEXT NOT NULL,
               time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, time_created INTEGER NOT NULL,
               time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
               time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
        )
        .unwrap();
        c.execute(
            "INSERT INTO session VALUES ('ses_1', 'prj', NULL, 'calm-fox', '/w/demo', 'Rename the config flag', '2.0.26', ?1, ?2)",
            params![t0, t0 + 9_000],
        )
        .unwrap();
        let msg = |id: &str, ts: i64, data: Value| {
            c.execute(
                "INSERT INTO message VALUES (?1, 'ses_1', ?2, ?2, ?3)",
                params![id, ts, data.to_string()],
            )
            .unwrap();
        };
        msg(
            "msg_u",
            t0 + 1,
            json!({ "role": "user", "time": { "created": t0 + 1 }, "agent": "build",
            "model": { "providerID": "p", "modelID": "model-a" } }),
        );
        msg(
            "msg_a",
            t0 + 2,
            json!({ "role": "assistant", "parentID": "msg_u", "modelID": "model-a",
            "time": { "created": t0 + 2, "completed": t0 + 8_000 }, "path": { "cwd": "/w/demo", "root": "/w/demo" },
            "tokens": { "input": 10, "output": 5, "reasoning": 0, "cache": { "read": 0, "write": 0 } }, "cost": 0 }),
        );
        let part = |id: &str, mid: &str, ts: i64, data: Value| {
            c.execute(
                "INSERT INTO part VALUES (?1, ?2, 'ses_1', ?3, ?3, ?4)",
                params![id, mid, ts, data.to_string()],
            )
            .unwrap();
        };
        part(
            "prt_1",
            "msg_u",
            t0 + 1,
            json!({ "type": "text", "text": "Rename --verbose to --debug" }),
        );
        part(
            "prt_2",
            "msg_a",
            t0 + 3,
            json!({ "type": "tool", "tool": "bash", "callID": "c1",
            "state": { "status": "completed", "input": { "command": "rg verbose" }, "output": "src/cli.rs", "title": "rg",
                "metadata": { "exit": 0 }, "time": { "start": t0 + 3, "end": t0 + 4 } } }),
        );
        part(
            "prt_3",
            "msg_a",
            t0 + 5,
            json!({ "type": "text", "text": "Done.", "time": { "start": t0 + 5, "end": t0 + 6 } }),
        );
        part(
            "prt_4",
            "msg_a",
            t0 + 7,
            json!({ "type": "step-finish", "reason": "stop", "cost": 0,
            "tokens": { "input": 10, "output": 5, "reasoning": 0, "cache": { "read": 0, "write": 0 } } }),
        );
        part("prt_bad", "msg_a", t0 + 7, json!("not an object"));
        // A second turn still running: its first step ended in tool calls.
        msg(
            "msg_u2",
            t0 + 20,
            json!({ "role": "user", "time": { "created": t0 + 20 } }),
        );
        msg(
            "msg_b",
            t0 + 21,
            json!({ "role": "assistant", "parentID": "msg_u2", "finish": "tool-calls",
            "time": { "created": t0 + 21, "completed": t0 + 22 } }),
        );
        // A row of the wrong type is skipped, not fatal.
        c.execute(
            "INSERT INTO message VALUES ('msg_odd', 'ses_1', ?1, ?1, 42)",
            params![t0 + 23],
        )
        .unwrap();
    }

    #[test]
    fn imports_history_read_only_and_matches_live_ids() {
        let dir = std::env::temp_dir().join(format!("fp-oc-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("opencode.db");
        let t0 = now_ms() - 3_600_000;
        fixture_db(&db, t0);
        let before = std::fs::read(&db).unwrap();

        let store = Mutex::new(Store::open_in_memory().unwrap());
        let stats = import(&store, &db, t0 - 1).unwrap();
        assert_eq!(stats.sessions, 1);
        let kinds: Vec<&str> = stats
            .outcome
            .events
            .iter()
            .map(|e| e.kind.as_str())
            .collect();
        assert_eq!(
            kinds,
            [
                "session_start",
                "prompt",
                "command_exec",
                "tool_result",
                "assistant_message",
                "usage",
                "idle"
            ]
        );
        // The same ids the plugin's live events get.
        let ids: Vec<&str> = stats.outcome.events.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&"oc:ses_1:tool:c1"));
        assert!(ids.contains(&"oc:ses_1:idle:msg_a"));
        assert!(
            !ids.iter().any(|i| i.contains("idle:msg_b")),
            "a turn still in tool calls is not finished"
        );
        let s = crate::tailer::lock(&store)
            .session("ses_1")
            .unwrap()
            .unwrap();
        assert_eq!(s.title.as_deref(), Some("Rename the config flag"));
        assert_eq!(s.model.as_deref(), Some("model-a"));
        assert_eq!(s.cwd.as_deref(), Some("/w/demo"));
        assert_eq!(s.status, fleetperch_core::SessionStatus::Idle);

        // Importing again adds nothing, and the database file is unchanged.
        let again = import(&store, &db, t0 - 1).unwrap();
        assert!(again.outcome.events.is_empty());
        assert_eq!(std::fs::read(&db).unwrap(), before);
        // Nothing older than the window.
        assert_eq!(import(&store, &db, t0 + 60_000).unwrap().sessions, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
