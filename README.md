# FleetPerch: realtime agent monitor for AI coding agents

> **FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.**

**Website and docs: [fleetperch.com](https://fleetperch.com)**

![FleetPerch overview: live sessions, agent activity and an attention inbox](docs/screenshots/overview.png)

FleetPerch (one word, sometimes written "Fleet Perch"; also known as Realtime Agent Monitor) watches every AI coding agent on your machine and shows, as it happens:

- **What each agent was asked**, and what it answered (including its thinking, where the agent exposes it)
- **Every tool call and shell command** it runs, and **every file it edits** (as diffs)
- **What needs your attention now**: an agent waiting for approval, a finished turn, errors, risky commands (`rm -rf ~`, `git push --force`, `curl | sh`, production deploys), reads of secret files, and loops. Click any alert to see the full command and jump to that exact step
- **Approve or deny from the dashboard**: answer Claude Code's permission prompts in FleetPerch (Allow once, Always allow, Deny with a reason). If you don't answer in time, Claude Code asks in the terminal; nothing is ever allowed automatically
- **Desktop notifications** on macOS and Linux when an agent needs you, optionally when it finishes, and a **reminder to run `/compact`** when a session's context grows past 200K tokens
- **Subagents** each agent launches (e.g. Claude Code's `Explore` or your own agents): what each run was asked, what it did and what it reported back, with the same Summary / Files / Commands / Tools / Full activity views as a session
- **Tools**: which tools each agent and subagent used, and every tool it could use (built-in and MCP, per server)
- **Tokens and context usage** per session, agent, model and day
- **Full-text search** across all of your agent history
- **Replay** any session step by step: play, pause, 1×/4×/16× or skip idle gaps, and scrub to any moment
- **Any other terminal agent** with `fleetperch run -- <command>` (for example `fleetperch run -- aider`): its output, the lines you type, the commands it starts and its exit code, with no integration needed
- **Your choice of what is monitored**: switch off whole agents, single subagents, project folders or models, or mute one session

Everything stays on your machine. FleetPerch runs a small local daemon bound to `127.0.0.1`, stores data in SQLite under `~/.fleetperch`, **redacts secrets before anything is stored**, and sends no telemetry. Reading its data takes a credential from your data directory, so containers and other user accounts on the same machine see nothing.

> **Status: early development (v0.2).** Claude Code, Codex CLI, OpenCode, GitHub Copilot CLI, Cursor and Aider work end to end: a live timeline, an attention inbox, search and token usage. Watch or star the repo to follow along.

## Screenshots

All screenshots use generated demo data (`scripts/demo/generate.py`), not real sessions.

**A session at a glance.** The latest request and reply, turns, subagents, files changed, issues and tools. Full prompts and output load only when you open them.

![Session summary](docs/screenshots/session.png)

**Subagents.** Every subagent run, with its task, its commands and edits, and the report it handed back.

![Subagent runs inside a session](docs/screenshots/subagents.png)

**Inbox.** Risky commands, secret-file reads, loops and finished turns, most severe first.

![Attention inbox](docs/screenshots/inbox.png)

<table>
<tr>
<td width="50%"><b>Usage.</b> Tokens per day, agent and model.<br><img src="docs/screenshots/usage.png" alt="Token usage by agent and model"></td>
<td width="50%"><b>Settings.</b> Choose which agents, subagents, projects, models and sessions are monitored.<br><img src="docs/screenshots/settings.png" alt="Monitoring settings"></td>
</tr>
</table>

## Supported agents

| Agent | How FleetPerch sees it | Status |
|---|---|---|
| Claude Code | Session transcripts + hooks | Working |
| Codex CLI | Session rollout files | Working |
| OpenCode | Plugin + read-only history import | Working |
| GitHub Copilot CLI | Session state (`~/.copilot/session-state`) + hooks | Working |
| Gemini CLI | Chat recordings + optional hooks (or OTLP) | New, not yet tested against a live session |
| Cursor | Agent hooks (`~/.cursor/hooks.json`) | New, not yet tested against a live session |
| Aider | Chat history (`.aider.chat.history.md` in each repository) | New, not yet tested against a live session |
| Any OpenTelemetry agent | OTLP/HTTP receiver on `127.0.0.1:7420/v1/*` (GenAI conventions) | New |
| Any other terminal agent | `fleetperch run -- <command>` (terminal output, typed lines, child processes) | Working (best effort) |

## How it works

```
agents ─► adapters (hooks │ log tailers │ plugins │ OTLP) ─► normalize ─► redact ─► rules
       ─► SQLite + full-text search ─► live WebSocket ─► dashboard  (+ desktop notifications)
```

- **Backend:** Rust (Axum, Tokio, SQLite with FTS5). It ships as a single small binary.
- **Dashboard:** React, Vite, Tailwind, shadcn/ui, embedded in the binary and served at `http://127.0.0.1:7420`.

## Install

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

Then:

```sh
fleetperch start -d   # runs in the background: http://127.0.0.1:7420
fleetperch open       # opens the dashboard signed in (after that, a bookmark works too)
fleetperch init       # optional: Claude Code, Copilot CLI and Cursor hooks, OpenCode plugin (asks first)
fleetperch demo       # or first look around: made-up sessions in a separate monitor (Ctrl-C stops it)
fleetperch update     # later: install the newest release (or prints your package manager's upgrade command)
```

Prebuilt for macOS (Apple silicon and Intel), Linux (x86_64 and arm64) and Windows (x86_64).

## Try it from source

Requirements: Rust (stable), Node 22+ and pnpm.

```sh
pnpm -C ui install && pnpm -C ui build    # build the dashboard (embedded into the binary)
cargo run --release -p fleetperch -- start  # opens http://127.0.0.1:7420
cargo run --release -p fleetperch -- init   # optional: Claude Code, Copilot CLI and Cursor hooks, OpenCode plugin (asks first)
```

To try the dashboard without your own sessions, generate demo logs:

```sh
python3 scripts/demo/generate.py /tmp/fp-demo
CLAUDE_CONFIG_DIR=/tmp/fp-demo/claude CODEX_HOME=/tmp/fp-demo/codex \
  cargo run --release -p fleetperch -- start --data-dir /tmp/fp-demo/data --port 7498
```

Other commands:

| Command | What it does |
|---|---|
| `fleetperch start -d` | Run in the background (log: `~/.fleetperch/daemon.log`) |
| `fleetperch demo` | Try the dashboard on made-up sessions in a separate monitor that never reads your real agents or data (Ctrl-C stops it and deletes its files) |
| `fleetperch open` | Open the dashboard in your browser, signed in (`--print` prints the one-time link). Afterwards a bookmark of `http://127.0.0.1:7420` works on its own |
| `fleetperch stop` / `restart` | Stop or restart the background monitor |
| `fleetperch update` | Install the latest release and restart (asks first; `--check` only looks) |
| `fleetperch status` | Is it running, which agents are detected |
| `fleetperch tui` | Terminal dashboard: live sessions, attention inbox, session timeline |
| `fleetperch import --days 30` | Backfill history |
| `fleetperch otlp` | Show the OpenTelemetry receiver, the exporter settings for each agent (with your token), and which agents' OTLP data is kept (`--include <agent>`) |
| `fleetperch uninstall` | Remove the hooks (Claude Code, Copilot CLI, Gemini CLI, Cursor) and the OpenCode plugin |
| `fleetperch project-dirs add <dir>` | Also look for Aider histories in this folder and the folders inside it (`list` / `remove`) |
| `fleetperch service install` | Start at login (launchd, systemd or Windows; asks first; `uninstall` / `status`) |
| `fleetperch doctor` | Check the setup and say how to fix problems (changes nothing) |
| `fleetperch export <id>` | Save a session as Markdown or JSON (`--format json`, `-o file`) |

### Terminal dashboard

`fleetperch tui` shows the running monitor in your terminal (handy over SSH or in a tmux pane): live sessions with status, project, branch, model, elapsed time and tokens; the attention inbox, where `r` resolves and `d` dismisses; and the timeline of the session you open with `Enter` (prompts, replies, commands with exit codes, edits). `Tab` switches panes, `j`/`k` move, `/` filters, `q` quits. See the [TUI docs](https://fleetperch.com/docs/terminal-dashboard/).

### Desktop app (preview)

[`desktop/`](desktop/) holds a Tauri app that shows the same dashboard in its own window, with a tray icon (open dashboard, pause notifications, quit) and the monitor started for you. It is a preview, built separately from the main workspace and not in the release downloads yet. See [desktop/README.md](desktop/README.md).

## Develop

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
pnpm -C ui dev        # dashboard with hot reload, proxied to a daemon on :7420
```

## License

[MIT](LICENSE)
