//! Local HTTP + WebSocket server. Bound to 127.0.0.1 only.
//! Defenses: Host allow-list (DNS rebinding), Origin check (cross-site requests), and
//! authentication on every `/api` and `/ws` request: the per-install token header (programs) or
//! the dashboard cookie (browsers, see [`crate::auth`]).

use crate::approvals::{self, ApprovalPrefs, Approvals, Decision, PendingView};
use crate::tailer::lock;
use crate::{auth, desktop_notify, export, otlp, remote_notify, ui};
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::DefaultBodyLimit;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fleetperch_adapters::Adapter;
use fleetperch_core::scope::ScopeKind;
use fleetperch_core::store::{EventFilter, IngestOutcome, Store};
use fleetperch_core::{brand, now_ms, AttentionStatus, Batch, LiveMessage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::broadcast;

pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    pub live: broadcast::Sender<Arc<str>>,
    pub token: String,
    /// Value of the dashboard cookie (see [`crate::auth`]).
    pub ui_secret: String,
    /// One-time sign-in links handed out by `fleetperch open`.
    pub nonces: auth::Nonces,
    pub port: u16,
    /// `false` when started with `--no-notify`: overrides the user's preference.
    pub notify_allowed: bool,
    notify_prefs: RwLock<NotifyPrefs>,
    /// Permission prompts waiting for an answer from the dashboard.
    pub approvals: Approvals,
    approval_prefs: RwLock<ApprovalPrefs>,
    /// Opt-in ntfy / webhook / Slack / Discord notifications.
    pub remote: remote_notify::Remote,
    pub adapters: Vec<Box<dyn Adapter>>,
    /// Agents the user switched off in settings (mirrors the store).
    disabled: RwLock<BTreeSet<String>>,
    /// How far back to catch up when an agent is switched back on.
    pub import_days: u64,
    last_notified: Mutex<HashMap<String, i64>>,
    /// When each session last asked a question (to drop the duplicate Notification hook).
    last_question: Mutex<HashMap<String, i64>>,
    /// Signalled by `POST /api/shutdown` (`fleetperch stop`).
    pub shutdown: tokio::sync::Notify,
    /// The database file, for read-only side connections (exports).
    pub db_path: std::sync::OnceLock<std::path::PathBuf>,
    /// Admission control for the OTLP receiver (see [`otlp::limit`]).
    pub otlp_permits: tokio::sync::Semaphore,
}

pub type Shared = Arc<AppState>;

impl AppState {
    pub fn new(
        store: Arc<Mutex<Store>>,
        token: String,
        ui_secret: String,
        port: u16,
        notify: bool,
        import_days: u64,
    ) -> Self {
        let (live, _) = broadcast::channel(4096);
        let (disabled, notify_prefs, approval_prefs, remote_prefs) = {
            let s = lock(&store);
            let prefs = s.setting(NOTIFY_KEY).ok().flatten().unwrap_or_default();
            let ap = s
                .setting(approvals::PREFS_KEY)
                .ok()
                .flatten()
                .unwrap_or_default();
            let remote = s
                .setting(remote_notify::PREFS_KEY)
                .ok()
                .flatten()
                .unwrap_or_default();
            (s.scope().agents_off.clone(), prefs, ap, remote)
        };
        Self {
            disabled: RwLock::new(disabled),
            import_days,
            store,
            live,
            token,
            ui_secret,
            nonces: auth::Nonces::default(),
            port,
            notify_allowed: notify,
            notify_prefs: RwLock::new(notify_prefs),
            approvals: Approvals::default(),
            approval_prefs: RwLock::new(approval_prefs),
            remote: remote_notify::Remote::new(remote_prefs),
            adapters: fleetperch_adapters::all(),
            last_notified: Mutex::new(HashMap::new()),
            last_question: Mutex::new(HashMap::new()),
            shutdown: tokio::sync::Notify::new(),
            db_path: std::sync::OnceLock::new(),
            otlp_permits: tokio::sync::Semaphore::new(otlp::MAX_CONCURRENT),
        }
    }

    /// Whether the user wants this agent monitored.
    pub fn monitored(&self, agent: &str) -> bool {
        !self
            .disabled
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(agent)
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
        self.cancel_answered_prompts(&out.events);
        for e in out.events {
            if e.kind != fleetperch_core::EventKind::Usage {
                send(LiveMessage::Event(e));
            }
        }
        for a in out.attention {
            if a.status == AttentionStatus::Open {
                self.maybe_notify(&a);
            }
            send(LiveMessage::Attention(a));
        }
    }

