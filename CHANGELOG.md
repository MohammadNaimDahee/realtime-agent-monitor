# Changelog

All notable changes to FleetPerch are listed here. Versions follow [Semantic Versioning](https://semver.org/).

## 0.4.0 - 2026-12-13

Try it without connecting anything: `fleetperch demo`.

### Added

- **Demo mode.** `fleetperch demo` opens a dashboard full of made-up Claude Code and Codex sessions, in a separate monitor with its own temporary folder and port. It never reads your real agents, hooks, settings or history, sends no notifications, and deletes its files when you press Ctrl-C.
- **Desktop app in every release (preview).** Installers for macOS (`.dmg`, Apple silicon and Intel), Windows (`.msi`, `-setup.exe`) and Linux (`.AppImage`, `.deb`) are attached to each GitHub release. The macOS app is ad-hoc signed, not yet notarized: open it the first time from System Settings → Privacy & Security → Open Anyway.
- **Getting started panel.** Until the first session is recorded, the overview shows which agents FleetPerch found on this machine, how to add the hooks (`fleetperch init`) and how to try the demo.

### Fixed

- Large numbers that round up now switch units: 999,960 tokens shows as "1M", not "1000K".

### Security

- Updated the bundled SQLite (rusqlite 0.41) for RUSTSEC-2026-0459: older SQLite could return uninitialized memory when opening a database with a crafted `-wal` file, which matters because FleetPerch reads OpenCode's database.

## 0.3.0 - 2026-12-11

Run `fleetperch init` after updating to add the new agents' hooks, then open the dashboard once with `fleetperch open`.

### Added

- **Agent graph.** The Subagents tab has a Graph view (open it from the subagent badge in the session list): the main agent, every subagent run (nested ones under the run that launched them), the tasks sent out, the reports handed back and Claude Code agent-to-agent messages (`SendMessage`), live. A subagent's report no longer counts as a new turn.
- **Cursor support.** `fleetperch init` adds observe-only hooks to `~/.cursor/hooks.json` (merged, backed up, removed by `uninstall`): prompts, replies, thinking, shell commands, file edits, MCP calls, errors and finished turns, live. Never blocks or approves anything.
- **Aider support.** Each repository's `.aider.chat.history.md` is followed live: prompts, replies, edits, commits, commands, errors, tokens and cost. Found in known project folders; add more with `fleetperch project-dirs add <dir>`.
- **OpenCode support.** `fleetperch init` offers a small OpenCode plugin that streams sessions live; permission requests and questions land in the Inbox.
- OpenCode history is imported read-only from `opencode.db` (last 3 days on start, `fleetperch import` for more).
- **GitHub Copilot CLI support.** Sessions under `~/.copilot/session-state/` show up live: prompts, replies, shell commands with exit codes, file edits, MCP calls, subagents, permission prompts, questions and token usage. `fleetperch init` can add optional hooks (in their own file, `~/.copilot/hooks/fleetperch.json`) for instant "finished" and "waiting" alerts; `fleetperch uninstall` removes them.
- `fleetperch service install|uninstall|status`: start FleetPerch at login (launchd, systemd user unit or XDG autostart, Windows Run key). Asks first.
- `fleetperch doctor`: read-only setup check with a fix for each problem.
- `fleetperch export <session-id>`: a session as Markdown or JSON. Also an Export button in the session view.
- **Phone and chat notifications (opt-in).** Send the same alerts as desktop notifications to ntfy, Slack, Discord or any webhook, with a "Send test" for each. Off by default; this sends data off your machine. Only the alert title is sent unless you turn on details, secrets are masked, and webhook URLs and tokens are stored readable only by you and never shown in full.
- **File conflicts.** The Inbox warns when two sessions, of the same or different agents, edit the same file within 10 minutes, and names both.
- Architecture decision records in `docs/adr/`.
- `fleetperch run -- <command>`: monitor any terminal agent without an integration (output, typed lines, child processes, exit code). The program runs exactly as usual, also when the monitor is off.
- **Replay** tab on every session: step through it with play/pause, 1×/4×/16× or skip-idle speed and a scrubber.
- **`fleetperch tui`: a terminal dashboard.** Live sessions, the attention inbox (resolve with `r`, dismiss with `d`) and the timeline of the session you open, with commands and their exit codes. Keyboard-driven, with `/` to filter.
- **Desktop app (preview)** in `desktop/`: the dashboard in its own window, with a tray icon to open it, pause notifications or quit. Build it yourself for now; see `desktop/README.md`.
- **Gemini CLI support.** Sessions appear live from Gemini CLI's chat recordings (`~/.gemini/tmp/*/chats/*.jsonl`). Optional hooks, added by `fleetperch init` after asking, flag approval waits and finished turns.
- **OpenTelemetry receiver.** Any agent can send OTLP/HTTP (JSON or protobuf) to `http://127.0.0.1:7420/v1/logs`, `/v1/traces` and `/v1/metrics`. FleetPerch understands Claude Code, Codex CLI and Gemini CLI telemetry and the GenAI semantic conventions. OTLP data from agents whose logs are already read is ignored unless you run `fleetperch otlp --include <agent>`.

### Changed

- **Open the dashboard with `fleetperch open`.** It opens the dashboard signed in; after that, a bookmark of `http://127.0.0.1:7420` works on its own. `fleetperch start` in a terminal still opens it signed in. **After updating, open the dashboard once with `fleetperch open`**: tabs left open from before show "Open FleetPerch with `fleetperch open`" until you do. `status`, `doctor`, `start -d`, `restart` and `update` point to it.
- `fleetperch start` exits cleanly when FleetPerch is already running.
- Config backups made by `init` and `uninstall` in the same second no longer overwrite each other.
- `restart` and `update` restart through the login service when it runs FleetPerch.
- `fleetperch update` recognizes Scoop, winget and npm installs and prints the right upgrade command instead of trying to replace a file the package manager owns.
- Agent hooks written by `fleetperch init` point at Homebrew's `bin/fleetperch` link (and Scoop's `current` folder) rather than the versioned folder, so they keep working after `brew upgrade` or `scoop update`.
- `fleetperch run --no-input` records output, commands and the exit code but not typed lines.

