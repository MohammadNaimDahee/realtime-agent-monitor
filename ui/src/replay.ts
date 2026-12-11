import type { AgentEvent } from "./types";

/** Playback speeds. "skip" plays in real time but jumps over idle gaps. */
export type Speed = 1 | 4 | 16 | "skip";

/** In "skip" mode, a quiet stretch longer than this is jumped over. */
export const IDLE_GAP_MS = 1_500;
/** In "skip" mode, each step stays on screen at least this long before a jump. */
export const MIN_DWELL_MS = 600;

/** Steps in the order they happened (ties keep insertion order). */
export function replayOrder(evs: AgentEvent[]): AgentEvent[] {
  return [...evs].sort((a, b) => a.ts - b.ts || a.seq - b.seq);
}

/** Index of the last step at or before `t`, or -1 before the first one. */
export function indexAt(rows: AgentEvent[], t: number): number {
  let lo = 0;
  let hi = rows.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (rows[mid]!.ts <= t) {
      found = mid;
      lo = mid + 1;
    } else hi = mid - 1;
  }
  return found;
}

/**
 * Advance the playhead by `wallMs` of real time. `dwellMs` is how long the current step has
 * been shown (only "skip" uses it). Never moves past `end`.
 */
export function advance(rows: AgentEvent[], t: number, wallMs: number, speed: Speed, dwellMs: number, end: number): number {
  if (speed !== "skip") return Math.min(end, t + wallMs * speed);
  const next = rows[indexAt(rows, t) + 1];
  if (next && next.ts - t > IDLE_GAP_MS) return dwellMs >= MIN_DWELL_MS ? next.ts : t;
  return Math.min(end, t + wallMs);
}

/** Step counts per bucket across [start, end], for the density strip above the scrubber. */
export function density(rows: AgentEvent[], start: number, end: number, buckets: number): number[] {
  const out = new Array<number>(buckets).fill(0);
  const span = Math.max(1, end - start);
  for (const e of rows) {
    const i = Math.min(buckets - 1, Math.max(0, Math.floor(((e.ts - start) / span) * buckets)));
    out[i]! += 1;
  }
  return out;
}

/** "m:ss" or "h:mm:ss" for a playback position. */
export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}
