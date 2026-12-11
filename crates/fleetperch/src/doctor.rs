//! `fleetperch doctor`: read-only diagnostics, one line per check, a fix for each problem.
//!
//! Changes nothing: the data directory is not created, the database is opened read-only, and
//! agents' settings are only read. Prints paths and counts, never the token or transcripts.
//! Exits with status 1 when a critical check fails.

use crate::init::{self, HooksState};
use crate::{daemon, paths, service};
use anyhow::Result;
use fleetperch_core::brand;
use std::io::Write as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Ok,
    /// Neutral fact or optional suggestion.
    Info,
    /// Something works less well than it could.
    Warn,
    /// Broken. Critical failures make the exit status non-zero.
    Fail,
}

#[derive(Debug)]
struct Check {
    level: Level,
    title: String,
    hint: Option<String>,
    critical: bool,
}

impl Check {
    fn ok(title: impl Into<String>) -> Self {
        Self {
            level: Level::Ok,
            title: title.into(),
            hint: None,
            critical: false,
        }
    }
    fn info(title: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            level: Level::Info,
            title: title.into(),
            hint,
            critical: false,
        }
    }
    fn warn(title: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            level: Level::Warn,
            title: title.into(),
            hint: Some(hint.into()),
            critical: false,
        }
    }
    fn fail(title: impl Into<String>, hint: impl Into<String>) -> Self {
        Self {
            level: Level::Fail,
            title: title.into(),
            hint: Some(hint.into()),
            critical: true,
        }
    }

    fn line(&self) -> String {
        let mark = match self.level {
            Level::Ok => "✓",
            Level::Info => "·",
            Level::Warn => "!",
            Level::Fail => "✗",
        };
        let mut s = format!("  {mark} {}", self.title);
        if let Some(h) = &self.hint {
            let label = if self.level == Level::Info {
                "tip"
            } else {
                "fix"
            };
            s.push_str(&format!("\n      {label}: {h}"));
        }
        s
    }
}

fn bin() -> &'static str {
    brand::BIN
}

pub fn run(data_dir: Option<&PathBuf>) -> Result<()> {
    let dir = paths::data_dir(data_dir)?;
    let sections = [
        ("Monitor", monitor_checks(&dir)),
        ("Data", data_checks(&dir)),
        ("Agents", agent_checks()),
        ("Integration", integration_checks()),
    ];
    println!("{} {} doctor\n", brand::NAME, env!("CARGO_PKG_VERSION"));
    let mut critical = 0;
    let mut warnings = 0;
    for (name, checks) in &sections {
        println!("{name}");
        for c in checks {
            println!("{}", c.line());
            critical += usize::from(c.level == Level::Fail && c.critical);
            warnings += usize::from(matches!(c.level, Level::Warn | Level::Fail) && !c.critical);
        }
        println!();
    }
    println!(
        "Updates: `{} update --check` looks for a newer release (it contacts GitHub only then).",
        bin()
    );
    match (critical, warnings) {
        (0, 0) => println!("Everything looks good."),
        (0, w) => println!("No critical problems; {w} suggestion(s) above."),
        (c, _) => println!("{c} critical problem(s) above."),
    }
    std::io::stdout().flush()?;
    if critical > 0 {
        std::process::exit(1);
    }
    Ok(())
}

