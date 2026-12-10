import { useId, useMemo, useState, type ReactNode } from "react";
import { useWidth } from "../hooks";
import { compact } from "../format";
import { cx } from "./ui";

// Hand-rolled SVG charts following one spec: thin marks (columns <= 24px, 4px rounded data-end,
// square at the baseline), 2px surface gaps between stacked segments, hairline recessive grid,
// legend for >= 2 series, hover tooltip on every mark, text in text tokens (never series color).

export interface Series {
  key: string;
  label: string;
  color: string;
}

export interface Column {
  t: number;
  values: Record<string, number>;
}

/** Clean axis maximum and ticks (3 intervals). */
function niceScale(max: number): number[] {
  if (max <= 0) return [0, 1];
  const raw = max / 3;
  const pow = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * pow).find((s) => s * 3 >= max) ?? pow * 10;
  const s = Math.max(1, step);
  return [0, s, 2 * s, 3 * s];
}

function topRounded(x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.min(r, w / 2, h);
  return `M${x},${y + h}V${y + rr}Q${x},${y} ${x + rr},${y}H${x + w - rr}Q${x + w},${y} ${x + w},${y + rr}V${y + h}Z`;
}

export function Legend({ series, className }: { series: Series[]; className?: string }) {
  if (series.length < 2) return null;
  return (
    <ul className={cx("flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-fg-2", className)}>
      {series.map((s) => (
        <li key={s.key} className="inline-flex items-center gap-1.5">
          <span className="size-2 rounded-sm" style={{ background: s.color }} />
          {s.label}
        </li>
      ))}
    </ul>
  );
}

export function StackedColumns({
  data,
  series,
  height = 200,
  formatTick,
  formatTitle,
  unit = "events",
}: {
  data: Column[];
  series: Series[];
  height?: number;
  formatTick: (t: number, i: number) => string | null;
  formatTitle: (t: number) => string;
  unit?: string;
}) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const [hover, setHover] = useState<number | null>(null);
  const padL = 36,
    padR = 4,
    padT = 8,
    padB = 22;
  const innerW = Math.max(0, width - padL - padR);
  const innerH = height - padT - padB;
  const totals = data.map((d) => series.reduce((a, s) => a + (d.values[s.key] ?? 0), 0));
  const ticks = niceScale(Math.max(0, ...totals));
  const max = ticks[ticks.length - 1]!;
  const band = data.length ? innerW / data.length : 0;
  const barW = Math.max(2, Math.min(24, band * 0.64));
  const y = (v: number) => padT + innerH - (v / max) * innerH;
  const labelEvery = Math.max(1, Math.ceil(56 / Math.max(band, 1)));
  const hv = hover != null ? data[hover] : undefined;

  return (
    <div ref={ref} className="relative select-none" onMouseLeave={() => setHover(null)}>
      {width > 0 && (
        <svg width={width} height={height} role="img" aria-label={`Stacked columns of ${unit} over time`}>
          {ticks.map((t) => (
            <g key={t}>
              <line x1={padL} x2={width - padR} y1={y(t)} y2={y(t)} stroke={t === 0 ? "var(--axis)" : "var(--grid)"} strokeWidth={1} shapeRendering="crispEdges" />
              <text x={padL - 8} y={y(t)} dy="0.32em" textAnchor="end" className="fill-fg-3 text-[10px] tabular-nums">
                {compact(t)}
              </text>
            </g>
          ))}
          {hover != null && <rect x={padL + hover * band} y={padT} width={band} height={innerH} fill="var(--hover)" />}
          {data.map((d, i) => {
            const x = padL + i * band + (band - barW) / 2;
            let cum = 0;
            const segs = series.filter((s) => (d.values[s.key] ?? 0) > 0);
            return (
              <g key={d.t}>
                {segs.map((s, j) => {
                  const v = d.values[s.key] ?? 0;
                  const y0 = y(cum);
                  cum += v;
                  const y1 = y(cum);
                  const gap = j > 0 ? 2 : 0;
                  const h = Math.max(0, y0 - y1 - gap);
                  if (h <= 0) return null;
                  const top = j === segs.length - 1;
                  return top ? <path key={s.key} d={topRounded(x, y1, barW, h, 4)} fill={s.color} /> : <rect key={s.key} x={x} y={y1} width={barW} height={h} fill={s.color} />;
                })}
                {(() => {
                  const label = i % labelEvery === 0 ? formatTick(d.t, i) : null;
                  return label ? (
                    <text x={padL + i * band + band / 2} y={height - 6} textAnchor="middle" className="fill-fg-3 text-[10px] tabular-nums">
                      {label}
                    </text>
                  ) : null;
                })()}
                <rect x={padL + i * band} y={padT} width={band} height={innerH} fill="transparent" onMouseEnter={() => setHover(i)} />
              </g>
            );
          })}
        </svg>
      )}
      {hv && hover != null && (
        <Tooltip x={padL + hover * band + band / 2} width={width}>
          <div className="mb-1 text-[11px] font-medium text-fg">{formatTitle(hv.t)}</div>
          {series
            .filter((s) => (hv.values[s.key] ?? 0) > 0)
            .map((s) => (
              <div key={s.key} className="flex items-center gap-2 text-[11px] text-fg-2">
                <span className="size-2 rounded-sm" style={{ background: s.color }} />
                <span className="flex-1">{s.label}</span>
                <span className="tabular-nums text-fg">{(hv.values[s.key] ?? 0).toLocaleString()}</span>
              </div>
            ))}
          <div className="mt-1 border-t border-line pt-1 flex justify-between text-[11px] text-fg-2">
            <span>Total</span>
            <span className="tabular-nums text-fg">
              {totals[hover]!.toLocaleString()} {unit}
            </span>
          </div>
        </Tooltip>
      )}
    </div>
  );
}

