import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../api";
import { agentInfo, tokens } from "../format";

export function Usage() {
  const [days, setDays] = useState(14);
  const usage = useQuery({ queryKey: ["usage", days], queryFn: () => api.usage(days) });

  const { byDay, byModel, max } = useMemo(() => {
    const byDay = new Map<string, Map<string, number>>();
    const byModel = new Map<string, { agent: string; input: number; output: number; cache_read: number; cache_write: number }>();
    for (const r of usage.data ?? []) {
      const total = r.input + r.output + r.cache_read + r.cache_write;
      const d = byDay.get(r.day) ?? new Map<string, number>();
      d.set(r.agent, (d.get(r.agent) ?? 0) + total);
      byDay.set(r.day, d);
      const key = `${r.agent}|${r.model}`;
      const m = byModel.get(key) ?? { agent: r.agent, input: 0, output: 0, cache_read: 0, cache_write: 0 };
      m.input += r.input;
      m.output += r.output;
      m.cache_read += r.cache_read;
      m.cache_write += r.cache_write;
      byModel.set(key, m);
    }
    let max = 1;
    for (const d of byDay.values()) max = Math.max(max, [...d.values()].reduce((a, b) => a + b, 0));
    return { byDay: [...byDay.entries()].sort(([a], [b]) => (a < b ? 1 : -1)), byModel: [...byModel.entries()], max };
  }, [usage.data]);

  return (
    <div className="h-full overflow-y-auto">
      <div className="max-w-4xl mx-auto px-6 py-6 space-y-8">
        <div className="flex items-center">
          <h2 className="text-lg font-semibold text-slate-100 flex-1">Token usage</h2>
          <div className="flex gap-1" role="group" aria-label="Period">
            {[7, 14, 30, 90].map((d) => (
              <button
                key={d}
                type="button"
                onClick={() => setDays(d)}
                aria-pressed={days === d}
                className={`text-xs rounded px-2 py-1 border ${days === d ? "border-sky-500 text-sky-200" : "border-slate-700 text-slate-400 hover:text-slate-200"}`}
              >
                {d}d
              </button>
            ))}
          </div>
        </div>

        <section aria-label="Tokens per day">
          <h3 className="text-sm text-slate-400 mb-2">Tokens processed per day (input, output and cache)</h3>
          {byDay.length === 0 && <p className="text-sm text-slate-500">No usage recorded in this period.</p>}
          <div className="space-y-1.5">
            {byDay.map(([day, agents]) => {
              const total = [...agents.values()].reduce((a, b) => a + b, 0);
              return (
                <div key={day} className="flex items-center gap-3 text-xs">
                  <span className="w-24 text-slate-400 tabular-nums">{day}</span>
                  <div className="flex-1 flex h-4 rounded overflow-hidden bg-slate-900" title={`${tokens(total)} tokens`}>
                    {[...agents.entries()].map(([agent, n]) => (
                      <div key={agent} className={agentInfo(agent).color} style={{ width: `${(n / max) * 100}%` }} title={`${agentInfo(agent).name}: ${tokens(n)}`} />
                    ))}
                  </div>
                  <span className="w-16 text-right text-slate-300 tabular-nums">{tokens(total)}</span>
                </div>
              );
            })}
          </div>
        </section>

        <section aria-label="By model">
          <h3 className="text-sm text-slate-400 mb-2">By agent and model</h3>
          <table className="w-full text-sm">
            <thead className="text-xs text-slate-500 text-left">
              <tr>
                <th className="py-1 font-normal">Agent</th>
                <th className="py-1 font-normal">Model</th>
                <th className="py-1 font-normal text-right">Input</th>
                <th className="py-1 font-normal text-right">Cache read</th>
                <th className="py-1 font-normal text-right">Cache write</th>
                <th className="py-1 font-normal text-right">Output</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800 tabular-nums">
              {byModel.map(([key, m]) => (
                <tr key={key}>
                  <td className="py-1.5 text-slate-300">{agentInfo(m.agent).name}</td>
                  <td className="py-1.5 text-slate-300">{key.split("|")[1]}</td>
                  <td className="py-1.5 text-right">{tokens(m.input)}</td>
                  <td className="py-1.5 text-right">{tokens(m.cache_read)}</td>
                  <td className="py-1.5 text-right">{tokens(m.cache_write)}</td>
                  <td className="py-1.5 text-right">{tokens(m.output)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="text-xs text-slate-500 mt-3">Cost estimates per model are coming; token counts come straight from each agent's logs.</p>
        </section>
      </div>
    </div>
  );
}
