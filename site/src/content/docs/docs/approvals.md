---
title: "Approve Claude Code prompts and answer its questions from a dashboard"
description: "Answer Claude Code's permission prompts and questions from FleetPerch: Allow once, Always allow, Deny with a reason, or pick an answer. Off by default, falls back to the terminal, never decides by itself."
faq: true
llmsSection: Features
order: 1.5
---

**FleetPerch can answer Claude Code's permission prompts for you from its dashboard.** When Claude Code is about to ask "Allow this command?", the request shows up in FleetPerch's Inbox and on the session page with the full command, and you choose **Allow once**, **Always allow**, or **Deny** with a reason. If you don't answer in time, Claude Code asks in the terminal as usual.

**It answers Claude Code's questions too.** When Claude asks you something (`AskUserQuestion`), you pick an option, several for a "pick any" question, or type your own answer, and it goes straight back to Claude.

**Status: working for Claude Code.** Codex CLI's questions show up in the Inbox with their options, but you answer them in Codex (see below).

## How do I turn it on?

1. Run `fleetperch init` once. Besides the lifecycle hooks, it adds a `PermissionRequest` hook and a `PreToolUse` hook that only matches `AskUserQuestion` to `~/.claude/settings.json`. It shows the change and asks before writing it; `fleetperch uninstall` removes it.
2. In FleetPerch, open **Settings → Approvals** and switch on **Answer prompts and questions from the dashboard**.
3. Choose how long FleetPerch waits for your answer: 30 seconds, 1, 2 or 5 minutes.
4. Start a new Claude Code session. Running sessions load hooks only when they start.

Until you switch it on, the hook returns immediately and changes nothing.

## What can I answer?

| Button | What happens |
|---|---|
| **Allow once** | Claude Code runs that one call. |
| **Always allow …** | Allows it and adds the permission rule Claude Code itself suggests for this prompt (for example `Bash(npm test:*)`), at the place Claude Code suggests: this session, this project or all projects. The same as choosing it in the terminal. |
| **Deny…** | Claude Code doesn't run it. An optional reason you type is passed back to the agent, so it can adjust ("use the tmp folder instead"). |

## Answering Claude's questions

When Claude Code asks you a question, the Inbox shows a card with each question and its options:

- Click an option. For a "pick any" question, click as many as apply.
- Or type your own answer. It is sent along with any options you picked.
- **Send answer** becomes available once every question has an answer.

Claude receives exactly what you chose, the same as answering in the terminal. With the switch off, the question still shows in the Inbox (and as a notification) with its options, and you answer in the terminal.

Approving a plan (`ExitPlanMode`) always stays in the terminal.

## What about Codex questions?

When Codex asks you something (its `request_user_input` tool, in plan mode), the Inbox shows the question and its options and notifies you; it clears as soon as you answer in Codex. Codex doesn't let other programs answer its questions in a normal terminal session (even `codex queue` only delivers a message after the current turn ends), so FleetPerch doesn't try. Click an option on the card to copy it, then paste it into Codex. Recent Codex versions ask with an "async" variant and wait for you to type the answer as your next message; those show the same way and clear when you send it.

## What if I don't answer?

Nothing is decided for you. When the wait runs out, when FleetPerch is not running, or when anything goes wrong, the hook gives no answer and Claude Code shows its normal prompt in the terminal. **FleetPerch never allows anything by itself.**

If you answer in the terminal instead, the request disappears from the dashboard.

## Is it safe?

- The dashboard is served on `127.0.0.1` only, and answering a prompt needs the dashboard's sign-in cookie (set by `fleetperch open`) or FleetPerch's per-install token, like every other request. Other sites cannot send it: the cookie is `SameSite=Strict` and foreign origins are refused. A container or another user account on the same machine cannot answer your prompts.
- The hook is registered without `onFailure: block`, so a crash or timeout can never turn into a decision.
- Every decision clears the matching inbox item; nothing is stored beyond the usual activity log.

## Frequently asked questions

### Does this work with Codex CLI?

Not yet. Codex CLI has a `PermissionRequest` hook with the same answer format, but you must trust each hook inside Codex. Support is planned.

### Can I approve from my phone?

Not yet. FleetPerch listens on `127.0.0.1`, so only this computer can reach it. Safe remote access is planned.

### Does the terminal still show the question?

With the switch on, Claude Code waits for FleetPerch first: the terminal shows the prompt or question only after the wait you chose, if you haven't answered in the dashboard. Pick a short wait if you are often at the terminal.

### Does it slow Claude Code down?

Only for prompts that would have stopped and waited for you anyway, and only while you have the feature switched on. Every other hook returns immediately.

## Related

- [Attention inbox and rules](/docs/attention-inbox/)
- [Monitor Claude Code](/docs/agents/claude-code/)
- [Privacy and security](/docs/privacy-security/)
