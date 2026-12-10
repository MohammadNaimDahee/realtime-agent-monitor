import { useEffect, useState } from "react";

/** Current time, refreshed every `ms` (for relative timestamps and "quiet" detection). */
export function useNow(ms: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), ms);
    return () => clearInterval(t);
  }, [ms]);
  return now;
}

export type Route = { view: "live"; session: string | null } | { view: "inbox" } | { view: "search" } | { view: "usage" };

function parse(hash: string): Route {
  const [, view, ...rest] = hash.replace(/^#/, "").split("/");
  switch (view) {
    case "inbox":
      return { view: "inbox" };
    case "search":
      return { view: "search" };
    case "usage":
      return { view: "usage" };
    default:
      return { view: "live", session: rest.length ? decodeURIComponent(rest.join("/")) : null };
  }
}

/** Tiny hash router: URLs are shareable/bookmarkable and survive reloads. */
export function useRoute(): [Route, (r: Route) => void] {
  const [route, setRoute] = useState(() => parse(location.hash));
  useEffect(() => {
    const on = () => setRoute(parse(location.hash));
    window.addEventListener("hashchange", on);
    return () => window.removeEventListener("hashchange", on);
  }, []);
  const go = (r: Route) => {
    location.hash = r.view === "live" ? `/live${r.session ? `/${encodeURIComponent(r.session)}` : ""}` : `/${r.view}`;
  };
  return [route, go];
}
