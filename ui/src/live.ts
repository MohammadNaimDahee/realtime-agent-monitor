import { useEffect, useState } from "react";
import type { QueryClient } from "@tanstack/react-query";
import { keys } from "./api";
import { checkSignedIn } from "./auth";
import { pushToast } from "./toast";
import type { ActivityRow, AgentEvent, Attention, LiveMessage, Session } from "./types";

export type ConnectionState = "connecting" | "live" | "offline";

const FEED_EXCLUDED = new Set(["usage", "tool_result", "thinking"]);
const FEED_MAX = 200;
const HOUR = 3_600_000;

/**
 * One WebSocket for the whole app. Incoming messages are folded into the TanStack Query cache,
 * batched per animation frame so bursts (e.g. a history import) don't cause render storms.
 * Reconnects with exponential backoff; on reconnect or lag ("resync") everything is refetched.
 */
export function useLive(qc: QueryClient): ConnectionState {
  const [state, setState] = useState<ConnectionState>("connecting");

  useEffect(() => {
    let ws: WebSocket | null = null;
    let retry = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let closed = false;
    let queue: LiveMessage[] = [];
    let frame = 0;
    const throttle = new SummaryThrottle(qc);

    const flush = () => {
      frame = 0;
      const batch = queue;
      queue = [];
      apply(qc, batch, throttle);
    };

    const connect = () => {
      const proto = location.protocol === "https:" ? "wss" : "ws";
      ws = new WebSocket(`${proto}://${location.host}/ws`);
      ws.onopen = () => {
        if (retry > 0) void qc.invalidateQueries();
        retry = 0;
        setState("live");
      };
      ws.onmessage = (e) => {
        try {
          queue.push(JSON.parse(e.data as string) as LiveMessage);
        } catch {
          return;
        }
        if (!frame) frame = requestAnimationFrame(flush);
      };
      ws.onclose = () => {
        setState("offline");
        if (closed) return;
        // A refused handshake looks like any other close: ask whether we are signed out.
        void checkSignedIn();
        const delay = Math.min(15_000, 500 * 2 ** retry++);
        timer = setTimeout(connect, delay);
      };
    };
    connect();
    return () => {
      closed = true;
      if (timer) clearTimeout(timer);
      if (frame) cancelAnimationFrame(frame);
      throttle.stop();
      ws?.close();
    };
  }, [qc]);

  return state;
}

/** Session summaries are aggregated server-side; refetch an open one at most every 2 s. */
class SummaryThrottle {
  private pending = new Map<string, ReturnType<typeof setTimeout>>();
  constructor(private qc: QueryClient) {}
  touch(sid: string) {
    if (this.pending.has(sid)) return;
    this.pending.set(
      sid,
      setTimeout(() => {
        this.pending.delete(sid);
        void this.qc.invalidateQueries({ queryKey: keys.summary(sid), refetchType: "active" });
        void this.qc.invalidateQueries({ queryKey: ["run", sid], refetchType: "active" });
      }, 2000),
    );
  }
  stop() {
    this.pending.forEach((t) => clearTimeout(t));
  }
}

/** Lists only carry summaries; keep live events in the same shape as `?light=1` responses. */
function toLight(e: AgentEvent): AgentEvent {
  const p = e.payload ?? {};
  return {
    ...e,
    payload: { exit_code: p.exit_code ?? null, is_error: p.is_error ?? null, tool: p.tool ?? null, path: p.path ?? null, system: p.system ?? null, light: 1 },
  };
}

function apply(qc: QueryClient, batch: LiveMessage[], throttle: SummaryThrottle) {
  if (batch.some((m) => m.type === "resync")) {
    void qc.invalidateQueries();
    return;
  }
  const sessions = new Map<string, Session>();
  const eventsBySession = new Map<string, AgentEvent[]>();
  const attention = new Map<string, Attention>();
  const all: AgentEvent[] = [];
  for (const m of batch) {
    if (m.type === "session") sessions.set(m.data.id, m.data);
    else if (m.type === "event") {
      const e = toLight(m.data);
      all.push(e);
      const list = eventsBySession.get(e.session_id) ?? [];
      list.push(e);
      eventsBySession.set(e.session_id, list);
    } else if (m.type === "attention") attention.set(m.data.id, m.data);
  }

  if (sessions.size) {
    qc.setQueryData<Session[]>(keys.sessions, (old) => {
      if (!old) return old;
      const byId = new Map(old.map((s) => [s.id, s]));
      for (const s of sessions.values()) byId.set(s.id, s);
      return [...byId.values()].sort((a, b) => b.last_event_at - a.last_event_at);
    });
  }

  for (const [sid, evs] of eventsBySession) {
    throttle.touch(sid);
    qc.setQueryData<AgentEvent[]>(keys.events(sid), (old) => {
      if (!old) return old; // not open: fetched fresh when opened
      const seen = new Set(old.map((e) => e.id));
      const merged = old.concat(evs.filter((e) => !seen.has(e.id)));
      merged.sort((a, b) => a.ts - b.ts || a.seq - b.seq);
      return merged;
    });
  }

  if (all.length) {
    // Global feed
    qc.setQueryData<AgentEvent[]>(keys.recent, (old) => {
      if (!old) return old;
      const seen = new Set(old.map((e) => e.id));
      const fresh = all.filter((e) => !FEED_EXCLUDED.has(e.kind) && !seen.has(e.id));
      if (!fresh.length) return old;
      return fresh.concat(old).sort((a, b) => b.ts - a.ts || b.seq - a.seq).slice(0, FEED_MAX);
    });
    // Activity buckets (hourly, last week): count new events where they belong.
    qc.setQueryData<ActivityRow[]>(keys.activity, (old) => {
      if (!old) return old;
      const since = Date.now() - 168 * HOUR;
      const rows = old.slice();
      const idx = new Map(rows.map((r, i) => [`${r.t}|${r.agent}|${r.kind}`, i]));
      for (const e of all) {
        if (e.ts < since || e.kind === "usage") continue;
        const t = Math.floor(e.ts / HOUR) * HOUR;
        const k = `${t}|${e.agent}|${e.kind}`;
        const i = idx.get(k);
        if (i != null) rows[i] = { ...rows[i]!, n: rows[i]!.n + 1 };
        else {
          idx.set(k, rows.length);
          rows.push({ t, agent: e.agent, kind: e.kind, n: 1 });
        }
      }
      return rows;
    });
  }

  if (attention.size) {
    const known = new Set((qc.getQueryData<Attention[]>(keys.attentionOpen) ?? []).map((a) => a.id));
    for (const a of attention.values()) {
      if (a.status === "open" && !known.has(a.id) && (a.severity === "high" || a.severity === "critical")) {
        pushToast({ id: a.id, title: a.title, detail: a.detail, severity: a.severity, agent: a.agent, sessionId: a.session_id, eventId: a.event_id, ruleId: a.rule_id });
      }
    }
    qc.setQueryData<Attention[]>(keys.attentionOpen, (old) => {
      if (!old) return old;
      const byId = new Map(old.map((a) => [a.id, a]));
      for (const a of attention.values()) {
        if (a.status === "open") byId.set(a.id, a);
        else byId.delete(a.id);
      }
      return [...byId.values()].sort((a, b) => b.ts - a.ts);
    });
    void qc.invalidateQueries({ queryKey: ["attention", "all"], refetchType: "active" });
  }
}
