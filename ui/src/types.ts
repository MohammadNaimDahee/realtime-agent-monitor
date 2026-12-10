// Mirror of crates/fleetperch-core/src/schema.rs (SCHEMA_VERSION 1) and summary.rs.
// TODO: generate with ts-rs (see the event-schema-change skill) instead of hand-maintaining.

export type EventKind =
  | "session_start"
  | "prompt"
  | "assistant_message"
  | "thinking"
  | "tool_call"
  | "tool_result"
  | "command_exec"
  | "file_edit"
  | "mcp_call"
  | "subagent_start"
  | "subagent_stop"
  | "permission_request"
  | "error"
  | "usage"
  | "idle"
  | "session_end";

export type Severity = "none" | "info" | "warn" | "high" | "critical";
export type SessionStatus = "working" | "waiting" | "idle" | "ended";
export type AttentionStatus = "open" | "resolved" | "dismissed";

export interface AgentEvent {
  id: string;
  session_id: string;
  agent: string;
  parent_id?: string | null;
  ts: number;
  kind: EventKind;
  summary: string;
  /** Full payload, or only small flags (`light: 1`) in list responses. */
  payload: Record<string, unknown>;
  severity: Severity;
  seq: number;
}

export interface EventDetail {
  event: AgentEvent;
  result: AgentEvent | null;
}

export interface Session {
  id: string;
  agent: string;
  agent_version: string | null;
  model: string | null;
  cwd: string | null;
  git_branch: string | null;
  title: string | null;
  source_path: string | null;
  status: SessionStatus;
  started_at: number;
  last_event_at: number;
  event_count: number;
  tokens_in: number;
  tokens_out: number;
  cache_read: number;
  cache_write: number;
  context_tokens: number;
  open_attention: number;
}

export interface Attention {
  id: string;
  session_id: string;
  event_id: string;
  agent: string;
  rule_id: string;
  severity: Severity;
  title: string;
  detail: string;
  ts: number;
  status: AttentionStatus;
  auto_resolve: boolean;
}

export interface SearchHit {
  event: AgentEvent;
  snippet: string;
}

export interface UsageRow {
  day: string;
  agent: string;
  model: string;
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
}

export interface ActivityRow {
  t: number;
  agent: string;
  kind: EventKind;
  n: number;
}

export interface AgentInfo {
  id: string;
  name: string;
  detected: boolean;
}

export interface EventRef {
  id: string;
  ts: number;
  kind: EventKind;
  summary: string;
  severity: Severity;
}

export interface Turn {
  prompt: EventRef | null;
  start: number;
  end: number;
  commands: number;
  failed: number;
  edits: number;
  tools: number;
  errors: number;
  flagged: number;
  files: string[];
  outcome: EventRef | null;
  finished: boolean;
}

export interface FileStat {
  path: string;
  edits: number;
  added: number;
  removed: number;
  created: boolean;
  last_ts: number;
}

export interface SessionSummary {
  counts: Partial<Record<EventKind, number>>;
  turns: Turn[];
  turn_count: number;
  files: FileStat[];
  tools: { name: string; n: number }[];
  commands: number;
  failed_commands: number;
  issues: EventRef[];
  subagents: EventRef[];
  outcome: EventRef | null;
  last_prompt: EventRef | null;
}

export type LiveMessage =
  | { type: "event"; data: AgentEvent }
  | { type: "session"; data: Session }
  | { type: "attention"; data: Attention }
  | { type: "resync" };
