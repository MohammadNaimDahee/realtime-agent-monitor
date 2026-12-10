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
} from "./types";

/** Per-install token, injected by the daemon into the served page. Needed for POSTs. */
function token(): string {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="fleetperch-token"]');
  return meta?.content ?? (import.meta.env.VITE_FLEETPERCH_TOKEN as string | undefined) ?? "";
}

async function get<T>(path: string): Promise<T> {
  const res = await fetch(path, { headers: { accept: "application/json" } });
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return (await res.json()) as T;
}

async function post<T>(path: string): Promise<T> {
  const res = await fetch(path, { method: "POST", headers: { "x-fleetperch-token": token() } });
  if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
  return (await res.json()) as T;
}

const enc = encodeURIComponent;

export const api = {
  sessions: () => get<Session[]>("/api/sessions?limit=500"),
  summary: (id: string) => get<SessionSummary>(`/api/sessions/${enc(id)}/summary`),
  /** Summaries and small flags only. Full content comes from `event()` on demand. */
  events: (id: string, opts: { from?: number; to?: number; limit?: number } = {}) => {
    const q = new URLSearchParams({ light: "1", limit: String(opts.limit ?? 1000) });
    if (opts.from != null) q.set("from", String(opts.from));
    if (opts.to != null) q.set("to", String(opts.to));
    return get<AgentEvent[]>(`/api/sessions/${enc(id)}/events?${q}`);
  },
  event: (id: string) => get<EventDetail>(`/api/events/${enc(id)}`),
  recent: () => get<AgentEvent[]>("/api/events/recent?limit=150"),
  activity: (hours: number, bucketMin: number) => get<ActivityRow[]>(`/api/activity?hours=${hours}&bucket=${bucketMin}`),
  attention: (status: "open" | "all" = "open") => get<Attention[]>(`/api/attention?status=${status}&limit=500`),
  setAttention: (id: string, action: "dismiss" | "resolve" | "reopen") => post<Attention>(`/api/attention/${enc(id)}/${action}`),
  dismissAll: () => post<{ dismissed: number }>("/api/attention/dismiss-all"),
  search: (q: string) => get<SearchHit[]>(`/api/search?q=${enc(q)}&limit=200`),
  usage: (days: number) => get<UsageRow[]>(`/api/usage?days=${days}`),
  agents: () => get<AgentInfo[]>("/api/agents"),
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
