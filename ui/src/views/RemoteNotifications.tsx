import { useState, type FormEvent, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, Loader2, Send, Smartphone } from "lucide-react";
import { api } from "../api";
import type { RemoteChannel, RemoteNotificationChange, RemoteNotificationSettings } from "../types";
import { Button, Card, CardHeader, cx, Skeleton, Tag } from "../components/ui";

const KEY = ["remote-notifications"] as const;

const CHANNELS: { id: RemoteChannel; name: string; about: string; placeholder: string }[] = [
  { id: "ntfy", name: "ntfy", about: "Push to your phone with the free ntfy app. Use a long, hard-to-guess topic: on the public ntfy.sh server anyone who knows the topic can read it.", placeholder: "" },
  { id: "slack", name: "Slack", about: "Posts to a channel through a Slack incoming webhook.", placeholder: "https://hooks.slack.com/services/…" },
  { id: "discord", name: "Discord", about: "Posts to a channel through a Discord webhook. Never pings anyone.", placeholder: "https://discord.com/api/webhooks/…" },
  { id: "webhook", name: "Webhook", about: "POSTs JSON (title, message, severity, agent, rule, session_id, ts) to any URL, e.g. Home Assistant or your own script.", placeholder: "https://example.com/fleetperch" },
];

/** Settings → opt-in ntfy, webhook, Slack and Discord notifications. */
export function RemoteNotificationsCard() {
  const q = useQuery({ queryKey: KEY, queryFn: api.remoteNotifications });
  const qc = useQueryClient();
  const change = useMutation({
    mutationFn: api.setRemoteNotifications,
    onSuccess: (next) => qc.setQueryData(KEY, next),
  });
  const r = q.data;

  return (
    <Card id="set-remote" className="scroll-mt-4">
      <CardHeader icon={<Smartphone className="size-4" />} title="Phone & chat notifications" subtitle="Optional. Get the same alerts on your phone or in a chat when you're away from this computer." />
      <p className="mx-4 mb-3 flex gap-2 rounded-md bg-warn/10 px-3 py-2 text-xs text-warn-fg">
        <AlertTriangle className="mt-px size-3.5 shrink-0" />
        <span>
          These are the only FleetPerch features that send anything off this machine: each alert goes to the service you set up here. Secrets are masked and messages are shortened first. Unless you turn on details below, only the alert's title and the agent's name are sent.
        </span>
      </p>
      {q.isLoading && <Skeleton className="mx-4 mb-4 h-24" />}
      {q.isError && <p className="px-4 pb-3 text-xs text-crit-fg">Couldn't load these settings from the FleetPerch daemon.</p>}
      {r && (
        <>
          {r.disabled_by_flag && (
            <p className="mx-4 mb-2 rounded-md bg-warn/10 px-3 py-2 text-xs text-warn-fg">
              FleetPerch was started with <code>--no-notify</code>, so nothing is sent until it is restarted without it. Your choices below are still saved.
            </p>
          )}
          <div className="divide-y divide-line border-t border-line">
            {CHANNELS.map((c) => (
              <ChannelRow key={c.id} channel={c} r={r} blocked={r.disabled_by_flag} />
            ))}
            <Toggle
              title="Include details"
              meta="Also send what the alert is about (the command, file or question), with secrets masked and cut to 300 characters. Off: just the title, e.g. “Claude Code: Waiting for your approval”."
              checked={r.details}
              busy={change.isPending}
              onChange={(v) => change.mutate({ details: v })}
            />
            <Toggle
              title="Also when an agent finishes its turn"
              meta="Approvals, questions, risky commands, secret files and the /compact reminder are always sent to the channels that are on. At most one message per session every 15 seconds."
              checked={r.on_finish}
              busy={change.isPending}
              onChange={(v) => change.mutate({ on_finish: v })}
            />
          </div>
          {change.isError && <p className="px-4 py-2 text-xs text-crit-fg">{change.error.message}</p>}
        </>
      )}
    </Card>
  );
}

function ChannelRow({ channel, r, blocked }: { channel: (typeof CHANNELS)[number]; r: RemoteNotificationSettings; blocked: boolean }) {
  const qc = useQueryClient();
  const [open, setOpen] = useState(false);
  const [url, setUrl] = useState("");
  const [server, setServer] = useState(r.ntfy.server);
  const [topic, setTopic] = useState("");
  const [token, setToken] = useState("");
  const save = useMutation({
    mutationFn: (c: RemoteNotificationChange) => api.setRemoteNotifications({ channel: channel.id, ...c }),
    onSuccess: (next) => {
      qc.setQueryData(KEY, next);
      setUrl("");
      setTopic("");
      setToken("");
    },
  });
  const test = useMutation({ mutationFn: () => api.testRemoteNotification(channel.id) });

  const state = channel.id === "ntfy" ? r.ntfy : r[channel.id];
  const isNtfy = channel.id === "ntfy";

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const c: RemoteNotificationChange = isNtfy ? { server: server.trim() } : {};
    if (isNtfy && topic.trim()) c.topic = topic.trim();
    if (isNtfy && token.trim()) c.token = token.trim();
    if (!isNtfy && url.trim()) c.url = url.trim();
    save.mutate(c);
  };
  const remove = () => save.mutate(isNtfy ? { topic: "", token: "" } : { url: "" });

  return (
    <div className="px-4 py-3">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="flex items-center gap-2 text-[13px] font-medium text-fg">
            {channel.name}
            {!state.configured && <Tag>Not set up</Tag>}
          </p>
          <p className="mt-0.5 text-xs text-fg-3">{channel.about}</p>
        </div>
        <Button variant="outline" size="xs" onClick={() => setOpen((v) => !v)} aria-expanded={open}>
          {state.configured ? "Change" : "Set up"}
        </Button>
        <Button variant="outline" size="xs" disabled={!state.configured || blocked || test.isPending} onClick={() => test.mutate()} title="Send a test message to this channel now">
          {test.isPending ? <Loader2 className="size-3 animate-spin" /> : <Send className="size-3" />} Send test
        </Button>
        <Switch checked={state.enabled} label={`${channel.name} notifications`} busy={save.isPending || !state.configured} onChange={(v) => save.mutate({ enabled: v })} />
      </div>
      {test.isSuccess && <p className="mt-1.5 text-xs text-good-fg">Test sent to {channel.name}.</p>}
      {test.isError && <p className="mt-1.5 text-xs text-crit-fg">{test.error.message}</p>}
      {save.isError && <p className="mt-1.5 text-xs text-crit-fg">{save.error.message}</p>}
      {open && (
        <form onSubmit={submit} className="mt-3 space-y-2 rounded-md border border-line bg-sunken/50 p-3">
          {isNtfy ? (
            <>
              <Field label="Server">
                <input value={server} onChange={(e) => setServer(e.target.value)} placeholder="https://ntfy.sh" className={inputCls} autoComplete="off" spellCheck={false} />
              </Field>
              <Field label="Topic" hint={r.ntfy.topic ? `Saved: ${r.ntfy.topic}. Leave empty to keep it.` : undefined}>
                <input type="password" value={topic} onChange={(e) => setTopic(e.target.value)} placeholder={r.ntfy.topic ?? "a-long-random-topic"} className={inputCls} autoComplete="off" spellCheck={false} />
              </Field>
              <Field label="Access token (optional)" hint={r.ntfy.token ? `Saved: ${r.ntfy.token}. Leave empty to keep it.` : "Only for protected topics or your own server."}>
                <input type="password" value={token} onChange={(e) => setToken(e.target.value)} placeholder={r.ntfy.token ?? "tk_…"} className={inputCls} autoComplete="off" spellCheck={false} />
              </Field>
            </>
          ) : (
            <Field label="Webhook URL" hint={state.configured && "url" in state && state.url ? `Saved: ${state.url}. Leave empty to keep it.` : "It's a password: anyone with it can post as this webhook."}>
              <input type="password" value={url} onChange={(e) => setUrl(e.target.value)} placeholder={channel.placeholder} className={inputCls} autoComplete="off" spellCheck={false} />
            </Field>
          )}
          <p className="text-[11px] text-fg-3">Saved in FleetPerch's data folder, readable only by you. It's never shown in full again.</p>
          <div className="flex items-center gap-2">
            <Button variant="primary" size="xs" type="submit" disabled={save.isPending}>
              {save.isPending && <Loader2 className="size-3 animate-spin" />} Save
            </Button>
            {state.configured && (
              <Button variant="ghost" size="xs" disabled={save.isPending} onClick={remove}>
                Remove
              </Button>
            )}
          </div>
        </form>
      )}
    </div>
  );
}

const inputCls = "h-7 w-full rounded-md border border-line bg-sunken px-2 font-mono text-xs text-fg placeholder:text-fg-3 focus:border-accent/60 focus:outline-none";

function Field({ label, hint, children }: { label: string; hint?: ReactNode; children: ReactNode }) {
  return (
    <label className="block">
      <span className="mb-1 block text-xs font-medium text-fg-2">{label}</span>
      {children}
      {hint && <span className="mt-1 block text-[11px] text-fg-3">{hint}</span>}
    </label>
  );
}

function Toggle({ title, meta, checked, onChange, busy }: { title: string; meta: string; checked: boolean; onChange: (v: boolean) => void; busy?: boolean }) {
  return (
    <div className="flex items-center gap-3 px-4 py-3">
      <div className="min-w-0 flex-1">
        <p className="text-[13px] font-medium text-fg">{title}</p>
        <p className="mt-0.5 text-xs text-fg-3">{meta}</p>
      </div>
      <Switch checked={checked} onChange={onChange} label={title} busy={busy} />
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
