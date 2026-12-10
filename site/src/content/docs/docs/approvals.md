---
title: "Approve or deny Claude Code permission prompts from a dashboard"
description: "Answer Claude Code's permission prompts from FleetPerch: Allow once, Always allow, or Deny with a reason. Off by default, falls back to the terminal, never allows by itself."
faq: true
llmsSection: Features
order: 1.5
---

**FleetPerch can answer Claude Code's permission prompts for you from its dashboard.** When Claude Code is about to ask "Allow this command?", the request shows up in FleetPerch's Inbox and on the session page with the full command, and you choose **Allow once**, **Always allow**, or **Deny** with a reason. If you don't answer in time, Claude Code asks in the terminal as usual.

**Status: working for Claude Code.** Codex CLI has the same kind of hook and is next.

## How do I turn it on?

1. Run `fleetperch init` once. Besides the lifecycle hooks, it adds a `PermissionRequest` hook to `~/.claude/settings.json`. It shows the change and asks before writing it; `fleetperch uninstall` removes it.
2. In FleetPerch, open **Settings → Approvals** and switch on **Answer permission prompts from the dashboard**.
3. Choose how long FleetPerch waits for your answer: 30 seconds, 1, 2 or 5 minutes.
4. Start a new Claude Code session. Running sessions load hooks only when they start.

Until you switch it on, the hook returns immediately and changes nothing.

## What can I answer?

| Button | What happens |
|---|---|
| **Allow once** | Claude Code runs that one call. |
| **Always allow …** | Allows it and adds the permission rule Claude Code itself suggests for this prompt (for example `Bash(npm test:*)`), at the place Claude Code suggests: this session, this project or all projects. The same as choosing it in the terminal. |
| **Deny…** | Claude Code doesn't run it. An optional reason you type is passed back to the agent, so it can adjust ("use the tmp folder instead"). |

Questions addressed to you, such as `AskUserQuestion` or approving a plan, always stay in the terminal: they need your own words, not a yes or no.

## What if I don't answer?

Nothing is decided for you. When the wait runs out, when FleetPerch is not running, or when anything goes wrong, the hook gives no answer and Claude Code shows its normal prompt in the terminal. **FleetPerch never allows anything by itself.**

If you answer in the terminal instead, the request disappears from the dashboard.

## Is it safe?

- The dashboard is served on `127.0.0.1` only, and answering a prompt needs FleetPerch's per-install token, like every other change.
- The hook is registered without `onFailure: block`, so a crash or timeout can never turn into a decision.
- Every decision clears the matching inbox item; nothing is stored beyond the usual activity log.

## Frequently asked questions

### Does this work with Codex CLI?

Not yet. Codex CLI has a `PermissionRequest` hook with the same answer format, but you must trust each hook inside Codex. Support is planned.

### Can I approve from my phone?

Not yet. FleetPerch listens on `127.0.0.1`, so only this computer can reach it. Safe remote access is planned.

### Does it slow Claude Code down?

Only for prompts that would have stopped and waited for you anyway, and only while you have the feature switched on. Every other hook returns immediately.

## Related

- [Attention inbox and rules](/docs/attention-inbox/)
- [Monitor Claude Code](/docs/agents/claude-code/)
- [Privacy and security](/docs/privacy-security/)
