---
title: "Monitor subagents of AI coding agents"
description: "See every subagent run Claude Code launches, such as Explore or your own agents: its task, its commands and edits, and the report it handed back."
faq: true
llmsSection: Features
order: 2
---

**FleetPerch shows every subagent run inside its parent session.** For each run you see what it was asked, the commands it ran and the files it edited, and the report it handed back to the main agent. That works for built-in subagents such as Claude Code's `Explore` and for subagents you defined yourself.

![Subagent runs inside a FleetPerch session: task, commands, edits and the returned report](../../../assets/screenshots/subagents.png)

## Where does subagent data come from?

For **Claude Code**, each subagent run has its own transcript next to the session transcript:

```text
~/.claude/projects/<project>/<session-id>/subagents/agent-<id>.jsonl
~/.claude/projects/<project>/<session-id>/subagents/agent-<id>.meta.json   # agentType, e.g. "Explore"
```

FleetPerch also lists the subagents you defined, from `~/.claude/agents/*.md` and `<project>/.claude/agents/*.md`, so you can switch one off before it first runs. Subagents seen in transcripts but not defined by you (built-in ones) appear as soon as they run.

For **Codex CLI**, subagents appear in settings once Codex runs one.

## What does a subagent run show?

Each run has the same views as a session: **Summary**, **Files**, **Commands**, **Tools** and **Full activity**.

- **The task** the main agent gave it, and **the full report** it handed back
- **Its activity:** tool calls, shell commands and file edits, with the same [attention rules](/docs/attention-inbox/) applied
- **Its tools:** the tools it used and, for Claude Code, every tool it *could* use in that run, with the used ones highlighted
- A launch count per session in the session list

## Can I stop monitoring one subagent?

Yes. In **Settings → Agents & subagents**, switch any subagent off. A subagent that is off is skipped while the rest of the session is still monitored. You can also switch a subagent off only inside one project. See [Choosing what to monitor](/docs/choosing-what-to-monitor/).

## Can I see how the agents talk to each other?

Yes. The **Subagents** tab has a **Graph** view; clicking the subagent badge (the number next to a session in the session list) opens it directly. It draws the main agent and every subagent run as nodes:

- **Task** edges go from the agent that launched a run to the run. A run launched by another subagent hangs off that subagent, not the main agent.
- **Report** edges (dashed) go back with the report the run handed back.
- **Message** edges show agent-to-agent messages, such as Claude Code's `SendMessage` between teammates or from the main agent to a running subagent. Many messages between the same two agents become one thicker edge with a count.

Each node shows its status as an icon and a word (running, errors, flagged, done). Hover for the task, duration and step count; click a node for its details and a link to the full run, or an edge to read the task, report or message in full. Many runs of the same subagent type under one agent are grouped (for example `Explore × 14`); expand a group to see each run. Drag to pan, scroll to zoom, and use the fit button (or `0`) to see everything. The **List** view shows the same runs as cards. The graph updates live while the session runs.

## Frequently asked questions

### Do I need hooks to see subagents?

No. Subagent transcripts are enough. The optional `SubagentStop` hook only makes the end of a run visible immediately.
