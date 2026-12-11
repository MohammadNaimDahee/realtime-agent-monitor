---
title: "Commands: the fleetperch CLI"
description: "Every fleetperch command: start, stop, status, init, import, update, and fleetperch run, which monitors any terminal AI agent (Aider, Gemini CLI or your own) with no integration needed."
llmsSection: Docs
order: 2.5
---

FleetPerch is one program, `fleetperch`. Run `fleetperch --help` (or `fleetperch <command> --help`) for every option.

| Command | What it does |
|---|---|
| `fleetperch start [-d]` | Start the monitor and open the dashboard at `http://127.0.0.1:7420`. `-d` runs it in the background. |
| `fleetperch stop` / `restart` | Stop or restart the background monitor. |
| `fleetperch status` | Show whether the monitor is running and which agents are detected. |
| `fleetperch init` / `uninstall` | Add or remove the optional agent hooks (asks first, backs up your settings). |
| `fleetperch import --days 30` | Import past agent history without starting the server. |
| `fleetperch update` | Install the latest release and restart the monitor. |
| `fleetperch run -- <command>` | Run any terminal agent under the monitor (below). |

## Monitor any terminal agent with `fleetperch run`

For an agent FleetPerch has no integration for yet (Aider, Gemini CLI, a script of your own), put `fleetperch run --` in front of the command you normally type:

```sh
fleetperch run -- aider --model sonnet
fleetperch run --name gemini -- gemini
```

The program runs exactly as it would on its own, in a pseudo-terminal, so colors, full-screen interfaces, window resizing and Ctrl-C all behave normally, and `fleetperch run` exits with the program's own exit code. Meanwhile the dashboard gets a session named after the program (or `--name`), with:

- **Session start and end**, the working folder and Git branch, and the exit code. A non-zero exit also shows as an error in the [attention inbox](/docs/attention-inbox/).
- **The program's output**, with colors and other terminal control codes removed, collected about once a second.
- **Each line you type**, recorded as a prompt when you press Enter.
- **Commands it starts** (child processes), so [risky-command rules](/docs/attention-inbox/) apply to them too.

If the monitor is not running, the program runs normally and nothing is recorded. If the monitor starts later, the session appears from that point.

### What `fleetperch run` can't see

It watches the terminal, not the agent's internals, so it is best effort compared with a real integration:

- There are no tokens, costs, diffs or tool calls; output is plain text. Full-screen interfaces that redraw the screen produce choppy text.
- Lines you type are followed through plain typing, backspace and Ctrl-U, not arrow-key editing or history recall. **A line typed while the terminal hides input (a password prompt) is never recorded.** On Windows, typed lines are not recorded at all, because hidden input can't be detected there.
- Child processes are found by checking the process list once a second, so very short commands can be missed. Set `FLEETPERCH_RUN_NO_PROCS=1` to switch this off.
- Output beyond about 32 KB per second is counted but not stored.

As with every agent, secrets are [redacted before anything is stored](/docs/privacy-security/), and everything stays on your machine.

When input or output is redirected (`fleetperch run -- tool < in.txt > out.txt`), the program gets the same redirections it would get without the wrapper, and only the redirected output is recorded.

## Replay a session

Every session's page has a **Replay** tab that steps through what happened in order: play and pause, speeds of 1×, 4× and 16×, **Skip idle** (real time, but long quiet stretches are jumped over), a scrubber with an activity strip to jump anywhere, and previous/next step buttons. The current step is highlighted in the timeline, and **Show full step** opens its full content. It works for every agent, including `fleetperch run` sessions.
