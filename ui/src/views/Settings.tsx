import { useMemo, useState, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Bell, BellOff, Bot, Hand, CheckCircle2, ChevronRight, Cpu, FolderOpen, FolderX, Loader2, Plus, Search as SearchIcon, ShieldCheck, Trash2 } from "lucide-react";
import { api } from "../api";
import type { AgentSettings, ProjectOption, ScopeKind, Settings as SettingsData } from "../types";
import { agentInfo, basename, compact, relTime, sessionTitle, sortAgents } from "../format";
import { useNow } from "../hooks";
import { RemoteNotificationsCard } from "./RemoteNotifications";
import { AgentDot, AgentMark, Button, Card, CardHeader, cx, Empty, Skeleton, Tag } from "../components/ui";

export function Settings() {
  const settings = useQuery({ queryKey: ["settings"], queryFn: api.settings });
  const d = settings.data;

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-3xl space-y-4 px-6 py-6">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-fg">Settings</h1>
          <p className="mt-0.5 text-sm text-fg-3">Choose exactly what FleetPerch monitors on this machine: agents, their subagents, projects, models and individual sessions.</p>
        </div>

        <nav aria-label="Sections" className="flex flex-wrap gap-1.5 text-xs">
          {[
            ["agents", "Agents & subagents"],
            ["projects", "Projects"],
            ["models", "Models"],
            ["muted", "Muted sessions"],
            ["notifications", "Notifications"],
            ["remote", "Phone & chat"],
            ["approvals", "Approvals"],
            ["privacy", "Privacy"],
          ].map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => document.getElementById(`set-${id}`)?.scrollIntoView({ behavior: "smooth", block: "start" })}
              className="rounded-full border border-line px-2.5 py-1 text-fg-2 hover:bg-hover hover:text-fg"
            >
              {label}
            </button>
          ))}
        </nav>

        {settings.isLoading && <Skeleton className="h-64" />}
        {settings.isError && <p className="text-sm text-crit-fg">Couldn't load settings from the FleetPerch daemon.</p>}
        {d && (
          <>
            <AgentsCard d={d} />
            <ProjectsCard d={d} />
            <ModelsCard d={d} />
            <MutedCard d={d} />
            <NotificationsCard d={d} />
            <RemoteNotificationsCard />
            <ApprovalsCard d={d} />
          </>
        )}

        <Card id="set-privacy" className="scroll-mt-4">
          <CardHeader icon={<ShieldCheck className="size-4" />} title="Privacy" />
          <ul className="space-y-1.5 px-4 pb-4 text-xs text-fg-2">
            <Check>Everything stays on this machine unless you set up phone & chat notifications. The dashboard is served on 127.0.0.1 only.</Check>
            <Check>API keys, tokens and other secrets are masked before anything is stored.</Check>
            <Check>Anything you switch off here is dropped before it is stored.</Check>
            <Check>No telemetry. FleetPerch never phones home.</Check>
          </ul>
        </Card>

        {d && (
          <p className="text-center text-[11px] text-fg-3">
            FleetPerch {d.version} · port {d.port}
          </p>
        )}
      </div>
    </div>
  );
}

function Check({ children }: { children: ReactNode }) {
  return (
    <li className="flex gap-2">
      <CheckCircle2 className="mt-px size-3.5 shrink-0 text-good-fg" /> {children}
    </li>
  );
}

// ---------- shared row ----------

function useScope() {
  const qc = useQueryClient();
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ["settings"] });
    void qc.invalidateQueries({ queryKey: ["agents"] });
    void qc.invalidateQueries({ queryKey: ["project-settings"] });
  };
  const toggle = useMutation({ mutationFn: (v: { kind: ScopeKind; value: string; on: boolean; project?: string }) => api.setScope(v.kind, v.value, v.on, v.project), onSettled: refresh });
  const purge = useMutation({ mutationFn: (v: { kind: ScopeKind; value: string; project?: string }) => api.purge(v.kind, v.value, v.project), onSuccess: () => void qc.invalidateQueries() });
  return { toggle, purge };
}

