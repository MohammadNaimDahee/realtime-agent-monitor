---
title: "Privacy and security"
description: "FleetPerch keeps AI agent data on your machine: bound to 127.0.0.1, secrets redacted before storage, no telemetry, hardened local server."
faq: true
llmsSection: Trust
order: 1
---

**FleetPerch keeps everything on your own machine.** It runs a local daemon bound to `127.0.0.1`, stores data in SQLite under `~/.fleetperch`, masks secrets before anything is stored, and sends no telemetry. There is no FleetPerch server and no account.

## What leaves my machine?

Nothing, unless you set it up. FleetPerch makes no outbound network requests of its own: no telemetry, no analytics, no crash reporting and no automatic update checks (`fleetperch update` checks only when you run it). The dashboard is embedded in the binary and loads no external scripts, fonts or images.

The one exception is opt-in: if you set up [phone, Slack, Discord or webhook notifications](/docs/notifications/), alerts are sent to the services you chose. They are off by default, redacted and shortened before sending, and contain only the alert title unless you turn on details.

## Where is my data stored?

In the data directory, `~/.fleetperch` by default (override it with `--data-dir` or `$FLEETPERCH_HOME`):

| File | Purpose |
|---|---|
| `fleetperch.db` | SQLite database (WAL mode, full-text search) with sessions, events, attention items and settings |
| `token` | Per-install secret that protects changing actions on the local server |
| `daemon.json` | Port and process ID of the running daemon |
| `remote-notify.json` | Only if you set up phone or chat notifications: their webhook URLs, topic and token, readable only by you |

To delete everything, stop FleetPerch and remove the folder. To delete part of it, use **Remove data** in [Settings](/docs/choosing-what-to-monitor/).

## Which secrets are redacted?

Redaction runs on every event **before** it is stored, broadcast to the dashboard or sent as a notification. It errs on the side of masking. Detected secrets include:

- private key blocks (`-----BEGIN … PRIVATE KEY-----`)
- Anthropic and OpenAI style API keys (`sk-…`, `sk-ant-…`)
- GitHub tokens (`ghp_…`, `gho_…`, `github_pat_…`)
- AWS access key IDs (`AKIA…`, `ASIA…`)
- Google API keys (`AIza…`)
- Slack tokens (`xox…`)
- Stripe secret keys (`sk_live_…`, `sk_test_…`, `rk_…`)
- JWTs and `Bearer` tokens
- credentials embedded in URLs (`scheme://user:password@host`)
- values of `name=value` and `name: value` assignments whose name contains `API_KEY`, `SECRET`, `TOKEN`, `PASSWORD`, `PRIVATE_KEY`, `ACCESS_KEY` or `CLIENT_SECRET` (the name is kept, the value is masked)

Separately, the [attention inbox](/docs/attention-inbox/) flags any time an agent touches a secrets file such as `.env` or an SSH key.

## How is the local server protected?

Binding to `127.0.0.1` keeps other machines out, but a web page in your own browser could still try to reach a local server. FleetPerch defends against that:

- **Host allow-list:** requests whose `Host` header is not FleetPerch's own address are rejected, which stops DNS-rebinding attacks.
- **Origin check:** HTTP and WebSocket requests from foreign origins are rejected.
- **Per-install token:** every request that changes something requires the secret token from the data directory. That includes answering a permission prompt from the dashboard.

## Does FleetPerch change my agents' configuration?

Only when you ask. `fleetperch init` shows the exact change, asks for consent, backs up the original file, merges instead of overwriting, and writes atomically. `fleetperch uninstall` reverses it. Hooks always exit 0, so they never break or slow down an agent, even when FleetPerch is stopped. The permission hook waits for an answer only if you switched on [dashboard approvals](/docs/approvals/), and gives no answer on any failure or timeout, so Claude Code then asks in the terminal: FleetPerch never allows anything by itself. FleetPerch never writes to another tool's database.

## Frequently asked questions

### Does FleetPerch send my prompts or code to a server?

No. There is no FleetPerch server. Everything is processed and stored locally.

### Can other people on my network open the dashboard?

No. The server listens on `127.0.0.1` only, so it is reachable only from your own machine.

### Is FleetPerch open source?

Yes, under the MIT license. The source is on [GitHub](https://github.com/MohammadNaimDahee/realtime-agent-monitor), so every claim on this page can be checked.
