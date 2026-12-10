import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useQuery } from "@tanstack/react-query";
import { BarChart3, Bell, CornerDownLeft, LayoutDashboard, ListTree, Moon, Search, Settings, Sun } from "lucide-react";
import { api, keys } from "../api";
import { basename, displayStatus, relTime, sessionTitle } from "../format";
import { AgentMark, cx, Kbd, StatusDot } from "./ui";

export interface PaletteActions {
  go: (view: "overview" | "sessions" | "inbox" | "search" | "usage" | "settings") => void;
  openSession: (id: string) => void;
  search: (q: string) => void;
  toggleTheme: () => void;
}

interface Item {
  id: string;
  group: string;
  label: ReactNode;
  hint?: ReactNode;
  icon: ReactNode;
  text: string;
  run: () => void;
}

export function CommandPalette({ open, onClose, actions }: { open: boolean; onClose: () => void; actions: PaletteActions }) {
  const [q, setQ] = useState("");
  const [i, setI] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const sessions = useQuery({ queryKey: keys.sessions, queryFn: api.sessions, enabled: open });

  useEffect(() => {
    if (open) {
      setQ("");
      setI(0);
      requestAnimationFrame(() => input.current?.focus());
    }
  }, [open]);

  const items = useMemo<Item[]>(() => {
    const now = Date.now();
    const done = (f: () => void) => () => {
      f();
      onClose();
    };
    const nav: Item[] = [
      { id: "overview", group: "Go to", label: "Overview", icon: <LayoutDashboard className="size-4" />, text: "overview dashboard home", run: done(() => actions.go("overview")), hint: <><Kbd>g</Kbd><Kbd>o</Kbd></> },
      { id: "sessions", group: "Go to", label: "Sessions", icon: <ListTree className="size-4" />, text: "sessions list", run: done(() => actions.go("sessions")), hint: <><Kbd>g</Kbd><Kbd>s</Kbd></> },
      { id: "inbox", group: "Go to", label: "Inbox", icon: <Bell className="size-4" />, text: "inbox attention alerts", run: done(() => actions.go("inbox")), hint: <><Kbd>g</Kbd><Kbd>i</Kbd></> },
      { id: "search", group: "Go to", label: "Search", icon: <Search className="size-4" />, text: "search", run: done(() => actions.go("search")), hint: <Kbd>/</Kbd> },
      { id: "usage", group: "Go to", label: "Usage", icon: <BarChart3 className="size-4" />, text: "usage tokens cost", run: done(() => actions.go("usage")), hint: <><Kbd>g</Kbd><Kbd>u</Kbd></> },
      { id: "settings", group: "Go to", label: "Settings: agents to monitor", icon: <Settings className="size-4" />, text: "settings agents monitor enable disable preferences", run: done(() => actions.go("settings")), hint: <><Kbd>g</Kbd><Kbd>,</Kbd></> },
      { id: "theme", group: "Actions", label: "Toggle light / dark theme", icon: document.documentElement.dataset.theme === "light" ? <Moon className="size-4" /> : <Sun className="size-4" />, text: "theme dark light mode", run: done(actions.toggleTheme) },
    ];
    const sess: Item[] = (sessions.data ?? []).slice(0, 300).map((s) => ({
      id: `s:${s.id}`,
      group: "Sessions",
      label: (
        <span className="flex min-w-0 items-center gap-2">
          <span className="truncate">{sessionTitle(s)}</span>
          {s.cwd && <span className="truncate text-fg-3">{basename(s.cwd)}</span>}
        </span>
      ),
      icon: (
        <span className="relative">
          <AgentMark agent={s.agent} size="xs" />
          <StatusDot status={displayStatus(s, now)} className="absolute -right-1 -bottom-1 scale-75" />
        </span>
      ),
      hint: <span className="text-[11px] text-fg-3">{relTime(s.last_event_at, now)}</span>,
      text: `${s.title ?? ""} ${s.cwd ?? ""} ${s.git_branch ?? ""} ${s.agent} ${s.model ?? ""}`.toLowerCase(),
      run: done(() => actions.openSession(s.id)),
    }));
    const needle = q.trim().toLowerCase();
    const words = needle.split(/\s+/).filter(Boolean);
    const match = (x: Item) => words.every((w) => x.text.includes(w) || String(x.id).includes(w));
    const out = [...nav.filter(match), ...sess.filter(match).slice(0, needle ? 12 : 6)];
    if (needle.length >= 2) out.push({ id: "fts", group: "Search", label: <>Search all activity for “{q.trim()}”</>, icon: <Search className="size-4" />, text: "", run: done(() => actions.search(q.trim())) });
    return out;
  }, [q, sessions.data, actions, onClose]);

  useEffect(() => setI(0), [q]);
  useEffect(() => {
    list.current?.querySelector(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
  }, [i]);

  if (!open) return null;
  let lastGroup = "";
  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center bg-black/50 px-4 pt-[12vh] backdrop-blur-[2px]" onMouseDown={onClose} role="presentation">
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
        className="animate-in w-full max-w-xl overflow-hidden rounded-2xl border border-line-strong bg-raised shadow-2xl"
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown") {
            e.preventDefault();
            setI((x) => Math.min(items.length - 1, x + 1));
          } else if (e.key === "ArrowUp") {
            e.preventDefault();
            setI((x) => Math.max(0, x - 1));
          } else if (e.key === "Enter") {
            e.preventDefault();
            items[i]?.run();
          } else if (e.key === "Escape") onClose();
        }}
      >
        <div className="flex items-center gap-3 border-b border-line px-4">
          <Search className="size-4 text-fg-3" />
          <input
            ref={input}
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Jump to a session, view or action…"
            aria-label="Command"
            className="h-12 flex-1 bg-transparent text-sm text-fg placeholder:text-fg-3 focus:outline-none"
          />
          <Kbd>esc</Kbd>
        </div>
        <div ref={list} className="max-h-[52vh] overflow-y-auto p-1.5" role="listbox">
          {items.length === 0 && <p className="px-3 py-6 text-center text-sm text-fg-3">No matches</p>}
          {items.map((it, idx) => {
            const header = it.group !== lastGroup ? it.group : null;
            lastGroup = it.group;
            return (
              <div key={it.id}>
                {header && <div className="px-2.5 pb-1 pt-2 text-[10px] font-semibold uppercase tracking-wider text-fg-3">{header}</div>}
                <button
                  type="button"
                  role="option"
                  aria-selected={idx === i}
                  data-i={idx}
                  onMouseMove={() => setI(idx)}
                  onClick={it.run}
                  className={cx("flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left text-[13px]", idx === i ? "bg-accent/12 text-fg" : "text-fg-2")}
                >
                  <span className="text-fg-3">{it.icon}</span>
                  <span className="min-w-0 flex-1 truncate">{it.label}</span>
                  {idx === i ? <CornerDownLeft className="size-3.5 text-fg-3" /> : it.hint && <span className="flex gap-1">{it.hint}</span>}
                </button>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}
