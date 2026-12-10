import { useSyncExternalStore } from "react";
import type { Severity } from "./types";

export interface Toast {
  id: string;
  title: string;
  detail: string;
  severity: Severity;
  agent: string;
  sessionId: string;
  /** The step behind the alert; clicking the toast jumps to it. */
  eventId?: string;
  ruleId?: string;
}

let toasts: Toast[] = [];
const subs = new Set<() => void>();
const emit = () => subs.forEach((f) => f());

export function pushToast(t: Toast) {
  if (toasts.some((x) => x.id === t.id)) return;
  toasts = [t, ...toasts].slice(0, 4);
  emit();
  setTimeout(() => dropToast(t.id), 9000);
}

export function dropToast(id: string) {
  const next = toasts.filter((t) => t.id !== id);
  if (next.length !== toasts.length) {
    toasts = next;
    emit();
  }
}

export function useToasts(): Toast[] {
  return useSyncExternalStore(
    (f) => {
      subs.add(f);
      return () => subs.delete(f);
    },
    () => toasts,
  );
}
