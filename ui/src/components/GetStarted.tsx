import { useQuery } from "@tanstack/react-query";
import { CheckCircle2, CircleDashed, PlayCircle, Plug, Rocket, Terminal } from "lucide-react";
import { api } from "../api";
import { AgentMark, Card, CardHeader, CopyButton, Tag } from "./ui";

const DOCS = "https://fleetperch.com/docs/getting-started/";

/** Shown on the overview while nothing has been recorded yet: what was found, and what to do next. */
export function GetStarted() {
  const agents = useQuery({ queryKey: ["agents"], queryFn: api.agents, refetchInterval: 30_000 });
  const list = agents.data ?? [];
  const found = list.filter((a) => a.detected);
  const missing = list.filter((a) => !a.detected);

  return (
    <Card className="overflow-hidden">
      <CardHeader
        icon={<Rocket className="size-4" />}
        title="Welcome to FleetPerch"
        subtitle="Nothing has been recorded yet. Here is what FleetPerch found on this machine, and how to see your first session."
      />
      <div className="grid gap-4 px-4 pb-4 md:grid-cols-3">
        <Step n={1} icon={<Plug className="size-4" />} title="Agents on this machine">
          {agents.isLoading ? (
            <p className="text-xs text-fg-3">Looking…</p>
          ) : found.length ? (
            <ul className="space-y-1.5">
              {found.map((a) => (
                <li key={a.id} className="flex items-center gap-2 text-xs text-fg-2">
                  <AgentMark agent={a.id} size="xs" />
                  <span className="flex-1">{a.name}</span>
                  {a.enabled ? (
                    <Tag tone="good">
                      <CheckCircle2 className="size-3" /> found
                    </Tag>
                  ) : (
                    <Tag title="Switched off in Settings">off</Tag>
                  )}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-xs text-fg-3 leading-relaxed">
              No supported agent found yet. FleetPerch works with Claude Code, Codex, OpenCode, GitHub Copilot CLI, Gemini CLI, Cursor and Aider.
            </p>
          )}
          {found.length > 0 && missing.length > 0 && (
            <p className="mt-2 flex items-start gap-1.5 text-[11px] text-fg-3">
              <CircleDashed className="mt-0.5 size-3 shrink-0" />
              Not found: {missing.map((a) => a.name).join(", ")}.
            </p>
          )}
        </Step>

        <Step n={2} icon={<Terminal className="size-4" />} title="Start a session">
          <p className="text-xs text-fg-3 leading-relaxed">
            Session logs are read automatically: start or continue a session in any agent above and it appears here within seconds.
          </p>
          <p className="mt-2 text-xs text-fg-3 leading-relaxed">
            For instant alerts when an agent waits for approval or finishes (and to approve from here), add the hooks. It shows the exact change and asks first:
          </p>
          <Command text="fleetperch init" />
        </Step>

        <Step n={3} icon={<PlayCircle className="size-4" />} title="Or look around first">
          <p className="text-xs text-fg-3 leading-relaxed">
            See a full dashboard with made-up sessions, in a separate monitor that never reads your real agents:
          </p>
          <Command text="fleetperch demo" />
          <a href={DOCS} target="_blank" rel="noreferrer" className="mt-3 inline-block text-xs text-accent-fg hover:underline">
            Getting started guide
          </a>
        </Step>
      </div>
    </Card>
  );
}

function Step({ n, icon, title, children }: { n: number; icon: React.ReactNode; title: string; children: React.ReactNode }) {
  return (
    <div className="rounded-lg border border-line bg-sunken/40 p-3">
      <div className="mb-2 flex items-center gap-2 text-[13px] font-medium text-fg">
        <span className="grid size-5 place-items-center rounded-full bg-accent/15 text-[11px] font-semibold text-accent-fg">{n}</span>
        <span className="text-fg-3">{icon}</span>
        {title}
      </div>
      {children}
    </div>
  );
}

function Command({ text }: { text: string }) {
  return (
    <div className="mt-2 flex items-center gap-2 rounded-md border border-line bg-canvas px-2 py-1 font-mono text-xs text-fg">
      <span className="select-all flex-1">{text}</span>
      <CopyButton text={text} label={`Copy “${text}”`} />
    </div>
  );
}