/** One switchable item with an optional "Remove data" action behind an in-page confirmation. */
function ScopeRow({
  kind,
  value,
  icon,
  title,
  badges,
  meta,
  monitored,
  lockedReason,
  purgeWhat,
  indent,
  dim,
  toggleLabel,
  project,
  offLabel,
}: {
  kind: ScopeKind;
  value: string;
  icon: ReactNode;
  title: string;
  badges?: ReactNode;
  meta?: ReactNode;
  monitored: boolean;
  /** When set, the switch is disabled and this explains why (e.g. a parent folder is excluded). */
  lockedReason?: string;
  /** e.g. "12 sessions and 3,402 events"; omit when nothing is recorded. */
  purgeWhat?: string;
  indent?: boolean;
  dim?: boolean;
  toggleLabel: string;
  /** Apply the switch and "Remove data" inside this project folder only. */
  project?: string;
  /** Tag shown when it is off (default "Not monitored"). */
  offLabel?: string;
}) {
  const { toggle, purge } = useScope();
  const [confirm, setConfirm] = useState(false);
  const pending = toggle.isPending;
  const on = pending ? !!toggle.variables?.on : monitored;
  return (
    <div className={cx("py-3 pr-4", indent ? "pl-14" : "pl-4", dim && "opacity-50")}>
      <div className="flex items-start gap-3">
        <span className="mt-0.5 shrink-0">{icon}</span>
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="min-w-0 break-all text-[13px] font-medium text-fg">{title}</span>
            {badges}
            {!on && <Tag tone="warn">{offLabel ?? (kind === "session" ? "Muted" : "Not monitored")}</Tag>}
          </div>
          {meta && <div className="mt-0.5 text-[11px] text-fg-3">{meta}</div>}
          {lockedReason && <div className="mt-0.5 text-[11px] text-fg-3">{lockedReason}</div>}
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {purgeWhat && !confirm && (
            <Button size="xs" onClick={() => setConfirm(true)} title="Permanently delete what was recorded">
              <Trash2 className="size-3.5" /> Remove data
            </Button>
          )}
          <Switch checked={on} label={toggleLabel} busy={pending || !!lockedReason} onChange={(v) => toggle.mutate({ kind, value, on: v, project })} />
        </div>
      </div>
      {toggle.isError && <p className="mt-2 text-[11px] text-crit-fg">Couldn't save. Reload the dashboard and try again.</p>}
      {confirm && purgeWhat && (
        <div role="alertdialog" aria-label="Confirm removal" className="animate-in mt-3 rounded-lg border border-crit/35 bg-crit/10 p-3">
          <div className="flex gap-2.5">
            <AlertTriangle className="mt-0.5 size-4 shrink-0 text-crit-fg" />
            <div className="text-xs text-fg-2">
              <p className="font-medium text-fg">
                Permanently delete {purgeWhat} recorded for {title}
                {project ? ` in ${basename(project)}` : ""}?
              </p>
              <p className="mt-1">This also removes them from search and the inbox. It can't be undone. The agents' own log files are not touched.</p>
            </div>
          </div>
          <div className="mt-3 flex justify-end gap-2">
            <Button variant="outline" onClick={() => setConfirm(false)} disabled={purge.isPending}>
              Cancel
            </Button>
            <button
              type="button"
              onClick={() => purge.mutate({ kind, value, project }, { onSuccess: () => setConfirm(false) })}
              disabled={purge.isPending}
              className="inline-flex h-7 items-center gap-1.5 rounded-md bg-crit px-2.5 text-xs font-medium text-white hover:brightness-110 disabled:opacity-50"
            >
              {purge.isPending ? <Loader2 className="size-3.5 animate-spin" /> : <Trash2 className="size-3.5" />}
              Delete permanently
            </button>
          </div>
          {purge.isError && <p className="mt-2 text-[11px] text-crit-fg">Couldn't delete. Try again.</p>}
        </div>
      )}
    </div>
  );
}

const counts = (sessions: number, events: number) =>
  sessions || events ? `${sessions ? `${sessions.toLocaleString()} session${sessions === 1 ? "" : "s"} and ` : ""}${events.toLocaleString()} event${events === 1 ? "" : "s"}` : undefined;

// ---------- agents ----------

function AgentsCard({ d }: { d: SettingsData }) {
  const agents = sortAgents(d.agents.map((a) => a.id)).map((id) => d.agents.find((a) => a.id === id)!);
  const on = agents.filter((a) => a.enabled).length;
  return (
    <Card id="set-agents" className="scroll-mt-4">
      <CardHeader title="Agents & subagents" subtitle={`${on} of ${agents.length} agents monitored. Changes apply immediately.`} />
      <div className="divide-y divide-line border-t border-line">
        {agents.map((a) => (
          <AgentBlock key={a.id} a={a} />
        ))}
      </div>
      <p className="border-t border-line px-4 py-3 text-[11px] leading-relaxed text-fg-3">
        An agent that is off is not read at all and its hooks are ignored. A subagent that is off is skipped while the rest of the session is still
        monitored. Recorded data stays until you remove it. Turning an agent back on catches up on its logs from the last {d.import_days} days.
      </p>
    </Card>
  );
}

function AgentBlock({ a }: { a: AgentSettings }) {
  const subs = [...a.subagents].sort((x, y) => y.events - x.events || x.name.localeCompare(y.name));
  return (
    <div>
      <ScopeRow
        kind="agent"
        value={a.id}
        icon={<AgentMark agent={a.id} size="md" />}
        title={a.name}
        toggleLabel={`Monitor ${a.name}`}
        badges={a.detected ? <Tag tone="good">Installed</Tag> : <Tag>Not found on this machine</Tag>}
        meta={
          <>
            {a.log_roots.map((r) => (
              <span key={r} className="mr-3 inline-flex items-center gap-1 font-mono">
                <FolderOpen className="size-3" />
                {r}
              </span>
            ))}
            <span className="tabular-nums">{a.sessions ? `${a.sessions.toLocaleString()} sessions · ${compact(a.events)} events` : "Nothing recorded yet"}</span>
          </>
        }
        monitored={a.enabled}
        purgeWhat={counts(a.sessions, a.events)}
      />
      {subs.length > 0 && (
        <div className="pb-1">
          <div className="pb-1 pl-14 text-[10px] font-semibold uppercase tracking-wider text-fg-3">Subagents</div>
          {subs.map((s) => (
            <ScopeRow
              key={s.name}
              kind="subagent"
              value={`${a.id}/${s.name}`}
              indent
              dim={!a.enabled}
              icon={<Bot className="size-4 text-fg-3" />}
              title={s.name}
              toggleLabel={`Monitor the ${s.name} subagent of ${a.name}`}
              badges={s.defined ? <Tag title="Defined in your agents folder">yours</Tag> : null}
              meta={s.events ? `${compact(s.events)} events recorded` : "Not used yet"}
              monitored={s.monitored}
              lockedReason={a.enabled ? undefined : `${a.name} is off`}
              purgeWhat={s.events ? counts(0, s.events) : undefined}
            />
          ))}
        </div>
      )}
      {subs.length === 0 && a.detected && <p className="pb-3 pl-14 text-[11px] text-fg-3">No subagents seen yet. They appear here once {a.name} runs one.</p>}
    </div>
  );
}

// ---------- projects ----------

function ProjectsCard({ d }: { d: SettingsData }) {
  const now = useNow(60_000);
  const [q, setQ] = useState("");
  const [folder, setFolder] = useState("");
  const [showAll, setShowAll] = useState(false);
  const { toggle } = useScope();
  const list = useMemo(() => {
    const n = q.trim().toLowerCase();
    return d.projects.filter((p) => !n || p.path.toLowerCase().includes(n));
  }, [d.projects, q]);
  const off = d.projects.filter((p) => !p.monitored).length;
  const shown = showAll || q ? list : list.slice(0, 12);
  const validFolder = (v: string) => v.startsWith("/") || /^[A-Za-z]:[\\/]/.test(v);

  return (
    <Card id="set-projects" className="scroll-mt-4">
      <CardHeader
        icon={<FolderOpen className="size-4" />}
        title="Projects"
        subtitle={`Folders your agents worked in. ${off ? `${off} not monitored. ` : ""}Excluding a folder also excludes everything inside it.`}
      />
      <div className="flex flex-wrap items-center gap-2 border-t border-line px-4 py-2.5">
        <label className="relative min-w-[12rem] flex-1">
          <span className="sr-only">Filter projects</span>
          <SearchIcon className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-fg-3" />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder="Filter projects…" className="h-7 w-full rounded-md border border-line bg-sunken pl-8 pr-2 text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none" />
        </label>
        <form
          className="flex items-center gap-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            const v = folder.trim();
            if (validFolder(v)) toggle.mutate({ kind: "project", value: v, on: false }, { onSuccess: () => setFolder("") });
          }}
        >
          <input
            value={folder}
            onChange={(e) => setFolder(e.target.value)}
            placeholder="/full/path/to/folder"
            aria-label="Folder to exclude"
            className="h-7 w-56 rounded-md border border-line bg-sunken px-2 font-mono text-[11px] text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none"
          />
          <Button variant="outline" size="xs" type="submit" disabled={!validFolder(folder.trim())} title="Enter a full path, e.g. /Users/me/client-work">
            <Plus className="size-3" /> Exclude folder
          </Button>
        </form>
      </div>
      <div className="divide-y divide-line border-t border-line">
        {list.length === 0 && <Empty title={q ? "No matching projects" : "No projects yet"} className="py-8" />}
        {shown.map((p) => (
          <ProjectRow key={p.path} p={p} now={now} />
        ))}
        {!showAll && !q && list.length > 12 && (
          <button type="button" onClick={() => setShowAll(true)} className="w-full px-4 py-2.5 text-left text-xs text-fg-3 hover:bg-hover hover:text-fg-2">
            Show all {list.length} projects
          </button>
        )}
      </div>
    </Card>
  );
}

