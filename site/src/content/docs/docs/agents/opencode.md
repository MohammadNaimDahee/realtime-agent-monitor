---
title: "Monitor OpenCode in real time"
description: "Watch OpenCode sessions live: prompts, replies, shell commands with exit codes, file edits, tokens, and permission requests and questions in one inbox. Open-source and local-only."
faq: true
llmsSection: Agents
order: 3
sidebar:
  label: "Monitor OpenCode"
  order: 3
---

**To monitor OpenCode in real time, run `fleetperch init` once to install the FleetPerch plugin for OpenCode, then run FleetPerch.** The plugin forwards OpenCode's session events to FleetPerch on `127.0.0.1`, and the local dashboard shows each session live: your prompts, OpenCode's replies and reasoning, shell commands with exit codes, file edits, subagent tasks and token usage. Permission requests, questions, errors and finished turns land in the attention inbox.

**Status: working (new).** It has been tested against OpenCode 2.0's event and database formats, from fixtures and a replay through the plugin. It needs OpenCode 2 or later.

```sh
fleetperch init     # asks before installing the OpenCode plugin
fleetperch start    # dashboard at http://127.0.0.1:7420
```

Restart OpenCode after `fleetperch init` so it loads the plugin. See [Getting started](/docs/getting-started/) for the full steps.

## How does FleetPerch monitor OpenCode?

OpenCode does not write a session log that FleetPerch could follow, so FleetPerch uses two sources:

| Source | Path | What it gives |
|---|---|---|
| FleetPerch plugin (live) | `~/.config/opencode/plugins/fleetperch/` | Session start, title and folder, prompts, replies, reasoning, tool calls and results, shell exit codes, file edits, token usage per step, permission requests and replies, questions and answers, errors, finished turns |
| OpenCode database (history) | `~/.local/share/opencode/opencode.db`, opened **read-only** | Sessions from the last few days (3 by default, `fleetperch import --days N` for more), so the dashboard is not empty before your first live session |

Both sources produce the same event IDs, so a session that is imported and also seen live never shows twice. If you set `XDG_CONFIG_HOME` or `XDG_DATA_HOME`, FleetPerch looks there instead.

FleetPerch never writes to OpenCode's database or changes OpenCode's configuration files. The plugin is a folder of its own files.

## What does the plugin do, exactly?

The plugin (source in [`integrations/opencode-plugin/`](https://github.com/MohammadNaimDahee/realtime-agent-monitor/tree/main/integrations/opencode-plugin)) subscribes to OpenCode's event stream and sends a selection of events to FleetPerch's local endpoint, authenticated with the per-install token in `~/.fleetperch/token`.

- **It never slows OpenCode down.** Events are sent in the background, one at a time, with a 1.5 second timeout. Streaming updates (every token of a reply) are not sent; a reply is sent once, when it is complete.
- **It does nothing when FleetPerch is not running.** With no `~/.fleetperch/daemon.json`, events are dropped without a network call.
- **It only observes.** It never answers a permission prompt or a question, and never blocks a tool.
- **It sends data only to `127.0.0.1`.** Secrets are masked by FleetPerch before anything is stored.

## How do I know when OpenCode is waiting for me?

When OpenCode asks for permission (to run a command, edit a file outside the project, and so on), FleetPerch records "Waiting for your approval" in the [attention inbox](/docs/attention-inbox/) and raises a desktop notification. When OpenCode asks you a question, the inbox shows it with its options. Answer in OpenCode; the item clears as soon as you do. Errors (for example a provider outage) and finished turns are recorded too.

## Frequently asked questions

### How do I remove the plugin?

Run `fleetperch uninstall`. It removes only FleetPerch's files from `~/.config/opencode/plugins/fleetperch/`, and the folder if nothing else is in it. Restart OpenCode to unload it.

### Can I answer OpenCode's permission prompts from the dashboard?

Not yet. Today the dashboard shows OpenCode's prompts and questions, and you answer them in OpenCode. Answering from the dashboard works for [Claude Code](/docs/agents/claude-code/).

### Does it work with OpenCode 1.x?

Not tested. The plugin uses the plugin format of OpenCode 2. History import from the database may still work if your version stores sessions in `opencode.db`.

### Are subagent tasks shown?

Yes. A `task` call shows as a subagent start in the parent session, and the subagent's own work appears as a separate session that starts with "Subagent session started".

### Is my OpenCode data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/)
- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Attention inbox and rules](/docs/attention-inbox/)
