---
title: "FAQ: monitoring AI coding agents"
description: "Answers about FleetPerch, the open-source, local-first real-time monitor for AI coding agents: supported agents, privacy, cost, setup and status."
faq: true
llmsSection: Docs
order: 3
---

Short answers to the questions people ask most about FleetPerch. Each answer links to the page with the details.

## About FleetPerch

### What is FleetPerch?

FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot. It runs on your own machine and shows what each agent is doing as it happens, and what needs your attention now.

### Which AI coding agents does FleetPerch support?

Claude Code, Codex CLI, OpenCode and GitHub Copilot CLI work today. Support for Gemini CLI, Cursor and Aider is new, and any agent that emits OpenTelemetry can send it to FleetPerch's [OTLP receiver](/docs/opentelemetry/). See the agent pages: [Claude Code](/docs/agents/claude-code/), [Codex CLI](/docs/agents/codex-cli/), [OpenCode](/docs/agents/opencode/), [GitHub Copilot CLI](/docs/agents/github-copilot-cli/), [Gemini CLI](/docs/agents/gemini-cli/), [Cursor](/docs/agents/cursor/), [Aider](/docs/agents/aider/).

### Is FleetPerch free and open source?

Yes. It is free and open source under the MIT license. The code is on [GitHub](https://github.com/MohammadNaimDahee/realtime-agent-monitor).

### Is FleetPerch ready to use?

It is in early development (v0.3). Claude Code and Codex CLI work end to end: live timeline, attention inbox, approvals, search and token usage. Prebuilt releases exist for macOS, Linux and Windows; see [Getting started](/docs/getting-started/).

## Setup

### How do I install FleetPerch?

With one command: a `curl | sh` installer on macOS and Linux, or a PowerShell one-liner on Windows; see [Getting started](/docs/getting-started/). It is also on Homebrew (`brew install MohammadNaimDahee/tap/fleetperch`), npm (`npm i -g fleetperch`), crates.io (`cargo install fleetperch --locked`) and Scoop, with winget pending approval. `fleetperch update` installs newer releases.

### Does FleetPerch need an account or an API key?

No. There is no account, no sign-up and no API key. It reads the session files your agents already write on your machine.

### Do I have to change my agents' configuration?

No. Codex CLI needs no changes at all. For Claude Code, hooks are optional; `fleetperch init` adds them only after showing the change and asking, backs up your settings, and `fleetperch uninstall` removes them again.

## Features

### How do I know when an agent needs my approval?

FleetPerch puts "Waiting for your approval" at the top of its [attention inbox](/docs/attention-inbox/) and raises a desktop notification. For Claude Code this is instant when the optional hooks are installed; for Codex CLI it comes from the session file.

### Can I approve or deny from FleetPerch instead of the terminal?

Yes, for Claude Code. Switch on **Settings → Approvals** after running `fleetperch init`, and permission prompts appear in FleetPerch with Allow once, Always allow and Deny. If you don't answer in time, Claude Code asks in the terminal; FleetPerch never allows anything by itself. See [Approve or deny from the dashboard](/docs/approvals/).

### Does FleetPerch remind me to compact a long session?

Yes. When a live session's context passes 200K tokens (adjustable, or off, in Settings → Notifications), FleetPerch adds "Context is large: run /compact" to the inbox and notifies you. It clears by itself once the session has compacted.

### Does FleetPerch track token usage?

Yes. The Usage page shows tokens (input, output and cache) per day, per agent and per model, and each session shows its context usage.

### Can I search my agents' history?

Yes. FleetPerch keeps a full-text search index (SQLite FTS5) over everything it records, across all agents and sessions.

### Can I see what subagents did?

Yes. Every subagent run appears inside its parent session with its task, its commands and edits, and the report it handed back. See [Subagents](/docs/subagents/).

### Can I stop FleetPerch from monitoring a project?

Yes. You can switch off agents, subagents, project folders or models, set per-project rules, or mute a single session. See [Choosing what to monitor](/docs/choosing-what-to-monitor/).

## Privacy

### Does FleetPerch send my data anywhere?

No. It binds to `127.0.0.1`, stores everything in SQLite under `~/.fleetperch`, and has no telemetry. See [Privacy and security](/docs/privacy-security/).

### Are API keys and passwords stored?

No. Secrets such as API keys, tokens, private keys and `.env`-style values are masked before anything is stored, shown or notified.

### Will FleetPerch slow down or break my agent?

No. FleetPerch reads files the agents already write. Hooks hand off their payload and exit with status 0 immediately, even when FleetPerch is not running.
