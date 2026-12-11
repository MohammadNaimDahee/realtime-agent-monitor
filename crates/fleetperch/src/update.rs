//! `fleetperch update`: check GitHub Releases for a newer version and install it.
//!
//! Only runs when the user asks for it (no background checks). Installs made by the release
//! installers (shell / PowerShell) carry an install receipt and are updated in place;
//! other installs are told which command updates them.

use crate::{daemon, init, paths, service};
use anyhow::{Context, Result};
use axoupdater::AxoUpdater;
use fleetperch_core::brand;
use std::path::{Path, PathBuf};

const REPO: &str = env!("CARGO_PKG_REPOSITORY");
/// winget package identifier. Keep in sync with packaging/winget/.
const WINGET_ID: &str = "FleetPerch.FleetPerch";
/// npm package name. Keep in sync with `npm-scope`/`npm-package` in dist-workspace.toml.
const NPM_PACKAGE: &str = "fleetperch";

#[derive(Debug, PartialEq)]
enum InstallKind {
    Homebrew,
    Scoop,
    Winget,
    Npm,
    Source,
    /// Has an install receipt from the release installer.
    Installer,
    Cargo,
    Unknown,
}

fn has(path: &Path, part: &str) -> bool {
    path.components().any(|c| c.as_os_str() == part)
}

/// Case-insensitive `has`, for Windows paths.
fn has_ci(path: &Path, part: &str) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(part))
}

fn install_kind(exe: &Path, has_receipt: bool) -> InstallKind {
    let s = exe.to_string_lossy();
    if has(exe, "Cellar") || s.starts_with("/opt/homebrew/") || s.contains("/linuxbrew/") {
        InstallKind::Homebrew
    } else if has_ci(exe, "scoop") && has_ci(exe, "apps") {
        // <root>\apps\fleetperch\<ver>\fleetperch.exe
        InstallKind::Scoop
    } else if has_ci(exe, "WinGet") && has_ci(exe, "Packages") {
        // %LOCALAPPDATA%\Microsoft\WinGet\Packages\<id>_<source>\fleetperch.exe (portable)
        InstallKind::Winget
    } else if has(exe, "node_modules") && has(exe, ".bin_real") {
        // The dist npm wrapper downloads the binary into <pkg>/node_modules/.bin_real/.
        InstallKind::Npm
    } else if has(exe, "target") && (has(exe, "release") || has(exe, "debug")) {
        InstallKind::Source
    } else if has_receipt {
        InstallKind::Installer
    } else if exe.parent().is_some_and(|p| p.ends_with(".cargo/bin")) {
        InstallKind::Cargo
    } else {
        InstallKind::Unknown
    }
}