function ProjectRow({ p, now }: { p: ProjectOption; now: number }) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <ScopeRow
        kind="project"
        value={p.path}
        icon={p.monitored ? <FolderOpen className="size-4 text-fg-3" /> : <FolderX className="size-4 text-warn-fg" />}
        title={basename(p.path) || p.path}
        toggleLabel={`Monitor project ${p.display}`}
        badges={
          <>
            {p.agents.filter(Boolean).map((a) => (
              <AgentDot key={a} agent={a} />
            ))}
            {p.rules > 0 && <Tag tone="warn">{p.rules} off here</Tag>}
          </>
        }
        meta={
          <>
            <span className="font-mono">{p.display}</span>
            {p.sessions > 0 && (
              <span className="ml-2 tabular-nums">
                · {p.sessions} session{p.sessions === 1 ? "" : "s"} · last active {relTime(p.last, now)}
              </span>
            )}
          </>
        }
        monitored={p.monitored}
        lockedReason={!p.monitored && !p.excluded_by_rule ? "Excluded because a parent folder is excluded." : undefined}
        purgeWhat={counts(p.sessions, p.events)}
      />
      {p.monitored && (
        <button
          type="button"
          onClick={() => setOpen((o) => !o)}
          aria-expanded={open}
          className="-mt-1.5 mb-2 ml-11 inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-fg-3 hover:bg-hover hover:text-fg-2"
        >
          <ChevronRight className={cx("size-3 transition-transform", open && "rotate-90")} />
          Agents & subagents in this project
        </button>
      )}
      {open && p.monitored && <ProjectAgents path={p.path} />}
    </div>
  );
}

