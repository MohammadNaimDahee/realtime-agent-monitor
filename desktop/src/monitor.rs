//! Finding, starting and talking to the FleetPerch monitor.
//!
//! The desktop app does not embed the daemon: it drives the bundled `fleetperch` binary
//! (a Tauri sidecar) through the same `start -d` / `stop` commands people use in a terminal,
//! so the app, the CLI and `fleetperch tui` all share one monitor and one data directory.

use anyhow::{bail, Context, Result};
use fleetperch_core::brand;
use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// `$FLEETPERCH_HOME`, else `~/.fleetperch` (same rule as the CLI).
pub fn data_dir() -> Result<PathBuf> {
    if let Some(d) = std::env::var_os(brand::ENV_HOME) {
        return Ok(PathBuf::from(d));
    }
    Ok(dirs::home_dir()
        .context("cannot determine the home directory")?
        .join(brand::DATA_DIR))
}

/// The bundled CLI next to this executable (where Tauri puts `externalBin` sidecars).
/// Release builds run only that one: a `fleetperch` found on PATH could be anything. Debug
/// builds (`cargo tauri dev`, where nothing is bundled) fall back to PATH.
pub fn sidecar() -> Result<PathBuf> {
    let name = format!("{}{}", brand::BIN, std::env::consts::EXE_SUFFIX);
    let bundled = std::env::current_exe()
        .context("locating the app")?
        .parent()
        .map(|d| d.join(&name))
        .context("locating the app's folder")?;
    if bundled.is_file() || cfg!(not(debug_assertions)) {
        Ok(bundled)
    } else {
        Ok(PathBuf::from(name))
    }
}

#[derive(Debug, Deserialize)]
struct DaemonInfo {
    port: u16,
}

/// Port of the monitor described by `daemon.json`, if it answers as FleetPerch.
pub fn running_port(dir: &Path) -> Option<u16> {
    let info: DaemonInfo =
        serde_json::from_slice(&std::fs::read(dir.join("daemon.json")).ok()?).ok()?;
    let (status, body) = request(info.port, "GET", "/api/health", None, None).ok()?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    (status == 200 && v["name"] == brand::NAME).then_some(info.port)
}

/// Attach to a running monitor, or start one in the background.
/// Returns the port and whether this app started it.
pub fn ensure_running(dir: &Path) -> Result<(u16, bool)> {
    if let Some(port) = running_port(dir) {
        return Ok((port, false));
    }
    let exe = sidecar()?;
    // `start -d` returns once the monitor answers (or fails with a pointer to daemon.log).
    let out = Command::new(&exe)
        .args(["start", "--detach", "--no-open"])
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {}", exe.display()))?;
    if !out.status.success() {
        bail!(
            "{} could not start:\n{}",
            brand::NAME,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    match running_port(dir) {
        Some(port) => Ok((port, true)),
        None => bail!(
            "{} started but does not answer. See {}",
            brand::NAME,
            dir.join("daemon.log").display()
        ),
    }
}

/// Stop the monitor through the CLI (graceful shutdown via its token-protected endpoint).
pub fn stop() -> Result<()> {
    let status = Command::new(sidecar()?)
        .arg("stop")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        bail!("`{} stop` failed", brand::BIN);
    }
    Ok(())
}

fn token(dir: &Path) -> Option<String> {
    let t = std::fs::read_to_string(dir.join("token")).ok()?;
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// Whether desktop notifications are on in the monitor's settings.
pub fn notifications_enabled(dir: &Path, port: u16) -> Result<bool> {
    let (status, body) = request(port, "GET", "/api/settings", token(dir).as_deref(), None)?;
    if status != 200 {
        bail!("settings: HTTP {status}");
    }
    let v: serde_json::Value = serde_json::from_str(&body)?;
    Ok(v["notifications"]["enabled"].as_bool().unwrap_or(true))
}

pub fn set_notifications(dir: &Path, port: u16, enabled: bool) -> Result<()> {
    let body = serde_json::json!({ "enabled": enabled }).to_string();
    let (status, _) = request(
        port,
        "POST",
        "/api/notifications",
        token(dir).as_deref(),
        Some(&body),
    )?;
    if status != 200 {
        bail!("notifications: HTTP {status}");
    }
    Ok(())
}

/// A one-time `/auth?k=<nonce>` path that signs the webview in (it sets the dashboard cookie
/// and redirects to the dashboard). Asked for with the token, like `fleetperch open` does.
pub fn sign_in_path(dir: &Path, port: u16) -> Result<String> {
    let token = token(dir).context("no access token in the data directory")?;
    let (status, body) = request(port, "POST", "/api/auth/link", Some(&token), None)?;
    match status {
        200 => {}
        404 => bail!(
            "the running {} is too old for this app. Run `{} restart`.",
            brand::NAME,
            brand::BIN
        ),
        s => bail!("sign-in: HTTP {s}"),
    }
    let v: serde_json::Value = serde_json::from_str(&body)?;
    v["path"]
        .as_str()
        .filter(|p| p.starts_with("/auth?k="))
        .map(str::to_owned)
        .context("bad sign-in reply")
}

/// Minimal HTTP/1.1 request to the local monitor. Returns (status, body).
fn request(
    port: u16,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> Result<(u16, String)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(2)))?;
    let auth = token
        .map(|t| format!("{}: {t}\r\n", brand::TOKEN_HEADER))
        .unwrap_or_default();
    let body = body.unwrap_or("");
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut resp = Vec::new();
    s.take(1024 * 1024).read_to_end(&mut resp)?;
    parse_response(&resp)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn parse_response(resp: &[u8]) -> Result<(u16, String)> {
    let head_end = find(resp, b"\r\n\r\n").context("bad HTTP response")?;
    let head = String::from_utf8_lossy(&resp[..head_end]);
    let body = &resp[head_end + 4..];
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .context("bad HTTP status line")?;
    let chunked = head.lines().any(|l| {
        l.to_ascii_lowercase()
            .starts_with("transfer-encoding: chunked")
    });
    let body = if chunked {
        dechunk(body)
    } else {
        body.to_vec()
    };
    Ok((status, String::from_utf8_lossy(&body).into_owned()))
}

/// Decode a `Transfer-Encoding: chunked` body (axum streams some responses that way).
fn dechunk(mut s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(line_end) = find(s, b"\r\n") {
        let size = String::from_utf8_lossy(&s[..line_end]);
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        let rest = &s[line_end + 2..];
        if n == 0 || rest.len() < n {
            break;
        }
        out.extend_from_slice(&rest[..n]);
        s = rest[n..].strip_prefix(b"\r\n").unwrap_or(&rest[n..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_chunked_responses() {
        let plain = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}";
        assert_eq!(parse_response(plain).unwrap(), (200, "{}".into()));
        let chunked = b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n3\r\n:1}\r\n0\r\n\r\n";
        assert_eq!(parse_response(chunked).unwrap(), (200, "{\"a\":1}".into()));
        // A chunk boundary inside a multi-byte character must not break decoding.
        let split = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\n\u{e9}".as_bytes();
        let mut split = split[..split.len() - 1].to_vec();
        split.extend_from_slice(b"\r\n1\r\n\xa9\r\n0\r\n\r\n");
        assert_eq!(parse_response(&split).unwrap().1, "\u{e9}");
        assert!(parse_response(b"garbage").is_err());
    }
}
