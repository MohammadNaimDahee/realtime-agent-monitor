// FleetPerch plugin for OpenCode. Managed by `fleetperch init`; `fleetperch uninstall` removes it.
// Forwards OpenCode's session events to the FleetPerch monitor on 127.0.0.1 so it can show what
// OpenCode is doing and when it needs you. Does nothing when FleetPerch is not running.
// Source: https://github.com/MohammadNaimDahee/realtime-agent-monitor/tree/main/integrations/opencode-plugin

import { Filter, PLUGIN_ID, createForwarder } from "./forwarder.js";

export default {
  id: PLUGIN_ID,
  setup(ctx) {
    const filter = new Filter();
    const forwarder = createForwarder();
    const controller = new AbortController();
    // OpenCode's event stream is volatile (it fails when a consumer falls behind and misses
    // events while disconnected): subscribe again, with backoff, until the plugin unloads.
    void (async () => {
      for (let delay = 500; !controller.signal.aborted; delay = Math.min(delay * 2, 30_000)) {
        try {
          for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
            delay = 500;
            const envelope = filter.accept(event);
            if (envelope) forwarder.push(envelope);
          }
        } catch {
          // Stream closed or unavailable: stay silent, never break OpenCode.
        }
        if (controller.signal.aborted) break;
        await new Promise((resolve) => setTimeout(resolve, delay));
      }
    })();
    return () => controller.abort();
  },
};
