import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDown,
  Bell,
  BellOff,
  Network,
  Bot,
  CheckCircle2,
  ChevronRight,
  Clock,
  Cpu,
  Download,
  FileCode2,
  FilePlus2,
  FolderGit2,
  GitBranch,
  ListTree,
  Loader2,
  ShieldAlert,
  Terminal,
  User,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import { api, keys } from "../api";
import type { AgentEvent, Attention, EventKind, FileStat, Session, SessionSummary, SessionTools, SubagentRun, ToolCount, Turn } from "../types";
import { agentInfo, basename, compact, dirname, displayStatus, duration, relTime, sessionTitle, shortPath, SEVERITY_RANK, absTime, clock } from "../format";
import { AgentMark, Button, Card, CardHeader, ContextRing, CopyButton, cx, Empty, Segmented, SeverityIcon, Skeleton, StatusPill, Tag } from "../components/ui";
import { BarList } from "../components/charts";
import { EventDetail, EventRow } from "../components/EventView";
import { AlertExpand, ExpandChevron, useExpanded } from "../components/AlertItem";
import { AvailableTools } from "../components/ToolAccess";
import { SessionApprovals, usePendingApprovals } from "../components/Approvals";
import { attachResults } from "../events";
import { ReplayTab } from "./Replay";
import { runActive } from "../graph";

const AgentGraph = lazy(() => import("../components/AgentGraph").then((m) => ({ default: m.AgentGraph })));

type Tab = "summary" | "turns" | "subagents" | "files" | "commands" | "tools" | "activity" | "replay";

const TABS: Tab[] = ["summary", "turns", "subagents", "files", "commands", "tools", "activity", "replay"];
/** Tabs that load their own data and don't wait for the summary. */
const STANDALONE: Tab[] = ["activity", "replay"];
/** `#/sessions/<id>/graph` opens the Subagents tab on its graph. */
const GRAPH = "graph";

type SubView = "graph" | "list";

export function SessionDetail({ session: s, now, initialTab, focusEvent }: { session: Session; now: number; initialTab?: string; focusEvent?: string }) {
  const valid = (t?: string): t is Tab => (TABS as string[]).includes(t ?? "");
  const [tab, setTabState] = useState<Tab>(() => (initialTab === GRAPH ? "subagents" : valid(initialTab) ? initialTab : "summary"));
  const [subView, setSubViewState] = useState<SubView>(initialTab === GRAPH ? "graph" : "list");
  // Follow the address (#/sessions/<id>/<tab>) and keep it current, so a tab can be linked.
  useEffect(() => {
    const follow = (t?: string) => {
      if (t === GRAPH) {
        setTabState("subagents");
        setSubViewState("graph");
      } else if (valid(t)) setTabState(t);
    };
    follow(initialTab);
    // The route does not change when a tab was picked here (replaceState), so a second click on
    // the session list's subagent badge only shows up as a hash change.
    const prefix = `#/sessions/${encodeURIComponent(s.id)}/`;
    const onHash = () => location.hash.startsWith(prefix) && follow(location.hash.slice(prefix.length).split("/")[0]);
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [initialTab, s.id]);
  const writeHash = (t: Tab, v: SubView) => {
    const seg = t === "summary" ? "" : t === "subagents" && v === "graph" ? `/${GRAPH}` : `/${t}`;
    history.replaceState(null, "", `#/sessions/${encodeURIComponent(s.id)}${seg}`);
  };
  const setTab = (t: Tab) => {
    setTabState(t);
    writeHash(t, subView);
  };
  const setSubView = (v: SubView) => {
    setSubViewState(v);
    writeHash(tab, v);
  };
  const summary = useQuery({ queryKey: keys.summary(s.id), queryFn: () => api.summary(s.id) });
  const sm = summary.data;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <Header s={s} sm={sm} now={now} />
      <div className="flex items-center gap-1 border-b border-line px-6" role="tablist" aria-label="Session views">
        <TabBtn id="summary" tab={tab} setTab={setTab} label="Summary" />
        <TabBtn id="turns" tab={tab} setTab={setTab} label="Turns" count={sm?.turn_count} />
        {(sm?.subagent_runs.length ?? 0) > 0 && <TabBtn id="subagents" tab={tab} setTab={setTab} label="Subagents" count={sm?.subagent_runs.length} />}
        <TabBtn id="files" tab={tab} setTab={setTab} label="Files" count={sm?.files.length} />
        <TabBtn id="commands" tab={tab} setTab={setTab} label="Commands" count={sm?.commands} />
        <TabBtn id="tools" tab={tab} setTab={setTab} label="Tools" count={sm?.tools.length} />
        <TabBtn id="activity" tab={tab} setTab={setTab} label="Full activity" />
        <TabBtn id="replay" tab={tab} setTab={setTab} label="Replay" />
      </div>
      <div className="min-h-0 flex-1">
        {summary.isLoading && !STANDALONE.includes(tab) ? (
          <div className="grid gap-4 p-6 lg:grid-cols-3">
            <Skeleton className="h-40 lg:col-span-2" />
            <Skeleton className="h-40" />
            <Skeleton className="h-64 lg:col-span-2" />
          </div>
        ) : summary.isError && !STANDALONE.includes(tab) ? (
          <Empty title="Couldn't load this session's summary" />
        ) : (
          <>
            {tab === "summary" && sm && <SummaryTab s={s} sm={sm} now={now} goTurns={() => setTab("turns")} goFiles={() => setTab("files")} goSubagents={() => setTab("subagents")} goTools={() => setTab("tools")} />}
            {tab === "subagents" && sm && <SubagentsTab s={s} sm={sm} now={now} view={subView} setView={setSubView} />}
            {tab === "turns" && sm && <TurnsTab s={s} sm={sm} now={now} />}
            {tab === "files" && sm && <FilesTab s={s} files={sm.files} now={now} />}
            {tab === "commands" && sm && <CommandsTab s={s} sm={sm} />}
            {tab === "tools" && sm && <ToolsTab s={s} sm={sm} />}
            {tab === "activity" && <ActivityTab s={s} focus={focusEvent} />}
            {tab === "replay" && <ReplayTab s={s} />}
          </>
        )}
      </div>
    </div>
  );
}

function TabBtn({ id, tab, setTab, label, count }: { id: Tab; tab: Tab; setTab: (t: Tab) => void; label: string; count?: number }) {
  const on = tab === id;
  return (
    <button
      type="button"
      role="tab"
      aria-selected={on}
      onClick={() => setTab(id)}
      className={cx("relative -mb-px inline-flex h-10 items-center gap-1.5 px-3 text-[13px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent", on ? "text-fg" : "text-fg-3 hover:text-fg-2")}
    >
      {label}
      {count != null && count > 0 && <span className="rounded-full bg-sunken px-1.5 text-[10px] tabular-nums text-fg-3 ring-1 ring-line">{compact(count)}</span>}
      {on && <span className="absolute inset-x-2 bottom-0 h-0.5 rounded-full bg-accent" />}
    </button>
  );
}

// ---------- header ----------

