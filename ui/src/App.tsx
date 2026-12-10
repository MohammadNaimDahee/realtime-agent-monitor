import { useCallback, useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Activity, Bell, BarChart3, Search as SearchIcon } from "lucide-react";
import { api } from "./api";
import { useLive } from "./live";
import { useRoute } from "./hooks";
import { Live } from "./views/Live";
import { Inbox } from "./views/Inbox";
import { Search } from "./views/Search";
import { Usage } from "./views/Usage";
import { agentInfo } from "./format";

export function App() {
  const qc = useQueryClient();
  const conn = useLive(qc);
  const [route, go] = useRoute();
  const [agentFilter, setAgentFilter] = useState<string | null>(null);
  const attention = useQuery({ queryKey: ["attention", "open"], queryFn: () => api.attention("open") });
  const agents = useQuery({ queryKey: ["agents"], queryFn: api.agents, staleTime: 60_000 });
  const open = attention.data?.length ?? 0;
  const urgent = attention.data?.filter((a) => a.severity === "high" || a.severity === "critical").length ?? 0;

  // Tab title shows what needs you, so it's visible from other tabs.
  useEffect(() => {
    document.title = urgent > 0 ? `(${urgent}) FleetPerch · needs you` : "FleetPerch";
  }, [urgent]);

  const openSession = useCallback((id: string) => go({ view: "live", session: id }), [go]);

  return (
    <div className="h-screen flex bg-slate-950 text-slate-200">
      <nav className="w-52 shrink-0 border-r border-slate-800 flex flex-col" aria-label="Main">
        <div className="px-4 py-4 flex items-center gap-2">
          <img src="/favicon.svg" alt="" className="size-6" />
          <span className="font-semibold tracking-tight text-slate-100">FleetPerch</span>
        </div>
        <NavItem active={route.view === "live"} onClick={() => go({ view: "live", session: route.view === "live" ? route.session : null })} icon={<Activity className="size-4" />}>
          Live
        </NavItem>
        <NavItem active={route.view === "inbox"} onClick={() => go({ view: "inbox" })} icon={<Bell className="size-4" />}>
          Inbox
          {open > 0 && (
            <span className={`ml-auto rounded-full px-1.5 text-[11px] font-bold ${urgent ? "bg-amber-500 text-slate-950" : "bg-slate-700 text-slate-200"}`}>{open}</span>
          )}
        </NavItem>
        <NavItem active={route.view === "search"} onClick={() => go({ view: "search" })} icon={<SearchIcon className="size-4" />}>
          Search
        </NavItem>
        <NavItem active={route.view === "usage"} onClick={() => go({ view: "usage" })} icon={<BarChart3 className="size-4" />}>
          Usage
        </NavItem>

        <div className="px-4 pt-6 pb-1 text-[11px] font-semibold uppercase tracking-wider text-slate-500">Agents</div>
        <div className="px-2 space-y-0.5">
          {agents.data?.map((a) => (
            <button
              key={a.id}
              type="button"
              onClick={() => setAgentFilter((f) => (f === a.id ? null : a.id))}
              aria-pressed={agentFilter === a.id}
              className={`w-full flex items-center gap-2 rounded px-2 py-1 text-sm ${agentFilter === a.id ? "bg-slate-800 text-slate-100" : "text-slate-400 hover:text-slate-200"}`}
            >
              <span className={`size-2 rounded-full ${agentInfo(a.id).color} ${a.detected ? "" : "opacity-30"}`} />
              {a.name}
              {!a.detected && <span className="ml-auto text-[10px] text-slate-600">not found</span>}
            </button>
          ))}
        </div>

        <div className="mt-auto px-4 py-3 text-xs flex items-center gap-2 text-slate-500" role="status">
          <span className={`size-2 rounded-full ${conn === "live" ? "bg-emerald-400" : conn === "connecting" ? "bg-amber-400" : "bg-red-500"}`} />
          {conn === "live" ? "Live" : conn === "connecting" ? "Connecting…" : "Reconnecting…"}
          <span className="ml-auto">local only</span>
        </div>
      </nav>
      <main className="flex-1 min-w-0">
        {route.view === "live" && <Live selected={route.session} onSelect={openSession} agentFilter={agentFilter} />}
        {route.view === "inbox" && <Inbox onOpen={openSession} />}
        {route.view === "search" && <Search onOpen={openSession} />}
        {route.view === "usage" && <Usage />}
      </main>
    </div>
  );
}

function NavItem({ active, onClick, icon, children }: { active: boolean; onClick: () => void; icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-current={active ? "page" : undefined}
      className={`mx-2 flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-sm focus-visible:outline focus-visible:outline-sky-500 ${
        active ? "bg-slate-800 text-slate-100" : "text-slate-400 hover:text-slate-200 hover:bg-slate-900"
      }`}
    >
      {icon}
      {children}
    </button>
  );
}
