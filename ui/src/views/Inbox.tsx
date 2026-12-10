import { useEffect, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpRight, BellOff, Check, RotateCcw, X } from "lucide-react";
import { api, keys } from "../api";
import type { Attention, Severity } from "../types";
import { absTime, relTime, sessionTitle, SEVERITY_RANK, SEVERITY_STYLE } from "../format";
import { eventHref, useHotkeys, useNow } from "../hooks";
import { AlertExpand, ExpandChevron, useExpanded } from "../components/AlertItem";
import { ApprovalList, usePendingApprovals } from "../components/Approvals";
import { AgentMark, Button, Card, cx, Empty, Kbd, Segmented, SeverityBadge, SeverityIcon, Skeleton } from "../components/ui";

type SevFilter = "all" | Severity;

export function Inbox({ onOpen }: { onOpen: (sessionId: string) => void }) {
  const now = useNow(10_000);
  const qc = useQueryClient();
  const [mode, setMode] = useState<"open" | "all">("open");
  const [sev, setSev] = useState<SevFilter>("all");
  const [cursor, setCursor] = useState(0);
  const items = useQuery({ queryKey: mode === "open" ? keys.attentionOpen : ["attention", "all"], queryFn: () => api.attention(mode) });
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions });
  const byId = useMemo(() => new Map((sessions.data ?? []).map((s) => [s.id, s])), [sessions.data]);

  const pending = usePendingApprovals().data ?? [];
  const waitingIds = new Set(pending.map((p) => p.id));

  const counts = useMemo(() => {
    const c: Record<string, number> = { all: 0, critical: 0, high: 0, warn: 0, info: 0 };
    for (const a of items.data ?? []) {
      c.all!++;
      c[a.severity] = (c[a.severity] ?? 0) + 1;
    }
    return c;
  }, [items.data]);

  const sorted = useMemo(
    () =>
      [...(items.data ?? [])]
        .filter((a) => sev === "all" || a.severity === sev)
        // Prompts answerable here are shown as cards above, not twice.
        .filter((a) => !(a.status === "open" && waitingIds.has(a.event_id)))
        .sort((a, b) => (mode === "open" ? SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity] : 0) || b.ts - a.ts),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [items.data, sev, mode, pending.map((p) => p.id).join()],
  );
  useEffect(() => setCursor((c) => Math.min(c, Math.max(0, sorted.length - 1))), [sorted.length]);

  const act = useMutation({
    mutationFn: ({ id, action }: { id: string; action: "dismiss" | "resolve" | "reopen" }) => api.setAttention(id, action),
    onSuccess: (a) => {
      qc.setQueryData<Attention[]>(keys.attentionOpen, (old) => (a.status === "open" ? old && [a, ...old.filter((x) => x.id !== a.id)] : old?.filter((x) => x.id !== a.id)));
      void qc.invalidateQueries({ queryKey: ["attention", "all"] });
    },
  });
  const dismissAll = useMutation({ mutationFn: api.dismissAll, onSuccess: () => qc.invalidateQueries() });

  const expanded = useExpanded();
  const cur = sorted[cursor];
  useHotkeys({
    j: () => setCursor((c) => Math.min(sorted.length - 1, c + 1)),
    k: () => setCursor((c) => Math.max(0, c - 1)),
    Enter: () => cur && expanded.toggle(cur.id),
    g: () => cur && (location.hash = eventHref(cur.session_id, cur.event_id)),
    o: () => cur && onOpen(cur.session_id),
    e: () => cur && cur.status === "open" && act.mutate({ id: cur.id, action: "dismiss" }),
    r: () => cur && cur.status === "open" && act.mutate({ id: cur.id, action: "resolve" }),
  });

  const sevOptions: { value: SevFilter; label: string; count: number }[] = [
    { value: "all", label: "All", count: counts.all ?? 0 },
    ...(["critical", "high", "warn", "info"] as Severity[]).filter((s) => counts[s]).map((s) => ({ value: s, label: SEVERITY_STYLE[s].label, count: counts[s] ?? 0 })),
  ];

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-4xl px-6 py-6">
        <div className="flex flex-wrap items-end gap-3">
          <div className="flex-1">
            <h1 className="text-xl font-semibold tracking-tight text-fg">Inbox</h1>
            <p className="mt-0.5 text-sm text-fg-3">Agents waiting on you, risky commands, secret access, loops and errors.</p>
          </div>
          <Segmented label="Show" value={mode} onChange={(m) => { setMode(m); setCursor(0); }} options={[{ value: "open", label: "Open" }, { value: "all", label: "History" }]} />
          {mode === "open" && sorted.length > 0 && (
            <Button variant="outline" onClick={() => dismissAll.mutate()}>
              Dismiss all
            </Button>
          )}
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-3">
          <Segmented label="Severity" value={sev} onChange={setSev} options={sevOptions} />
          <span className="ml-auto hidden items-center gap-1.5 text-[11px] text-fg-3 md:inline-flex">
            <Kbd>j</Kbd>
            <Kbd>k</Kbd> move <Kbd>↵</Kbd> details <Kbd>g</Kbd> go to step <Kbd>o</Kbd> session <Kbd>r</Kbd> resolve <Kbd>e</Kbd> dismiss
          </span>
        </div>

        {pending.length > 0 && (
          <div className="mt-4">
            <h2 className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-serious-fg">Waiting for your answer · {pending.length}</h2>
            <ApprovalList items={pending} sessions={byId} />
          </div>
        )}

        <Card className="mt-4 overflow-hidden">
          {items.isLoading && (
            <div className="space-y-2 p-3">
              {[0, 1, 2].map((i) => (
                <Skeleton key={i} className="h-16" />
              ))}
            </div>
          )}
          {items.data && sorted.length === 0 && (
            <Empty icon={<BellOff className="size-5" />} title={mode === "open" ? "All clear" : "No history yet"} className="py-16">
              {mode === "open" ? "Nothing needs you right now. Agents waiting for approval, finished turns, risky commands and errors will show up here." : "Resolved and dismissed items will be listed here."}
            </Empty>
          )}
          <ul className="divide-y divide-line">
            {sorted.map((a, i) => {
              const s = byId.get(a.session_id);
              const on = i === cursor;
              return (
                <li key={a.id} className={cx("group relative flex items-start gap-3 px-4 py-3 transition-colors", on ? "bg-hover" : "hover:bg-hover/60", a.status !== "open" && "opacity-60")} onMouseEnter={() => setCursor(i)}>
                  <span className={cx("absolute inset-y-0 left-0 w-[3px]", SEVERITY_STYLE[a.severity].bar)} />
                  <SeverityIcon severity={a.severity} className="mt-0.5 size-4" />
                  <div className="min-w-0 flex-1">
                  <button type="button" className="w-full text-left" aria-expanded={expanded.isOpen(a.id)} onClick={() => expanded.toggle(a.id)}>
                    <span className="flex flex-wrap items-center gap-2">
                      <ExpandChevron open={expanded.isOpen(a.id)} className="-ml-0.5" />
                      <span className="text-[13px] font-medium text-fg">{a.title}</span>
                      <SeverityBadge severity={a.severity} />
                      {a.status !== "open" && <span className="text-[10px] uppercase tracking-wider text-fg-3">{a.status}</span>}
                    </span>
                    {a.detail && !expanded.isOpen(a.id) && <span className="mt-1 block truncate rounded-md bg-sunken px-2 py-1 font-mono text-[11px] text-fg-2 ring-1 ring-line">{a.detail}</span>}
                    <span className="mt-1.5 flex items-center gap-2 text-[11px] text-fg-3">
                      <AgentMark agent={a.agent} size="xs" />
                      <span className="truncate">{s ? sessionTitle(s) : a.session_id.slice(0, 8)}</span>
                      <span>·</span>
                      <span title={absTime(a.ts)}>{relTime(a.ts, now)}</span>
                      <span>·</span>
                      <span className="font-mono">{a.rule_id}</span>
                    </span>
                  </button>
                  {expanded.isOpen(a.id) && <AlertExpand a={a} onAct={(action) => act.mutate({ id: a.id, action })} />}
                  </div>
                  <div className={cx("flex shrink-0 items-center gap-0.5 transition-opacity", on ? "opacity-100" : "opacity-0 group-hover:opacity-100")}>
                    <IconAction label="Open session" onClick={() => onOpen(a.session_id)}>
                      <ArrowUpRight className="size-4" />
                    </IconAction>
                    {a.status === "open" ? (
                      <>
                        <IconAction label="Resolve" onClick={() => act.mutate({ id: a.id, action: "resolve" })}>
                          <Check className="size-4" />
                        </IconAction>
                        <IconAction label="Dismiss" onClick={() => act.mutate({ id: a.id, action: "dismiss" })}>
                          <X className="size-4" />
                        </IconAction>
                      </>
                    ) : (
                      <IconAction label="Reopen" onClick={() => act.mutate({ id: a.id, action: "reopen" })}>
                        <RotateCcw className="size-4" />
                      </IconAction>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        </Card>
      </div>
    </div>
  );
}

function IconAction({ label, onClick, children }: { label: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <button type="button" aria-label={label} title={label} onClick={onClick} className="rounded-md p-1.5 text-fg-3 hover:bg-raised hover:text-fg focus-visible:opacity-100 focus-visible:outline-2 focus-visible:outline-accent">
      {children}
    </button>
  );
}
