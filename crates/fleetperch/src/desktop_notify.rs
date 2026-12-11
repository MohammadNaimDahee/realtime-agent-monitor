//! Native desktop notifications: macOS through `osascript`, Linux over D-Bus, Windows as toasts.
//!
//! macOS: posting as our own app (with our icon) needs a Developer ID–signed app bundle. An
//! ad-hoc signed bundle is refused notification permission, and the older "post as another
//! bundle" trick is silently dropped on current macOS (both checked on macOS 26), so
//! notifications appear as Script Editor's until FleetPerch ships a signed app.

use fleetperch_core::{brand, Attention};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::{Command, Stdio};

/// Prepare notifications for this daemon.
pub fn setup(data_dir: &std::path::Path, port: u16) {
    // 0.2.1 development builds left a FleetPerch.app here; it can't deliver notifications.
    #[cfg(target_os = "macos")]
    {
        let app = data_dir.join(format!("{}.app", brand::NAME));
        if app.join("Contents").join("Info.plist").exists() {
            let _ = Command::new("/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister")
                .arg("-u")
                .arg(&app)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = std::fs::remove_dir_all(&app);
        }
        let _ = port;
    }
    // Linux: the notification service shows FleetPerch's icon from a file.
    #[cfg(target_os = "linux")]
    {
        let path = data_dir.join("icon.png");
        let current = std::fs::read(&path).is_ok_and(|b| b == LINUX_ICON);
        if current || std::fs::write(&path, LINUX_ICON).is_ok() {
            let _ = ICON_PATH.set(path.to_string_lossy().into_owned());
        }
        let _ = port;
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = (data_dir, port);
}

#[cfg(target_os = "linux")]
const LINUX_ICON: &[u8] = include_bytes!("../assets/icon-256.png");
#[cfg(target_os = "linux")]
static ICON_PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn send(a: &Attention, agent_name: &str) {
    let title = format!("{} · {agent_name}", brand::NAME);
    let body = format!(
        "{}: {}",
        a.title,
        fleetperch_core::truncate_chars(&a.detail, 140)
    );
    send_text(&title, &body);
}

/// Desktop notifications work on this OS.
pub const SUPPORTED: bool = cfg!(any(
    target_os = "macos",
    target_os = "linux",
    target_os = "windows"
));

/// Show one notification with this title and body (fire and forget, never blocks the caller).
pub fn send_text(title: &str, body: &str) {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification {} with title {}",
            applescript_str(body),
            applescript_str(title)
        );
        let result = Command::new("osascript")
            .arg("-e")
            .arg(script)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Err(e) = result {
            tracing::debug!("notification failed: {e}");
        }
    }

    // Linux talks to the desktop's notification service over D-Bus; Windows shows a toast.
    // Both calls block briefly, so they run on their own thread, off the async runtime.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    {
        let (title, body) = (title.to_owned(), body.to_owned());
        let spawned = std::thread::Builder::new()
            .name("notify".into())
            .spawn(move || native(&title, &body));
        if let Err(e) = spawned {
            tracing::debug!("notification thread failed: {e}");
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let _ = (title, body);
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn native(title: &str, body: &str) {
    let mut n = notify_rust::Notification::new();
    n.summary(title).body(body).appname(brand::NAME);
    #[cfg(target_os = "linux")]
    if let Some(icon) = ICON_PATH.get() {
        n.icon(icon);
    }
    let Err(e) = n.show() else { return };
    tracing::debug!("notification failed: {e}");
    // No session bus reachable (unusual desktops, some daemon setups): try the notify-send CLI.
    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("notify-send")
            .arg("--app-name")
            .arg(brand::NAME)
            .arg(title)
            .arg(body)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(any(target_os = "macos", test))]
/// Quote a string as an AppleScript literal (no injection through quotes/backslashes).
fn applescript_str(s: &str) -> String {
    let escaped: String = s
        .chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| match c {
            '"' => vec!['\\', '"'],
            '\\' => vec!['\\', '\\'],
            c => vec![c],
        })
        .collect();
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    #[test]
    fn applescript_quoting() {
        assert_eq!(super::applescript_str(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(super::applescript_str("x\ny"), "\"xy\"");
    }
}