    pub fn approval_prefs(&self) -> ApprovalPrefs {
        *self
            .approval_prefs
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// A prompt answered in the terminal stops waiting for the dashboard: the session started a
    /// new turn or finished one, or the very tool that was waiting produced its result.
    fn cancel_answered_prompts(&self, events: &[fleetperch_core::Event]) {
        use fleetperch_core::EventKind as K;
        for e in events {
            if !self.approvals.has_session(&e.session_id) {
                continue;
            }
            match e.kind {
                K::Prompt | K::Idle | K::SessionEnd => {
                    self.approvals.session_moved_on(&e.session_id, e.ts);
                }
                K::ToolResult => {
                    let Some(parent) = e.parent_id.as_deref() else {
                        continue;
                    };
                    let call = lock(&self.store).event(parent).ok().flatten();
                    if let Some((call, _)) = call {
                        for p in self.approvals.list() {
                            if p.session_id == e.session_id
                                && e.ts > p.created
                                && same_call(&call.payload, &p.tool, &p.input)
                            {
                                self.approvals.drop_one(&p.id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn notify_prefs(&self) -> NotifyPrefs {
        *self.notify_prefs.read().unwrap_or_else(|e| e.into_inner())
    }

    /// Needs-you alerts (high and critical) always notify; "finished" only when opted in.
    fn should_notify(&self, a: &fleetperch_core::Attention) -> bool {
        let prefs = self.notify_prefs();
        self.notify_allowed && prefs.enabled && remote_notify::triggers(a, prefs.on_finish)
    }

    fn maybe_notify(&self, a: &fleetperch_core::Attention) {
        let desktop = self.should_notify(a);
        let remote = self.notify_allowed && self.remote.wants(a);
        if !desktop && !remote {
            return;
        }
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
        if desktop {
            desktop_notify::send(a, name);
        }
        if remote {
            self.remote.send(a, name);
        }
    }
}

pub fn router(state: Shared) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/auth/link", post(auth::link))
        .route("/auth/check", get(auth::check))
        .route("/shutdown", post(shutdown))
        .route("/sessions", get(sessions))
        .route("/sessions/{id}", get(session))
        .route("/sessions/{id}/events", get(events))
        .route("/sessions/{id}/summary", get(summary))
        .route("/sessions/{id}/tools", get(session_tools))
        .route("/sessions/{id}/export", get(export_session))
        .route("/events/{id}", get(event))
        .route("/attention", get(attention))
        .route("/attention/dismiss-all", post(dismiss_all))
        .route("/attention/{id}/{action}", post(set_attention))
        .route("/search", get(search))
        .route("/usage", get(usage))
        .route("/activity", get(activity))
        .route("/events/recent", get(recent_events))
        .route("/agents", get(agents))
        .route("/settings", get(settings))
        .route("/subagents/counts", get(subagent_counts))
        .route("/settings/project", get(project_settings))
        .route("/approvals", get(list_approvals))
        .route("/approvals/settings", post(set_approval_prefs))
        .route("/approvals/{id}", post(decide_approval))
        .route("/notifications", post(set_notifications))
        .route("/notifications/test", post(test_notification))
        .route("/scope", post(set_scope))
        .route("/scope/purge", post(purge_scope))
        .route("/hooks/{agent}", post(hook))
        .route(
            "/ingest",
            post(crate::ingest::ingest).layer(DefaultBodyLimit::max(crate::ingest::MAX_BODY)),
        )
        .merge(remote_notify::routes());
    // OTLP/HTTP receiver for agents' OpenTelemetry exporters (see `otlp.rs`).
    let otlp = Router::new()
        .route("/logs", post(otlp::logs))
        .route("/traces", post(otlp::traces))
        .route("/metrics", post(otlp::metrics))
        .layer(DefaultBodyLimit::max(otlp::MAX_BODY))
        .layer(middleware::from_fn_with_state(state.clone(), otlp::limit));
    Router::new()
        .nest("/api", api)
        .nest("/v1", otlp)
        .route("/ws", get(ws))
        .route("/auth", get(auth::sign_in))
        .fallback(ui::serve)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Reject requests whose Host is not us (DNS rebinding) or whose Origin is foreign (CSRF), and
/// require the token header or the dashboard cookie for all data (`/api/*`, `/ws`) and every
/// non-GET request. The page and its static assets hold no secrets and are served to anyone
/// who passes the Host check.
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
    let path = req.uri().path();
    if otlp::PATHS.contains(&path) {
        // Agents' OTLP exporters never send an Origin; only browsers do, so any request with one
        // is refused outright. The token comes as a header set through the exporter's
        // configuration (`OTEL_EXPORTER_OTLP_HEADERS`).
        if headers.contains_key(header::ORIGIN) {
            return (StatusCode::FORBIDDEN, "bad origin").into_response();
        }
        if req.method() != axum::http::Method::POST {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        if !auth::has_token(headers, &st.token) {
            return (StatusCode::UNAUTHORIZED, "missing or bad token").into_response();
        }
        return next.run(req).await;
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()) {
        let ok = allowed_hosts
            .iter()
            .any(|a| origin == format!("http://{a}"));
        if !ok {
            return (StatusCode::FORBIDDEN, "bad origin").into_response();
        }
    }
    let ok = match access(req.method(), path) {
        Access::Public => true,
        Access::TokenOnly => auth::has_token(headers, &st.token),
        Access::Signed => auth::authorized(&st, headers),
    };
    if !ok {
        return (StatusCode::UNAUTHORIZED, "missing or bad credentials").into_response();
    }
    next.run(req).await
}

#[derive(Debug, PartialEq, Eq)]
enum Access {
    /// The page, its assets, the sign-in link target and the liveness probe.
    Public,
    /// Only programs that can read the data directory (minting sign-in links).
    TokenOnly,
    /// The token header or the dashboard cookie.
    Signed,
}

fn access(method: &axum::http::Method, path: &str) -> Access {
    let get = method == axum::http::Method::GET || method == axum::http::Method::HEAD;
    if path == "/api/auth/link" {
        return Access::TokenOnly;
    }
    // `/api/health` says only that this is FleetPerch and which version: `fleetperch status`,
    // `start` and the desktop app probe it before they know which data directory is in use.
    if get && (path == "/api/health" || path == "/auth") {
        return Access::Public;
    }
    if path == "/ws" || path == "/api" || path.starts_with("/api/") || !get {
        return Access::Signed;
    }
    Access::Public
}

pub(crate) type ApiResult = Result<Response, ApiError>;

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
pub(crate) async fn with_store<T: Send + 'static>(
    st: &Shared,
    f: impl FnOnce(&mut Store) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let store = st.store.clone();
    Ok(tokio::task::spawn_blocking(move || f(&mut lock(&store))).await??)
}

/// Used by `fleetperch stop` / `restart` / `update`. Needs auth like every POST.
async fn shutdown(State(st): State<Shared>) -> StatusCode {
    st.shutdown.notify_one();
    StatusCode::ACCEPTED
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
    /// Only activity inside this subagent run.
    subagent: Option<String>,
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
            subagent_run: q.subagent.as_deref(),
        })
    })
    .await?;
    Ok(Json(rows).into_response())
}

/// `{ session_id: { "n": launches, "last": ts } }` for the session list.
async fn subagent_counts(State(st): State<Shared>) -> ApiResult {
    let rows = with_store(&st, |s| s.subagent_counts()).await?;
    let map: serde_json::Map<String, Value> = rows
        .into_iter()
        .map(|(id, n, last)| (id, json!({ "n": n, "last": last })))
        .collect();
    Ok(Json(map).into_response())
}

async fn summary(State(st): State<Shared>, Path(id): Path<String>) -> ApiResult {
    Ok(Json(with_store(&st, move |s| s.session_summary(&id)).await?).into_response())
}

#[derive(Deserialize)]
struct ExportQuery {
    format: Option<export::Format>,
}

/// One session as a Markdown or JSON download (events were redacted before storage).
async fn export_session(
    State(st): State<Shared>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult {
    let format = q.format.unwrap_or(export::Format::Md);
    // A whole session can be large: read it on its own read-only connection so hooks and
    // tailers never wait on the shared store while it loads.
    let loaded = match st.db_path.get().cloned() {
        Some(db) => tokio::task::spawn_blocking(move || {
            export::load(&fleetperch_core::store::Store::open_reader(&db)?, &id)
        })
        .await
        .map_err(anyhow::Error::from)??,
        None => with_store(&st, move |s| export::load(s, &id)).await?,
    };
    let Some((session, events)) = loaded else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let name = export::file_name(&session.id, format);
    let body = tokio::task::spawn_blocking(move || export::render(format, &session, &events))
        .await
        .map_err(anyhow::Error::from)??;
    Ok((
        [
            (header::CONTENT_TYPE, format.content_type().to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
        ],
        body,
    )
        .into_response())
}

/// Tools the agent and each subagent run could use in this session (from its logs).
async fn session_tools(State(st): State<Shared>, Path(id): Path<String>) -> ApiResult {
    let Some(sess) = with_store(&st, move |s| s.session(&id)).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let Some(src) = sess.source_path.map(std::path::PathBuf::from) else {
        return Ok(Json(Value::Null).into_response());
    };
    let st2 = st.clone();
    let tools = tokio::task::spawn_blocking(move || {
        st2.adapters
            .iter()
            .find(|a| a.id() == sess.agent)
            .and_then(|a| a.session_tools(&src))
    })
    .await
    .map_err(anyhow::Error::from)?;
    Ok(Json(tools).into_response())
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
            .map(|a| json!({ "id": a.id(), "name": a.display_name(), "detected": a.detect(), "enabled": st.monitored(a.id()) }))
            .collect(),
    ))
}

/// Everything the settings page shows: the monitoring scope and what can be scoped.
async fn settings(State(st): State<Shared>) -> ApiResult {
    let (counts, options, scope, muted) = with_store(&st, |s| {
        let scope = s.scope().clone();
        let mut muted = Vec::new();
        for id in &scope.sessions_muted {
            if let Some(x) = s.session(id)? {
                muted.push(x);
            }
        }
        Ok((s.agent_counts()?, s.scope_options()?, scope, muted))
    })
    .await?;
    let home = dirs_home();
    let agents: Vec<Value> = st
        .adapters
        .iter()
        .map(|a| {
            let (sessions, events) = counts
                .iter()
                .find(|(id, _, _)| id == a.id())
                .map(|(_, s, e)| (*s, *e))
                .unwrap_or((0, 0));
            // Subagents seen in recorded data, plus ones defined but not yet used.
            let mut subs: Vec<Value> = options
                .subagents
                .iter()
                .filter(|(ag, _, _)| ag == a.id())
                .map(|(_, name, n)| json!({ "name": name, "events": n, "defined": false }))
                .collect();
            for name in a.known_subagents() {
                match subs.iter_mut().find(|x| x["name"] == name.as_str()) {
                    Some(x) => x["defined"] = json!(true),
                    None => subs.push(json!({ "name": name, "events": 0, "defined": true })),
                }
            }
            for key in &scope.subagents_off {
                if let Some(name) = key.strip_prefix(&format!("{}/", a.id())) {
                    if !subs.iter().any(|x| x["name"] == name) {
                        subs.push(json!({ "name": name, "events": 0, "defined": false }));
                    }
                }
            }
            for x in subs.iter_mut() {
                let name = x["name"].as_str().unwrap_or_default().to_owned();
                x["monitored"] = json!(scope.subagent_on(a.id(), &name));
            }
            json!({
                "id": a.id(),
                "name": a.display_name(),
                "detected": a.detect(),
                "enabled": scope.agent_on(a.id()),
                "log_roots": a.log_roots().iter().map(|r| tilde(&r.to_string_lossy(), home.as_deref())).collect::<Vec<_>>(),
                "sessions": sessions,
                "events": events,
                "subagents": subs,
            })
        })
        .collect();
    let mut projects: Vec<Value> = options
        .projects
        .iter()
        .map(|p| {
            json!({
                "path": p.path, "display": tilde(&p.path, home.as_deref()),
                "sessions": p.sessions, "events": p.events, "agents": p.agents, "last": p.last,
                "monitored": !scope.project_excluded(&p.path),
                "excluded_by_rule": scope.projects_off.contains(p.path.trim_end_matches(['/', '\\'])),
                "rules": scope.project_rules.get(p.path.trim_end_matches(['/', '\\'])).map_or(0, |r| r.agents_off.len() + r.subagents_off.len()),
            })
        })
        .collect();
    // Excluded folders that have no recorded sessions (e.g. added by hand).
    for path in &scope.projects_off {
        if !options
            .projects
            .iter()
            .any(|p| p.path.trim_end_matches(['/', '\\']) == path)
        {
            projects.push(json!({
                "path": path, "display": tilde(path, home.as_deref()), "sessions": 0, "events": 0,
                "agents": [], "last": 0, "monitored": false, "excluded_by_rule": true,
            }));
        }
    }
    let mut models: Vec<Value> = options
        .models
        .iter()
        .map(|(agent, model, sessions, events)| {
            json!({ "agent": agent, "model": model, "sessions": sessions, "events": events,
                    "monitored": !scope.models_off.contains(model) })
        })
        .collect();
    for m in &scope.models_off {
        if !options.models.iter().any(|(_, x, _, _)| x == m) {
            models.push(
                json!({ "agent": "", "model": m, "sessions": 0, "events": 0, "monitored": false }),
            );
        }
    }
    let muted_ids: Vec<&String> = scope.sessions_muted.iter().collect();
    Ok(Json(json!({
        "agents": agents,
        "projects": projects,
        "models": models,
        "muted_sessions": muted,
        "muted_ids": muted_ids,
        "version": env!("CARGO_PKG_VERSION"),
        "port": st.port,
        "notifications": notifications_json(&st),
        "approvals": approvals_json(&st),
        "import_days": st.import_days,
    }))
    .into_response())
}

#[derive(Deserialize)]
struct ProjectQuery {
    path: String,
}

/// Agents and subagents for one project: what ran there, what the project defines itself
/// (e.g. `<project>/.claude/agents`), and whether each is monitored there.
async fn project_settings(State(st): State<Shared>, Query(q): Query<ProjectQuery>) -> ApiResult {
    let path = fleetperch_core::scope::normalize_dir(&q.path);
    if path.is_empty() {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    }
    let p2 = path.clone();
    let (act, scope) = with_store(&st, move |s| {
        Ok((s.project_activity(&p2)?, s.scope().clone()))
    })
    .await?;
    let own = scope.project_rules.get(&path).cloned().unwrap_or_default();
    let dir = std::path::Path::new(&path);
    let agents: Vec<Value> = st
        .adapters
        .iter()
        .map(|a| {
            let id = a.id();
            let (sessions, events) = act
                .agents
                .iter()
                .find(|(x, _, _)| x == id)
                .map(|(_, s, e)| (*s, *e))
                .unwrap_or((0, 0));
            // Subagents: defined by this project, seen here, defined by the user, or switched
            // off here; each listed once.
            let mut subs: Vec<Value> = Vec::new();
            let mut add = |name: &str, source: &str, events: i64| match subs
                .iter_mut()
                .find(|x| x["name"] == name)
            {
                Some(x) => {
                    if events > 0 {
                        x["events"] = json!(events);
                    }
                }
                None => subs.push(json!({ "name": name, "source": source, "events": events })),
            };
            for n in a.project_subagents(dir) {
                add(&n, "project", 0);
            }
            for (_, n, e) in act.subagents.iter().filter(|(x, _, _)| x == id) {
                add(n, "seen", *e);
            }
            for n in a.known_subagents() {
                add(&n, "user", 0);
            }
            for key in &own.subagents_off {
                if let Some(n) = key.strip_prefix(&format!("{id}/")) {
                    add(n, "seen", 0);
                }
            }
            for x in subs.iter_mut() {
                let name = x["name"].as_str().unwrap_or_default().to_owned();
                let key = fleetperch_core::scope::Scope::subagent_key(id, &name);
                x["global_on"] = json!(!scope.subagents_off.contains(&key));
                x["off_here"] = json!(own.subagents_off.contains(&key));
                x["monitored"] = json!(scope.subagent_on_in(id, &name, Some(&path)));
            }
            json!({
                "id": id,
                "name": a.display_name(),
                "sessions": sessions,
                "events": events,
                "global_on": scope.agent_on(id),
                "off_here": own.agents_off.contains(id),
                "monitored": scope.agent_on_in(id, Some(&path)),
                "subagents": subs,
            })
        })
        .collect();
    Ok(
        Json(json!({ "path": path, "excluded": scope.project_excluded(&path), "agents": agents }))
            .into_response(),
    )
}

const NOTIFY_KEY: &str = "notify.prefs";

/// The user's desktop-notification choices, saved in the settings table.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifyPrefs {
    /// Notify when something needs you (approvals, risky commands, secret files).
    pub enabled: bool,
    /// Also notify when an agent finishes its turn.
    pub on_finish: bool,
}

impl Default for NotifyPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            on_finish: false,
        }
    }
}

