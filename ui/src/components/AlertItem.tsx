import { useState, type ReactNode } from "react";
import { Check, ChevronRight, ListTree, RotateCcw, X } from "lucide-react";
import type { Attention } from "../types";
import { alertHref } from "../hooks";
import { EventDetail } from "./EventView";
import { CopyButton, cx } from "./ui";

/**
 * One alert's actions plus, when expanded, the full step behind it: the whole command with its
 * output, the full edit or tool input. The one-line summary in lists is cut short; this isn't.
 */
export function AlertExpand({ a, onAct, compact = false }: { a: Attention; onAct?: (action: "resolve" | "dismiss" | "reopen") => void; compact?: boolean }) {
  return (
    <div className={cx("mt-2 space-y-2", compact && "mt-1.5")}>
      {a.rule_id === "context.large" ? <CompactHelp a={a} /> : <EventDetail id={a.event_id} className="px-0 pb-0" />}
      <AlertActions a={a} onAct={onAct} />
    </div>
  );
}

/** What to do about a large context: run /compact in that session. */
function CompactHelp({ a }: { a: Attention }) {
  return (
    <div className="space-y-2 rounded-md border border-line bg-panel px-3 py-2.5 text-xs text-fg-2">
      <p>{a.detail}</p>
      <p>
        In the session's terminal, type <code className="rounded bg-sunken px-1 font-mono text-fg">/compact</code>. You can tell it what to keep, for example{" "}
        <code className="rounded bg-sunken px-1 font-mono text-fg">/compact keep the plan and open TODOs</code>. Best done between tasks, not in the middle of one. This clears by itself once the session has compacted.
      </p>
      <div className="flex items-center gap-1.5">
        <code className="rounded-md bg-sunken px-2 py-1 font-mono text-[12px] text-fg ring-1 ring-line">/compact</code>
        <CopyButton text="/compact" label="Copy /compact" />
      </div>
    </div>
  );
}

export function AlertActions({ a, onAct }: { a: Attention; onAct?: (action: "resolve" | "dismiss" | "reopen") => void }) {
  return (
    <div className="flex flex-wrap items-center gap-1.5">
      <ActionLink href={alertHref(a)} icon={<ListTree className="size-3.5" />}>
        Show in session
      </ActionLink>
      {onAct &&
        (a.status === "open" ? (
          <>
            <ActionBtn onClick={() => onAct("resolve")} icon={<Check className="size-3.5" />} title="Handled: move it to history">
              Resolve
            </ActionBtn>
            <ActionBtn onClick={() => onAct("dismiss")} icon={<X className="size-3.5" />} title="Not a problem: hide it">
              Dismiss
            </ActionBtn>
          </>
        ) : (
          <ActionBtn onClick={() => onAct("reopen")} icon={<RotateCcw className="size-3.5" />}>
            Reopen
          </ActionBtn>
        ))}
    </div>
  );
}

/** Chevron that says whether the alert is expanded. */
export function ExpandChevron({ open, className }: { open: boolean; className?: string }) {
  return <ChevronRight className={cx("size-3.5 shrink-0 text-fg-3 transition-transform", open && "rotate-90", className)} />;
}

export function useExpanded() {
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const toggle = (id: string) =>
    setOpen((s) => {
      const n = new Set(s);
      if (n.has(id)) n.delete(id);
      else n.add(id);
      return n;
    });
  return { isOpen: (id: string) => open.has(id), toggle };
}

const btn = "inline-flex h-7 items-center gap-1.5 rounded-md border border-line-strong px-2.5 text-xs font-medium text-fg-2 transition-colors hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent";

function ActionLink({ href, icon, children }: { href: string; icon: ReactNode; children: ReactNode }) {
  return (
    <a href={href} className={btn} onClick={(e) => e.stopPropagation()}>
      {icon}
      {children}
    </a>
  );
}

function ActionBtn({ onClick, icon, title, children }: { onClick: () => void; icon: ReactNode; title?: string; children: ReactNode }) {
  return (
    <button
      type="button"
      title={title}
      className={btn}
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
    >
      {icon}
      {children}
    </button>
  );
}
