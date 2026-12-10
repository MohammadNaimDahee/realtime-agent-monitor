import { useState } from "react";
import {
  AlertTriangle,
  Bot,
  Brain,
  CheckCircle2,
  ChevronRight,
  FilePen,
  Hand,
  Plug,
  Play,
  Square,
  Terminal,
  User,
  Users,
  Wrench,
  XCircle,
} from "lucide-react";
import type { AgentEvent } from "../types";
import { clock, SEVERITY_STYLE, str } from "../format";

/** Renders one timeline entry. `result` is the tool_result answering this call, if any. */
export function EventView({ ev, result }: { ev: AgentEvent; result?: AgentEvent }) {
  const p = ev.payload;
  const flagged = ev.severity !== "none" && ev.severity !== "info";
  const frame = flagged ? `border ${SEVERITY_STYLE[ev.severity]}` : "";

  switch (ev.kind) {
    case "prompt":
      return (
        <Row icon={<User className="size-4 text-sky-300" />} ts={ev.ts}>
          <div className="rounded-lg bg-sky-950/50 border border-sky-900/60 px-3 py-2 whitespace-pre-wrap break-words text-sky-50">
            {str(p.text) || ev.summary}
          </div>
        </Row>
      );
    case "assistant_message":
      return (
        <Row icon={<Bot className="size-4 text-violet-300" />} ts={ev.ts}>
          <div className={`whitespace-pre-wrap break-words ${p.system ? "text-slate-500 italic" : "text-slate-100"}`}>
            {str(p.text) || ev.summary}
          </div>
        </Row>
      );
    case "thinking":
      return (
        <Row icon={<Brain className="size-4 text-slate-400" />} ts={ev.ts}>
          <Collapsible label={<span className="text-slate-400 italic">Thinking: {ev.summary}</span>}>
            <pre className="text-slate-400 whitespace-pre-wrap text-xs">{str(p.text)}</pre>
          </Collapsible>
        </Row>
      );
    case "command_exec": {
      const exit = (result?.payload.is_error ? 1 : undefined) ?? (p.exit_code as number | null | undefined);
      const output = str(p.output) || str(result?.payload.output);
      return (
        <Row icon={<Terminal className="size-4 text-emerald-300" />} ts={ev.ts}>
          <div className={`rounded-lg bg-slate-950 ${frame || "border border-slate-800"} overflow-hidden`}>
            <div className="flex items-start gap-2 px-3 py-2 font-mono text-[13px]">
              <span className="text-emerald-400 select-none">$</span>
              <span className="whitespace-pre-wrap break-all text-slate-100 flex-1">{str(p.command) || ev.summary}</span>
              {exit != null && exit !== 0 && <Badge tone="red">exit {exit}</Badge>}
              {flagged && <Badge tone="amber">{ev.severity}</Badge>}
            </div>
            {typeof p.description === "string" && p.description && (
              <div className="px-3 -mt-1 pb-2 text-xs text-slate-500">{p.description}</div>
            )}
            {output && (
              <Collapsible label={<span className="text-xs text-slate-500">output</span>} className="border-t border-slate-800 px-3 py-1">
                <pre className="text-xs text-slate-300 whitespace-pre-wrap break-all max-h-96 overflow-auto">{output}</pre>
              </Collapsible>
            )}
          </div>
        </Row>
      );
    }
    case "file_edit":
      return (
        <Row icon={<FilePen className="size-4 text-amber-300" />} ts={ev.ts}>
          <div className={`rounded-lg bg-slate-950 ${frame || "border border-slate-800"} overflow-hidden`}>
            <div className="px-3 py-2 text-sm text-slate-200 font-mono break-all">{ev.summary}</div>
            <Collapsible label={<span className="text-xs text-slate-500">diff</span>} className="border-t border-slate-800 px-3 py-1" defaultOpen>
              <Diff payload={p} />
            </Collapsible>
            {result?.payload.is_error === true && <ResultLine ev={result} />}
          </div>
        </Row>
      );
    case "tool_call":
    case "mcp_call":
    case "subagent_start":
      return (
        <Row
          icon={
            ev.kind === "mcp_call" ? (
              <Plug className="size-4 text-fuchsia-300" />
            ) : ev.kind === "subagent_start" ? (
              <Users className="size-4 text-indigo-300" />
            ) : (
              <Wrench className="size-4 text-slate-300" />
            )
          }
          ts={ev.ts}
        >
          <div className={`rounded-lg ${frame || "border border-slate-800"} bg-slate-900/60`}>
            <Collapsible
              className="px-3 py-1.5"
              label={
                <span className="text-sm text-slate-200 break-all">
                  {ev.kind === "subagent_start" && <span className="text-indigo-300">Subagent · </span>}
                  {ev.summary}
                  {flagged && <Badge tone="amber">{ev.severity}</Badge>}
                </span>
              }
            >
              <pre className="text-xs text-slate-400 whitespace-pre-wrap break-all max-h-80 overflow-auto">{str(p.input ?? p)}</pre>
            </Collapsible>
            {result && <ResultLine ev={result} />}
          </div>
        </Row>
      );
    case "tool_result":
      // Orphan result (its call is outside the loaded window).
      return (
        <Row icon={<ChevronRight className="size-4 text-slate-500" />} ts={ev.ts}>
          <ResultLine ev={ev} />
        </Row>
      );
    case "permission_request":
      return (
        <Row icon={<Hand className="size-4 text-amber-300" />} ts={ev.ts}>
          <div className="rounded-lg border border-amber-600/70 bg-amber-950/40 px-3 py-2 text-amber-100">{ev.summary}</div>
        </Row>
      );
    case "error":
      return (
        <Row icon={<AlertTriangle className="size-4 text-red-400" />} ts={ev.ts}>
          <div className="rounded-lg border border-red-700/70 bg-red-950/40 px-3 py-2 text-red-100 whitespace-pre-wrap">{ev.summary}</div>
        </Row>
      );
    case "idle":
      return (
        <div className="flex items-center gap-3 py-3 text-xs text-emerald-400/80">
          <CheckCircle2 className="size-4" />
          <span>{ev.summary}</span>
          <span className="flex-1 border-t border-dashed border-emerald-900/70" />
          <span className="text-slate-600 tabular-nums">{clock(ev.ts)}</span>
        </div>
      );
    case "session_start":
    case "session_end":
    case "subagent_stop":
      return (
        <div className="flex items-center gap-3 py-2 text-xs text-slate-500">
          {ev.kind === "session_end" ? <Square className="size-3.5" /> : <Play className="size-3.5" />}
          <span>{ev.summary}</span>
          <span className="flex-1 border-t border-slate-800" />
          <span className="tabular-nums">{clock(ev.ts)}</span>
        </div>
      );
    default:
      return (
        <Row icon={<ChevronRight className="size-4 text-slate-500" />} ts={ev.ts}>
          <span className="text-slate-400 text-sm">{ev.summary}</span>
        </Row>
      );
  }
}

