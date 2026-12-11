//! The product's name lives here, and only here, on the Rust side.

pub const NAME: &str = "FleetPerch";
pub const BIN: &str = "fleetperch";
/// Directory under the user's home holding the database, token and config.
pub const DATA_DIR: &str = ".fleetperch";
pub const ENV_HOME: &str = "FLEETPERCH_HOME";
pub const DEFAULT_PORT: u16 = 7420;
pub const TOKEN_HEADER: &str = "x-fleetperch-token";
/// Prefix of the dashboard's session cookie; the port is appended (`fleetperch_ui_7420`)
/// because browsers share cookies across all ports of one host.
pub const UI_COOKIE_PREFIX: &str = "fleetperch_ui";
pub const TAGLINE: &str = "Open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.";
/// Reverse-DNS label of the login service (macOS LaunchAgent label; the base name of the
/// systemd user unit, XDG autostart entry and Windows Run value is `BIN` / `NAME`).
pub const SERVICE_LABEL: &str = "com.fleetperch.daemon";
