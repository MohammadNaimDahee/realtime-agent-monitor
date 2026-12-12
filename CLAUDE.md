# FleetPerch: project guide for Claude

> **Product name: FleetPerch** (decided 2026-12-10; it replaced the working name "Kestrel", which collided with ASP.NET Core Kestrel in search). **The GitHub repo is `realtime-agent-monitor`** (descriptive and rich in search keywords). The CLI binary is `fleetperch`, the crates are `fleetperch-*`, and the data dir is `~/.fleetperch`. The user registered `fleetperch.com` (GoDaddy DNS: apex A 216.24.57.1, `www` CNAME `fleetperch.onrender.com`). The site is the Render static site `fleetperch`, which auto-deploys `site/` from `main`; the old GitHub Pages address only redirects there.

## What we're building
An **open-source, local-first, real-time monitor and dashboard for AI coding agents**: Claude Code, Codex CLI, OpenCode and GitHub Copilot CLI in v1, then Gemini CLI, Cursor, Aider and any agent that emits OpenTelemetry. It shows what each agent is doing as it happens: the prompts it received, its output and thinking, the tools and shell commands it runs, the files it edits (diffs), tokens and cost, and above all **what needs the human's attention now** (waiting for approval, finished, errors, risky commands, loops, secret access).

**Canonical one-line description.** Use it word for word in the README, the site, GitHub About and the package registries:
> FleetPerch: open-source, local-first real-time monitor and dashboard for AI coding agents: Claude Code, Codex, OpenCode, GitHub Copilot.

## Non-negotiable product principles
1. **It runs on each user's own machine** (developers and people who are not developers alike) and monitors only that person's agents. There is no central server.
2. **Privacy by default.** Data never leaves the machine: no telemetry, no phone-home, and update checks only with consent. The server binds to `127.0.0.1` only.
3. **Never break or slow down the agent.** Hooks must return within milliseconds, fail open (exit 0 when the daemon is down) and never block unless the user explicitly set up a blocking rule.
4. **Redact secrets before storage.** API keys, tokens, `.env` values and private keys are masked before they reach SQLite, notifications or exports.
5. **One-step setup.** `fleetperch init` detects the installed agents, shows the exact config diff, asks for consent, backs up the original files and can undo everything (`fleetperch uninstall`).

## Stack (decided; see the plan for why)
- **Backend daemon and CLI:** Rust: Axum + Tokio, SQLite through `rusqlite` (bundled, WAL, FTS5), `notify` (file watching), `serde`, `clap`, `regex`, `notify-rust` (OS notifications), `rust-embed` (serves the UI). **No Node and no Next.js on the backend**, which is the user's explicit decision.
- **Dashboard:** React + Vite + TypeScript (strict) + Tailwind + shadcn/ui, TanStack Query and TanStack Virtual, Shiki, a diff viewer, Recharts. It is built into `ui/dist` and embedded in the binary.
- **Shared types:** the Rust event types are the source of truth. They generate TypeScript (`ts-rs`) and JSON Schema (`schemars`). Never hand-edit the generated types.
- **Website and docs:** Astro + Starlight in `site/`.
- **Agent-side shims** only where required (the OpenCode JS plugin). Hooks invoke the same Rust binary: `fleetperch hook <agent>`.
- **Distribution:** cargo-dist (GitHub Releases), Homebrew tap, `curl | sh`, winget/scoop, `cargo install`, optional npm wrapper. MIT license.
- **Later:** a Tauri desktop app that reuses `ui/` and the core crates.

## Repo layout (target)
```
crates/fleetperch-core/       # event schema, store (SQLite), rules engine, redaction
crates/fleetperch-adapters/   # one module per agent: claude_code, codex, opencode, copilot, ...
crates/fleetperch/            # binary: daemon (axum) + CLI (clap)
ui/                        # React dashboard
integrations/opencode-plugin/
site/                      # Astro + Starlight website & docs
rules/                     # default rule pack (YAML)
fixtures/<agent>/          # anonymized sample logs used by tests
docs/adr/                  # architecture decision records
```

## Architecture in one picture
```
agents ─► adapters (hooks │ log tailers │ plugin │ OTLP │ wrapper) ─► normalize ─► redact ─► rules
       ─► SQLite (+FTS5) ─► broadcast over WebSocket ─► React UI  (+ OS notifications)
```
- **Normalized model:** a `Session` (id, agent, agent_version, model, cwd, git_branch, status, tokens, cost) and an `Event` (id, session_id, parent_id, ts, kind, payload, tokens, severity).
- **Event kinds:** `session_start, prompt, assistant_message, thinking, tool_call, tool_result, command_exec, file_edit, mcp_call, subagent_start, subagent_stop, permission_request, error, usage, idle, session_end`.
- **Event IDs are deterministic** (derived from the agent, the source record ID and the block index), so re-reading a file or receiving both a hook and a log line for the same thing never creates duplicates. Inserts are idempotent.
- **Tailers persist byte offsets** and per-file parser context in SQLite. They process only complete lines (a partial last line waits for the next read) and survive restarts.