function Row({ icon, ts, children }: { icon: React.ReactNode; ts: number; children: React.ReactNode }) {
  return (
    <div className="flex gap-3 py-1.5 group">
      <div className="pt-1 shrink-0">{icon}</div>
      <div className="flex-1 min-w-0 text-sm">{children}</div>
      <div className="pt-1 text-[11px] text-slate-600 tabular-nums shrink-0 opacity-0 group-hover:opacity-100 transition-opacity">
        {clock(ts)}
      </div>
    </div>
  );
}

function ResultLine({ ev }: { ev: AgentEvent }) {
  const err = ev.payload.is_error === true;
  return (
    <Collapsible
      className="border-t border-slate-800 px-3 py-1"
      label={
        <span className={`text-xs ${err ? "text-red-300" : "text-slate-500"} inline-flex items-center gap-1`}>
          {err && <XCircle className="size-3.5" />}
          {ev.summary || "(no output)"}
        </span>
      }
    >
      <pre className="text-xs text-slate-300 whitespace-pre-wrap break-all max-h-96 overflow-auto">{str(ev.payload.output)}</pre>
    </Collapsible>
  );
}

function Collapsible({
  label,
  children,
  className = "",
  defaultOpen = false,
}: {
  label: React.ReactNode;
  children: React.ReactNode;
  className?: string;
  defaultOpen?: boolean;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className={className}>
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        className="flex items-start gap-1 text-left w-full hover:opacity-90 focus-visible:outline focus-visible:outline-sky-500 rounded"
      >
        <ChevronRight className={`size-3.5 mt-0.5 shrink-0 text-slate-500 transition-transform ${open ? "rotate-90" : ""}`} />
        <span className="min-w-0">{label}</span>
      </button>
      {open && <div className="mt-1 pl-4">{children}</div>}
    </div>
  );
}

function Badge({ tone, children }: { tone: "red" | "amber"; children: React.ReactNode }) {
  const c = tone === "red" ? "bg-red-900/60 text-red-200" : "bg-amber-900/60 text-amber-200";
  return <span className={`ml-2 rounded px-1.5 py-0.5 text-[11px] font-medium uppercase tracking-wide ${c}`}>{children}</span>;
}

/** Claude-style old/new edits, Codex unified diffs, or whole new files. */
function Diff({ payload }: { payload: Record<string, unknown> }) {
  const edits = Array.isArray(payload.edits) ? (payload.edits as Record<string, unknown>[]) : [];
  const files = Array.isArray(payload.files) ? (payload.files as Record<string, unknown>[]) : [];
  return (
    <div className="font-mono text-xs max-h-[28rem] overflow-auto space-y-2">
      {edits.map((e, i) => (
        <div key={i}>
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
        <div key={i}>
          <div className="text-slate-400 py-0.5">
            {str(f.path)} <span className="text-slate-600">({str(f.change)})</span>
          </div>
          {f.diff
            ? str(f.diff)
                .split("\n")
                .map((l, j) => <DiffLine key={j} sign={l[0] === "+" ? "+" : l[0] === "-" ? "-" : l.startsWith("@@") ? "@" : " "} text={l.slice(l.startsWith("@@") ? 0 : 1)} />)
            : str(f.content)
                .split("\n")
                .map((l, j) => <DiffLine key={j} sign="+" text={l} />)}
        </div>
      ))}
    </div>
  );
}

function DiffLine({ sign, text }: { sign: string; text: string }) {
  const style =
    sign === "+" ? "bg-emerald-950/60 text-emerald-200" : sign === "-" ? "bg-red-950/60 text-red-200" : sign === "@" ? "text-sky-400" : "text-slate-400";
  return (
    <div className={`whitespace-pre-wrap break-all px-1 ${style}`}>
      <span className="select-none opacity-60 mr-2">{sign === "@" ? "" : sign}</span>
      {text}
    </div>
  );
}