fn monitor_checks(dir: &Path) -> Vec<Check> {
    let mut v = Vec::new();
    let this = env!("CARGO_PKG_VERSION");
    match daemon::running(dir) {
        Some(i) => {
            let mut c = Check::ok(format!(
                "Running at http://127.0.0.1:{} (pid {}, version {})",
                i.port, i.pid, i.version
            ));
            if i.version != this {
                c = Check::warn(
                    format!(
                        "Running at http://127.0.0.1:{} is version {}, this binary is {this}",
                        i.port, i.version
                    ),
                    format!("`{} restart` runs this version", bin()),
                );
            }
            v.push(c);
            v.push(Check::info(
                "The dashboard needs a sign-in from this machine's user",
                Some(format!(
                    "`{} open` opens it signed in; afterwards http://127.0.0.1:{} works from a bookmark",
                    bin(),
                    i.port
                )),
            ));
            if i.no_notify {
                v.push(Check::info(
                    "Started with --no-notify: desktop notifications are off",
                    None,
                ));
            }
        }
        None => {
            let stale = paths::read_daemon_info(dir);
            let port = stale.as_ref().map_or(brand::DEFAULT_PORT, |i| i.port);
            let title = match &stale {
                Some(i) => format!("Not running (last seen on port {}, pid {})", i.port, i.pid),
                None => "Not running".to_owned(),
            };
            let busy = std::net::TcpStream::connect_timeout(
                &([127, 0, 0, 1], port).into(),
                std::time::Duration::from_millis(300),
            )
            .is_ok();
            let hint = if busy && daemon::answers_on(port) {
                format!(
                    "another {} (for a different data directory) uses port {port}; start this one with `{} start -d --port <n>`",
                    brand::NAME,
                    bin()
                )
            } else if busy {
                format!(
                    "port {port} is used by another program: stop it, or run `{} start -d --port <n>`",
                    bin()
                )
            } else {
                format!(
                    "`{} start -d` starts it now; `{} service install` starts it at login",
                    bin(),
                    bin()
                )
            };
            v.push(Check::fail(title, hint));
        }
    }
    match service::installed() {
        Some(s) => v.push(Check::ok(format!(
            "Starts at login: {} ({})",
            s.kind.describe(),
            s.location
        ))),
        None => v.push(Check::info(
            "Does not start at login",
            Some(format!("`{} service install` (optional)", bin())),
        )),
    }
    v.push(notification_check());
    v
}

fn notification_check() -> Check {
    if cfg!(target_os = "macos") {
        if Path::new("/usr/bin/osascript").exists() {
            Check::ok("Desktop notifications: osascript")
        } else {
            Check::warn(
                "Desktop notifications: /usr/bin/osascript not found",
                "notifications need macOS's osascript",
            )
        }
    } else if cfg!(windows) {
        Check::ok("Desktop notifications: Windows toasts")
    } else if cfg!(target_os = "linux") {
        let bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            || std::env::var_os("XDG_RUNTIME_DIR")
                .is_some_and(|d| Path::new(&d).join("bus").exists());
        if bus {
            Check::ok("Desktop notifications: D-Bus session bus")
        } else if in_path("notify-send") {
            Check::ok("Desktop notifications: notify-send")
        } else {
            Check::warn(
                "Desktop notifications: no D-Bus session bus and no notify-send",
                "run inside a desktop session, or install libnotify (notify-send)",
            )
        }
    } else {
        Check::info("Desktop notifications are not supported on this OS", None)
    }
}

fn in_path(prog: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(prog).is_file()))
}

