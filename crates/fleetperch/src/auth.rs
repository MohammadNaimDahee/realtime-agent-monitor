//! Who may read the dashboard's data.
//!
//! Programs (hooks, the CLI, the TUI, `fleetperch run`, OTLP exporters) send the per-install
//! token as a header. Browsers never see that token: `fleetperch open` asks the daemon (with the
//! token) for a one-time link, and opening `/auth?k=<nonce>` sets an HttpOnly cookie holding a
//! separate per-install UI secret. Everything under `/api` and `/ws` needs one or the other, so
//! a local process that can reach the port but cannot read the data directory (a container,
//! another OS user) gets nothing. See docs/adr/0009-dashboard-cookie-auth.md.

use crate::server::Shared;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use fleetperch_core::brand;
use serde::Deserialize;
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a link from `fleetperch open` stays usable.
pub const NONCE_TTL: Duration = Duration::from_secs(120);
/// Most unused links kept at once; the oldest is dropped beyond that.
const MAX_NONCES: usize = 32;
/// 256 bits of randomness per link.
const NONCE_BYTES: usize = 32;
/// About 400 days, the longest lifetime browsers accept for a cookie.
const COOKIE_MAX_AGE_SECS: u64 = 400 * 86_400;

/// One-time links, kept in memory only: a restart invalidates them, which is fine for links
/// that live two minutes.
#[derive(Default)]
pub struct Nonces {
    live: Mutex<Vec<(String, Instant)>>,
}

impl Nonces {
    /// A fresh single-use nonce, valid for [`NONCE_TTL`].
    pub fn issue(&self) -> anyhow::Result<String> {
        self.issue_at(Instant::now())
    }

    fn issue_at(&self, now: Instant) -> anyhow::Result<String> {
        let nonce = crate::paths::random_hex(NONCE_BYTES)?;
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        live.retain(|(_, t)| now.duration_since(*t) < NONCE_TTL);
        if live.len() >= MAX_NONCES {
            live.remove(0); // oldest first: entries are pushed in time order
        }
        live.push((nonce.clone(), now));
        Ok(nonce)
    }

    /// Whether `nonce` is live; it is used up either way it matched.
    pub fn redeem(&self, nonce: &str) -> bool {
        self.redeem_at(nonce, Instant::now())
    }

    fn redeem_at(&self, nonce: &str, now: Instant) -> bool {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        // Compare against every entry (at most MAX_NONCES) so timing says nothing about which
        // one, if any, matched.
        let mut hit = None;
        for (i, (n, _)) in live.iter().enumerate() {
            if ct_eq(n.as_bytes(), nonce.as_bytes()) {
                hit = Some(i);
            }
        }
        let Some(i) = hit else {
            return false;
        };
        let (_, issued) = live.remove(i);
        now.duration_since(issued) < NONCE_TTL
    }
}

/// Constant-time equality for secrets (the length is not secret).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// The request carries the per-install token header.
pub fn has_token(headers: &HeaderMap, token: &str) -> bool {
    headers
        .get(brand::TOKEN_HEADER)
        .and_then(|t| t.to_str().ok())
        .is_some_and(|t| ct_eq(t.trim().as_bytes(), token.as_bytes()))
}

/// The cookie's name for the daemon on `port`. Browsers send cookies for a host to every port
/// on it, so two monitors on different ports must not share one name.
pub fn cookie_name(port: u16) -> String {
    format!("{}_{port}", brand::UI_COOKIE_PREFIX)
}

/// The request carries a valid dashboard cookie.
pub fn has_cookie(headers: &HeaderMap, port: u16, secret: &str) -> bool {
    let name = cookie_name(port);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(k, v)| k == name && ct_eq(v.trim().as_bytes(), secret.as_bytes()))
}

/// The token header or the dashboard cookie.
pub fn authorized(st: &crate::server::AppState, headers: &HeaderMap) -> bool {
    has_token(headers, &st.token) || has_cookie(headers, st.port, &st.ui_secret)
}

