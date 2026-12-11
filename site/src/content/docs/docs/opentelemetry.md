---
title: "Monitor AI agents with OpenTelemetry (OTLP)"
description: "FleetPerch has a local OTLP/HTTP receiver: point any AI agent's OpenTelemetry exporter at 127.0.0.1:7420 and see prompts, tool calls, commands, errors and token usage live. Claude Code, Codex, Gemini CLI and GenAI conventions."
faq: true
llmsSection: Features
order: 4
---

**FleetPerch can receive OpenTelemetry from any AI coding agent.** It runs an OTLP/HTTP receiver on the same local address as the dashboard: `http://127.0.0.1:7420/v1/logs`, `/v1/traces` and `/v1/metrics`. Point an agent's OTLP exporter there, with your FleetPerch token as a header, and its prompts, tool calls, shell commands, errors and token usage appear in the live session list and the [attention inbox](/docs/attention-inbox/), like any other agent's.

It understands Claude Code's, Codex CLI's and Gemini CLI's own telemetry events, and the [OpenTelemetry GenAI semantic conventions](https://github.com/open-telemetry/semantic-conventions-genai) for every other agent.

## What does the receiver accept?

| | |
|---|---|
| Endpoints | `POST /v1/logs`, `POST /v1/traces`, `POST /v1/metrics` on `127.0.0.1:7420` (or your `--port`) |
| Authentication | The `x-fleetperch-token` header, set through `OTEL_EXPORTER_OTLP_HEADERS` (see below) |
| Encodings | `application/json` (OTLP/JSON) and `application/x-protobuf`; `Content-Encoding: gzip` is supported |
| Size limit | 4 MB per request (also after decompression), at most 10,000 log records or spans |
| Not supported | OTLP over gRPC (port 4317). Choose the HTTP protocol in the exporter. |

Metrics are accepted so exporters don't report errors, but they are not stored: token counts come from the per-request log events and spans, which count each request exactly once.

## What does FleetPerch show from OTLP?

| Telemetry | Shown as |
|---|---|
| `claude_code.user_prompt`, `codex.user_prompt`, `gemini_cli.user_prompt` | Prompt (the text only when the agent exports it) |
| `claude_code.assistant_response` | Assistant reply |
| `claude_code.tool_result`, `codex.tool_result`, `gemini_cli.tool_call` | Shell command, or tool call, with success and duration |
| `claude_code.api_request`, `codex.sse_event` (`response.completed`), `gemini_cli.api_response` | Token usage (Claude Code also reports cost) |
| `claude_code.api_error`, `gemini_cli.api_error`, Codex request errors | Error |
| `codex.conversation_starts`, `gemini_cli.config` | Session start |
| GenAI spans or events with `gen_ai.operation.name` = `execute_tool` | Tool call, with arguments, result and failures |
| GenAI `chat` / `generate_content` / `text_completion` spans, `gen_ai.client.inference.operation.details` events | Token usage, or an error |

Sessions are grouped by `session.id`, `conversation.id` or `gen_ai.conversation.id`; GenAI spans without one are grouped by trace. OTLP sessions get their own IDs (`otel:<agent>:<id>`), so OTLP data never changes a session FleetPerch read from an agent's logs or hooks. The agent comes from the event names or `service.name`: an agent called `My Agent` shows up as `my-agent`. Secrets in prompts, arguments and output are masked before anything is stored, as for every other source.

## Why is Claude Code, Codex or Gemini CLI OTLP data ignored by default?

FleetPerch already reads these agents' session files, which hold more detail: full replies, diffs, subagents. If it also stored their OTLP data, every prompt and command would appear twice. So it accepts OTLP from those three agents and drops it, unless you ask for it. When you do, their OTLP data goes into separate `otel:` sessions, and their token usage, cost and "session ended" events are left out, because the session files already count them:

```sh
fleetperch otlp                          # show the receiver address and what is kept
fleetperch otlp --include gemini         # keep Gemini CLI's OTLP data too
fleetperch otlp --exclude gemini         # back to the default
```

The setting is stored in FleetPerch's database and applies right away, even while FleetPerch is running. Agents FleetPerch has no session-file reader for are always kept.

## How do I connect each agent?

