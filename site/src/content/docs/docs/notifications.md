---
title: "Phone, Slack and Discord notifications for AI coding agents"
description: "Get FleetPerch alerts from Claude Code and Codex on your phone with ntfy, in Slack or Discord, or at any webhook. Opt-in, off by default, secrets masked before sending."
faq: true
llmsSection: Features
order: 1.2
---

**FleetPerch can send its alerts to your phone or a chat when you're away from your computer.** Set up any of four channels in **Settings → Phone & chat**: [ntfy](https://ntfy.sh) push notifications, a Slack incoming webhook, a Discord webhook, or a generic webhook that receives JSON. They are all **off by default**.

## What gets sent, and when?

The same alerts as [desktop notifications](/docs/attention-inbox/#will-i-get-a-desktop-notification):

- Waiting for your approval, and questions from the agent.
- Risky commands and secrets-file access (High or Critical severity).
- The "Context is large: run /compact" reminder.
- Optionally, **when an agent finishes its turn**.

Warnings and info stay in the Inbox. At most one message per session every 15 seconds.

By default a message contains only the alert title and the agent's name, for example *Claude Code: Waiting for your approval*. The generic webhook's JSON also carries the agent id, the rule id, the severity and the time. Turn on **Include details** to also send what the alert is about (the command, file or question). Either way the text goes through the same secret redaction as everything else FleetPerch stores, and is cut to 300 characters.

## These send data off your machine

**This is the only FleetPerch feature that sends anything over the network, and only to the services you set up.** Everything else stays on your computer (see [Privacy and security](/docs/privacy-security/)). Before you turn a channel on, consider who can read it:

- On the public `ntfy.sh` server, **anyone who knows a topic name can read its messages**. Use a long, random topic, or your own ntfy server with an access token.
- Slack and Discord messages are stored by those services and visible to everyone in the channel.
- A generic webhook receives the JSON shown below at whatever URL you enter.

`fleetperch start --no-notify` turns remote channels off too, whatever the settings say.

## How do I set up each channel?

Open the dashboard, go to **Settings → Phone & chat**, click **Set up** next to a channel, paste the details, **Save**, then **Send test**. When the test arrives, switch the channel on.

| Channel | What you enter |
|---|---|
| ntfy | Server (default `https://ntfy.sh`), a topic, and an optional access token. Subscribe to the same topic in the ntfy app. |
| Slack | An incoming webhook URL (`https://hooks.slack.com/services/…`). |
| Discord | A channel webhook URL (`https://discord.com/api/webhooks/…`). Messages never ping `@everyone`, roles or users. |
| Webhook | Any `http://` or `https://` URL, for example a Home Assistant webhook or your own script. |

The generic webhook receives a `POST` with this JSON body:

```json
{
  "source": "fleetperch",
  "title": "Claude Code: Waiting for your approval",
  "message": "Open FleetPerch on your computer for details.",
  "severity": "high",
  "agent": "claude_code",
  "rule": "attention.waiting",
  "session_id": "…",
  "ts": 1765400000000,
  "test": false
}
```

## How are the tokens and webhook URLs stored?

Webhook URLs, the ntfy topic and the ntfy token are credentials. FleetPerch keeps them in `remote-notify.json` in its data directory (`~/.fleetperch` by default), readable only by your user, and never in the database. The dashboard only ever shows them masked, for example `https://hooks.slack.com/••••x9Qz`. **Remove** deletes them.

Requests time out after a few seconds, don't follow redirects, and run in the background, so a slow or unreachable service never delays FleetPerch or your agents. Failed deliveries are logged and skipped.

## Frequently asked questions

### Can I get notified on my phone when Claude Code needs approval?

Yes. Install the ntfy app, subscribe to a long random topic, and enter the same topic in **Settings → Phone & chat → ntfy**. FleetPerch then pushes "Waiting for your approval" and questions to your phone. Answering still happens in the terminal or the FleetPerch dashboard on your computer.

### Does FleetPerch run a notification server?

No. FleetPerch talks directly to the service you choose. There is no FleetPerch server in between.

### Why didn't the test arrive?

The test shows the reason when delivery fails, for example "timed out" or "HTTP 404". Check the URL or topic, and that this computer can reach the service.

## Related

- [Attention inbox and rules](/docs/attention-inbox/): what raises an alert.
- [Privacy and security](/docs/privacy-security/)
