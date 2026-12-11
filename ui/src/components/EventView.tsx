import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  AlertTriangle,
  Bot,
  Brain,
  CheckCircle2,
  ChevronRight,
  FilePen,
  Hand,
  Loader2,
  Play,
  Plug,
  Square,
  Terminal,
  User,
  Users,
  Wrench,
  XCircle,
} from "lucide-react";
import { api, keys } from "../api";
import type { AgentEvent, EventKind } from "../types";
import { clock, clockSec, KIND_LABEL, str } from "../format";
import { CopyButton, cx, SeverityBadge, Tag } from "./ui";
import { QuestionList, readQuestions } from "./Questions";

const ICON: Partial<Record<EventKind, { I: typeof User; c: string }>> = {
  prompt: { I: User, c: "text-accent-fg" },
  assistant_message: { I: Bot, c: "text-fg-2" },
  thinking: { I: Brain, c: "text-fg-3" },
  command_exec: { I: Terminal, c: "text-good-fg" },
  file_edit: { I: FilePen, c: "text-warn-fg" },
  tool_call: { I: Wrench, c: "text-fg-2" },
  mcp_call: { I: Plug, c: "text-fg-2" },
  subagent_start: { I: Users, c: "text-fg-2" },
  subagent_stop: { I: Users, c: "text-fg-3" },
  permission_request: { I: Hand, c: "text-warn-fg" },
  error: { I: AlertTriangle, c: "text-crit-fg" },
  tool_result: { I: ChevronRight, c: "text-fg-3" },
  idle: { I: CheckCircle2, c: "text-good-fg" },
  session_start: { I: Play, c: "text-fg-3" },
  session_end: { I: Square, c: "text-fg-3" },
};

export function KindIcon({ kind, className = "size-3.5" }: { kind: EventKind; className?: string }) {
  const k = ICON[kind] ?? { I: ChevronRight, c: "text-fg-3" };
  return <k.I className={cx(className, k.c, "shrink-0")} aria-hidden />;
}

/**
 * One line per event: the summary and a few flags. Nothing else is loaded until the user expands
 * the row; then the full event (prompt text, output, diff) is fetched on demand.
 */
