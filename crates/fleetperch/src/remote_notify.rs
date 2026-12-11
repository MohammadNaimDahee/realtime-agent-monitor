//! Opt-in remote notification channels: ntfy, a generic JSON webhook, Slack and Discord.
//!
//! These are the only features that send anything off the machine, so they are off by default
//! and every message is redacted and truncated. Unless the user turns on "include details",
//! only the alert title and the agent's name leave the machine.
//!
//! Non-secret choices live in the settings table (like the desktop-notification prefs). Topics,
//! tokens and webhook URLs are credentials: they live in `remote-notify.json` in the data dir
//! (mode 0600) and the API only ever returns them masked.
//!
//! Sending never blocks the caller: messages go into a small bounded queue drained by one
//! background task, every request has short timeouts, and failures are logged, never fatal.

use crate::server::Shared;
use crate::tailer::lock;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use fleetperch_core::{brand, redact, truncate_chars, Attention, Severity};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;
use tokio::sync::mpsc;

/// Settings-table key for [`RemotePrefs`].
pub const PREFS_KEY: &str = "notify.remote";
/// Secrets file in the data dir.
const SECRETS_FILE: &str = "remote-notify.json";
const DEFAULT_NTFY_SERVER: &str = "https://ntfy.sh";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Messages waiting to be sent; more than this and new ones are dropped (and logged).
const QUEUE_LEN: usize = 32;
const MAX_TITLE: usize = 120;
const MAX_BODY: usize = 300;
const MAX_SECRET: usize = 2048;
/// Rule id of the "finished its turn" item (same as the desktop notifications use).
const FINISHED_RULE: &str = "attention.finished";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Ntfy,
    Webhook,
    Slack,
    Discord,
}

impl Channel {
    const ALL: [Channel; 4] = [Self::Ntfy, Self::Webhook, Self::Slack, Self::Discord];

    fn as_str(self) -> &'static str {
        match self {
            Self::Ntfy => "ntfy",
            Self::Webhook => "webhook",
            Self::Slack => "slack",
            Self::Discord => "discord",
        }
    }
}

/// The user's non-secret remote-notification choices. Everything is off by default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemotePrefs {
    pub ntfy: bool,
    pub webhook: bool,
    pub slack: bool,
    pub discord: bool,
    pub ntfy_server: String,
    /// Also send when an agent finishes its turn.
    pub on_finish: bool,
    /// Send the (redacted, truncated) alert detail, not just its title.
    pub details: bool,
}

impl Default for RemotePrefs {
    fn default() -> Self {
        Self {
            ntfy: false,
            webhook: false,
            slack: false,
            discord: false,
            ntfy_server: DEFAULT_NTFY_SERVER.to_owned(),
            on_finish: false,
            details: false,
        }
    }
}

impl RemotePrefs {
    fn enabled(&self, c: Channel) -> bool {
        match c {
            Channel::Ntfy => self.ntfy,
            Channel::Webhook => self.webhook,
            Channel::Slack => self.slack,
            Channel::Discord => self.discord,
        }
    }

    fn set_enabled(&mut self, c: Channel, on: bool) {
        match c {
            Channel::Ntfy => self.ntfy = on,
            Channel::Webhook => self.webhook = on,
            Channel::Slack => self.slack = on,
            Channel::Discord => self.discord = on,
        }
    }
}

/// Credentials, kept out of the database and never sent to the dashboard in full.
/// No `Debug`: nothing should be able to log these by accident.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Secrets {
    ntfy_topic: Option<String>,
    ntfy_token: Option<String>,
    webhook_url: Option<String>,
    slack_url: Option<String>,
    discord_url: Option<String>,
}

impl Secrets {
    fn configured(&self, c: Channel) -> bool {
        match c {
            Channel::Ntfy => self.ntfy_topic.is_some(),
            Channel::Webhook => self.webhook_url.is_some(),
            Channel::Slack => self.slack_url.is_some(),
            Channel::Discord => self.discord_url.is_some(),
        }
    }