function Header({ s, sm, now }: { s: Session; sm?: SessionSummary; now: number }) {
  const qc = useQueryClient();
  const attention = useQuery({ queryKey: keys.attentionOpen, queryFn: () => api.attention("open") });
  const waiting = new Set((usePendingApprovals().data ?? []).map((p) => p.id));
  const mine = (attention.data ?? []).filter((a) => a.session_id === s.id && !waiting.has(a.event_id)).sort((a, b) => SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity] || b.ts - a.ts);
  const dismiss = useMutation({
    mutationFn: ({ id, action }: { id: string; action: "dismiss" | "resolve" | "reopen" }) => api.setAttention(id, action),
    onSuccess: (a) => qc.setQueryData<Attention[]>(keys.attentionOpen, (old) => old?.filter((x) => x.id !== a.id)),
  });
  const expanded = useExpanded();
  const a = agentInfo(s.agent);
  const added = sm?.files.reduce((n, f) => n + f.added, 0) ?? 0;
  const removed = sm?.files.reduce((n, f) => n + f.removed, 0) ?? 0;

  return (
    <header className="border-b border-line bg-panel/40 px-6 pt-5 pb-4">
      <div className="flex items-start gap-3">
        <AgentMark agent={s.agent} size="md" />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <h1 className="truncate text-lg font-semibold tracking-tight text-fg">{sessionTitle(s)}</h1>
            <StatusPill status={displayStatus(s, now)} />
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-fg-3">
            <span>
              {a.name}
              {s.agent_version ? ` ${s.agent_version}` : ""}
            </span>
            {s.model && (
              <span className="inline-flex items-center gap-1">
                <Cpu className="size-3.5" />
                {s.model}
              </span>
            )}
            {s.cwd && (
              <span className="inline-flex items-center gap-1 min-w-0" title={s.cwd}>
                <FolderGit2 className="size-3.5" />
                <span className="truncate max-w-[22rem]">{shortPath(s.cwd)}</span>
                <CopyButton text={s.cwd} label="Copy path" />
              </span>
            )}
            {s.git_branch && (
              <span className="inline-flex items-center gap-1">
                <GitBranch className="size-3.5" />
                {s.git_branch}
              </span>
            )}
            <span className="inline-flex items-center gap-1" title={`${absTime(s.started_at)} → ${absTime(s.last_event_at)}`}>
              <Clock className="size-3.5" />
              started {relTime(s.started_at, now)} · {duration(s.last_event_at - s.started_at)}
            </span>
          </div>
        </div>
        <ExportMenu id={s.id} />
        <MuteButton id={s.id} />
        <ContextRing used={s.context_tokens} model={s.model} size={40} />
      </div>

      <dl className="mt-4 grid grid-cols-3 gap-2 sm:grid-cols-6">
        <Metric label="Turns" value={sm ? compact(sm.turn_count) : "–"} />
        <Metric label="Commands" value={sm ? compact(sm.commands) : "–"} sub={sm?.failed_commands ? <span className="text-crit-fg">{sm.failed_commands} failed</span> : undefined} />
        <Metric
          label="Files changed"
          value={sm ? compact(sm.files.length) : "–"}
          sub={
            sm && (added || removed) ? (
              <>
                <span className="text-good-fg">+{compact(added)}</span> <span className="text-crit-fg">−{compact(removed)}</span>
              </>
            ) : undefined
          }
        />
        <Metric label="Tool calls" value={sm ? compact(sm.tools.reduce((n, t) => n + t.n, 0)) : "–"} />
        <Metric label="Issues" value={sm ? compact(sm.issues.length) : "–"} tone={sm?.issues.length ? "warn" : undefined} />
        <Metric label="Tokens" value={compact(s.tokens_in + s.cache_read + s.cache_write + s.tokens_out)} sub={`${compact(s.tokens_out)} out`} />
      </dl>

      <SessionApprovals sessionId={s.id} />
      {mine.length > 0 && (
        <div className="mt-3 space-y-1.5">
          {mine.slice(0, 3).map((x) => (
            <div key={x.id} className={cx("rounded-lg border px-3 py-2", x.severity === "critical" ? "border-crit/35 bg-crit/10" : x.severity === "high" ? "border-serious/35 bg-serious/10" : "border-warn/30 bg-warn/10")}>
              <div className="flex items-center gap-2.5">
                <button type="button" aria-expanded={expanded.isOpen(x.id)} onClick={() => expanded.toggle(x.id)} title="Show the full step" className="flex min-w-0 flex-1 items-center gap-2.5 text-left">
                  <ExpandChevron open={expanded.isOpen(x.id)} />
                  <SeverityIcon severity={x.severity} />
                  <span className="shrink-0 text-[13px] font-medium text-fg">{x.title}</span>
                  {x.detail && !expanded.isOpen(x.id) && <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-fg-2">{x.detail}</span>}
                </button>
                <span className="ml-auto shrink-0 text-[11px] text-fg-3">{relTime(x.ts, now)}</span>
                <button type="button" aria-label="Dismiss" onClick={() => dismiss.mutate({ id: x.id, action: "dismiss" })} className="rounded p-1 text-fg-3 hover:bg-hover hover:text-fg">
                  <X className="size-3.5" />
                </button>
              </div>
              {expanded.isOpen(x.id) && <AlertExpand a={x} compact onAct={(action) => dismiss.mutate({ id: x.id, action })} />}
            </div>
          ))}
          {mine.length > 3 && <p className="text-[11px] text-fg-3">+{mine.length - 3} more in the inbox</p>}
        </div>
      )}
    </header>
  );
}

/** Download this session as Markdown or JSON. Plain links: the browser saves the file. */
function ExportMenu({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent | KeyboardEvent) => {
      if (e instanceof KeyboardEvent ? e.key === "Escape" : !ref.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", close);
    return () => {
      document.removeEventListener("mousedown", close);
      document.removeEventListener("keydown", close);
    };
  }, [open]);
  const item = "block px-3 py-1.5 text-xs text-fg-2 hover:bg-hover hover:text-fg";
  return (
    <div ref={ref} className="relative">
      <Button variant="outline" onClick={() => setOpen((o) => !o)} aria-haspopup="menu" aria-expanded={open} title="Download this session (secrets are already masked)">
        <Download className="size-3.5" />
        Export
      </Button>
      {open && (
        <div role="menu" className="absolute right-0 z-20 mt-1 w-36 overflow-hidden rounded-md border border-line bg-panel py-1 shadow-lg">
          <a role="menuitem" href={api.exportUrl(id, "md")} download className={item} onClick={() => setOpen(false)}>
            Markdown (.md)
          </a>
          <a role="menuitem" href={api.exportUrl(id, "json")} download className={item} onClick={() => setOpen(false)}>
            JSON (.json)
          </a>
        </div>
      )}
    </div>
  );
}

/** Stop (or resume) recording this one session. Already-recorded activity is kept. */
function MuteButton({ id }: { id: string }) {
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ["settings"], queryFn: api.settings, staleTime: 60_000 });
  const muted = settings.data?.muted_ids.includes(id) ?? false;
  const m = useMutation({
    mutationFn: (mute: boolean) => api.setScope("session", id, !mute),
    onSettled: () => qc.invalidateQueries({ queryKey: ["settings"] }),
  });
  const next = m.isPending ? !m.variables : muted;
  return (
    <Button
      variant="outline"
      onClick={() => m.mutate(!muted)}
      disabled={m.isPending || !settings.data}
      title={muted ? "Record this session again from now on" : "Stop recording this session. What's already recorded is kept."}
      className={cx(next && "border-warn/40 text-warn-fg")}
    >
      {next ? <BellOff className="size-3.5" /> : <Bell className="size-3.5" />}
      {next ? "Muted · resume" : "Mute session"}
    </Button>
  );
}

