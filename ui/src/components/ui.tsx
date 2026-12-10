import { useState, type ReactNode } from "react";
import { AlertCircle, AlertTriangle, Check, Copy, Info, OctagonAlert } from "lucide-react";
import type { Severity } from "../types";
import { agentInfo, compact, SEVERITY_STYLE, STATUS_STYLE, type DisplayStatus } from "../format";

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(" ");

export function Card({ className, children, as: As = "section", ...rest }: { className?: string; children: ReactNode; as?: "section" | "div" | "article" } & React.HTMLAttributes<HTMLElement>) {
  return (
    <As className={cx("rounded-xl border border-line bg-panel shadow-[0_1px_2px_rgb(0_0_0/0.12)]", className)} {...rest}>
      {children}
    </As>
  );
}

export function CardHeader({ title, subtitle, icon, actions, className }: { title: ReactNode; subtitle?: ReactNode; icon?: ReactNode; actions?: ReactNode; className?: string }) {
  return (
    <header className={cx("flex items-start gap-3 px-4 pt-3.5 pb-2", className)}>
      {icon && <span className="mt-0.5 text-fg-3">{icon}</span>}
      <div className="min-w-0 flex-1">
        <h2 className="text-[13px] font-semibold text-fg">{title}</h2>
        {subtitle && <p className="text-xs text-fg-3 mt-0.5">{subtitle}</p>}
      </div>
      {actions && <div className="flex items-center gap-1.5 shrink-0">{actions}</div>}
    </header>
  );
}

export function AgentMark({ agent, size = "sm" }: { agent: string; size?: "xs" | "sm" | "md" }) {
  const a = agentInfo(agent);
  const s = size === "xs" ? "size-4 text-[8px] rounded" : size === "md" ? "size-8 text-[11px] rounded-lg" : "size-5 text-[9px] rounded-md";
  return (
    <span className={cx("grid place-items-center font-bold text-white shrink-0 tracking-tight", s)} style={{ background: a.color }} title={a.name} aria-label={a.name}>
      {a.short}
    </span>
  );
}

export function AgentDot({ agent, className }: { agent: string; className?: string }) {
  return <span className={cx("inline-block size-2 rounded-full shrink-0", className)} style={{ background: agentInfo(agent).color }} />;
}

export function StatusDot({ status, className }: { status: DisplayStatus; className?: string }) {
  const st = STATUS_STYLE[status];
  return (
    <span className={cx("relative inline-flex size-2 shrink-0", className)}>
      {st.pulse && <span className={cx("absolute inset-0 rounded-full animate-ping opacity-60", st.dot)} />}
      <span className={cx("relative size-2 rounded-full", st.dot)} />
    </span>
  );
}

export function StatusPill({ status }: { status: DisplayStatus }) {
  const st = STATUS_STYLE[status];
  return (
    <span className={cx("inline-flex items-center gap-1.5 rounded-full border border-line bg-sunken px-2 py-0.5 text-[11px] font-medium", st.text)}>
      <StatusDot status={status} />
      {st.label}
    </span>
  );
}

const SEV_ICON: Record<Severity, typeof Info> = { critical: OctagonAlert, high: AlertTriangle, warn: AlertCircle, info: Info, none: Info };

export function SeverityIcon({ severity, className = "size-4" }: { severity: Severity; className?: string }) {
  const I = SEV_ICON[severity];
  return <I className={cx(className, SEVERITY_STYLE[severity].text, "shrink-0")} aria-hidden />;
}

export function SeverityBadge({ severity }: { severity: Severity }) {
  if (severity === "none") return null;
  const s = SEVERITY_STYLE[severity];
  return (
    <span className={cx("inline-flex items-center gap-1 rounded-md border px-1.5 py-px text-[10px] font-semibold uppercase tracking-wide", s.soft, s.text)}>
      <SeverityIcon severity={severity} className="size-3" />
      {s.label}
    </span>
  );
}