/// `POST /api/auth/link` (token header only, enforced by the guard): a one-time link that
/// signs a browser in.
pub async fn link(State(st): State<Shared>) -> Response {
    match st.nonces.issue() {
        Ok(nonce) => Json(json!({
            "path": format!("/auth?k={nonce}"),
            "expires_in": NONCE_TTL.as_secs(),
        }))
        .into_response(),
        Err(e) => {
            tracing::warn!("cannot create a sign-in link: {e:#}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /api/auth/check`: 204 when the caller is signed in (the guard answers 401 otherwise).
/// The dashboard asks this when its WebSocket closes, since browsers hide the WebSocket
/// handshake's status.
pub async fn check() -> StatusCode {
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
pub struct AuthQuery {
    k: Option<String>,
    next: Option<String>,
}

/// `GET /auth?k=<nonce>[&next=/path]`: redeem a link from `fleetperch open`, set the cookie and
/// go to the dashboard. A browser that already has the cookie (say, a reloaded old link) is
/// sent on without a nonce.
pub async fn sign_in(
    State(st): State<Shared>,
    headers: HeaderMap,
    q: Query<AuthQuery>,
) -> Response {
    let next = q.next.as_deref().and_then(safe_next).unwrap_or("/");
    let already = has_cookie(&headers, st.port, &st.ui_secret);
    let redeemed = q.k.as_deref().is_some_and(|k| st.nonces.redeem(k));
    if !redeemed && !already {
        return expired_page();
    }
    let Ok(location) = HeaderValue::from_str(next) else {
        return expired_page(); // unreachable: safe_next allows visible ASCII only
    };
    let mut resp = (StatusCode::SEE_OTHER, [(header::LOCATION, location)]).into_response();
    let h = resp.headers_mut();
    if redeemed {
        let cookie = format!(
            "{}={}; Path=/; Max-Age={COOKIE_MAX_AGE_SECS}; HttpOnly; SameSite=Strict",
            cookie_name(st.port),
            st.ui_secret
        );
        match HeaderValue::from_str(&cookie) {
            Ok(v) => {
                h.insert(header::SET_COOKIE, v);
            }
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // The nonce is in this page's URL: never pass it on.
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp
}

/// Where to go after signing in: a same-origin path only (no scheme, no `//host`, no
/// backslashes, which some browsers read as `/`), so the link cannot send anyone elsewhere.
pub fn safe_next(next: &str) -> Option<&str> {
    let ok = next.starts_with('/')
        && !next.starts_with("//")
        && !next.contains('\\')
        && next.bytes().all(|b| b.is_ascii_graphic());
    ok.then_some(next)
}

fn expired_page() -> Response {
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{name}</title>\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<style>body{{font:16px/1.5 system-ui,sans-serif;max-width:36rem;margin:4rem auto;padding:0 1rem}}\
code{{background:#8882;padding:.1rem .3rem;border-radius:4px}}</style></head><body>\
<h1>This link has expired</h1>\
<p>Sign-in links from {name} work once, for two minutes. Run <code>{bin} open</code> in a \
terminal to open the dashboard again.</p></body></html>",
        name = brand::NAME,
        bin = brand::BIN,
    );
    (
        StatusCode::UNAUTHORIZED,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        html,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn nonce_is_single_use() {
        let n = Nonces::default();
        let k = n.issue().unwrap();
        assert_eq!(k.len(), NONCE_BYTES * 2);
        assert!(!n.redeem("nope"));
        assert!(n.redeem(&k));
        assert!(!n.redeem(&k));
    }

    #[test]
    fn nonce_expires() {
        let n = Nonces::default();
        let t0 = Instant::now();
        let k = n.issue_at(t0).unwrap();
        assert!(!n.redeem_at(&k, t0 + NONCE_TTL + Duration::from_secs(1)));
        // Used up by the failed attempt too.
        assert!(!n.redeem_at(&k, t0));
        let k = n.issue_at(t0).unwrap();
        assert!(n.redeem_at(&k, t0 + NONCE_TTL - Duration::from_secs(1)));
    }

    #[test]
    fn nonces_are_bounded() {
        let n = Nonces::default();
        let t0 = Instant::now();
        let first = n.issue_at(t0).unwrap();
        let rest: Vec<_> = (0..MAX_NONCES).map(|_| n.issue_at(t0).unwrap()).collect();
        assert_eq!(n.live.lock().unwrap().len(), MAX_NONCES);
        assert!(!n.redeem_at(&first, t0), "oldest dropped");
        assert!(n.redeem_at(&rest[MAX_NONCES - 1], t0));
    }

    #[test]
    fn next_must_stay_on_this_origin() {
        assert_eq!(safe_next("/"), Some("/"));
        assert_eq!(safe_next("/sessions?x=1#y"), Some("/sessions?x=1#y"));
        for bad in [
            "https://evil.example/",
            "//evil.example/",
            "/\\evil.example",
            "\\\\evil.example",
            "evil.example",
            "javascript:alert(1)",
            "/a b",
            "/a\r\nSet-Cookie: x=1",
            "",
        ] {
            assert_eq!(safe_next(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn cookie_parsing() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; fleetperch_ui_7420=s3cret; b=2"),
        );
        assert!(has_cookie(&h, 7420, "s3cret"));
        assert!(!has_cookie(&h, 7421, "s3cret"), "port is part of the name");
        assert!(!has_cookie(&h, 7420, "other"));
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("fleetperch_ui_7420=s3cre"),
        );
        assert!(!has_cookie(&h, 7420, "s3cret"));
    }
}
