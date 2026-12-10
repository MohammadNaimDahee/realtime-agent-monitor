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

Template files such as `.env.example`, `.env.sample` and `.env.template`, and public keys (`*.pub`), are not flagged. Text inside heredocs (for example a script or a README the agent writes) is not treated as a command, so writing documentation that *mentions* `rm -rf` does not raise an alarm.

## How are items ordered and cleared?

- Items are listed **most severe first**.
- "Waiting for your approval" and "Finished its turn" **clear themselves** as soon as that session shows new activity.
- Everything else stays until you **resolve** or **dismiss** it. You can also dismiss all open items at once.

## Will I get a desktop notification?

Yes, for items of **High** or **Critical** severity, such as an approval request, a force push or a secrets-file read. Notifications use the system notifier on macOS and Linux and contain the redacted item title and detail. Start with `fleetperch start --no-notify` to turn them off.

## Can I write my own rules?

Not yet. User-defined rules in YAML (stored in `~/.fleetperch/rules/`) are planned. Today the built-in rules above apply to every monitored agent.

## Frequently asked questions

### Does FleetPerch block risky commands?

No. FleetPerch observes and flags; it does not block or change what an agent does. Blocking would only ever happen through a rule you set up explicitly, and no such rules exist yet.

### Why did a command not get flagged?

The rules are deliberately narrow to avoid false alarms. If you think a common risky pattern is missing, open an issue on [GitHub](https://github.com/MohammadNaimDahee/realtime-agent-monitor).

### Do secrets end up in the inbox?

No. Secrets are masked before anything is stored, shown or notified. See [Privacy and security](/docs/privacy-security/).

## Related

- [Monitor Claude Code](/docs/agents/claude-code/): how approval and finish signals arrive through hooks.
- [Monitor Codex CLI](/docs/agents/codex-cli/)
