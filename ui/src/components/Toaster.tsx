import { alertHref } from "../hooks";
import { X } from "lucide-react";
import { dropToast, useToasts } from "../toast";
import { agentInfo, SEVERITY_STYLE } from "../format";
import { cx, SeverityIcon } from "./ui";

/** In-app alerts for new high/critical attention items arriving live. */
export function Toaster({ onOpen }: { onOpen: (sessionId: string) => void }) {
  const toasts = useToasts();
  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-40 flex w-[360px] flex-col gap-2" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} role="status" className="animate-in pointer-events-auto relative overflow-hidden rounded-xl border border-line-strong bg-raised shadow-2xl">
          <span className={cx("absolute inset-y-0 left-0 w-1", SEVERITY_STYLE[t.severity].bar)} />
          <button
            type="button"
            className="flex w-full items-start gap-3 py-3 pl-4 pr-9 text-left"
            onClick={() => {
              if (t.eventId) location.hash = alertHref({ session_id: t.sessionId, event_id: t.eventId, rule_id: t.ruleId ?? "" });
              else onOpen(t.sessionId);
              dropToast(t.id);
            }}
          >
            <SeverityIcon severity={t.severity} className="mt-0.5 size-4" />
            <span className="min-w-0">
              <span className="block text-[13px] font-medium text-fg">{t.title}</span>
              {t.detail && <span className="mt-0.5 block truncate font-mono text-[11px] text-fg-2">{t.detail}</span>}
              <span className="mt-1 block text-[11px] text-fg-3">{agentInfo(t.agent).name} · click to see the step</span>
            </span>
          </button>
          <button type="button" aria-label="Close" onClick={() => dropToast(t.id)} className="absolute right-2 top-2 rounded p-1 text-fg-3 hover:bg-hover hover:text-fg">
            <X className="size-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