    fn url_mut(&mut self, c: Channel) -> Option<&mut Option<String>> {
        match c {
            Channel::Ntfy => None,
            Channel::Webhook => Some(&mut self.webhook_url),
            Channel::Slack => Some(&mut self.slack_url),
            Channel::Discord => Some(&mut self.discord_url),
        }
    }
}

/// One notification, already redacted and truncated.
#[derive(Debug, Clone, Serialize)]
struct Message {
    source: &'static str,
    title: String,
    message: String,
    severity: Severity,
    agent: String,
    rule: String,
    session_id: String,
    ts: i64,
    test: bool,
}

impl Message {
    fn from_attention(a: &Attention, agent_name: &str, details: bool) -> Self {
        let message = if details && !a.detail.trim().is_empty() {
            a.detail.clone()
        } else {
            format!("Open {} on your computer for details.", brand::NAME)
        };
        Self::new(
            &format!("{agent_name}: {}", a.title),
            &message,
            a.severity,
            &a.agent,
            &a.rule_id,
            // The session id only goes out with details on.
            if details { &a.session_id } else { "" },
            a.ts,
            false,
        )
    }

    fn test() -> Self {
        Self::new(
            &format!("{} test", brand::NAME),
            "Remote notifications work. You'll get alerts like this when an agent needs you.",
            Severity::Info,
            "",
            "test",
            "",
            fleetperch_core::now_ms(),
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new(
        title: &str,
        message: &str,
        severity: Severity,
        agent: &str,
        rule: &str,
        session_id: &str,
        ts: i64,
        test: bool,
    ) -> Self {
        Self {
            source: brand::BIN,
            title: truncate_chars(&redact::redact_str(title), MAX_TITLE),
            message: truncate_chars(&redact::redact_str(message), MAX_BODY),
            severity,
            agent: agent.to_owned(),
            rule: rule.to_owned(),
            session_id: session_id.to_owned(),
            ts,
            test,
        }
    }
}

/// One HTTP request to make.
struct Delivery {
    channel: Channel,
    url: Url,
    bearer: Option<String>,
    body: Value,
}

/// Whether an alert is one that notifies (desktop and remote use the same triggers):
/// everything high or critical (approvals, questions, risky commands, secret files), the
/// /compact reminder, and "finished its turn" when opted in.
pub fn triggers(a: &Attention, on_finish: bool) -> bool {
    a.severity >= Severity::High
        || a.rule_id == fleetperch_core::store::CONTEXT_RULE
        || (on_finish && a.rule_id == FINISHED_RULE)
}

pub struct Remote {
    prefs: RwLock<RemotePrefs>,
    secrets: RwLock<Secrets>,
    dir: OnceLock<PathBuf>,
    client: OnceLock<Option<reqwest::Client>>,
    queue: OnceLock<mpsc::Sender<Vec<Delivery>>>,
    /// Serializes read-modify-write of the settings.
    update: tokio::sync::Mutex<()>,
}

impl Remote {
    pub fn new(prefs: RemotePrefs) -> Self {
        Self {
            prefs: RwLock::new(prefs),
            secrets: RwLock::new(Secrets::default()),
            dir: OnceLock::new(),
            client: OnceLock::new(),
            queue: OnceLock::new(),
            update: tokio::sync::Mutex::new(()),
        }
    }

    /// Read the credentials from the data dir. Until this runs, nothing is sent.
    pub fn load(&self, dir: &Path) {
        let _ = self.dir.set(dir.to_owned());
        match std::fs::read(dir.join(SECRETS_FILE)) {
            Ok(bytes) => match serde_json::from_slice::<Secrets>(&bytes) {
                Ok(s) => *self.secrets.write().unwrap_or_else(|e| e.into_inner()) = s,
                Err(e) => tracing::warn!("ignoring unreadable {SECRETS_FILE}: {e}"),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!("cannot read {SECRETS_FILE}: {e}"),
        }
    }

    fn prefs(&self) -> RemotePrefs {
        self.prefs.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn secrets(&self) -> Secrets {
        self.secrets
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Some channel is on and this alert is one that notifies.
    pub fn wants(&self, a: &Attention) -> bool {
        let p = self.prefs.read().unwrap_or_else(|e| e.into_inner());
        let s = self.secrets.read().unwrap_or_else(|e| e.into_inner());
        Channel::ALL
            .iter()
            .any(|&c| p.enabled(c) && s.configured(c))
            && triggers(a, p.on_finish)
    }

    /// Queue this alert for every enabled channel. Never blocks; drops it if the queue is full.
    pub fn send(&self, a: &Attention, agent_name: &str) {
        let prefs = self.prefs();
        let msg = Message::from_attention(a, agent_name, prefs.details);
        let batch = deliveries(&prefs, &self.secrets(), &msg, None);
        if batch.is_empty() {
            return;
        }
        let Some(tx) = self.queue() else { return };
        if let Err(e) = tx.try_send(batch) {
            tracing::warn!("remote notification dropped: {e}");
        }
    }

    fn client(&self) -> Option<&reqwest::Client> {
        self.client
            .get_or_init(|| {
                reqwest::Client::builder()
                    .timeout(REQUEST_TIMEOUT)
                    .connect_timeout(CONNECT_TIMEOUT)
                    // A redirect could carry the token or payload somewhere unexpected.
                    .redirect(reqwest::redirect::Policy::none())
                    .user_agent(concat!("FleetPerch/", env!("CARGO_PKG_VERSION")))
                    .build()
                    .inspect_err(|e| tracing::warn!("remote notifications unavailable: {e}"))
                    .ok()
            })
            .as_ref()
    }

    /// The sending queue, with its worker started on first use (needs a Tokio runtime).
    /// A failed start is not remembered, so the next alert tries again.
    fn queue(&self) -> Option<&mpsc::Sender<Vec<Delivery>>> {
        if let Some(q) = self.queue.get() {
            return Some(q);
        }
        let client = self.client()?.clone();
        let rt = tokio::runtime::Handle::try_current()
            .inspect_err(|e| tracing::warn!("remote notifications: no runtime: {e}"))
            .ok()?;
        let (tx, rx) = mpsc::channel(QUEUE_LEN);
        // Only the caller that installs the queue starts its worker.
        if self.queue.set(tx).is_ok() {
            rt.spawn(worker(client, rx));
        }
        self.queue.get()
    }

    fn view(&self, allowed: bool) -> Value {
        view_json(&self.prefs(), &self.secrets(), allowed)
    }
}

async fn worker(client: reqwest::Client, mut rx: mpsc::Receiver<Vec<Delivery>>) {
    while let Some(batch) = rx.recv().await {
        let mut set = tokio::task::JoinSet::new();
        for d in batch {
            let client = client.clone();
            set.spawn(async move {
                if let Err(e) = deliver(&client, &d).await {
                    tracing::warn!("{} notification failed: {e}", d.channel.as_str());
                }
            });
        }
        while set.join_next().await.is_some() {}
    }
}

/// Send one request. The error never contains the URL (it is a credential).
async fn deliver(client: &reqwest::Client, d: &Delivery) -> Result<(), String> {
    let mut req = client.post(d.url.clone()).json(&d.body);
    if let Some(t) = &d.bearer {
        req = req.bearer_auth(t);
    }
    match req.send().await {
        Ok(res) if res.status().is_success() => Ok(()),
        Ok(res) => Err(format!(
            "the server answered HTTP {}",
            res.status().as_u16()
        )),
        Err(e) if e.is_timeout() => Err("timed out".into()),
        Err(e) if e.is_connect() => Err("could not connect".into()),
        Err(e) => Err(e.without_url().to_string()),
    }
}

/// The requests for one message: every enabled and configured channel, or just `only`
/// (enabled or not, for "Send test").
fn deliveries(
    prefs: &RemotePrefs,
    secrets: &Secrets,
    msg: &Message,
    only: Option<Channel>,
) -> Vec<Delivery> {
    let urgent = msg.severity >= Severity::High;
    let mut out = Vec::new();
    for c in Channel::ALL {
        let wanted = match only {
            Some(o) => o == c,
            None => prefs.enabled(c),
        };
        if !wanted {
            continue;
        }
        let d = match c {
            Channel::Ntfy => secrets.ntfy_topic.as_ref().and_then(|topic| {
                // JSON publishing: POST to the server root with the topic in the body.
                Some(Delivery {
                    channel: c,
                    url: Url::parse(&prefs.ntfy_server).ok()?,
                    bearer: secrets.ntfy_token.clone(),
                    body: json!({
                        "topic": topic,
                        "title": msg.title,
                        "message": msg.message,
                        "priority": if urgent { 4 } else { 3 },
                        "tags": [if urgent { "warning" } else { "robot" }],
                    }),
                })
            }),
            Channel::Webhook => secrets.webhook_url.as_ref().and_then(|u| {
                Some(Delivery {
                    channel: c,
                    url: Url::parse(u).ok()?,
                    bearer: None,
                    body: serde_json::to_value(msg).ok()?,
                })
            }),
            Channel::Slack => secrets.slack_url.as_ref().and_then(|u| {
                Some(Delivery {
                    channel: c,
                    url: Url::parse(u).ok()?,
                    bearer: None,
                    body: json!({
                        "text": format!("*{}*\n{}", slack_escape(&msg.title), slack_escape(&msg.message)),
                    }),
                })
            }),
            Channel::Discord => secrets.discord_url.as_ref().and_then(|u| {
                Some(Delivery {
                    channel: c,
                    url: Url::parse(u).ok()?,
                    bearer: None,
                    body: json!({
                        "content": format!("**{}**\n{}", discord_escape(&msg.title), discord_escape(&msg.message)),
                        // Agent text must never ping @everyone, roles or users.
                        "allowed_mentions": { "parse": [] },
                    }),
                })
            }),
        };
        out.extend(d);
    }
    out
}

/// Slack treats `<…>` as links and mentions (`<!channel>`): escape as Slack documents.
fn slack_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Keep agent text from turning into Discord markdown or masked links.
fn discord_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '[' | ']' | '(' | ')'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

// ---------- validation and masking ----------

fn http_url(s: &str) -> Result<Url, String> {
    let u = Url::parse(s.trim()).map_err(|_| "That isn't a valid URL.".to_owned())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err("Use an http:// or https:// URL.".into());
    }
    Ok(u)
}

fn https_url_on(s: &str, hosts: &[&str], path_prefix: &str, what: &str) -> Result<Url, String> {
    let u = http_url(s)?;
    let host_ok = u.host_str().is_some_and(|h| hosts.contains(&h));
    if u.scheme() != "https" || !host_ok || !u.path().starts_with(path_prefix) {
        return Err(format!("That doesn't look like a {what} webhook URL."));
    }
    Ok(u)
}

fn validate_url(c: Channel, s: &str) -> Result<Url, String> {
    match c {
        Channel::Slack => https_url_on(s, &["hooks.slack.com"], "/services/", "Slack"),
        Channel::Discord => https_url_on(
            s,
            &[
                "discord.com",
                "discordapp.com",
                "ptb.discord.com",
                "canary.discord.com",
            ],
            "/api/webhooks/",
            "Discord",
        ),
        Channel::Webhook | Channel::Ntfy => http_url(s),
    }
}

fn validate_topic(s: &str) -> Result<String, String> {
    let ok = !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(s.to_owned())
    } else {
        Err("A topic is 1 to 64 letters, digits, - or _.".into())
    }
}

fn validate_token(s: &str) -> Result<String, String> {
    if s.len() > MAX_SECRET || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("That access token has spaces or invalid characters.".into());
    }
    Ok(s.to_owned())
}

/// `••••` plus the last four characters (only when long enough not to give much away).
fn mask(s: &str) -> String {
    let n = s.chars().count();
    if n < 12 {
        return "••••".into();
    }
    let tail: String = s.chars().skip(n - 4).collect();
    format!("••••{tail}")
}

/// Scheme and host are not secret; the path and query usually are.
fn mask_url(s: &str) -> String {
    match Url::parse(s) {
        Ok(u) => {
            let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
            format!(
                "{}://{}{port}/{}",
                u.scheme(),
                u.host_str().unwrap_or(""),
                mask(s)
            )
        }
        Err(_) => mask(s),
    }
}

fn view_json(p: &RemotePrefs, s: &Secrets, allowed: bool) -> Value {
    let url = |c: Channel, v: &Option<String>| {
        json!({
            "enabled": p.enabled(c),
            "configured": v.is_some(),
            "url": v.as_deref().map(mask_url),
        })
    };
    json!({
        // Started with --no-notify: choices are saved but nothing is sent.
        "disabled_by_flag": !allowed,
        "on_finish": p.on_finish,
        "details": p.details,
        "ntfy": {
            "enabled": p.ntfy,
            "configured": s.ntfy_topic.is_some(),
            "server": p.ntfy_server,
            "topic": s.ntfy_topic.as_deref().map(mask),
            "token": s.ntfy_token.as_deref().map(mask),
        },
        "webhook": url(Channel::Webhook, &s.webhook_url),
        "slack": url(Channel::Slack, &s.slack_url),
        "discord": url(Channel::Discord, &s.discord_url),
    })
}

// ---------- changes ----------

/// A settings change from the dashboard. For `url`, `topic` and `token`: absent keeps the
/// current value, `""` clears it.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    channel: Option<Channel>,
    enabled: Option<bool>,
    server: Option<String>,
    topic: Option<String>,
    token: Option<String>,
    url: Option<String>,
    on_finish: Option<bool>,
    details: Option<bool>,
}

fn apply(mut p: RemotePrefs, mut s: Secrets, c: Change) -> Result<(RemotePrefs, Secrets), String> {
    if let Some(v) = c.on_finish {
        p.on_finish = v;
    }
    if let Some(v) = c.details {
        p.details = v;
    }
    let channel_fields =
        c.enabled.is_some() || c.server.is_some() || c.topic.is_some() || c.token.is_some();
    let Some(ch) = c.channel else {
        if channel_fields || c.url.is_some() {
            return Err("Missing channel.".into());
        }
        return Ok((p, s));
    };
    if ch == Channel::Ntfy {
        if let Some(v) = c.server {
            let v = v.trim();
            p.ntfy_server = if v.is_empty() {
                DEFAULT_NTFY_SERVER.to_owned()
            } else {
                let u = http_url(v)?;
                // The server is shown in full, so it must not carry credentials.
                if !u.username().is_empty() || u.password().is_some() {
                    return Err("Put credentials in the access token, not the server URL.".into());
                }
                u.to_string()
            };
        }
        if let Some(v) = c.topic {
            let v = v.trim();
            s.ntfy_topic = (!v.is_empty()).then(|| validate_topic(v)).transpose()?;
        }
        if let Some(v) = c.token {
            let v = v.trim();
            s.ntfy_token = (!v.is_empty()).then(|| validate_token(v)).transpose()?;
        }
        if c.url.is_some() {
            return Err("ntfy takes a server and a topic, not a URL.".into());
        }
    } else {
        if c.server.is_some() || c.topic.is_some() || c.token.is_some() {
            return Err("Only ntfy has a server, topic or token.".into());
        }
        if let (Some(v), Some(slot)) = (c.url, s.url_mut(ch)) {
            let v = v.trim();
            *slot = if v.is_empty() {
                None
            } else {
                Some(validate_url(ch, v)?.to_string())
            };
        }
    }
    if let Some(on) = c.enabled {
        if on && !s.configured(ch) {
            return Err(match ch {
                Channel::Ntfy => "Add a topic first.".into(),
                _ => "Add the webhook URL first.".into(),
            });
        }
        p.set_enabled(ch, on);
    }
    // A channel without its credentials can't stay on.
    if !s.configured(ch) {
        p.set_enabled(ch, false);
    }
    Ok((p, s))
}

/// Write the secrets atomically, readable only by the user.
fn save_secrets(dir: &Path, s: &Secrets) -> anyhow::Result<()> {
    use std::io::Write as _;
    let tmp = dir.join(format!("{SECRETS_FILE}.tmp"));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&tmp)?;
    #[cfg(unix)]
    {
        // `mode` only applies on creation; a leftover temp file may have other permissions.
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    f.write_all(&serde_json::to_vec_pretty(s)?)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, dir.join(SECRETS_FILE))?;
    Ok(())
}