### Security

- **The dashboard's data now needs a credential, reads included.** Before, the access token was written into the dashboard page and only changes needed it, so any local client that could reach the port (a Docker container via `host.docker.internal`, another user account) could load the page, take the token, read every session and answer permission prompts. Now the page holds no secret, and every `/api` and `/ws` request needs the token header (hooks, CLI, `fleetperch tui`, `fleetperch run`, plugins) or the dashboard's sign-in cookie: `HttpOnly`, `SameSite=Strict`, holding a separate per-install secret (`~/.fleetperch/ui-secret`), set only through a one-time, two-minute link from `fleetperch open`. Secrets are compared in constant time. See ADR 0009.
- The OpenTelemetry receiver requires the per-install token (`x-fleetperch-token` header, set with `OTEL_EXPORTER_OTLP_HEADERS`; `fleetperch otlp` prints the exact lines). Requests are limited to 4 MB (also after gunzip) and 10,000 records, a few are handled at a time, and decoding runs off the async runtime.
- OTLP data goes only into its own `otel:<agent>:<id>` sessions and never changes a session read from logs or hooks. For log-read agents kept with `--include`, OTLP token usage, cost and "session ended" are skipped, so nothing is counted twice.
- `fleetperch run` masks secrets in typed lines before sending them, and checks for hidden input (password prompts) both before and after each key press.
- Config files edited by `init`/`uninstall` keep their permissions, are replaced at their target when they are symlinks, are flushed to disk before the rename, and their backups are readable only by you.
- Claude Code and Gemini CLI hook commands quote the binary path for the shell; `init` updates older hooks (`init --check` reports them as outdated) and `uninstall` still removes them.
- The desktop app only treats `tauri://localhost` and `http://tauri.localhost` as its own pages, and release builds run only the bundled `fleetperch`, never one from `PATH`.
- The macOS notarization workflow deletes the decoded API key on every exit.

### Fixed

- `fleetperch run` no longer stops reporting after a too-large request: requests are capped at 1.5 MB, and a batch the monitor rejects is dropped instead of retried forever. `/api/ingest` has an explicit 2 MB limit.
- `init` refuses (and changes nothing) when Claude Code's, Cursor's or Gemini CLI's `hooks`, or one of its event lists, is not in the documented shape, instead of replacing it.
- Aider history files no longer import runs older than the import window on first read, and long replies are parsed without copying the whole reply on every line.
- The project-log poller keeps running after an internal error.

## 0.2.1 - 2026-12-11

Run `fleetperch init` after updating: it adds one Claude Code hook for questions.

### Added

- **Answer Claude Code's questions from the dashboard.** When Claude asks you something (`AskUserQuestion`), the Inbox shows the question with its options. Pick one or more, or answer in your own words, and the answer goes straight back to Claude. Uses the same "Answer from the dashboard" switch and wait time as permission prompts; if you don't answer, Claude asks in the terminal as usual.
- **Codex questions in the Inbox.** When Codex asks you something (`request_user_input`), the Inbox shows the question and its options, and the item clears once you answer in Codex. Codex's other way of asking (`request_user_input_async`, which current Codex uses in plan mode) is shown the same way and clears with your next message.
- Desktop notifications on Windows (native toasts).

### Changed

- Desktop notifications are for things that need you: approvals, questions, risky commands, secret files and the /compact reminder. Warnings and info stay in the Inbox.
- On Linux, notifications go straight to the desktop's notification service over D-Bus, so `notify-send` no longer has to be installed (it remains the fallback), and they show FleetPerch's icon.

### Fixed

- A question in Claude Code showed as "Wants to use AskUserQuestion" with only Resolve and Dismiss, and Codex's non-blocking questions were shown as approvals.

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
