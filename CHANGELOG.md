# Changelog

All notable changes to FleetPerch are listed here. Versions follow [Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- Desktop notifications on Windows (native toasts).

### Changed

- On Linux, notifications go straight to the desktop's notification service over D-Bus, so `notify-send` no longer has to be installed. `notify-send` remains the fallback.

## 0.2.0 - 2026-12-10

The first release with ready-made downloads for macOS, Linux and Windows.

### Install

```sh
# macOS and Linux
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/latest/download/fleetperch-installer.sh | sh
# Windows (PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/latest/download/fleetperch-installer.ps1 | iex"
```

Then run `fleetperch start -d` and, optionally, `fleetperch init` for Claude Code hooks.

### New

- **Approve or deny from the dashboard.** Answer Claude Code's permission prompts in FleetPerch: Allow once, Always allow, or Deny with a reason. Off by default; if you don't answer in time, Claude Code asks in the terminal. FleetPerch never allows anything by itself.
- **Reminder to run `/compact`** when a live session's context passes 200K tokens (150K to 300K, or off, in Settings).
- **Notification settings:** switch desktop notifications on or off, get notified when an agent finishes its turn, and send a test.
- **Alerts show the full step:** expand any alert to see the whole command and its output, and jump straight to that step in the session.
- **Tools tab:** the tools each agent and subagent used, and every tool it could use (built-in and MCP, per server).
- **Subagent runs** get the same Summary, Files, Commands, Tools and Full activity views as a session.
- **New commands:** `fleetperch start -d` (background), `stop`, `restart`, and `update` (installs the latest release and restarts; asks first).
- **Per-project monitoring rules** for agents and subagents.

### Changed

- `fleetperch init` also adds a `PermissionRequest` hook (inactive until you switch approvals on). Run it again after updating.

## 0.1.0

Initial development version (build from source only): live timeline for Claude Code and Codex CLI, attention inbox, search, token usage, subagents, choosing what to monitor.
