//! Local HTTP + WebSocket server. Bound to 127.0.0.1 only.
//! Defenses: Host allow-list (DNS rebinding), Origin check (cross-site requests),
//! per-install token for mutating endpoints (injected into the served dashboard page).

use crate::tailer::lock;
use crate::{desktop_notify, ui};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fleetperch_adapters::Adapter;
use fleetperch_core::store::{EventFilter, IngestOutcome, Store};
use fleetperch_core::{brand, now_ms, AttentionStatus, Batch, LiveMessage, Severity};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    pub live: broadcast::Sender<Arc<str>>,
    pub token: String,
    pub port: u16,
    pub notify: bool,
    pub adapters: Vec<Box<dyn Adapter>>,
    last_notified: Mutex<HashMap<String, i64>>,
}

pub type Shared = Arc<AppState>;

impl AppState {
    pub fn new(store: Arc<Mutex<Store>>, token: String, port: u16, notify: bool) -> Self {
        let (live, _) = broadcast::channel(4096);
        Self {
            store,
            live,
            token,
            port,
            notify,
            adapters: fleetperch_adapters::all(),
            last_notified: Mutex::new(HashMap::new()),
        }
    }

    /// Broadcast an ingest outcome to dashboards and raise desktop notifications.
    pub fn publish(&self, out: IngestOutcome) {
        if out.is_empty() {
            return;
        }
        let send = |m: LiveMessage| {
            if let Ok(s) = serde_json::to_string(&m) {
                let _ = self.live.send(Arc::from(s));
            }
        };
        for s in out.sessions {
            send(LiveMessage::Session(s));
        }
        for e in out.events {
            if e.kind != fleetperch_core::EventKind::Usage {
                send(LiveMessage::Event(e));
            }
        }
        for a in out.attention {
            if self.notify && a.status == AttentionStatus::Open && a.severity >= Severity::High {
                self.maybe_notify(&a);
            }
            send(LiveMessage::Attention(a));
        }
    }

    fn maybe_notify(&self, a: &fleetperch_core::Attention) {
        // At most one notification per session every 15 s.
        let now = now_ms();
        let mut last = self.last_notified.lock().unwrap_or_else(|e| e.into_inner());
        if last.get(&a.session_id).is_some_and(|&t| now - t < 15_000) {
            return;
        }
        last.insert(a.session_id.clone(), now);
        let name = self
            .adapters
            .iter()
            .find(|x| x.id() == a.agent)
            .map(|x| x.display_name())
            .unwrap_or(&a.agent);
        desktop_notify::send(a, name);
    }
}

pub fn router(state: Shared) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", get(session))
        .route("/sessions/{id}/events", get(events))
        .route("/sessions/{id}/summary", get(summary))
        .route("/events/{id}", get(event))
        .route("/attention", get(attention))
        .route("/attention/dismiss-all", post(dismiss_all))
        .route("/attention/{id}/{action}", post(set_attention))
        .route("/search", get(search))
        .route("/usage", get(usage))
        .route("/activity", get(activity))
        .route("/events/recent", get(recent_events))
        .route("/agents", get(agents))
        .route("/hooks/{agent}", post(hook));
    Router::new()
        .nest("/api", api)
        .route("/ws", get(ws))
        .fallback(ui::serve)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Reject requests whose Host is not us (DNS rebinding) or whose Origin is foreign (CSRF),
/// and require the token on every non-GET request.
async fn guard(State(st): State<Shared>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let allowed_hosts = [
        format!("127.0.0.1:{}", st.port),
        format!("localhost:{}", st.port),
        format!("[::1]:{}", st.port),
    ];
    let host_ok = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|h| allowed_hosts.iter().any(|a| a == h));
    if !host_ok {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
        let ok = allowed_hosts
            .iter()
            .any(|a| origin == format!("http://{a}"));
        if !ok {
            return (StatusCode::FORBIDDEN, "bad origin").into_response();
        }
    }
    if req.method() != axum::http::Method::GET {
        let tok = headers
            .get(brand::TOKEN_HEADER)
            .and_then(|t| t.to_str().ok());
        if tok != Some(st.token.as_str()) {
            return (StatusCode::UNAUTHORIZED, "missing or bad token").into_response();
        }
    }
    next.run(req).await
}

type ApiResult = Result<Response, ApiError>;

pub struct ApiError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        Self(e.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        tracing::warn!("api error: {:#}", self.0);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "internal error" })),
        )
            .into_response()
    }
}

/// Run a store query off the async runtime.
async fn with_store<T: Send + 'static>(
    st: &Shared,
    f: impl FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let store = st.store.clone();
    Ok(tokio::task::spawn_blocking(move || f(&mut lock(&store))).await??)
}

async fn health(State(st): State<Shared>) -> Json<Value> {
    Json(
        json!({ "ok": true, "name": brand::NAME, "version": env!("CARGO_PKG_VERSION"), "port": st.port }),
    )
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}

async fn sessions(State(st): State<Shared>, Query(q): Query<Limit>) -> ApiResult {
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);
    Ok(Json(with_store(&st, move |s| s.sessions(limit)).await?).into_response())
}

async fn session(State(st): State<Shared>, Path(id): Path<String>) -> ApiResult {
    match with_store(&st, move |s| s.session(&id)).await? {
        Some(s) => Ok(Json(s).into_response()),
        None => Ok(StatusCode::NOT_FOUND.into_response()),
    }
}

