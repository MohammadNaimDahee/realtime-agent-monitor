import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BarChart3, Bell, Keyboard, LayoutDashboard, ListTree, Monitor, Moon, Search as SearchIcon, Settings as SettingsIcon, ShieldCheck, Sun } from "lucide-react";
import { api, keys } from "./api";
import { useLive } from "./live";
import { useHotkeys, useNow, useRoute, useTheme, type Route } from "./hooks";
import { agentInfo, displayStatus, isActive, SEVERITY_RANK, sortAgents } from "./format";
import { Overview } from "./views/Overview";
import { Sessions } from "./views/Sessions";
import { Inbox } from "./views/Inbox";
import { Search } from "./views/Search";
import { Usage } from "./views/Usage";
import { Settings } from "./views/Settings";
import { CommandPalette, type PaletteActions } from "./components/CommandPalette";
import { Toaster } from "./components/Toaster";
import { AgentDot, cx, Kbd } from "./components/ui";

export function App() {
  const qc = useQueryClient();
  const conn = useLive(qc);
  const [route, go] = useRoute();
  const [theme, setTheme] = useTheme();
  const [agentFilter, setAgentFilter] = useState<string | null>(null);
  const [palette, setPalette] = useState(false);
  const [help, setHelp] = useState(false);
  const now = useNow(5000);

  const attention = useQuery({ queryKey: keys.attentionOpen, queryFn: () => api.attention("open") });
  const agents = useQuery({ queryKey: ["agents"], queryFn: api.agents, staleTime: 5 * 60_000 });
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions });
  const recent = useQuery({ queryKey: keys.recent, queryFn: api.recent });
  const open = attention.data?.length ?? 0;
  const urgent = attention.data?.filter((a) => SEVERITY_RANK[a.severity] >= 3).length ?? 0;
  const perMin = (recent.data ?? []).filter((e) => now - e.ts < 60_000).length;

  const activeByAgent = useMemo(() => {
    const m = new Map<string, number>();
    for (const s of sessions.data ?? []) if (isActive(displayStatus(s, now))) m.set(s.agent, (m.get(s.agent) ?? 0) + 1);
    return m;
  }, [sessions.data, now]);
  const activeTotal = [...activeByAgent.values()].reduce((a, b) => a + b, 0);

  // The tab title shows what needs you, so it's visible from other tabs.
  useEffect(() => {
    document.title = urgent > 0 ? `(${urgent}) Needs you · FleetPerch` : open > 0 ? `(${open}) FleetPerch` : "FleetPerch";
  }, [urgent, open]);

  const openSession = useCallback((id: string) => go({ view: "sessions", session: id }), [go]);
  const toggleTheme = useCallback(() => setTheme(document.documentElement.dataset.theme === "light" ? "dark" : "light"), [setTheme]);
  const actions = useMemo<PaletteActions>(
    () => ({
      go: (view) => go(view === "sessions" ? { view, session: null } : view === "search" ? { view, q: "" } : { view }),
      openSession,
      search: (q) => go({ view: "search", q }),
      toggleTheme,
    }),
    [go, openSession, toggleTheme],
  );

  useHotkeys({
    "mod+k": () => setPalette((p) => !p),
    "/": () => go({ view: "search", q: "" }),
    "g o": () => go({ view: "overview" }),
    "g s": () => go({ view: "sessions", session: null }),
    "g i": () => go({ view: "inbox" }),
    "g u": () => go({ view: "usage" }),
    "g ,": () => go({ view: "settings" }),
    "?": () => setHelp((h) => !h),
    Escape: () => {
      setPalette(false);
      setHelp(false);
    },
  });

  const title: Record<Route["view"], string> = { overview: "Overview", sessions: "Sessions", inbox: "Inbox", search: "Search", usage: "Usage", settings: "Settings" };

  return (
    <div className="flex h-full text-fg">
      <nav className="flex w-60 shrink-0 flex-col border-r border-line bg-panel/60 backdrop-blur" aria-label="Main">
        <a href="#/" className="flex items-center gap-2.5 px-4 pb-4 pt-4">
          <img src="/favicon.svg" alt="" className="size-7 rounded-lg ring-1 ring-line" />
          <span className="leading-tight">
            {/* The name stays "FleetPerch"; the halves take the logo's arrow (sky) and dot (amber) colors. */}
            <span className="block text-[15px] font-semibold tracking-tight" aria-label="FleetPerch">
              <span className="text-[#38bdf8]">Fleet</span>
              <span className="ml-[0.2em] text-[#f59e0b]">Perch</span>
            </span>
            <span className="block text-[10px] text-fg-3">AI agent monitor</span>
          </span>
        </a>

        <button
          type="button"
          onClick={() => setPalette(true)}
          className="mx-3 mb-3 flex h-8 items-center gap-2 rounded-lg border border-line bg-sunken px-2.5 text-xs text-fg-3 hover:border-line-strong hover:text-fg-2"
        >
          <SearchIcon className="size-3.5" />
          <span className="flex-1 text-left">Jump to…</span>
          <Kbd>⌘K</Kbd>
        </button>

        <div className="space-y-0.5 px-2">
          <NavItem href="#/" active={route.view === "overview"} icon={<LayoutDashboard className="size-4" />}>
            Overview
          </NavItem>
          <NavItem href="#/sessions" active={route.view === "sessions"} icon={<ListTree className="size-4" />} badge={activeTotal > 0 ? <span className="tabular-nums text-[11px] text-accent-fg">{activeTotal} live</span> : null}>
            Sessions
          </NavItem>
          <NavItem
            href="#/inbox"
            active={route.view === "inbox"}
            icon={<Bell className="size-4" />}
            badge={open > 0 ? <span className={cx("rounded-full px-1.5 text-[10px] font-bold tabular-nums", urgent ? "bg-crit text-white" : "bg-warn text-black")}>{open}</span> : null}
          >
            Inbox
          </NavItem>
          <NavItem href="#/search" active={route.view === "search"} icon={<SearchIcon className="size-4" />}>
            Search
          </NavItem>
          <NavItem href="#/usage" active={route.view === "usage"} icon={<BarChart3 className="size-4" />}>
            Usage
          </NavItem>
          <NavItem href="#/settings" active={route.view === "settings"} icon={<SettingsIcon className="size-4" />}>
            Settings
          </NavItem>
        </div>

        <div className="px-4 pb-1.5 pt-6 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Agents</div>
        <div className="space-y-0.5 px-2">
          {sortAgents((agents.data ?? []).map((a) => a.id)).map((id) => {
            const a = agents.data!.find((x) => x.id === id)!;
            const on = agentFilter === id && route.view === "sessions";
            const n = activeByAgent.get(id) ?? 0;
            return (
              <button
                key={id}
                type="button"
                onClick={() => {
                  // From any page: open Sessions showing only this agent. On Sessions: toggle.
                  if (route.view !== "sessions") {
                    setAgentFilter(id);
                    go({ view: "sessions", session: null });
                  } else setAgentFilter(on ? null : id);
                }}
                aria-pressed={on}
                title={on ? "Showing only this agent's sessions. Click to show all." : `Show ${agentInfo(id).name} sessions`}
                className={cx("flex w-full items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13px] transition-colors", on ? "bg-raised text-fg ring-1 ring-line" : "text-fg-2 hover:bg-hover hover:text-fg")}
              >
                <AgentDot agent={id} className={a.detected && a.enabled ? "" : "opacity-30"} />
                <span className="flex-1 truncate text-left">{agentInfo(id).name}</span>
                {!a.enabled ? <span className="text-[10px] text-fg-3">off</span> : !a.detected ? <span className="text-[10px] text-fg-3">not found</span> : n > 0 ? <span className="text-[10px] tabular-nums text-accent-fg">{n}</span> : null}
              </button>
            );
          })}
        </div>

        <div className="mt-auto space-y-2 p-3">
          <div className="rounded-lg border border-line bg-sunken px-3 py-2.5" role="status">
            <div className="flex items-center gap-2 text-xs">
              <span className="relative flex size-2">
                {conn === "live" && <span className="absolute inset-0 animate-ping rounded-full bg-good opacity-50" />}
                <span className={cx("relative size-2 rounded-full", conn === "live" ? "bg-good" : conn === "connecting" ? "bg-warn" : "bg-crit")} />
              </span>
              <span className="font-medium text-fg">{conn === "live" ? "Live" : conn === "connecting" ? "Connecting…" : "Reconnecting…"}</span>
              <span className="ml-auto tabular-nums text-fg-3">{perMin}/min</span>
            </div>
            <div className="mt-1.5 flex items-center gap-1.5 text-[10px] text-fg-3">
              <ShieldCheck className="size-3" /> Local only · nothing leaves this machine
            </div>
          </div>
          <div className="flex items-center gap-1">
            <div role="radiogroup" aria-label="Theme" className="flex flex-1 rounded-lg border border-line bg-sunken p-0.5">
              {(
                [
                  ["light", <Sun key="l" className="size-3.5" />],
                  ["dark", <Moon key="d" className="size-3.5" />],
                  ["system", <Monitor key="s" className="size-3.5" />],
                ] as const
              ).map(([t, icon]) => (
                <button key={t} type="button" role="radio" aria-checked={theme === t} aria-label={`${t} theme`} title={`${t[0]!.toUpperCase()}${t.slice(1)} theme`} onClick={() => setTheme(t)} className={cx("flex h-6 flex-1 items-center justify-center rounded-md", theme === t ? "bg-raised text-fg ring-1 ring-line" : "text-fg-3 hover:text-fg-2")}>
                  {icon}
                </button>
              ))}
            </div>
            <button type="button" aria-label="Keyboard shortcuts" title="Keyboard shortcuts (?)" onClick={() => setHelp(true)} className="grid size-7 place-items-center rounded-lg text-fg-3 hover:bg-hover hover:text-fg">
              <Keyboard className="size-4" />
            </button>
          </div>
        </div>
      </nav>

      <main className="flex min-w-0 flex-1 flex-col" aria-label={title[route.view]}>
        {route.view === "overview" && <Overview onOpen={openSession} onInbox={() => go({ view: "inbox" })} onSessions={() => go({ view: "sessions", session: null })} />}
        {route.view === "sessions" && <Sessions selected={route.session} tab={route.tab} focusEvent={route.event} onSelect={(id, replace) => go({ view: "sessions", session: id }, replace)} agentFilter={agentFilter} />}
        {route.view === "inbox" && <Inbox onOpen={openSession} />}
        {route.view === "search" && <Search initial={route.q} onQuery={(q) => q !== route.q && go({ view: "search", q }, true)} onOpen={openSession} />}
        {route.view === "usage" && <Usage />}
        {route.view === "settings" && <Settings />}
      </main>

      <CommandPalette open={palette} onClose={() => setPalette(false)} actions={actions} />
      {help && <Shortcuts onClose={() => setHelp(false)} />}
      <Toaster onOpen={openSession} />
    </div>
  );
}