fn notifications_json(st: &AppState) -> Value {
    let p = st.notify_prefs();
    let context_alert = lock(&st.store).context_alert();
    json!({
        "context_alert": context_alert,
        "context_choices": CONTEXT_CHOICES,
        "enabled": p.enabled,
        "on_finish": p.on_finish,
        // Started with --no-notify: the switches are saved but nothing is shown.
        "disabled_by_flag": !st.notify_allowed,
        "supported": desktop_notify::SUPPORTED,
    })
}

#[derive(Deserialize)]
struct NotifyChange {
    enabled: Option<bool>,
    on_finish: Option<bool>,
    /// "Run /compact" threshold in tokens; 0 turns it off.
    context_alert: Option<i64>,
}

/// Thresholds offered for the "run /compact" reminder (0: off).
const CONTEXT_CHOICES: &[i64] = &[0, 150_000, 200_000, 250_000, 300_000];

/// Turn desktop notifications on or off, and choose whether "finished" notifies.
async fn set_notifications(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let Ok(c) = serde_json::from_slice::<NotifyChange>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let mut next = st.notify_prefs();
    if let Some(v) = c.enabled {
        next.enabled = v;
    }
    if let Some(v) = c.on_finish {
        next.on_finish = v;
    }
    if let Some(v) = c.context_alert {
        if !CONTEXT_CHOICES.contains(&v) {
            return Ok(StatusCode::BAD_REQUEST.into_response());
        }
        with_store(&st, move |s| s.set_context_alert(v)).await?;
    }
    with_store(&st, move |s| s.set_setting(NOTIFY_KEY, &next)).await?;
    *st.notify_prefs.write().unwrap_or_else(|e| e.into_inner()) = next;
    Ok(Json(notifications_json(&st)).into_response())
}

