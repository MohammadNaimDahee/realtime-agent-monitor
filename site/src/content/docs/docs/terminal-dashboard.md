---
title: "Terminal dashboard (TUI) for AI coding agents"
description: "Watch Claude Code, Codex, OpenCode and Copilot sessions from the terminal with fleetperch tui: live sessions, the attention inbox and each session's timeline, all keyboard-driven."
faq: true
llmsSection: Features
order: 4
---

**`fleetperch tui` is FleetPerch's dashboard in the terminal.** It shows your live agent sessions, the attention inbox and the timeline of the session you pick, and it updates as your agents work. It is handy over SSH, in a tmux pane next to your agents, or whenever you would rather not open a browser.

## How do I open it?

The TUI connects to the monitor that is already running on your machine, so start that first:

```sh
fleetperch start -d   # the monitor, in the background
fleetperch tui        # the terminal dashboard
```

If the monitor is not running, `fleetperch tui` says so and tells you how to start it. With a custom data directory, pass the same one to both: `fleetperch --data-dir <dir> tui`.

## What does it show?

- **Sessions:** status (working, waiting, idle, ended, plus open attention items as `!N`), agent, project, git branch, model, elapsed time and tokens.
- **Needs attention:** the open inbox items with severity, age, agent and what happened, the same items as the web dashboard's [attention inbox](/docs/attention-inbox/).
- **Timeline:** for the session you open, its prompts, the agent's replies, shell commands with their exit codes, file edits, tool calls, questions and errors. File paths inside the project are shown relative to it.

It follows new activity live over the monitor's WebSocket feed and falls back to polling if that feed drops.

## Keyboard

| Key | What it does |
|---|---|
| `Tab` / `Shift+Tab` | Move between sessions, inbox and timeline |
| `j` / `k` or arrows | Move the selection (or scroll the timeline) |
| `PgUp` / `PgDn`, `g` / `G` | Jump by a page, to the top or to the end |
| `Enter` | Open the selected session's timeline (from the inbox: the item's session) |
| `r` / `d` | Resolve or dismiss the selected inbox item |
| `/` | Filter sessions and inbox by agent, project, branch, model or text; `Esc` clears |
| `R` | Refresh now |
| `q` or `Ctrl+C` | Quit |

## Is it safe to run?

It talks only to the monitor on `127.0.0.1`, the same way the web dashboard does. Every request it makes, reads included, carries the per-install access token from your data directory, so it needs no browser sign-in. Agent output is untrusted, so escape sequences and control characters are stripped before anything is drawn: a transcript cannot move your cursor, retitle your terminal or hide text. The timeline loads short summaries only, never full command output or diffs.

## Desktop app (preview)

A desktop app is in the works: the same dashboard in its own window, with a tray icon to open it, pause notifications or quit, and the monitor started for you. It is a preview and not in the release downloads yet. To build it yourself, see `desktop/README.md` in the repository.

## Frequently asked questions

### Does the TUI work on Windows?

Yes. It runs in Windows Terminal, PowerShell and other modern terminals, as well as on macOS and Linux.

### Can I approve Claude Code prompts from the TUI?

Not yet. Approvals and answers to questions are in the web dashboard; see [Approve or deny from the dashboard](/docs/approvals/). The TUI shows a waiting approval as an inbox item.

### Does it need its own data or settings?

No. It reads everything from the running monitor, so the sessions, inbox and settings are the same ones the web dashboard shows.