#[derive(Deserialize)]
struct EventsQuery {
    before: Option<i64>,
    limit: Option<i64>,
    /// Only events at or after this time (epoch ms).
    from: Option<i64>,
    /// Only events at or before this time (epoch ms).
    to: Option<i64>,
    /// `1`: summaries and small flags only; load an event in full with `/api/events/{id}`.
    light: Option<u8>,
}

async fn events(
    State(st): State<Shared>,
    Path(id): Path<String>,
    Query(q): Query<EventsQuery>,
) -> ApiResult {
    let limit = q.limit.unwrap_or(500).clamp(1, 5000);
    let rows = with_store(&st, move |s| {
        s.events_filtered(&EventFilter {
            session_id: &id,
            before_seq: q.before,
            from_ts: q.from,
            to_ts: q.to,
            limit,
            light: q.light == Some(1),
        })
    })
    .await?;
    Ok(Json(rows).into_response())
}

async fn summary(State(st): State<Shared>, Path(id): Path<String>) -> ApiResult {
    Ok(Json(with_store(&st, move |s| s.session_summary(&id)).await?).into_response())
}

async fn event(State(st): State<Shared>, Path(id): Path<String>) -> ApiResult {
    match with_store(&st, move |s| s.event(&id)).await? {
        Some((event, result)) => {
            Ok(Json(json!({ "event": event, "result": result })).into_response())
        }
        None => Ok(StatusCode::NOT_FOUND.into_response()),
    }
}

#[derive(Deserialize)]
struct AttentionQuery {
    status: Option<String>,
    limit: Option<i64>,
}

async fn attention(State(st): State<Shared>, Query(q): Query<AttentionQuery>) -> ApiResult {
    let status = match q.status.as_deref() {
        Some("all") => None,
        Some(s) => Some(AttentionStatus::parse(s)),
        None => Some(AttentionStatus::Open),
    };
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);
    Ok(Json(with_store(&st, move |s| s.attention(status, limit)).await?).into_response())
}

async fn set_attention(
    State(st): State<Shared>,
    Path((id, action)): Path<(String, String)>,
) -> ApiResult {
    let status = match action.as_str() {
        "dismiss" => AttentionStatus::Dismissed,
        "resolve" => AttentionStatus::Resolved,
        "reopen" => AttentionStatus::Open,
        _ => return Ok(StatusCode::BAD_REQUEST.into_response()),
    };
    match with_store(&st, move |s| s.set_attention_status(&id, status)).await? {
        Some(a) => {
            st.publish(IngestOutcome {
                attention: vec![a.clone()],
                ..Default::default()
            });
            Ok(Json(a).into_response())
        }
        None => Ok(StatusCode::NOT_FOUND.into_response()),
    }
}

async fn dismiss_all(State(st): State<Shared>) -> ApiResult {
    let n = with_store(&st, |s| s.dismiss_all(None)).await?;
    let _ = st.live.send(Arc::from(r#"{"type":"resync"}"#));
    Ok(Json(json!({ "dismissed": n })).into_response())
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    limit: Option<i64>,
}

async fn search(State(st): State<Shared>, Query(q): Query<SearchQuery>) -> ApiResult {
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    Ok(Json(with_store(&st, move |s| s.search(&q.q, limit)).await?).into_response())
}

#[derive(Deserialize)]
struct UsageQuery {
    days: Option<i64>,
}

async fn usage(State(st): State<Shared>, Query(q): Query<UsageQuery>) -> ApiResult {
    let days = q.days.unwrap_or(30).clamp(1, 365);
    Ok(Json(with_store(&st, move |s| s.usage(days, now_ms())).await?).into_response())
}

#[derive(Deserialize)]
struct ActivityQuery {
    /// Window length in hours (default 24, max 90 days).
    hours: Option<i64>,
    /// Bucket size in minutes (default 60).
    bucket: Option<i64>,
}

async fn activity(State(st): State<Shared>, Query(q): Query<ActivityQuery>) -> ApiResult {
    let hours = q.hours.unwrap_or(24).clamp(1, 24 * 90);
    let bucket_ms = q.bucket.unwrap_or(60).clamp(1, 24 * 60) * 60_000;
    let since = now_ms() - hours * 3_600_000;
    Ok(Json(with_store(&st, move |s| s.activity(since, bucket_ms)).await?).into_response())
}

async fn recent_events(State(st): State<Shared>, Query(q): Query<Limit>) -> ApiResult {
    let limit = q.limit.unwrap_or(100).clamp(1, 1000);
    Ok(Json(with_store(&st, move |s| s.recent_events(limit)).await?).into_response())
}

async fn agents(State(st): State<Shared>) -> Json<Value> {
    Json(Value::Array(
        st.adapters
            .iter()
            .map(|a| json!({ "id": a.id(), "name": a.display_name(), "detected": a.detect() }))
            .collect(),
    ))
}

/// Hook payloads from `fleetperch hook <agent>`.
async fn hook(State(st): State<Shared>, Path(agent): Path<String>, body: Bytes) -> ApiResult {
    let Some(adapter) = st.adapters.iter().find(|a| a.id() == agent) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let batch: Batch = adapter.handle_hook(&payload, now_ms());
    let out = with_store(&st, move |s| s.ingest(batch, now_ms())).await?;
    st.publish(out);
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn ws(State(st): State<Shared>, upgrade: WebSocketUpgrade, _h: HeaderMap) -> Response {
    upgrade.on_upgrade(move |socket| client(socket, st))
}

async fn client(mut socket: WebSocket, st: Shared) {
    let mut rx = st.live.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => {
                    if socket.send(Message::Text(text.as_ref().into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    // Client fell behind: tell it to refetch instead of silently dropping.
                    if socket.send(Message::Text(r#"{"type":"resync"}"#.into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
}
