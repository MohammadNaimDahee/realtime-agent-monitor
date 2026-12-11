---
title: "Monitor Aider in real time"
description: "Watch Aider sessions live: prompts, replies, reasoning, file edits, commits, shell commands, errors, tokens and cost. Open-source, local-only monitor that reads Aider's chat history."
faq: true
llmsSection: Agents
order: 6
sidebar:
  label: "Monitor Aider"
  order: 6
---

**To monitor Aider in real time, run FleetPerch.** It follows the `.aider.chat.history.md` file Aider writes in each repository and shows every Aider run live in a local dashboard: your prompts and commands, Aider's replies and reasoning, file edits (with the SEARCH/REPLACE text), commits, the shell commands it runs, errors, tokens and cost. Finished turns land in the attention inbox.

**Status: working.** No setup in Aider is needed. If FleetPerch has not seen your repository yet, add its folder once (below).

```sh
fleetperch start -d                      # dashboard at http://127.0.0.1:7420
fleetperch project-dirs add ~/code       # optional: look in every repository under ~/code
```

See [Getting started](/docs/getting-started/) for the full steps.

## What does FleetPerch read from Aider?

| Source | Path | What it gives |
|---|---|---|
| Chat history | `<repository>/.aider.chat.history.md` | Each run (`# aider chat started at …`) as a session; prompts (`####` lines) and commands such as `/add`, `/run` and `!cmd`; replies and reasoning; `Applied edit to …` with the edit text; commits; `Running …` shell commands; errors; Aider version and model; tokens sent, received and cached, and cost |

The session's folder is the folder the history file is in (Aider writes it at the git root), and the branch is read from `.git/HEAD`. FleetPerch never writes to Aider's files.

## How does FleetPerch find Aider's history files?

Aider keeps its history inside each repository, not in one central folder, so FleetPerch looks in:

- the folders of every session it has recorded, from any agent, and the git root above each;
- folders you add with `fleetperch project-dirs add <folder>`, and the folders directly inside them, so adding `~/code` covers every repository in it;
- your home folder, for Aider runs outside a repository.

It checks those few files every 2 seconds rather than watching whole repositories. On first start it imports histories changed in the last 3 days (`fleetperch import --days N` for more).

```sh
fleetperch project-dirs list
fleetperch project-dirs add ~/work/api
fleetperch project-dirs remove ~/work/api
```

If you move the history with `--chat-history-file` or `AIDER_CHAT_HISTORY_FILE`, keep the file name `.aider.chat.history.md` and put it in a folder FleetPerch looks in.

## How do I know when Aider is done?

When Aider has finished replying and applied its edits, commits and commands, FleetPerch records "Finished its turn" in the [attention inbox](/docs/attention-inbox/) and can raise a desktop notification. Errors Aider reports (API errors, edits that did not apply) appear as errors, and risky shell commands or access to secret files are flagged.

## Limits

- **No "waiting for approval" signal.** Aider writes a confirmation ("Run shell command?", "Add file to the chat?") to its history only after you answer it.
- **Times are approximate.** Aider stamps only the start of each run. Live, FleetPerch uses the moment each line is written; for older runs in the file, events are placed at the run's start.
- **Token counts are Aider's rounded figures** (`2.3k sent`). Cost is shown as Aider reports it.
- **Command output is not recorded**, because Aider prints it to the terminal only.

## Frequently asked questions

### Do I need to change Aider's configuration?

No. Aider writes `.aider.chat.history.md` by default, and FleetPerch only reads it.

### Can I see Aider next to Claude Code, Codex and Cursor?

Yes. Every agent's sessions appear in the same live session list, activity chart, inbox, search and usage views, each marked with its agent.

### Is my Aider data sent anywhere?

No. Everything stays in SQLite under `~/.fleetperch` on your machine, secrets are masked before storage and there is no telemetry. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Cursor](/docs/agents/cursor/)
- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Attention inbox and rules](/docs/attention-inbox/)
