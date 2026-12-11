// Agent graph model: who launched whom and who talked to whom in one session, laid out
// left to right by launch depth. Pure functions, so the layout is cheap to recompute on every
// live summary refresh.

import { displayStatus } from "./format";
import type { AgentMessage, Session, SessionSummary, SubagentRun } from "./types";

export const MAIN = "main";

export type NodeStatus = "running" | "error" | "flagged" | "done";

export const STATUS_LABEL: Record<NodeStatus, string> = { running: "Running", error: "Errors", flagged: "Flagged", done: "Done" };

/** A run still has no report and was active in the last two minutes of a working session. */
export function runActive(r: SubagentRun, s: Session, now: number) {
  return !r.outcome && displayStatus(s, now) === "working" && now - r.end < 120_000;
}

export function runStatus(r: SubagentRun, s: Session, now: number): NodeStatus {
  if (runActive(r, s, now)) return "running";
  if (r.failed || r.errors) return "error";
  if (r.flagged) return "flagged";
  return "done";
}

export type GraphNode = {
  id: string;
  kind: "main" | "run" | "group" | "external";
  label: string;
  /** Runs this node stands for: one for a run, several for a collapsed group. */
  runs: SubagentRun[];
  status: NodeStatus;
  /** Per-status run counts (groups). */
  tally: Record<NodeStatus, number>;
  depth: number;
  x: number;
  y: number;
  w: number;
  h: number;
  /** For groups: the key to expand it. */
  groupKey?: string;
};

export type EdgeKind = "launch" | "return" | "message";

/** One thing that travelled along an edge: a task, a report or a message. */
export type EdgeItem = { eventId: string | null; ts: number; text: string; run?: SubagentRun; message?: AgentMessage };

export type GraphEdge = {
  id: string;
  kind: EdgeKind;
  from: string;
  to: string;
  items: EdgeItem[];
};

export type Graph = { nodes: GraphNode[]; edges: GraphEdge[]; width: number; height: number };

/** Runs of one subagent type under one parent collapse into a group from this many on. */
export const GROUP_MIN = 5;
export const NODE_W = 200;
export const NODE_H = 46;
const MAIN_W = 220;
const MAIN_H = 58;
const COL_GAP = 120;
const ROW_GAP = 18;
const MAX_PER_COL = 12;

const emptyTally = (): Record<NodeStatus, number> => ({ running: 0, error: 0, flagged: 0, done: 0 });

/** The worst status first: running needs watching, then errors, then flags. */
function groupStatus(t: Record<NodeStatus, number>): NodeStatus {
  return t.running ? "running" : t.error ? "error" : t.flagged ? "flagged" : "done";
}

