//! The product's name lives here, and only here, on the Rust side.

pub const NAME: &str = "FleetPerch";
pub const BIN: &str = "fleetperch";
/// Directory under the user's home holding the database, token and config.
pub const DATA_DIR: &str = ".fleetperch";
pub const ENV_HOME: &str = "FLEETPERCH_HOME";
pub const DEFAULT_PORT: u16 = 7420;
pub const TOKEN_HEADER: &str = "x-fleetperch-token";
/// macOS bundle id of the small app that sends notifications and opens the dashboard on click.
pub const MACOS_BUNDLE_ID: &str = "dev.fleetperch.notifier";
pub const TAGLINE: &str = "Open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.";
