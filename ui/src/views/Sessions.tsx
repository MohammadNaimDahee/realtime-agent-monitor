import { useEffect, useId, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ListFilter, Network, Search as SearchIcon, Sparkles } from "lucide-react";
import { api, keys } from "../api";
import type { Session } from "../types";
import { basename, compact, displayStatus, isActive, relTime, sessionTitle, localDay } from "../format";
import { href, useNow } from "../hooks";
import { AgentMark, cx, Empty, Segmented, Skeleton, StatusDot, Tag } from "../components/ui";
import { SessionDetail } from "./SessionDetail";

type Filter = "all" | "active" | "attention";

export function Sessions({ selected, tab, focusEvent, onSelect, agentFilter }: { selected: string | null; tab?: string; focusEvent?: string; onSelect: (id: string | null, replace?: boolean) => void; agentFilter: string | null }) {
  const now = useNow(10_000);
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions });
  const settings = useQuery({ queryKey: ["settings"], queryFn: api.settings, staleTime: 60_000 });
  const muted = useMemo(() => new Set(settings.data?.muted_ids ?? []), [settings.data]);
  const subCounts = useQuery({ queryKey: ["subagent-counts"], queryFn: api.subagentCounts, staleTime: 15_000, refetchInterval: 30_000 });
  const [q, setQ] = useState("");
  const [filter, setFilter] = useState<Filter>("all");

  const all = useMemo(() => (sessions.data ?? []).filter((s) => !agentFilter || s.agent === agentFilter), [sessions.data, agentFilter]);
  const list = useMemo(() => {
    const needle = q.trim().toLowerCase();
    return all.filter((s) => {
      if (filter === "active" && !isActive(displayStatus(s, now))) return false;
      if (filter === "attention" && !(s.open_attention > 0 || s.status === "waiting")) return false;
      if (!needle) return true;
      return [s.title, s.cwd, s.git_branch, s.model, s.agent].some((v) => v?.toLowerCase().includes(needle));
    });
  }, [all, q, filter, now]);

  const groups = useMemo(() => {
    const today = localDay(now);
    const g: { label: string; items: Session[] }[] = [
      { label: "Needs you", items: [] },
      { label: "Working", items: [] },
      { label: "Today", items: [] },
      { label: "Earlier", items: [] },
    ];
    for (const s of list) {
      const st = displayStatus(s, now);
      if (st === "waiting") g[0]!.items.push(s);
      else if (st === "working") g[1]!.items.push(s);
      else if (localDay(s.last_event_at) === today) g[2]!.items.push(s);
      else g[3]!.items.push(s);
    }
    return g.filter((x) => x.items.length);
  }, [list, now]);

  // Default to the most relevant session.
  useEffect(() => {
    if (!selected && groups[0]?.items[0]) onSelect(groups[0].items[0].id, true);
  }, [selected, groups, onSelect]);

  const current = selected ? sessions.data?.find((s) => s.id === selected) : undefined;
  const activeCount = all.filter((s) => isActive(displayStatus(s, now))).length;
  const attnCount = all.filter((s) => s.open_attention > 0 || s.status === "waiting").length;

  return (
    <div className="flex h-full min-h-0">
      <aside className="flex w-[340px] shrink-0 flex-col border-r border-line bg-panel/40" aria-label="Sessions">
        <div className="space-y-2.5 border-b border-line p-3">
          <label className="relative block">
            <span className="sr-only">Filter sessions</span>
            <SearchIcon className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-fg-3" />
            <input
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder="Filter by title, project, branch…"
              className="h-8 w-full rounded-lg border border-line bg-sunken pl-8 pr-2 text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
            />
          </label>
          <div className="flex items-center gap-2">
            <ListFilter className="size-3.5 text-fg-3" />
            <Segmented
              label="Show"
              value={filter}
              onChange={setFilter}
              options={[
                { value: "all", label: "All", count: all.length },
                { value: "active", label: "Active", count: activeCount },
                { value: "attention", label: "Needs you", count: attnCount },
              ]}
            />
          </div>
        </div>
        <div className="flex-1 overflow-y-auto pb-4">
          {sessions.isLoading && (
            <div className="space-y-2 p-3">
              {[0, 1, 2, 3, 4].map((i) => (
                <Skeleton key={i} className="h-14" />
              ))}
            </div>
          )}
          {sessions.isError && <p className="p-4 text-sm text-crit-fg">Can't reach the FleetPerch daemon.</p>}
          {sessions.data && list.length === 0 && (
            <Empty title={all.length ? "No matching sessions" : "No agent sessions yet"}>
              {all.length ? "Try another filter." : "Start Claude Code or Codex in any project. Sessions show up here as they happen."}
            </Empty>
          )}
          {groups.map((g) => (
            <div key={g.label}>
              <div className="sticky top-0 z-[1] bg-panel/95 px-4 pb-1 pt-3 text-[10px] font-semibold uppercase tracking-wider text-fg-3 backdrop-blur">
                {g.label} <span className="ml-1 tabular-nums font-normal">{g.items.length}</span>
              </div>
              {g.items.map((s) => (
                <SessionItem key={s.id} s={s} now={now} selected={s.id === selected} onClick={() => onSelect(s.id)} muted={muted.has(s.id)} subagents={subCounts.data?.[s.id]?.n ?? 0} />
              ))}
            </div>
          ))}
        </div>
      </aside>
      <section className="min-w-0 flex-1">
        {current ? (
          <SessionDetail key={current.id} session={current} now={now} initialTab={tab} focusEvent={focusEvent} />
        ) : (
          <Empty icon={<Sparkles className="size-5" />} title="Pick a session" className="h-full">
            Select a session on the left to see what was asked, what the agent did and what came of it.
          </Empty>
        )}
      </section>
    </div>
  );
}

