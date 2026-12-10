//! Native desktop notifications without extra dependencies.

use fleetperch_core::{brand, Attention};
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

/// Show one notification with this title and body (fire and forget).
pub fn send_text(title: &str, body: &str) {
    let result = if cfg!(target_os = "macos") {
        let script = format!(
            "display notification {} with title {}",
            applescript_str(body),
            applescript_str(title)
        );
        Command::new("osascript")
            .arg("-e")
            .arg(script)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else if cfg!(target_os = "linux") {
        Command::new("notify-send")
            .arg("--app-name")
            .arg(brand::NAME)
            .arg(title)
            .arg(body)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else {
        // Windows toast support comes with the desktop app; the dashboard shows alerts meanwhile.
        return;
    };
    if let Err(e) = result {
        tracing::debug!("notification failed: {e}");
    }
}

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