function NavItem({ href, active, icon, badge, children }: { href: string; active: boolean; icon: ReactNode; badge?: ReactNode; children: ReactNode }) {
  return (
    <a
      href={href}
      aria-current={active ? "page" : undefined}
      className={cx(
        "flex items-center gap-2.5 rounded-md px-2.5 py-1.5 text-[13px] font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent",
        active ? "bg-raised text-fg ring-1 ring-line" : "text-fg-2 hover:bg-hover hover:text-fg",
      )}
    >
      <span className={active ? "text-accent-fg" : "text-fg-3"}>{icon}</span>
      <span className="flex-1">{children}</span>
      {badge}
    </a>
  );
}

function Shortcuts({ onClose }: { onClose: () => void }) {
  const rows: [ReactNode, string][] = [
    [<Kbd key="k">⌘K</Kbd>, "Jump to a session, view or action"],
    [<Kbd key="/">/</Kbd>, "Search all activity"],
    [<><Kbd>g</Kbd> <Kbd>o</Kbd></>, "Overview"],
    [<><Kbd>g</Kbd> <Kbd>s</Kbd></>, "Sessions"],
    [<><Kbd>g</Kbd> <Kbd>i</Kbd></>, "Inbox"],
    [<><Kbd>g</Kbd> <Kbd>u</Kbd></>, "Usage"],
    [<><Kbd>g</Kbd> <Kbd>,</Kbd></>, "Settings"],
    [<><Kbd>j</Kbd> <Kbd>k</Kbd></>, "Inbox: move between items"],
    [<><Kbd>r</Kbd> / <Kbd>e</Kbd></>, "Inbox: resolve / dismiss"],
    [<Kbd key="?">?</Kbd>, "This help"],
  ];
  return (
    <div className="fixed inset-0 z-50 grid place-items-center bg-black/50 backdrop-blur-[2px]" onMouseDown={onClose} role="presentation">
      <div role="dialog" aria-modal="true" aria-label="Keyboard shortcuts" className="animate-in w-full max-w-sm rounded-2xl border border-line-strong bg-raised p-5 shadow-2xl" onMouseDown={(e) => e.stopPropagation()}>
        <h2 className="text-sm font-semibold text-fg">Keyboard shortcuts</h2>
        <dl className="mt-3 space-y-2">
          {rows.map(([k, label], i) => (
            <div key={i} className="flex items-center justify-between gap-4 text-xs">
              <dt className="text-fg-2">{label}</dt>
              <dd className="flex items-center gap-1">{k}</dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}
