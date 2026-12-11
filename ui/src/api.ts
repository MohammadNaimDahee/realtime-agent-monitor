import type {
  ActivityRow,
  AgentEvent,
  AgentInfo,
  Attention,
  EventDetail,
  SearchHit,
  Session,
  SessionSummary,
  UsageRow,
  Settings,
  ScopeKind,
  SubagentCounts,
  ProjectSettings,
  NotificationSettings,
  SessionTools,
  ApprovalSettings,
  PendingApproval,
  RemoteChannel,
  RemoteNotificationChange,
  RemoteNotificationSettings,
} from "./types";
import { markSignedOut } from "./auth";

/**
 * Every request is authorized by the dashboard cookie (HttpOnly, SameSite=Strict) that
 * `fleetperch open` sets; the page never sees a secret. A 401 means the cookie is missing or
 * stale, and the app switches to the "open with `fleetperch open`" page.
 */
async function request(path: string, init: RequestInit = {}): Promise<Response> {
  const res = await fetch(path, { ...init, credentials: "same-origin" });
  if (res.status === 401) markSignedOut();
  return res;
}

async function get<T>(path: string): Promise<T> {
  const res = await request(path, { headers: { accept: "application/json" } });
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return (await res.json()) as T;
}

async function post<T>(path: string, body?: unknown): Promise<T> {
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["content-type"] = "application/json";
  const res = await request(path, { method: "POST", headers, body: body === undefined ? undefined : JSON.stringify(body) });
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return (await res.json()) as T;
}

/** Like `post`, but a failed request throws the daemon's own `{ error }` message when it sent one. */
async function postExplained<T>(path: string, body: unknown): Promise<T> {
  const res = await request(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!res.ok) {
    const data = (await res.json().catch(() => null)) as { error?: unknown } | null;
    throw new Error(typeof data?.error === "string" ? data.error : `${res.status} ${res.statusText}`);
  }
  return (await res.json()) as T;
}

const enc = encodeURIComponent;

export const api = {
  sessions: () => get<Session[]>("/api/sessions?limit=500"),
  summary: (id: string) => get<SessionSummary>(`/api/sessions/${enc(id)}/summary`),
  /** Download link for one session as Markdown or JSON (same origin, served as an attachment). */
  exportUrl: (id: string, format: "md" | "json") => `/api/sessions/${enc(id)}/export?format=${format}`,
  /** Tools the agent and each subagent run could use (`null` when the logs don't say). */
  sessionTools: (id: string) => get<SessionTools | null>(`/api/sessions/${enc(id)}/tools`),
  /** Summaries and small flags only. Full content comes from `event()` on demand. */
  events: (id: string, opts: { from?: number; to?: number; limit?: number; subagent?: string } = {}) => {
    const q = new URLSearchParams({ light: "1", limit: String(opts.limit ?? 1000) });
    if (opts.subagent) q.set("subagent", opts.subagent);
    if (opts.from != null) q.set("from", String(opts.from));
    if (opts.to != null) q.set("to", String(opts.to));
    return get<AgentEvent[]>(`/api/sessions/${enc(id)}/events?${q}`);
  },
  subagentCounts: () => get<SubagentCounts>("/api/subagents/counts"),
  event: (id: string) => get<EventDetail>(`/api/events/${enc(id)}`),
  recent: () => get<AgentEvent[]>("/api/events/recent?limit=150"),
  activity: (hours: number, bucketMin: number) => get<ActivityRow[]>(`/api/activity?hours=${hours}&bucket=${bucketMin}`),
  attention: (status: "open" | "all" = "open") => get<Attention[]>(`/api/attention?status=${status}&limit=500`),
  setAttention: (id: string, action: "dismiss" | "resolve" | "reopen") => post<Attention>(`/api/attention/${enc(id)}/${action}`),
  dismissAll: () => post<{ dismissed: number }>("/api/attention/dismiss-all"),
  search: (q: string) => get<SearchHit[]>(`/api/search?q=${enc(q)}&limit=200`),
  usage: (days: number) => get<UsageRow[]>(`/api/usage?days=${days}`),
  agents: () => get<AgentInfo[]>("/api/agents"),
  settings: () => get<Settings>("/api/settings"),
  setNotifications: (change: Partial<Pick<NotificationSettings, "enabled" | "on_finish" | "context_alert">>) => post<NotificationSettings>("/api/notifications", change),
  testNotification: () => post<{ ok: boolean }>("/api/notifications/test"),
  remoteNotifications: () => get<RemoteNotificationSettings>("/api/notifications/remote"),
  setRemoteNotifications: (change: RemoteNotificationChange) => postExplained<RemoteNotificationSettings>("/api/notifications/remote", change),
  testRemoteNotification: (channel: RemoteChannel) => postExplained<{ ok: boolean }>("/api/notifications/remote/test", { channel }),
  approvals: () => get<PendingApproval[]>("/api/approvals"),
  /** Answer a waiting permission prompt. `rule`: index of a suggested rule to remember. */
  decide: (id: string, body: { decision: "allow" | "deny" | "answer"; rule?: number; message?: string; answers?: Record<string, string> }) => post<{ ok: boolean }>(`/api/approvals/${enc(id)}`, body),
  setApprovalPrefs: (change: Partial<Pick<ApprovalSettings, "enabled" | "wait_secs">>) => post<ApprovalSettings>("/api/approvals/settings", change),
  /** Monitor (`true`) or stop monitoring an agent, subagent (`agent/name`), project folder, model or session. */
  setScope: (kind: ScopeKind, value: string, monitored: boolean, project?: string) => post<unknown>("/api/scope", { kind, value, monitored, project }),
  /** Permanently delete what was recorded for one scope entry. */
  purge: (kind: ScopeKind, value: string, project?: string) => post<{ sessions_removed: number; events_removed: number }>("/api/scope/purge", { kind, value, project }),
  /** Agents and subagents of one project folder, and whether each is monitored there. */
  projectSettings: (path: string) => get<ProjectSettings>(`/api/settings/project?path=${enc(path)}`),
};

/** Query keys shared by views and the live socket. */
export const keys = {
  sessions: ["sessions"] as const,
  summary: (id: string) => ["summary", id] as const,
  events: (id: string) => ["events", id] as const,
  event: (id: string) => ["event", id] as const,
  recent: ["recent"] as const,
  /** The overview keeps one week of hourly buckets and derives everything else from it. */
  activity: ["activity", 168, 60] as const,
  attentionOpen: ["attention", "open"] as const,
};
