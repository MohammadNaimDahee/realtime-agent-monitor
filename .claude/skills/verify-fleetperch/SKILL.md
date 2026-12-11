---
name: verify-fleetperch
description: End-to-end verification of FleetPerch: build, start the daemon on a temporary data dir, replay fixtures and/or run a real agent session, and confirm events, attention items and the UI update in real time. Use it before declaring any feature, adapter or UI change done.
---

# Verify FleetPerch end to end

Unit tests passing is not "done". Done means a real event flows **agent → adapter → store → WebSocket → UI**, and you have seen it happen.

## 1. Static checks
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm -C ui typecheck && pnpm -C ui lint && pnpm -C ui test
```

## 2. Start an isolated daemon
Never point tests at the user's real `~/.fleetperch`.
```sh
export FLEETPERCH_HOME="$(mktemp -d)"
cargo run -p fleetperch -- start --port 0 --no-open --data-dir "$FLEETPERCH_HOME"   # prints the chosen port
```
Run it in the background and record the PID, so that you stop only your own process at the end.

## 3. Replay fixtures
```sh
cargo run -p fleetperch -- import --agent claude-code fixtures/claude-code/*.jsonl --data-dir "$FLEETPERCH_HOME"
```
Then check these through the API. Every `/api` request needs the token header, for example
`curl -H "x-fleetperch-token: $(cat "$FLEETPERCH_HOME/token")" -H "Host: 127.0.0.1:$PORT" …`
(only `/api/health` answers without it):
- `GET /api/sessions` lists the expected sessions, with the right agent, model, cwd and status.
- `GET /api/sessions/:id/events` has the expected kinds, in order, with no duplicates.
- `GET /api/attention` contains the items the fixtures should trigger.
- Re-running the import changes nothing (idempotency).

## 4. Live test with a real agent (when one is installed)
- Use a scratch git repo in the scratchpad, never one of the user's real projects.
- Point the agent's hooks at the isolated daemon (an env var or temporary config), or rely on the log tailer.
- Run a short task that uses a tool, runs a shell command and edits a file.
- Within about one second each, the session must appear, the prompt, tool calls, the command and the diff must stream in, and finishing must create an "agent finished" attention item.
- Risky-command check: ask for something like `rm -rf ./tmp-test` inside the sandbox, with a test rule that matches it, and confirm a `high` or `critical` item appears.

## 5. UI check
- Open the dashboard in the browser (browser tools) and confirm that the live list, the timeline, the inbox badge and search work.
- Screenshot the key screens.
- Check the browser console for errors.
- Leave it open for a few minutes while events stream, and confirm there are no runaway re-renders and that memory stays flat.

## 6. Clean up
Stop only the daemon you started (by its PID), remove the temporary dir, and revert any temporary agent config.

## Report
Say what you ran, what you saw (with screenshots), and anything that failed, with its output. Don't claim success for a step you skipped.