function Metric({ label, value, sub, tone }: { label: string; value: React.ReactNode; sub?: React.ReactNode; tone?: "warn" }) {
  return (
    <div className="rounded-lg border border-line bg-sunken/60 px-3 py-2">
      <dt className="text-[10px] font-medium uppercase tracking-wider text-fg-3">{label}</dt>
      <dd className={cx("mt-0.5 text-base font-semibold tabular-nums", tone === "warn" ? "text-warn-fg" : "text-fg")}>{value}</dd>
      {sub && <dd className="text-[10px] tabular-nums text-fg-3">{sub}</dd>}
    </div>
  );
}

// ---------- summary ----------

function SummaryTab({ s, sm, now, goTurns, goFiles, goSubagents, goTools }: { s: Session; sm: SessionSummary; now: number; goTurns: () => void; goFiles: () => void; goSubagents: () => void; goTools: () => void }) {
  const offset = turnOffset(sm);
  const recentTurns = sm.turns
    .map((t, i) => ({ t, n: t.prompt ? offset + sm.turns.slice(0, i + 1).filter((x) => x.prompt).length : 0 }))
    .filter((x) => x.t.prompt || x.t.commands || x.t.edits)
    .slice(-4)
    .reverse();

  return (
    <div className="h-full overflow-y-auto">
      <div className="grid gap-4 p-6 xl:grid-cols-3">
        <div className="space-y-4 xl:col-span-2">
          <Card>
            <CardHeader title="Where it stands" subtitle="The latest request and the agent's latest reply" />
            <div className="space-y-2 px-4 pb-4">
              <Exchange icon={<User className="size-3.5 text-accent-fg" />} label="You asked" ev={sm.last_prompt} now={now} strong />
              <Exchange icon={<Bot className="size-3.5 text-fg-2" />} label="Agent replied" ev={sm.outcome} now={now} />
            </div>
          </Card>

          {sm.subagent_runs.length > 0 && (
            <Card>
              <CardHeader
                icon={<Network className="size-4" />}
                title="Subagents"
                subtitle={`${sm.subagent_runs.length} run${sm.subagent_runs.length > 1 ? "s" : ""} launched by the main agent`}
                actions={
                  <Button size="xs" onClick={goSubagents}>
                    Open
                  </Button>
                }
              />
              <div className="divide-y divide-line border-t border-line">
                {[...sm.subagent_runs]
                  .reverse()
                  .slice(0, 4)
                  .map((r) => (
                    <button key={r.id} type="button" onClick={goSubagents} className="flex w-full items-center gap-3 px-4 py-2.5 text-left hover:bg-hover">
                      <RunStatus r={r} s={s} now={now} />
                      <span className="shrink-0 text-xs font-medium text-fg">{r.name}</span>
                      <span className="min-w-0 flex-1 truncate text-xs text-fg-2">{r.description ?? "—"}</span>
                      <span className="shrink-0 text-[11px] tabular-nums text-fg-3">{relTime(r.end, now)}</span>
                    </button>
                  ))}
              </div>
            </Card>
          )}

          <Card>
            <CardHeader
              icon={<ListTree className="size-4" />}
              title="Recent turns"
              subtitle="What was asked, what the agent did, and what came of it"
              actions={
                sm.turn_count > 4 && (
                  <Button size="xs" onClick={goTurns}>
                    All {sm.turn_count} turns
                  </Button>
                )
              }
            />
            <div className="space-y-2.5 px-4 pb-4">
              {recentTurns.length === 0 && <p className="text-xs text-fg-3">No turns yet.</p>}
              {recentTurns.map(({ t, n }) => (
                <TurnCard key={t.start} s={s} t={t} n={n} now={now} />
              ))}
            </div>
          </Card>
        </div>

        <div className="space-y-4">
          <Card>
            <CardHeader icon={<ShieldAlert className="size-4" />} title="Issues" subtitle="Errors, failed commands, approvals and risky actions" />
            <div className="px-2 pb-3">
              {sm.issues.length === 0 ? (
                <p className="flex items-center gap-2 px-2 pb-1 text-xs text-good-fg">
                  <CheckCircle2 className="size-3.5" /> No issues in this session.
                </p>
              ) : (
                <ul className="space-y-0.5">
                  {sm.issues.slice(0, 8).map((e) => (
                    <IssueRow key={e.id} ev={e} now={now} />
                  ))}
                  {sm.issues.length > 8 && <li className="px-2 pt-1 text-[11px] text-fg-3">+{sm.issues.length - 8} more</li>}
                </ul>
              )}
            </div>
          </Card>

          <Card>
            <CardHeader
              icon={<FileCode2 className="size-4" />}
              title="Files changed"
              subtitle={sm.files.length ? `${sm.files.length} files, most edited first` : undefined}
              actions={
                sm.files.length > 6 && (
                  <Button size="xs" onClick={goFiles}>
                    All files
                  </Button>
                )
              }
            />
            <div className="px-4 pb-4">
              {sm.files.length === 0 ? <p className="text-xs text-fg-3">No file edits.</p> : <FileMiniList files={sm.files.slice(0, 6)} cwd={s.cwd} />}
            </div>
          </Card>

          <Card>
            <CardHeader
              icon={<Wrench className="size-4" />}
              title="Tools used"
              subtitle="By the main agent and by each subagent"
              actions={
                <Button size="xs" onClick={goTools}>
                  All tools <ChevronRight className="size-3" />
                </Button>
              }
            />
            <div className="px-4 pb-4">
              <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Main agent</p>
              {sm.tools.length === 0 ? <p className="text-xs text-fg-3">No tool calls.</p> : <BarList rows={sm.tools.slice(0, 8).map((t) => ({ key: t.name, label: t.name, value: t.n }))} />}
              {subagentTools(sm).map(([name, tools]) => (
                <div key={name} className="mt-3 border-t border-line pt-3">
                  <p className="mb-1.5 flex items-center gap-1.5 text-[10px] font-semibold uppercase tracking-wider text-fg-3">
                    <Network className="size-3" /> {name}
                  </p>
                  {tools.length === 0 ? <p className="text-xs text-fg-3">No tool calls.</p> : <ToolList tools={tools} />}
                </div>
              ))}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function Exchange({ icon, label, ev, now, strong }: { icon: React.ReactNode; label: string; ev: SessionSummary["outcome"]; now: number; strong?: boolean }) {
  const [open, setOpen] = useState(false);
  return (
    <div className={cx("rounded-lg border px-3 py-2.5", strong ? "border-accent/20 bg-accent/[0.06]" : "border-line bg-sunken/50")}>
      <div className="flex items-center gap-2 text-[11px] text-fg-3">
        {icon}
        <span className="font-medium uppercase tracking-wider">{label}</span>
        {ev && <span className="ml-auto tabular-nums">{relTime(ev.ts, now)}</span>}
      </div>
      {ev ? (
        <>
          <p className={cx("mt-1 line-clamp-3 break-words text-[13px] leading-relaxed", strong ? "font-medium text-fg" : "text-fg-2")}>{ev.summary}</p>
          <button type="button" onClick={() => setOpen((o) => !o)} className="mt-1 inline-flex items-center gap-1 text-[11px] text-fg-3 hover:text-fg-2">
            <ChevronRight className={cx("size-3 transition-transform", open && "rotate-90")} />
            {open ? "Hide full text" : "Show full text"}
          </button>
          {open && (
            <div className="-mx-2 mt-1">
              <EventDetail id={ev.id} />
            </div>
          )}
        </>
      ) : (
        <p className="mt-1 text-xs text-fg-3">Nothing yet.</p>
      )}
    </div>
  );
}

function IssueRow({ ev, now }: { ev: SessionSummary["issues"][number]; now: number }) {
  const [open, setOpen] = useState(false);
  const sev = ev.severity === "none" || ev.severity === "info" ? (ev.kind === "permission_request" ? "warn" : "high") : ev.severity;
  return (
    <li>
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex w-full items-start gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover">
        <SeverityIcon severity={sev} className="size-3.5 mt-0.5" />
        <span className={cx("min-w-0 flex-1 text-xs text-fg-2", open ? "break-words" : "truncate", ev.kind === "command_exec" && "font-mono")}>{ev.summary}</span>
        <span className="shrink-0 text-[10px] tabular-nums text-fg-3">{relTime(ev.ts, now)}</span>
      </button>
      {open && <EventDetail id={ev.id} />}
    </li>
  );
}

function FileMiniList({ files, cwd }: { files: FileStat[]; cwd: string | null }) {
  const max = Math.max(1, ...files.map((f) => f.added + f.removed));
  return (
    <ul className="space-y-2">
      {files.map((f) => (
        <li key={f.path} className="text-xs" title={f.path}>
          <div className="flex items-center gap-2">
            {f.created ? <FilePlus2 className="size-3.5 text-good-fg shrink-0" /> : <FileCode2 className="size-3.5 text-fg-3 shrink-0" />}
            <span className="min-w-0 flex-1 truncate">
              <span className="text-fg">{basename(f.path)}</span>
              <span className="ml-1.5 text-fg-3">{dirname(shortPath(f.path, cwd))}</span>
            </span>
            <span className="shrink-0 tabular-nums text-[11px]">
              <span className="text-good-fg">+{compact(f.added)}</span> <span className="text-crit-fg">−{compact(f.removed)}</span>
            </span>
          </div>
          <ChangeBar added={f.added} removed={f.removed} max={max} />
        </li>
      ))}
    </ul>
  );
}

function ChangeBar({ added, removed, max }: { added: number; removed: number; max: number }) {
  const total = added + removed;
  const w = Math.max(2, (total / max) * 100);
  return (
    <div className="mt-1 ml-5.5 h-1 rounded-full bg-sunken overflow-hidden">
      <div className="flex h-full gap-[2px]" style={{ width: `${w}%` }}>
        {added > 0 && <div className="h-full rounded-full bg-good" style={{ flex: added }} />}
        {removed > 0 && <div className="h-full rounded-full bg-crit" style={{ flex: removed }} />}
      </div>
    </div>
  );
}

// ---------- turns ----------

/** Number of prompted turns older than the ones returned (the server keeps the latest 200). */
function turnOffset(sm: SessionSummary) {
  return sm.turn_count - sm.turns.filter((t) => t.prompt).length;
}

function TurnsTab({ s, sm, now }: { s: Session; sm: SessionSummary; now: number }) {
  const [onlyIssues, setOnlyIssues] = useState(false);
  const offset = turnOffset(sm);
  let n = offset;
  const numbered = sm.turns.map((t) => ({ t, n: t.prompt ? ++n : 0 })).reverse();
  const shown = numbered.filter(({ t }) => (t.prompt || t.commands || t.edits) && (!onlyIssues || t.failed || t.errors || t.flagged));
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-4xl space-y-3 p-6">
        <div className="flex items-center gap-3">
          <p className="flex-1 text-xs text-fg-3">
            Newest first. Each turn shows the request, what the agent did and its reply. Expand a turn to load its steps.
            {offset > 0 && ` Showing the latest ${sm.turns.length} of ${sm.turn_count}.`}
          </p>
          <Segmented label="Turns" value={onlyIssues ? "issues" : "all"} onChange={(v) => setOnlyIssues(v === "issues")} options={[{ value: "all", label: "All" }, { value: "issues", label: "With issues" }]} />
        </div>
        {shown.length === 0 && <Empty title="No turns match" />}
        {shown.map(({ t, n }) => (
          <TurnCard key={t.start} s={s} t={t} n={n} now={now} />
        ))}
      </div>
    </div>
  );
}

function TurnCard({ s, t, n, now }: { s: Session; t: Turn; n: number; now: number }) {
  const [open, setOpen] = useState(false);
  const running = !t.finished && now - t.end < 5 * 60_000 && displayStatus(s, now) !== "idle";
  const issues = t.failed + t.errors + t.flagged;
  return (
    <article className={cx("rounded-xl border bg-panel transition-colors", issues ? "border-crit/25" : "border-line")}>
      <div className="px-4 pt-3 pb-3">
        <div className="flex items-center gap-2 text-[11px] text-fg-3">
          <span className="font-semibold text-fg-2">{n ? `Turn ${n}` : "Before first prompt"}</span>
          <span>·</span>
          <span className="tabular-nums" title={absTime(t.start)}>
            {clock(t.start)}
          </span>
          {t.end > t.start && <span className="tabular-nums">· {duration(t.end - t.start)}</span>}
          <span className="ml-auto">
            {running ? (
              <Tag tone="accent">
                <Loader2 className="size-3 animate-spin" /> In progress
              </Tag>
            ) : t.finished ? (
              <Tag tone="good">
                <CheckCircle2 className="size-3" /> Done
              </Tag>
            ) : null}
          </span>
        </div>
        {t.prompt && <p className="mt-1.5 line-clamp-2 break-words text-[13px] font-medium leading-relaxed text-fg">{t.prompt.summary}</p>}

        <div className="mt-2 flex flex-wrap items-center gap-1.5">
          {t.commands > 0 && (
            <Tag>
              <Terminal className="size-3" /> {t.commands} command{t.commands > 1 ? "s" : ""}
            </Tag>
          )}
          {t.failed > 0 && (
            <Tag tone="crit">
              <XCircle className="size-3" /> {t.failed} failed
            </Tag>
          )}
          {t.edits > 0 && (
            <Tag>
              <FileCode2 className="size-3" /> {t.edits} edit{t.edits > 1 ? "s" : ""}
            </Tag>
          )}
          {t.tools > 0 && (
            <Tag>
              <Wrench className="size-3" /> {t.tools} tool call{t.tools > 1 ? "s" : ""}
            </Tag>
          )}
          {t.errors > 0 && <Tag tone="crit">{t.errors} error{t.errors > 1 ? "s" : ""}</Tag>}
          {t.flagged > 0 && <Tag tone="warn">{t.flagged} flagged</Tag>}
          {t.files.slice(0, 4).map((f) => (
            <span key={f} className="rounded-md bg-sunken px-1.5 py-px font-mono text-[10px] text-fg-3 ring-1 ring-line" title={f}>
              {basename(f)}
            </span>
          ))}
          {t.files.length > 4 && <span className="text-[10px] text-fg-3">+{t.files.length - 4} files</span>}
        </div>
        <ToolList tools={t.tool_usage} className="mt-2" />

        {t.outcome && (
          <div className="mt-2.5 flex gap-2 rounded-lg bg-sunken/60 px-3 py-2 ring-1 ring-line">
            <Bot className="mt-0.5 size-3.5 shrink-0 text-fg-3" />
            <p className="line-clamp-3 break-words text-xs leading-relaxed text-fg-2">{plainText(t.outcome.summary)}</p>
          </div>
        )}
      </div>
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex w-full items-center gap-1.5 border-t border-line px-4 py-2 text-[11px] font-medium text-fg-3 hover:bg-hover hover:text-fg-2 rounded-b-xl">
        <ChevronRight className={cx("size-3.5 transition-transform", open && "rotate-90")} />
        {open ? "Hide steps" : "Show steps"}
      </button>
      {open && <TurnSteps sessionId={s.id} from={t.start} to={t.end} />}
    </article>
  );
}

function TurnSteps({ sessionId, from, to }: { sessionId: string; from: number; to: number }) {
  const q = useQuery({ queryKey: ["turn", sessionId, from, to], queryFn: () => api.events(sessionId, { from, to, limit: 500 }), staleTime: 60_000 });
  const { rows, results } = useMemo(() => attachResults(q.data ?? [], false), [q.data]);
  if (q.isLoading)
    return (
      <div className="flex items-center gap-2 px-4 pb-3 text-xs text-fg-3">
        <Loader2 className="size-3.5 animate-spin" /> Loading steps…
      </div>
    );
  return (
    <div className="border-t border-line px-2 py-2">
      {rows.length >= 500 && <p className="px-2 pb-1 text-[11px] text-fg-3">Showing the first 500 steps of this turn.</p>}
      {rows.map((e) => (
        <EventRow key={e.id} ev={e} result={results.get(e.id)} compact />
      ))}
    </div>
  );
}

/** One-line summaries are Markdown source: drop emphasis marks so "**PASS**" reads "PASS". */
function plainText(s: string) {
  return s.replace(/(\*\*|__)(.+?)\1/g, "$2");
}

// ---------- subagents ----------

/** Tools any run of one subagent type could use (`null` when no run recorded them). */
function typeTools(sm: SessionSummary, t: SessionTools | null | undefined, name: string): string[] | null {
  const all = new Set<string>();
  for (const r of sm.subagent_runs) if (r.name === name) for (const x of t?.runs[r.id] ?? []) all.add(x);
  return all.size ? [...all] : null;
}

/** Tool usage summed per subagent type (e.g. all Explore runs together). */
function subagentTools(sm: SessionSummary): [string, ToolCount[]][] {
  const by = new Map<string, Map<string, number>>();
  for (const r of sm.subagent_runs) {
    const m = by.get(r.name) ?? new Map<string, number>();
    for (const t of r.tool_usage) m.set(t.name, (m.get(t.name) ?? 0) + t.n);
    by.set(r.name, m);
  }
  return [...by].map(([name, m]) => [name, [...m].map(([n, c]) => ({ name: n, n: c })).sort((a, b) => b.n - a.n || a.name.localeCompare(b.name))]);
}

/** Compact "Bash 12 · Read 5 · Edit 3" list of the tools something used. */
function ToolList({ tools, className }: { tools: ToolCount[]; className?: string }) {
  if (!tools.length) return null;
  return (
    <div className={cx("flex flex-wrap items-center gap-1", className)} aria-label="Tools used">
      <Wrench className="mr-0.5 size-3 text-fg-3" aria-hidden />
      {tools.map((t) => (
        <span key={t.name} className="inline-flex items-center gap-1 rounded-md bg-sunken px-1.5 py-px font-mono text-[10px] text-fg-2 ring-1 ring-line">
          {t.name}
          <span className="tabular-nums text-fg-3">{t.n}</span>
        </span>
      ))}
    </div>
  );
}

function Chip({ children, icon, tone }: { children: React.ReactNode; icon?: React.ReactNode; tone?: "warn" | "crit" }) {
  return (
    <Tag tone={tone}>
      {icon}
      {children}
    </Tag>
  );
}

function RunStatus({ r, s, now }: { r: SubagentRun; s: Session; now: number }) {
  if (runActive(r, s, now))
    return (
      <span className="relative flex size-2 shrink-0" title="Running">
        <span className="absolute inline-flex size-full animate-ping rounded-full bg-accent opacity-60" />
        <span className="relative inline-flex size-2 rounded-full bg-accent" />
      </span>
    );
  if (r.failed || r.errors) return <span className="size-2 shrink-0 rounded-full bg-warn" title="Finished with errors" />;
  return <span className="size-2 shrink-0 rounded-full bg-good" title="Finished" />;
}

function SubagentsTab({ s, sm, now, view, setView }: { s: Session; sm: SessionSummary; now: number; view: SubView; setView: (v: SubView) => void }) {
  const runs = [...sm.subagent_runs].reverse();
  const byName = new Map<string, number>();
  for (const r of runs) byName.set(r.name, (byName.get(r.name) ?? 0) + 1);
  const active = runs.filter((r) => runActive(r, s, now)).length;
  // The run the graph asked to open in the list.
  const [focusRun, setFocusRun] = useState<string | null>(null);
  const messages = sm.messages?.length ?? 0;
  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-6 py-2 text-xs text-fg-3">
        <Segmented
          label="Subagents view"
          value={view}
          onChange={setView}
          options={[
            { value: "graph", label: "Graph" },
            { value: "list", label: "List" },
          ]}
        />
        <span>
          {runs.length} run{runs.length > 1 ? "s" : ""}
          {active > 0 && <span className="text-accent-fg"> · {active} running</span>}
          {messages > 0 && ` · ${messages} message${messages > 1 ? "s" : ""}`}
        </span>
        <span aria-hidden>·</span>
        {[...byName].map(([n, c]) => (
          <Tag key={n}>
            {n} × {c}
          </Tag>
        ))}
      </div>
      <div className="min-h-0 flex-1">
        {view === "graph" ? (
          <Suspense
            fallback={
              <div className="flex items-center gap-2 p-6 text-xs text-fg-3">
                <Loader2 className="size-3.5 animate-spin" /> Loading graph…
              </div>
            }
          >
            <AgentGraph
              s={s}
              sm={sm}
              now={now}
              onOpenRun={(r) => {
                setFocusRun(r.id);
                setView("list");
              }}
            />
          </Suspense>
        ) : (
          <div className="h-full overflow-y-auto">
            <div className="mx-auto max-w-5xl space-y-3 p-6">
              {runs.map((r) => (
                <RunCard key={r.id} r={r} s={s} now={now} focus={r.id === focusRun} />
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

function RunCard({ r, s, now, focus = false }: { r: SubagentRun; s: Session; now: number; focus?: boolean }) {
  const [open, setOpen] = useState(focus);
  const running = runActive(r, s, now);
  const ref = useRef<HTMLElement>(null);
  useEffect(() => {
    if (!focus) return;
    setOpen(true);
    ref.current?.scrollIntoView({ block: "start" });
    ref.current?.focus({ preventScroll: true });
  }, [focus]);
  return (
    <article ref={ref} tabIndex={focus ? -1 : undefined} className={cx("rounded-xl border bg-panel outline-none", running ? "border-accent/40" : "border-line", focus && "ring-2 ring-accent/50")}>
      <div className="px-4 py-3">
        <div className="flex items-center gap-2.5">
          <RunStatus r={r} s={s} now={now} />
          <Network className="size-4 shrink-0 text-fg-3" />
          <span className="text-[13px] font-semibold text-fg">{r.name}</span>
          {running ? <Tag tone="accent">Running</Tag> : r.failed || r.errors ? <Tag tone="warn">Errors</Tag> : <Tag tone="good">Done</Tag>}
          <span className="ml-auto shrink-0 text-[11px] tabular-nums text-fg-3" title={absTime(r.start)}>
            {clock(r.start)} · {duration(Math.max(0, r.end - r.start))}
          </span>
        </div>
        {r.description && <p className="mt-1.5 text-xs text-fg-2">{r.description}</p>}
        <div className="mt-2 flex flex-wrap gap-1.5">
          {r.tools > 0 && <Chip icon={<Wrench className="size-3" />}>{r.tools} tool calls</Chip>}
          {r.commands > 0 && <Chip icon={<Terminal className="size-3" />}>{r.commands} commands</Chip>}
          {r.failed > 0 && <Chip tone="crit">{r.failed} failed</Chip>}
          {r.edits > 0 && <Chip icon={<FileCode2 className="size-3" />}>{r.edits} edits</Chip>}
          {r.errors > 0 && <Chip tone="crit">{r.errors} errors</Chip>}
          {r.flagged > 0 && <Chip tone="warn">{r.flagged} flagged</Chip>}
          {r.files.slice(0, 4).map((f) => (
            <Chip key={f}>{basename(f)}</Chip>
          ))}
        </div>
        <ToolList tools={r.tool_usage} className="mt-2" />
        {r.outcome && (
          <div className="mt-2.5 rounded-lg border border-line bg-sunken/50 px-3 py-2 text-xs text-fg-2">
            <span className="mr-1.5 text-[10px] font-medium uppercase tracking-wider text-fg-3">Reported</span>
            {plainText(r.outcome.summary)}
          </div>
        )}
      </div>
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex w-full items-center gap-1.5 rounded-b-xl border-t border-line px-4 py-2 text-[11px] font-medium text-fg-3 hover:bg-hover hover:text-fg-2">
        <ChevronRight className={cx("size-3.5 transition-transform", open && "rotate-90")} />
        {open ? "Hide details" : `Details: summary, files, commands, full activity (${r.events} steps)`}
      </button>
      {open && <RunDetail s={s} r={r} />}
    </article>
  );
}

type RunTab = "summary" | "files" | "commands" | "tools" | "activity";

/** One subagent run, with the same views as a session: summary, files, commands, full activity. */
function RunDetail({ s, r }: { s: Session; r: SubagentRun }) {
  const [tab, setTab] = useState<RunTab>("summary");
  const q = useQuery({ queryKey: ["run", s.id, r.id], queryFn: () => api.events(s.id, { subagent: r.id, limit: 500 }), staleTime: 10_000 });
  const avail = useQuery({ queryKey: ["tools", s.id], queryFn: () => api.sessionTools(s.id), staleTime: 60_000 });
  const { rows, results } = useMemo(() => attachResults(q.data ?? [], false), [q.data]);
  const cmds = rows.filter((e) => e.kind === "command_exec");
  const edits = rows.filter((e) => e.kind === "file_edit");
  const [openFile, setOpenFile] = useState<string | null>(null);
  const tabs: [RunTab, string, number | undefined][] = [
    ["summary", "Summary", undefined],
    ["files", "Files", r.files.length],
    ["commands", "Commands", r.commands],
    ["tools", "Tools", r.tool_usage.length],
    ["activity", "Full activity", r.events],
  ];
  return (
    <div className="border-t border-line">
      <div className="flex items-center gap-1 border-b border-line px-3" role="tablist" aria-label={`${r.name} run views`}>
        {tabs.map(([id, label, n]) => (
          <button
            key={id}
            type="button"
            role="tab"
            aria-selected={tab === id}
            onClick={() => setTab(id)}
            className={cx("relative -mb-px inline-flex h-8 items-center gap-1.5 px-2.5 text-[12px] font-medium", tab === id ? "text-fg" : "text-fg-3 hover:text-fg-2")}
          >
            {label}
            {n !== undefined && <span className="tabular-nums text-[10px] text-fg-3">{n}</span>}
            {tab === id && <span className="absolute inset-x-1.5 -bottom-px h-0.5 rounded-full bg-accent" />}
          </button>
        ))}
      </div>
      {q.isLoading && tab !== "summary" ? (
        <div className="flex items-center gap-2 px-4 py-3 text-xs text-fg-3">
          <Loader2 className="size-3.5 animate-spin" /> Loading…
        </div>
      ) : (
        <div className="px-2 py-2">
          {tab === "summary" && (
            <div className="space-y-3 px-2 py-1">
              {r.description && (
                <div>
                  <p className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Task</p>
                  <p className="text-xs text-fg-2">{r.description}</p>
                </div>
              )}
              <div>
                <p className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Report</p>
                {r.outcome ? <EventDetail id={r.outcome.id} className="px-0 pb-0" /> : <p className="text-xs text-fg-3">No report yet.</p>}
              </div>
              <div>
                <p className="mb-1 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Tools used</p>
                {r.tool_usage.length > 0 ? <ToolList tools={r.tool_usage} /> : <p className="text-xs text-fg-3">No tool calls.</p>}
              </div>
            </div>
          )}
          {tab === "files" &&
            (r.files.length === 0 ? (
              <p className="px-2 py-2 text-xs text-fg-3">No files changed by this run.</p>
            ) : (
              r.files.map((f) => {
                const mine = edits.filter((e) => e.payload.path === f || e.summary === f);
                const isOpen = openFile === f;
                return (
                  <div key={f} className="rounded-md">
                    <button type="button" aria-expanded={isOpen} onClick={() => setOpenFile(isOpen ? null : f)} className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-hover" title={f}>
                      <ChevronRight className={cx("size-3.5 shrink-0 text-fg-3 transition-transform", isOpen && "rotate-90")} />
                      <FileCode2 className="size-3.5 shrink-0 text-fg-3" />
                      <span className="font-medium text-fg">{basename(f)}</span>
                      <span className="truncate text-fg-3">{dirname(shortPath(f, s.cwd))}</span>
                      <span className="ml-auto shrink-0 text-[11px] text-fg-3">{mine.length} edit{mine.length === 1 ? "" : "s"}</span>
                    </button>
                    {isOpen && (
                      <div className="pl-5">
                        {mine.length ? mine.map((e) => <EventRow key={e.id} ev={e} result={results.get(e.id)} compact />) : <p className="px-2 py-1 text-xs text-fg-3">Edits to this file are outside the loaded steps.</p>}
                      </div>
                    )}
                  </div>
                );
              })
            ))}
          {tab === "tools" && (
            <div className="px-2 py-1">
              <ToolsPanel used={r.tool_usage} tools={avail.isLoading ? undefined : (avail.data?.runs[r.id] ?? null)} />
            </div>
          )}
          {tab === "commands" && (cmds.length === 0 ? <p className="px-2 py-2 text-xs text-fg-3">No commands run by this run.</p> : cmds.map((e) => <EventRow key={e.id} ev={e} result={results.get(e.id)} compact />))}
          {tab === "activity" && (
            <>
              {rows.length >= 500 && <p className="px-2 pb-1 text-[11px] text-fg-3">Showing the first 500 steps.</p>}
              {rows.map((e) => (
                <EventRow key={e.id} ev={e} result={results.get(e.id)} compact />
              ))}
            </>
          )}
        </div>
      )}
    </div>
  );
}

// ---------- tools ----------

/** Every tool the main agent and each subagent type could use, with what each used. */
function ToolsTab({ s, sm }: { s: Session; sm: SessionSummary }) {
  const avail = useQuery({ queryKey: ["tools", s.id], queryFn: () => api.sessionTools(s.id), staleTime: 60_000 });
  const tools = (x: string[] | null) => (avail.isLoading ? undefined : x);
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-5xl space-y-4 p-6">
        <p className="text-xs text-fg-3">The tools each agent had available in this session, from its own logs. Highlighted ones were used, with how often. MCP tools are grouped per server: click a server to list its tools.</p>
        <Card>
          <CardHeader icon={<Bot className="size-4" />} title="Main agent" />
          <div className="px-4 pb-4">
            <ToolsPanel used={sm.tools} tools={tools(avail.data?.main ?? null)} />
          </div>
        </Card>
        {subagentTools(sm).map(([name, used]) => (
          <Card key={name}>
            <CardHeader icon={<Network className="size-4" />} title={name} subtitle={`Subagent · ${sm.subagent_runs.filter((r) => r.name === name).length} run(s), tools of all its runs together`} />
            <div className="px-4 pb-4">
              <ToolsPanel used={used} tools={tools(typeTools(sm, avail.data, name))} />
            </div>
          </Card>
        ))}
      </div>
    </div>
  );
}

/** Used tools as bars, then everything it could use (searchable). */
function ToolsPanel({ used, tools }: { used: ToolCount[]; tools: string[] | null | undefined }) {
  const [q, setQ] = useState("");
  return (
    <div className="space-y-3">
      <div>
        <p className="mb-1.5 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Used</p>
        {used.length === 0 ? <p className="text-xs text-fg-3">No tool calls.</p> : <BarList rows={used.slice(0, 12).map((t) => ({ key: t.name, label: t.name, value: t.n }))} />}
        {used.length > 12 && <ToolList tools={used.slice(12)} className="mt-2" />}
      </div>
      <div>
        <div className="mb-1.5 flex items-center gap-2">
          <p className="text-[10px] font-semibold uppercase tracking-wider text-fg-3">Could use</p>
          {tools && tools.length > 12 && (
            <input
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Find a tool…"
              aria-label="Find a tool"
              className="ml-auto h-6 w-44 rounded-md border border-line bg-sunken px-2 text-[11px] text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
            />
          )}
        </div>
        <AvailableTools tools={tools} used={used} filter={q} />
      </div>
    </div>
  );
}

// ---------- files ----------

function FilesTab({ s, files, now }: { s: Session; files: FileStat[]; now: number }) {
  const [open, setOpen] = useState<string | null>(null);
  const events = useQuery({ queryKey: keys.events(s.id), queryFn: () => api.events(s.id), enabled: open != null });
  const max = Math.max(1, ...files.map((f) => f.added + f.removed));
  if (!files.length) return <Empty icon={<FileCode2 className="size-5" />} title="No files changed in this session" />;
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-5xl p-6">
        <Card>
          <table className="w-full text-xs">
            <thead className="text-left text-[10px] uppercase tracking-wider text-fg-3">
              <tr className="border-b border-line">
                <th className="px-4 py-2 font-medium">File</th>
                <th className="px-2 py-2 font-medium text-right">Edits</th>
                <th className="px-2 py-2 font-medium text-right">Lines</th>
                <th className="w-40 px-2 py-2 font-medium" aria-label="Change size" />
                <th className="px-4 py-2 font-medium text-right">Last edited</th>
              </tr>
            </thead>
            <tbody>
              {files.map((f) => {
                const isOpen = open === f.path;
                const edits = (events.data ?? []).filter((e) => e.kind === "file_edit" && (e.payload.path === f.path || e.summary === f.path));
                return (
                  <FileRowGroup key={f.path}>
                    <tr className={cx("cursor-pointer border-b border-line hover:bg-hover", isOpen && "bg-hover")} onClick={() => setOpen(isOpen ? null : f.path)}>
                      <td className="px-4 py-2" title={f.path}>
                        <span className="flex items-center gap-2">
                          <ChevronRight className={cx("size-3.5 text-fg-3 transition-transform shrink-0", isOpen && "rotate-90")} />
                          {f.created ? <FilePlus2 className="size-3.5 text-good-fg shrink-0" /> : <FileCode2 className="size-3.5 text-fg-3 shrink-0" />}
                          <span className="truncate">
                            <span className="font-medium text-fg">{basename(f.path)}</span>
                            <span className="ml-2 text-fg-3">{dirname(shortPath(f.path, s.cwd))}</span>
                          </span>
                          {f.created && <Tag tone="good">new</Tag>}
                        </span>
                      </td>
                      <td className="px-2 py-2 text-right tabular-nums text-fg-2">{f.edits}</td>
                      <td className="px-2 py-2 text-right tabular-nums whitespace-nowrap">
                        <span className="text-good-fg">+{compact(f.added)}</span> <span className="text-crit-fg">−{compact(f.removed)}</span>
                      </td>
                      <td className="px-2 py-2">
                        <div className="-ml-5.5">
                          <ChangeBar added={f.added} removed={f.removed} max={max} />
                        </div>
                      </td>
                      <td className="px-4 py-2 text-right tabular-nums text-fg-3 whitespace-nowrap">{relTime(f.last_ts, now)}</td>
                    </tr>
                    {isOpen && (
                      <tr className="border-b border-line bg-sunken/40">
                        <td colSpan={5} className="px-3 py-2">
                          {events.isLoading ? (
                            <span className="flex items-center gap-2 text-fg-3">
                              <Loader2 className="size-3.5 animate-spin" /> Loading edits…
                            </span>
                          ) : edits.length ? (
                            edits.map((e) => <EventRow key={e.id} ev={e} compact />)
                          ) : (
                            <span className="text-fg-3">Edits to this file are outside the loaded window. Use Full activity.</span>
                          )}
                        </td>
                      </tr>
                    )}
                  </FileRowGroup>
                );
              })}
            </tbody>
          </table>
        </Card>
        <p className="mt-2 text-[11px] text-fg-3">Expand a file to list its edits; expand an edit to load its diff.</p>
      </div>
    </div>
  );
}

function FileRowGroup({ children }: { children: React.ReactNode }) {
  return <>{children}</>;
}

// ---------- commands ----------

function CommandsTab({ s, sm }: { s: Session; sm: SessionSummary }) {
  const [filter, setFilter] = useState<"all" | "failed" | "flagged">(sm.failed_commands ? "failed" : "all");
  const events = useQuery({ queryKey: keys.events(s.id), queryFn: () => api.events(s.id) });
  const { cmds, results } = useMemo(() => {
    const { rows, results } = attachResults(events.data ?? [], false);
    return { cmds: rows.filter((e) => e.kind === "command_exec").reverse(), results };
  }, [events.data]);
  const failed = (e: AgentEvent) => {
    const x = e.payload.exit_code as number | null | undefined;
    const r = results.get(e.id);
    return (x != null && x !== 0) || r?.payload.is_error === true || r?.payload.is_error === 1;
  };
  const shown = cmds.filter((e) => (filter === "failed" ? failed(e) : filter === "flagged" ? SEVERITY_RANK[e.severity] >= 2 : true));
  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-5xl p-6 space-y-3">
        <div className="flex items-center gap-3">
          <p className="flex-1 text-xs text-fg-3">Newest first. Expand a command to load its output.</p>
          <Segmented
            label="Commands"
            value={filter}
            onChange={setFilter}
            options={[
              { value: "all", label: "All", count: cmds.length },
              { value: "failed", label: "Failed", count: cmds.filter(failed).length },
              { value: "flagged", label: "Flagged", count: cmds.filter((e) => SEVERITY_RANK[e.severity] >= 2).length },
            ]}
          />
        </div>
        <Card className="p-1.5">
          {events.isLoading && <Skeleton className="h-40" />}
          {!events.isLoading && shown.length === 0 && <Empty title="No commands match" />}
          {shown.map((e) => (
            <EventRow key={e.id} ev={e} result={results.get(e.id)} compact />
          ))}
        </Card>
      </div>
    </div>
  );
}

// ---------- full activity ----------

const GROUPS: { id: string; label: string; kinds: EventKind[] | null }[] = [
  { id: "all", label: "All", kinds: null },
  { id: "talk", label: "Conversation", kinds: ["prompt", "assistant_message"] },
  { id: "cmd", label: "Commands", kinds: ["command_exec"] },
  { id: "edit", label: "Edits", kinds: ["file_edit"] },
  { id: "tool", label: "Tools", kinds: ["tool_call", "mcp_call", "subagent_start", "subagent_stop"] },
];

function ActivityTab({ s, focus }: { s: Session; focus?: string }) {
  const events = useQuery({ queryKey: keys.events(s.id), queryFn: () => api.events(s.id) });
  const [group, setGroup] = useState("all");
  const [thinking, setThinking] = useState(false);
  const [text, setText] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const [stuck, setStuck] = useState(true);

  const { rows, results } = useMemo(() => {
    const { rows, results } = attachResults(events.data ?? [], thinking);
    const g = GROUPS.find((x) => x.id === group)?.kinds;
    const needle = text.trim().toLowerCase();
    return { rows: rows.filter((e) => (!g || g.includes(e.kind)) && (!needle || e.summary.toLowerCase().includes(needle))), results };
  }, [events.data, group, thinking, text]);

  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroller.current, estimateSize: () => 34, overscan: 16, getItemKey: (i) => rows[i]!.id });

  // Jump to one step (from an alert): stop following the tail, scroll it into the middle, open it.
  const focusIdx = focus ? rows.findIndex((e) => e.id === focus) : -1;
  const [focusMissing, setFocusMissing] = useState(false);
  useEffect(() => {
    if (!focus || !events.data) return;
    if (focusIdx < 0) {
      setFocusMissing(true);
      return;
    }
    setFocusMissing(false);
    setStuck(false);
    v.scrollToIndex(focusIdx, { align: "center" });
    // Rows are measured as they render; settle once more after layout.
    const t = setTimeout(() => v.scrollToIndex(focusIdx, { align: "center" }), 120);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focus, focusIdx >= 0, events.data === undefined]);

  useEffect(() => {
    if (stuck && rows.length && !(focus && focusIdx >= 0)) {
      v.scrollToIndex(rows.length - 1, { align: "end" });
      requestAnimationFrame(() => scroller.current && (scroller.current.scrollTop = scroller.current.scrollHeight));
    }
  }, [rows.length, stuck, v]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="flex flex-wrap items-center gap-2 border-b border-line px-6 py-2.5">
        <Segmented label="Kinds" value={group} onChange={setGroup} options={GROUPS.map((g) => ({ value: g.id, label: g.label }))} />
        <label className="ml-1 inline-flex items-center gap-1.5 text-[11px] text-fg-3">
          <input type="checkbox" checked={thinking} onChange={(e) => setThinking(e.target.checked)} className="accent-[var(--accent)]" />
          Thinking
        </label>
        <input
          value={text}
          onChange={(e) => setText(e.target.value)}
          placeholder="Filter…"
          aria-label="Filter activity"
          className="ml-auto h-7 w-48 rounded-md border border-line bg-sunken px-2 text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
        />
      </div>
      <p className="border-b border-line bg-sunken/40 px-6 py-1.5 text-[11px] text-fg-3">
        One line per step. Prompts, output and diffs load only when you expand a row.
        {(events.data?.length ?? 0) >= 1000 && " Showing the latest 1,000 steps."}
      </p>
      {focus && focusMissing && (
        <p className="border-b border-line bg-warn/10 px-6 py-1.5 text-[11px] text-warn-fg">That step isn't in the list: it's hidden by the filters above or older than the latest 1,000 steps.</p>
      )}
      <div
        ref={scroller}
        className="relative min-h-0 flex-1 overflow-y-auto px-4 py-2"
        onScroll={(e) => {
          const el = e.currentTarget;
          setStuck(el.scrollHeight - el.scrollTop - el.clientHeight < 120);
        }}
      >
        {events.isLoading && (
          <div className="space-y-2 p-2">
            {[0, 1, 2, 3, 4, 5].map((i) => (
              <Skeleton key={i} className="h-7" />
            ))}
          </div>
        )}
        {events.data && rows.length === 0 && <Empty title="Nothing matches" />}
        <div className="relative mx-auto max-w-5xl" style={{ height: v.getTotalSize() }}>
          {v.getVirtualItems().map((it) => {
            const e = rows[it.index]!;
            return (
              <div key={it.key} data-index={it.index} ref={v.measureElement} className="absolute inset-x-0" style={{ transform: `translateY(${it.start}px)` }}>
                <EventRow ev={e} result={results.get(e.id)} defaultOpen={e.id === focus} highlight={e.id === focus} />
              </div>
            );
          })}
        </div>
        {!stuck && rows.length > 0 && (
          <button type="button" onClick={() => setStuck(true)} className="sticky bottom-3 left-full mr-2 inline-flex items-center gap-1 rounded-full bg-accent px-3 py-1.5 text-xs font-medium text-white shadow-lg hover:brightness-110">
            <ArrowDown className="size-3.5" /> Latest
          </button>
        )}
      </div>
    </div>
  );
}

