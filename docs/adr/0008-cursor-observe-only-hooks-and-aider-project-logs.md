# ADR 0008: Cursor through observe-only hooks; Aider through per-project history files

Date: 2026-12-11. Status: accepted.

## Context

**Cursor** (Agent hooks, `~/.cursor/hooks.json`, `{"version": 1, "hooks": {event: [{command}]}}`)
has no readable, documented session log; hooks are its only supported live source. Its permission
hooks (`beforeShellExecution`, `beforeMCPExecution`, `beforeReadFile`, `preToolUse`,
`subagentStart`) block the action when a hook exits 0 with invalid or schema-violating JSON, and
an `"allow"` reply takes part in Cursor's permission merge. Cursor also runs Claude Code hooks
from `~/.claude/settings.json` by default, with Cursor payloads and Claude event names, so
FleetPerch's own Claude Code hooks fire inside Cursor too. There is no hook for "waiting for
approval" and none carries token usage.

**Aider** has no hooks. It appends a markdown transcript, `.aider.chat.history.md`, in each
repository (git root, else the working folder), with one time stamp per run (the header) and no
session id. There is no central folder to watch.

## Decision

1. **Cursor: only hooks that cannot block** (`sessionStart`, `sessionEnd`, `beforeSubmitPrompt`,
   `afterAgentResponse`, `afterAgentThought`, `afterShellExecution`, `afterMCPExecution`,
   `afterFileEdit`, `postToolUseFailure`, `subagentStop`, `stop`), merged into the user's
   `hooks.json` with consent, backup and an exact `uninstall`. `fleetperch hook cursor` always
   prints the pass-through reply (`{"continue":true}` or `{}`), daemon or not. Risky commands are
   flagged from `afterShellExecution`, after they ran.
2. **Cursor payloads arriving through the Claude Code hook** (they carry `cursor_version`) are
   recorded as Cursor. Event ids hash the payload without its event name, so the same moment seen
   through both hooks is stored once.
3. **Aider: poll known project folders** for `.aider.chat.history.md`: working folders of recorded
   sessions (any agent) and their git roots, folders added with `fleetperch project-dirs add`
   (plus the folders directly inside them), and the home folder. Each candidate is `stat`-ed
   every 2 s; the folder list is rebuilt every 30 s. No recursive watches on repositories.
4. **Aider parsing:** a run header starts a session (`aider-<path hash>-<header time>`); event ids
   are `<session>:<line number>`. Aider writes each message in one append, so the tailer calls a
   new `Adapter::end_of_read` after each read: a prompt is emitted at once, and when a turn's
   tail (usage line, edits, commit) has been written, "finished its turn" is reported. Older runs
   are dated by their header; the latest run by the file's modification time.

## Consequences

- Cursor never waits on or is blocked by FleetPerch, at the cost of no "waiting for approval"
  signal and of risky-command alerts arriving after the command ran.
- An Aider repository FleetPerch has never seen any session in, and that is not inside an added
  folder, is not found until the user adds it. Histories relocated with
  `--chat-history-file` are only found if they keep the default file name in a known folder.
- Aider token counts are Aider's rounded figures (`2.3k`). Its confirmations are logged only once
  answered, so a pending approval is not visible either.
- The tailer now passes blank lines to adapters (JSONL adapters skip them), so markdown keeps its
  paragraphs.
