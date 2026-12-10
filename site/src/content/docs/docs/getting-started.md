---
title: "Getting started: install and first run"
description: "Build FleetPerch from source, start the local dashboard on 127.0.0.1:7420, add optional Claude Code hooks with fleetperch init and remove them again."
howto: true
llmsSection: Docs
order: 2
---

FleetPerch is a single local program: start it and it opens a dashboard at `http://127.0.0.1:7420` that shows your Claude Code and Codex CLI sessions in real time. Until the first release ships, you build it from source, which takes four commands.

:::note[Packages are coming with the first release]
Planned install channels: `brew install fleetperch`, a `curl | sh` installer, winget/scoop and `cargo install fleetperch`. None of them is published yet.
:::

```sh
git clone https://github.com/MohammadNaimDahee/realtime-agent-monitor.git
cd realtime-agent-monitor
pnpm -C ui install && pnpm -C ui build      # build the dashboard (embedded into the binary)
cargo run --release -p fleetperch -- start  # opens http://127.0.0.1:7420
```

## What do I need?

- **Rust** (stable toolchain)
- **Node.js 22+** and **pnpm** (only to build the dashboard)
- Desktop notifications use the system notifier on macOS (`osascript`) and Linux (`notify-send`). Windows packages (winget/scoop) are planned with the first release.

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

This starts the local daemon on `127.0.0.1:7420` and opens the dashboard in your browser. On the first start it imports sessions that were active in the last 3 days, then follows new activity live.

Useful options for `fleetperch start`:

| Option | What it does |
|---|---|
| `--port <n>` | Listen on another port (default `7420`). |
| `--no-open` | Don't open the browser. |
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

The repository ships a generator for fictional demo data:

```sh
python3 scripts/demo/generate.py /tmp/fp-demo
CLAUDE_CONFIG_DIR=/tmp/fp-demo/claude CODEX_HOME=/tmp/fp-demo/codex \
  cargo run --release -p fleetperch -- start --data-dir /tmp/fp-demo/data --port 7498
```

## Other commands

| Command | What it does |
|---|---|
| `fleetperch status` | Shows whether the monitor is running and which agents are detected. |
| `fleetperch import --days 30` | Backfills agent history without starting the server. |
| `fleetperch init` / `fleetperch uninstall` | Adds or removes the Claude Code hooks. |

## Next steps

- [Monitor Claude Code](/docs/agents/claude-code/) and [monitor Codex CLI](/docs/agents/codex-cli/): exactly what is read.
- [Attention inbox and rules](/docs/attention-inbox/): what gets flagged and why.
- [Privacy and security](/docs/privacy-security/): what stays on your machine.