/// Show a sample notification so the user can check that the OS lets FleetPerch through.
async fn test_notification(State(st): State<Shared>) -> ApiResult {
    if !st.notify_allowed || !desktop_notify::SUPPORTED {
        return Ok(StatusCode::CONFLICT.into_response());
    }
    desktop_notify::send_text(
        &format!("{} · test", brand::NAME),
        "Notifications work. You'll see alerts like this when an agent needs you.",
    );
    Ok(Json(json!({ "ok": true })).into_response())
}

#[derive(Deserialize)]
struct ScopeChange {
    kind: ScopeKind,
    value: String,
    /// `true`: monitor it; `false`: switch it off / exclude / mute.
    monitored: bool,
    /// Apply only inside this project folder (agents and subagents only).
    #[serde(default)]
    project: Option<String>,
}

/// Include or exclude an agent, subagent, project, model or session.
async fn set_scope(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let Ok(c) = serde_json::from_slice::<ScopeChange>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    if let Some(project) = c.project.filter(|p| !p.trim().is_empty()) {
        if !matches!(c.kind, ScopeKind::Agent | ScopeKind::Subagent) || c.value.is_empty() {
            return Ok(StatusCode::BAD_REQUEST.into_response());
        }
        let (kind, value, on) = (c.kind, c.value, c.monitored);
        let scope = with_store(&st, move |s| {
            s.set_project_scope(&project, kind, &value, on)
        })
        .await?;
        return Ok(Json(scope).into_response());
    }
    let agent_idx = (c.kind == ScopeKind::Agent)
        .then(|| st.adapters.iter().position(|a| a.id() == c.value))
        .flatten();
    if c.kind == ScopeKind::Agent && agent_idx.is_none() {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let was_on = st.monitored(&c.value);
    let (kind, value, on) = (c.kind, c.value.clone(), c.monitored);
    let scope = with_store(&st, move |s| s.set_scope(kind, &value, on)).await?;
    *st.disabled.write().unwrap_or_else(|e| e.into_inner()) = scope.agents_off.clone();
    if let (Some(i), true, false) = (agent_idx, c.monitored, was_on) {
        // Catch up on what was written while the agent was off, as on first start.
        let st2 = st.clone();
        tokio::spawn(async move {
            let age = std::time::Duration::from_secs(st2.import_days * 86_400);
            crate::scan_adapter(&st2, i, Some(age)).await;
        });
    }
    Ok(Json(scope).into_response())
}

#[derive(Deserialize)]
struct PurgeRequest {
    kind: ScopeKind,
    value: String,
    /// Only what was recorded inside this project folder (agents and subagents only).
    #[serde(default)]
    project: Option<String>,
}

/// Permanently delete what was recorded for one agent, subagent, project, model or session.
async fn purge_scope(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let Ok(r) = serde_json::from_slice::<PurgeRequest>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    if r.value.trim().is_empty() {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    }
    let (sessions, events) = match r.project.filter(|p| !p.trim().is_empty()) {
        Some(project) => {
            if !matches!(r.kind, ScopeKind::Agent | ScopeKind::Subagent) {
                return Ok(StatusCode::BAD_REQUEST.into_response());
            }
            with_store(&st, move |s| s.purge_in_project(&project, r.kind, &r.value)).await?
        }
        None => with_store(&st, move |s| s.purge(r.kind, &r.value)).await?,
    };
    let _ = st.live.send(Arc::from(r#"{"type":"resync"}"#));
    Ok(Json(json!({ "sessions_removed": sessions, "events_removed": events })).into_response())
}

fn dirs_home() -> Option<String> {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
}

fn tilde(p: &str, home: Option<&str>) -> String {
    match home {
        Some(h) if !h.is_empty() && p.starts_with(h) => format!("~{}", &p[h.len()..]),
        _ => p.to_owned(),
    }
}

/// Hook payloads from `fleetperch hook <agent>`.
async fn hook(State(st): State<Shared>, Path(agent): Path<String>, body: Bytes) -> ApiResult {
    let Some(adapter) = st.adapters.iter().find(|a| a.id() == agent) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    if !st.monitored(adapter.id()) {
        // Switched off in settings: accept and drop, so the agent's hook never errors.
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let now = now_ms();
    let mut batch: Batch = adapter.handle_hook(&payload, now);
    let sid = payload
        .get("session_id")
        .or_else(|| payload.get("sessionId"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let is_question = batch.events.iter().any(|e| {
        e.kind == fleetperch_core::EventKind::PermissionRequest
            && fleetperch_core::question::questions(&e.payload).is_some()
    });
    if is_question {
        st.last_question
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sid.clone(), now);
    }
    // Claude Code also sends a "needs your attention" Notification for a prompt or question we
    // already show: don't raise it twice.
    let recent_question = st
        .last_question
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&sid)
        .is_some_and(|&t| now - t < 120_000);
    if payload.get("hook_event_name").and_then(Value::as_str) == Some("Notification")
        && (st.approvals.has_session(&sid) || recent_question)
    {
        batch
            .events
            .retain(|e| e.kind != fleetperch_core::EventKind::PermissionRequest);
    }
    let prompt_id = batch
        .events
        .iter()
        .find(|e| e.kind == fleetperch_core::EventKind::PermissionRequest)
        .map(|e| e.id.clone());
    let out = with_store(&st, move |s| s.ingest(batch, now)).await?;
    st.publish(out);

    let prefs = st.approval_prefs();
    // Only Claude Code's prompts can be answered from the dashboard (the decision is written in
    // its hook output format); other agents' prompts are shown, never held.
    let holdable = adapter.id() == fleetperch_adapters::claude_code::ID
        && (approvals::answerable(&payload) || approvals::answerable_question(&payload));
    let (Some(id), true, true) = (prompt_id, prefs.enabled, holdable) else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    // Hold the prompt for the dashboard. Every path except a user's decision returns no body,
    // and Claude Code then shows its own prompt.
    let wait = std::time::Duration::from_secs(u64::from(prefs.wait_secs()));
    let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let rx = st.approvals.park(PendingView {
        id: id.clone(),
        session_id: sid,
        agent: adapter.id().to_owned(),
        tool: payload
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or("tool")
            .to_owned(),
        input: input.clone(),
        suggestions: approvals::suggestions(&payload),
        subagent: payload
            .get("agent_type")
            .and_then(Value::as_str)
            .map(str::to_owned),
        created: now,
        expires: now + i64::try_from(wait.as_millis()).unwrap_or(i64::MAX),
    });
    match tokio::time::timeout(wait, rx).await {
        Ok(Ok(decision)) => Ok(Json(decision.claude_output(&input)).into_response()),
        _ => {
            st.approvals.drop_one(&id);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    }
}

/// Does a recorded tool call match the prompt that was waiting (same tool, same target)?
fn same_call(call: &Value, tool: &str, input: &Value) -> bool {
    let called = call
        .get("tool")
        .and_then(Value::as_str)
        .or_else(|| call.get("name").and_then(Value::as_str));
    if called.is_some_and(|c| c != tool) {
        return false;
    }
    let pick = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    if let Some(cmd) = pick(input, "command") {
        return pick(call, "command").as_deref() == Some(cmd.as_str());
    }
    if let Some(path) = pick(input, "file_path") {
        return pick(call, "path").as_deref() == Some(path.as_str())
            || call
                .get("input")
                .and_then(|i| i.get("file_path"))
                .and_then(Value::as_str)
                == Some(path.as_str());
    }
    called.is_some()
}

fn approvals_json(st: &AppState) -> Value {
    let p = st.approval_prefs();
    json!({
        "enabled": p.enabled,
        "wait_secs": p.wait_secs(),
        "wait_choices": approvals::WAIT_CHOICES,
        // Read-only check of Claude Code's settings: is our PermissionRequest hook there?
        "hook_installed": crate::init::permission_hook_installed(),
    })
}

async fn list_approvals(State(st): State<Shared>) -> Json<Vec<PendingView>> {
    Json(st.approvals.list())
}

#[derive(Deserialize)]
struct ApprovalPrefsChange {
    enabled: Option<bool>,
    wait_secs: Option<u32>,
}

async fn set_approval_prefs(State(st): State<Shared>, body: Bytes) -> ApiResult {
    let Ok(c) = serde_json::from_slice::<ApprovalPrefsChange>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let mut next = st.approval_prefs();
    if let Some(v) = c.enabled {
        next.enabled = v;
    }
    if let Some(v) = c.wait_secs {
        if !approvals::WAIT_CHOICES.contains(&v) {
            return Ok(StatusCode::BAD_REQUEST.into_response());
        }
        next.wait_secs = v;
    }
    with_store(&st, move |s| s.set_setting(approvals::PREFS_KEY, &next)).await?;
    *st.approval_prefs.write().unwrap_or_else(|e| e.into_inner()) = next;
    Ok(Json(approvals_json(&st)).into_response())
}

#[derive(Deserialize)]
struct DecisionRequest {
    /// "allow" or "deny".
    decision: String,
    /// Index into the prompt's suggestions: allow and remember this rule.
    #[serde(default)]
    rule: Option<usize>,
    #[serde(default)]
    message: Option<String>,
    /// For "answer": question text → chosen label(s) (comma-joined) or the user's own words.
    #[serde(default)]
    answers: Option<Value>,
}

/// Answer a waiting permission prompt.
async fn decide_approval(
    State(st): State<Shared>,
    Path(id): Path<String>,
    body: Bytes,
) -> ApiResult {
    let Ok(r) = serde_json::from_slice::<DecisionRequest>(&body) else {
        return Ok(StatusCode::BAD_REQUEST.into_response());
    };
    let Some(view) = st.approvals.list().into_iter().find(|p| p.id == id) else {
        // Already answered, timed out, or answered in the terminal.
        return Ok(StatusCode::GONE.into_response());
    };
    let decision = match r.decision.as_str() {
        "allow" => {
            let rule = match r.rule {
                Some(i) => match view.suggestions.get(i) {
                    Some(s) => Some(s.clone()),
                    None => return Ok(StatusCode::BAD_REQUEST.into_response()),
                },
                None => None,
            };
            Decision::Allow { rule }
        }
        "deny" => Decision::Deny {
            message: r
                .message
                .map(|m| fleetperch_core::truncate_chars(m.trim(), 500))
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| format!("Denied from the {} dashboard.", brand::NAME)),
        },
        "answer" if view.tool == approvals::ASK_TOOL => {
            let Some(answers) = r
                .answers
                .as_ref()
                .and_then(|a| approvals::validate_answers(&view.input, a))
            else {
                return Ok(StatusCode::BAD_REQUEST.into_response());
            };
            Decision::Answer { answers }
        }
        _ => return Ok(StatusCode::BAD_REQUEST.into_response()),
    };
    if st.approvals.decide(&id, decision).is_none() {
        return Ok(StatusCode::GONE.into_response());
    }
    // The alert is handled: move it out of the inbox.
    for rule in [
        "attention.waiting",
        fleetperch_core::question::QUESTION_RULE,
    ] {
        let att = format!("{id}#{rule}:0");
        if let Some(a) = with_store(&st, move |s| {
            s.set_attention_status(&att, fleetperch_core::AttentionStatus::Resolved)
        })
        .await?
        {
            st.publish(IngestOutcome {
                attention: vec![a],
                ..Default::default()
            });
        }
    }
    Ok(Json(json!({ "ok": true })).into_response())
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

#[cfg(test)]
mod tests {
    use super::NotifyPrefs;

    mod guard {
        use super::super::{access, router, Access, AppState, Shared};
        use axum::body::Body;
        use axum::http::{header, Method, Request, Response, StatusCode};
        use fleetperch_core::brand;
        use tower::ServiceExt;

        const TOKEN: &str = "hook-token-0123456789abcdef0123456789";
        const SECRET: &str = "ui-secret-0123456789abcdef0123456789";
        const HOST: &str = "127.0.0.1:7420";

        fn state() -> Shared {
            let store = fleetperch_core::store::Store::open_in_memory().expect("store");
            std::sync::Arc::new(AppState::new(
                std::sync::Arc::new(std::sync::Mutex::new(store)),
                TOKEN.into(),
                SECRET.into(),
                7420,
                false,
                3,
            ))
        }

        async fn send(
            st: &Shared,
            method: Method,
            uri: &str,
            headers: &[(&str, &str)],
        ) -> Response<Body> {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, HOST);
            for (k, v) in headers {
                req = req.header(*k, *v);
            }
            router(st.clone())
                .oneshot(req.body(Body::empty()).expect("request"))
                .await
                .expect("response")
        }

        async fn get(st: &Shared, uri: &str, headers: &[(&str, &str)]) -> StatusCode {
            send(st, Method::GET, uri, headers).await.status()
        }

        fn cookie(value: &str) -> String {
            format!("{}={value}", crate::auth::cookie_name(7420))
        }

        async fn body(resp: Response<Body>) -> String {
            let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
                .await
                .expect("body");
            String::from_utf8_lossy(&bytes).into_owned()
        }

        #[tokio::test]
        async fn api_reads_need_credentials() {
            let st = state();
            assert_eq!(
                get(&st, "/api/sessions", &[]).await,
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                get(&st, "/api/sessions", &[(brand::TOKEN_HEADER, TOKEN)]).await,
                StatusCode::OK
            );
            let good = cookie(SECRET);
            assert_eq!(
                get(&st, "/api/sessions", &[("cookie", &good)]).await,
                StatusCode::OK
            );
            let forged = cookie("ui-secret-0123456789abcdef012345678X");
            for bad in [
                forged.as_str(),
                "fleetperch_ui_7421=ui-secret-0123456789abcdef0123456789",
                "",
            ] {
                assert_eq!(
                    get(&st, "/api/sessions", &[("cookie", bad)]).await,
                    StatusCode::UNAUTHORIZED,
                    "{bad}"
                );
            }
            assert_eq!(
                get(&st, "/api/sessions", &[(brand::TOKEN_HEADER, "wrong")]).await,
                StatusCode::UNAUTHORIZED
            );
            // The UI secret is not a token, and the token is not a cookie.
            assert_eq!(
                get(&st, "/api/sessions", &[(brand::TOKEN_HEADER, SECRET)]).await,
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                get(&st, "/api/sessions", &[("cookie", &cookie(TOKEN))]).await,
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                get(&st, "/api/auth/check", &[]).await,
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                get(&st, "/api/auth/check", &[("cookie", &good)]).await,
                StatusCode::NO_CONTENT
            );
            // Only the liveness probe is open.
            assert_eq!(get(&st, "/api/health", &[]).await, StatusCode::OK);
        }

        #[tokio::test]
        async fn websocket_needs_credentials() {
            let st = state();
            assert_eq!(get(&st, "/ws", &[]).await, StatusCode::UNAUTHORIZED);
            // Authorized, the request reaches the upgrade handler (which then wants a real
            // upgrade, which oneshot cannot provide).
            let s = get(&st, "/ws", &[("cookie", &cookie(SECRET))]).await;
            assert_ne!(s, StatusCode::UNAUTHORIZED);
        }

        #[tokio::test]
        async fn page_is_public_and_holds_no_secret() {
            let st = state();
            for path in ["/", "/sessions/abc"] {
                let resp = send(&st, Method::GET, path, &[]).await;
                assert_eq!(resp.status(), StatusCode::OK, "{path}");
                let html = body(resp).await;
                assert!(!html.contains(TOKEN), "{path} leaks the token");
                assert!(!html.contains(SECRET), "{path} leaks the UI secret");
                assert!(
                    !html.contains("fleetperch-token"),
                    "{path} has a token meta tag"
                );
            }
            // A foreign Host is still refused.
            let resp = router(st.clone())
                .oneshot(
                    Request::get("/")
                        .header(header::HOST, "evil.example:7420")
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        }

        #[tokio::test]
        async fn sign_in_link_flow() {
            let st = state();
            // Minting needs the token header; a cookie is not enough.
            let r = send(&st, Method::POST, "/api/auth/link", &[]).await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
            let r = send(
                &st,
                Method::POST,
                "/api/auth/link",
                &[("cookie", &cookie(SECRET))],
            )
            .await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
            let r = send(
                &st,
                Method::POST,
                "/api/auth/link",
                &[(brand::TOKEN_HEADER, TOKEN)],
            )
            .await;
            assert_eq!(r.status(), StatusCode::OK);
            let v: serde_json::Value = serde_json::from_str(&body(r).await).expect("json");
            let path = v["path"].as_str().expect("path").to_owned();
            assert!(path.starts_with("/auth?k="));

            let r = send(&st, Method::GET, &format!("{path}&next=/sessions"), &[]).await;
            assert_eq!(r.status(), StatusCode::SEE_OTHER);
            assert_eq!(r.headers()[header::LOCATION], "/sessions");
            let set = r.headers()[header::SET_COOKIE]
                .to_str()
                .expect("ascii")
                .to_owned();
            assert!(set.starts_with(&cookie(SECRET)), "{set}");
            for attr in ["HttpOnly", "SameSite=Strict", "Path=/", "Max-Age="] {
                assert!(set.contains(attr), "{set} lacks {attr}");
            }
            assert!(!set.contains("Secure"));

            // Single use: the same link no longer works and sets nothing.
            let r = send(&st, Method::GET, &path, &[]).await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
            assert!(r.headers().get(header::SET_COOKIE).is_none());
            assert!(body(r).await.contains("open"));
        }

        #[tokio::test]
        async fn bad_links_set_no_cookie() {
            let st = state();
            for uri in ["/auth", "/auth?k=", "/auth?k=00ff", "/auth?k=../../x"] {
                let r = send(&st, Method::GET, uri, &[]).await;
                assert_eq!(r.status(), StatusCode::UNAUTHORIZED, "{uri}");
                assert!(r.headers().get(header::SET_COOKIE).is_none(), "{uri}");
            }
        }

        #[tokio::test]
        async fn next_cannot_redirect_elsewhere() {
            let st = state();
            for next in [
                "https://evil.example/",
                "//evil.example/",
                "/%5Cevil.example",
                "%2F%2Fevil.example",
            ] {
                let k = st.nonces.issue().expect("nonce");
                let r = send(&st, Method::GET, &format!("/auth?k={k}&next={next}"), &[]).await;
                assert_eq!(r.status(), StatusCode::SEE_OTHER, "{next}");
                assert_eq!(r.headers()[header::LOCATION], "/", "{next}");
            }
        }

        #[tokio::test]
        async fn mutations_accept_cookie_but_not_cross_site() {
            let st = state();
            let good = cookie(SECRET);
            let r = send(&st, Method::POST, "/api/attention/dismiss-all", &[]).await;
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
            let r = send(
                &st,
                Method::POST,
                "/api/attention/dismiss-all",
                &[("cookie", &good), ("origin", "http://127.0.0.1:7420")],
            )
            .await;
            assert!(r.status().is_success(), "{}", r.status());
            let r = send(
                &st,
                Method::POST,
                "/api/attention/dismiss-all",
                &[("cookie", &good), ("origin", "http://evil.example")],
            )
            .await;
            assert_eq!(r.status(), StatusCode::FORBIDDEN);
        }

        #[test]
        fn access_classes() {
            assert_eq!(access(&Method::GET, "/"), Access::Public);
            assert_eq!(access(&Method::GET, "/assets/app.js"), Access::Public);
            assert_eq!(access(&Method::GET, "/auth"), Access::Public);
            assert_eq!(access(&Method::GET, "/api/health"), Access::Public);
            assert_eq!(access(&Method::POST, "/api/health"), Access::Signed);
            assert_eq!(access(&Method::POST, "/auth"), Access::Signed);
            assert_eq!(access(&Method::POST, "/api/auth/link"), Access::TokenOnly);
            assert_eq!(access(&Method::GET, "/api/auth/link"), Access::TokenOnly);
            assert_eq!(access(&Method::GET, "/api"), Access::Signed);
            assert_eq!(access(&Method::GET, "/api/sessions"), Access::Signed);
            assert_eq!(access(&Method::GET, "/ws"), Access::Signed);
            assert_eq!(access(&Method::POST, "/anything"), Access::Signed);
        }
    }

    #[test]
    fn same_call_matches_tool_and_target() {
        use serde_json::json;
        let call = json!({ "tool": "Bash", "command": "npm test" });
        assert!(super::same_call(
            &call,
            "Bash",
            &json!({ "command": "npm test" })
        ));
        assert!(!super::same_call(
            &call,
            "Bash",
            &json!({ "command": "rm -rf x" })
        ));
        assert!(!super::same_call(
            &call,
            "Write",
            &json!({ "command": "npm test" })
        ));
        let edit = json!({ "tool": "Edit", "path": "/p/a.rs" });
        assert!(super::same_call(
            &edit,
            "Edit",
            &json!({ "file_path": "/p/a.rs" })
        ));
    }

    #[test]
    fn notify_prefs_default_on_and_fill_missing_fields() {
        let d = NotifyPrefs::default();
        assert!(d.enabled && !d.on_finish);
        let p: NotifyPrefs = serde_json::from_str(r#"{"on_finish":true}"#).unwrap();
        assert!(p.enabled && p.on_finish);
    }
}
