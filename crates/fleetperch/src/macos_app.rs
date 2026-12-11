//! macOS: a tiny `FleetPerch.app` in the data directory, so notifications carry FleetPerch's
//! name and icon, and clicking one opens the dashboard (not Script Editor, which is what
//! `osascript` notifications open).
//!
//! The bundle holds an Info.plist, the icon and a shell script that opens the dashboard. It is
//! written by the daemon (no download, no quarantine), registered with Launch Services, and
//! notifications are posted on its behalf. `fleetperch uninstall` leaves it with the data dir.

use fleetperch_core::brand;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ICON: &[u8] = include_bytes!("../assets/FleetPerch.icns");
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";

/// Write (or refresh) the app bundle and register it. Returns its path.
pub fn install(data_dir: &Path, port: u16) -> std::io::Result<PathBuf> {
    let app = data_dir.join(format!("{}.app", brand::NAME));
    let contents = app.join("Contents");
    let exe = format!("{}-open", brand::BIN);
    let mut changed = false;
    changed |= write_if_changed(&contents.join("Info.plist"), info_plist(&exe).as_bytes())?;
    changed |= write_if_changed(
        &contents
            .join("Resources")
            .join(format!("{}.icns", brand::NAME)),
        ICON,
    )?;
    let script = contents.join("MacOS").join(&exe);
    changed |= write_if_changed(&script, open_script(port).as_bytes())?;
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    }
    // Registering is cheap and idempotent; doing it every start also repairs a reset
    // Launch Services database.
    let _ = changed;
    {
        let _ = Command::new(LSREGISTER)
            .arg("-f")
            .arg(&app)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    Ok(app)
}

fn write_if_changed(path: &Path, data: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == data) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

fn info_plist(exe: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>{id}</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleExecutable</key><string>{exe}</string>
  <key>CFBundleIconFile</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>LSUIElement</key><true/>
  <key>NSUserNotificationAlertStyle</key><string>banner</string>
</dict>
</plist>
"#,
        id = brand::MACOS_BUNDLE_ID,
        name = brand::NAME,
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// Clicking a notification launches the app: open the dashboard's inbox.
fn open_script(port: u16) -> String {
    format!("#!/bin/sh\nexec /usr/bin/open \"http://127.0.0.1:{port}/#/inbox\"\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn bundle_files_are_well_formed() {
        let p = super::info_plist("fleetperch-open");
        assert!(p.contains("<string>dev.fleetperch.notifier</string>"));
        assert!(p.contains("<key>CFBundleExecutable</key><string>fleetperch-open</string>"));
        assert!(super::open_script(7420).contains("http://127.0.0.1:7420/#/inbox"));
        assert_eq!(&super::ICON[..4], b"icns");
    }
}
