Synthetic OpenCode plugin envelopes, one per line, as `integrations/opencode-plugin` forwards
them to `POST /api/hooks/opencode`. Event and part shapes mirror OpenCode 2.0.26 on macOS,
observed 2026-12-11 from the installed plugin SDK types, the OpenCode bundle and the key
structure of `opencode.db` (no real content was read). All content, IDs and paths are invented.

`events.jsonl` covers: both envelope styles (`properties`, and OpenCode 2's `data`), user and
synthetic parts, a streamed text part (first without `time.end`), a tool part going
running -> completed, a failed tool, a non-zero exit code, step usage, a permission request and
its reply, a question and its answer, a generated title, an aborted turn (ignored), an API
error, an unknown event type, a streaming delta (ignored) and a truncated last line.
