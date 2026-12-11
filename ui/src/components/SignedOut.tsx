/** Full-page notice shown when the daemon refuses this browser's credentials (no cookie yet,
 * or the data directory was reset). Plain text only. */
export function SignedOut() {
  return (
    <main className="flex h-full items-center justify-center bg-canvas p-6 text-fg">
      <div className="max-w-lg rounded-xl border border-line bg-panel p-8 shadow-sm">
        <div className="mb-4 flex items-center gap-2.5">
          <img src="/favicon.svg" alt="" className="size-7 rounded-lg ring-1 ring-line" />
          <h1 className="text-lg font-semibold tracking-tight">Open FleetPerch with <code className="font-mono">fleetperch open</code></h1>
        </div>
        <p className="text-sm leading-relaxed text-fg-2">
          This browser is not signed in to the dashboard. In a terminal on this computer, run:
        </p>
        <pre className="my-4 rounded-lg border border-line bg-sunken px-4 py-3 font-mono text-sm text-fg">fleetperch open</pre>
        <p className="text-sm leading-relaxed text-fg-2">
          It opens the dashboard signed in. After that, this address works from a bookmark. Only programs and people that can read your
          FleetPerch data folder can sign in, so other users and containers on this machine cannot read your agents&apos; activity.
        </p>
      </div>
    </main>
  );
}
