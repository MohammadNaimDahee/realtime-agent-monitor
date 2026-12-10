import type { AgentEvent, AgentInfo, Attention, SearchHit, Session, UsageRow } from "./types";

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

export const api = {
  sessions: () => get<Session[]>("/api/sessions?limit=500"),
  events: (id: string, before?: number) =>
    get<AgentEvent[]>(`/api/sessions/${encodeURIComponent(id)}/events?limit=1000${before ? `&before=${before}` : ""}`),
  attention: (status: "open" | "all" = "open") => get<Attention[]>(`/api/attention?status=${status}&limit=500`),
  setAttention: (id: string, action: "dismiss" | "resolve" | "reopen") =>
    post<Attention>(`/api/attention/${encodeURIComponent(id)}/${action}`),
  dismissAll: () => post<{ dismissed: number }>("/api/attention/dismiss-all"),
  search: (q: string) => get<SearchHit[]>(`/api/search?q=${encodeURIComponent(q)}&limit=200`),
  usage: (days: number) => get<UsageRow[]>(`/api/usage?days=${days}`),
  agents: () => get<AgentInfo[]>("/api/agents"),
};