fn data_checks(dir: &Path) -> Vec<Check> {
    let mut v = Vec::new();
    let start_hint = format!("`{} start -d` creates it on first start", bin());
    if !dir.is_dir() {
        v.push(Check::fail(
            format!("Data directory {} does not exist", dir.display()),
            start_hint,
        ));
        return v;
    }
    v.push(match private_mode(dir, 0o700) {
        Some(mode) => Check::warn(
            format!(
                "Data directory {} is readable by other users (mode {mode:o})",
                dir.display()
            ),
            format!("chmod 700 {}", dir.display()),
        ),
        None => Check::ok(format!("Data directory {}", dir.display())),
    });

    let token = dir.join(paths::TOKEN_FILE);
    match std::fs::read_to_string(&token) {
        Ok(t) if t.trim().len() >= 32 => v.push(match private_mode(&token, 0o600) {
            Some(mode) => Check::warn(
                format!("Access token is readable by other users (mode {mode:o})"),
                format!("chmod 600 {}", token.display()),
            ),
            None => Check::ok("Access token present"),
        }),
        Ok(_) => v.push(Check::fail(
            "Access token is too short or empty",
            format!(
                "delete {} and restart {} (`{} restart`); it creates a new one",
                token.display(),
                brand::NAME,
                bin()
            ),
        )),
        Err(_) => v.push(Check::fail("Access token missing", start_hint.clone())),
    }

    let ui_secret = dir.join(paths::UI_SECRET_FILE);
    if ui_secret.exists() {
        if let Some(mode) = private_mode(&ui_secret, 0o600) {
            v.push(Check::warn(
                format!("Dashboard sign-in secret is readable by other users (mode {mode:o})"),
                format!("chmod 600 {}", ui_secret.display()),
            ));
        }
    }

    let db = dir.join("fleetperch.db");
    if !db.exists() {
        v.push(Check::fail("Database missing", start_hint));
    } else {
        v.push(match db_summary(&db) {
            Ok((sessions, schema)) => Check::ok(format!(
                "Database opens ({sessions} sessions, schema v{schema})"
            )),
            Err(e) => Check::fail(
                format!("Database does not open: {e}"),
                format!(
                    "stop {} (`{} stop`), move {} aside, then start it again to rebuild from agent logs",
                    brand::NAME,
                    bin(),
                    db.display()
                ),
            ),
        });
    }
    v
}

/// Opened read-only: the doctor never migrates or writes the database.
fn db_summary(db: &Path) -> Result<(i64, i64)> {
    let conn = rusqlite::Connection::open_with_flags(
        db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_secs(2))?;
    let schema: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let sessions: i64 = conn.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))?;
    Ok((sessions, schema))
}

/// The file's permission bits when they allow more than `allowed` (Unix only).
#[cfg(unix)]
fn private_mode(path: &Path, allowed: u32) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path).ok()?.permissions().mode() & 0o777;
    (mode & !allowed != 0).then_some(mode)
}

#[cfg(not(unix))]
fn private_mode(_path: &Path, _allowed: u32) -> Option<u32> {
    None
}

fn agent_checks() -> Vec<Check> {
    let mut v = Vec::new();
    let mut found = 0;
    for a in fleetperch_adapters::all() {
        let roots = a.log_roots();
        // Agents without log files (OpenCode: plugin + database) are found by `detect`.
        if roots.is_empty() {
            if a.detect() {
                found += 1;
                v.push(Check::ok(format!("{}: found", a.display_name())));
            } else {
                v.push(Check::info(
                    format!("{}: not found", a.display_name()),
                    None,
                ));
            }
            continue;
        }
        let root = roots
            .iter()
            .find(|r| r.exists())
            .or(roots.first())
            .map(|r| r.display().to_string())
            .unwrap_or_default();
        if roots.iter().any(|r| r.exists()) {
            found += 1;
            v.push(Check::ok(format!("{}: {root}", a.display_name())));
        } else {
            v.push(Check::info(
                format!("{}: not found ({root})", a.display_name()),
                None,
            ));
        }
    }
    if found == 0 {
        v.push(Check::warn(
            "No supported agent's sessions found",
            "run a supported agent once; set CLAUDE_CONFIG_DIR, CODEX_HOME, COPILOT_HOME or XDG_DATA_HOME if it keeps data elsewhere",
        ));
    }
    v
}

