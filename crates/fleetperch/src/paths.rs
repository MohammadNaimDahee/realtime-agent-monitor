use anyhow::{Context, Result};
use fleetperch_core::brand;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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

/// The path other programs should store to run this binary (agent hooks, the login
/// service): one that survives a package-manager upgrade. Package managers keep each
/// version in its own directory and delete the old one on upgrade, so the versioned path
/// is replaced by the stable link when that link exists:
///
/// - Homebrew: `<prefix>/Cellar/fleetperch/<ver>/bin/fleetperch` → `<prefix>/bin/fleetperch`
/// - Scoop: `<root>/apps/fleetperch/<ver>/fleetperch.exe` → `<root>/apps/fleetperch/current/fleetperch.exe`
///
/// Every other path (installer, cargo, winget, npm, source builds) is returned unchanged.
pub fn stable_exe(exe: &Path) -> PathBuf {
    let s = exe.to_string_lossy();
    if let Some((prefix, _)) = s.split_once("/Cellar/") {
        let link = Path::new(prefix).join("bin").join(brand::BIN);
        if link.exists() {
            return link;
        }
    }
    if let Some(link) = scoop_current(exe) {
        if link.exists() {
            return link;
        }
    }
    exe.to_path_buf()
}

/// `…/apps/fleetperch/<ver>/<rest>` → `…/apps/fleetperch/current/<rest>`.
fn scoop_current(exe: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = exe.components().collect();
    let i = parts.windows(3).position(|w| {
        w[0].as_os_str().eq_ignore_ascii_case("apps")
            && w[1].as_os_str().eq_ignore_ascii_case(brand::BIN)
            && !w[2].as_os_str().eq_ignore_ascii_case("current")
    })?;
    let mut out: PathBuf = parts[..i + 2].iter().collect();
    out.push("current");
    out.extend(&parts[i + 3..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fp-paths-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn homebrew_cellar_path_is_kept_when_no_stable_link() {
        let p = Path::new("/nonexistent-prefix/Cellar/fleetperch/0.2.0/bin/fleetperch");
        assert_eq!(stable_exe(p), p);
    }

    #[test]
    fn homebrew_cellar_path_maps_to_prefix_bin() {
        let root = scratch("brew");
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(brand::BIN), b"").unwrap();
        let cellar = root.join("Cellar/fleetperch/0.2.0/bin/fleetperch");
        assert_eq!(stable_exe(&cellar), bin.join(brand::BIN));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scoop_version_dir_maps_to_current() {
        let root = scratch("scoop");
        let current = root.join("apps/fleetperch/current");
        std::fs::create_dir_all(&current).unwrap();
        std::fs::write(current.join("fleetperch.exe"), b"").unwrap();
        let versioned = root.join("apps/fleetperch/0.2.1/fleetperch.exe");
        assert_eq!(stable_exe(&versioned), current.join("fleetperch.exe"));
        // Already stable, or no `current` link: unchanged.
        assert_eq!(
            stable_exe(&current.join("fleetperch.exe")),
            current.join("fleetperch.exe")
        );
        let other = Path::new("/nonexistent/apps/fleetperch/0.2.1/fleetperch.exe");
        assert_eq!(stable_exe(other), other);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn other_installs_are_unchanged() {
        for p in [
            "/home/me/.cargo/bin/fleetperch",
            "/usr/local/bin/fleetperch",
            "/home/me/.npm-global/lib/node_modules/fleetperch/node_modules/.bin_real/fleetperch",
        ] {
            assert_eq!(stable_exe(Path::new(p)), Path::new(p));
        }
    }
}
