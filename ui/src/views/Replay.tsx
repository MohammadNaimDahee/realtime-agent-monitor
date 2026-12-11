import { useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ChevronRight, Pause, Play, RotateCcw, SkipBack, SkipForward } from "lucide-react";
import { api } from "../api";
import type { EventKind, Session } from "../types";
import { clockSec, KIND_LABEL } from "../format";
import { attachResults } from "../events";
import { advance, density, elapsed, indexAt, replayOrder, type Speed } from "../replay";
import { Button, cx, Empty, Segmented, Skeleton } from "../components/ui";
import { EventDetail, EventRow, KindIcon } from "../components/EventView";

/** Steps fetched for a replay (the API's maximum). */
const LIMIT = 5000;
const TICK_MS = 100;
const BUCKETS = 120;

const SPEEDS: { value: Speed; label: string }[] = [
  { value: 1, label: "1×" },
  { value: 4, label: "4×" },
  { value: 16, label: "16×" },
  { value: "skip", label: "Skip idle" },
];

/** Step through a session in the order things happened, with play/pause, speed and a scrubber. */
export function ReplayTab({ s }: { s: Session }) {
  const q = useQuery({ queryKey: ["replay", s.id], queryFn: () => api.events(s.id, { limit: LIMIT }), staleTime: 30_000 });
  const { rows, results } = useMemo(() => {
    const { rows, results } = attachResults(q.data ?? [], false);
    return { rows: replayOrder(rows), results };
  }, [q.data]);
  const start = rows[0]?.ts ?? 0;
  const end = rows.at(-1)?.ts ?? 0;

  const [t, setT] = useState<number | null>(null);
  const [playing, setPlaying] = useState(false);
  const [speed, setSpeed] = useState<Speed>("skip");
  const playhead = Math.min(end, Math.max(start, t ?? start));
  const idx = indexAt(rows, playhead);
  const current = idx >= 0 ? rows[idx] : undefined;

  // The interval reads the playhead through a ref so it isn't recreated on every tick.
  const tRef = useRef(playhead);
  tRef.current = playhead;
  useEffect(() => {
    if (!playing || rows.length === 0) return;
    let last = performance.now();
    let step = indexAt(rows, tRef.current);
    let stepSince = last;
    const id = setInterval(() => {
      const now = performance.now();
      const next = advance(rows, tRef.current, now - last, speed, now - stepSince, end);
      last = now;
      const i = indexAt(rows, next);
      if (i !== step) {
        step = i;
        stepSince = now;
      }
      tRef.current = next;
      setT(next);
      if (next >= end) setPlaying(false);
    }, TICK_MS);
    return () => clearInterval(id);
  }, [playing, speed, rows, end]);

  const togglePlay = () => {
    if (!playing && playhead >= end) setT(start);
    setPlaying((p) => !p);
  };
  const goTo = (i: number) => {
    const e = rows[Math.max(0, Math.min(rows.length - 1, i))];
    if (e) setT(e.ts);
  };

  const scroller = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => scroller.current, estimateSize: () => 34, overscan: 12, getItemKey: (i) => rows[i]!.id });
  useEffect(() => {
    if (idx >= 0) v.scrollToIndex(idx, { align: "center" });
  }, [idx, v]);

  const bins = useMemo(() => density(rows, start, end, BUCKETS), [rows, start, end]);
  const peak = Math.max(1, ...bins);
  const played = end > start ? (playhead - start) / (end - start) : 1;

  if (q.isLoading)
    return (
      <div className="space-y-2 p-6">
        <Skeleton className="h-24" />
        <Skeleton className="h-64" />
      </div>
    );
  if (q.isError) return <Empty title="Couldn't load this session's steps" />;
  if (rows.length === 0) return <Empty title="Nothing to replay yet" />;

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div className="space-y-2.5 border-b border-line px-6 py-3">
        <div className="flex flex-wrap items-center gap-2">
          <Button variant="primary" onClick={togglePlay} aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause" : "Play"}>
            {playing ? <Pause className="size-3.5" /> : <Play className="size-3.5" />}
            {playing ? "Pause" : playhead >= end ? "Replay" : "Play"}
          </Button>
          <Button variant="outline" onClick={() => goTo(idx - 1)} disabled={idx <= 0} aria-label="Previous step" title="Previous step">
            <SkipBack className="size-3.5" />
          </Button>
          <Button variant="outline" onClick={() => goTo(idx + 1)} disabled={idx >= rows.length - 1} aria-label="Next step" title="Next step">
            <SkipForward className="size-3.5" />
          </Button>
          <Button
            variant="ghost"
            onClick={() => {
              setPlaying(false);
              setT(start);
            }}
            aria-label="Back to the start"
            title="Back to the start"
          >
            <RotateCcw className="size-3.5" />
          </Button>
          <Segmented label="Replay speed" value={speed} onChange={setSpeed} options={SPEEDS} />
          <span className="ml-auto text-[11px] tabular-nums text-fg-3">
            {elapsed(playhead - start)} / {elapsed(end - start)} · step {idx + 1} of {rows.length} · {clockSec(playhead)}
          </span>
        </div>

        <div className="relative h-8">
          <div className="pointer-events-none absolute inset-x-0 top-0 flex h-5 items-end gap-px" aria-hidden>
            {bins.map((n, i) => (
              <div key={i} className={cx("flex-1 rounded-sm", (i + 0.5) / BUCKETS <= played ? "bg-accent/70" : "bg-line-strong")} style={{ height: n ? `${Math.max(12, (n / peak) * 100)}%` : 0 }} />
            ))}
          </div>
          <input
            type="range"
            min={start}
            max={Math.max(end, start + 1)}
            step={1}
            value={playhead}
            onChange={(e) => setT(Number(e.target.value))}
            aria-label="Replay position"
            aria-valuetext={`${elapsed(playhead - start)} of ${elapsed(end - start)}, step ${idx + 1} of ${rows.length}`}
            className="absolute inset-x-0 bottom-0 w-full accent-[var(--accent)]"
          />
        </div>

        {current && <CurrentStep key={current.id} id={current.id} kind={current.kind} ts={current.ts} summary={current.summary} />}
        {(q.data?.length ?? 0) >= LIMIT && <p className="text-[11px] text-fg-3">Replaying the latest {LIMIT.toLocaleString()} steps of this session.</p>}
      </div>

      <div ref={scroller} className="relative min-h-0 flex-1 overflow-y-auto px-4 py-2">
        <div className="relative mx-auto max-w-5xl" style={{ height: v.getTotalSize() }}>
          {v.getVirtualItems().map((it) => {
            const e = rows[it.index]!;
            return (
              <div
                key={it.key}
                data-index={it.index}
                ref={v.measureElement}
                className={cx("absolute inset-x-0 transition-opacity", it.index > idx && "opacity-40")}
                style={{ transform: `translateY(${it.start}px)` }}
                aria-current={it.index === idx ? "step" : undefined}
              >
                <EventRow ev={e} result={results.get(e.id)} highlight={it.index === idx} />
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

/** The step under the playhead, with its full content on request. */
function CurrentStep({ id, kind, ts, summary }: { id: string; kind: EventKind; ts: number; summary: string }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="rounded-lg border border-accent/25 bg-accent/[0.05] px-3 py-2">
      <div className="flex items-center gap-2 text-[11px] text-fg-3">
        <KindIcon kind={kind} />
        <span className="font-medium uppercase tracking-wider">{KIND_LABEL[kind]}</span>
        <span className="tabular-nums">{clockSec(ts)}</span>
        <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="ml-auto inline-flex items-center gap-1 hover:text-fg-2">
          <ChevronRight className={cx("size-3 transition-transform", open && "rotate-90")} />
          {open ? "Hide full step" : "Show full step"}
        </button>
      </div>
      <p className="mt-1 line-clamp-2 break-words text-[13px] text-fg">{summary || KIND_LABEL[kind]}</p>
      {open && <EventDetail id={id} className="-mx-1 mt-1" />}
    </div>
  );
}