// ---------- HTTP API ----------

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/notifications/remote", get(get_remote).post(set_remote))
        .route("/notifications/remote/test", post(test_remote))
}

fn error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn get_remote(State(st): State<Shared>) -> Response {
    Json(st.remote.view(st.notify_allowed)).into_response()
}

async fn set_remote(State(st): State<Shared>, body: Bytes) -> Response {
    let change = match serde_json::from_slice::<Change>(&body) {
        Ok(c) => c,
        Err(_) => return error(StatusCode::BAD_REQUEST, "Invalid request."),
    };
    let remote = &st.remote;
    let _guard = remote.update.lock().await;
    let (old_p, old_s) = (remote.prefs(), remote.secrets());
    let (p, s) = match apply(old_p.clone(), old_s.clone(), change) {
        Ok(v) => v,
        Err(msg) => return error(StatusCode::BAD_REQUEST, msg),
    };
    if s != old_s {
        let Some(dir) = remote.dir.get().cloned() else {
            return error(StatusCode::SERVICE_UNAVAILABLE, "Not ready yet.");
        };
        let to_save = s.clone();
        let saved = tokio::task::spawn_blocking(move || save_secrets(&dir, &to_save)).await;
        if let Err(e) = saved.map_err(anyhow::Error::from).and_then(|r| r) {
            tracing::warn!("saving {SECRETS_FILE}: {e:#}");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't save.");
        }
        *remote.secrets.write().unwrap_or_else(|e| e.into_inner()) = s;
    }
    if p != old_p {
        let store = st.store.clone();
        let to_save = p.clone();
        let saved =
            tokio::task::spawn_blocking(move || lock(&store).set_setting(PREFS_KEY, &to_save))
                .await;
        if let Err(e) = saved.map_err(anyhow::Error::from).and_then(|r| r) {
            tracing::warn!("saving remote notification settings: {e:#}");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't save.");
        }
        *remote.prefs.write().unwrap_or_else(|e| e.into_inner()) = p;
    }
    Json(remote.view(st.notify_allowed)).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestRequest {
    channel: Channel,
}

/// Send a sample message to one channel right away and report what happened.
async fn test_remote(State(st): State<Shared>, body: Bytes) -> Response {
    let Ok(TestRequest { channel }) = serde_json::from_slice(&body) else {
        return error(StatusCode::BAD_REQUEST, "Invalid request.");
    };
    if !st.notify_allowed {
        return error(
            StatusCode::CONFLICT,
            "FleetPerch was started with --no-notify.",
        );
    }
    let remote = &st.remote;
    let batch = deliveries(
        &remote.prefs(),
        &remote.secrets(),
        &Message::test(),
        Some(channel),
    );
    let Some(d) = batch.first() else {
        return error(StatusCode::BAD_REQUEST, "Set this channel up first.");
    };
    let Some(client) = remote.client() else {
        return error(StatusCode::SERVICE_UNAVAILABLE, "HTTP client unavailable.");
    };
    match deliver(client, d).await {
        Ok(()) => Json(json!({ "ok": true })).into_response(),
        Err(e) => {
            tracing::warn!("{} test notification failed: {e}", channel.as_str());
            error(StatusCode::BAD_GATEWAY, format!("Not delivered: {e}."))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fleetperch_core::AttentionStatus;

    fn change(v: Value) -> Change {
        serde_json::from_value(v).unwrap()
    }

    fn attention(rule: &str, severity: Severity, detail: &str) -> Attention {
        Attention {
            id: "a".into(),
            session_id: "s".into(),
            event_id: "e".into(),
            agent: "claude_code".into(),
            rule_id: rule.into(),
            severity,
            title: "Waiting for your approval".into(),
            detail: detail.into(),
            ts: 1,
            status: AttentionStatus::Open,
            auto_resolve: true,
        }
    }

    #[test]
    fn everything_is_off_by_default() {
        let p: RemotePrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(p, RemotePrefs::default());
        assert!(Channel::ALL.iter().all(|&c| !p.enabled(c)));
        assert!(!p.details && !p.on_finish);
        let r = Remote::new(p);
        assert!(!r.wants(&attention("attention.waiting", Severity::High, "")));
    }

    #[test]
    fn enabling_needs_credentials_and_clearing_disables() {
        let (p, s) = (RemotePrefs::default(), Secrets::default());
        assert!(apply(
            p.clone(),
            s.clone(),
            change(json!({"channel": "slack", "enabled": true}))
        )
        .is_err());
        let (p, s) = apply(
            p,
            s,
            change(json!({"channel": "slack", "url": "https://hooks.slack.com/services/T0/B0/xyz123456789", "enabled": true})),
        )
        .unwrap();
        assert!(p.slack && s.slack_url.is_some());
        let (p, s) = apply(p, s, change(json!({"channel": "slack", "url": ""}))).unwrap();
        assert!(!p.slack && s.slack_url.is_none());
    }

    #[test]
    fn urls_are_validated_per_channel() {
        assert!(validate_url(Channel::Slack, "https://evil.example/services/x").is_err());
        assert!(validate_url(Channel::Slack, "http://hooks.slack.com/services/x").is_err());
        assert!(validate_url(Channel::Discord, "https://discord.com/api/webhooks/1/abc").is_ok());
        assert!(validate_url(Channel::Discord, "https://discord.com/channels/1").is_err());
        assert!(validate_url(Channel::Webhook, "http://192.168.1.5:8123/api/webhook/x").is_ok());
        assert!(validate_url(Channel::Webhook, "file:///etc/passwd").is_err());
        assert!(validate_url(Channel::Webhook, "not a url").is_err());
        assert!(validate_topic("fleet_perch-42").is_ok());
        assert!(validate_topic("a/b").is_err());
        assert!(validate_token("tk_abc def").is_err());
    }

    #[test]
    fn fields_must_fit_the_channel() {
        let (p, s) = (RemotePrefs::default(), Secrets::default());
        assert!(apply(
            p.clone(),
            s.clone(),
            change(json!({"channel": "slack", "topic": "x"}))
        )
        .is_err());
        assert!(apply(
            p.clone(),
            s.clone(),
            change(json!({"channel": "ntfy", "url": "https://x.y"}))
        )
        .is_err());
        assert!(apply(p.clone(), s.clone(), change(json!({"enabled": true}))).is_err());
        assert!(serde_json::from_value::<Change>(json!({"bogus": 1})).is_err());
        let (p, _) = apply(p, s, change(json!({"channel": "ntfy", "server": ""}))).unwrap();
        assert_eq!(p.ntfy_server, DEFAULT_NTFY_SERVER);
    }

    #[test]
    fn view_never_contains_secrets() {
        let s = Secrets {
            ntfy_topic: Some("my-very-secret-topic-1234".into()),
            ntfy_token: Some("tk_supersecretvalue9876".into()),
            webhook_url: Some("https://example.com/hook/abcdefsecretpath".into()),
            slack_url: Some("https://hooks.slack.com/services/T0/B0/slacksecret77".into()),
            discord_url: Some("https://discord.com/api/webhooks/1/discordsecret55".into()),
        };
        let v = view_json(&RemotePrefs::default(), &s, true).to_string();
        for secret in [
            "my-very-secret-topic",
            "supersecretvalue",
            "abcdefsecretpath",
            "slacksecret",
            "discordsecret",
        ] {
            assert!(!v.contains(secret), "{secret} leaked: {v}");
        }
        assert!(v.contains("hooks.slack.com"));
        assert_eq!(
            mask_url("http://10.0.0.2:8123/api/webhook/abcdef123456"),
            "http://10.0.0.2:8123/••••3456"
        );
        assert!(v.contains("••••1234"));
        assert_eq!(mask("short"), "••••");
    }

    #[test]
    fn messages_are_redacted_truncated_and_detail_is_opt_in() {
        let secret = "sk-ant-abcdefghijklmnopqrstuvwxyz0123";
        let long = format!("rm -rf / {secret} {}", "x".repeat(1000));
        let a = attention("risky.rm-rf-root", Severity::Critical, &long);
        let plain = Message::from_attention(&a, "Claude Code", false);
        assert_eq!(plain.title, "Claude Code: Waiting for your approval");
        assert!(!plain.message.contains("rm -rf"));
        let full = Message::from_attention(&a, "Claude Code", true);
        assert!(!full.message.contains(secret));
        assert!(full.message.contains("[REDACTED]"));
        assert!(full.message.chars().count() <= MAX_BODY + 1);
    }

    #[test]
    fn payloads_per_channel() {
        let p = RemotePrefs {
            ntfy: true,
            slack: true,
            discord: true,
            ..RemotePrefs::default()
        };
        let s = Secrets {
            ntfy_topic: Some("topic".into()),
            ntfy_token: Some("tok".into()),
            webhook_url: Some("https://example.com/h".into()),
            slack_url: Some("https://hooks.slack.com/services/a".into()),
            discord_url: Some("https://discord.com/api/webhooks/1/a".into()),
        };
        let mut m = Message::test();
        m.title = "<!channel> @everyone".into();
        m.severity = Severity::High;
        let ds = deliveries(&p, &s, &m, None);
        // The webhook is configured but not enabled.
        assert_eq!(ds.len(), 3);
        let ntfy = &ds[0];
        assert_eq!(ntfy.url.as_str(), "https://ntfy.sh/");
        assert_eq!(ntfy.body["topic"], "topic");
        assert_eq!(ntfy.body["priority"], 4);
        assert_eq!(ntfy.bearer.as_deref(), Some("tok"));
        assert!(ds[1].body["text"]
            .as_str()
            .unwrap()
            .starts_with("*&lt;!channel&gt;"));
        assert_eq!(ds[2].body["allowed_mentions"]["parse"], json!([]));
        // "Send test" reaches a configured channel even while it is off.
        let one = deliveries(&p, &s, &m, Some(Channel::Webhook));
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].body["test"], true);
    }

    #[test]
    fn triggers_match_desktop_notifications() {
        assert!(triggers(
            &attention("attention.waiting", Severity::High, ""),
            false
        ));
        assert!(triggers(
            &attention(fleetperch_core::store::CONTEXT_RULE, Severity::Warn, ""),
            false
        ));
        assert!(!triggers(
            &attention(FINISHED_RULE, Severity::Info, ""),
            false
        ));
        assert!(triggers(
            &attention(FINISHED_RULE, Severity::Info, ""),
            true
        ));
        assert!(!triggers(
            &attention("attention.error", Severity::Warn, ""),
            true
        ));
    }

    #[cfg(unix)]
    #[test]
    fn secrets_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fp-remote-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Secrets {
            ntfy_topic: Some("t".into()),
            ..Secrets::default()
        };
        save_secrets(&dir, &s).unwrap();
        let mode = std::fs::metadata(dir.join(SECRETS_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let r = Remote::new(RemotePrefs::default());
        r.load(&dir);
        assert!(r.secrets() == s);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
