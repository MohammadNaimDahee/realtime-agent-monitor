//! Running the monitor in the background: start detached, stop, restart.
//!
//! The running monitor is found through `daemon.json` in the data directory, and is only
//! touched after `/api/health` on that port confirms it is ours.

use crate::paths::{self, DaemonInfo};
use anyhow::{bail, Context, Result};
use fleetperch_core::brand;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How the monitor should be started again by `restart` or after `update`.
#[derive(Debug, Clone)]
pub struct StartArgs {
    pub port: u16,
    pub import_days: u64,
    pub no_notify: bool,
}

impl StartArgs {
    pub fn from_info(info: &DaemonInfo) -> Self {
        Self {
            port: info.port,
            import_days: info.import_days.unwrap_or(3),
            no_notify: info.no_notify,
        }
    }
}

/// Minimal HTTP/1.1 request to the local monitor. Returns (status, body).
fn request(port: u16, method: &str, path: &str, token: Option<&str>) -> Result<(u16, String)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(300))?;
    s.set_read_timeout(Some(Duration::from_secs(3)))?;
    s.set_write_timeout(Some(Duration::from_secs(1)))?;
    let auth = token
        .map(|t| format!("{}: {t}\r\n", brand::TOKEN_HEADER))
        .unwrap_or_default();
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{auth}Content-Length: 0\r\nConnection: close\r\n\r\n"
    )?;
    let mut resp = String::new();
    s.take(64 * 1024).read_to_string(&mut resp)?;
    let status = resp
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .context("bad HTTP response")?;
    let body = resp.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
    Ok((status, body.to_owned()))
}

/// A one-time `http://127.0.0.1:<port>/auth?k=<nonce>` link that signs a browser in to the
/// monitor on `port`. Asked for with the token from `dir`.
pub fn sign_in_url(dir: &Path, port: u16) -> Result<String> {
    let token = std::fs::read_to_string(dir.join(paths::TOKEN_FILE))
        .with_context(|| format!("reading the access token in {}", dir.display()))?;
    let (status, body) = request(port, "POST", "/api/auth/link", Some(token.trim()))?;
    match status {
        200 => {}
        401 => bail!(
            "{} on port {port} rejected the access token in {}. Is it running with another data directory?",
            brand::NAME,
            dir.display()
        ),
        404 => bail!(
            "the running {} is too old to sign in this way. Run `{} restart`.",
            brand::NAME,
            brand::BIN
        ),
        s => bail!("{} answered HTTP {s}", brand::NAME),
    }
    // axum sends small JSON bodies with a Content-Length, never chunked.
    let v: serde_json::Value = serde_json::from_str(body.trim()).context("bad sign-in reply")?;
    let path = v["path"]
        .as_str()
        .filter(|p| p.starts_with("/auth?k="))
        .context("bad sign-in reply")?;
    Ok(format!("http://127.0.0.1:{port}{path}"))
}

/// The monitor that `daemon.json` points at, if it is running and answers as ours.
pub fn running(dir: &Path) -> Option<DaemonInfo> {
    let info = paths::read_daemon_info(dir)?;
    answers_on(info.port).then_some(info)
}

/// Some FleetPerch (for any data directory) answers on this port.
pub fn answers_on(port: u16) -> bool {
    let Ok((status, body)) = request(port, "GET", "/api/health", None) else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(&body)
        .is_ok_and(|v| status == 200 && v["name"] == brand::NAME)
}

fn port_free(port: u16) -> bool {
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(200),
    )
    .is_err()
}

fn wait_until(timeout: Duration, mut ok: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    ok()
}

/// Stop the running monitor. Returns how it was running, or `None` if it was not.
pub fn stop(dir: &Path) -> Result<Option<StartArgs>> {
    let Some(info) = running(dir) else {
        return Ok(None);
    };
    let token = std::fs::read_to_string(dir.join(paths::TOKEN_FILE)).unwrap_or_default();
    let asked = matches!(
        request(info.port, "POST", "/api/shutdown", Some(token.trim())),
        Ok((202, _))
    );
    if !asked {
        // Versions before 0.2 have no shutdown endpoint: they stop on Ctrl-C (SIGINT).
        interrupt(info.pid)?;
    }
    if !wait_until(Duration::from_secs(10), || port_free(info.port)) {
        bail!(
            "{} (pid {}) did not stop within 10 seconds",
            brand::NAME,
            info.pid
        );
    }
    Ok(Some(StartArgs::from_info(&info)))
}

#[cfg(unix)]
fn interrupt(pid: u32) -> Result<()> {
    let ok = Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()?
        .success();
    if !ok {
        bail!("could not stop pid {pid}");
    }
    Ok(())
}

#[cfg(windows)]
fn interrupt(pid: u32) -> Result<()> {
    let ok = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .stdout(Stdio::null())
        .status()?
        .success();
    if !ok {
        bail!("could not stop pid {pid}");
    }
    Ok(())
}

/// Start `exe` as a background monitor that outlives this terminal, and wait until it answers.
pub fn spawn(exe: &Path, data_dir: Option<&PathBuf>, args: &StartArgs) -> Result<DaemonInfo> {
    let dir = paths::ensure_data_dir(data_dir)?;
    let log_path = dir.join("daemon.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .with_context(|| format!("opening {}", log_path.display()))?;
    let mut cmd = Command::new(exe);
    if let Some(d) = data_dir {
        cmd.arg("--data-dir").arg(d);
    }
    cmd.args([
        "start",
        "--no-open",
        "--port",
        &args.port.to_string(),
        "--import-days",
        &args.import_days.to_string(),
    ]);
    if args.no_notify {
        cmd.arg("--no-notify");
    }
    cmd.stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0); // not stopped by Ctrl-C or closing this terminal
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    let mut info = None;
    let up = wait_until(Duration::from_secs(15), || {
        if let Ok(Some(_)) = child.try_wait() {
            return true; // exited early: reported below
        }
        info = running(&dir).filter(|i| i.pid == child.id());
        info.is_some()
    });
    match info {
        Some(i) if up => Ok(i),
        _ => bail!("{} did not start. See {}", brand::NAME, log_path.display()),
    }
}

pub fn print_started(info: &DaemonInfo) {
    println!(
        "{} {} is running in the background: http://127.0.0.1:{} (pid {})",
        brand::NAME,
        info.version,
        info.port,
        info.pid
    );
    println!("Open the dashboard with `{} open`.", brand::BIN);
}
