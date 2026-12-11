//! `POST /api/ingest`: already-normalized sessions and events from `fleetperch run`.
//! Token-protected like every POST. Only `run:` agents and `run-` sessions are accepted, so this
//! path can't be used to write into the sessions of agents FleetPerch reads itself.

use crate::server::{with_store, ApiResult, Shared};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use fleetperch_core::{now_ms, truncate_chars, Batch, Event, SessionPatch};
use serde::Deserialize;

pub const AGENT_PREFIX: &str = "run:";
pub const SESSION_PREFIX: &str = "run-";
/// Largest accepted request body (axum's default, set explicitly so the wrapper's per-request
/// cap in `run::report` stays below it).
pub const MAX_BODY: usize = 2 * 1024 * 1024;
const MAX_EVENTS: usize = 500;
const MAX_SUMMARY: usize = 500;
const MAX_ID: usize = 128;

#[derive(Debug, Deserialize)]
struct Body {
    #[serde(default)]
    sessions: Vec<SessionPatch>,
    #[serde(default)]
    events: Vec<Event>,
}

pub async fn ingest(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let Ok(body) = serde_json::from_slice::<Body>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let Some(mut batch) = validate(body) else {
        return Ok(StatusCode::UNPROCESSABLE_ENTITY.into_response());
    };
    batch.events.retain(|e| st.monitored(&e.agent));
    batch.sessions.retain(|s| st.monitored(&s.agent));
    if batch.is_empty() {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let now = now_ms();
    let out = with_store(&st, move |s| s.ingest(batch, now)).await?;
    st.publish(out);
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn valid_agent(a: &str) -> bool {
    a.strip_prefix(AGENT_PREFIX).is_some_and(|name| {
        !name.is_empty()
            && name.len() <= 40
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    })
}

fn valid_session(id: &str) -> bool {
    id.starts_with(SESSION_PREFIX)
        && id.len() <= MAX_ID
        && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The batch to store, or `None` if anything in it is outside what `fleetperch run` sends.
fn validate(body: Body) -> Option<Batch> {
    if body.events.len() > MAX_EVENTS || body.sessions.len() > 4 {
        return None;
    }
    for s in &body.sessions {
        if !valid_agent(&s.agent) || !valid_session(&s.id) || s.source_path.is_some() {
            return None;
        }
    }
    let mut events = body.events;
    for e in &mut events {
        let id_ok =
            e.id.strip_prefix(e.session_id.as_str())
                .is_some_and(|rest| rest.starts_with(':'))
                && e.id.len() <= MAX_ID;
        if !valid_agent(&e.agent) || !valid_session(&e.session_id) || !id_ok {
            return None;
        }
        // Store-assigned; and keep one-line summaries one line.
        e.seq = 0;
        e.parent_id = None;
        e.summary = truncate_chars(&e.summary, MAX_SUMMARY);
    }
    Some(Batch {
        sessions: body.sessions,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_core::EventKind;

    fn body(agent: &str, sid: &str, eid: &str) -> Body {
        Body {
            sessions: vec![SessionPatch::new(sid, agent)],
            events: vec![Event::new(
                eid,
                sid,
                agent,
                1,
                EventKind::Prompt,
                "x".repeat(900),
                serde_json::Value::Null,
            )],
        }
    }

    #[test]
    fn accepts_run_sessions_only() {
        let b = validate(body("run:aider", "run-1-2", "run-1-2:0")).expect("valid");
        assert_eq!(b.events[0].summary.chars().count(), MAX_SUMMARY + 1);
        assert!(validate(body("claude-code", "run-1-2", "run-1-2:0")).is_none());
        assert!(validate(body("run:aider", "abc", "abc:0")).is_none());
        assert!(validate(body("run:", "run-1", "run-1:0")).is_none());
        assert!(validate(body("run:a b", "run-1", "run-1:0")).is_none());
        // Event ids must belong to their session.
        assert!(validate(body("run:aider", "run-1-2", "run-9:0")).is_none());
    }

    #[test]
    fn parses_what_the_wrapper_sends() {
        let ev = Event::new(
            "run-1-2:0",
            "run-1-2",
            "run:x",
            5,
            EventKind::SessionStart,
            "Started x",
            serde_json::json!({ "command": "x" }),
        );
        let wire = serde_json::json!({ "sessions": [SessionPatch::new("run-1-2", "run:x")], "events": [ev] });
        let parsed: Body = serde_json::from_value(wire).expect("parses");
        assert_eq!(validate(parsed).map(|b| b.events.len()), Some(1));
    }

    #[tokio::test]
    async fn body_limit_is_explicit() {
        use tower::ServiceExt;
        let store = fleetperch_core::store::Store::open_in_memory().expect("store");
        let st = std::sync::Arc::new(crate::server::AppState::new(
            std::sync::Arc::new(std::sync::Mutex::new(store)),
            "tok".into(),
            "ui-secret".into(),
            7420,
            false,
            3,
        ));
        let send = |body: Vec<u8>| {
            let req = axum::http::Request::post("/api/ingest")
                .header("host", "127.0.0.1:7420")
                .header("content-type", "application/json")
                .header(fleetperch_core::brand::TOKEN_HEADER, "tok")
                .body(axum::body::Body::from(body))
                .expect("request");
            crate::server::router(st.clone()).oneshot(req)
        };
        let over = send(vec![b' '; MAX_BODY + 1]).await.expect("response");
        assert_eq!(over.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let ok = send(b"{}".to_vec()).await.expect("response");
        assert_eq!(ok.status(), StatusCode::NO_CONTENT);
    }
}
