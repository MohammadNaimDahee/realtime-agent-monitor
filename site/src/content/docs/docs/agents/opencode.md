---
title: "Monitor OpenCode (planned)"
description: "OpenCode support in FleetPerch is planned for v1, through OpenCode's plugin and event stream. What is planned and how to follow progress."
faq: true
llmsSection: Agents
order: 3
sidebar:
  label: "Monitor OpenCode (planned)"
  order: 3
---

**FleetPerch does not monitor OpenCode yet.** OpenCode support is **planned for v1**, after Claude Code and Codex CLI, which already work. This page describes the plan so you know what to expect; it is not a description of a shipped feature.

## How will FleetPerch monitor OpenCode?

The plan is to use OpenCode's **plugin and event stream**: a small OpenCode plugin forwards session events to the local FleetPerch daemon on `127.0.0.1`. OpenCode keeps its own data under `~/.local/share/opencode/`; FleetPerch will never write to another tool's database, and will open it read-only if it ever needs to read it.

As with the other agents, the plan is that the plugin will:

- be installed only with your consent (through `fleetperch init`) and be removable with `fleetperch uninstall`,
- never block or slow down OpenCode when FleetPerch is not running,
- feed the same timeline, [attention inbox](/docs/attention-inbox/), search and usage views as the other agents.

The exact integration will be verified against OpenCode's current plugin API before it is built.

## Frequently asked questions

### When will OpenCode support ship?

It is planned for v1. There is no date. Watch or star the [GitHub repository](https://github.com/MohammadNaimDahee/realtime-agent-monitor) to follow progress.

### Can I use FleetPerch today?

Yes, with [Claude Code](/docs/agents/claude-code/) and [Codex CLI](/docs/agents/codex-cli/), which work end to end.
