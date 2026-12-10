import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowDownToLine, ArrowUpFromLine, Coins, DatabaseZap, Gauge } from "lucide-react";
import { api } from "../api";
import { agentInfo, compact, localDay, sortAgents } from "../format";
import { Legend, StackedColumns, type Column, type Series } from "../components/charts";
import { AgentDot, Card, CardHeader, Empty, Segmented, Skeleton, Stat } from "../components/ui";

const DAY = 86_400_000;

export function Usage() {
  const [days, setDays] = useState(14);
  const usage = useQuery({ queryKey: ["usage", days], queryFn: () => api.usage(days) });

  const d = useMemo(() => {
    const rows = usage.data ?? [];
    const now = Date.now();
    const dayKeys = Array.from({ length: days }, (_, i) => localDay(now - (days - 1 - i) * DAY));
    const byDay = new Map<string, Record<string, number>>(dayKeys.map((k) => [k, {}]));
    const models = new Map<string, { agent: string; model: string; input: number; output: number; cache_read: number; cache_write: number }>();
    const t = { input: 0, output: 0, cache_read: 0, cache_write: 0 };
    for (const r of rows) {
      const total = r.input + r.output + r.cache_read + r.cache_write;
      const v = byDay.get(r.day);
      if (v) v[r.agent] = (v[r.agent] ?? 0) + total;
      const key = `${r.agent}|${r.model}`;
      const m = models.get(key) ?? { agent: r.agent, model: r.model, input: 0, output: 0, cache_read: 0, cache_write: 0 };
      m.input += r.input;
      m.output += r.output;
      m.cache_read += r.cache_read;
      m.cache_write += r.cache_write;
      models.set(key, m);
      t.input += r.input;
      t.output += r.output;
      t.cache_read += r.cache_read;
      t.cache_write += r.cache_write;
    }
    const columns: Column[] = dayKeys.map((k) => ({ t: new Date(`${k}T00:00:00`).getTime(), values: byDay.get(k) ?? {} }));
    const modelRows = [...models.values()].map((m) => ({ ...m, total: m.input + m.output + m.cache_read + m.cache_write })).sort((a, b) => b.total - a.total);
    const agents = sortAgents(rows.map((r) => r.agent));
    return { columns, modelRows, t, total: t.input + t.output + t.cache_read + t.cache_write, agents };
  }, [usage.data, days]);

  const series: Series[] = d.agents.map((id) => ({ key: id, label: agentInfo(id).name, color: agentInfo(id).color }));
  const hit = d.t.cache_read + d.t.input > 0 ? d.t.cache_read / (d.t.cache_read + d.t.input) : 0;

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-[1280px] space-y-4 px-6 py-6">
        <div className="flex flex-wrap items-end gap-3">
          <div className="flex-1">
            <h1 className="text-xl font-semibold tracking-tight text-fg">Usage</h1>
            <p className="mt-0.5 text-sm text-fg-3">Tokens per agent and model, read straight from each agent's logs.</p>
          </div>
          <Segmented label="Period" value={days} onChange={setDays} options={[7, 14, 30, 90].map((n) => ({ value: n, label: `${n}d` }))} />
        </div>

        <div className="grid grid-cols-2 gap-3 md:grid-cols-5">
          <Stat label="Total tokens" icon={<Coins className="size-3.5" />} value={usage.isLoading ? <Skeleton className="h-6 w-14" /> : compact(d.total)} hint={`last ${days} days · ${d.total ? Math.round((d.t.cache_read / d.total) * 100) : 0}% cache reads`} />
          <Stat label="Fresh input" icon={<ArrowDownToLine className="size-3.5" />} value={compact(d.t.input)} />
          <Stat label="Cache read" icon={<DatabaseZap className="size-3.5" />} value={compact(d.t.cache_read)} hint={`${compact(d.t.cache_write)} written`} />
          <Stat label="Output" icon={<ArrowUpFromLine className="size-3.5" />} value={compact(d.t.output)} />
          <Stat label="Cache hit rate" icon={<Gauge className="size-3.5" />} value={`${hit > 0.99 && hit < 1 ? (hit * 100).toFixed(1) : Math.round(hit * 100)}%`} hint="cache read ÷ (cache read + input)" />
        </div>

        <Card>
          <CardHeader title="Tokens per day" subtitle="Input, output and cache, by agent" />
          <div className="px-4 pb-4">
            <Legend series={series} className="mb-2" />
            {usage.isLoading ? (
              <Skeleton className="h-[240px]" />
            ) : d.total === 0 ? (
              <Empty title="No usage recorded in this period" />
            ) : (
              <StackedColumns
                data={d.columns}
                series={series}
                height={240}
                unit="tokens"
                formatTick={(t) => new Date(t).toLocaleDateString([], { month: "short", day: "numeric" })}
                formatTitle={(t) => new Date(t).toLocaleDateString([], { weekday: "long", month: "short", day: "numeric" })}
              />
            )}
          </div>
        </Card>

        <Card className="overflow-hidden">
          <CardHeader title="By agent and model" subtitle="Share of all tokens in the period" />
          <div className="overflow-x-auto">
            <table className="w-full text-xs">
              <thead className="text-left text-[10px] uppercase tracking-wider text-fg-3">
                <tr className="border-y border-line">
                  <th className="px-4 py-2 font-medium">Agent · model</th>
                  <th className="px-3 py-2 text-right font-medium">Input</th>
                  <th className="px-3 py-2 text-right font-medium">Cache read</th>
                  <th className="px-3 py-2 text-right font-medium">Cache write</th>
                  <th className="px-3 py-2 text-right font-medium">Output</th>
                  <th className="px-3 py-2 text-right font-medium">Total</th>
                  <th className="w-44 px-4 py-2 font-medium">Share</th>
                </tr>
              </thead>
              <tbody className="tabular-nums">
                {d.modelRows.map((m) => (
                  <tr key={`${m.agent}|${m.model}`} className="border-b border-line last:border-0 hover:bg-hover">
                    <td className="px-4 py-2">
                      <span className="flex items-center gap-2">
                        <AgentDot agent={m.agent} />
                        <span className="text-fg">{agentInfo(m.agent).name}</span>
                        <span className="truncate text-fg-3">{m.model}</span>
                      </span>
                    </td>
                    <td className="px-3 py-2 text-right text-fg-2">{compact(m.input)}</td>
                    <td className="px-3 py-2 text-right text-fg-2">{compact(m.cache_read)}</td>
                    <td className="px-3 py-2 text-right text-fg-2">{compact(m.cache_write)}</td>
                    <td className="px-3 py-2 text-right text-fg-2">{compact(m.output)}</td>
                    <td className="px-3 py-2 text-right font-medium text-fg">{compact(m.total)}</td>
                    <td className="px-4 py-2">
                      <div className="flex items-center gap-2">
                        <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-sunken">
                          <div className="h-full rounded-full" style={{ width: `${Math.max(1, (m.total / Math.max(1, d.total)) * 100)}%`, background: agentInfo(m.agent).color }} />
                        </div>
                        <span className="w-9 text-right text-fg-3">{Math.round((m.total / Math.max(1, d.total)) * 100)}%</span>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {!usage.isLoading && d.modelRows.length === 0 && <p className="px-4 py-6 text-xs text-fg-3">No usage in this period.</p>}
          </div>
          <p className="border-t border-line px-4 py-2.5 text-[11px] text-fg-3">Cost estimates per model are coming. Token counts are exact, as reported by each agent.</p>
        </Card>
      </div>
    </div>
  );
}