function SessionItem({ s, now, selected, onClick, muted, subagents }: { s: Session; now: number; selected: boolean; onClick: () => void; muted: boolean; subagents: number }) {
  const st = displayStatus(s, now);
  const meta = useId();
  // The row is one link-like button stretched over the whole row (its ::after), plus a separate
  // subagent badge button on top of it, so there is no button inside a button.
  return (
    <div
      className={cx(
        "relative mx-2 flex w-[calc(100%-1rem)] items-start gap-2.5 rounded-lg px-2.5 py-2.5 text-left transition-colors",
        selected ? "bg-raised ring-1 ring-line-strong" : "hover:bg-hover",
      )}
    >
      <AgentMark agent={s.agent} />
      <span className="min-w-0 flex-1">
        <span className="flex items-center gap-2">
          <button
            type="button"
            onClick={onClick}
            aria-current={selected}
            aria-describedby={meta}
            className="min-w-0 truncate text-left text-[13px] font-medium text-fg outline-none after:absolute after:inset-0 after:rounded-lg after:content-[''] focus-visible:after:outline-2 focus-visible:after:outline-accent"
          >
            {sessionTitle(s)}
          </button>
          {s.open_attention > 0 && <Tag tone="warn">{s.open_attention}</Tag>}
          {subagents > 0 && (
            <a
              href={href({ view: "sessions", session: s.id, tab: "graph" })}
              className="relative z-[1] shrink-0 rounded-md focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent [&>span]:hover:border-accent/40 [&>span]:hover:text-fg"
              aria-label={`Show the graph of ${subagents} subagent run${subagents > 1 ? "s" : ""} and their messages`}
              title={`${subagents} subagent run${subagents > 1 ? "s" : ""}: show the agent graph`}
            >
              <Tag>
                <Network className="size-3" aria-hidden />
                {subagents}
              </Tag>
            </a>
          )}
          {muted && <Tag title="Not recording new activity">muted</Tag>}
        </span>
        <span id={meta} className="mt-1 flex items-center gap-1.5 text-[11px] text-fg-3">
          <StatusDot status={st} />
          <span className="sr-only">{st},</span>
          <span className="truncate">{basename(s.cwd) || "—"}</span>
          {s.git_branch && <span className="truncate opacity-80">· {s.git_branch}</span>}
        </span>
      </span>
      <span className="shrink-0 text-right text-[10px] tabular-nums text-fg-3">
        <span className="block">{relTime(s.last_event_at, now)}</span>
        <span className="block mt-1">{compact(s.event_count)} ev</span>
      </span>
    </div>
  );
}
