---
title: "Getting started: install and first run"
description: "Install FleetPerch with one command, Homebrew, npm, Cargo, Scoop or winget (or build it from source), start the local dashboard on 127.0.0.1:7420, add optional Claude Code hooks with fleetperch init and remove them again."
howto: true
llmsSection: Docs
order: 2
---

FleetPerch is a single local program: start it and it opens a dashboard at `http://127.0.0.1:7420` that shows your Claude Code and Codex CLI sessions in real time.

## Install with one command

macOS and Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/latest/download/fleetperch-installer.sh | sh
```

Windows (PowerShell):

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/latest/download/fleetperch-installer.ps1 | iex"
```

With a package manager:

| | Install | Upgrade |
| --- | --- | --- |
| Homebrew (macOS, Linux) | `brew trust mohammadnaimdahee/tap`, then `brew install MohammadNaimDahee/tap/fleetperch` | `brew upgrade fleetperch` |
| npm (any OS with Node 14.18+) | `npm i -g fleetperch` | `npm i -g fleetperch@latest` |
| Cargo (builds from source) | `cargo install fleetperch --locked` | the same command |
| Scoop (Windows) | `scoop bucket add fleetperch https://github.com/MohammadNaimDahee/scoop-bucket`, then `scoop install fleetperch/fleetperch` | `scoop update fleetperch` |
| winget (Windows) | `winget install FleetPerch.FleetPerch` (once Microsoft approves the listing) | `winget upgrade --id FleetPerch.FleetPerch` |

Homebrew asks you to trust a tap that is not part of Homebrew itself, once.

