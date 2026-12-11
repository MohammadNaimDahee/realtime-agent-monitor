//! Native desktop notifications without extra dependencies.

use fleetperch_core::{brand, Attention};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::process::{Command, Stdio};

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
