---
title: "Monitor Cursor Agent in real time"
description: "Watch Cursor Agent sessions live: prompts, replies, thinking, shell commands, file edits, MCP calls, errors and finished turns. Open-source, local-only monitor using Cursor hooks."
faq: true
llmsSection: Agents
order: 5
sidebar:
  label: "Monitor Cursor"
  order: 5
---

**To monitor Cursor Agent in real time, run `fleetperch init` once to add FleetPerch's hooks to Cursor, then run FleetPerch.** Cursor then reports each agent step to FleetPerch on `127.0.0.1`, and the local dashboard shows every Cursor conversation live: your prompts, the agent's replies and thinking, shell commands with their output, file edits with the changed text, MCP tool calls and tool failures. Finished turns and errors land in the attention inbox, and risky commands such as `git push --force` are flagged.

**Status: working (hooks).** Cursor writes no documented session log, so FleetPerch sees Cursor only through its hooks, from the moment they are installed.

```sh
fleetperch init       # adds the Cursor hooks (shows the change and asks first)
fleetperch start -d   # dashboard at http://127.0.0.1:7420
```

See [Getting started](/docs/getting-started/) for the full steps.

## What does FleetPerch read from Cursor?

| Cursor hook | What it gives |
|---|---|
| `sessionStart`, `sessionEnd` | Conversation start and end, mode (agent, ask, edit), workspace folder |
| `beforeSubmitPrompt` | Your prompt and attached files; the session title |
| `afterAgentResponse`, `afterAgentThought` | The agent's replies and thinking |
| `afterShellExecution` | Each shell command, its folder, output and duration |
| `afterFileEdit` | Each edited file with the old and new text |
| `afterMCPExecution` | MCP server, tool, input and result |
| `postToolUseFailure` | Failed or timed-out tools (errors), denied or interrupted ones |
| `subagentStop` | Subagent results |
| `stop` | End of each turn ("finished its turn"), or an error |

Each payload also names the model, the Cursor version and the workspace folder. FleetPerch never stores the `user_email` field Cursor includes.

## How do the Cursor hooks work?

`fleetperch init` merges one entry per hook into `~/.cursor/hooks.json`, after showing the exact change and asking. Your own hooks and settings in that file are kept, the original is backed up next to it, and `fleetperch uninstall` removes exactly FleetPerch's entries (and the file, if FleetPerch created it). Each entry runs `fleetperch hook cursor` with a 5 second cap. The hook:

- returns within milliseconds and always prints the reply Cursor expects (`{"continue":true}` before a prompt, `{}` otherwise), even when FleetPerch is not running;
- never approves, denies or blocks anything.

FleetPerch deliberately installs none of Cursor's permission hooks (`beforeShellExecution`, `beforeMCPExecution`, `beforeReadFile`, `preToolUse`, `subagentStart`). Cursor blocks the action when such a hook returns an unexpected reply, and FleetPerch must never get in your agent's way.

Cursor also runs Claude Code hooks from `~/.claude/settings.json` (on by default under "Third-Party Imports"). If you set up FleetPerch's Claude Code hooks, they fire inside Cursor as well; FleetPerch recognizes those as Cursor and stores each moment once.

## How do I know when Cursor needs me?

When a turn ends, FleetPerch records "Finished its turn" in the [attention inbox](/docs/attention-inbox/) and can raise a desktop notification. Tool failures and turns that end in an error appear as errors. Risky shell commands and access to secret files are flagged with the command or path.

## Limits

- **No "waiting for approval" signal.** Cursor has no hook for an approval prompt, so FleetPerch cannot tell you that Cursor is waiting for you to allow a command.
- **Risky commands are flagged after they ran**, because FleetPerch uses `afterShellExecution`, not the blocking `beforeShellExecution`.
- **No token usage or cost.** Cursor's hooks don't report them.
- **History before the hooks were installed is not imported.**
- **The `cursor-agent` CLI** reads the same `hooks.json`, but which hooks it runs has varied between versions; some events may be missing there.
- **Cursor's Terminal UI** (`grok`) uses a different hook system and is not covered yet.

## Frequently asked questions

### Can FleetPerch slow down or break Cursor?

No. Only hooks that cannot block are installed, each returns at once with a reply Cursor accepts, and nothing happens when FleetPerch is not running.

### How do I remove the Cursor hooks?

Run `fleetperch uninstall`. It removes FleetPerch's entries from `~/.cursor/hooks.json` and leaves your own hooks in place.

### Is my Cursor data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/)
- [Monitor Aider](/docs/agents/aider/)
- [Attention inbox and rules](/docs/attention-inbox/)