Desktop app (preview): the same dashboard in its own window, with a tray icon. Download it from the [latest release](https://github.com/MohammadNaimDahee/realtime-agent-monitor/releases/latest): `.dmg` for macOS (Apple silicon or Intel), `.msi` or `-setup.exe` for Windows, `.AppImage` or `.deb` for Linux. The macOS app isn't notarized yet, so the first time, open it from System Settings → Privacy & Security → Open Anyway (macOS 15 and later), or Control-click the app and choose Open (macOS 14 and earlier).

Then start it in the background and open the dashboard:

```sh
fleetperch start -d
fleetperch open
```

`fleetperch open` opens the dashboard signed in. The sign-in is kept by your browser, so after the first time you can bookmark `http://127.0.0.1:7420` and open it directly. A browser that is not signed in shows "Open FleetPerch with `fleetperch open`" and no data ([why](/docs/privacy-security/#how-is-the-local-server-protected)).

Later, `fleetperch update` installs the newest release and restarts it. If a package manager installed FleetPerch, it prints that package manager's upgrade command instead.

## Or build from source

To work on FleetPerch or run the newest code:

```sh
git clone https://github.com/MohammadNaimDahee/realtime-agent-monitor.git
cd realtime-agent-monitor
pnpm -C ui install && pnpm -C ui build      # build the dashboard (embedded into the binary)
cargo run --release -p fleetperch -- start  # opens http://127.0.0.1:7420
```

## What do I need to build from source?

- **Rust** (stable toolchain)
- **Node.js 22+** and **pnpm** (only to build the dashboard)
- Desktop notifications appear on macOS, Windows and Linux. On Windows they arrive as toasts in the Action Center. On Linux they go through the desktop's notification service (GNOME and KDE on Ubuntu work as they are). Use **Settings → Notifications → Send a test** to check that your OS lets them through.

## Step 1: Get the source

```sh
git clone https://github.com/MohammadNaimDahee/realtime-agent-monitor.git
cd realtime-agent-monitor
```

## Step 2: Build the dashboard

The React dashboard is compiled once and embedded into the binary.

```sh
pnpm -C ui install && pnpm -C ui build
```

## Step 3: Start FleetPerch

```sh
cargo run --release -p fleetperch -- start
```

This starts the local daemon on `127.0.0.1:7420` and opens the dashboard in your browser, signed in. On the first start it imports sessions that were active in the last 3 days, then follows new activity live.

Useful options for `fleetperch start`:

| Option | What it does |
|---|---|
| `--port <n>` | Listen on another port (default `7420`). |
| `--no-open` | Don't open the browser (open it later with `fleetperch open`). |
| `--import-days <n>` | How far back to import on the first start (default `3`). |
| `--no-notify` | Turn off desktop notifications. |
| `--data-dir <path>` | Use another data directory (default `$FLEETPERCH_HOME` or `~/.fleetperch`). |

## Step 4: Optionally add Claude Code hooks

Transcripts already give FleetPerch everything Claude Code does. Hooks add instant signals for **waiting for approval** and **finished its turn**.

```sh
cargo run --release -p fleetperch -- init
```

`fleetperch init` shows the exact change to `~/.claude/settings.json` and asks before applying it. It then:

- **merges** its hook entries into your existing settings (it never overwrites them),
- writes a **timestamped backup** next to the file (`settings.json.fleetperch-backup-<time>`),
- writes atomically, and is safe to run twice.

It registers the `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `Notification`, `Stop` and `SubagentStop` hooks, plus a `PermissionRequest` hook that lets you [approve or deny from the dashboard](/docs/approvals/) once you switch that on in Settings. No hook runs on every tool call. Each hook calls `fleetperch hook claude-code`, which always exits 0, so a stopped FleetPerch never blocks or slows Claude Code. Use `--yes` to apply without the prompt. Start a new Claude Code session afterwards: running sessions load hooks only when they start.

## Step 5: Remove the hooks when you want to

```sh
cargo run --release -p fleetperch -- uninstall
```

`fleetperch uninstall` removes only FleetPerch's own hook entries (and any containers left empty by that), keeps the rest of your settings, and backs up the file first. Your FleetPerch data stays in `~/.fleetperch` until you delete that folder.

## How do I try it without my own sessions?

Run the demo:

```sh
fleetperch demo
```

It opens a dashboard full of made-up Claude Code and Codex sessions: approvals, risky commands, subagents, a loop and token usage. The demo is a separate monitor with its own temporary folder and port. It never reads your real agents, never touches your hooks, settings or history, and sends no notifications. Press Ctrl-C to stop it; its files are then deleted. `--port` picks the port, `--no-open` prints a one-time sign-in link instead of opening the browser.

When nothing has been recorded yet, the dashboard's overview also shows which agents FleetPerch found on your machine and what to run next.

## Other commands

| Command | What it does |
|---|---|
| `fleetperch start -d` | Starts the monitor in the background, so you can close the terminal. Its log goes to `~/.fleetperch/daemon.log`. |
| `fleetperch open` | Opens the dashboard in your browser, signed in (`--print` prints the one-time link instead). After the first time, a bookmark of `http://127.0.0.1:7420` works too. |
| `fleetperch stop` / `fleetperch restart` | Stops or restarts the background monitor. `restart` keeps the port and options it was started with. |
| `fleetperch update` | Installs the latest release and restarts the monitor (asks first; `--check` only looks). Installs from Homebrew, cargo or source are told the command that updates them. It contacts GitHub only when you run it. |
| `fleetperch status` | Shows whether the monitor is running and which agents are detected. |
| `fleetperch import --days 30` | Backfills agent history without starting the server. |
| `fleetperch init` / `fleetperch uninstall` | Adds or removes the Claude Code hooks and the [OpenCode plugin](/docs/agents/opencode/). |
| `fleetperch service install` | Starts FleetPerch when you log in (launchd on macOS, systemd on Linux, the Run key on Windows). Shows the change and asks first; `service uninstall` removes it. See [start at login](/docs/commands/). |
| `fleetperch doctor` | Checks the setup (monitor, data, agents, hooks, service, notifications) and says how to fix each problem. Changes nothing. |
| `fleetperch export <session-id>` | Saves one session as Markdown or JSON (`--format json`, `-o file`). |

## Next steps

- [Monitor Claude Code](/docs/agents/claude-code/) and [monitor Codex CLI](/docs/agents/codex-cli/): exactly what is read.
- [Attention inbox and rules](/docs/attention-inbox/): what gets flagged and why.
- [All commands](/docs/commands/): start at login, check your setup, export sessions and `fleetperch run`.
- [Privacy and security](/docs/privacy-security/): what stays on your machine.
