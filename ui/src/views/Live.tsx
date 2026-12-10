import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { GitBranch, Folder, Cpu, ArrowDown, Bell } from "lucide-react";
import { api } from "../api";
import type { AgentEvent, Session } from "../types";
import { EventView } from "../components/EventView";
import { agentInfo, basename, displayStatus, relTime, STATUS_STYLE, tokens, absTime } from "../format";
import { useNow } from "../hooks";

export function Live({ selected, onSelect, agentFilter }: { selected: string | null; onSelect: (id: string) => void; agentFilter: string | null }) {
  const now = useNow(5000);
  const sessions = useQuery({ queryKey: ["sessions"], queryFn: api.sessions });
  const list = useMemo(() => (sessions.data ?? []).filter((s) => !agentFilter || s.agent === agentFilter), [sessions.data, agentFilter]);

  // Default to the most recently active session.
  useEffect(() => {
    if (!selected && list[0]) onSelect(list[0].id);
  }, [selected, list, onSelect]);

  const active = list.filter((s) => ["working", "waiting"].includes(displayStatus(s, now)));
  const recent = list.filter((s) => !["working", "waiting"].includes(displayStatus(s, now)));
  const current = list.find((s) => s.id === selected) ?? sessions.data?.find((s) => s.id === selected);

  return (
    <div className="flex h-full min-h-0">
      <aside className="w-80 shrink-0 border-r border-slate-800 overflow-y-auto" aria-label="Sessions">
        {sessions.isLoading && <p className="p-4 text-sm text-slate-500">Loading sessions…</p>}
        {sessions.isError && <p className="p-4 text-sm text-red-400">Can't reach the FleetPerch daemon.</p>}
        {sessions.data && list.length === 0 && <EmptySessions />}
        {active.length > 0 && <SectionLabel>Active · {active.length}</SectionLabel>}
        {active.map((s) => (
          <SessionCard key={s.id} s={s} now={now} selected={s.id === selected} onClick={() => onSelect(s.id)} />
        ))}
        {recent.length > 0 && <SectionLabel>Recent</SectionLabel>}
        {recent.map((s) => (
          <SessionCard key={s.id} s={s} now={now} selected={s.id === selected} onClick={() => onSelect(s.id)} />
        ))}
      </aside>
      <section className="flex-1 min-w-0 flex flex-col">{current ? <Timeline session={current} now={now} /> : null}</section>
    </div>
  );
}

function SectionLabel({ children }: { children: React.ReactNode }) {
  return <div className="px-4 pt-4 pb-1 text-[11px] font-semibold uppercase tracking-wider text-slate-500">{children}</div>;
}

function EmptySessions() {
  return (
    <div className="p-4 text-sm text-slate-400 space-y-2">
      <p className="text-slate-200 font-medium">No agent sessions yet</p>
      <p>Start Claude Code or Codex in any project. Sessions show up here as they happen.</p>
      <p>
        To get alerts when an agent waits for approval, run <code className="text-sky-300">fleetperch init</code>.
      </p>
    </div>
  );
}

function SessionCard({ s, now, selected, onClick }: { s: Session; now: number; selected: boolean; onClick: () => void }) {
  const st = STATUS_STYLE[displayStatus(s, now)];
  const a = agentInfo(s.agent);
  return (
    <button
      type="button"
      onClick={onClick}
      aria-current={selected}
      className={`w-full text-left px-4 py-3 border-l-2 transition-colors focus-visible:outline focus-visible:outline-sky-500 ${
        selected ? "bg-slate-800/70 border-sky-400" : "border-transparent hover:bg-slate-900"
      }`}
    >
      <div className="flex items-center gap-2">
        <span className={`size-5 rounded text-[10px] font-bold text-white grid place-items-center ${a.color}`} title={a.name}>
          {a.short}
        </span>
        <span className="truncate text-sm font-medium text-slate-100 flex-1">{s.title || basename(s.cwd) || s.id.slice(0, 8)}</span>
        {s.open_attention > 0 && (
          <span className="rounded-full bg-amber-500 text-slate-950 text-[11px] font-bold px-1.5 min-w-5 text-center" aria-label={`${s.open_attention} need attention`}>
            {s.open_attention}
          </span>
        )}
      </div>
      <div className="mt-1.5 flex items-center gap-2 text-xs text-slate-400">
        <span className={`size-2 rounded-full ${st.dot}`} />
        <span className={st.text}>{st.label}</span>
        <span className="text-slate-600">·</span>
        <span title={absTime(s.last_event_at)}>{relTime(s.last_event_at, now)}</span>
        {s.cwd && (
          <>
            <span className="text-slate-600">·</span>
            <span className="truncate">{basename(s.cwd)}</span>
          </>
        )}
      </div>
    </button>
  );
}

function Timeline({ session: s, now }: { session: Session; now: number }) {
  const events = useQuery({ queryKey: ["events", s.id], queryFn: () => api.events(s.id) });
  const scroller = useRef<HTMLDivElement>(null);
  const [stuck, setStuck] = useState(true);

  // Attach tool results to their calls instead of showing them as separate rows.
  const { rows, results } = useMemo(() => {
    const evs = events.data ?? [];
    const callIds = new Set(evs.filter((e) => e.kind !== "tool_result").map((e) => e.id));
    const results = new Map<string, AgentEvent>();
    const rows: AgentEvent[] = [];
    for (const e of evs) {
      if (e.kind === "tool_result" && e.parent_id && callIds.has(e.parent_id)) results.set(e.parent_id, e);
      else rows.push(e);
    }
    return { rows, results };
  }, [events.data]);

  // Follow new events while the user is at the bottom.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stuck) el.scrollTop = el.scrollHeight;
  }, [rows.length, stuck, s.id]);
  useEffect(() => setStuck(true), [s.id]);

  const st = STATUS_STYLE[displayStatus(s, now)];
  const a = agentInfo(s.agent);
  return (
    <>
      <header className="px-6 py-3 border-b border-slate-800 flex flex-wrap items-center gap-x-4 gap-y-1">
        <h2 className="text-base font-semibold text-slate-100 truncate max-w-full">{s.title || basename(s.cwd) || s.id}</h2>
        <span className={`inline-flex items-center gap-1.5 text-xs ${st.text}`}>
          <span className={`size-2 rounded-full ${st.dot}`} />
          {st.label}
        </span>
        <div className="w-full flex flex-wrap gap-x-4 gap-y-1 text-xs text-slate-400">
          <span>{a.name}{s.agent_version ? ` ${s.agent_version}` : ""}</span>
          {s.model && (
            <span className="inline-flex items-center gap-1">
              <Cpu className="size-3.5" />
              {s.model}
            </span>
          )}
          {s.cwd && (
            <span className="inline-flex items-center gap-1" title={s.cwd}>
              <Folder className="size-3.5" />
              {s.cwd}
            </span>
          )}
          {s.git_branch && (
            <span className="inline-flex items-center gap-1">
              <GitBranch className="size-3.5" />
              {s.git_branch}
            </span>
          )}
          <span title={`input ${s.tokens_in} · output ${s.tokens_out} · cache read ${s.cache_read} · cache write ${s.cache_write}`}>
            {tokens(s.tokens_in + s.cache_read + s.cache_write)} in · {tokens(s.tokens_out)} out
          </span>
          {s.context_tokens > 0 && <span>context {tokens(s.context_tokens)}</span>}
          {s.open_attention > 0 && (
            <span className="inline-flex items-center gap-1 text-amber-300">
              <Bell className="size-3.5" />
              {s.open_attention} need attention
            </span>
          )}
        </div>
      </header>
      <div
        ref={scroller}
        className="flex-1 overflow-y-auto px-6 py-4 relative"
        onScroll={(e) => {
          const el = e.currentTarget;
          setStuck(el.scrollHeight - el.scrollTop - el.clientHeight < 80);
        }}
      >
        {events.isLoading && <p className="text-sm text-slate-500">Loading timeline…</p>}
        {rows.length === 1000 && <p className="text-xs text-slate-500 pb-2">Showing the latest 1,000 events.</p>}
        <div className="max-w-4xl">
          {rows.map((e) => (
            <EventView key={e.id} ev={e} result={results.get(e.id)} />
          ))}
        </div>
        {!stuck && (
          <button
            type="button"
            onClick={() => setStuck(true)}
            className="sticky bottom-2 left-full mr-2 inline-flex items-center gap-1 rounded-full bg-sky-600 px-3 py-1.5 text-xs text-white shadow-lg hover:bg-sky-500"
          >
            <ArrowDown className="size-3.5" /> Latest
          </button>
        )}
      </div>
    </>
  );
}
