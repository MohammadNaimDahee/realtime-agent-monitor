//! Talks to the running daemon: REST for data, the `/ws` feed as a "something changed"
//! signal, and a slow poll as the safety net when the feed is down.

use super::app::{AttentionAction, Command, Update};
use anyhow::{bail, Context, Result};
use fleetperch_core::{brand, Attention, Event, Session};
use futures_util::StreamExt;
use reqwest::Url;
use serde::de::DeserializeOwned;
use std::time::Duration;
use tokio::sync::mpsc;

/// How many timeline entries to load for the open session.
const TIMELINE_LIMIT: u32 = 400;
const POLL_LIVE: Duration = Duration::from_secs(5);
const POLL_OFFLINE: Duration = Duration::from_secs(1);
/// Collect a burst of live messages into one refresh (at most ~3 refreshes a second while
/// agents are busy).
const DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    base: Url,
    token: Option<String>,
}

impl Api {
    pub fn new(port: u16, token: Option<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            // Never route local traffic through a configured proxy.
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(10))
            .build()
            .context("building HTTP client")?;
        let base = Url::parse(&format!("http://127.0.0.1:{port}/"))?;
        Ok(Self { http, base, token })
    }

    /// `/api/<segments...>`, each segment percent-encoded.
    fn url(&self, segments: &[&str]) -> Result<Url> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|()| anyhow::anyhow!("base URL cannot have a path"))?
            .push("api")
            .extend(segments);
        Ok(url)
    }

    /// The token header; every API call needs it.
    fn token(&self) -> Result<&str> {
        self.token
            .as_deref()
            .context("no access token found in the data directory")
    }

    async fn get<T: DeserializeOwned>(&self, url: Url) -> Result<T> {
        let resp = self
            .http
            .get(url.clone())
            .header(brand::TOKEN_HEADER, self.token()?)
            .send()
            .await?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            bail!(
                "{} rejected the access token (is it running with another data directory?)",
                brand::NAME
            );
        }
        if !status.is_success() {
            bail!("{} answered {status}", url.path());
        }
        Ok(resp.json().await?)
    }

    pub async fn sessions(&self) -> Result<Vec<Session>> {
        let mut url = self.url(&["sessions"])?;
        url.set_query(Some("limit=300"));
        self.get(url).await
    }

    pub async fn attention(&self) -> Result<Vec<Attention>> {
        let mut url = self.url(&["attention"])?;
        url.set_query(Some("status=open&limit=500"));
        self.get(url).await
    }

    /// Recent events, light payloads only (no full prompts, output or diffs).
    pub async fn events(&self, session_id: &str) -> Result<Vec<Event>> {
        let mut url = self.url(&["sessions", session_id, "events"])?;
        url.set_query(Some(&format!("light=1&limit={TIMELINE_LIMIT}")));
        self.get(url).await
    }

    pub async fn set_attention(&self, id: &str, action: AttentionAction) -> Result<()> {
        let token = self.token()?;
        let url = self.url(&["attention", id, action.path_segment()])?;
        let resp = self
            .http
            .post(url)
            .header(brand::TOKEN_HEADER, token)
            .send()
            .await?;
        match resp.status().as_u16() {
            200..=299 => Ok(()),
            401 => bail!("the daemon rejected the access token (was it restarted with another data directory?)"),
            404 => bail!("that item no longer exists"),
            s => bail!("the daemon answered HTTP {s}"),
        }
    }

    fn ws_url(&self) -> String {
        format!(
            "ws://127.0.0.1:{}/ws",
            self.base.port().unwrap_or(brand::DEFAULT_PORT)
        )
    }
}

/// Fetch whatever the UI shows and hand it over. Returns `false` once the UI is gone.
async fn refresh(api: &Api, open: Option<&str>, tx: &mpsc::Sender<Update>) -> bool {
    let data = tokio::try_join!(api.sessions(), api.attention());
    let update = match data {
        Ok((sessions, attention)) => Update::Data {
            sessions,
            attention,
        },
        Err(e) => Update::Error(describe(&e)),
    };
    let failed = matches!(update, Update::Error(_));
    if tx.send(update).await.is_err() {
        return false;
    }
    if failed {
        return true;
    }
    if let Some(id) = open {
        let update = match api.events(id).await {
            Ok(events) => Update::Timeline {
                session_id: id.to_owned(),
                events,
            },
            Err(e) => Update::Error(describe(&e)),
        };
        return tx.send(update).await.is_ok();
    }
    true
}