Run `fleetperch otlp`: it prints the exact lines for each agent below, with your port and token filled in. It shows the token only when the output is a terminal; add `--show-token` to print it into a pipe or file. The token is also in `~/.fleetperch/token`. In the examples below, replace `<token>` with it.

### Claude Code

Set these in your shell, or in the `env` section of `~/.claude/settings.json`:

```sh
export CLAUDE_CODE_ENABLE_TELEMETRY=1
export OTEL_LOGS_EXPORTER=otlp
export OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/json
export OTEL_EXPORTER_OTLP_LOGS_ENDPOINT=http://127.0.0.1:7420/v1/logs
export OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=<token>
export OTEL_LOG_USER_PROMPTS=1        # optional: include prompt text
export OTEL_LOG_TOOL_DETAILS=1        # optional: include commands and tool input
```

Then run `fleetperch otlp --include claude-code`.

### Codex CLI

In `~/.codex/config.toml` (Codex reads OpenTelemetry settings only from this file, not from a project's config):

```toml
[otel]
log_user_prompt = true   # optional: include prompt text
exporter = { otlp-http = { endpoint = "http://127.0.0.1:7420/v1/logs", protocol = "json", headers = { "x-fleetperch-token" = "<token>" } } }
```

Give the full `/v1/logs` address: Codex uses the endpoint as written. Then run `fleetperch otlp --include codex`.

### Gemini CLI

In `~/.gemini/settings.json`:

```json
{
  "telemetry": {
    "enabled": true,
    "target": "local",
    "otlpProtocol": "http",
    "otlpEndpoint": "http://127.0.0.1:7420"
  }
}
```

Give the base address only: Gemini CLI adds `/v1/logs` and the other paths itself. Its OpenTelemetry exporter reads the token header from the environment, so also set this where you start `gemini`:

```sh
export OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=<token>
```

Then run `fleetperch otlp --include gemini`. See [Monitor Gemini CLI](/docs/agents/gemini-cli/).

### Any other agent

Use the standard OpenTelemetry SDK variables:

```sh
export OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf      # or http/json
export OTEL_EXPORTER_OTLP_ENDPOINT=http://127.0.0.1:7420
export OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=<token>
export OTEL_SERVICE_NAME=my-agent
```

FleetPerch shows what the agent reports with the GenAI conventions: tool calls (`execute_tool`), token usage (`gen_ai.usage.*`) and errors.

## Is the receiver safe to leave on?

Yes. The receiver listens only on `127.0.0.1`, like the dashboard, and these three paths:

- require the per-install token in the `x-fleetperch-token` header, like every other write to FleetPerch, so other programs and users on the machine can't inject events;
- refuse any request with an `Origin` header. Browsers always send one on cross-site requests; agents' exporters never do;
- check the `Host` header, which stops DNS-rebinding attacks;
- accept only `POST` with a JSON or protobuf content type, up to 4 MB, and handle a few requests at a time (exporters retry the rest).

OTLP data only ever goes into its own `otel:` sessions. See [Privacy and security](/docs/privacy-security/).

## Frequently asked questions

### Does FleetPerch send my telemetry anywhere?

No. It receives OTLP; it never exports it. Everything stays in SQLite under `~/.fleetperch`.

### Can I send the same telemetry to FleetPerch and to another backend?

Yes. Run an OpenTelemetry Collector with two OTLP/HTTP exporters, one of them `http://127.0.0.1:7420` with the `x-fleetperch-token` header.

### Why does FleetPerch answer 401?

The exporter didn't send the token. Set `OTEL_EXPORTER_OTLP_HEADERS=x-fleetperch-token=<token>` (Codex: the `headers` entry in `config.toml`), then restart the agent. `fleetperch otlp` prints the exact lines.

### Why don't I see token totals from metrics?

Metrics such as `claude_code.token.usage` repeat the token counts already carried by the per-request log events. Storing both would double them, so FleetPerch uses only the events.

## Related

- [Monitor Gemini CLI](/docs/agents/gemini-cli/)
- [Monitor Claude Code](/docs/agents/claude-code/)
- [Monitor Codex CLI](/docs/agents/codex-cli/)
- [Choosing what to monitor](/docs/choosing-what-to-monitor/)