export function EventRow({ ev, result, compact = false, defaultOpen = false, highlight = false }: { ev: AgentEvent; result?: AgentEvent; compact?: boolean; defaultOpen?: boolean; highlight?: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  if (ev.kind === "idle" || ev.kind === "session_start" || ev.kind === "session_end" || ev.kind === "subagent_stop") {
    return (
      <div className="flex items-center gap-2.5 py-1.5 pl-1 text-[11px] text-fg-3">
        <KindIcon kind={ev.kind} />
        <span className={ev.kind === "idle" ? "text-good-fg" : ""}>{ev.summary || KIND_LABEL[ev.kind]}</span>
        <span className="flex-1 border-t border-dashed border-line" />
        <span className="tabular-nums">{clock(ev.ts)}</span>
      </div>
    );
  }
  const exit = ev.payload.exit_code as number | null | undefined;
  const failed = (exit != null && exit !== 0) || result?.payload.is_error === true || result?.payload.is_error === 1;
  const isPrompt = ev.kind === "prompt";
  const system = ev.kind === "assistant_message" && !!ev.payload.system;

  return (
    <div className={cx("group rounded-lg", isPrompt && "my-1.5 border border-accent/20 bg-accent/[0.06]", open && !isPrompt && "bg-sunken/60 ring-1 ring-line", highlight && "ring-2 ring-accent/70")}>
      <button type="button" onClick={() => setOpen((o) => !o)} aria-expanded={open} className="flex w-full items-start gap-2.5 rounded-lg px-2 py-1.5 text-left hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent">
        <span className="mt-[3px]">
          <KindIcon kind={ev.kind} />
        </span>
        <span className={cx("min-w-0 flex-1 text-[13px] leading-5", compact ? "truncate" : "line-clamp-2 break-words", isPrompt ? "text-fg font-medium" : system ? "text-fg-3 italic" : ev.kind === "command_exec" ? "font-mono text-[12px] text-fg" : ev.kind === "thinking" ? "text-fg-3 italic" : "text-fg-2")}>
          {typeof ev.payload.subagent === "string" && ev.kind !== "subagent_start" && (
            <span className="mr-1.5 inline-flex rounded bg-sunken px-1 py-px align-[1px] font-sans text-[10px] font-medium not-italic text-fg-3 ring-1 ring-line" title="Done by a subagent">
              {ev.payload.subagent}
            </span>
          )}
          {ev.kind === "command_exec" && <span className="text-good-fg select-none mr-1.5">$</span>}
          {ev.summary || KIND_LABEL[ev.kind]}
        </span>
        <span className="flex shrink-0 items-center gap-1.5 pt-px">
          {failed && (
            <Tag tone="crit">
              <XCircle className="size-3" />
              {exit != null && exit !== 0 ? `exit ${exit}` : "failed"}
            </Tag>
          )}
          {ev.severity !== "none" && ev.severity !== "info" && <SeverityBadge severity={ev.severity} />}
          <span className="text-[11px] tabular-nums text-fg-3 w-16 whitespace-nowrap text-right">{clock(ev.ts)}</span>
          <ChevronRight className={cx("size-3.5 text-fg-3 transition-transform", open && "rotate-90")} />
        </span>
      </button>
      {open && <EventDetail id={ev.id} />}
    </div>
  );
}

/** Full content of one event, fetched lazily. */
export function EventDetail({ id, className }: { id: string; className?: string }) {
  const q = useQuery({ queryKey: keys.event(id), queryFn: () => api.event(id), staleTime: Infinity });
  if (q.isLoading)
    return (
      <div className="flex items-center gap-2 px-9 pb-3 text-xs text-fg-3">
        <Loader2 className="size-3.5 animate-spin" /> Loading…
      </div>
    );
  if (!q.data) return <div className="px-9 pb-3 text-xs text-crit-fg">Couldn't load this event.</div>;
  const { event: ev, result } = q.data;
  const p = ev.payload;
  const questions = readQuestions(p);
  return (
    <div className={cx("animate-in space-y-2 text-[13px]", className ?? "px-2 pb-2.5 pl-8")}>
      {(() => {
        if (questions.length) return <QuestionList questions={questions} agent={ev.agent} blocking={p.blocking !== false} />;
        switch (ev.kind) {
          case "prompt":
          case "assistant_message":
          case "thinking":
          case "error":
          case "permission_request":
            return <Block text={str(p.text) || ev.summary} />;
          case "command_exec": {
            const out = str(p.output) || str(result?.payload.output);
            return (
              <>
                <Code label="Command" text={str(p.command) || ev.summary} copy />
                {typeof p.description === "string" && p.description && <p className="text-xs text-fg-3">{p.description}</p>}
                {out ? <Code label="Output" text={out} /> : <p className="text-xs text-fg-3">No output captured.</p>}
              </>
            );
          }
          case "file_edit":
            return (
              <>
                <Diff payload={p} />
                {result?.payload.is_error === true && <Code label="Error" text={str(result.payload.output)} />}
              </>
            );
          default:
            return (
              <>
                <Code label="Input" text={str(p.input ?? p)} />
                {result && <Code label={result.payload.is_error ? "Error" : "Result"} text={str(result.payload.output) || result.summary} />}
              </>
            );
        }
      })()}
      <div className="text-[10px] text-fg-3 tabular-nums">
        {clockSec(ev.ts)} · {questions.length ? "Question" : KIND_LABEL[ev.kind]}
      </div>
    </div>
  );
}

function Block({ text }: { text: string }) {
  return <div className="max-h-[28rem] overflow-auto whitespace-pre-wrap break-words rounded-md border border-line bg-panel px-3 py-2 text-fg-2 leading-relaxed">{text}</div>;
}

function Code({ label, text, copy }: { label: string; text: string; copy?: boolean }) {
  return (
    <div className="rounded-md border border-line bg-sunken overflow-hidden">
      <div className="flex items-center justify-between border-b border-line px-2.5 py-1 text-[10px] font-medium uppercase tracking-wider text-fg-3">
        {label}
        {copy && <CopyButton text={text} label={`Copy ${label.toLowerCase()}`} />}
      </div>
      <pre className="max-h-96 overflow-auto px-3 py-2 font-mono text-[12px] leading-relaxed text-fg-2 whitespace-pre-wrap break-all">{text}</pre>
    </div>
  );
}

/** Claude-style old/new edits, Codex unified diffs, or whole new files. */
export function Diff({ payload }: { payload: Record<string, unknown> }) {
  const edits = Array.isArray(payload.edits) ? (payload.edits as Record<string, unknown>[]) : [];
  const files = Array.isArray(payload.files) ? (payload.files as Record<string, unknown>[]) : [];
  return (
    <div className="rounded-md border border-line bg-sunken font-mono text-[12px] max-h-[28rem] overflow-auto py-1">
      {edits.map((e, i) => (
        <div key={i} className={i ? "border-t border-line mt-1 pt-1" : ""}>
          {str(e.old_string)
            .split("\n")
            .filter((l, j, a) => l !== "" || j < a.length - 1)
            .map((l, j) => (
              <DiffLine key={`o${j}`} sign="-" text={l} />
            ))}
          {str(e.new_string)
            .split("\n")
            .map((l, j) => (
              <DiffLine key={`n${j}`} sign="+" text={l} />
            ))}
        </div>
      ))}
      {files.map((f, i) => (
        <div key={i} className={i ? "border-t border-line mt-1 pt-1" : ""}>
          <div className="px-3 py-0.5 text-fg-3">
            {str(f.path)} <span className="opacity-70">({str(f.change)})</span>
          </div>
          {f.diff
            ? str(f.diff)
                .split("\n")
                .map((l, j) => <DiffLine key={j} sign={l.startsWith("@@") ? "@" : l[0] === "+" ? "+" : l[0] === "-" ? "-" : " "} text={l.startsWith("@@") ? l : l.slice(1)} />)
            : str(f.content)
                .split("\n")
                .map((l, j) => <DiffLine key={j} sign="+" text={l} />)}
        </div>
      ))}
      {!edits.length && !files.length && <p className="px-3 py-1 text-fg-3 font-sans text-xs">No diff recorded.</p>}
    </div>
  );
}

function DiffLine({ sign, text }: { sign: string; text: string }) {
  const style = sign === "+" ? "bg-good/10 text-good-fg" : sign === "-" ? "bg-crit/10 text-crit-fg" : sign === "@" ? "text-accent-fg" : "text-fg-3";
  return (
    <div className={cx("whitespace-pre-wrap break-all px-3", style)}>
      <span className="mr-2 inline-block w-2 select-none opacity-60">{sign === "@" ? "" : sign}</span>
      {text}
    </div>
  );
}