pub fn run(data_dir: Option<&PathBuf>, check_only: bool, yes: bool) -> Result<()> {
    let exe = std::env::current_exe().context("locating the fleetperch binary")?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let current = env!("CARGO_PKG_VERSION");

    let mut updater = AxoUpdater::new_for(brand::BIN);
    let has_receipt = updater.load_receipt().is_ok()
        && updater
            .check_receipt_is_for_this_executable()
            .unwrap_or(false);
    match install_kind(&exe, has_receipt) {
        InstallKind::Installer => {}
        InstallKind::Homebrew => {
            println!("{} {current} was installed with Homebrew. Update it with:\n\n  brew upgrade {}\n  {} restart", brand::NAME, brand::BIN, brand::BIN);
            return Ok(());
        }
        InstallKind::Scoop => {
            println!("{} {current} was installed with Scoop. Update it with:\n\n  scoop update {}\n  {} restart", brand::NAME, brand::BIN, brand::BIN);
            return Ok(());
        }
        InstallKind::Winget => {
            println!("{} {current} was installed with winget. Update it with:\n\n  winget upgrade --id {WINGET_ID}\n  {} restart", brand::NAME, brand::BIN);
            return Ok(());
        }
        InstallKind::Npm => {
            println!("{} {current} was installed with npm. Update it with:\n\n  npm install -g {NPM_PACKAGE}@latest\n  {} restart", brand::NAME, brand::BIN);
            return Ok(());
        }
        InstallKind::Source => {
            println!(
                "{} {current} is a build from source ({}). Update it with:\n\n  git pull\n  pnpm -C ui install && pnpm -C ui build\n  cargo build --release -p {}\n  {} restart",
                brand::NAME,
                exe.display(),
                brand::BIN,
                brand::BIN
            );
            return Ok(());
        }
        InstallKind::Cargo => {
            println!(
                "{} {current} was installed with cargo. Update it with:\n\n  cargo install {} --locked\n  {} restart",
                brand::NAME,
                brand::BIN,
                brand::BIN
            );
            return Ok(());
        }
        InstallKind::Unknown => {
            println!(
                "{} {current} at {} was not installed by the {} installer, so it can't update itself.\n\
                 Download the latest version from {REPO}/releases/latest",
                brand::NAME,
                exe.display(),
                brand::NAME
            );
            return Ok(());
        }
    }

    println!("Checking for a newer version of {}…", brand::NAME);
    let rt = tokio::runtime::Runtime::new()?;
    let latest = rt
        .block_on(updater.query_new_version())
        .context("checking GitHub Releases")?
        .map(|v| v.to_string());
    let needed = rt.block_on(updater.is_update_needed())?;
    let Some(latest) = latest.filter(|_| needed) else {
        println!("You have the latest version ({current}).");
        return Ok(());
    };
    println!(
        "{} {latest} is available (you have {current}).",
        brand::NAME
    );
    println!("What's new: {REPO}/releases/tag/v{latest}");
    if check_only {
        println!("Install it with `{} update`.", brand::BIN);
        return Ok(());
    }
    if !yes && !init::confirm("Install it now?") {
        println!("Not updated.");
        return Ok(());
    }

    let dir = paths::data_dir(data_dir)?;
    let was_running = daemon::running(&dir).map(|i| daemon::StartArgs::from_info(&i));
    updater.disable_installer_stdout();
    rt.block_on(updater.run())
        .context("installing the update")?;
    println!("Updated {} to {latest}.", brand::NAME);

    if let Some(args) = was_running {
        // Restart through the login service when it runs the monitor, so it stays supervised.
        let info = match service::restart_managed(data_dir)? {
            Some(info) => info,
            None => {
                daemon::stop(&dir)?;
                daemon::spawn(&exe, data_dir, &args)?
            }
        };
        daemon::print_started(&info);
    } else {
        println!("Start it with `{} start`.", brand::BIN);
    }
    // Let the new binary say whether its hooks differ from the installed ones.
    let _ = std::process::Command::new(&exe)
        .args(["init", "--check"])
        .status();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_how_it_was_installed() {
        let k = |p: &str, r| install_kind(Path::new(p), r);
        assert_eq!(
            k(
                "/opt/homebrew/Cellar/fleetperch/0.2.0/bin/fleetperch",
                false
            ),
            InstallKind::Homebrew
        );
        assert_eq!(
            k("/home/linuxbrew/.linuxbrew/bin/fleetperch", false),
            InstallKind::Homebrew
        );
        assert_eq!(
            k(
                "/home/me/src/realtime-agent-monitor/target/release/fleetperch",
                true
            ),
            InstallKind::Source
        );
        assert_eq!(
            k("/home/me/.cargo/bin/fleetperch", true),
            InstallKind::Installer
        );
        assert_eq!(
            k("/home/me/.cargo/bin/fleetperch", false),
            InstallKind::Cargo
        );
        assert_eq!(k("/usr/local/bin/fleetperch", false), InstallKind::Unknown);
        assert_eq!(
            k(
                "/c/Users/me/scoop/apps/fleetperch/0.2.1/fleetperch.exe",
                false
            ),
            InstallKind::Scoop
        );
        assert_eq!(
            k(
                "/c/Users/me/AppData/Local/Microsoft/WinGet/Packages/FleetPerch.FleetPerch_Microsoft.Winget.Source_8wekyb3d8bbwe/fleetperch.exe",
                false
            ),
            InstallKind::Winget
        );
        assert_eq!(
            k(
                "/usr/local/lib/node_modules/fleetperch/node_modules/.bin_real/fleetperch",
                false
            ),
            InstallKind::Npm
        );
    }
}
