---
title: "Monitor GitHub Copilot CLI (planned)"
description: "GitHub Copilot CLI support in FleetPerch is planned for v1, through Copilot CLI hooks and session state. What is planned and how to follow progress."
faq: true
llmsSection: Agents
order: 4
sidebar:
  label: "Monitor GitHub Copilot CLI (planned)"
  order: 4
---

**FleetPerch does not monitor GitHub Copilot CLI yet.** Copilot CLI support is **planned for v1**, after Claude Code and Codex CLI, which already work. This page describes the plan; it is not a description of a shipped feature.

## How will FleetPerch monitor GitHub Copilot CLI?

The plan is to combine **Copilot CLI hooks** with its local **session state** under `~/.copilot/`. Hooks give instant attention signals (such as waiting for approval); session state gives the full timeline. The details will be verified against Copilot CLI's current hook and file formats before anything is built.

As with Claude Code, the plan is that hooks will:

- be added only with your consent through `fleetperch init`, merged into your existing configuration with a backup, and removed by `fleetperch uninstall`,
- always exit immediately and never block Copilot CLI, even when FleetPerch is not running.

## Frequently asked questions

### When will GitHub Copilot CLI support ship?

It is planned for v1. There is no date. Watch or star the [GitHub repository](https://github.com/MohammadNaimDahee/realtime-agent-monitor) to follow progress.

### Will it monitor Copilot in my editor?

The plan covers GitHub Copilot CLI, the terminal agent. Editor integrations are not part of the v1 plan.

### Can I use FleetPerch today?

Yes, with [Claude Code](/docs/agents/claude-code/) and [Codex CLI](/docs/agents/codex-cli/), which work end to end.