export function buildGraph(s: Session, sm: SessionSummary, now: number, expanded: ReadonlySet<string>, mainLabel: string): Graph {
  const runs = sm.subagent_runs;
  const byId = new Map(runs.map((r) => [r.id, r]));
  const parentOf = (r: SubagentRun) => (r.parent && byId.has(r.parent) && r.parent !== r.id ? r.parent : MAIN);

  // Group runs of the same type under the same parent when there are many of them.
  const siblings = new Map<string, SubagentRun[]>();
  for (const r of runs) {
    const k = `${parentOf(r)}\u0000${r.name}`;
    const list = siblings.get(k) ?? [];
    list.push(r);
    siblings.set(k, list);
  }
  const rep = new Map<string, string>();
  const nodes = new Map<string, GraphNode>();
  const node = (n: Omit<GraphNode, "x" | "y" | "depth" | "w" | "h"> & Partial<Pick<GraphNode, "w" | "h">>) => {
    const full: GraphNode = { x: 0, y: 0, depth: 0, w: NODE_W, h: NODE_H, ...n };
    nodes.set(n.id, full);
    return full;
  };
  const mainStatus = displayStatus(s, now);
  node({ id: MAIN, kind: "main", label: mainLabel, runs: [], status: mainStatus === "working" ? "running" : sm.issues.some((i) => i.severity === "critical" || i.severity === "high") ? "flagged" : "done", tally: emptyTally(), w: MAIN_W, h: MAIN_H });
  for (const [k, list] of siblings) {
    const groupKey = k;
    if (list.length >= GROUP_MIN && !expanded.has(groupKey)) {
      const id = `group:${k}`;
      const tally = emptyTally();
      for (const r of list) tally[runStatus(r, s, now)]++;
      node({ id, kind: "group", label: list[0]!.name, runs: list, status: groupStatus(tally), tally, groupKey });
      for (const r of list) rep.set(r.id, id);
    } else {
      for (const r of list) {
        const st = runStatus(r, s, now);
        const tally = emptyTally();
        tally[st] = 1;
        node({ id: r.id, kind: "run", label: r.name, runs: [r], status: st, tally, groupKey: list.length >= GROUP_MIN ? groupKey : undefined });
        rep.set(r.id, r.id);
      }
    }
  }
  const repOf = (runId: string | null | undefined) => (runId ? (rep.get(runId) ?? MAIN) : MAIN);

  // Edges, merged per (kind, from, to).
  const edges = new Map<string, GraphEdge>();
  const add = (kind: EdgeKind, from: string, to: string, item: EdgeItem) => {
    if (from === to) return;
    const id = `${kind}:${from}->${to}`;
    const e = edges.get(id) ?? { id, kind, from, to, items: [] };
    e.items.push(item);
    edges.set(id, e);
  };
  for (const r of runs) {
    const p = repOf(parentOf(r) === MAIN ? null : parentOf(r));
    const c = repOf(r.id);
    add("launch", p, c, { eventId: r.launch, ts: r.start, text: r.description ?? "", run: r });
    if (r.outcome) add("return", c, p, { eventId: r.outcome.id, ts: r.outcome.ts, text: r.outcome.summary, run: r });
  }
  // A recipient named by type rather than run id: the latest run of that type before the message.
  const byName = (name: string, ts: number) => {
    let best: SubagentRun | undefined;
    for (const r of runs) if (r.name === name && r.start <= ts && (!best || r.start > best.start)) best = r;
    return best;
  };
  for (const m of sm.messages ?? []) {
    const sender = m.from ? byId.get(m.from) : undefined;
    // A report delivered as a message is the return edge; skip it when the run's own report
    // already draws one.
    if (m.handback && sender?.outcome) continue;
    const from = m.from ? (byId.has(m.from) ? repOf(m.from) : external(m.from)) : MAIN;
    let to: string;
    if (m.to == null) to = MAIN;
    else if (byId.has(m.to)) to = repOf(m.to);
    else {
      const named = byName(m.to, m.ts);
      to = named ? repOf(named.id) : external(m.to);
    }
    add(m.handback ? "return" : "message", from, to, { eventId: m.id, ts: m.ts, text: m.summary, run: sender, message: m });
  }
  function external(name: string) {
    const id = `ext:${name}`;
    if (!nodes.has(id)) node({ id, kind: "external", label: name, runs: [], status: "done", tally: emptyTally() });
    return id;
  }

  // Depth: launch edges from the main agent outward.
  const children = new Map<string, string[]>();
  for (const e of edges.values()) {
    if (e.kind !== "launch") continue;
    const list = children.get(e.from) ?? [];
    list.push(e.to);
    children.set(e.from, list);
  }
  const depth = new Map<string, number>([[MAIN, 0]]);
  const queue = [MAIN];
  while (queue.length) {
    const id = queue.shift()!;
    for (const c of children.get(id) ?? []) {
      if (depth.has(c)) continue;
      depth.set(c, depth.get(id)! + 1);
      queue.push(c);
    }
  }
  let maxDepth = 0;
  for (const d of depth.values()) maxDepth = Math.max(maxDepth, d);
  for (const n of nodes.values()) {
    if (!depth.has(n.id)) depth.set(n.id, n.kind === "external" ? maxDepth + 1 : 1);
    n.depth = depth.get(n.id)!;
  }

  // Columns: one per depth, wrapped every MAX_PER_COL nodes, ordered by start time.
  const start = (n: GraphNode) => (n.runs.length ? Math.min(...n.runs.map((r) => r.start)) : Number.MAX_SAFE_INTEGER);
  const layers = new Map<number, GraphNode[]>();
  for (const n of nodes.values()) {
    const l = layers.get(n.depth) ?? [];
    l.push(n);
    layers.set(n.depth, l);
  }
  const columns: GraphNode[][] = [];
  for (const d of [...layers.keys()].sort((a, b) => a - b)) {
    const l = layers.get(d)!.sort((a, b) => start(a) - start(b) || a.label.localeCompare(b.label));
    for (let i = 0; i < l.length; i += MAX_PER_COL) columns.push(l.slice(i, i + MAX_PER_COL));
  }
  const colHeight = (c: GraphNode[]) => c.reduce((h, n) => h + n.h, 0) + ROW_GAP * (c.length - 1);
  const height = Math.max(...columns.map(colHeight));
  let x = 0;
  for (const c of columns) {
    let y = (height - colHeight(c)) / 2;
    const w = Math.max(...c.map((n) => n.w));
    for (const n of c) {
      n.x = x;
      n.y = y;
      y += n.h + ROW_GAP;
    }
    x += w + COL_GAP;
  }
  return { nodes: [...nodes.values()], edges: [...edges.values()], width: Math.max(0, x - COL_GAP), height };
}

/** The text an edge carries, read from the full event: the task prompt, the report or the message. */
export function eventText(ev: { kind: string; summary: string; payload: Record<string, unknown> }): string {
  const p = ev.payload;
  const input = (p.input && typeof p.input === "object" ? p.input : {}) as Record<string, unknown>;
  const pick = (...v: unknown[]) => v.find((x): x is string => typeof x === "string" && x.trim() !== "");
  return stripAnsi(pick(input.prompt, input.message, input.content, input.description, p.text, p.message) ?? ev.summary);
}

// eslint-disable-next-line no-control-regex
const ANSI = /\u001b\[[0-9;?]*[ -/]*[@-~]|\u001b[\]PX^_][^\u001b\u0007]*(?:\u0007|\u001b\\)/g;
export const stripAnsi = (t: string) => t.replace(ANSI, "");
