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
  enabled: boolean;
}

export interface SubagentOption {
  name: string;
  /** Events recorded for it. */
  events: number;
  /** Defined by the user (e.g. ~/.claude/agents/<name>.md). */
  defined: boolean;
  monitored: boolean;
}

export interface AgentSettings extends AgentInfo {
  /** Where its logs are read from (home shown as ~). */
  log_roots: string[];
  sessions: number;
  events: number;
  subagents: SubagentOption[];
}

export interface ProjectOption {
  path: string;
  display: string;
  sessions: number;
  events: number;
  agents: string[];
  last: number;
  monitored: boolean;
  /** Excluded by its own entry (not by a parent folder). */
  excluded_by_rule: boolean;
  /** Agents and subagents switched off inside this project. */
  rules: number;
}

export interface ModelOption {
  agent: string;
  model: string;
  sessions: number;
  events: number;
  monitored: boolean;
}

export type ScopeKind = "agent" | "subagent" | "project" | "model" | "session";

export interface Settings {
  agents: AgentSettings[];
  projects: ProjectOption[];
  models: ModelOption[];
  muted_sessions: Session[];
  muted_ids: string[];
  version: string;
  port: number;
  notifications: NotificationSettings;
  approvals: ApprovalSettings;
  import_days: number;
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
  /** Tools the main agent used in this turn, most used first. */
  tool_usage: ToolCount[];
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
  subagent_runs: SubagentRun[];
  /** Messages between the session's agents, oldest first (absent from older daemons). */
  messages?: AgentMessage[];
  outcome: EventRef | null;
  last_prompt: EventRef | null;
}

/** A message one agent of a session sent another (launches and final reports are on the runs). */
export interface AgentMessage {
  /** The event that carries it: load it for the full text. */
  id: string;
  ts: number;
  /** Sender run id; `null` is the main agent. */
  from: string | null;
  /** Recipient run id, or the name the sender used; `null` is the main agent. */
  to: string | null;
  summary: string;
  /** The sender's final report, delivered as a message. */
  handback: boolean;
}

export type LiveMessage =
  | { type: "event"; data: AgentEvent }
  | { type: "session"; data: Session }
  | { type: "attention"; data: Attention }
  | { type: "resync" };

/** One run of a subagent inside a session (e.g. an Explore agent launched by the main agent). */
export interface SubagentRun {
  id: string;
  name: string;
  description: string | null;
  /** Event id of the main agent's launch call. */
  launch: string | null;
  /** The run that launched this one; `null` (or absent) when the main agent did. */
  parent?: string | null;
  start: number;
  end: number;
  events: number;
  commands: number;
  failed: number;
  edits: number;
  tools: number;
  errors: number;
  flagged: number;
  files: string[];
  outcome: EventRef | null;
  /** Tools it used, most used first. */
  tool_usage: ToolCount[];
}

/** Tools available in a session, from the agent's logs (`null`: not recorded). */
export interface SessionTools {
  main: string[];
  /** Per subagent run id. */
  runs: Record<string, string[]>;
}

export interface ToolCount {
  name: string;
  n: number;
}

/** Subagent launches per session id. */
export type SubagentCounts = Record<string, { n: number; last: number }>;

/** One project's agents and subagents, and whether each is monitored there. */
export interface ProjectSettings {
  path: string;
  excluded: boolean;
  agents: {
    id: string;
    name: string;
    sessions: number;
    events: number;
    global_on: boolean;
    off_here: boolean;
    monitored: boolean;
    subagents: {
      name: string;
      /** project: defined in the project's own agents folder; user: defined for the user; seen: only seen in its logs. */
      source: "project" | "user" | "seen";
      events: number;
      global_on: boolean;
      off_here: boolean;
      monitored: boolean;
    }[];
  }[];
}

/** Desktop notification choices (Settings → Notifications). */
export interface NotificationSettings {
  /** Notify when something needs you: approvals, risky commands, secret files. */
  enabled: boolean;
  /** Also notify when an agent finishes its turn. */
  on_finish: boolean;
  /** Started with `--no-notify`: choices are saved but nothing is shown. */
  disabled_by_flag: boolean;
  /** Desktop notifications exist on this OS (macOS, Linux today). */
  supported: boolean;
  /** "Run /compact" reminder threshold in tokens (0: off). */
  context_alert: number;
  context_choices: number[];
}

/** A remote notification channel. Credentials are never sent to the dashboard: only masked. */
export type RemoteChannel = "ntfy" | "webhook" | "slack" | "discord";

export interface RemoteUrlChannel {
  enabled: boolean;
  /** A webhook URL is saved. */
  configured: boolean;
  /** Masked URL (scheme and host, then the last characters). */
  url: string | null;
}

/** Settings → Notifications → Phone & chat (opt-in; sends alerts off this machine). */
export interface RemoteNotificationSettings {
  /** Started with `--no-notify`: choices are saved but nothing is sent. */
  disabled_by_flag: boolean;
  on_finish: boolean;
  /** Send the redacted alert detail, not only its title. */
  details: boolean;
  ntfy: { enabled: boolean; configured: boolean; server: string; topic: string | null; token: string | null };
  webhook: RemoteUrlChannel;
  slack: RemoteUrlChannel;
  discord: RemoteUrlChannel;
}

/** A change to the remote channels. For `url`, `topic` and `token`, `""` removes the saved value. */
export interface RemoteNotificationChange {
  channel?: RemoteChannel;
  enabled?: boolean;
  server?: string;
  topic?: string;
  token?: string;
  url?: string;
  on_finish?: boolean;
  details?: boolean;
}

/** Settings → Approvals: answering permission prompts from the dashboard. */
export interface ApprovalSettings {
  enabled: boolean;
  wait_secs: number;
  wait_choices: number[];
  /** Whether `fleetperch init` added the PermissionRequest hook to Claude Code. */
  hook_installed: boolean;
}

/** A permission prompt waiting for an answer. */
export interface PendingApproval {
  /** Id of the permission_request event (and of its inbox item). */
  id: string;
  session_id: string;
  agent: string;
  tool: string;
  input: unknown;
  /** Claude Code's suggested "always allow" rules. */
  suggestions: Record<string, unknown>[];
  subagent: string | null;
  created: number;
  /** When the prompt goes back to the terminal. */
  expires: number;
}
