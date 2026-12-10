import { useState } from "react";
import { ChevronRight, Plug } from "lucide-react";
import type { ToolCount } from "../types";
import { cx } from "./ui";

/** The name a used tool is counted under in the session summary, for matching. */
function usageName(tool: string): string {
  if (tool.startsWith("mcp__")) {
    const [, server = "", ...rest] = tool.split("__");
    return `${server} · ${rest.join("__") || tool}`;
  }
  if (tool === "Agent" || tool === "Task") return "Subagent";
  return tool;
}

function splitTools(tools: string[]) {
  const builtIn: string[] = [];
  const servers = new Map<string, string[]>();
  for (const t of tools) {
    if (t.startsWith("mcp__")) {
      const [, server = "mcp", ...rest] = t.split("__");
      const list = servers.get(server) ?? [];
      list.push(rest.join("__") || t);
      servers.set(server, list);
    } else builtIn.push(t);
  }
  return { builtIn: builtIn.sort(), servers: [...servers].sort(([a], [b]) => a.localeCompare(b)) };
}

/**
 * What an agent could use (from its logs), with the tools it actually used highlighted.
 * Built-in tools are listed; MCP tools are grouped per server and expand to their tool names.
 */
export function AvailableTools({ tools, used, className, filter = "" }: { tools: string[] | null | undefined; used: ToolCount[]; className?: string; filter?: string }) {
  const [openServer, setOpenServer] = useState<string | null>(null);
  const [allServers, setAllServers] = useState(false);
  if (tools === undefined) return null;
  if (tools === null || tools.length === 0)
    return <p className={cx("text-[11px] text-fg-3", className)}>Which tools it could use isn't recorded in this agent's logs.</p>;
  const usedBy = new Map(used.map((u) => [u.name, u.n]));
  const needle = filter.trim().toLowerCase();
  if (needle) {
    // Searching: one flat list of matches, MCP tools shown as "server · tool".
    const hits = tools.filter((t) => t.toLowerCase().includes(needle)).sort();
    return (
      <div className={className}>
        {hits.length === 0 ? (
          <p className="text-[11px] text-fg-3">No tool matches “{filter}”.</p>
        ) : (
          <div className="flex flex-wrap gap-1">
            {hits.map((t) => (
              <ToolChip key={t} name={usageName(t)} n={usedBy.get(usageName(t))} />
            ))}
          </div>
        )}
      </div>
    );
  }
  const { builtIn, servers } = splitTools(tools);
  const usedCount = tools.filter((t) => usedBy.has(usageName(t))).length;
  // Servers it used come first; unused ones fold away after a few.
  const ranked = servers
    .map(([server, list]) => [server, list, list.filter((t) => usedBy.has(`${server} · ${t}`)).length] as const)
    .sort((a, b) => b[2] - a[2] || a[0].localeCompare(b[0]));
  const FOLD = 6;
  const usedServers = ranked.filter((r) => r[2] > 0).length;
  const shownServers = allServers ? ranked : ranked.slice(0, Math.max(usedServers, FOLD));
  const hidden = ranked.length - shownServers.length;
  return (
    <div className={className}>
      <p className="mb-1.5 text-[11px] text-fg-3">
        Could use <span className="font-medium text-fg-2">{tools.length}</span> tool{tools.length === 1 ? "" : "s"}
        {servers.length > 0 && (
          <>
            {" "}
            ({builtIn.length} built-in, {tools.length - builtIn.length} from {servers.length} MCP server{servers.length === 1 ? "" : "s"})
          </>
        )}
        {" · "}used {usedCount}
      </p>
      <div className="flex flex-wrap items-center gap-1" aria-label="Tools it could use">
        {builtIn.map((t) => (
          <ToolChip key={t} name={t} n={usedBy.get(usageName(t))} />
        ))}
        {shownServers.map(([server, list, n]) => {
          const open = openServer === server;
          return (
            <button
              key={server}
              type="button"
              aria-expanded={open}
              onClick={() => setOpenServer(open ? null : server)}
              title={`MCP server "${server}": ${list.length} tools`}
              className={cx(
                "inline-flex items-center gap-1 rounded-md px-1.5 py-px font-mono text-[10px] ring-1 transition-colors",
                n ? "bg-accent/10 text-fg ring-accent/40" : "bg-sunken text-fg-3 ring-line hover:text-fg-2",
                open && "ring-accent/60",
              )}
            >
              <Plug className="size-2.5" aria-hidden />
              {server}
              <span className="tabular-nums">{n ? `${n}/${list.length}` : list.length}</span>
              <ChevronRight className={cx("size-2.5 transition-transform", open && "rotate-90")} aria-hidden />
            </button>
          );
        })}
        {hidden > 0 && (
          <button type="button" onClick={() => setAllServers(true)} className="rounded-md px-1.5 py-px text-[10px] text-fg-3 hover:bg-hover hover:text-fg-2">
            +{hidden} more MCP server{hidden === 1 ? "" : "s"}
          </button>
        )}
        {allServers && ranked.length > FOLD && (
          <button type="button" onClick={() => setAllServers(false)} className="rounded-md px-1.5 py-px text-[10px] text-fg-3 hover:bg-hover hover:text-fg-2">
            Show fewer
          </button>
        )}
      </div>
      {openServer && (
        <div className="mt-1.5 flex flex-wrap gap-1 rounded-md border border-line bg-sunken/40 p-1.5">
          {(servers.find(([s]) => s === openServer)?.[1] ?? []).sort().map((t) => (
            <ToolChip key={t} name={t} n={usedBy.get(`${openServer} · ${t}`)} />
          ))}
        </div>
      )}
    </div>
  );
}

function ToolChip({ name, n }: { name: string; n?: number }) {
  return (
    <span
      title={n ? `Used ${n} time${n === 1 ? "" : "s"}` : "Available, not used"}
      className={cx("inline-flex items-center gap-1 rounded-md px-1.5 py-px font-mono text-[10px] ring-1", n ? "bg-accent/10 text-fg ring-accent/40" : "bg-sunken text-fg-3 ring-line")}
    >
      {name}
      {n ? <span className="tabular-nums text-fg-2">{n}</span> : null}
    </span>
  );
}
