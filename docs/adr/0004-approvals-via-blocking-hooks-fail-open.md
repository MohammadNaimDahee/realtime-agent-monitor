# 4. Dashboard approvals through blocking hooks that fail open

- Status: Accepted
- Date: 2026-12-11

## Context

Users want to answer Claude Code's permission prompts and questions from the dashboard instead of
the terminal. Claude Code runs a `PermissionRequest` hook before it shows a permission prompt (and
a `PreToolUse` hook before an `AskUserQuestion`), and acts on a decision the hook prints on
stdout. A core principle is that FleetPerch must never break or slow down an agent.

## Decision

- `fleetperch hook claude_code` forwards the hook payload to the daemon over 127.0.0.1. For a
  prompt it waits on the HTTP response; for everything else it waits at most 1.5 s and prints
  nothing.
- The daemon holds a prompt (`crates/fleetperch/src/approvals.rs`) only when the user turned on
  "Answer from the dashboard" (off by default), and then for at most the chosen wait (30, 60, 120
  or 300 s; default 120).
- **Fail open:** only a decision the user made produces output. A timeout, the daemon not
  running, a connection error, the session moving on (the user answered in the terminal) or any
  parse failure prints nothing and exits 0, so Claude Code shows its own prompt. Nothing is ever
  allowed automatically.
- `fleetperch init` registers the hook with a 330 s timeout (longer than the longest wait) and no
  failure behavior; the hook's own read timeout is 320 s.
- Plan approval (`ExitPlanMode`) always stays in the terminal. Codex questions are shown in the
  Inbox but answered in Codex, which offers no way for another app to answer.

## Consequences

- With the feature off, hooks return at once and agents are unaffected.
- With it on, a prompt the user wants to answer in the terminal appears there only after the
  wait. The settings page explains this and offers short waits.
- If the daemon dies mid-wait, the agent recovers on its own: the hook sees an error and prints
  nothing.
