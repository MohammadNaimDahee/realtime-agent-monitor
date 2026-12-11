import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { Bot, CheckCircle2, ChevronsDownUp, ChevronsUpDown, ExternalLink, Loader2, Maximize2, MessageSquare, Minus, Plus, ShieldAlert, Users, X, XCircle } from "lucide-react";
import { api, keys } from "../api";
import { agentInfo, absTime, clock, duration, displayStatus, STATUS_STYLE, type DisplayStatus } from "../format";
import { buildGraph, eventText, MAIN, runStatus, STATUS_LABEL, stripAnsi, type EdgeItem, type EdgeKind, type GraphEdge, type GraphNode, type NodeStatus } from "../graph";
import type { Session, SessionSummary, SubagentRun } from "../types";
import { Button, cx, Tag } from "./ui";

type Selection = { type: "node"; id: string } | { type: "edge"; id: string } | null;
type View = { k: number; x: number; y: number };

const PAD = 40;
const MIN_K = 0.15;
const MAX_K = 2.5;

const STATUS_ICON: Record<NodeStatus, typeof CheckCircle2> = { running: Loader2, error: XCircle, flagged: ShieldAlert, done: CheckCircle2 };
const STATUS_TEXT: Record<NodeStatus, string> = { running: "text-accent-fg", error: "text-crit-fg", flagged: "text-warn-fg", done: "text-good-fg" };
const STATUS_FILL: Record<NodeStatus, string> = { running: "fill-accent-fg", error: "fill-crit-fg", flagged: "fill-warn-fg", done: "fill-good-fg" };
const MAIN_FILL: Record<DisplayStatus, string> = { waiting: "fill-warn-fg", working: "fill-accent-fg", idle: "fill-good-fg", quiet: "fill-fg-2", ended: "fill-fg-3" };
const STATUS_STROKE: Record<NodeStatus, string> = { running: "stroke-accent", error: "stroke-crit", flagged: "stroke-warn", done: "stroke-line-strong" };

const EDGE_STYLE: Record<EdgeKind, { stroke: string; fill: string; dash?: string; marker: string; label: string }> = {
  launch: { stroke: "stroke-fg-3", fill: "fill-fg-3", marker: "launch", label: "Task" },
  return: { stroke: "stroke-good", fill: "fill-good", dash: "5 4", marker: "return", label: "Report" },
  message: { stroke: "stroke-accent", fill: "fill-accent", marker: "message", label: "Message" },
};

const clip = (t: string, n: number) => (t.length > n ? `${t.slice(0, n - 1)}…` : t);

/**
 * Node-link diagram of the main agent and its subagent runs: tasks going out, reports coming
 * back and messages between agents. Pan by dragging, zoom with the wheel or the buttons.
 */
