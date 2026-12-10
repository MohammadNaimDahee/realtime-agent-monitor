# FleetPerch: real-time monitor for AI coding agents

> **FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.**

FleetPerch watches every AI coding agent on your machine and shows, as it happens:

- **What each agent was asked**, and what it answered (including its thinking, where the agent exposes it)
- **Every tool call and shell command** it runs, and **every file it edits** (as diffs)
- **What needs your attention now**: an agent waiting for approval, a finished turn, errors, risky commands (`rm -rf ~`, `git push --force`, `curl | sh`, production deploys), reads of secret files, and loops
- **Tokens and context usage** per session, agent, model and day
- **Full-text search** across all of your agent history

Everything stays on your machine. FleetPerch runs a small local daemon bound to `127.0.0.1`, stores data in SQLite under `~/.fleetperch`, **redacts secrets before anything is stored**, and sends no telemetry.

> **Status: early development.** The core (event model, store, redaction, attention rules) is in place, and the agent adapters, daemon and dashboard are being built now. Watch or star the repo to follow along.

## Supported agents

| Agent | How FleetPerch sees it | Status |
|---|---|---|
| Claude Code | Session transcripts + hooks | In progress |
| Codex CLI | Session rollout files | In progress |
| OpenCode | Plugin / event stream | Planned (v1) |
| GitHub Copilot CLI | Hooks + session state | Planned (v1) |
| Gemini CLI, Cursor, Aider, any OpenTelemetry agent | Hooks / logs / OTLP | Planned |

## How it works

```
agents ─► adapters (hooks │ log tailers │ plugins │ OTLP) ─► normalize ─► redact ─► rules
       ─► SQLite + full-text search ─► live WebSocket ─► dashboard  (+ desktop notifications)
```

- **Backend:** Rust (Axum, Tokio, SQLite with FTS5). It ships as a single small binary.
- **Dashboard:** React, Vite, Tailwind, shadcn/ui, embedded in the binary and served at `http://127.0.0.1:7420`.

## Install

Coming with the first release: `brew install fleetperch`, a `curl | sh` installer, winget/scoop, and `cargo install fleetperch`.

## Develop

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## License

[MIT](LICENSE)
