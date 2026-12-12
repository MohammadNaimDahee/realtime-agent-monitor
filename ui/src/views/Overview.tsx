import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Activity, ArrowRight, Bell, BellOff, Coins, FilePen, FolderGit2, GitBranch, MessageSquare, Radio, Terminal, Zap } from "lucide-react";
import { api, keys } from "../api";
import type { ActivityRow, AgentEvent, Attention, Session } from "../types";
import { agentInfo, basename, compact, displayStatus, isActive, localDay, relTime, sessionTitle, SEVERITY_RANK, sortAgents } from "../format";
import { alertHref, useNow } from "../hooks";
import { BarList, Heatmap, Legend, Sparkline, StackedColumns, type Column, type Series } from "../components/charts";
import { AgentDot, AgentMark, Button, Card, CardHeader, ContextRing, cx, Empty, Segmented, SeverityIcon, Skeleton, Stat, StatusPill, Tag } from "../components/ui";
import { KindIcon } from "../components/EventView";
import { GetStarted } from "../components/GetStarted";

const H = 3_600_000;

export function Overview({ onOpen, onInbox, onSessions }: { onOpen: (id: string) => void; onInbox: () => void; onSessions: () => void }) {
  const now = useNow(15_000);
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions });
  const attention = useQuery({ queryKey: keys.attentionOpen, queryFn: () => api.attention("open") });
  const activity = useQuery({ queryKey: keys.activity, queryFn: () => api.activity(168, 60), refetchInterval: 10 * 60_000 });
  const recent = useQuery({ queryKey: keys.recent, queryFn: api.recent });
  const usage = useQuery({ queryKey: ["usage", 2], queryFn: () => api.usage(2), refetchInterval: 60_000 });
  const [range, setRange] = useState<"24h" | "7d">("24h");

  const a = useMemo(() => aggregate(activity.data ?? [], now), [activity.data, now]);
  const agents = useMemo(() => sortAgents([...a.agents, ...(sessions.data ?? []).map((s) => s.agent)]), [a.agents, sessions.data]);
  const series: Series[] = agents.map((id) => ({ key: id, label: agentInfo(id).name, color: agentInfo(id).color }));

  const list = sessions.data ?? [];
  const active = list.filter((s) => isActive(displayStatus(s, now)));
  const waiting = active.filter((s) => s.status === "waiting").length;
  const open = attention.data ?? [];
  const urgent = open.filter((x) => SEVERITY_RANK[x.severity] >= 3).length;
  const today = localDay(now);
  // Cache reads are the conversation re-sent on every request and served from the prompt cache;
  // they dwarf everything else, so they are shown apart from new tokens.
  const todayRows = (usage.data ?? []).filter((r) => r.day === today);
  const tokensToday = todayRows.reduce((n, r) => n + r.input + r.output + r.cache_write, 0);
  const cacheReadToday = todayRows.reduce((n, r) => n + r.cache_read, 0);

  const lastBySession = useMemo(() => {
    const m = new Map<string, AgentEvent>();
    for (const e of recent.data ?? []) if (!m.has(e.session_id) && e.kind !== "idle") m.set(e.session_id, e);
    return m;
  }, [recent.data]);
  const byId = useMemo(() => new Map(list.map((s) => [s.id, s])), [list]);

  const fleet = [...active, ...list.filter((s) => !isActive(displayStatus(s, now)))].slice(0, 6);
  const columns = range === "24h" ? a.hours.slice(-24) : regroup(a.hours, 6);

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-[1440px] px-6 py-6 space-y-4">
        <div className="flex flex-wrap items-end gap-3">
          <div className="flex-1 min-w-0">
            <h1 className="text-xl font-semibold tracking-tight text-fg">Fleet overview</h1>
            <p className="mt-0.5 text-sm text-fg-3">What your AI coding agents are doing on this machine, right now.</p>
          </div>
        </div>

        {!sessions.isLoading && !sessions.isError && list.length === 0 && <GetStarted />}

        {/* KPI row */}
        <div className="grid grid-cols-2 gap-3 md:grid-cols-3 xl:grid-cols-6">
          <Stat
            label="Active sessions"
            icon={<Radio className="size-3.5" />}
            value={sessions.isLoading ? <Skeleton className="h-6 w-10" /> : active.length}
            hint={active.length ? `${active.length - waiting} working · ${waiting} waiting` : "No agent running"}
            onClick={onSessions}
          />
          <Stat
            label="Needs you"
            icon={<Bell className="size-3.5" />}
            value={open.length}
            tone={urgent ? "crit" : open.length ? "warn" : undefined}
            hint={urgent ? `${urgent} urgent` : open.length ? "Review in inbox" : "All clear"}
            onClick={onInbox}
          />
          <Stat label="Prompts · 24h" icon={<MessageSquare className="size-3.5" />} value={compact(a.sum24.prompt)} hint={<Delta cur={a.sum24.prompt} prev={a.prev24.prompt} />} trend={<Sparkline values={a.spark.prompt} />} />
          <Stat label="Commands · 24h" icon={<Terminal className="size-3.5" />} value={compact(a.sum24.command_exec)} hint={<Delta cur={a.sum24.command_exec} prev={a.prev24.command_exec} />} trend={<Sparkline values={a.spark.command_exec} />} />
          <Stat label="File edits · 24h" icon={<FilePen className="size-3.5" />} value={compact(a.sum24.file_edit)} hint={<Delta cur={a.sum24.file_edit} prev={a.prev24.file_edit} />} trend={<Sparkline values={a.spark.file_edit} />} />
          <Stat label="New tokens · today" icon={<Coins className="size-3.5" />} value={compact(tokensToday)} hint={`input, output, cache writes · +${compact(cacheReadToday)} cache reads`} />
        </div>

        <div className="grid grid-cols-12 gap-4">
          {/* Activity */}
          <Card className="col-span-12 xl:col-span-8">
            <CardHeader
              icon={<Activity className="size-4" />}
              title="Agent activity"
              subtitle={range === "24h" ? "Events per hour, last 24 hours" : "Events per 6 hours, last 7 days"}
              actions={<Segmented label="Range" value={range} onChange={setRange} options={[{ value: "24h", label: "24h" }, { value: "7d", label: "7d" }]} />}
            />
            <div className="px-4 pb-4">
              <Legend series={series.filter((s) => a.agents.has(s.key))} className="mb-2" />
              {activity.isLoading ? (
                <Skeleton className="h-[200px] w-full" />
              ) : (
                <StackedColumns
                  data={columns}
                  series={series}
                  formatTick={(t) => {
                    const d = new Date(t);
                    if (range === "24h") return d.getHours() % 3 === 0 ? `${String(d.getHours()).padStart(2, "0")}:00` : null;
                    return d.getHours() < 6 ? d.toLocaleDateString([], { weekday: "short" }) : null;
                  }}
                  formatTitle={(t) => {
                    const d = new Date(t);
                    const e = new Date(t + (range === "24h" ? H : 6 * H));
                    return `${d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" })} · ${d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}–${e.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}`;
                  }}
                />
              )}
            </div>
          </Card>

          {/* Attention */}
          <Card className="col-span-12 xl:col-span-4 flex flex-col">
            <CardHeader
              icon={<Bell className="size-4" />}
              title="Needs your attention"
              subtitle={open.length ? `${open.length} open · most severe first` : "Waiting agents, risky commands and errors show up here"}
              actions={
                open.length > 0 && (
                  <Button size="xs" onClick={onInbox}>
                    Inbox <ArrowRight className="size-3" />
                  </Button>
                )
              }
            />
            <div className="flex-1 px-2 pb-2">
              {open.length === 0 ? (
                <Empty icon={<BellOff className="size-5" />} title="All clear" className="py-8">
                  Nothing needs you right now.
                </Empty>
              ) : (
                <AttentionList items={open} sessions={byId} now={now} />
              )}
            </div>
          </Card>

          {/* Fleet */}
          <Card className="col-span-12 xl:col-span-8">
            <CardHeader
              icon={<Zap className="size-4" />}
              title="Fleet"
              subtitle={active.length ? `${active.length} running now, then the most recent` : "Most recent sessions"}
              actions={
                <Button size="xs" onClick={onSessions}>
                  All sessions <ArrowRight className="size-3" />
                </Button>
              }
            />
            <div className="grid gap-3 px-4 pb-4 md:grid-cols-2">
              {sessions.isLoading && [0, 1, 2, 3].map((i) => <Skeleton key={i} className="h-[118px]" />)}
              {sessions.data && fleet.length === 0 && (
                <Empty title="No agent sessions yet" className="md:col-span-2">
                  Start Claude Code or Codex in any project. Sessions show up here as they happen.
                </Empty>
              )}
              {fleet.map((s) => (
                <FleetCard key={s.id} s={s} last={lastBySession.get(s.id)} now={now} onOpen={() => onOpen(s.id)} />
              ))}
            </div>
          </Card>

          {/* Live feed */}
          <Card className="col-span-12 xl:col-span-4 flex flex-col min-h-0">
            <CardHeader icon={<Radio className="size-4" />} title="Live feed" subtitle="Latest actions across all agents" />
            <ul className="flex-1 overflow-y-auto max-h-[420px] px-2 pb-2">
              {(recent.data ?? []).slice(0, 60).map((e) => {
                const s = byId.get(e.session_id);
                return (
                  <li key={e.id} className="animate-in">
                    <button type="button" onClick={() => onOpen(e.session_id)} className="flex w-full items-start gap-2.5 rounded-md px-2 py-1.5 text-left hover:bg-hover">
                      <span className="mt-1">
                        <KindIcon kind={e.kind} />
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className={cx("block truncate text-xs", e.kind === "command_exec" ? "font-mono text-fg" : "text-fg-2")}>{e.summary}</span>
                        <span className="mt-0.5 flex items-center gap-1.5 text-[10px] text-fg-3">
                          <AgentDot agent={e.agent} className="size-1.5" />
                          <span className="truncate">{s ? sessionTitle(s) : e.session_id.slice(0, 8)}</span>
                        </span>
                      </span>
                      <span className="shrink-0 text-[10px] tabular-nums text-fg-3">{relTime(e.ts, now)}</span>
                    </button>
                  </li>
                );
              })}
              {recent.data?.length === 0 && <Empty title="Quiet">No agent activity yet.</Empty>}
            </ul>
          </Card>

          {/* Heatmap */}
          <Card className="col-span-12 xl:col-span-8">
            <CardHeader title="When your agents work" subtitle="Events per hour, last 7 days (local time)" />
            <div className="px-4 pb-4">
              <Heatmap
                grid={a.heat}
                rowLabels={a.dayLabels}
                title={(r, h, n) => `${a.dayLabels[r]} ${String(h).padStart(2, "0")}:00 · ${n.toLocaleString()} events`}
              />
            </div>
          </Card>

          {/* By agent */}
          <Card className="col-span-12 xl:col-span-4">
            <CardHeader title="By agent" subtitle="Events in the last 24 hours" />
            <div className="px-4 pb-4">
              {a.byAgent24.length ? (
                <BarList rows={a.byAgent24.map(([id, n]) => ({ key: id, label: <span className="inline-flex items-center gap-2"><AgentDot agent={id} />{agentInfo(id).name}</span>, value: n, color: agentInfo(id).color }))} />
              ) : (
                <p className="text-xs text-fg-3">No activity in the last 24 hours.</p>
              )}
              <div className="mt-4 grid grid-cols-3 gap-2 text-center">
                <Mini label="Tool calls" value={a.sum24.tool_call + a.sum24.mcp_call} />
                <Mini label="Errors" value={a.sum24.error} tone={a.sum24.error ? "crit" : undefined} />
                <Mini label="Approvals" value={a.sum24.permission_request} tone={a.sum24.permission_request ? "warn" : undefined} />
              </div>
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function Mini({ label, value, tone }: { label: string; value: number; tone?: "crit" | "warn" }) {
  return (
    <div className="rounded-lg border border-line bg-sunken px-2 py-2">
      <div className={cx("text-base font-semibold tabular-nums", tone === "crit" ? "text-crit-fg" : tone === "warn" ? "text-warn-fg" : "text-fg")}>{compact(value)}</div>
      <div className="text-[10px] text-fg-3">{label}</div>
    </div>
  );
}

