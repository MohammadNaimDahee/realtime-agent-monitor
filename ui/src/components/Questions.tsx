import { useState } from "react";
import { Check, Copy, Loader2, MessageCircleQuestion, Send, Terminal } from "lucide-react";
import { cx } from "./ui";

/** A question an agent asked, in the shape the adapters normalize to. */
export interface AgentQuestion {
  question: string;
  header?: string;
  id?: string;
  options: { label: string; description?: string }[];
  multiSelect?: boolean;
}

/** The questions in an event payload or a tool input, keeping only well-formed ones. */
export function readQuestions(v: unknown): AgentQuestion[] {
  const raw = (v as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((q) => {
    const o = (q ?? {}) as Record<string, unknown>;
    if (typeof o.question !== "string" || !o.question.trim()) return [];
    const options = Array.isArray(o.options)
      ? (o.options as Record<string, unknown>[]).flatMap((x) =>
          typeof x?.label === "string" ? [{ label: x.label, description: typeof x.description === "string" ? x.description : undefined }] : [],
        )
      : [];
    return [
      {
        question: o.question,
        header: typeof o.header === "string" ? o.header : undefined,
        id: typeof o.id === "string" ? o.id : undefined,
        options,
        multiSelect: o.multiSelect === true,
      },
    ];
  });
}

/** Where the user answers a question the dashboard can't answer for this agent. */
function answerHint(agent: string, blocking: boolean): string {
  const name =
    agent === "codex"
      ? "Codex"
      : agent === "claude-code"
        ? "Claude Code"
        : agent === "copilot"
          ? "Copilot"
          : agent === "opencode"
            ? "OpenCode"
            : "the agent";
  if (agent === "claude-code") return "Answer in Claude Code's terminal. To answer here instead, turn on “Answer from the dashboard” in Settings.";
  if (agent === "opencode") return "Answer in OpenCode. Click an option to copy it.";
  const how = blocking ? `choose it in ${name}'s terminal` : `type it as your next message to ${name}`;
  return `${name} doesn't let other apps answer its questions, so ${how}. Click an option to copy it.`;
}

/** Read-only view of an agent's questions with their options. */
export function QuestionList({ questions, agent, blocking = true }: { questions: AgentQuestion[]; agent: string; blocking?: boolean }) {
  return (
    <div className="space-y-2">
      {questions.map((q, i) => (
        <div key={i} className="rounded-md border border-line bg-panel px-3 py-2.5">
          <QuestionHead q={q} />
          {q.options.length > 0 && (
            <ul className="mt-2 space-y-1">
              {q.options.map((o, j) =>
                agent === "claude-code" ? (
                  <li key={j} className="rounded-md bg-sunken px-2.5 py-1.5 text-xs ring-1 ring-line">
                    <span className="font-medium text-fg">{o.label}</span>
                    {o.description && <span className="text-fg-3"> · {o.description}</span>}
                  </li>
                ) : (
                  <li key={j}>
                    <CopyOption label={o.label} description={o.description} />
                  </li>
                ),
              )}
            </ul>
          )}
        </div>
      ))}
      <p className="flex items-start gap-1.5 text-xs text-fg-3">
        <Terminal className="mt-px size-3.5 shrink-0" />
        {answerHint(agent, blocking)}
      </p>
    </div>
  );
}

/** An option the user can copy, to paste as the answer in the agent's terminal. */
function CopyOption({ label, description }: { label: string; description?: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      title="Copy this answer"
      onClick={(e) => {
        e.stopPropagation();
        void navigator.clipboard?.writeText(label).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1500);
        });
      }}
      className="group flex w-full items-center gap-2 rounded-md bg-sunken px-2.5 py-1.5 text-left text-xs ring-1 ring-line transition-colors hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent"
    >
      <span className="min-w-0 flex-1">
        <span className="font-medium text-fg">{label}</span>
        {description && <span className="text-fg-3"> · {description}</span>}
      </span>
      <span className={cx("flex shrink-0 items-center gap-1 text-[11px]", copied ? "text-good-fg" : "text-fg-3 opacity-0 group-hover:opacity-100 group-focus-visible:opacity-100")}>
        {copied ? <Check className="size-3" /> : <Copy className="size-3" />}
        {copied ? "Copied" : "Copy"}
      </span>
    </button>
  );
}

