Synthetic Cursor Agent hook payloads, one per line, in the order Cursor sends them during one
conversation. Shapes follow the Cursor hooks reference (docs.grok.com/build/agents-window/hooks,
Cursor 3.13; read 2026-12-11) plus the staff-confirmed field corrections on forum.cursor.com.
Not captured from a real install (Cursor was not installed on the capture machine); re-verify
against real payloads. All content is invented; the email is a placeholder FleetPerch must not
store.

It includes the same `stop` delivered twice (natively, and as `Stop` through a Claude Code hook
that Cursor runs from `~/.claude/settings.json`), an event FleetPerch ignores (`workspaceOpen`)
and a malformed line.