function Delta({ cur, prev }: { cur: number; prev: number }) {
  if (!prev && !cur) return <span>No activity</span>;
  if (!prev) return <span>New today</span>;
  const pct = Math.round(((cur - prev) / prev) * 100);
  return (
    <span>
      <span className="text-fg-2">{pct > 0 ? "▲" : pct < 0 ? "▼" : "■"} {Math.abs(pct)}%</span> vs previous 24h
    </span>
  );
}

function AttentionList({ items, sessions, now }: { items: Attention[]; sessions: Map<string, Session>; now: number }) {
  const sorted = [...items].sort((x, y) => SEVERITY_RANK[y.severity] - SEVERITY_RANK[x.severity] || y.ts - x.ts).slice(0, 6);
  return (
    <ul className="space-y-1">
      {sorted.map((x) => {
        const s = sessions.get(x.session_id);
        return (
          <li key={x.id}>
            <a href={alertHref(x)} title="Go to this step in the session" className="flex w-full items-start gap-2.5 rounded-lg px-2 py-2 text-left hover:bg-hover">
              <SeverityIcon severity={x.severity} className="size-4 mt-px" />
              <span className="min-w-0 flex-1">
                <span className="block text-[13px] font-medium text-fg truncate">{x.title}</span>
                {x.detail && <span className="block truncate font-mono text-[11px] text-fg-3">{x.detail}</span>}
                <span className="mt-0.5 flex items-center gap-1.5 text-[10px] text-fg-3">
                  <AgentDot agent={x.agent} className="size-1.5" />
                  <span className="truncate">{s ? sessionTitle(s) : x.session_id.slice(0, 8)}</span>
                  <span>·</span>
                  <span className="shrink-0">{relTime(x.ts, now)}</span>
                </span>
              </span>
            </a>
          </li>
        );
      })}
    </ul>
  );
}

