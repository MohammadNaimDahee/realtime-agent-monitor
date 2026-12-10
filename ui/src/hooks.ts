import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

/** Current time, refreshed every `ms` (for relative timestamps and "quiet" detection). */
export function useNow(ms: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

// ---------- routing ----------

export type View = "overview" | "sessions" | "inbox" | "search" | "usage" | "settings";
export type Route =
  | { view: "overview" }
  | { view: "sessions"; session: string | null; tab?: string; event?: string }
  | { view: "inbox" }
  | { view: "search"; q: string }
  | { view: "usage" }
  | { view: "settings" };

function parse(hash: string): Route {
  const [, view = "", ...rest] = hash.replace(/^#/, "").split("/");
  const tail = rest.length ? decodeURIComponent(rest.join("/")) : "";
  switch (view) {
    case "sessions":
    case "live": // older links
      // #/sessions/<id>/<tab> opens a session on a given tab (e.g. subagents).
      // #/sessions/<id>/activity/<eventId> jumps to one step in the timeline.
      return { view: "sessions", session: rest[0] ? decodeURIComponent(rest[0]) : null, tab: rest[1] || undefined, event: rest[2] ? decodeURIComponent(rest[2]) : undefined };
    case "inbox":
      return { view: "inbox" };
    case "search":
      return { view: "search", q: tail };
    case "usage":
      return { view: "usage" };
    case "settings":
      return { view: "settings" };
    default:
      return { view: "overview" };
  }
}

export function href(r: Route): string {
  switch (r.view) {
    case "overview":
      return "#/";
    case "sessions":
      return `#/sessions${r.session ? `/${encodeURIComponent(r.session)}${r.tab ? `/${r.tab}${r.event ? `/${encodeURIComponent(r.event)}` : ""}` : ""}` : ""}`;
    case "search":
      return `#/search${r.q ? `/${encodeURIComponent(r.q)}` : ""}`;
    default:
      return `#/${r.view}`;
  }
}

/** Tiny hash router: URLs are shareable/bookmarkable and survive reloads. */
export function useRoute(): [Route, (r: Route, replace?: boolean) => void] {
  const [route, setRoute] = useState(() => parse(location.hash));
  useEffect(() => {
    const on = () => setRoute(parse(location.hash));
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);
  const go = useCallback((r: Route, replace = false) => {
    const h = href(r);
    if (replace) {
      history.replaceState(null, "", h);
      setRoute(parse(h));
    } else location.hash = h.slice(1);
  }, []);
  return [route, go];
}

// ---------- layout ----------

/** Width of an element, kept current with ResizeObserver (for SVG charts). */
export function useWidth<T extends HTMLElement>(): [React.RefObject<T | null>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setW(el.clientWidth);
    const ro = new ResizeObserver(([e]) => e && setW(Math.round(e.contentRect.width)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  return [ref, w];
}

// ---------- keyboard ----------

const typing = (t: EventTarget | null) =>
  t instanceof HTMLElement && (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(t.tagName));

/**
 * Global shortcuts. Keys are single characters, "g x" sequences, or "mod+k".
 * Ignored while typing in a field (except mod+ combos and Escape).
 */
export function useHotkeys(map: Record<string, (e: KeyboardEvent) => void>, enabled = true) {
  const ref = useRef(map);
  ref.current = map;
  useEffect(() => {
    if (!enabled) return;
    let prefix = "";
    let timer: ReturnType<typeof setTimeout> | undefined;
    const on = (e: KeyboardEvent) => {
      const m = ref.current;
      if ((e.metaKey || e.ctrlKey) && !e.altKey) {
        const f = m[`mod+${e.key.toLowerCase()}`];
        if (f) {
          e.preventDefault();
          f(e);
        }
        return;
      }
      if (e.key === "Escape" && m.Escape) return m.Escape(e);
      if (typing(e.target) || e.altKey) return;
      const k = prefix ? `${prefix} ${e.key}` : e.key;
      if (m[k]) {
        e.preventDefault();
        prefix = "";
        m[k](e);
        return;
      }
      if (!prefix && Object.keys(m).some((x) => x.startsWith(`${e.key} `))) {
        prefix = e.key;
        clearTimeout(timer);
        timer = setTimeout(() => (prefix = ""), 1200);
      } else prefix = "";
    };
    window.addEventListener("keydown", on);
    return () => {
      window.removeEventListener("keydown", on);
      clearTimeout(timer);
    };
  }, [enabled]);
}

// ---------- theme ----------

export type Theme = "dark" | "light" | "system";

function resolve(t: Theme): "dark" | "light" {
  if (t !== "system") return t;
  return matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

export function applyStoredTheme() {
  const t = (localStorage.getItem("fp-theme") as Theme | null) ?? "dark";
  document.documentElement.dataset.theme = resolve(t);
}

export function useTheme(): [Theme, (t: Theme) => void] {
  const [theme, setTheme] = useState<Theme>(() => (localStorage.getItem("fp-theme") as Theme | null) ?? "dark");
  useEffect(() => {
    localStorage.setItem("fp-theme", theme);
    document.documentElement.dataset.theme = resolve(theme);
    if (theme !== "system") return;
    const mq = matchMedia("(prefers-color-scheme: light)");
    const on = () => (document.documentElement.dataset.theme = resolve("system"));
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, [theme]);
  return [theme, setTheme];
}

/** Link to one step of a session, opened in its Full activity timeline. */
export const eventHref = (sessionId: string, eventId: string) => href({ view: "sessions", session: sessionId, tab: "activity", event: eventId });

/** Where an alert leads: its step, or the session itself for session-wide alerts. */
export const alertHref = (a: { session_id: string; event_id: string; rule_id: string }) =>
  a.rule_id === "context.large" ? href({ view: "sessions", session: a.session_id }) : eventHref(a.session_id, a.event_id);
