---
title: "Monitor GitHub Copilot CLI in real time"
description: "Watch GitHub Copilot CLI sessions live: prompts, replies, shell commands, file edits, MCP calls, approvals and token usage. Open-source, local-only monitor for Copilot CLI."
faq: true
llmsSection: Agents
order: 4
sidebar:
  label: "Monitor GitHub Copilot CLI"
  order: 4
---

**To monitor GitHub Copilot CLI in real time, run FleetPerch.** It follows the session event logs Copilot CLI writes under `~/.copilot/session-state/` and shows each session live in a local dashboard: your prompts, Copilot's replies and reasoning, shell commands with exit codes, file edits, MCP tool calls, subagents and token usage. Permission prompts, questions and finished turns land in the attention inbox.

**Status: working.** Session logs are read with no setup. `fleetperch init` adds optional hooks that make "finished its turn" and "waiting for you" instant.

```sh
fleetperch start -d   # dashboard at http://127.0.0.1:7420
fleetperch init       # optional: Copilot CLI hooks (asks first)
```

See [Getting started](/docs/getting-started/) for the full steps.

## What does FleetPerch read from GitHub Copilot CLI?

| Source | Path | What it gives |
|---|---|---|
| Session event logs | `~/.copilot/session-state/<session-id>/events.jsonl` | Prompts, replies, reasoning text, shell commands and exit codes, file edits and created files, MCP tool calls, subagents, permission prompts and their outcome, questions, errors, model, working folder, git branch, token usage |
| Hooks (optional) | `~/.copilot/hooks/fleetperch.json` | End of each turn, permission prompts and questions the moment they appear, session start and end |

If you set `COPILOT_HOME`, FleetPerch reads from that folder instead of `~/.copilot`.

FleetPerch never writes to Copilot CLI's session files or settings.

## How do I set up the Copilot CLI hooks?

Run `fleetperch init`. It shows the exact file it will create and asks before writing anything. Copilot CLI loads every `*.json` file in `~/.copilot/hooks/`, so FleetPerch keeps its hooks in a file of its own there, `fleetperch.json`. Your `settings.json` and your own hook files are not touched. `fleetperch uninstall` deletes that one file.

The hooks used are `sessionStart`, `sessionEnd`, `userPromptSubmitted`, `agentStop` and `notification` (permission prompts and questions only). Each one:

- runs `fleetperch hook copilot` and returns within milliseconds,
- does nothing when FleetPerch is not running,
- never approves, denies or blocks anything.

FleetPerch deliberately does not install `preToolUse` or `permissionRequest` hooks: Copilot CLI denies a tool when those hooks fail, and FleetPerch must never get in your agent's way.

## How do I know when Copilot CLI is waiting for me?

When Copilot asks permission to run a command, write a file, fetch a URL or call an MCP tool, FleetPerch records "Waiting for your approval" in the [attention inbox](/docs/attention-inbox/) with the command or file, and raises a desktop notification. When Copilot asks you a question (`ask_user`), the inbox shows the question and its choices. Answer them in Copilot's terminal; the item clears once Copilot continues.

With the hooks installed, "Finished its turn" appears as soon as Copilot stops. Without them, FleetPerch sees the end of autopilot tasks and aborted turns, but not the end of every interactive turn, because Copilot CLI does not write that to its log.

## Limits

- **Approvals are answered in Copilot's terminal.** The dashboard shows Copilot's permission prompts but cannot answer them; answering from the dashboard works for Claude Code only.
- **Token usage:** output tokens appear as each reply is written. Input and cache tokens appear when the session ends, because Copilot CLI records them only in its end-of-session summary.
- **Copilot in your editor** (VS Code, JetBrains) is not monitored. FleetPerch covers GitHub Copilot CLI, the terminal agent.

## Frequently asked questions

### Do I need to change Copilot CLI's configuration?

No. The session logs work on their own. The hooks are optional and live in their own file, which `fleetperch uninstall` removes.

### Can I see Copilot CLI next to Claude Code and Codex?

Yes. Every agent's sessions appear in the same live session list, activity chart, inbox, search and usage views, each marked with its agent.

### Is my Copilot data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/)
- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Attention inbox and rules](/docs/attention-inbox/)
