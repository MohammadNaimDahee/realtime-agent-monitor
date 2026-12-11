# OTLP fixtures

Synthetic OTLP/HTTP JSON export requests; all content is invented. Shapes follow each exporter's
documented or source-code behavior as of 2026-12-11:

- `claude-code-logs.json`: Claude Code log events (https://code.claude.com/docs/en/monitoring-usage).
  `event.name` holds the short name; integers as JSON numbers, `success` as a string.
- `codex-logs.json`: Codex CLI (`codex-rs/otel`). `event.name` holds the full name, the record body
  is empty, and many numbers and booleans arrive as strings.
- `gemini-cli-logs.json`: Gemini CLI (`packages/core/src/telemetry`). Human-readable body,
  `event.name` attribute, `function_args` as a JSON string.
- `genai-traces.json`: an unknown agent following the OpenTelemetry GenAI semantic conventions
  (`semantic-conventions-genai` v0.1.0): an inference span and a failed tool span.