function FleetCard({ s, last, now, onOpen }: { s: Session; last?: AgentEvent; now: number; onOpen: () => void }) {
  const st = displayStatus(s, now);
  return (
    <button
      type="button"
      onClick={onOpen}
      className={cx(
        "group relative overflow-hidden rounded-xl border bg-sunken/40 p-3.5 text-left transition-colors hover:border-line-strong hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent",
        st === "waiting" ? "border-warn/40" : "border-line",
      )}
    >
      <span className="absolute inset-y-0 left-0 w-[3px]" style={{ background: agentInfo(s.agent).color }} />
      <div className="flex items-start gap-2.5">
        <AgentMark agent={s.agent} />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[13px] font-semibold text-fg">{sessionTitle(s)}</span>
            {s.open_attention > 0 && <Tag tone="warn">{s.open_attention}</Tag>}
          </div>
          <div className="mt-0.5 flex items-center gap-2 text-[11px] text-fg-3 min-w-0">
            {s.cwd && (
              <span className="inline-flex items-center gap-1 truncate">
                <FolderGit2 className="size-3" />
                {basename(s.cwd)}
              </span>
            )}
            {s.git_branch && (
              <span className="inline-flex items-center gap-1 truncate">
                <GitBranch className="size-3" />
                {s.git_branch}
              </span>
            )}
          </div>
        </div>
        <ContextRing used={s.context_tokens} model={s.model} size={30} />
      </div>
      <div className="mt-2.5 flex items-center gap-2 rounded-md bg-panel/70 px-2 py-1.5 min-h-[30px] ring-1 ring-line">
        {last ? (
          <>
            <KindIcon kind={last.kind} />
            <span className={cx("truncate text-[11px]", last.kind === "command_exec" ? "font-mono text-fg" : "text-fg-2")}>{last.summary}</span>
          </>
        ) : (
          <span className="text-[11px] text-fg-3">{s.event_count.toLocaleString()} events</span>
        )}
      </div>
      <div className="mt-2.5 flex items-center justify-between gap-2 text-[11px] text-fg-3">
        <StatusPill status={st} />
        <span className="truncate">{s.model ?? agentInfo(s.agent).name}</span>
        <span className="shrink-0 tabular-nums">{relTime(s.last_event_at, now)}</span>
      </div>
    </button>
  );
}

