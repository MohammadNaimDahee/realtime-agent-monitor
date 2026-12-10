import { useMemo } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { BellOff, X } from "lucide-react";
import { api } from "../api";
import type { Attention } from "../types";
import { agentInfo, absTime, relTime, SEVERITY_RANK, SEVERITY_STYLE, basename } from "../format";
import { useNow } from "../hooks";

export function Inbox({ onOpen }: { onOpen: (sessionId: string) => void }) {
  const now = useNow(10_000);
  const qc = useQueryClient();
  const items = useQuery({ queryKey: ["attention", "open"], queryFn: () => api.attention("open") });
  const sessions = useQuery({ queryKey: ["sessions"], queryFn: api.sessions });
  const byId = useMemo(() => new Map((sessions.data ?? []).map((s) => [s.id, s])), [sessions.data]);

  const sorted = useMemo(
    () => [...(items.data ?? [])].sort((a, b) => SEVERITY_RANK[b.severity] - SEVERITY_RANK[a.severity] || b.ts - a.ts),
    [items.data],
  );

  const dismiss = useMutation({
    mutationFn: (id: string) => api.setAttention(id, "dismiss"),
    onSuccess: (a) => qc.setQueryData<Attention[]>(["attention", "open"], (old) => old?.filter((x) => x.id !== a.id)),
  });
  const dismissAll = useMutation({
    mutationFn: api.dismissAll,
    onSuccess: () => qc.invalidateQueries(),
  });

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-3xl mx-auto px-6 py-6">
        <div className="flex items-center mb-4">
          <h2 className="text-lg font-semibold text-slate-100 flex-1">Needs your attention</h2>
          {sorted.length > 0 && (
            <button
              type="button"
              onClick={() => dismissAll.mutate()}
              className="text-xs text-slate-400 hover:text-slate-200 rounded px-2 py-1 border border-slate-700 hover:border-slate-500"
            >
              Dismiss all
            </button>
          )}
        </div>
        {items.isLoading && <p className="text-sm text-slate-500">Loading…</p>}
        {items.data && sorted.length === 0 && (
          <div className="text-center py-16 text-slate-500">
            <BellOff className="size-8 mx-auto mb-3 opacity-60" />
            <p className="text-slate-300">All clear.</p>
            <p className="text-sm mt-1">You'll see agents waiting for approval, finished turns, risky commands and errors here.</p>
          </div>
        )}
        <ul className="space-y-2">
          {sorted.map((a) => {
            const s = byId.get(a.session_id);
            return (
              <li key={a.id} className={`rounded-lg border px-4 py-3 ${SEVERITY_STYLE[a.severity]}`}>
                <div className="flex items-start gap-3">
                  <button type="button" className="flex-1 min-w-0 text-left" onClick={() => onOpen(a.session_id)}>
                    <div className="flex items-center gap-2 text-sm font-medium">
                      <span className="uppercase text-[10px] tracking-wider opacity-80">{a.severity}</span>
                      <span>{a.title}</span>
                    </div>
                    {a.detail && <div className="mt-1 text-sm opacity-90 font-mono break-all line-clamp-3">{a.detail}</div>}
                    <div className="mt-1.5 text-xs opacity-70">
                      {agentInfo(a.agent).name} · {s?.title || basename(s?.cwd) || a.session_id.slice(0, 8)} ·{" "}
                      <span title={absTime(a.ts)}>{relTime(a.ts, now)}</span> · <span className="font-mono">{a.rule_id}</span>
                    </div>
                  </button>
                  <button
                    type="button"
                    aria-label="Dismiss"
                    onClick={() => dismiss.mutate(a.id)}
                    className="opacity-60 hover:opacity-100 rounded p-1 focus-visible:outline focus-visible:outline-sky-500"
                  >
                    <X className="size-4" />
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      </div>
    </div>
  );
}
