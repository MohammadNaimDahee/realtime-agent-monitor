import { useDeferredValue, useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Loader2, Search as SearchIcon, X } from "lucide-react";
import { api, keys } from "../api";
import type { EventKind, SearchHit } from "../types";
import { agentInfo, clock, KIND_LABEL, sessionTitle, sortAgents } from "../format";
import { AgentDot, Card, cx, Empty, Kbd } from "../components/ui";
import { EventDetail, KindIcon } from "../components/EventView";

/** FTS5 snippets mark matches with « ». Render them as <mark> without using innerHTML. */
function Snippet({ text }: { text: string }) {
  const parts = text.split(/(«[^»]*»)/g);
  return (
    <>
      {parts.map((p, i) =>
        p.startsWith("«") ? (
          <mark key={i} className="rounded bg-warn/25 px-0.5 text-fg">
            {p.slice(1, -1)}
          </mark>
        ) : (
          <span key={i}>{p}</span>
        ),
      )}
    </>
  );
}

const KIND_FILTERS: { id: string; label: string; kinds: EventKind[] }[] = [
  { id: "prompt", label: "Prompts", kinds: ["prompt"] },
  { id: "reply", label: "Replies", kinds: ["assistant_message"] },
  { id: "cmd", label: "Commands", kinds: ["command_exec"] },
  { id: "edit", label: "Edits", kinds: ["file_edit"] },
  { id: "tool", label: "Tools", kinds: ["tool_call", "mcp_call", "tool_result"] },
];

export function Search({ initial, onQuery, onOpen }: { initial: string; onQuery: (q: string) => void; onOpen: (sessionId: string) => void }) {
  const [q, setQ] = useState(initial);
  const query = useDeferredValue(q.trim());
  const [kind, setKind] = useState<string | null>(null);
  const [agent, setAgent] = useState<string | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const results = useQuery({ queryKey: ["search", query], queryFn: () => api.search(query), enabled: query.length >= 2 });
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions });
  const byId = useMemo(() => new Map((sessions.data ?? []).map((s) => [s.id, s])), [sessions.data]);

  useEffect(() => {
    const t = setTimeout(() => onQuery(query), 400);
    return () => clearTimeout(t);
  }, [query, onQuery]);

  const filtered = useMemo(() => {
    const kinds = KIND_FILTERS.find((k) => k.id === kind)?.kinds;
    return (results.data ?? []).filter((h) => (!kinds || kinds.includes(h.event.kind)) && (!agent || h.event.agent === agent));
  }, [results.data, kind, agent]);

  const byDay = useMemo(() => {
    const m = new Map<string, SearchHit[]>();
    for (const h of filtered) {
      const d = new Date(h.event.ts).toLocaleDateString([], { weekday: "long", month: "long", day: "numeric", year: "numeric" });
      m.set(d, [...(m.get(d) ?? []), h]);
    }
    return [...m.entries()];
  }, [filtered]);
  const agents = sortAgents((results.data ?? []).map((h) => h.event.agent));

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-4xl px-6 py-6">
        <h1 className="text-xl font-semibold tracking-tight text-fg">Search</h1>
        <p className="mt-0.5 text-sm text-fg-3">Full-text search across every prompt, command, file and reply on this machine.</p>
        <label className="relative mt-4 block">
          <span className="sr-only">Search all agent activity</span>
          <SearchIcon className="pointer-events-none absolute left-3.5 top-1/2 size-4 -translate-y-1/2 text-fg-3" />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search prompts, commands, files, output…"
            className="h-11 w-full rounded-xl border border-line-strong bg-panel pl-10 pr-10 text-sm text-fg shadow-sm placeholder:text-fg-3 focus:border-accent/70 focus:outline-none focus:ring-4 focus:ring-accent/10"
          />
          {results.isFetching ? (
            <Loader2 className="absolute right-3.5 top-1/2 size-4 -translate-y-1/2 animate-spin text-fg-3" />
          ) : (
            q && (
              <button type="button" aria-label="Clear" onClick={() => setQ("")} className="absolute right-3 top-1/2 -translate-y-1/2 rounded p-0.5 text-fg-3 hover:text-fg">
                <X className="size-4" />
              </button>
            )
          )}
        </label>

        {results.data && (
          <div className="mt-3 flex flex-wrap items-center gap-1.5">
            <Chip on={!kind} onClick={() => setKind(null)}>
              All types
            </Chip>
            {KIND_FILTERS.map((k) => (
              <Chip key={k.id} on={kind === k.id} onClick={() => setKind(kind === k.id ? null : k.id)}>
                {k.label}
              </Chip>
            ))}
            {agents.length > 1 && <span className="mx-1 h-4 w-px bg-line" />}
            {agents.length > 1 &&
              agents.map((a) => (
                <Chip key={a} on={agent === a} onClick={() => setAgent(agent === a ? null : a)}>
                  <AgentDot agent={a} /> {agentInfo(a).name}
                </Chip>
              ))}
            <span className="ml-auto text-[11px] text-fg-3 tabular-nums">
              {filtered.length} of {results.data.length}
              {results.data.length >= 200 ? "+" : ""} results
            </span>
          </div>
        )}

        {query.length < 2 && (
          <Empty icon={<SearchIcon className="size-5" />} title="Search everything your agents did" className="py-16">
            Try a file name, an error message or a command like <span className="font-mono text-fg-2">git push</span>. Press <Kbd>/</Kbd> anywhere to come back here.
          </Empty>
        )}
        {results.data && filtered.length === 0 && <Empty title="No results" className="py-16" />}

        <div className="mt-4 space-y-5">
          {byDay.map(([day, hits]) => (
            <section key={day}>
              <h2 className="mb-1.5 text-[11px] font-semibold uppercase tracking-wider text-fg-3">{day}</h2>
              <Card className="divide-y divide-line overflow-hidden">
                {hits.map((h) => {
                  const s = byId.get(h.event.session_id);
                  const isOpen = open === h.event.id;
                  return (
                    <div key={h.event.id}>
                      <div className="flex items-start gap-3 px-4 py-2.5 hover:bg-hover">
                        <span className="mt-0.5">
                          <KindIcon kind={h.event.kind} />
                        </span>
                        <button type="button" onClick={() => setOpen(isOpen ? null : h.event.id)} aria-expanded={isOpen} className="min-w-0 flex-1 text-left">
                          <span className={cx("block break-words text-[13px] text-fg-2", h.event.kind === "command_exec" && "font-mono text-xs")}>
                            <Snippet text={h.snippet || h.event.summary} />
                          </span>
                          <span className="mt-1 flex items-center gap-1.5 text-[11px] text-fg-3">
                            <AgentDot agent={h.event.agent} className="size-1.5" />
                            {KIND_LABEL[h.event.kind]} · {clock(h.event.ts)}
                          </span>
                        </button>
                        <button type="button" onClick={() => onOpen(h.event.session_id)} className="max-w-[14rem] shrink-0 truncate rounded-md px-2 py-1 text-[11px] text-fg-3 ring-1 ring-line hover:text-fg">
                          {s ? sessionTitle(s) : "Open session"}
                        </button>
                      </div>
                      {isOpen && <EventDetail id={h.event.id} />}
                    </div>
                  );
                })}
              </Card>
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}

function Chip({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={cx("inline-flex h-6 items-center gap-1.5 rounded-full border px-2.5 text-[11px] font-medium transition-colors", on ? "border-accent/50 bg-accent/12 text-accent-fg" : "border-line text-fg-3 hover:text-fg-2")}
    >
      {children}
    </button>
  );
}
