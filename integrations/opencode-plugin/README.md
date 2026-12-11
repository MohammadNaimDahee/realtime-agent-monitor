# FleetPerch plugin for OpenCode

Forwards OpenCode's session events to the local FleetPerch monitor on `127.0.0.1`, so the
dashboard shows OpenCode sessions live and the Inbox shows its permission requests and questions.

Install it with `fleetperch init` (it asks first) and remove it with `fleetperch uninstall`.
`init` copies `index.js` and `forwarder.js` into `~/.config/opencode/plugins/fleetperch/`, the
folder OpenCode 2 loads plugins from. Restart OpenCode afterwards.

- No dependencies; runs in OpenCode's Bun runtime.
- Reads the daemon's port from `$FLEETPERCH_HOME/daemon.json` (default `~/.fleetperch`) and the
  per-install token from `token`. When FleetPerch is not running it makes no request.
- Sends one request at a time with a 1.5 s timeout and a bounded backlog; never throws into
  OpenCode, never blocks or answers anything.
- Streaming deltas are not sent: text parts go once complete, tool parts when they start
  running and when they finish.

Envelope sent to `POST /api/hooks/opencode`:

```json
{ "source": "fleetperch-opencode-plugin", "v": 1, "ts": 1765447200000,
  "session_id": "ses_…", "role": "assistant", "model": "…", "last_message_id": "msg_…",
  "event": { "type": "message.part.updated", "properties": { … } } }
```

The daemon maps it in `crates/fleetperch-adapters/src/opencode.rs`. Tests:
`node --test integrations/opencode-plugin/forwarder.test.mjs`.
