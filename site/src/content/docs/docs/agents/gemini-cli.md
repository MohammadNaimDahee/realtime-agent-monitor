---
title: "Monitor Gemini CLI in real time"
description: "Watch Google Gemini CLI sessions live: prompts, replies, thinking summaries, shell commands, file edits and token usage, plus alerts when Gemini waits for approval. Open-source and local-only."
faq: true
llmsSection: Agents
order: 5
sidebar:
  label: "Monitor Gemini CLI"
  order: 5
---

**To monitor Gemini CLI in real time, run FleetPerch.** It follows the chat recordings Gemini CLI writes under `~/.gemini/tmp/` and shows each session live in a local dashboard: your prompts, Gemini's replies and thinking summaries, shell commands, file edits, other tool calls with their results, and token usage. With the optional hooks, approval waits and finished turns land in the attention inbox too.

**Status: new in this release.** The session-file reader and hooks follow Gemini CLI's source code (v0.73, December 2026) and are covered by tests on synthetic recordings. They have not yet been checked against a live Gemini CLI session, so please [report anything that looks wrong](https://github.com/MohammadNaimDahee/realtime-agent-monitor/issues).

```sh
fleetperch start      # dashboard at http://127.0.0.1:7420
fleetperch init       # optional: adds Gemini CLI hooks, asks first
```

See [Getting started](/docs/getting-started/) for the full steps.

## What does FleetPerch read from Gemini CLI?

| Source | Path | What it gives |
|---|---|---|
| Chat recordings | `~/.gemini/tmp/<project>/chats/session-*.jsonl` | Prompts, replies, thinking summaries, tool calls and results, shell commands, file edits, errors, token usage, model |
| Subagent recordings | `~/.gemini/tmp/<project>/chats/<session-id>/*.jsonl` | The same, shown inside the parent session and marked as a subagent |
| Project list | `~/.gemini/projects.json` | Which folder each session ran in |
| Hooks (optional) | `fleetperch hook gemini`, added to `~/.gemini/settings.json` by `fleetperch init` | Waiting for approval, finished turns, session start and end |

If you set `GEMINI_CLI_HOME`, FleetPerch reads `$GEMINI_CLI_HOME/.gemini` instead. FleetPerch reads the JSONL recordings Gemini CLI has written since version 0.39. Older `session-*.json` files are skipped; Gemini CLI converts one to JSONL when you resume that session.

Without hooks, FleetPerch never writes to Gemini CLI's files. With hooks, `fleetperch init` changes only the `hooks` section of `~/.gemini/settings.json` and leaves the rest alone.

## How do I know when Gemini CLI is waiting for me?

Install the hooks with `fleetperch init`. It shows the exact change, asks before writing anything, backs up `~/.gemini/settings.json` and merges the hooks in next to your own. It adds one entry for each of these events: `SessionStart`, `SessionEnd`, `BeforeAgent`, `AfterAgent` and `Notification`. No hook runs on tool calls, because the chat recording already covers them.

- When Gemini CLI asks for permission to run a tool (`Notification` of type `ToolPermission`), FleetPerch records "Waiting for your approval" in the [attention inbox](/docs/attention-inbox/) and raises a desktop notification. Answer in Gemini CLI's terminal; Gemini's hooks cannot accept an answer from another app.
- When a turn finishes (`AfterAgent`), FleetPerch records "Finished its turn".

The hooks return at once, print `{}` (Gemini's "no opinion"), and do nothing when FleetPerch is not running. Remove them with `fleetperch uninstall`.

## Can I use OpenTelemetry instead?

Yes. Gemini CLI can export telemetry over OTLP/HTTP, and FleetPerch has an [OpenTelemetry receiver](/docs/opentelemetry/). Since FleetPerch already reads Gemini's chat recordings, it ignores Gemini's OTLP data by default, so nothing is counted twice. To use OTLP anyway, for example if you turned chat recording off, add this to `~/.gemini/settings.json`:

```json
{
  "telemetry": {
    "enabled": true,
    "target": "local",
    "otlpProtocol": "http",
    "otlpEndpoint": "http://127.0.0.1:7420"
  }
}
```

Set the FleetPerch token for Gemini CLI's exporter in the shell you start `gemini` from (`fleetperch otlp` prints this line with your token filled in; the token is also in `~/.fleetperch/token`):

```sh
export OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=<token>
```

Then run `fleetperch otlp --include gemini`. FleetPerch keeps Gemini's OTLP data in its own `otel:` sessions and leaves out its token usage, which the chat recordings already count. Use the base address without a path: Gemini CLI adds `/v1/logs`, `/v1/traces` and `/v1/metrics` itself. Prompts are included unless you set `"logPrompts": false`.

## Frequently asked questions

### Do I need to change Gemini CLI's configuration?

No. Sessions show up from the chat recordings Gemini CLI already writes. The hooks are optional and only add the "waiting for approval" and "finished" alerts.

### Can I see what Gemini was thinking?

FleetPerch shows the thought summaries Gemini CLI records (a subject and a short description), not the model's full reasoning.

### Why do some tool results appear a moment after the tool call?

Gemini CLI writes a tool call when it starts and adds the result when it finishes. FleetPerch shows each as soon as it is written.

### If I rewind a conversation in Gemini CLI, does FleetPerch delete the rewound messages?

No. FleetPerch keeps a record of what happened, including the messages you rewound.

### Is my Gemini data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor agents with OpenTelemetry](/docs/opentelemetry/)
- [Monitor Claude Code](/docs/agents/claude-code/)
- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Attention inbox and rules](/docs/attention-inbox/)
