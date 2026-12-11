# 6. Opt-in remote notification channels

- Status: Accepted
- Date: 2026-12-11

## Context

Desktop notifications help only while the user is at the computer. Users want "waiting for your
approval" and similar alerts on their phone or in team chat. That conflicts with the principle
that data never leaves the machine, so it can exist only as an explicit, informed opt-in.

## Decision

- Four outbound channels in `crates/fleetperch/src/remote_notify.rs`: ntfy (JSON publish to a
  server, default `https://ntfy.sh`, with a topic and an optional bearer token), a generic JSON
  webhook, a Slack incoming webhook and a Discord webhook. **All are off by default.**
- Same triggers as desktop notifications (High/Critical alerts such as approvals, questions,
  risky commands and secret files; the /compact reminder; optionally "finished its turn"), and
  the same limit of one message per session every 15 s. `--no-notify` silences them too.
- Minimal content by default: the alert title and the agent's name. "Include details" adds the
  alert detail. Everything is redacted again and truncated (title 120, body 300 characters).
  Slack text is escaped (`&`, `<`, `>`); Discord text is markdown-escaped and sent with
  `allowed_mentions: { parse: [] }` so it never pings anyone.
- Non-secret choices are stored in the settings table (`notify.remote`), next to the desktop
  notification prefs. Topics, tokens and webhook URLs are credentials: they live in
  `remote-notify.json` in the data dir, written atomically with mode 0600, never in SQLite, and
  the API returns them only masked (scheme and host plus the last four characters). URLs are
  validated per channel; Slack and Discord must be their official `https` webhook URLs.
- Sending never blocks ingest: alerts go into a bounded queue (32 messages) drained by one
  background task. Each request has a 3 s connect and 5 s total timeout and follows no redirects;
  failures are logged without the URL and dropped. "Send test" sends one message right away and
  shows why delivery failed.
- HTTP uses `reqwest` with rustls: the version and features `axoupdater` already pulls in, so no
  new crates are compiled.

## Consequences

- Users can step away from the computer, at the cost of sending alert text to a third party they
  chose. The settings card and the docs say so plainly, including that a public ntfy topic is
  readable by anyone who knows its name.
- Redaction is best-effort, which is why "Include details" is off by default.
- A message can be lost when a service is down or the queue is full; there is no retry. Every
  alert is still in the Inbox, so this is accepted.
