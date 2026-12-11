# Gemini CLI fixtures

Synthetic data: every prompt, path, command and id is invented. The structure mirrors Gemini CLI's
chat recording format as implemented in `packages/core/src/services/chatRecordingService.ts` and
`chatRecordingTypes.ts` (gemini-cli `main`, v0.73, checked 2026-12-11). Gemini CLI was not
installed on the machine that produced these files, so they were written from the source code,
not captured. Re-check against a real recording when one is available.

- `home/` stands in for `~/.gemini`: `projects.json` maps folders to project slugs, and
  `tmp/<slug>/chats/` holds a main session recording and one subagent recording
  (`chats/<parent-session-id>/<subagent-session-id>.jsonl`).
- The main recording covers the awkward parts: a message re-appended with the same `id` as its
  tool calls and tokens change, a `$patch` delivering a tool result, `$set`, `$rewindTo`, an
  `info` message, an error message, an unknown record, a malformed line and a truncated last line.