export function Tag({ children, tone = "muted", className, title }: { children: ReactNode; tone?: "muted" | "good" | "warn" | "crit" | "accent"; className?: string; title?: string }) {
  const t = {
    muted: "border-line bg-sunken text-fg-2",
    good: "border-good/30 bg-good/10 text-good-fg",
    warn: "border-warn/30 bg-warn/10 text-warn-fg",
    crit: "border-crit/35 bg-crit/10 text-crit-fg",
    accent: "border-accent/30 bg-accent/10 text-accent-fg",
  }[tone];
  return (
    <span title={title} className={cx("inline-flex items-center gap-1 rounded-md border px-1.5 py-px text-[11px] font-medium tabular-nums whitespace-nowrap", t, className)}>
      {children}
    </span>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="inline-grid min-w-[1.25rem] place-items-center rounded border border-line-strong bg-sunken px-1 font-sans text-[10px] font-medium text-fg-2">{children}</kbd>;
}

export function Button({ children, onClick, variant = "ghost", size = "sm", className, title, disabled, ...rest }: { children: ReactNode; onClick?: () => void; variant?: "ghost" | "outline" | "primary"; size?: "xs" | "sm"; className?: string; title?: string; disabled?: boolean } & Omit<React.ButtonHTMLAttributes<HTMLButtonElement>, "onClick">) {
  const v = {
    ghost: "text-fg-2 hover:text-fg hover:bg-hover",
    outline: "border border-line-strong text-fg-2 hover:text-fg hover:bg-hover",
    primary: "bg-accent text-white hover:brightness-110",
  }[variant];
  const s = size === "xs" ? "h-6 px-1.5 text-[11px] gap-1" : "h-7 px-2.5 text-xs gap-1.5";
  return (
    <button type="button" onClick={onClick} title={title} disabled={disabled} className={cx("inline-flex items-center rounded-md font-medium transition-colors focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-40", v, s, className)} {...rest}>
      {children}
    </button>
  );
}

export function Segmented<T extends string | number>({ value, options, onChange, label }: { value: T; options: { value: T; label: ReactNode; count?: number }[]; onChange: (v: T) => void; label: string }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex rounded-lg border border-line bg-sunken p-0.5">
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          role="radio"
          aria-checked={value === o.value}
          onClick={() => onChange(o.value)}
          className={cx(
            "h-6 rounded-md px-2.5 text-[11px] font-medium transition-colors inline-flex items-center gap-1.5 focus-visible:outline-2 focus-visible:outline-accent",
            value === o.value ? "bg-raised text-fg shadow-sm ring-1 ring-line" : "text-fg-3 hover:text-fg-2",
          )}
        >
          {o.label}
          {o.count != null && <span className="tabular-nums text-fg-3">{o.count}</span>}
        </button>
      ))}
    </div>
  );
}

export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [done, setDone] = useState(false);
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={(e) => {
        e.stopPropagation();
        void navigator.clipboard?.writeText(text).then(() => {
          setDone(true);
          setTimeout(() => setDone(false), 1200);
        });
      }}
      className="rounded p-1 text-fg-3 hover:text-fg hover:bg-hover focus-visible:outline-2 focus-visible:outline-accent"
    >
      {done ? <Check className="size-3.5 text-good-fg" /> : <Copy className="size-3.5" />}
    </button>
  );
}

export function Empty({ icon, title, children, className }: { icon?: ReactNode; title: ReactNode; children?: ReactNode; className?: string }) {
  return (
    <div className={cx("flex flex-col items-center justify-center text-center px-6 py-10", className)}>
      {icon && <div className="mb-3 grid size-10 place-items-center rounded-xl border border-line bg-sunken text-fg-3">{icon}</div>}
      <p className="text-sm font-medium text-fg">{title}</p>
      {children && <div className="mt-1 max-w-sm text-xs text-fg-3 leading-relaxed">{children}</div>}
    </div>
  );
}

export function Skeleton({ className }: { className?: string }) {
  return <div className={cx("animate-pulse rounded-md bg-hover", className)} />;
}

/**
 * Current context size. Shown as a plain count: context windows differ per model and plan
 * (200K, 1M, …) and the logs don't say which applies, so a percentage would be a guess.
 */
export function ContextRing({ used, size = 34 }: { used: number; model?: string | null; size?: number }) {
  if (used <= 0) return null;
  return (
    <span
      className="inline-flex shrink-0 flex-col items-center justify-center rounded-lg border border-line bg-sunken px-1.5 leading-none"
      style={{ minHeight: size }}
      title={`Current context: ${used.toLocaleString()} tokens`}
    >
      <span className="text-[11px] font-semibold tabular-nums text-fg">{compact(used)}</span>
      <span className="mt-0.5 text-[8px] uppercase tracking-wider text-fg-3">context</span>
    </span>
  );
}

/** Stat tile: label · value · optional delta and trend. */
export function Stat({ label, value, hint, icon, tone, trend, onClick }: { label: string; value: ReactNode; hint?: ReactNode; icon?: ReactNode; tone?: "warn" | "crit" | "good"; trend?: ReactNode; onClick?: () => void }) {
  const toneRing = tone === "crit" ? "ring-1 ring-crit/40" : tone === "warn" ? "ring-1 ring-warn/35" : "";
  const Inner = (
    <>
      <div className="flex items-center gap-2 text-xs text-fg-3">
        {icon}
        <span>{label}</span>
      </div>
      <div className="mt-2 flex items-end justify-between gap-2">
        <div className="min-w-0">
          <div className="text-2xl font-semibold tracking-tight text-fg leading-none">{value}</div>
          {hint && <div className="mt-1.5 text-[11px] text-fg-3 truncate">{hint}</div>}
        </div>
        {trend && <div className="shrink-0">{trend}</div>}
      </div>
    </>
  );
  const cls = cx("rounded-xl border border-line bg-panel px-4 py-3.5 text-left min-w-0", toneRing, onClick && "hover:border-line-strong transition-colors focus-visible:outline-2 focus-visible:outline-accent");
  return onClick ? (
    <button type="button" onClick={onClick} className={cls}>
      {Inner}
    </button>
  ) : (
    <div className={cls}>{Inner}</div>
  );
}
