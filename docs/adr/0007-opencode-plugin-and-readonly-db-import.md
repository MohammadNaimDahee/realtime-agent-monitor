# ADR 0007: OpenCode through a plugin plus a read-only database import

Date: 2026-12-11. Status: accepted.

## Context

OpenCode (2.0.26 at the time of writing) writes no session log to tail. Its state lives in
`~/.local/share/opencode/opencode.db` (SQLite, WAL) and its live activity is published on an
internal event bus that plugins can subscribe to. OpenCode 2 loads every directory under
`~/.config/opencode/plugins/` (entry `server.*` or `index.*`) whose default export is
`{ id, setup(ctx) }`; `ctx.event.subscribe({ signal })` yields bus events as
`{ id, created, type, data }`. Classic `message.*` / `session.*` / `permission.*` events still
carry the 1.x shapes (`message.part.updated` with a `part`, and so on); OpenCode 2 also defines
newer "durable" session events (`session.text.ended`, `session.tool.called`, …), which were not
in use on the machine inspected (its `event` table was empty).

## Decision

1. **Live: a dependency-free JavaScript plugin** (`integrations/opencode-plugin/`), installed by
   `fleetperch init` as its own directory (no OpenCode config file edited). It filters the bus
   (complete parts only, tool parts at `running` and when settled, status changes only), adds
   the message role and model to parts, and POSTs one envelope per event to
   `/api/hooks/opencode` with the per-install token. It sends serially with a 1.5 s timeout,
   drops its backlog on any failure, and makes no request when `daemon.json` is absent.
   Spawning `fleetperch hook opencode` per event was rejected: a process per streamed part is
   far too costly, and Bun's `fetch` is already in the plugin's runtime.
2. **History: a read-only import of `opencode.db`** (`SQLITE_OPEN_READ_ONLY` + `query_only`)
   at daemon start (`--import-days`) and in `fleetperch import`. Rows are replayed as the same
   envelopes the plugin sends, through the same normalizer, so both paths yield identical,
   deterministic event IDs (`oc:<session>:part:<part>`, `oc:<session>:tool:<call>`,
   `oc:<session>:idle:<last assistant message>` …) and never duplicate each other.
3. **Normalization lives in Rust** (`fleetperch-adapters/src/opencode.rs`) and accepts both the
   classic `properties` and OpenCode 2 `data` envelopes and the 1.x, SDK v2 and 2.0.26 shapes
   of permission requests. The durable session events are not mapped, to avoid double events.

## Consequences

- OpenCode prompts are observed only; answering them from the dashboard is not supported yet
  (OpenCode's server API could make that possible later).
- The plugin targets OpenCode 2's plugin format; 1.x is untested.
- Readers of a WAL database update its `-shm` index file; that is SQLite's normal reader
  protocol, not a write to OpenCode's data.
- If OpenCode switches its bus to the durable events only, the normalizer needs a new mapping.