function QuestionHead({ q }: { q: AgentQuestion }) {
  return (
    <div className="flex items-start gap-2">
      <MessageCircleQuestion className="mt-0.5 size-4 shrink-0 text-accent-fg" />
      <div className="min-w-0">
        {q.header && <span className="mr-1.5 rounded bg-sunken px-1.5 py-px align-[1px] text-[10px] font-medium uppercase tracking-wider text-fg-3 ring-1 ring-line">{q.header}</span>}
        <span className="text-[13px] font-medium text-fg">{q.question}</span>
        {q.multiSelect && <span className="ml-1.5 text-[11px] text-fg-3">(pick any)</span>}
      </div>
    </div>
  );
}

/**
 * Answer the questions here. Each answer is the chosen option(s) or the user's own words;
 * Claude Code receives them as `answers` (question text → labels joined with ", ").
 */
export function QuestionForm({
  questions,
  busy,
  onSubmit,
}: {
  questions: AgentQuestion[];
  busy: boolean;
  onSubmit: (answers: Record<string, string>) => void;
}) {
  const [picked, setPicked] = useState<Record<number, string[]>>({});
  const [own, setOwn] = useState<Record<number, string>>({});

  const answerOf = (i: number) => {
    const words = (own[i] ?? "").trim();
    const labels = picked[i] ?? [];
    return [...labels, ...(words ? [words] : [])].join(", ");
  };
  const ready = questions.every((_, i) => answerOf(i) !== "");

  const toggle = (i: number, label: string, multi: boolean) =>
    setPicked((p) => {
      const cur = p[i] ?? [];
      const next = multi ? (cur.includes(label) ? cur.filter((x) => x !== label) : [...cur, label]) : cur[0] === label ? [] : [label];
      return { ...p, [i]: next };
    });

  return (
    <form
      className="space-y-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (!ready || busy) return;
        onSubmit(Object.fromEntries(questions.map((q, i) => [q.question, answerOf(i)])));
      }}
    >
      {questions.map((q, i) => (
        <fieldset key={i} className="rounded-md border border-line bg-panel px-3 py-2.5">
          <legend className="sr-only">{q.question}</legend>
          <QuestionHead q={q} />
          <div className="mt-2 grid gap-1.5" role={q.multiSelect ? "group" : "radiogroup"} aria-label={q.question}>
            {q.options.map((o, j) => {
              const on = (picked[i] ?? []).includes(o.label);
              return (
                <button
                  key={j}
                  type="button"
                  role={q.multiSelect ? "checkbox" : "radio"}
                  aria-checked={on}
                  disabled={busy}
                  onClick={() => toggle(i, o.label, !!q.multiSelect)}
                  className={cx(
                    "flex items-start gap-2 rounded-md px-2.5 py-1.5 text-left text-xs ring-1 transition-colors focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50",
                    on ? "bg-accent/15 ring-accent/60" : "bg-sunken ring-line hover:bg-hover",
                  )}
                >
                  <span
                    className={cx(
                      "mt-0.5 grid size-3.5 shrink-0 place-items-center border",
                      q.multiSelect ? "rounded-[3px]" : "rounded-full",
                      on ? "border-accent bg-accent text-white" : "border-line-strong",
                    )}
                  >
                    {on && <Check className="size-2.5" strokeWidth={3} />}
                  </span>
                  <span>
                    <span className="font-medium text-fg">{o.label}</span>
                    {o.description && <span className="text-fg-3"> · {o.description}</span>}
                  </span>
                </button>
              );
            })}
            <input
              value={own[i] ?? ""}
              onChange={(e) => setOwn((s) => ({ ...s, [i]: e.target.value }))}
              maxLength={2000}
              disabled={busy}
              placeholder={q.options.length ? "Or answer in your own words" : "Your answer"}
              aria-label={`Your own answer to: ${q.question}`}
              className="h-8 min-w-0 rounded-md border border-line bg-sunken px-2.5 text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
            />
          </div>
        </fieldset>
      ))}
      <button
        type="submit"
        disabled={!ready || busy}
        className="inline-flex h-8 items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-medium text-white transition hover:brightness-110 focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50"
      >
        {busy ? <Loader2 className="size-3.5 animate-spin" /> : <Send className="size-3.5" />} Send answer
      </button>
    </form>
  );
}
