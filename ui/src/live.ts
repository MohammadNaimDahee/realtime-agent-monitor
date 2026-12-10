import { useEffect, useState } from "react";
import type { QueryClient } from "@tanstack/react-query";
import type { AgentEvent, Attention, LiveMessage, Session } from "./types";

export type ConnectionState = "connecting" | "live" | "offline";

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

    const flush = () => {
      frame = 0;
      const batch = queue;
      queue = [];
      apply(qc, batch);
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
        const delay = Math.min(15_000, 500 * 2 ** retry++);
        timer = setTimeout(connect, delay);
      };
    };
    connect();
    return () => {
      closed = true;
      if (timer) clearTimeout(timer);
      if (frame) cancelAnimationFrame(frame);
      ws?.close();
    };
  }, [qc]);

  return state;
}

function apply(qc: QueryClient, batch: LiveMessage[]) {
  if (batch.some((m) => m.type === "resync")) {
    void qc.invalidateQueries();
    return;
  }
  const sessions = new Map<string, Session>();
  const eventsBySession = new Map<string, AgentEvent[]>();
  const attention = new Map<string, Attention>();
  for (const m of batch) {
    if (m.type === "session") sessions.set(m.data.id, m.data);
    else if (m.type === "event") {
      const list = eventsBySession.get(m.data.session_id) ?? [];
      list.push(m.data);
      eventsBySession.set(m.data.session_id, list);
    } else if (m.type === "attention") attention.set(m.data.id, m.data);
  }

  if (sessions.size) {
    qc.setQueryData<Session[]>(["sessions"], (old) => {
      if (!old) return old;
      const byId = new Map(old.map((s) => [s.id, s]));
      for (const s of sessions.values()) byId.set(s.id, s);
      return [...byId.values()].sort((a, b) => b.last_event_at - a.last_event_at);
    });
  }

  for (const [sid, evs] of eventsBySession) {
    qc.setQueryData<AgentEvent[]>(["events", sid], (old) => {
      if (!old) return old; // not open: fetched fresh when opened
      const seen = new Set(old.map((e) => e.id));
      const merged = old.concat(evs.filter((e) => !seen.has(e.id)));
      merged.sort((a, b) => a.ts - b.ts || a.seq - b.seq);
      return merged;
    });
  }

  if (attention.size) {
    qc.setQueryData<Attention[]>(["attention", "open"], (old) => {
      if (!old) return old;
      const byId = new Map(old.map((a) => [a.id, a]));
      for (const a of attention.values()) {
        if (a.status === "open") byId.set(a.id, a);
        else byId.delete(a.id);
      }
      return [...byId.values()].sort((a, b) => b.ts - a.ts);
    });
  }
}
