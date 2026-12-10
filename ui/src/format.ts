import type { Session, SessionStatus, Severity } from "./types";

export const AGENTS: Record<string, { name: string; color: string; short: string }> = {
  "claude-code": { name: "Claude Code", color: "bg-orange-500", short: "CC" },
  codex: { name: "Codex CLI", color: "bg-emerald-500", short: "CX" },
  opencode: { name: "OpenCode", color: "bg-violet-500", short: "OC" },
  copilot: { name: "GitHub Copilot", color: "bg-sky-500", short: "GH" },
};

export const agentInfo = (id: string) => AGENTS[id] ?? { name: id, color: "bg-slate-500", short: id.slice(0, 2).toUpperCase() };

/** Working but silent for a while usually means it is stuck or the agent was closed. */
const QUIET_MS = 5 * 60 * 1000;

export type DisplayStatus = SessionStatus | "quiet";

export function displayStatus(s: Session, now: number): DisplayStatus {
  if (s.status === "working" && now - s.last_event_at > QUIET_MS) return "quiet";
  return s.status;
}

export const STATUS_STYLE: Record<DisplayStatus, { label: string; dot: string; text: string }> = {
  working: { label: "Working", dot: "bg-sky-400 animate-pulse", text: "text-sky-300" },
  waiting: { label: "Needs you", dot: "bg-amber-400 animate-pulse", text: "text-amber-300" },
  idle: { label: "Finished", dot: "bg-emerald-400", text: "text-emerald-300" },
  quiet: { label: "Quiet", dot: "bg-slate-500", text: "text-slate-400" },
  ended: { label: "Ended", dot: "bg-slate-600", text: "text-slate-500" },
};

export const SEVERITY_STYLE: Record<Severity, string> = {
  none: "border-slate-700 text-slate-300",
  info: "border-emerald-700/60 bg-emerald-950/40 text-emerald-200",
  warn: "border-yellow-700/60 bg-yellow-950/40 text-yellow-200",
  high: "border-amber-600/70 bg-amber-950/50 text-amber-100",
  critical: "border-red-600/80 bg-red-950/60 text-red-100",
};

export const SEVERITY_RANK: Record<Severity, number> = { none: 0, info: 1, warn: 2, high: 3, critical: 4 };

export function relTime(ts: number, now: number): string {
  const s = Math.max(0, Math.round((now - ts) / 1000));
  if (s < 10) return "just now";
  if (s < 60) return `${s}s ago`;
  const m = Math.round(s / 60);
  if (m < 60) return `${m}m ago`;
  const h = Math.round(m / 60);
  if (h < 24) return `${h}h ago`;
  const d = Math.round(h / 24);
  return `${d}d ago`;
}

export const absTime = (ts: number) => new Date(ts).toLocaleString();
export const clock = (ts: number) => new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

export function tokens(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}k`;
  return String(n);
}

export const basename = (p: string | null | undefined) => (p ? p.replace(/\/+$/, "").split(/[\\/]/).pop() ?? p : "");

export function str(v: unknown): string {
  return typeof v === "string" ? v : v == null ? "" : JSON.stringify(v, null, 2);
}
