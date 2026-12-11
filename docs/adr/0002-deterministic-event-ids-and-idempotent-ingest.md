# 2. Deterministic event IDs and idempotent ingest

- Status: Accepted
- Date: 2026-12-10

## Context

The same thing often reaches FleetPerch more than once: a log file is re-read after a restart or
truncation, a hook and the transcript both report the same tool call, and a periodic rescan backs
up the file watcher. Duplicated events would double-count tokens and cost, repeat attention items
and re-send notifications.

## Decision

- Every event ID is derived from the agent, the source record's own ID and the block index, never
  from arrival time. Examples: Claude Code `cc:{uuid}:{block}`, `cc:tool:{tool_use_id}`,
  `cc:result:{tool_use_id}`, `cc:usage:{message.id}` (usage counted once per message); Codex
  `cx:{session}:item:{id}`, or an FNV-1a hash of the line when a record has no ID.
- `Store::ingest` inserts with `INSERT OR IGNORE`; an event that already exists is skipped
  entirely, so rules, session totals and attention items run once per event.
- Attention item IDs are derived from the event ID and the rule (`{event}#{rule}:{n}`) and are
  inserted the same way, so a re-read never raises an alert twice.
- Tailers persist the byte offset and per-file parser context in SQLite and parse only complete
  lines; a partial last line waits for the next read. A file that shrank is read again from the
  start, which is safe because of the above.

## Consequences

- Restarts, rescans and hook + log overlap are harmless, and catch-up after downtime is exact.
- Adapters must find a stable source ID for everything they emit. Changing an ID scheme makes
  already-stored events look new, so it needs a migration or a purge.
- Rules run on every new event (keeping stateful rules such as loop and file-conflict detection
  coherent) but raise attention only for live events (the last 30 minutes).
