import { useDeferredValue, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Search as SearchIcon } from "lucide-react";
import { api } from "../api";
import { agentInfo, absTime } from "../format";

/** FTS5 snippets mark matches with « ». Render them as <mark> without using innerHTML. */
function Snippet({ text }: { text: string }) {
  const parts = text.split(/(«[^»]*»)/g);
  return (
    <>
      {parts.map((p, i) =>
        p.startsWith("«") ? (
          <mark key={i} className="bg-amber-500/30 text-amber-100 rounded px-0.5">
            {p.slice(1, -1)}
          </mark>
        ) : (
          <span key={i}>{p}</span>
        ),
      )}
    </>
  );
}

export function Search({ onOpen }: { onOpen: (sessionId: string) => void }) {
  const [q, setQ] = useState("");
  const query = useDeferredValue(q.trim());
  const results = useQuery({ queryKey: ["search", query], queryFn: () => api.search(query), enabled: query.length >= 2 });

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-3xl mx-auto px-6 py-6">
        <label className="relative block">
          <span className="sr-only">Search all agent activity</span>
          <SearchIcon className="size-4 absolute left-3 top-1/2 -translate-y-1/2 text-slate-500" />
          <input
            autoFocus
            value={q}
            onChange={(e) => setQ(e.target.value)}
            placeholder="Search prompts, commands, files, output…"
            className="w-full rounded-lg bg-slate-900 border border-slate-700 pl-9 pr-3 py-2.5 text-sm text-slate-100 placeholder:text-slate-500 focus:outline-none focus:border-sky-500"
          />
        </label>
        {results.data && <p className="text-xs text-slate-500 mt-3">{results.data.length} results</p>}
        <ul className="mt-2 divide-y divide-slate-800">
          {results.data?.map((h) => (
            <li key={h.event.id}>
              <button type="button" onClick={() => onOpen(h.event.session_id)} className="w-full text-left py-3 hover:bg-slate-900/60 px-2 rounded">
                <div className="text-xs text-slate-500">
                  {agentInfo(h.event.agent).name} · {h.event.kind.replace("_", " ")} · {absTime(h.event.ts)}
                </div>
                <div className="text-sm text-slate-200 mt-0.5 break-words">
                  <Snippet text={h.snippet || h.event.summary} />
                </div>
              </button>
            </li>
          ))}
        </ul>
      </div>
    </div>
  );
}
