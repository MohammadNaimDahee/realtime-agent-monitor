---
title: "Monitor Codex CLI in real time"
description: "Watch OpenAI Codex CLI sessions live, see commands, diffs and token usage, and get flagged approvals. Open-source, local-only monitor for Codex."
faq: true
llmsSection: Agents
order: 2
sidebar:
  label: "Monitor Codex CLI"
  order: 2
---

**To monitor Codex CLI in real time, run FleetPerch.** It follows the session rollout files Codex CLI writes under `~/.codex/sessions/` and shows each session live in a local dashboard: your prompts, Codex's replies and reasoning summaries, shell commands with exit codes, file changes as diffs, MCP tool calls and token usage. Approval requests and finished turns land in the attention inbox.

**Status: working.** Codex CLI support is complete end to end. No hooks or Codex configuration changes are needed.

```sh
pnpm -C ui install && pnpm -C ui build
cargo run --release -p fleetperch -- start   # dashboard at http://127.0.0.1:7420
```

See [Getting started](/docs/getting-started/) for the full steps.

## What does FleetPerch read from Codex CLI?

| Source | Path | What it gives |
|---|---|---|
| Session rollout files | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (all `**/rollout-*.jsonl`) | Prompts, replies, reasoning summaries, shell commands and exit codes, file changes with unified diffs, MCP tool calls, approval requests, finished turns, token usage, model and working folder |

If you set `CODEX_HOME`, FleetPerch reads from that folder instead of `~/.codex`.

FleetPerch never writes to Codex CLI's files or configuration.

## What does FleetPerch show for a Codex session?

- **Commands and their outcome:** each shell command Codex runs, with its exit code.
- **File changes as diffs**, taken from the structured change records in the rollout file.
- **Reasoning:** Codex usually stores reasoning encrypted, so FleetPerch shows the reasoning summary when Codex records one, and nothing more.
- **Tokens and context usage** per session, per model and per day, on the [usage](/docs/faq/#does-fleetperch-track-token-usage) page.

## How do I know when Codex CLI is waiting for me?

When Codex asks for approval to run something, or asks you a question, FleetPerch records "Waiting for your approval" in the [attention inbox](/docs/attention-inbox/) and raises a desktop notification. When a turn completes, it records "Finished its turn". Both clear themselves once the session continues.

## Frequently asked questions

### Do I need to change Codex CLI's configuration?

No. FleetPerch reads the rollout files Codex CLI already writes, so there is nothing to install or configure on the Codex side.

### Can I see what Codex was thinking?

Only what Codex records in readable form. Its reasoning is usually encrypted in the rollout file, so FleetPerch shows the reasoning summary when one is present.

### Can I see Claude Code and Codex CLI side by side?

Yes. Every agent's sessions appear in the same live session list, activity chart, inbox, search and usage views, each marked with its agent.

### Is my Codex data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/)
- [Attention inbox and rules](/docs/attention-inbox/)
