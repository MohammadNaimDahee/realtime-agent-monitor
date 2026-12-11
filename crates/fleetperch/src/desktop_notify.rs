//! Native desktop notifications: macOS through FleetPerch's own small app bundle (falling back
//! to `osascript`), Linux over D-Bus, Windows as toasts.

use fleetperch_core::{brand, Attention};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::{Command, Stdio};

/// macOS: notifications go out as FleetPerch.app (set up by [`setup`]).
#[cfg(target_os = "macos")]
static MAC_APP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Prepare notifications for this daemon. On macOS this installs FleetPerch.app in the data
/// dir so notifications show FleetPerch's name and icon and a click opens the dashboard.
pub fn setup(data_dir: &std::path::Path, port: u16) {
    #[cfg(target_os = "macos")]
    {
        let ok = match crate::macos_app::install(data_dir, port) {
            Ok(_) => mac_notification_sys::set_application(brand::MACOS_BUNDLE_ID).is_ok(),
            Err(e) => {
                tracing::debug!("notifier app: {e}");
                false
            }
        };
        if !ok {
            tracing::info!("notifications fall back to osascript");
        }
        let _ = MAC_APP.set(ok);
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
    // The OS already labels FleetPerch.app's notifications with our name.
    #[cfg(target_os = "macos")]
    let title = if MAC_APP.get() == Some(&true) {
        agent_name.to_owned()
    } else {
        format!("{} · {agent_name}", brand::NAME)
    };
    #[cfg(not(target_os = "macos"))]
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
    if MAC_APP.get() == Some(&true) {
        let (title, body) = (title.to_owned(), body.to_owned());
        let spawned = std::thread::Builder::new()
            .name("notify".into())
            .spawn(move || {
                if let Err(e) = mac_notification_sys::send_notification(&title, None, &body, None) {
                    tracing::debug!("notification failed: {e}");
                }
            });
        if let Err(e) = spawned {
            tracing::debug!("notification thread failed: {e}");
        }
    } else {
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