export function AgentGraph({ s, sm, now, onOpenRun }: { s: Session; sm: SessionSummary; now: number; onOpenRun: (run: SubagentRun) => void }) {
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(() => new Set());
  const [sel, setSel] = useState<Selection>(null);
  const [hover, setHover] = useState<{ node?: GraphNode; edge?: GraphEdge; x: number; y: number } | null>(null);
  const mainLabel = agentInfo(s.agent).name;
  const g = useMemo(() => buildGraph(s, sm, now, expanded, mainLabel), [s, sm, now, expanded, mainLabel]);
  const byId = useMemo(() => new Map(g.nodes.map((n) => [n.id, n])), [g]);

  const wrap = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  const [view, setView] = useState<View>({ k: 1, x: 0, y: 0 });
  // Set once the user pans or zooms; until then the graph keeps fitting itself as it grows.
  const manual = useRef(false);

  useLayoutEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const ro = new ResizeObserver(([e]) => e && setSize({ w: e.contentRect.width, h: e.contentRect.height }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const fit = useCallback(() => {
    const bw = g.width + PAD * 2;
    const bh = g.height + PAD * 2;
    const k = Math.max(MIN_K, Math.min(1.1, size.w / bw, size.h / bh));
    setView({ k, x: (size.w - g.width * k) / 2, y: (size.h - g.height * k) / 2 });
  }, [g.width, g.height, size]);

  // Fit whenever the size or the graph changes, until the user has panned or zoomed: then their
  // view survives live updates.
  useEffect(() => {
    if (manual.current || size.w === 0) return;
    fit();
  }, [fit, size.w]);
  const refit = useCallback(() => {
    manual.current = false;
    fit();
  }, [fit]);

  const zoomAt = useCallback((factor: number, px: number, py: number) => {
    manual.current = true;
    setView((v) => {
      const k = Math.min(MAX_K, Math.max(MIN_K, v.k * factor));
      return { k, x: px - ((px - v.x) * k) / v.k, y: py - ((py - v.y) * k) / v.k };
    });
  }, []);

  // Wheel zoom needs a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const el = wrap.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      zoomAt(Math.exp(-e.deltaY * (e.ctrlKey ? 0.01 : 0.0015)), e.clientX - r.left, e.clientY - r.top);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [zoomAt]);

  const drag = useRef<{ x: number; y: number; vx: number; vy: number; moved: boolean } | null>(null);
  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0 || (e.target as Element).closest("[data-hit]")) return;
    drag.current = { x: e.clientX, y: e.clientY, vx: view.x, vy: view.y, moved: false };
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const dx = e.clientX - d.x;
    const dy = e.clientY - d.y;
    if (Math.abs(dx) + Math.abs(dy) > 3) d.moved = manual.current = true;
    if (d.moved) setView((v) => ({ ...v, x: d.vx + dx, y: d.vy + dy }));
  };
  const onPointerUp = () => {
    const d = drag.current;
    drag.current = null;
    if (d && !d.moved) setSel(null);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.target !== e.currentTarget) return;
    const step = 60;
    const k: Record<string, () => void> = {
      "+": () => zoomAt(1.2, size.w / 2, size.h / 2),
      "=": () => zoomAt(1.2, size.w / 2, size.h / 2),
      "-": () => zoomAt(1 / 1.2, size.w / 2, size.h / 2),
      "0": refit,
      ArrowLeft: () => setView((v) => ({ ...v, x: v.x + step })),
      ArrowRight: () => setView((v) => ({ ...v, x: v.x - step })),
      ArrowUp: () => setView((v) => ({ ...v, y: v.y + step })),
      ArrowDown: () => setView((v) => ({ ...v, y: v.y - step })),
    };
    const f = k[e.key];
    if (f) {
      e.preventDefault();
      if (e.key.startsWith("Arrow")) manual.current = true;
      f();
    }
  };

  const toggleGroup = (key: string) => {
    // The graph changes size: fit it again once it is laid out.
    manual.current = false;
    setExpanded((cur) => {
      const next = new Set(cur);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const hoverAt = (e: React.PointerEvent | React.FocusEvent, item: { node?: GraphNode; edge?: GraphEdge }) => {
    const r = wrap.current?.getBoundingClientRect();
    if (!r) return;
    if ("clientX" in e) setHover({ ...item, x: e.clientX - r.left, y: e.clientY - r.top });
  };

  const selNode = sel?.type === "node" ? byId.get(sel.id) : undefined;
  const selEdge = sel?.type === "edge" ? g.edges.find((e) => e.id === sel.id) : undefined;
  // A selection that disappeared (a group expanded, a run regrouped) is dropped.
  useEffect(() => {
    if (sel && !selNode && !selEdge) setSel(null);
  }, [sel, selNode, selEdge]);

  const related = useMemo(() => {
    if (!sel) return null;
    if (sel.type === "edge") {
      const e = g.edges.find((x) => x.id === sel.id);
      return e ? new Set([e.from, e.to, e.id]) : null;
    }
    const set = new Set<string>([sel.id]);
    for (const e of g.edges) if (e.from === sel.id || e.to === sel.id) set.add(e.id).add(e.from).add(e.to);
    return set;
  }, [sel, g.edges]);

  const titleId = useId();
  const counts = { runs: sm.subagent_runs.length, messages: g.edges.filter((e) => e.kind === "message").reduce((n, e) => n + e.items.length, 0) };

  return (
    <div className="flex h-full min-h-0">
      <div className="relative min-w-0 flex-1">
        <div
          ref={wrap}
          role="group"
          aria-labelledby={titleId}
          tabIndex={0}
          onKeyDown={onKey}
          className="absolute inset-0 cursor-grab touch-none select-none overflow-hidden bg-sunken/40 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent active:cursor-grabbing"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={() => (drag.current = null)}
        >
          <p id={titleId} className="sr-only">
            Graph of {mainLabel} and {counts.runs} subagent runs. Tab to a node or edge and press Enter for details. Arrow keys pan, plus and minus zoom, 0 fits the graph.
          </p>
          <svg width={size.w} height={size.h} className="block">
            <defs>
              {(Object.keys(EDGE_STYLE) as EdgeKind[]).map((k) => (
                <marker key={k} id={`fp-arrow-${k}`} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="9" markerHeight="9" markerUnits="userSpaceOnUse" orient="auto-start-reverse">
                  <path d="M0 0L10 5L0 10z" className={EDGE_STYLE[k].fill} />
                </marker>
              ))}
            </defs>
            <g transform={`translate(${view.x} ${view.y}) scale(${view.k})`}>
              {g.edges.map((e) => (
                <Edge
                  key={e.id}
                  e={e}
                  a={byId.get(e.from)!}
                  b={byId.get(e.to)!}
                  dim={!!related && !related.has(e.id)}
                  selected={sel?.type === "edge" && sel.id === e.id}
                  onSelect={() => setSel({ type: "edge", id: e.id })}
                  onHover={(ev) => (ev ? hoverAt(ev, { edge: e }) : setHover(null))}
                />
              ))}
              {g.nodes.map((n) => (
                <Node
                  key={n.id}
                  n={n}
                  s={s}
                  now={now}
                  dim={!!related && !related.has(n.id)}
                  selected={sel?.type === "node" && sel.id === n.id}
                  onSelect={() => setSel({ type: "node", id: n.id })}
                  onHover={(ev) => (ev ? hoverAt(ev, { node: n }) : setHover(null))}
                />
              ))}
            </g>
          </svg>
          {hover && !drag.current && <Tooltip hover={hover} s={s} now={now} byId={byId} bounds={size} />}
        </div>
        <div className="pointer-events-none absolute inset-x-3 top-3 flex items-start justify-between gap-2">
          <Legend />
          <div className="pointer-events-auto flex items-center gap-0.5 rounded-lg border border-line bg-panel/95 p-0.5 shadow-sm backdrop-blur">
            <Button size="xs" aria-label="Zoom in" title="Zoom in (+)" onClick={() => zoomAt(1.25, size.w / 2, size.h / 2)}>
              <Plus className="size-3.5" />
            </Button>
            <Button size="xs" aria-label="Zoom out" title="Zoom out (−)" onClick={() => zoomAt(0.8, size.w / 2, size.h / 2)}>
              <Minus className="size-3.5" />
            </Button>
            <Button size="xs" aria-label="Fit graph to view" title="Fit to view (0)" onClick={refit}>
              <Maximize2 className="size-3.5" />
            </Button>
            <span className="px-1.5 text-[10px] tabular-nums text-fg-3" aria-live="off">
              {Math.round(view.k * 100)}%
            </span>
          </div>
        </div>
      </div>
      {(selNode || selEdge) && (
        <aside className="w-80 shrink-0 overflow-y-auto border-l border-line bg-panel" aria-label="Selection details">
          <div className="flex items-center justify-between border-b border-line px-4 py-2.5">
            <span className="text-[11px] font-semibold uppercase tracking-wider text-fg-3">{selNode ? (selNode.kind === "group" ? "Group" : selNode.kind === "main" ? "Main agent" : selNode.kind === "external" ? "Recipient" : "Subagent run") : `${EDGE_STYLE[selEdge!.kind].label}${selEdge!.items.length > 1 ? "s" : ""}`}</span>
            <Button size="xs" aria-label="Close details" onClick={() => setSel(null)}>
              <X className="size-3.5" />
            </Button>
          </div>
          {selNode && <NodePanel n={selNode} s={s} sm={sm} now={now} edges={g.edges} byId={byId} onEdge={(id) => setSel({ type: "edge", id })} onNode={(id) => setSel({ type: "node", id })} onOpenRun={onOpenRun} onToggleGroup={toggleGroup} expanded={expanded} />}
          {selEdge && <EdgePanel e={selEdge} byId={byId} onNode={(id) => setSel({ type: "node", id })} />}
        </aside>
      )}
    </div>
  );
}

// ---------- drawing ----------

/** Cubic path between two nodes; launch and report lanes sit apart so both stay visible. */
function edgePath(kind: EdgeKind, a: GraphNode, b: GraphNode) {
  const lane = kind === "launch" ? -7 : kind === "return" ? 7 : 0;
  const ay = a.y + a.h / 2 + (kind === "return" ? -lane : lane);
  const by = b.y + b.h / 2 + (kind === "return" ? -lane : lane);
  if (a.x === b.x) {
    // Same column: arc out to the right.
    const x = a.x + a.w;
    const bulge = 50 + Math.min(120, Math.abs(by - ay) / 3);
    const p = [x, ay, x + bulge, ay, x + bulge, by, x, by] as const;
    return { d: `M${p[0]} ${p[1]} C${p[2]} ${p[3]} ${p[4]} ${p[5]} ${p[6]} ${p[7]}`, mid: mid(p) };
  }
  const forward = a.x < b.x;
  const x1 = forward ? a.x + a.w : a.x;
  const x2 = forward ? b.x : b.x + b.w;
  const bend = kind === "message" ? 26 : 0;
  const dx = (x2 - x1) / 2;
  const p = [x1, ay, x1 + dx, ay + bend, x2 - dx, by + bend, x2, by] as const;
  return { d: `M${p[0]} ${p[1]} C${p[2]} ${p[3]} ${p[4]} ${p[5]} ${p[6]} ${p[7]}`, mid: mid(p) };
}

const mid = (p: readonly number[]) => ({ x: (p[0]! + 3 * p[2]! + 3 * p[4]! + p[6]!) / 8, y: (p[1]! + 3 * p[3]! + 3 * p[5]! + p[7]!) / 8 });

function Edge({ e, a, b, dim, selected, onSelect, onHover }: { e: GraphEdge; a: GraphNode; b: GraphNode; dim: boolean; selected: boolean; onSelect: () => void; onHover: (ev: React.PointerEvent | null) => void }) {
  const st = EDGE_STYLE[e.kind];
  const { d, mid: m } = edgePath(e.kind, a, b);
  const n = e.items.length;
  const width = Math.min(5, 1.25 + Math.log2(n) * 0.9);
  const label = `${st.label}${n > 1 ? `s (${n})` : ""} from ${a.label} to ${b.label}`;
  return (
    <g
      data-hit
      role="button"
      tabIndex={0}
      aria-label={label}
      aria-pressed={selected}
      className={cx("group cursor-pointer outline-none transition-opacity", dim && "opacity-25")}
      onClick={onSelect}
      onKeyDown={(ev) => {
        if (ev.key === "Enter" || ev.key === " ") {
          ev.preventDefault();
          onSelect();
        }
      }}
      onPointerEnter={onHover}
      onPointerMove={onHover}
      onPointerLeave={() => onHover(null)}
    >
      <path d={d} className="fill-none stroke-transparent" strokeWidth={14} />
      <path d={d} className={cx("fill-none", st.stroke, "group-hover:opacity-100 group-focus-visible:opacity-100", selected ? "opacity-100" : "opacity-70")} strokeWidth={selected ? width + 1 : width} strokeDasharray={st.dash} markerEnd={`url(#fp-arrow-${st.marker})`} />
      <path d={d} className="fill-none stroke-accent opacity-0 group-focus-visible:opacity-60" strokeWidth={width + 5} />
      {n > 1 && (
        <g transform={`translate(${m.x} ${m.y})`} aria-hidden>
          <rect x={-11} y={-8} width={22} height={16} rx={8} className={cx("fill-panel", st.stroke)} strokeWidth={1} />
          <text textAnchor="middle" dy="0.35em" className="fill-fg-2 text-[10px] font-semibold tabular-nums">
            {n > 99 ? "99+" : n}
          </text>
        </g>
      )}
    </g>
  );
}

function Node({ n, s, now, dim, selected, onSelect, onHover }: { n: GraphNode; s: Session; now: number; dim: boolean; selected: boolean; onSelect: () => void; onHover: (ev: React.PointerEvent | null) => void }) {
  const main = n.kind === "main";
  const ms = displayStatus(s, now);
  const status: NodeStatus = n.status;
  const Icon = main ? Bot : n.kind === "group" ? Users : n.kind === "external" ? MessageSquare : STATUS_ICON[status];
  const statusText = main ? STATUS_STYLE[ms].label : n.kind === "group" ? groupLine(n) : n.kind === "external" ? "Named recipient" : `${STATUS_LABEL[status]} · ${duration(Math.max(0, n.runs[0]!.end - n.runs[0]!.start))}`;
  const title = main ? n.label : n.kind === "group" ? `${n.label} × ${n.runs.length}` : n.label;
  const aria = main ? `${n.label}, main agent, ${STATUS_STYLE[ms].label}` : n.kind === "group" ? `${title}: ${groupLine(n)}` : n.kind === "external" ? `${n.label}, message recipient` : `${n.label} run, ${STATUS_LABEL[status]}${n.runs[0]?.description ? `: ${n.runs[0].description}` : ""}`;
  const color = main ? agentInfo(s.agent).color : undefined;
  return (
    <g
      data-hit
      role="button"
      tabIndex={0}
      aria-label={aria}
      aria-pressed={selected}
      transform={`translate(${n.x} ${n.y})`}
      className={cx("group cursor-pointer outline-none transition-opacity", dim && "opacity-35")}
      onClick={onSelect}
      onKeyDown={(ev) => {
        if (ev.key === "Enter" || ev.key === " ") {
          ev.preventDefault();
          onSelect();
        }
      }}
      onPointerEnter={onHover}
      onPointerMove={onHover}
      onPointerLeave={() => onHover(null)}
    >
      <rect x={-4} y={-4} width={n.w + 8} height={n.h + 8} rx={12} className="fill-none stroke-accent opacity-0 group-focus-visible:opacity-100" strokeWidth={2} />
      {n.kind === "group" && <rect x={5} y={5} width={n.w} height={n.h} rx={9} className="fill-raised stroke-line-strong" />}
      <rect
        width={n.w}
        height={n.h}
        rx={9}
        className={cx(main ? "fill-raised" : "fill-panel", selected ? "stroke-accent" : main ? "stroke-line-strong" : STATUS_STROKE[status], "group-hover:brightness-125")}
        strokeWidth={selected ? 2 : status === "done" || main ? 1 : 1.5}
        strokeDasharray={n.kind === "external" ? "4 3" : undefined}
      />
      {main ? (
        <circle cx={22} cy={n.h / 2} r={12} style={{ fill: color }} />
      ) : null}
      <Icon x={main ? 14 : 12} y={n.h / 2 - 8} size={16} className={cx(main ? "text-white" : n.kind === "run" ? STATUS_TEXT[status] : "text-fg-3", status === "running" && n.kind === "run" && "animate-spin [transform-box:fill-box] [transform-origin:center]")} aria-hidden />
      <text x={main ? 42 : 36} y={n.h / 2 - 4} className="fill-fg text-[12px] font-semibold">
        {clip(title, main ? 22 : 22)}
      </text>
      <text x={main ? 42 : 36} y={n.h / 2 + 12} className={cx("text-[10.5px]", main ? MAIN_FILL[ms] : n.kind === "run" ? STATUS_FILL[status] : "fill-fg-3")}>
        {clip(statusText, 28)}
      </text>
      {n.kind === "group" && (
        <g transform={`translate(${n.w - 12} ${n.h / 2})`} aria-hidden>
          <rect x={-14} y={-9} width={22} height={18} rx={9} className="fill-sunken stroke-line-strong" />
          <text x={-3} textAnchor="middle" dy="0.35em" className="fill-fg-2 text-[10px] font-semibold tabular-nums">
            {n.runs.length}
          </text>
        </g>
      )}
    </g>
  );
}

function groupLine(n: GraphNode) {
  const parts: string[] = [];
  if (n.tally.running) parts.push(`${n.tally.running} running`);
  if (n.tally.error) parts.push(`${n.tally.error} errors`);
  if (n.tally.flagged) parts.push(`${n.tally.flagged} flagged`);
  if (n.tally.done) parts.push(`${n.tally.done} done`);
  return parts.join(" · ");
}

function Legend() {
  const items: [EdgeKind, string][] = [
    ["launch", "Task (launch)"],
    ["return", "Report back"],
    ["message", "Message"],
  ];
  return (
    <div className="pointer-events-auto flex flex-wrap items-center gap-3 rounded-lg border border-line bg-panel/95 px-2.5 py-1.5 text-[10.5px] text-fg-3 shadow-sm backdrop-blur" aria-label="Legend">
      {items.map(([k, label]) => (
        <span key={k} className="inline-flex items-center gap-1.5">
          <svg width="22" height="8" aria-hidden>
            <line x1="1" y1="4" x2="21" y2="4" className={EDGE_STYLE[k].stroke} strokeWidth={2} strokeDasharray={EDGE_STYLE[k].dash} />
          </svg>
          {label}
        </span>
      ))}
      <span className="inline-flex items-center gap-1.5">
        <span className="grid size-4 place-items-center rounded-full border border-line-strong text-[9px] font-semibold text-fg-2">n</span>
        repeated
      </span>
    </div>
  );
}

function Tooltip({ hover, s, now, byId, bounds }: { hover: { node?: GraphNode; edge?: GraphEdge; x: number; y: number }; s: Session; now: number; byId: Map<string, GraphNode>; bounds: { w: number; h: number } }) {
  let body: ReactNode = null;
  const n = hover.node;
  const e = hover.edge;
  if (n?.kind === "run") {
    const r = n.runs[0]!;
    body = (
      <>
        <p className="font-semibold text-fg">{r.name}</p>
        {r.description && <p className="mt-0.5 text-fg-2">{clip(r.description, 160)}</p>}
        <p className="mt-1 tabular-nums text-fg-3">
          {STATUS_LABEL[runStatus(r, s, now)]} · {duration(Math.max(0, r.end - r.start))} · {r.events} steps
        </p>
      </>
    );
  } else if (n?.kind === "group") {
    body = (
      <>
        <p className="font-semibold text-fg">
          {n.label} × {n.runs.length}
        </p>
        <p className="mt-0.5 text-fg-3">{groupLine(n)}</p>
        <p className="mt-1 text-fg-3">Click for the runs; expand to show each one.</p>
      </>
    );
  } else if (n?.kind === "main") {
    body = (
      <>
        <p className="font-semibold text-fg">{n.label}</p>
        <p className="mt-0.5 text-fg-3">Main agent{s.model ? ` · ${s.model}` : ""}</p>
      </>
    );
  } else if (n) {
    body = <p className="text-fg-2">Message recipient “{n.label}” (not a run of this session)</p>;
  } else if (e) {
    const last = e.items[e.items.length - 1]!;
    body = (
      <>
        <p className="font-semibold text-fg">
          {EDGE_STYLE[e.kind].label}
          {e.items.length > 1 ? ` × ${e.items.length}` : ""}: {byId.get(e.from)?.label} → {byId.get(e.to)?.label}
        </p>
        {last.text && <p className="mt-0.5 text-fg-2">{clip(stripAnsi(last.text).replace(/^Message to [^:]+: /, ""), 160)}</p>}
      </>
    );
  }
  if (!body) return null;
  const left = Math.min(hover.x + 14, bounds.w - 272);
  const top = Math.min(hover.y + 14, bounds.h - 110);
  return (
    <div role="tooltip" className="pointer-events-none absolute z-10 w-64 rounded-lg border border-line-strong bg-raised px-3 py-2 text-[11px] leading-snug shadow-lg" style={{ left: Math.max(4, left), top: Math.max(4, top) }}>
      {body}
    </div>
  );
}

// ---------- side panel ----------

function NodePanel({ n, s, sm, now, edges, byId, onEdge, onNode, onOpenRun, onToggleGroup, expanded }: { n: GraphNode; s: Session; sm: SessionSummary; now: number; edges: GraphEdge[]; byId: Map<string, GraphNode>; onEdge: (id: string) => void; onNode: (id: string) => void; onOpenRun: (r: SubagentRun) => void; onToggleGroup: (key: string) => void; expanded: ReadonlySet<string> }) {
  const mine = edges.filter((e) => e.from === n.id || e.to === n.id);
  const r = n.kind === "run" ? n.runs[0] : undefined;
  return (
    <div className="space-y-4 px-4 py-3 text-xs">
      <div>
        <p className="text-[14px] font-semibold text-fg">{n.kind === "group" ? `${n.label} × ${n.runs.length}` : n.label}</p>
        {n.kind === "main" && <p className="mt-0.5 text-fg-3">{[s.model, `${sm.subagent_runs.length} subagent runs`].filter(Boolean).join(" · ")}</p>}
        {r && (
          <>
            <p className={cx("mt-1 inline-flex items-center gap-1 font-medium", STATUS_TEXT[n.status])}>
              <StatusIcon status={n.status} /> {STATUS_LABEL[n.status]}
            </p>
            {r.description && <p className="mt-1.5 text-fg-2">{r.description}</p>}
            <p className="mt-1.5 tabular-nums text-fg-3" title={`${absTime(r.start)} – ${absTime(r.end)}`}>
              {clock(r.start)} · {duration(Math.max(0, r.end - r.start))} · {r.events} steps
            </p>
            <div className="mt-2 flex flex-wrap gap-1">
              {r.tools > 0 && <Tag>{r.tools} tool calls</Tag>}
              {r.commands > 0 && <Tag>{r.commands} commands</Tag>}
              {r.failed > 0 && <Tag tone="crit">{r.failed} failed</Tag>}
              {r.edits > 0 && <Tag>{r.edits} edits</Tag>}
              {r.errors > 0 && <Tag tone="crit">{r.errors} errors</Tag>}
              {r.flagged > 0 && <Tag tone="warn">{r.flagged} flagged</Tag>}
            </div>
            {r.outcome && (
              <div className="mt-2 rounded-md border border-line bg-sunken/50 px-2.5 py-2 text-fg-2">
                <span className="mr-1.5 text-[10px] font-medium uppercase tracking-wider text-fg-3">Reported</span>
                {clip(r.outcome.summary, 300)}
              </div>
            )}
            <Button variant="outline" size="xs" className="mt-2.5" onClick={() => onOpenRun(r)}>
              <ExternalLink className="size-3" /> Open run details
            </Button>
          </>
        )}
        {n.groupKey && (
          <Button variant="outline" size="xs" className="mt-2.5" onClick={() => onToggleGroup(n.groupKey!)} aria-expanded={expanded.has(n.groupKey)}>
            {n.kind === "group" ? <ChevronsUpDown className="size-3" /> : <ChevronsDownUp className="size-3" />}
            {n.kind === "group" ? `Show each of the ${n.runs.length} runs` : `Group the ${n.label} runs`}
          </Button>
        )}
      </div>
      {n.kind === "group" && (
        <section>
          <h3 className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Runs</h3>
          <ul className="space-y-0.5">
            {[...n.runs].reverse().map((x) => {
              const st = runStatus(x, s, now);
              return (
                <li key={x.id}>
                  <button type="button" onClick={() => onOpenRun(x)} className="flex w-full items-start gap-2 rounded-md px-1.5 py-1 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent">
                    <span className={cx("mt-px", STATUS_TEXT[st])}>
                      <StatusIcon status={st} />
                      <span className="sr-only">{STATUS_LABEL[st]}</span>
                    </span>
                    <span className="min-w-0 flex-1 text-fg-2">{x.description ? clip(x.description, 90) : x.name}</span>
                    <span className="shrink-0 tabular-nums text-fg-3">{clock(x.start)}</span>
                  </button>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <section>
        <h3 className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Connections</h3>
        {mine.length === 0 ? (
          <p className="text-fg-3">None.</p>
        ) : (
          <ul className="space-y-0.5">
            {mine.map((e) => {
              const out = e.from === n.id;
              const other = byId.get(out ? e.to : e.from);
              return (
                <li key={e.id} className="flex items-center gap-1">
                  <button type="button" onClick={() => onEdge(e.id)} className="flex min-w-0 flex-1 items-center gap-2 rounded-md px-1.5 py-1 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent">
                    <svg width="16" height="8" aria-hidden className="shrink-0">
                      <line x1="1" y1="4" x2="15" y2="4" className={EDGE_STYLE[e.kind].stroke} strokeWidth={2} strokeDasharray={EDGE_STYLE[e.kind].dash} />
                    </svg>
                    <span className="min-w-0 flex-1 truncate text-fg-2">
                      {EDGE_STYLE[e.kind].label} {out ? "to" : "from"} {other?.label ?? "?"}
                    </span>
                    {e.items.length > 1 && <span className="shrink-0 tabular-nums text-fg-3">×{e.items.length}</span>}
                  </button>
                  {other && (
                    <button type="button" onClick={() => onNode(other.id)} className="shrink-0 rounded-md px-1.5 py-1 text-[10px] text-fg-3 hover:bg-hover hover:text-fg-2 focus-visible:outline-2 focus-visible:outline-accent" aria-label={`Select ${other.label}`}>
                      Go
                    </button>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>
      {n.kind === "main" && sm.subagent_runs.length > 0 && <p className="text-fg-3">The main agent hands each subagent a task and gets a report back. Select a run or an edge to read them.</p>}
    </div>
  );
}

function StatusIcon({ status }: { status: NodeStatus }) {
  const I = STATUS_ICON[status];
  return <I className={cx("size-3.5", status === "running" && "animate-spin")} aria-hidden />;
}

function EdgePanel({ e, byId, onNode }: { e: GraphEdge; byId: Map<string, GraphNode>; onNode: (id: string) => void }) {
  const a = byId.get(e.from);
  const b = byId.get(e.to);
  const items = [...e.items].sort((x, y) => y.ts - x.ts);
  return (
    <div className="space-y-3 px-4 py-3 text-xs">
      <p className="flex flex-wrap items-center gap-1.5 text-fg-2">
        <NodeLink n={a} onNode={onNode} />
        <span aria-hidden>→</span>
        <span className="sr-only">to</span>
        <NodeLink n={b} onNode={onNode} />
      </p>
      <ul className="space-y-2.5">
        {items.slice(0, 50).map((it, i) => (
          <li key={`${it.eventId ?? "x"}-${i}`} className="rounded-lg border border-line bg-sunken/40 px-2.5 py-2">
            <p className="mb-1 flex items-center gap-1.5 text-[10px] tabular-nums text-fg-3" title={absTime(it.ts)}>
              {clock(it.ts)}
              {it.run && <span className="truncate">· {it.run.name}</span>}
            </p>
            <ItemText item={it} kind={e.kind} />
          </li>
        ))}
      </ul>
      {items.length > 50 && <p className="text-fg-3">Showing the latest 50 of {items.length}.</p>}
    </div>
  );
}

function NodeLink({ n, onNode }: { n?: GraphNode; onNode: (id: string) => void }) {
  if (!n) return <span>?</span>;
  return (
    <button type="button" onClick={() => onNode(n.id)} className="rounded font-medium text-fg underline decoration-line-strong underline-offset-2 hover:decoration-fg-3 focus-visible:outline-2 focus-visible:outline-accent">
      {n.id === MAIN ? `${n.label} (main)` : n.label}
    </button>
  );
}

const SHORT = 600;

/** The full text of a task, report or message, loaded on demand and shown as plain text. */
function ItemText({ item, kind }: { item: EdgeItem; kind: EdgeKind }) {
  const [more, setMore] = useState(false);
  const q = useQuery({ queryKey: keys.event(item.eventId ?? ""), queryFn: () => api.event(item.eventId!), enabled: !!item.eventId, staleTime: Infinity });
  const full = q.data ? eventText(q.data.event) : null;
  const text = stripAnsi(full ?? item.text ?? "");
  const empty = !text.trim();
  return (
    <div>
      {q.isLoading && <Loader2 className="mb-1 size-3 animate-spin text-fg-3" aria-label="Loading full text" />}
      {empty ? (
        <p className="text-fg-3">{kind === "launch" ? "No task text recorded." : "No text recorded."}</p>
      ) : (
        <p className="whitespace-pre-wrap break-words leading-relaxed text-fg-2">{more || text.length <= SHORT ? text : `${text.slice(0, SHORT)}…`}</p>
      )}
      {text.length > SHORT && (
        <button type="button" onClick={() => setMore((m) => !m)} aria-expanded={more} className="mt-1 text-[11px] font-medium text-accent-fg hover:underline focus-visible:outline-2 focus-visible:outline-accent">
          {more ? "Show less" : "Show more"}
        </button>
      )}
    </div>
  );
}