fn describe(e: &anyhow::Error) -> String {
    let connect = e
        .downcast_ref::<reqwest::Error>()
        .is_some_and(|r| r.is_connect() || r.is_timeout());
    if connect {
        format!(
            "Lost contact with {}. Is it still running? (`{} status`)",
            brand::NAME,
            brand::BIN
        )
    } else {
        format!("{e:#}")
    }
}

/// Owns all network I/O for the UI. Ends when the UI drops its channels.
pub async fn sync(api: Api, mut commands: mpsc::Receiver<Command>, tx: mpsc::Sender<Update>) {
    let (nudge_tx, mut nudges) = mpsc::channel::<()>(1);
    let (live_tx, mut live) = mpsc::channel::<bool>(4);
    let feed = tokio::spawn(live_feed(
        api.ws_url(),
        api.token.clone(),
        nudge_tx,
        live_tx,
    ));
    let mut open: Option<String> = None;
    let mut is_live = false;
    let mut ok = refresh(&api, None, &tx).await;
    while ok {
        let poll = if is_live { POLL_LIVE } else { POLL_OFFLINE };
        tokio::select! {
            cmd = commands.recv() => match cmd {
                None => break,
                Some(Command::Open(id)) => {
                    open = Some(id);
                    ok = refresh(&api, open.as_deref(), &tx).await;
                }
                Some(Command::Refresh) => ok = refresh(&api, open.as_deref(), &tx).await,
                Some(Command::SetAttention { id, action }) => {
                    let msg = match api.set_attention(&id, action).await {
                        Ok(()) => Update::Notice(format!("{}.", action.past_tense())),
                        Err(e) => Update::Notice(format!("Could not update the item: {e:#}")),
                    };
                    ok = tx.send(msg).await.is_ok() && refresh(&api, open.as_deref(), &tx).await;
                }
            },
            Some(()) = nudges.recv() => {
                tokio::time::sleep(DEBOUNCE).await;
                while nudges.try_recv().is_ok() {}
                ok = refresh(&api, open.as_deref(), &tx).await;
            }
            Some(state) = live.recv() => {
                is_live = state;
                ok = tx.send(Update::Live(state)).await.is_ok();
            }
            () = tokio::time::sleep(poll) => ok = refresh(&api, open.as_deref(), &tx).await,
        }
    }
    feed.abort();
}

/// The WebSocket handshake, with the token header (the feed needs auth like the REST API).
fn ws_request(
    url: &str,
    token: Option<&str>,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    let mut req = url.into_client_request()?;
    if let Some(t) = token {
        req.headers_mut()
            .insert(brand::TOKEN_HEADER, HeaderValue::from_str(t)?);
    }
    Ok(req)
}

/// Keep a WebSocket to the daemon open and turn each message into a refresh nudge.
async fn live_feed(
    url: String,
    token: Option<String>,
    nudge: mpsc::Sender<()>,
    live: mpsc::Sender<bool>,
) {
    loop {
        // A bad request (an unusable token) fails the REST calls too, which the UI reports;
        // the feed just keeps retrying. No logging here: the terminal belongs to the UI.
        let connected = match ws_request(&url, token.as_deref()) {
            Ok(req) => tokio_tungstenite::connect_async(req).await.ok(),
            Err(_) => None,
        };
        if let Some((mut ws, _)) = connected {
            if live.send(true).await.is_err() {
                return;
            }
            while let Some(msg) = ws.next().await {
                if msg.is_err() {
                    break;
                }
                // Full channel means a refresh is already pending.
                if let Err(mpsc::error::TrySendError::Closed(())) = nudge.try_send(()) {
                    return;
                }
            }
            if live.send(false).await.is_err() {
                return;
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_local_and_percent_encoded() {
        let api = Api::new(7999, None).expect("client");
        let url = api
            .url(&["sessions", "a/b?c", "events"])
            .expect("url")
            .to_string();
        assert_eq!(url, "http://127.0.0.1:7999/api/sessions/a%2Fb%3Fc/events");
        assert_eq!(api.ws_url(), "ws://127.0.0.1:7999/ws");
    }

    #[test]
    fn ws_handshake_carries_the_token() {
        let req = ws_request("ws://127.0.0.1:7999/ws", Some("tok")).expect("request");
        assert_eq!(
            req.headers()
                .get(brand::TOKEN_HEADER)
                .and_then(|v| v.to_str().ok()),
            Some("tok")
        );
        let req = ws_request("ws://127.0.0.1:7999/ws", None).expect("request");
        assert!(req.headers().get(brand::TOKEN_HEADER).is_none());
    }
}
