---
title: "Choose which agents, projects and models to monitor"
description: "Switch off whole agents, single subagents, project folders or models, set per-project rules, or mute a session. Out-of-scope data is never stored."
faq: true
llmsSection: Features
order: 3
---

**You decide exactly what FleetPerch monitors on your machine.** In Settings you can switch off whole agents, single subagents, project folders or models, switch an agent or subagent off inside one project only, or mute a single session. Anything outside your choices is dropped before it is stored.

![FleetPerch settings: agents and subagents, projects, models, muted sessions and privacy](../../../assets/screenshots/settings.png)

## What can I switch off?

| What | Example | Effect |
|---|---|---|
| **An agent** | Codex CLI | Its logs are not read at all and its hooks are ignored. |
| **A subagent** | `claude-code/Explore` | That subagent is skipped; the rest of the session is still monitored. |
| **A project folder** | `/Users/me/code/client-x` | Sessions whose working folder is this folder or inside it are not monitored. |
| **A model** | a specific model ID | Sessions on that model are not monitored. |
| **A session** | one running session | Muted: nothing new is recorded for it. |

Changes apply immediately.

## Can I set rules for one project only?

Yes. For each project folder you can switch individual **agents** and **subagents** off only inside that folder and everything below it. Per-project rules add to the global ones, and when a folder and one of its parents both have rules, all of them apply. The project view also lists the subagents the project defines itself (for example `<project>/.claude/agents/*.md`).

## What happens to data that was already recorded?

It stays until you remove it. Next to each agent, subagent, project, model or session there is a **Remove data** action that permanently deletes what was recorded for it (for agents and subagents, optionally only inside one project).

When you switch an agent back on, FleetPerch catches up on its logs from the last 8 days.

## Frequently asked questions

### Is excluded activity stored anywhere?

No. Scope is applied before storage: excluded events never reach the database, the inbox, notifications or search.

### Can I exclude a client project but keep monitoring everything else?

Yes. Exclude the project's folder in **Settings → Projects**. Everything inside that folder is skipped; every other project is still monitored.

### Where are these settings stored?

In FleetPerch's local SQLite database under `~/.fleetperch`. Nothing is synced anywhere.
