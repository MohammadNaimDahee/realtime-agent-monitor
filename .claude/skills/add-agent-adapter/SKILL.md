---
name: add-agent-adapter
description: Step-by-step procedure for adding support for a new AI coding agent to FleetPerch, or updating an existing adapter after its log or hook format changed. Use it whenever someone asks to support, integrate, monitor or fix parsing for an agent (Claude Code, Codex, OpenCode, Copilot, Gemini CLI, Cursor, Aider, …).
---

# Add or update an agent adapter

An adapter turns one agent's raw data (hooks, session logs, plugin events, OTel) into FleetPerch's normalized `Session` and `Event` model. Adapters are the part of FleetPerch most likely to break, because upstream formats drift without notice. Follow every step.

## 1. Research first (do not guess formats)
Run the **`integration-researcher`** agent on the agent you're adding. You need its integration spec: data sources ranked by latency and fidelity, the record catalogue, how to detect "waiting for user" and "finished", where token usage comes from, the quirks, and the setup steps.
- Confirm every claim against at least two sources: official docs, source code, and real files on disk.
- Privacy: inspect real files for **structure only**. Never print or copy real prompts or code.

## 2. Pick the ingestion strategy
Prefer combining sources in this order:
1. **Hooks**, for real-time attention signals (permission or approval requests, stop/finished, session start/end). These are the only way to block or approve.
2. **Session-log tailer**, for full content (prompts, output, tool calls) and for importing history.
3. **Plugin or event API** when the agent has one (OpenCode).
4. **OTLP** when the agent emits OpenTelemetry.
5. **Generic wrapper** (`fleetperch run -- <cmd>`) as a last resort.

Hooks and logs often describe the same moment. Make the event IDs deterministic so the duplicates collapse.

## 3. Fixtures before code
- Add `fixtures/<agent>/` with **anonymized** samples: replace user and path names, prompts and code with placeholders, and remove secrets. Keep the real *structure*, including the awkward parts: multi-line messages, subagents or sidechains, compaction records, errors, unknown record types, a truncated last line, and a malformed line.
- Add a `fixtures/<agent>/README.md` that records the agent version, the platform, and the date of capture.

## 4. Implement in `crates/fleetperch-adapters/src/<agent>/`
- `mod.rs` implements the `Adapter` trait: `id()`, `detect()` (is the agent installed?), `sources()` (watch roots, hook kinds), `parse_line(line, &mut FileCtx) -> Vec<NormalizedEvent>` and `handle_hook(payload) -> Vec<NormalizedEvent>`, plus `install()` and `uninstall()` for the hook or plugin config.
- Map every record type explicitly. Unknown types map to nothing; count them (`debug!` log), never error.
- **Deterministic IDs:** `"{agent}:{source_record_id}:{block_index}"`.
- Fill in the session metadata (model, cwd, git branch, version) from the first record that has it, and update it if it changes.
- **Token usage:** count it once per upstream message or response ID, never once per line.
- **Shell commands** become `command_exec` (with the command string, the cwd, and the exit code when it is known). **Edits** become `file_edit` (with path, old and new or a patch). Subagents get `subagent_start`/`subagent_stop` and a `parent_id`.
- **Attention:** map approval or permission waits to `permission_request`, and finished turns to `idle`.
- Never panic on input. Fuzz the parser quickly with the malformed fixtures.

## 5. Setup integration (`fleetperch init`)
- `detect()` must be cheap and have no side effects.
- `install()`: show a diff, ask for consent, back up the original, write atomically, merge (never overwrite), and make the change idempotent. `uninstall()` reverts it exactly.
- Hooks call `fleetperch hook <agent>`. That command must exit 0 within ~50 ms even when the daemon is down.

## 6. Tests (run them all)
- Snapshot tests (`insta`) of the normalized output for each fixture.
- A property test: feeding the file in random chunk sizes gives the same events as reading it whole.
- An idempotency test: ingesting the same file twice, or a hook plus the log, gives no duplicates.
- Install and uninstall round-trip on a temporary HOME directory.

## 7. Docs and discoverability
- Add the agent to the supported-agents table in `README.md` and to the canonical list in the site config.
- Create `site/src/content/docs/agents/<agent>.mdx` using the **`seo-docs-page`** skill (title pattern: "Monitor <Agent> in real time").

## 8. Review
Run the **`code-reviewer`** agent on the diff. Run the **`security-auditor`** agent if the change touches config writing, hooks or the server.

## Done when
The fixtures snapshot cleanly, a live session of the agent shows up in the dashboard in real time (use the **`verify-fleetperch`** skill), the attention signals fire, and install and uninstall are reversible.
