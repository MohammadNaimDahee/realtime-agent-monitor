use anyhow::{Context, Result};
use fleetperch_core::brand;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// `$FLEETPERCH_HOME`, else `~/.fleetperch`.
pub fn data_dir(override_dir: Option<&PathBuf>) -> Result<PathBuf> {
    if let Some(d) = override_dir {
        return Ok(d.clone());
    }
    if let Some(d) = std::env::var_os(brand::ENV_HOME) {
        return Ok(PathBuf::from(d));
    }
    Ok(dirs::home_dir()
        .context("cannot determine home directory")?
        .join(brand::DATA_DIR))
}

pub fn ensure_data_dir(override_dir: Option<&PathBuf>) -> Result<PathBuf> {
    let d = data_dir(override_dir)?;
    std::fs::create_dir_all(&d).with_context(|| format!("creating {}", d.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    Ok(d)
}

/// Per-install secret protecting mutating endpoints. Created on first use, readable only by the user.
pub fn load_or_create_token(dir: &std::path::Path) -> Result<String> {
    let p = dir.join("token");
    if let Ok(t) = std::fs::read_to_string(&p) {
        let t = t.trim().to_owned();
        if t.len() >= 32 {
            return Ok(t);
        }
    }
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("random: {e}"))?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&p, &token)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(token)
}

/// Written by the running daemon so `fleetperch hook` knows where to send events.
#[derive(Debug, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub port: u16,
    pub pid: u32,
    pub version: String,
    /// How it was started, so `restart` and `update` can start it the same way.
    #[serde(default)]
    pub import_days: Option<u64>,
    #[serde(default)]
    pub no_notify: bool,
}

pub fn write_daemon_info(dir: &std::path::Path, info: &DaemonInfo) -> Result<()> {
    let tmp = dir.join("daemon.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(info)?)?;
    std::fs::rename(tmp, dir.join("daemon.json"))?;
    Ok(())
}

pub fn read_daemon_info(dir: &std::path::Path) -> Option<DaemonInfo> {
    serde_json::from_slice(&std::fs::read(dir.join("daemon.json")).ok()?).ok()
}
