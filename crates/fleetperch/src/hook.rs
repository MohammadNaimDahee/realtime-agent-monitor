//! `fleetperch hook <agent>`: invoked by an agent's hook system with a JSON payload on stdin.
//! Must be fast and must never break the agent: it always exits 0 and prints nothing.

use crate::paths;
use fleetperch_core::brand;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const MAX_PAYLOAD: u64 = 4 * 1024 * 1024;

pub fn run(agent: &str, data_dir: Option<&std::path::PathBuf>) {
    if let Err(e) = try_run(agent, data_dir) {
        // Never surface errors to the agent; log only when debugging.
        if std::env::var_os("FLEETPERCH_DEBUG").is_some() {
            eprintln!("{} hook: {e:#}", brand::BIN);
        }
    }
}

fn try_run(agent: &str, data_dir: Option<&std::path::PathBuf>) -> anyhow::Result<()> {
    let mut body = Vec::new();
    std::io::stdin().take(MAX_PAYLOAD).read_to_end(&mut body)?;
    let dir = paths::data_dir(data_dir)?;
    let Some(info) = paths::read_daemon_info(&dir) else {
        return Ok(()); // daemon not running: nothing to do
    };
    let token = std::fs::read_to_string(dir.join("token"))?
        .trim()
        .to_owned();
    if !agent.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        anyhow::bail!("invalid agent id");
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], info.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(300))?;
    stream.set_write_timeout(Some(Duration::from_millis(500)))?;
    stream.set_read_timeout(Some(Duration::from_millis(1500)))?;
    let head = format!(
        "POST /api/hooks/{agent} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{hdr}: {token}\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        port = info.port,
        hdr = brand::TOKEN_HEADER,
        len = body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(&body)?;
    // Wait briefly for the response so the event is stored before the agent moves on.
    let mut sink = [0u8; 256];
    let _ = stream.read(&mut sink);
    Ok(())
}
