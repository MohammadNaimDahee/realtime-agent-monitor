import type { EventKind, Session, SessionStatus, Severity } from "./types";

/** Fixed categorical order (validated for color-vision deficiency): stacks always render in it. */
export const AGENT_ORDER = ["copilot", "claude-code", "codex", "opencode", "cursor", "aider"];

const AGENTS: Record<string, { name: string; short: string }> = {
  "claude-code": { name: "Claude Code", short: "CC" },
  codex: { name: "Codex CLI", short: "CX" },
  opencode: { name: "OpenCode", short: "OC" },
  copilot: { name: "GitHub Copilot", short: "GH" },
  gemini: { name: "Gemini CLI", short: "GM" },
  cursor: { name: "Cursor", short: "CU" },
  aider: { name: "Aider", short: "AI" },
};

/** Agents with their own validated color; every other agent uses the neutral one. */
const COLORED = new Set(AGENT_ORDER);

export const agentColor = (id: string) => (COLORED.has(id) ? `var(--agent-${id})` : "var(--agent-other)");

/** Agents started with `fleetperch run` have ids like `run:aider`. */
export const RUN_PREFIX = "run:";

export function agentInfo(id: string) {
  const a = AGENTS[id];
  if (!a && id.startsWith(RUN_PREFIX)) {
    const name = id.slice(RUN_PREFIX.length);
    return { id, name: `${name} (run)`, short: name.slice(0, 2).toUpperCase(), color: agentColor(id) };
  }
  return { id, name: a?.name ?? id, short: a?.short ?? id.slice(0, 2).toUpperCase(), color: agentColor(id) };
}

export function sortAgents(ids: Iterable<string>): string[] {
  const rank = (id: string) => {
    const i = AGENT_ORDER.indexOf(id);
    return i < 0 ? 99 : i;
  };
  return [...new Set(ids)].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

/** Working but silent for a while usually means it is stuck or the agent was closed. */
const QUIET_MS = 5 * 60 * 1000;

export type DisplayStatus = SessionStatus | "quiet";

export function displayStatus(s: Session, now: number): DisplayStatus {
  if (s.status === "working" && now - s.last_event_at > QUIET_MS) return "quiet";
  return s.status;
}

export const isActive = (st: DisplayStatus) => st === "working" || st === "waiting";

export const STATUS_STYLE: Record<DisplayStatus, { label: string; dot: string; text: string; pulse: boolean }> = {
  waiting: { label: "Needs you", dot: "bg-warn", text: "text-warn-fg", pulse: true },
  working: { label: "Working", dot: "bg-accent", text: "text-accent-fg", pulse: true },
  idle: { label: "Finished", dot: "bg-good", text: "text-good-fg", pulse: false },
  quiet: { label: "Quiet", dot: "bg-fg-3", text: "text-fg-2", pulse: false },
  ended: { label: "Ended", dot: "bg-fg-3/60", text: "text-fg-3", pulse: false },
};

export const SEVERITY_STYLE: Record<Severity, { label: string; text: string; soft: string; bar: string }> = {
  critical: { label: "Critical", text: "text-crit-fg", soft: "bg-crit/10 border-crit/35", bar: "bg-crit" },
  high: { label: "High", text: "text-serious-fg", soft: "bg-serious/10 border-serious/35", bar: "bg-serious" },
  warn: { label: "Warning", text: "text-warn-fg", soft: "bg-warn/10 border-warn/30", bar: "bg-warn" },
  info: { label: "Info", text: "text-accent-fg", soft: "bg-accent/8 border-accent/25", bar: "bg-accent" },
  none: { label: "", text: "text-fg-2", soft: "border-line", bar: "bg-fg-3" },
};

export const SEVERITY_RANK: Record<Severity, number> = { none: 0, info: 1, warn: 2, high: 3, critical: 4 };

export const KIND_LABEL: Record<EventKind, string> = {
  session_start: "Session start",
  prompt: "Prompt",
  assistant_message: "Message",
  thinking: "Thinking",
  tool_call: "Tool",
  tool_result: "Result",
  command_exec: "Command",
  file_edit: "Edit",
  mcp_call: "MCP",
  subagent_start: "Subagent",
  subagent_stop: "Subagent done",
  permission_request: "Approval",
  error: "Error",
  usage: "Usage",
  idle: "Finished",
  session_end: "Session end",
};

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

export function duration(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m ${s % 60 ? `${s % 60}s` : ""}`.trim();
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ${m % 60 ? `${m % 60}m` : ""}`.trim();
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}

export const absTime = (ts: number) => new Date(ts).toLocaleString();
export const clock = (ts: number) => new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
export const clockSec = (ts: number) => new Date(ts).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });

/** Compact counts: 1,284 / 12.9K / 4.2M. */
export function compact(n: number): string {
  // Pick the unit after rounding, so 999_960 reads "1M", not "1000K".
  const fmt = (v: number) => v.toFixed(1).replace(/\.0$/, "");
  if (Math.abs(n) >= 1e4) {
    for (const [div, unit] of [[1e3, "K"], [1e6, "M"], [1e9, "B"]] as const) {
      const r = Number(fmt(n / div));
      if (Math.abs(r) < 1000 || unit === "B") return `${fmt(n / div)}${unit}`;
    }
  }
  return n.toLocaleString();
}
export const tokens = compact;

export const basename = (p: string | null | undefined) => (p ? (p.replace(/[\\/]+$/, "").split(/[\\/]/).pop() ?? p) : "");
export const dirname = (p: string) => {
  const parts = p.replace(/[\\/]+$/, "").split(/[\\/]/);
  parts.pop();
  return parts.join("/");
};

/** Shorten a path for display: project-relative when inside cwd, `~` for home. */
export function shortPath(p: string, cwd?: string | null): string {
  if (cwd && p.startsWith(cwd + "/")) return p.slice(cwd.length + 1);
  return p.replace(/^\/(Users|home)\/[^/]+/, "~");
}

export function str(v: unknown): string {
  return typeof v === "string" ? v : v == null ? "" : JSON.stringify(v, null, 2);
}

export const sessionTitle = (s: Pick<Session, "title" | "cwd" | "id">) => s.title || basename(s.cwd) || s.id.slice(0, 8);

export function localDay(ts: number): string {
  const d = new Date(ts);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