fn integration_checks() -> Vec<Check> {
    let settings = init::claude_settings_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "~/.claude/settings.json".into());
    let init_hint = format!(
        "`{} init` shows the change and asks first (optional: instant alerts and dashboard approvals)",
        bin()
    );
    let copilot = match init::copilot::hooks_state() {
        init::copilot::HooksState::NoCopilot => {
            Check::info("GitHub Copilot CLI hooks: Copilot CLI not found", None)
        }
        init::copilot::HooksState::Current => Check::ok("GitHub Copilot CLI hooks installed"),
        init::copilot::HooksState::NotInstalled => Check::info(
            "GitHub Copilot CLI hooks not installed (optional: instant finished/waiting alerts)",
            Some(format!("`{} init` shows the file and asks first", bin())),
        ),
        init::copilot::HooksState::Outdated => Check::warn(
            "GitHub Copilot CLI hooks are from another version or path",
            format!("`{} init` updates them", bin()),
        ),
    };
    use crate::opencode_plugin::Health;
    let opencode = match crate::opencode_plugin::health() {
        Health::NoOpenCode => Check::info("OpenCode plugin: OpenCode not found", None),
        Health::Current => Check::ok("OpenCode plugin installed"),
        Health::NotInstalled => Check::warn(
            "OpenCode plugin not installed (needed for live OpenCode sessions)",
            format!("`{} init` shows the files and asks first", bin()),
        ),
        Health::Outdated => Check::warn(
            "OpenCode plugin is from another version",
            format!("`{} init` updates it", bin()),
        ),
        Health::Foreign => Check::warn(
            "OpenCode plugin folder holds files FleetPerch didn't write",
            "remove or rename that folder, then run init again",
        ),
    };
    let claude = match init::hooks_state() {
        HooksState::NoClaude => Check::info("Claude Code hooks: Claude Code not found", None),
        HooksState::Current => Check::ok(format!("Claude Code hooks installed ({settings})")),
        HooksState::NotInstalled => Check::warn(
            format!("Claude Code hooks not installed ({settings})"),
            init_hint,
        ),
        HooksState::Outdated => Check::warn(
            "Claude Code hooks are from another version or path",
            format!("`{} init` updates them", bin()),
        ),
        HooksState::Unreadable => Check::warn(
            format!("{settings} is not valid JSON"),
            "fix the file in an editor; FleetPerch never changes a file it can't parse",
        ),
    };
    use init::cursor::HooksState as CursorHooks;
    let cursor = match init::cursor::hooks_state() {
        CursorHooks::NoCursor => Check::info("Cursor hooks: Cursor not found", None),
        CursorHooks::Current => Check::ok("Cursor hooks installed (~/.cursor/hooks.json)"),
        CursorHooks::NotInstalled => Check::warn(
            "Cursor hooks not installed (needed for live Cursor sessions)",
            format!("`{} init` shows the change and asks first", bin()),
        ),
        CursorHooks::Outdated => Check::warn(
            "Cursor hooks are from another version or path",
            format!("`{} init` updates them", bin()),
        ),
        CursorHooks::Unreadable => Check::warn(
            "~/.cursor/hooks.json is not valid JSON",
            "fix the file in an editor; FleetPerch never changes a file it can't parse",
        ),
    };
    vec![claude, copilot, opencode, cursor]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_show_mark_and_hint() {
        assert_eq!(Check::ok("A").line(), "  ✓ A");
        assert_eq!(Check::fail("B", "do x").line(), "  ✗ B\n      fix: do x");
        assert_eq!(
            Check::info("C", Some("try y".into())).line(),
            "  · C\n      tip: try y"
        );
    }

    #[test]
    fn missing_data_dir_is_critical() {
        let tmp = std::env::temp_dir().join(format!("fp-doctor-missing-{}", std::process::id()));
        let checks = data_checks(&tmp);
        assert_eq!(checks.len(), 1);
        assert!(checks[0].critical && checks[0].level == Level::Fail);
    }

    #[test]
    fn data_dir_checks_read_only() {
        let tmp = std::env::temp_dir().join(format!("fp-doctor-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let token = "a".repeat(48);
        std::fs::write(tmp.join("token"), &token).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(tmp.join("token"), std::fs::Permissions::from_mode(0o600))
                .unwrap();
        }
        drop(fleetperch_core::store::Store::open(&tmp.join("fleetperch.db")).unwrap());
        let checks = data_checks(&tmp);
        let text: Vec<String> = checks.iter().map(Check::line).collect();
        assert!(checks.iter().all(|c| c.level == Level::Ok), "{text:#?}");
        assert!(
            text.iter().all(|l| !l.contains(&token)),
            "token never printed"
        );
        assert!(text[2].contains("0 sessions"));
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
