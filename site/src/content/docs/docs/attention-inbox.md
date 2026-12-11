---
title: "Attention inbox and rules for AI coding agents"
description: "FleetPerch flags risky commands, secret-file reads, loops, errors, approvals and finished turns from Claude Code and Codex CLI, most severe first."
faq: true
llmsSection: Features
order: 1
---

**The attention inbox is the list of things your AI coding agents need you for, most severe first.** FleetPerch runs built-in rules on every event as it arrives and adds an item when an agent waits for approval, finishes its turn, hits an error, runs a risky command such as `rm -rf ~` or `git push --force`, touches a secrets file, or repeats the same action in a loop.

![FleetPerch attention inbox: risky commands, secret-file reads, loops and finished turns, most severe first](../../../assets/screenshots/inbox.png)

## What does FleetPerch flag?

The rules favor precision over recall: a noisy inbox gets ignored.

| Rule | Severity | Flags |
|---|---|---|
| Waiting for your approval | High | The agent asks for permission or asks you a question |
| Finished its turn | Info | The agent stopped and is waiting for your next prompt |
| Agent error | Warn | The agent reported an error |
| Recursive delete of root, home or parent directory | Critical | `rm -rf /`, `rm -rf ~`, `rm -rf $HOME`, `rm -rf ..`, `rm -rf *` |
| Low-level disk write | Critical | `mkfs`, `dd … of=/dev/…` |
| Force push | High | `git push --force`, `-f`, `--force-with-lease`, `+branch` |
| Discards uncommitted work or rewrites history | High | `git reset --hard`, `git clean -f`, `git checkout -- .`, `git restore .`, `git filter-branch`, deleting remote branches |
| Downloads and executes a remote script | High | `curl … \| sh`, `wget … \| bash` |
| Publishes a package or release | High | `npm`/`pnpm`/`yarn`/`bun publish`, `cargo publish`, `twine upload`, `gem push`, `gh release create`, `eas submit` |
| Production deploy or infrastructure change | High | `vercel --prod`, `terraform apply`/`destroy`, `kubectl apply`/`delete`/`replace`, `fly deploy`, `helm install`/`upgrade`/`uninstall` |
| Destructive SQL | High | `DROP TABLE`, `DROP DATABASE`, `DROP SCHEMA`, `TRUNCATE TABLE` |
| Touches a secrets / credentials file | High | `.env` files, SSH keys (`id_rsa`, `id_ed25519`, `~/.ssh/*`), `.aws/credentials`, `.npmrc`, `.netrc`, `.pgpass`, `.kube/config`, `.docker/config.json`, `*.pem`, `*.p12`, `credentials.json`, service-account JSON files |
| Runs with sudo | Warn | Any `sudo` command |
| World-writable permissions | Warn | `chmod 777`, `chmod -R 777` |
| Repeated the same action 4 times | Warn | The same tool call, command or edit 4 times within the agent's last 10 actions |
| Two sessions edited the same file | Warn | Two different sessions (of the same or different agents) edit the same file, by its full path, within 10 minutes of each other. Names both sessions. |
| Context is large: run /compact | Warn | A live session's context passes your threshold (200K tokens by default) |

Template files such as `.env.example`, `.env.sample` and `.env.template`, and public keys (`*.pub`), are not flagged. Text inside heredocs (for example a script or a README the agent writes) is not treated as a command, so writing documentation that *mentions* `rm -rf` does not raise an alarm.

## How are items ordered and cleared?

- Items are listed **most severe first**.
- Click an item to see **the full step** behind it: the whole command and its output, the full edit or the tool input, with a copy button. **Show in session** opens the session's Full activity at that exact step, highlighted. In the list, a notification or the Overview, a click jumps straight there.
- "Waiting for your approval" and "Finished its turn" **clear themselves** as soon as that session shows new activity. "Context is large" clears once the session has compacted.
- Everything else stays until you **resolve** or **dismiss** it. You can also dismiss all open items at once.

With [dashboard approvals](/docs/approvals/) switched on, Claude Code's permission prompts appear above the list as cards you can answer: Allow once, Always allow, or Deny.

## When should I run /compact?

When a session's context grows large, the agent gets slower, costs more per step and is more likely to lose track of earlier details. FleetPerch adds **Context is large: run /compact** once the context of a live session passes your threshold, and notifies you. Type `/compact` in that session, ideally between tasks; you can say what to keep, for example `/compact keep the plan and open TODOs`. Choose the threshold (150K, 200K, 250K or 300K tokens) or switch the reminder off in **Settings → Notifications**.

## Will I get a desktop notification?

Yes, on macOS, Windows and Linux, so you can keep the dashboard closed. Only things that need you pop up; warnings and info stay in the Inbox. In **Settings → Notifications**:

- **When an agent needs you** (on by default): items of High or Critical severity, such as an approval request, a question, a force push or a secrets-file read.
- **When an agent finishes its turn** (off by default): handy when you step away while an agent works.
- **When a session's context gets large:** the /compact reminder above.
- **Send a test** checks that your system lets the notifications through.

On macOS, notifications are sent through the system's AppleScript notifier, so macOS lists them under **Script Editor**: allow Script Editor in **System Settings → Notifications**, and note that clicking one opens Script Editor rather than FleetPerch. Showing FleetPerch's own name and icon needs a signed FleetPerch app, which is planned. On Windows they appear as toasts in the notification center, and on Linux through your desktop's notification service with FleetPerch's icon.

Notifications contain the redacted item title and detail, at most one per session every 15 seconds. `fleetperch start --no-notify` turns them off regardless of these settings.

Away from your computer? The same alerts can go to your phone with ntfy, or to Slack, Discord or a webhook. That is opt-in and sends data off your machine: see [Phone, Slack and Discord notifications](/docs/notifications/).

## Can I write my own rules?

Not yet. User-defined rules in YAML (stored in `~/.fleetperch/rules/`) are planned. Today the built-in rules above apply to every monitored agent.

## Frequently asked questions

### Does FleetPerch block risky commands?

No. FleetPerch observes and flags; it does not block or change what an agent does on its own. The one exception is your own choice: with [dashboard approvals](/docs/approvals/) on, you can deny a Claude Code permission prompt from the dashboard.

### Why did a command not get flagged?

The rules are deliberately narrow to avoid false alarms. If you think a common risky pattern is missing, open an issue on [GitHub](https://github.com/MohammadNaimDahee/realtime-agent-monitor).

### Do secrets end up in the inbox?

No. Secrets are masked before anything is stored, shown or notified. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/): how approval and finish signals arrive through hooks.
- [Monitor Codex CLI](/docs/agents/codex-cli/)
