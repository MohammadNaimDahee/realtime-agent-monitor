import { useSyncExternalStore } from "react";

/**
 * Whether the daemon refused our credentials. The dashboard is authorized by an HttpOnly cookie
 * that `fleetperch open` sets; without it every API call and the live feed answer 401. Once that
 * happens, the whole app is replaced by a page saying how to sign in.
 */
let signedOut = false;
const listeners = new Set<() => void>();

export function markSignedOut(): void {
  if (signedOut) return;
  signedOut = true;
  listeners.forEach((l) => l());
}

export function useSignedOut(): boolean {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => signedOut,
  );
}

/** Asked when the live feed closes: browsers hide the WebSocket handshake's status. */
export async function checkSignedIn(): Promise<void> {
  try {
    const res = await fetch("/api/auth/check", { credentials: "same-origin" });
    if (res.status === 401) markSignedOut();
  } catch {
    // Daemon unreachable: that is "offline", not "signed out".
  }
}