// ---------- data shaping ----------

type KindSums = Record<"prompt" | "command_exec" | "file_edit" | "tool_call" | "mcp_call" | "error" | "permission_request", number>;
const zero = (): KindSums => ({ prompt: 0, command_exec: 0, file_edit: 0, tool_call: 0, mcp_call: 0, error: 0, permission_request: 0 });

function aggregate(rows: ActivityRow[], now: number) {
  const end = Math.floor(now / H) * H;
  const start = end - 167 * H;
  const hours: Column[] = Array.from({ length: 168 }, (_, i) => ({ t: start + i * H, values: {} }));
  const kindHours = Array.from({ length: 168 }, () => zero());
  const agents = new Set<string>();
  const agent24 = new Map<string, number>();

  // Heatmap rows: the last 7 local days, oldest first.
  const dayStart = new Date(now);
  dayStart.setHours(0, 0, 0, 0);
  const days = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(dayStart);
    d.setDate(d.getDate() - (6 - i));
    return d;
  });
  const dayIndex = new Map(days.map((d, i) => [localDay(d.getTime()), i]));
  const heat = days.map(() => new Array<number>(24).fill(0));

  for (const r of rows) {
    const i = Math.round((r.t - start) / H);
    if (i < 0 || i >= 168) continue;
    const col = hours[i]!;
    col.values[r.agent] = (col.values[r.agent] ?? 0) + r.n;
    agents.add(r.agent);
    if (r.kind in kindHours[i]!) kindHours[i]![r.kind as keyof KindSums] += r.n;
    if (i >= 144) agent24.set(r.agent, (agent24.get(r.agent) ?? 0) + r.n);
    const d = new Date(r.t);
    const di = dayIndex.get(localDay(r.t));
    if (di != null) heat[di]![d.getHours()]! += r.n;
  }
  const sum = (from: number, to: number) => {
    const out = zero();
    for (let i = from; i < to; i++) for (const k of Object.keys(out) as (keyof KindSums)[]) out[k] += kindHours[i]![k];
    return out;
  };
  const last24 = kindHours.slice(144);
  return {
    hours,
    agents,
    sum24: sum(144, 168),
    prev24: sum(120, 144),
    spark: {
      prompt: last24.map((k) => k.prompt),
      command_exec: last24.map((k) => k.command_exec),
      file_edit: last24.map((k) => k.file_edit),
    },
    byAgent24: sortAgents(agent24.keys()).map((id) => [id, agent24.get(id) ?? 0] as const),
    heat,
    dayLabels: days.map((d, i) => (i === 6 ? "Today" : d.toLocaleDateString([], { weekday: "short" }))),
  };
}

function regroup(cols: Column[], n: number): Column[] {
  const out: Column[] = [];
  for (let i = 0; i < cols.length; i += n) {
    const chunk = cols.slice(i, i + n);
    const values: Record<string, number> = {};
    for (const c of chunk) for (const [k, v] of Object.entries(c.values)) values[k] = (values[k] ?? 0) + v;
    out.push({ t: chunk[0]!.t, values });
  }
  return out;
}
