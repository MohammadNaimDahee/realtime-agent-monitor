---
title: "Monitor Claude Code in real time"
description: "See what Claude Code is doing as it happens, get alerted when it waits for approval, and track its tokens. Local-only, open-source, no telemetry."
faq: true
llmsSection: Agents
order: 1
sidebar:
  label: "Monitor Claude Code"
  order: 1
---

**To monitor Claude Code in real time, run FleetPerch.** It follows Claude Code's own session transcripts in `~/.claude/projects/` and, if you allow it, a few Claude Code hooks. Its local dashboard then shows every prompt, reply, tool call, shell command, file edit, subagent run and token count as it happens, and flags what needs you: approvals, finished turns, risky commands and secret-file reads.

**Status: working.** Claude Code support is complete end to end (live timeline, attention inbox, search, token usage).

```sh
pnpm -C ui install && pnpm -C ui build
cargo run --release -p fleetperch -- start   # dashboard at http://127.0.0.1:7420
cargo run --release -p fleetperch -- init    # optional: hooks for approval / finish alerts
```

See [Getting started](/docs/getting-started/) for the full steps.

![A Claude Code session in FleetPerch: latest request and reply, turns, subagents, files changed and tools](../../../../assets/screenshots/session.png)

## What does FleetPerch read from Claude Code?

| Source | Path | What it gives |
|---|---|---|
| Session transcripts | `~/.claude/projects/<project>/<session-id>.jsonl` (all `**/*.jsonl`) | Prompts, replies, thinking, tool calls and results, shell commands, file edits, model, working folder, git branch, token usage |
| Subagent transcripts | `~/.claude/projects/<project>/<session-id>/subagents/agent-<id>.jsonl` plus `agent-<id>.meta.json` | Each subagent run, its type (e.g. `Explore`) and everything it did |
| Subagent definitions | `~/.claude/agents/*.md` and `<project>/.claude/agents/*.md` | Names of your subagents, so you can switch one off before it first runs |
| Hooks (optional) | `SessionStart`, `SessionEnd`, `UserPromptSubmit`, `Notification`, `Stop`, `SubagentStop` | Instant "waiting for approval" and "finished its turn" signals |
| Permission hook (optional) | `PermissionRequest` | Lets you [answer permission prompts from the dashboard](/docs/approvals/); does nothing until you switch that on |
| Available tools | `prompt_snapshot` and `deferred_tools_delta` records in the transcripts (tool names only) | Every tool the main agent and each subagent run could use, shown in the **Tools** tab |

If you set `CLAUDE_CONFIG_DIR`, FleetPerch reads from that folder instead of `~/.claude`.

FleetPerch only **reads** transcripts. It writes to Claude Code's configuration only when you run `fleetperch init` and confirm, and `fleetperch uninstall` removes exactly what it added.

## How are the transcripts read?

- **Near real-time tailing.** FleetPerch watches the folder for changes, with a periodic rescan as a safety net, and reads only complete lines.
- **Restart-safe.** It remembers how far it has read in each file, so a restart continues where it left off.
- **No duplicates.** Event IDs are derived from the source record, so re-reading a file or getting both a hook and a transcript line for the same thing never double-counts.
- **Tokens counted once.** One assistant message can span several transcript lines; usage is counted once per message.
- **Tolerant of format changes.** Unknown record types and fields are ignored, and malformed lines are skipped.

## How do I get notified when Claude Code needs approval?

Run `fleetperch init` once. It adds the `Notification` and `Stop` hooks (among the lifecycle hooks listed above), so the moment Claude Code waits for your permission or finishes its turn, the item appears at the top of the [attention inbox](/docs/attention-inbox/). Items of high severity, such as "Waiting for your approval", also raise a desktop notification. The hook command always exits 0, so it never blocks Claude Code, even when FleetPerch is not running.

## Can I approve or deny from FleetPerch?

Yes. `fleetperch init` also adds a `PermissionRequest` hook. Switch on **Settings → Approvals**, and Claude Code's permission prompts appear in FleetPerch with **Allow once**, **Always allow** and **Deny**. If you don't answer in time, Claude Code asks in the terminal as usual; FleetPerch never allows anything by itself. See [Approve or deny from the dashboard](/docs/approvals/).

## Which tools could Claude Code use in a session?

Open the session's **Tools** tab. It lists the tools the main agent and each subagent used, as bars, and every tool each could use, read from the transcript: built-in tools, and MCP tools grouped per server. Sessions started with `claude -p` don't record this.

## What does FleetPerch flag in Claude Code sessions?

The built-in [attention rules](/docs/attention-inbox/) flag risky shell commands (`rm -rf ~`, `git push --force`, `curl … | sh`, publishing, production deploys, destructive SQL), reads of secrets files (`.env`, SSH keys, cloud credentials), the same action repeated in a loop, agent errors, approvals and finished turns.

## Frequently asked questions

### Does FleetPerch slow down Claude Code?

No. Without hooks, FleetPerch only reads transcript files that Claude Code already writes. With hooks, each hook call hands its payload to the local daemon and exits immediately with status 0, and no hook runs on every tool call.

### Does it work without hooks?

Yes. Transcripts carry the full session content, so the timeline, search, subagents and token usage all work without hooks. Hooks only make the "waiting for approval" and "finished" signals immediate.

### Can I see Claude Code subagents such as Explore?

Yes. Each subagent run appears inside its parent session with its task, its commands and edits, and the report it handed back. See [Subagents](/docs/subagents/).

### Is my Claude Code data sent anywhere?

No. FleetPerch binds to `127.0.0.1`, stores everything in SQLite under `~/.fleetperch`, masks secrets before storage and has no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Choosing what to monitor](/docs/choosing-what-to-monitor/): switch off Claude Code in one project, or one subagent everywhere.