function Tooltip({ x, width, children }: { x: number; width: number; children: ReactNode }) {
  const w = 190;
  const left = Math.min(Math.max(0, x - w / 2), Math.max(0, width - w));
  return (
    <div className="pointer-events-none absolute top-0 z-10 rounded-lg border border-line-strong bg-raised/95 px-2.5 py-2 shadow-xl backdrop-blur" style={{ left, width: w }}>
      {children}
    </div>
  );
}

/** 12–48 point trend in the de-emphasis ink, latest point accented. */
export function Sparkline({ values, width = 84, height = 28, color = "var(--accent)" }: { values: number[]; width?: number; height?: number; color?: string }) {
  const id = useId();
  if (values.length < 2) return null;
  const max = Math.max(1, ...values);
  const step = (width - 4) / (values.length - 1);
  const pts = values.map((v, i) => [2 + i * step, height - 3 - (v / max) * (height - 6)] as const);
  const line = pts.map(([x, y], i) => `${i ? "L" : "M"}${x.toFixed(1)},${y.toFixed(1)}`).join("");
  const last = pts[pts.length - 1]!;
  return (
    <svg width={width} height={height} aria-hidden>
      <defs>
        <linearGradient id={id} x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor={color} stopOpacity="0.22" />
          <stop offset="1" stopColor={color} stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={`${line}L${last[0]},${height}L2,${height}Z`} fill={`url(#${id})`} />
      <path d={line} fill="none" stroke={color} strokeWidth="1.5" strokeLinejoin="round" strokeLinecap="round" opacity="0.9" />
      <circle cx={last[0]} cy={last[1]} r="2.5" fill={color} stroke="var(--panel)" strokeWidth="1.5" />
    </svg>
  );
}

/** Horizontal bars with the value at the tip. */
export function BarList({ rows, max, format = (n) => n.toLocaleString(), onClick }: { rows: { key: string; label: ReactNode; value: number; color?: string; hint?: string }[]; max?: number; format?: (n: number) => string; onClick?: (key: string) => void }) {
  const m = max ?? Math.max(1, ...rows.map((r) => r.value));
  return (
    <ul className="space-y-1.5">
      {rows.map((r) => {
        const body = (
          <>
            <div className="flex items-center justify-between gap-3 text-xs">
              <span className="min-w-0 truncate text-fg-2">{r.label}</span>
              <span className="tabular-nums text-fg shrink-0">{format(r.value)}</span>
            </div>
            <div className="mt-1 h-1.5 rounded-full bg-sunken overflow-hidden">
              <div className="h-full rounded-full" style={{ width: `${Math.max(1.5, (r.value / m) * 100)}%`, background: r.color ?? "var(--accent)" }} />
            </div>
          </>
        );
        return (
          <li key={r.key} title={r.hint}>
            {onClick ? (
              <button type="button" onClick={() => onClick(r.key)} className="w-full text-left rounded-md px-1 -mx-1 py-0.5 hover:bg-hover">
                {body}
              </button>
            ) : (
              body
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** Day × hour grid, one sequential hue, lightness by quantile bin. */
export function Heatmap({ grid, rowLabels, title }: { grid: number[][]; rowLabels: string[]; title: (row: number, hour: number, n: number) => string }) {
  const [hover, setHover] = useState<string | null>(null);
  const { cuts } = useMemo(() => {
    const vals = grid.flat().filter((v) => v > 0).sort((a, b) => a - b);
    const q = (p: number) => vals[Math.min(vals.length - 1, Math.floor(p * vals.length))] ?? 0;
    return { cuts: [q(0.25), q(0.5), q(0.75)] };
  }, [grid]);
  const level = (v: number) => (v <= 0 ? 0 : v <= cuts[0]! ? 1 : v <= cuts[1]! ? 2 : v <= cuts[2]! ? 3 : 4);
  const fill = ["var(--sunken)", "color-mix(in oklab, var(--seq) 22%, var(--panel))", "color-mix(in oklab, var(--seq) 45%, var(--panel))", "color-mix(in oklab, var(--seq) 70%, var(--panel))", "var(--seq)"];
  return (
    <div>
      <div className="grid gap-[3px]" style={{ gridTemplateColumns: `2.25rem repeat(24, minmax(0, 1fr))` }}>
        {grid.map((row, r) => (
          <div key={r} className="contents">
            <div className="text-[10px] text-fg-3 self-center pr-1">{rowLabels[r]}</div>
            {row.map((v, h) => (
              <div
                key={h}
                className={cx("aspect-square max-h-6 rounded-[3px] transition-[outline]", hover === `${r}-${h}` && "outline-2 outline-fg/60")}
                style={{ background: fill[level(v)] }}
                title={title(r, h, v)}
                onMouseEnter={() => setHover(`${r}-${h}`)}
                onMouseLeave={() => setHover(null)}
              />
            ))}
          </div>
        ))}
        <div />
        {Array.from({ length: 24 }, (_, h) => (
          <div key={h} className="text-center text-[10px] text-fg-3 tabular-nums">
            {h % 6 === 0 ? `${String(h).padStart(2, "0")}h` : ""}
          </div>
        ))}
      </div>
      <div className="mt-2 flex items-center justify-end gap-1.5 text-[10px] text-fg-3">
        Fewer
        {fill.map((f, i) => (
          <span key={i} className="size-2.5 rounded-[2px]" style={{ background: f }} />
        ))}
        More
      </div>
    </div>
  );
}