## Agent data sources (observed on a real machine, 2026-12-10; re-verify, formats drift)
- **Claude Code:** transcripts in `~/.claude/projects/<cwd-slug>/<session-id>.jsonl`. Record `type`s include `user`, `assistant`, `system` (subtypes `turn_duration`, `compact_boundary`, `local_command`, `stop_hook_summary`, `informational`, `away_summary`), `attachment`, `file-history-snapshot`, `permission-mode`, `last-prompt` and others. Assistant `message.content` blocks are `text`, `thinking`, `tool_use`; user blocks are `text`, `image`, `tool_result`. The useful top-level fields are `sessionId, uuid, parentUuid, timestamp, cwd, gitBranch, version, isSidechain (subagent), isMeta`, plus `message.model` and `message.usage`. One assistant message can span several lines with the same `message.id`: count usage once per `message.id`. Real-time attention signals come from hooks (`Notification`, `Stop`, `PreToolUse`, `UserPromptSubmit`, `SessionStart/End`, `SubagentStop`).
- **Codex CLI:** `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl`. Records are `{timestamp, type, payload}`, where `type` is one of `session_meta`, `turn_context`, `response_item` (payload types `message`, `reasoning`, `function_call`, `function_call_output`, `custom_tool_call`, `custom_tool_call_output`), `event_msg` (`task_started`, `task_complete`, `turn_aborted`, `token_count`, `item_completed`, …), `token_usage_record`, `compacted`, `world_state`. Reasoning is usually encrypted, so show only the summary when one is present.
- **OpenCode:** data in `~/.local/share/opencode/` (`opencode.db` SQLite plus `storage/`). Prefer its plugin or event API. If you read the DB, open it read-only and never write to another tool's database.
- **Copilot CLI:** `~/.copilot/` (`config.json`, `logs/`, session state). It supports hooks; verify the details before implementing.
- Use the `integration-researcher` agent (and the `add-agent-adapter` skill) before writing or changing any adapter.

## Rules for working in this repo
- **Users' transcripts are private.** When you inspect real agent logs on this machine, print **structure only** (record types and key names), never full prompts or code. Never copy real content into fixtures without anonymizing it, and never send it to external services.
- **Adapters must be tolerant:** ignore unknown fields and record types, skip malformed lines (count them, log them at debug level), and never panic on input. Every adapter has fixture-driven snapshot tests.
- **Rust:** clippy-clean (`-D warnings`), `rustfmt`, `thiserror` in libraries and `anyhow` in the binary, no `unwrap()` outside tests. Never block the Tokio runtime: SQLite goes through a dedicated writer task, batched in transactions.
- **UI:** treat all agent content as untrusted. Never use `dangerouslySetInnerHTML` on agent output, and strip ANSI escape codes or render them safely. Virtualize long timelines.
- **Local server security:** check the Host header against an allow-list (to stop DNS rebinding), check the Origin on HTTP and WebSocket requests, and protect mutating endpoints with a per-install token stored in the data directory.
- **Data directory:** `~/.fleetperch/` (or the platform data dir), holding `fleetperch.db`, `token`, `config.toml` and `rules/`.
- **Writing to other tools' config files** (`~/.claude/settings.json`, …) requires explicit consent, an atomic write, a backup and a reversible change. Merge into the existing config and never overwrite it.
- Keep the product name in one constant or config entry per language (see the note at the top).
- Record significant design decisions as ADRs in `docs/adr/`.

## Commands (fill in as they come to exist)
- Backend: `cargo build`, `cargo test --workspace`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --all`
- UI: `pnpm -C ui dev` (Vite with a proxy to the daemon), `pnpm -C ui build`, `pnpm -C ui test`
- Run: `cargo run -p fleetperch -- start` → http://127.0.0.1:7420
- Site: `pnpm -C site dev`

## Discoverability is a feature (SEO + being recommended by LLMs)
Keep the README, the site and the package metadata consistent with the canonical description. Every supported agent gets its own docs page. Ship `llms.txt` and `llms-full.txt`, and never block AI crawlers. See the `seo-docs-page` skill.

## Agents and skills to use
- Agents (user-level): `architect` (before non-trivial design), `senior-engineer`, `frontend-engineer`, `code-reviewer` (after meaningful changes), `security-auditor`, `test-engineer`, `integration-researcher` (before adapter work), `devops-release-engineer`.
- Project skills in `.claude/skills/`: `add-agent-adapter`, `event-schema-change`, `attention-rule`, `seo-docs-page`, `verify-fleetperch`, `release`.

## Working agreement with the user
- Plan and get a decision before building big things. The user wants to settle choices (stack, name) before any code is written.
- Never publish, release, push or tag without explicit confirmation.
- Work at the level of an extremely experienced senior software engineer and architect: give recommendations with their trade-offs, not surveys of options.
