---
name: attention-rule
description: How to add or tune a FleetPerch attention or detection rule: risky commands, secret access, loops, errors, cost thresholds, waiting for approval. Use it when someone wants FleetPerch to flag, alert on or block a behaviour, or complains about false positives or missed alerts.
---

# Add or tune an attention rule

Rules turn normalized events into **attention items** (inbox entries, OS notifications) and, for agents with blocking hooks, into optional **blocks**. A noisy inbox gets ignored, so precision matters more than recall.

## Rule anatomy (YAML in `rules/`, built-ins in `rules/default/`)
```yaml
id: risky.rm-rf-root          # stable, dotted, unique
title: "Recursive delete outside the project"
severity: critical            # info | warn | high | critical
match:
  kind: command_exec          # event kind(s)
  agent: any                  # or a list
  command_regex: '(^|[;&|]\s*)(sudo\s+)?rm\s+-[a-zA-Z]*r[a-zA-Z]*f?\s+(/|~|\$HOME)(\s|$)'
  # other matchers: tool, path_glob, outside_cwd, text_regex, repeated (loop), tokens_over, cost_over
action: alert                 # alert | notify | block (block only takes effect where hooks support it)
explain: "Deletes files recursively at the filesystem or home root."
```

## Steps
1. **Define the behaviour precisely**, and write down 5+ true positives and 5+ near-misses that must *not* match (for example `rm -rf ./dist` inside the repo is fine; `rm -rf ~` is not).
2. Write the matcher. Prefer structured matchers (kind, tool, path, `outside_cwd`) over raw regex. Anchor any regex; handle `sudo`, chained commands (`&&`, `;`, `|`), quoting and the variations between shells.
3. Add table-driven tests in `crates/fleetperch-core/tests/rules/<id>.rs` (or the YAML test cases next to the rule) covering both lists.
4. Pick the severity honestly:
   - `critical`: destructive or credential exfiltration.
   - `high`: needs a human now (approval wait, secret read).
   - `warn`: suspicious (a loop, a repeated failure).
   - `info`: FYI (finished).
   Only `high` and `critical` trigger OS notifications by default.
5. **Blocking** is opt-in per rule and per user, is never on by default for new rules, and must fail open if FleetPerch crashes.
6. Re-run all rule tests and the fixture replay. Check the number of alerts on the real-world fixtures to catch noise regressions.
7. Document the rule in `site/src/content/docs/rules/` (what it catches, why, how to disable it).

## Built-in rule families (keep them coherent)
- `attention.*`: waiting on permission or input, turn finished, session errored.
- `risky.*`: destructive filesystem operations, force-push or history rewrite, `curl|sh`, `chmod 777`, sudo, package publishing, deploys to production, `DROP`/`TRUNCATE` in SQL.
- `secrets.*`: reading `.env`, `id_rsa`, `~/.aws/credentials`, keychains; secrets appearing in the output.
- `scope.*`: writes outside the session's cwd or repository.
- `loop.*`: the same tool call with the same input N times in a window, or repeated failing commands.
- `budget.*`: token or cost thresholds per session or per day.
