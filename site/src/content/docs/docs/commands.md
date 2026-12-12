---
title: "Commands: the fleetperch CLI"
description: "Every fleetperch command: start, stop, init, update, service (start at login), doctor (check the setup), export (Markdown or JSON), and fleetperch run, which monitors any terminal AI agent with no integration needed."
howto: true
llmsSection: Docs
order: 2.5
---


FleetPerch is one program, `fleetperch`. Run `fleetperch --help` (or `fleetperch <command> --help`) for every option.

| Command | What it does |
|---|---|
| `fleetperch start [-d]` | Start the monitor and open the dashboard at `http://127.0.0.1:7420`, signed in. `-d` runs it in the background without opening a browser. |
| `fleetperch open` | Open the dashboard in your browser, signed in. `--print` prints the one-time link instead (below). |
| `fleetperch demo` | Try the dashboard on made-up sessions, in a separate monitor that never reads your real agents or data. Ctrl-C stops it and deletes its files. |
| `fleetperch stop` / `restart` | Stop or restart the background monitor. |
| `fleetperch status` | Show whether the monitor is running and which agents are detected. |
| `fleetperch init` / `uninstall` | Add or remove the optional agent hooks (asks first, backs up your settings). |
| `fleetperch import --days 30` | Import past agent history without starting the server. |
| `fleetperch update` | Install the latest release and restart the monitor. |
| `fleetperch service install` | Start the monitor when you log in (below). |
| `fleetperch doctor` | Check the setup and say how to fix each problem (changes nothing). |
| `fleetperch export <session-id>` | Save one session as Markdown or JSON. |
| `fleetperch run -- <command>` | Run any terminal agent under the monitor (below). |

## Start FleetPerch when you log in

```sh
fleetperch service install
```

`fleetperch service install` shows the exact file or setting it will add and asks before it changes anything (`--yes` skips the question). It installs a per-user service, so it needs no administrator rights:

| OS | What is added | How it runs |
|---|---|---|
| macOS | `~/Library/LaunchAgents/com.fleetperch.daemon.plist`, loaded with `launchctl bootstrap gui/<uid>` | launchd runs `fleetperch start --no-open` and restarts it only if it crashes |
| Linux | `~/.config/systemd/user/fleetperch.service`, enabled with `systemctl --user enable` | systemd restarts it only if it crashes (`Restart=on-failure`) |
| Linux without `systemctl --user` | `~/.config/autostart/fleetperch.desktop` | the desktop runs `fleetperch start -d` at login |
| Windows | the value `FleetPerch` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | Windows runs `fleetperch start -d` at sign-in |

The log goes to `~/.fleetperch/daemon.log`. Options: `--port <n>` and `--no-notify`, as for `fleetperch start`.

With the service installed:

- `fleetperch stop` stops the monitor until your next login (a clean stop is not restarted).
- `fleetperch restart` and `fleetperch update` restart it through launchd or systemd, so it stays supervised.
- `fleetperch start` while it is already running prints its address and opens the dashboard (`--no-open` to skip that).
- The service never opens a browser: use `fleetperch open`.

```sh
fleetperch service status      # installed? loaded? running?
fleetperch service uninstall   # remove it again (asks first)
```

## Open the dashboard

```sh
fleetperch open            # opens http://127.0.0.1:7420, signed in
fleetperch open --print    # prints the one-time link instead
```

The dashboard's data is protected: a browser needs a sign-in cookie, and only `fleetperch open` (or `fleetperch start` in a terminal) can give it one, because it reads the access token from your data directory. It asks the running monitor for a link that works once, within two minutes, and opens it; the monitor sets the cookie and shows the dashboard. The cookie is kept for about 400 days, so after the first time a bookmark of `http://127.0.0.1:7420` works on its own. A browser without it shows "Open FleetPerch with `fleetperch open`". The desktop app (preview) signs its own window in. See [privacy and security](/docs/privacy-security/#how-is-the-local-server-protected) for why.

## Check your setup

```sh
fleetperch doctor
```

`fleetperch doctor` changes nothing. It prints one line per check, with a fix for each problem:

- the monitor answers on its port, and runs the same version as the command;
- the data directory, the access token and the database (opened read-only);
- which agents' data folders exist (`~/.claude/projects`, `~/.codex/sessions`, and OpenCode and GitHub Copilot CLI folders);
- whether FleetPerch's Claude Code hooks are in `~/.claude/settings.json` and up to date;
- whether the login service is installed;
- whether desktop notifications can be shown (osascript on macOS, D-Bus or `notify-send` on Linux, toasts on Windows).

It never prints the token or anything from your sessions. The exit status is `1` when a critical check fails (for example the monitor is not running or the database does not open), so you can use it in scripts.

## Export a session

```sh
fleetperch export <session-id>                     # Markdown to the terminal
fleetperch export <session-id> -o session.md
fleetperch export <session-id> --format json -o session.json
```

The Markdown file is a readable timeline: your prompts, the agent's answers, the commands it ran with their exit codes, its file edits as diffs, tool calls and errors. Long output is shortened. The JSON file has the session and every event in full. A unique start of the session ID is enough. Files written with `-o` are readable only by you.

In the dashboard, open a session and use **Export → Markdown** or **JSON**. Both come from `GET /api/sessions/<id>/export?format=md|json` on the local server, which, like every `/api` request, needs the dashboard's sign-in cookie or the access token header.

Secrets were masked before FleetPerch stored anything, so exports contain the masked values. Still read an export before you share it: it holds your prompts and code.

## Monitor any terminal agent with `fleetperch run`

For an agent FleetPerch has no integration for yet (Aider, Gemini CLI, a script of your own), put `fleetperch run --` in front of the command you normally type:

```sh
fleetperch run -- aider --model sonnet
fleetperch run --name gemini -- gemini
```

The program runs exactly as it would on its own, in a pseudo-terminal, so colors, full-screen interfaces, window resizing and Ctrl-C all behave normally, and `fleetperch run` exits with the program's own exit code. Meanwhile the dashboard gets a session named after the program (or `--name`), with:

- **Session start and end**, the working folder and Git branch, and the exit code. A non-zero exit also shows as an error in the [attention inbox](/docs/attention-inbox/).
- **The program's output**, with colors and other terminal control codes removed, collected about once a second.
- **Each line you type**, recorded as a prompt when you press Enter, with secrets masked before it leaves `fleetperch run`. **Typed input is recorded unless you pass `--no-input`** (`fleetperch run --no-input -- aider`), which records output, commands and the exit code only.
- **Commands it starts** (child processes), so [risky-command rules](/docs/attention-inbox/) apply to them too.

If the monitor is not running, the program runs normally and nothing is recorded. If the monitor starts later, the session appears from that point.

### What `fleetperch run` can't see

It watches the terminal, not the agent's internals, so it is best effort compared with a real integration:

- There are no tokens, costs, diffs or tool calls; output is plain text. Full-screen interfaces that redraw the screen produce choppy text.
- Lines you type are followed through plain typing, backspace and Ctrl-U, not arrow-key editing or history recall. **A line typed while the terminal hides input (a password prompt) is never recorded**: the echo setting is checked both just before and just after each key press reaches the program. On Windows, typed lines are not recorded at all, because hidden input can't be detected there.
- Child processes are found by checking the process list once a second, so very short commands can be missed. Set `FLEETPERCH_RUN_NO_PROCS=1` to switch this off.
- Output beyond about 32 KB per second is counted but not stored.

As with every agent, secrets are [redacted before anything is stored](/docs/privacy-security/), and everything stays on your machine.

When input or output is redirected (`fleetperch run -- tool < in.txt > out.txt`), the program gets the same redirections it would get without the wrapper, and only the redirected output is recorded.

## Replay a session

Every session's page has a **Replay** tab that steps through what happened in order: play and pause, speeds of 1×, 4× and 16×, **Skip idle** (real time, but long quiet stretches are jumped over), a scrubber with an activity strip to jump anywhere, and previous/next step buttons. The current step is highlighted in the timeline, and **Show full step** opens its full content. It works for every agent, including `fleetperch run` sessions.

## Add folders for Aider

```sh
fleetperch project-dirs add ~/code       # this folder and every folder directly inside it
fleetperch project-dirs list
fleetperch project-dirs remove ~/code
```

Aider keeps its chat history inside each repository. FleetPerch already looks in the folders of sessions it knows and their git roots; add a folder so it also finds repositories it has not seen yet. A running FleetPerch picks up the change within a minute. See [Monitor Aider](/docs/agents/aider/).
