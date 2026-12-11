import { useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Hand, Loader2, ShieldCheck, X } from "lucide-react";
import { api, keys } from "../api";
import type { PendingApproval, Session } from "../types";
import { sessionTitle } from "../format";
import { useNow } from "../hooks";
import { AgentMark, CopyButton, cx } from "./ui";
import { QuestionForm, readQuestions } from "./Questions";

/** Waiting permission prompts. Polls only while dashboard approvals are switched on. */
export function usePendingApprovals() {
  const settings = useQuery({ queryKey: ["settings"], queryFn: api.settings, staleTime: 30_000 });
  const on = settings.data?.approvals.enabled ?? false;
  return useQuery({ queryKey: ["approvals"], queryFn: api.approvals, enabled: on, refetchInterval: on ? 1500 : false });
}

/** The prompts waiting for an answer, as cards with Allow / Deny. */
export function ApprovalList({ items, sessions, className }: { items: PendingApproval[]; sessions?: Map<string, Session>; className?: string }) {
  if (!items.length) return null;
  return (
    <section aria-label="Waiting for your answer" className={cx("space-y-2", className)}>
      {items.map((a) => (
        <ApprovalCard key={a.id} a={a} session={sessions?.get(a.session_id)} />
      ))}
    </section>
  );
}

function ApprovalCard({ a, session }: { a: PendingApproval; session?: Session }) {
  const qc = useQueryClient();
  const now = useNow(1000);
  const [denying, setDenying] = useState(false);
  const [reason, setReason] = useState("");
  const decide = useMutation({
    mutationFn: (body: { decision: "allow" | "deny" | "answer"; rule?: number; message?: string; answers?: Record<string, string> }) => api.decide(a.id, body),
    onSettled: () => {
      void qc.invalidateQueries({ queryKey: ["approvals"] });
      void qc.invalidateQueries({ queryKey: keys.attentionOpen });
    },
  });
  const gone = decide.error instanceof Error && decide.error.message.startsWith("410");
  const left = Math.max(0, Math.ceil((a.expires - now) / 1000));
  const target = describeInput(a.tool, a.input);
  const busy = decide.isPending;

  const questions = a.tool === "AskUserQuestion" ? readQuestions(a.input) : [];

  if (decide.isSuccess)
    return (
      <div className="flex items-center gap-2 rounded-xl border border-good/30 bg-good/10 px-4 py-2.5 text-xs text-good-fg">
        <Check className="size-4" /> {decide.variables?.decision === "deny" ? "Denied." : decide.variables?.decision === "answer" ? "Answer sent." : "Allowed."} The agent carries on.
      </div>
    );

  const meta = (
    <p className="mt-0.5 flex items-center gap-1.5 text-[11px] text-fg-3">
      <AgentMark agent={a.agent} size="xs" />
      <a className="truncate hover:text-fg-2 hover:underline" href={`#/sessions/${encodeURIComponent(a.session_id)}`}>
        {session ? sessionTitle(session) : a.session_id.slice(0, 8)}
      </a>
      <span>·</span>
      <span className="tabular-nums" title="After this the question goes back to the terminal">
        {left > 0 ? `${left}s left` : "handing back to the terminal…"}
      </span>
    </p>
  );

  if (questions.length)
    return (
      <article className="rounded-xl border border-accent/40 bg-accent/5 shadow-sm">
        <div className="px-4 pt-3">
          <p className="text-[13px] font-semibold text-fg">{questions.length > 1 ? `Asking you ${questions.length} questions` : "Asking you a question"}</p>
          {meta}
        </div>
        <div className="px-4 py-3">
          {gone ? (
            <p className="text-xs text-fg-3">This question is no longer waiting: it was handed back to the terminal.</p>
          ) : (
            <>
              <QuestionForm questions={questions} busy={busy} onSubmit={(answers) => decide.mutate({ decision: "answer", answers })} />
              {decide.isError && !gone && <p className="mt-2 text-xs text-crit-fg">Couldn't send your answer. Is FleetPerch running?</p>}
            </>
          )}
        </div>
      </article>
    );

  return (
    <article className="rounded-xl border border-serious/40 bg-serious/10 shadow-sm">
      <div className="flex items-start gap-3 px-4 pt-3">
        <Hand className="mt-0.5 size-4 shrink-0 text-serious-fg" />
        <div className="min-w-0 flex-1">
          <p className="text-[13px] font-semibold text-fg">
            Wants to use <span className="font-mono">{a.tool}</span>
            {a.subagent && <span className="ml-2 rounded bg-sunken px-1.5 py-px align-[1px] text-[10px] font-medium text-fg-2 ring-1 ring-line">subagent: {a.subagent}</span>}
          </p>
          <p className="mt-0.5 flex items-center gap-1.5 text-[11px] text-fg-3">
            <AgentMark agent={a.agent} size="xs" />
            <a className="truncate hover:text-fg-2 hover:underline" href={`#/sessions/${encodeURIComponent(a.session_id)}`}>
              {session ? sessionTitle(session) : a.session_id.slice(0, 8)}
            </a>
            <span>·</span>
            <span className="tabular-nums" title="After this the prompt goes back to the terminal">
              {left > 0 ? `${left}s left` : "handing back to the terminal…"}
            </span>
          </p>
        </div>
      </div>
      <div className="mx-4 mt-2 overflow-hidden rounded-md border border-line bg-sunken">
        <div className="flex items-center justify-between border-b border-line px-2.5 py-1 text-[10px] font-medium uppercase tracking-wider text-fg-3">
          {target.label}
          <CopyButton text={target.text} label={`Copy ${target.label.toLowerCase()}`} />
        </div>
        <pre className="max-h-56 overflow-auto whitespace-pre-wrap break-all px-3 py-2 font-mono text-[12px] leading-relaxed text-fg">{target.text}</pre>
      </div>
      {gone ? (
        <p className="px-4 py-3 text-xs text-fg-3">This prompt is no longer waiting: it was answered in the terminal or handed back to it.</p>
      ) : denying ? (
        <form
          className="flex flex-wrap items-center gap-2 px-4 py-3"
          onSubmit={(e) => {
            e.preventDefault();
            decide.mutate({ decision: "deny", message: reason.trim() || undefined });
          }}
        >
          <input
            autoFocus
            value={reason}
            onChange={(e) => setReason(e.target.value)}
            maxLength={500}
            placeholder="Tell the agent why (optional)"
            aria-label="Reason for denying"
            className="h-8 min-w-0 flex-1 rounded-md border border-line bg-panel px-2.5 text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
          />
          <button type="submit" disabled={busy} className={cx(btn, "border-crit/50 text-crit-fg hover:bg-crit/10")}>
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <X className="size-3.5" />} Deny
          </button>
          <button type="button" onClick={() => setDenying(false)} className={cx(btn, "border-transparent")}>
            Cancel
          </button>
        </form>
      ) : (
        <div className="flex flex-wrap items-center gap-2 px-4 py-3">
          <button type="button" disabled={busy} onClick={() => decide.mutate({ decision: "allow" })} className={cx(btn, "border-transparent bg-accent text-white hover:brightness-110")}>
            {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Check className="size-3.5" />} Allow once
          </button>
          {a.suggestions.map((s, i) => (
            <button key={i} type="button" disabled={busy} onClick={() => decide.mutate({ decision: "allow", rule: i })} className={btn} title={`Allow, and remember this (${destinationLabel(s.destination)})`}>
              <ShieldCheck className="size-3.5" /> {suggestionLabel(s)}
            </button>
          ))}
          <button type="button" disabled={busy} onClick={() => setDenying(true)} className={cx(btn, "ml-auto border-crit/40 text-crit-fg hover:bg-crit/10")}>
            <X className="size-3.5" /> Deny…
          </button>
          {decide.isError && !gone && <p className="w-full text-xs text-crit-fg">Couldn't send your answer. Is FleetPerch running?</p>}
        </div>
      )}
    </article>
  );
}

const btn =
  "inline-flex h-8 items-center gap-1.5 rounded-md border border-line-strong px-3 text-xs font-medium text-fg-2 transition-colors hover:bg-hover hover:text-fg focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

/** The part of a tool's input the user is being asked about. */
function describeInput(tool: string, input: unknown): { label: string; text: string } {
  const o = (input ?? {}) as Record<string, unknown>;
  if (typeof o.command === "string") return { label: "Command", text: o.command };
  if (typeof o.file_path === "string") {
    const body = typeof o.content === "string" ? `\n\n${o.content}` : typeof o.new_string === "string" ? `\n\n${o.new_string}` : "";
    return { label: tool === "Read" ? "File" : "File and change", text: `${o.file_path}${body}` };
  }
  if (typeof o.url === "string") return { label: "URL", text: o.url };
  return { label: "Input", text: JSON.stringify(input, null, 2) };
}

/** "Always allow Bash(npm test:*)", "Always allow edits in this session", … */
function suggestionLabel(s: Record<string, unknown>): string {
  const rules = Array.isArray(s.rules) ? (s.rules as Record<string, unknown>[]) : [];
  if (s.type === "addRules" && rules.length) {
    const r = rules
      .map((x) => (x.ruleContent ? `${String(x.toolName)}(${String(x.ruleContent)})` : String(x.toolName)))
      .join(", ");
    return `${s.behavior === "deny" ? "Always deny" : "Always allow"} ${r}`;
  }
  if (s.type === "setMode") return `Allow and switch to ${String(s.mode)}`;
  if (s.type === "addDirectories") return "Allow and add this folder";
  return "Allow and remember";
}

function destinationLabel(d: unknown): string {
  switch (d) {
    case "session":
      return "for this session";
    case "localSettings":
      return "in this project, just for you";
    case "projectSettings":
      return "in this project's shared settings";
    case "userSettings":
      return "for all your projects";
    default:
      return "Claude Code decides where";
  }
}

/** Pending approvals of one session, for its page. */
export function SessionApprovals({ sessionId }: { sessionId: string }) {
  const q = usePendingApprovals();
  const mine = useMemo(() => (q.data ?? []).filter((a) => a.session_id === sessionId), [q.data, sessionId]);
  return <ApprovalList items={mine} className="mt-3" />;
}
