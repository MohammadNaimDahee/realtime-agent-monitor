---
title: "Documentation"
description: "Docs for FleetPerch, the open-source, local-first real-time monitor for AI coding agents. Setup, supported agents, the attention inbox and privacy."
llmsSection: Docs
order: 1
---

**FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.**

FleetPerch runs on your own machine and shows what every AI coding agent is doing as it happens: what it was asked, what it answered, the tools and shell commands it runs, the files it edits, its subagents and its token usage. Above all, it shows **what needs your attention now**: an agent waiting for approval, a finished turn, an error, a risky command, a read of a secrets file, or a loop.

:::caution[Status: early development (v0.2)]
Claude Code, Codex CLI, OpenCode and GitHub Copilot CLI work end to end. Support for Gemini CLI, Cursor and Aider is new, plus an OpenTelemetry receiver for any agent. [Install it with one command](/docs/getting-started/).
:::

![FleetPerch overview: live sessions, agent activity and an attention inbox](../../../assets/screenshots/overview.png)

## Where do I start?

- [Getting started](/docs/getting-started/): build from source, first run, optional hooks and how to undo them.
- [Commands](/docs/commands/): every `fleetperch` command, including `fleetperch run` for agents without an integration, and session replay.
- [FAQ](/docs/faq/): short answers to the common questions.

## Which AI coding agents does FleetPerch monitor?

| Agent | How FleetPerch sees it | Status |
|---|---|---|
| [Claude Code](/docs/agents/claude-code/) | Session transcripts + hooks | Working |
| [Codex CLI](/docs/agents/codex-cli/) | Session rollout files | Working |
| [OpenCode](/docs/agents/opencode/) | Plugin + read-only history import | Working |
| [GitHub Copilot CLI](/docs/agents/github-copilot-cli/) | Session state + hooks | Working |
| [Gemini CLI](/docs/agents/gemini-cli/) | Chat recordings + optional hooks (or OTLP) | New, not yet tested against a live session |
| [Cursor](/docs/agents/cursor/) | Agent hooks | New, not yet tested against a live session |
| [Aider](/docs/agents/aider/) | Chat history in each repository | New, not yet tested against a live session |
| [Any OpenTelemetry agent](/docs/opentelemetry/) | OTLP/HTTP receiver (GenAI conventions) | New |

## What can it do?

- [Attention inbox and rules](/docs/attention-inbox/): risky commands, secret-file reads, loops, approvals and finished turns, most severe first.
- [Approve or deny from the dashboard](/docs/approvals/): answer Claude Code's permission prompts in FleetPerch; falls back to the terminal, never allows by itself.
- [Subagents](/docs/subagents/): every subagent run, with its task, what it did, the tools it used and could use, and what it reported back.
- [Choosing what to monitor](/docs/choosing-what-to-monitor/): switch off agents, subagents, projects or models, or mute a session.
- [Privacy and security](/docs/privacy-security/): local-only on `127.0.0.1`, secrets redacted before storage, no telemetry.
- [Alternatives and comparison](/docs/alternatives/): how FleetPerch relates to other ways of watching coding agents.

## How does it work?

```text
agents ─► adapters (hooks │ log tailers │ plugins │ OTLP) ─► normalize ─► redact ─► rules
       ─► SQLite + full-text search ─► live WebSocket ─► dashboard  (+ desktop notifications)
```

A single Rust binary (Axum, Tokio, SQLite with FTS5) reads each agent's local session files and hook events, normalizes them into sessions and events, masks secrets, runs the attention rules, stores the result in SQLite under `~/.fleetperch`, and streams it to a React dashboard served at `http://127.0.0.1:7420`.