function sourceTag(source: "project" | "user" | "seen") {
  if (source === "project")
    return (
      <Tag tone="accent" title="Defined in this project's .claude/agents folder">
        this project
      </Tag>
    );
  if (source === "user") return <Tag title="Defined in your own agents folder">yours</Tag>;
  return null;
}

/** Per-project switches: an agent or subagent can be off in this project only. */
function ProjectAgents({ path }: { path: string }) {
  const q = useQuery({ queryKey: ["project-settings", path], queryFn: () => api.projectSettings(path) });
  if (q.isLoading)
    return (
      <div className="flex items-center gap-2 px-14 pb-3 text-xs text-fg-3">
        <Loader2 className="size-3.5 animate-spin" /> Loading…
      </div>
    );
  if (!q.data) return <p className="px-14 pb-3 text-xs text-crit-fg">Couldn't load this project's agents.</p>;
  const agents = sortAgents(q.data.agents.map((a) => a.id)).map((id) => q.data.agents.find((a) => a.id === id)!);
  return (
    <div className="mx-4 mb-3 rounded-lg border border-line bg-sunken/40">
      <p className="border-b border-line px-4 py-2 text-[11px] text-fg-3">
        Switch an agent or subagent off for <span className="font-mono">{basename(path)}</span> only. Something switched off everywhere stays off here.
      </p>
      <div className="divide-y divide-line">
        {agents.map((a) => {
          const subs = [...a.subagents].sort((x, y) => (x.source === "project" ? -1 : 0) - (y.source === "project" ? -1 : 0) || y.events - x.events || x.name.localeCompare(y.name));
          return (
            <div key={a.id}>
              <ScopeRow
                kind="agent"
                value={a.id}
                project={path}
                icon={<AgentMark agent={a.id} />}
                title={a.name}
                toggleLabel={`Monitor ${a.name} in ${basename(path)}`}
                meta={a.sessions ? `${a.sessions} session${a.sessions === 1 ? "" : "s"} here` : "No sessions here yet"}
                monitored={!a.off_here && a.global_on}
                offLabel={a.global_on ? "Off in this project" : "Off everywhere"}
                lockedReason={a.global_on ? undefined : `${a.name} is off for all projects`}
                purgeWhat={counts(a.sessions, a.events)}
              />
              {a.global_on && !a.off_here && subs.length > 0 && (
                <div className="pb-1">
                  {subs.map((sa) => (
                    <ScopeRow
                      key={sa.name}
                      kind="subagent"
                      value={`${a.id}/${sa.name}`}
                      project={path}
                      indent
                      icon={<Bot className="size-4 text-fg-3" />}
                      title={sa.name}
                      toggleLabel={`Monitor the ${sa.name} subagent in ${basename(path)}`}
                      badges={sourceTag(sa.source)}
                      meta={sa.events ? `${compact(sa.events)} events here` : "Not used here yet"}
                      monitored={!sa.off_here && sa.global_on}
                      offLabel={sa.global_on ? "Off in this project" : "Off everywhere"}
                      lockedReason={sa.global_on ? undefined : "Switched off for all projects (see Agents & subagents)"}
                      purgeWhat={sa.events ? counts(0, sa.events) : undefined}
                    />
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}

// ---------- models ----------

function ModelsCard({ d }: { d: SettingsData }) {
  return (
    <Card id="set-models" className="scroll-mt-4">
      <CardHeader icon={<Cpu className="size-4" />} title="Models" subtitle="Skip sessions that run on a given model. A brand-new session's first prompt can be recorded before its model is known." />
      <div className="divide-y divide-line border-t border-line">
        {d.models.length === 0 && <Empty title="No models seen yet" className="py-8" />}
        {d.models.map((m) => (
          <ScopeRow
            key={`${m.agent}|${m.model}`}
            kind="model"
            value={m.model}
            icon={<Cpu className="size-4 text-fg-3" />}
            title={m.model}
            toggleLabel={`Monitor model ${m.model}`}
            badges={
              m.agent ? (
                <span className="inline-flex items-center gap-1.5 text-[11px] text-fg-3">
                  <AgentDot agent={m.agent} />
                  {agentInfo(m.agent).name}
                </span>
              ) : null
            }
            meta={m.sessions ? `${m.sessions.toLocaleString()} session${m.sessions === 1 ? "" : "s"}` : "No sessions recorded"}
            monitored={m.monitored}
            purgeWhat={counts(m.sessions, m.events)}
          />
        ))}
      </div>
    </Card>
  );
}

// ---------- muted sessions ----------

function MutedCard({ d }: { d: SettingsData }) {
  const now = useNow(60_000);
  const byId = new Map(d.muted_sessions.map((s) => [s.id, s]));
  return (
    <Card id="set-muted" className="scroll-mt-4">
      <CardHeader icon={<BellOff className="size-4" />} title="Muted sessions" subtitle="Nothing new is recorded for a muted session. Mute a session from its page." />
      <div className="divide-y divide-line border-t border-line">
        {d.muted_ids.length === 0 && <p className="px-4 py-4 text-xs text-fg-3">No muted sessions.</p>}
        {d.muted_ids.map((id) => {
          const s = byId.get(id);
          return (
            <ScopeRow
              key={id}
              kind="session"
              value={id}
              icon={s ? <AgentMark agent={s.agent} /> : <BellOff className="size-4 text-fg-3" />}
              title={s ? sessionTitle(s) : id.slice(0, 8)}
              toggleLabel="Monitor this session again"
              meta={s ? `${basename(s.cwd) || "—"} · last active ${relTime(s.last_event_at, now)}` : "No longer recorded"}
              monitored={false}
              purgeWhat={s ? counts(1, s.event_count) : undefined}
            />
          );
        })}
      </div>
    </Card>
  );
}

// ---------- approvals ----------

function ApprovalsCard({ d }: { d: SettingsData }) {
  const qc = useQueryClient();
  const a = d.approvals;
  const change = useMutation({
    mutationFn: api.setApprovalPrefs,
    onSuccess: (next) => qc.setQueryData<SettingsData>(["settings"], (old) => (old ? { ...old, approvals: next } : old)),
  });
  const fmt = (s: number) => (s < 60 ? `${s} seconds` : s === 60 ? "1 minute" : `${s / 60} minutes`);
  return (
    <Card id="set-approvals" className="scroll-mt-4">
      <CardHeader icon={<Hand className="size-4" />} title="Approvals" subtitle="Answer Claude Code's permission prompts and questions here instead of in the terminal." />
      {!a.hook_installed && (
        <p className="mx-4 mb-2 rounded-md bg-warn/10 px-3 py-2 text-xs text-warn-fg">
          Needs Claude Code hooks that this version adds or changes. Run <code className="font-mono">fleetperch init</code> in a terminal: it shows the change and asks before writing it. Then start a new Claude Code session.
        </p>
      )}
      <div className="divide-y divide-line border-t border-line">
        <NotifyRow
          title="Answer prompts and questions from the dashboard"
          meta="When Claude Code asks for permission, the request shows in the Inbox and on the session with Allow and Deny. When it asks you a question, you can pick an option or answer in your own words. Nothing is ever allowed or answered automatically."
          checked={a.enabled}
          busy={change.isPending}
          onChange={(v) => change.mutate({ enabled: v })}
        />
        <div className={cx("flex items-center gap-3 px-4 py-3", !a.enabled && "opacity-50")}>
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-fg">Wait for an answer</p>
            <p className="mt-0.5 text-xs text-fg-3">After this, the prompt goes back to the terminal and Claude Code asks there as usual. If you're at the terminal, a short wait keeps it snappy.</p>
          </div>
          <select
            value={a.wait_secs}
            disabled={!a.enabled || change.isPending}
            onChange={(e) => change.mutate({ wait_secs: Number(e.target.value) })}
            aria-label="Wait for an answer"
            className="h-7 rounded-md border border-line bg-sunken px-2 text-xs text-fg focus:border-accent/60 focus:outline-none"
          >
            {a.wait_choices.map((s) => (
              <option key={s} value={s}>
                {fmt(s)}
              </option>
            ))}
          </select>
        </div>
      </div>
      <ul className="space-y-1.5 border-t border-line px-4 py-3 text-xs text-fg-2">
        <Check>If you don't answer in time, or FleetPerch isn't running, Claude Code asks in the terminal. While a prompt waits here, the terminal shows it only after the wait. Answering there clears it here.</Check>
        <Check>"Always allow" buttons add the rule Claude Code itself suggests, the same as choosing it in the terminal.</Check>
        <Check>Plan approval always stays in the terminal. Codex questions show in the Inbox with their options, but you answer them in Codex: it doesn't let other apps answer.</Check>
      </ul>
      {change.isError && <p className="px-4 pb-3 text-xs text-crit-fg">Couldn't save. Is the FleetPerch daemon running?</p>}
    </Card>
  );
}

// ---------- notifications ----------

function NotificationsCard({ d }: { d: SettingsData }) {
  const qc = useQueryClient();
  const n = d.notifications;
  const change = useMutation({
    mutationFn: api.setNotifications,
    onSuccess: (next) => qc.setQueryData<SettingsData>(["settings"], (old) => (old ? { ...old, notifications: next } : old)),
  });
  const test = useMutation({ mutationFn: api.testNotification });
  const blocked = n.disabled_by_flag || !n.supported;
  return (
    <Card id="set-notifications" className="scroll-mt-4">
      <CardHeader
        icon={<Bell className="size-4" />}
        title="Notifications"
        subtitle="Desktop notifications, so you don't have to keep the dashboard open."
        actions={
          <Button variant="outline" size="xs" disabled={blocked || !n.enabled || test.isPending} onClick={() => test.mutate()}>
            {test.isPending ? <Loader2 className="size-3 animate-spin" /> : <Bell className="size-3" />} Send a test
          </Button>
        }
      />
      {!n.supported && <p className="mx-4 mb-2 rounded-md bg-warn/10 px-3 py-2 text-xs text-warn-fg">Desktop notifications aren't available on this system yet. The Inbox still shows every alert.</p>}
      {n.supported && n.disabled_by_flag && (
        <p className="mx-4 mb-2 rounded-md bg-warn/10 px-3 py-2 text-xs text-warn-fg">
          FleetPerch was started with <code>--no-notify</code>, so nothing is shown until it is restarted without it. Your choices below are still saved.
        </p>
      )}
      {test.isSuccess && <p className="mx-4 mb-2 text-xs text-good-fg">Test sent. If nothing appeared, check your system's notification settings: allow Script Editor on macOS, allow Windows PowerShell and turn off Do not disturb on Windows, and turn off Do Not Disturb on Linux.</p>}
      {test.isError && <p className="mx-4 mb-2 text-xs text-crit-fg">Couldn't send a test notification.</p>}
      <div className="divide-y divide-line border-t border-line">
        <NotifyRow
          title="When an agent needs you"
          meta="Waiting for your approval or an answer, risky commands (force push, recursive delete, curl | sh …), secret-file access, and the /compact reminder. Warnings and info stay in the Inbox."
          checked={n.enabled}
          busy={change.isPending}
          onChange={(v) => change.mutate({ enabled: v })}
        />
        <div className="flex items-center gap-3 px-4 py-3">
          <div className="min-w-0 flex-1">
            <p className="text-[13px] font-medium text-fg">When a session's context gets large</p>
            <p className="mt-0.5 text-xs text-fg-3">Reminds you to run /compact. A long context makes the agent slower, pricier and more likely to lose track. Shown in the Inbox, and as a notification when notifications are on.</p>
          </div>
          <select
            value={n.context_alert}
            disabled={change.isPending}
            onChange={(e) => change.mutate({ context_alert: Number(e.target.value) })}
            aria-label="Remind me to compact at"
            className="h-7 rounded-md border border-line bg-sunken px-2 text-xs text-fg focus:border-accent/60 focus:outline-none"
          >
            {n.context_choices.map((t) => (
              <option key={t} value={t}>
                {t === 0 ? "Off" : `At ${t / 1000}K tokens`}
              </option>
            ))}
          </select>
        </div>
        <NotifyRow
          title="When an agent finishes its turn"
          meta="Useful when you step away while an agent works. At most one notification per session every 15 seconds."
          checked={n.enabled && n.on_finish}
          disabled={!n.enabled}
          busy={change.isPending}
          onChange={(v) => change.mutate({ on_finish: v })}
        />
      </div>
      {change.isError && <p className="px-4 py-2 text-xs text-crit-fg">Couldn't save. Is the FleetPerch daemon running?</p>}
    </Card>
  );
}

function NotifyRow({ title, meta, checked, onChange, busy, disabled }: { title: string; meta: string; checked: boolean; onChange: (v: boolean) => void; busy?: boolean; disabled?: boolean }) {
  return (
    <div className={cx("flex items-center gap-3 px-4 py-3", disabled && "opacity-50")}>
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-fg">{title}</p>
        <p className="mt-0.5 text-xs text-fg-3">{meta}</p>
      </div>
      <Switch checked={checked} onChange={onChange} label={title} busy={busy || disabled} />
    </div>
  );
}

function Switch({ checked, onChange, label, busy }: { checked: boolean; onChange: (v: boolean) => void; label: string; busy?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={busy}
      onClick={() => onChange(!checked)}
      className={cx(
        "relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:opacity-60",
        checked ? "bg-accent" : "bg-line-strong",
      )}
    >
      <span className={cx("inline-block size-4 rounded-full bg-white shadow transition-transform", checked ? "translate-x-[18px]" : "translate-x-0.5")} />
    </button>
  );
}
