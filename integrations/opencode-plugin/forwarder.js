// FleetPerch for OpenCode: decides which OpenCode bus events to forward, and sends them to the
// local FleetPerch daemon. No dependencies; runs in OpenCode's Bun runtime (and in Node for tests).
//
// Never breaks or slows OpenCode: nothing here throws to the caller, sending happens in the
// background one request at a time with a short timeout, the backlog is bounded, and when the
// daemon is not running events are dropped (with at most one connection attempt every 5 s).

import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";

// The product's names, on the JavaScript side.
export const PLUGIN_ID = "fleetperch";
const DATA_DIR = ".fleetperch";
const ENV_HOME = "FLEETPERCH_HOME";
const TOKEN_HEADER = "x-fleetperch-token";
const AGENT = "opencode";

export const SOURCE = "fleetperch-opencode-plugin";
export const ENVELOPE_VERSION = 1;

const MAX_STRING = 64 * 1024;
const MAX_METADATA = 8 * 1024;
/** Stays below the daemon's request body limit (2 MB). */
const MAX_BODY = 1536 * 1024;
const MAX_ARRAY = 500;
const MAX_DEPTH = 12;
const MAX_QUEUE = 1000;
const MAX_TRACKED = 4000;
const REQUEST_TIMEOUT_MS = 1500;
const DAEMON_CACHE_MS = 5000;

/** Bus events FleetPerch maps. Everything else (deltas, LSP, TUI, PTY, …) stays in OpenCode. */
const FORWARDED = new Set([
  "session.created",
  "session.updated",
  "session.deleted",
  "session.status",
  "session.idle",
  "session.error",
  "message.updated",
  "message.part.updated",
  "permission.asked", // OpenCode 2
  "permission.updated", // OpenCode 1.x
  "permission.replied",
  "question.asked",
  "question.replied",
  "question.rejected",
  "form.created",
  "form.replied",
  "form.cancelled",
]);

/** A Map that forgets its oldest entries, so a long OpenCode run never grows memory. */
function remember(map, key, value) {
  map.delete(key);
  map.set(key, value);
  if (map.size > MAX_TRACKED) map.delete(map.keys().next().value);
}

/** Copy of `value` with long strings, long arrays and deep nesting cut (the daemon caps anyway). */
export function clip(value, depth = 0) {
  if (typeof value === "string") {
    return value.length > MAX_STRING ? `${value.slice(0, MAX_STRING)}\n… [truncated]` : value;
  }
  if (value === null || typeof value !== "object") return value;
  if (depth >= MAX_DEPTH) return null;
  if (Array.isArray(value)) return value.slice(0, MAX_ARRAY).map((v) => clip(v, depth + 1));
  const out = {};
  for (const [k, v] of Object.entries(value)) out[k] = clip(v, depth + 1);
  return out;
}

/**
 * Drops bulky fields the daemon does not use: tool metadata holds whole diffs and file contents
 * (only the exit code is read), and permission metadata is kept only when small.
 */
export function slim(event) {
  const p = event.properties ?? event.data;
  const wrap = (props) => (event.properties ? { ...event, properties: props } : { ...event, data: props });
  const state = p?.part?.state;
  if (state && typeof state === "object" && "metadata" in state) {
    const exit = state.metadata?.exit;
    const metadata = exit === undefined ? {} : { exit };
    return wrap({ ...p, part: { ...p.part, state: { ...state, metadata } } });
  }
  if (p?.metadata && JSON.stringify(p.metadata).length > MAX_METADATA) {
    const { metadata: _dropped, ...rest } = p;
    return wrap(rest);
  }
  return event;
}

/**
 * Picks the events worth forwarding and adds what the daemon cannot know on its own: the role
 * and model of a part's message, and the last assistant message of a finished turn. Parts are
 * forwarded once per meaningful state (a text part when complete, a tool part when it starts
 * running and when it settles), not on every streaming update.
 */
export class Filter {
  constructor() {
    this.messages = new Map(); // messageID -> { role, model }
    this.lastAssistant = new Map(); // sessionID -> { id, parentID } of its newest assistant message
    this.lastUser = new Map(); // sessionID -> its newest user message ID
    this.seen = new Map(); // dedupe keys of forwarded states
  }

  once(key) {
    if (this.seen.has(key)) return false;
    remember(this.seen, key, true);
    return true;
  }

  /** Returns the envelope to send, or `null` to skip the event. Never throws. */
  accept(event, now = Date.now()) {
    try {
      return this.#accept(event, now);
    } catch {
      return null;
    }
  }

  #accept(event, now) {
    const type = event?.type;
    if (!FORWARDED.has(type)) return null;
    const p = event.properties ?? event.data ?? {};
    const extra = {};
    let sessionID = p.sessionID;

    switch (type) {
      case "message.updated": {
        const info = p.info ?? {};
        sessionID = info.sessionID ?? sessionID;
        const model = info.modelID ?? info.model?.modelID;
        if (info.id) remember(this.messages, info.id, { role: info.role, model });
        if (info.id && sessionID) {
          if (info.role === "assistant") {
            remember(this.lastAssistant, sessionID, { id: info.id, parentID: info.parentID });
          } else if (info.role === "user") {
            remember(this.lastUser, sessionID, info.id);
          }
        }
        if (!this.once(`m:${info.id}:${model ?? ""}`)) return null;
        Object.assign(extra, { role: info.role, model });
        break;
      }
      case "message.part.updated": {
        const part = p.part ?? {};
        sessionID = part.sessionID ?? sessionID;
        const msg = this.messages.get(part.messageID);
        Object.assign(extra, { role: msg?.role, model: msg?.model });
        const key = this.#partKey(part, msg);
        if (!key || !this.once(key)) return null;
        break;
      }
      case "session.created":
      case "session.updated": {
        const info = p.info ?? p;
        sessionID = info.id ?? sessionID;
        if (!this.once(`s:${sessionID}:${info.title ?? ""}:${info.directory ?? ""}`)) return null;
        break;
      }
      case "session.status": {
        if (!this.#changed(`st:${sessionID}`, p.status?.type)) return null;
        break;
      }
      case "session.idle": {
        // Lets the daemon key the turn's end by its last message, like a history import does,
        // but only when that message answers the latest prompt (not a previous turn's).
        const last = this.lastAssistant.get(sessionID);
        if (last && last.parentID === this.lastUser.get(sessionID)) {
          extra.last_message_id = last.id;
        }
        break;
      }
      case "form.created":
        sessionID = p.form?.sessionID ?? sessionID;
        break;
      default:
        break;
    }

    return {
      source: SOURCE,
      v: ENVELOPE_VERSION,
      ts: now,
      session_id: sessionID,
      ...Object.fromEntries(Object.entries(extra).filter(([, v]) => v !== undefined)),
      event: clip(slim(event)),
    };
  }

  #changed(key, value) {
    if (this.seen.get(key) === value) return false;
    remember(this.seen, key, value);
    return true;
  }

  /** The dedupe key of a part state worth forwarding, or `null`. */
  #partKey(part, msg) {
    const id = part.id;
    if (!id) return null;
    switch (part.type) {
      case "text": {
        if (part.synthetic || part.ignored) return null;
        const user = msg ? msg.role === "user" : part.time === undefined;
        if (user) return `p:${id}:user`;
        return part.time?.end ? `p:${id}:end` : null;
      }
      case "reasoning":
        return part.time?.end ? `p:${id}:end` : null;
      case "tool": {
        const status = part.state?.status;
        return ["running", "completed", "error"].includes(status) ? `p:${id}:${status}` : null;
      }
      case "step-finish":
      case "compaction":
        return `p:${id}`;
      default:
        return null;
    }
  }
}

/**
 * Sends envelopes to the daemon found through `$FLEETPERCH_HOME` (or `~/.fleetperch`):
 * `daemon.json` gives the port, `token` the per-install secret. One request at a time, in
 * order. On any failure the backlog is dropped: FleetPerch may miss events, OpenCode never waits.
 */
export function createForwarder({
  env = process.env,
  home = homedir(),
  fetchImpl = globalThis.fetch,
} = {}) {
  const dir = env[ENV_HOME] || join(home, DATA_DIR);
  const queue = [];
  let target = null;
  let targetAt = 0;
  let draining = false;
  let dropped = 0;

  async function daemon() {
    if (Date.now() - targetAt < DAEMON_CACHE_MS) return target;
    targetAt = Date.now();
    target = null;
    try {
      const info = JSON.parse(await readFile(join(dir, "daemon.json"), "utf8"));
      const token = (await readFile(join(dir, "token"), "utf8")).trim();
      const port = Number(info?.port);
      if (Number.isInteger(port) && port > 0 && port < 65536 && token) {
        target = { url: `http://127.0.0.1:${port}/api/hooks/${AGENT}`, token };
      }
    } catch {
      // Not running (or not installed): nothing to send to.
    }
    return target;
  }

  // The daemon is gone or changed: drop the backlog and look again only after the cache period,
  // so a stale daemon.json costs one failed connect per period, not one per event.
  function forget() {
    target = null;
    targetAt = Date.now();
    dropped += queue.length;
    queue.length = 0;
  }

  async function drain() {
    draining = true;
    try {
      while (queue.length > 0) {
        const t = await daemon();
        if (!t) {
          dropped += queue.length;
          queue.length = 0;
          break;
        }
        const body = JSON.stringify(queue.shift());
        if (body.length > MAX_BODY) {
          dropped += 1;
          continue;
        }
        try {
          const res = await fetchImpl(t.url, {
            method: "POST",
            headers: { "content-type": "application/json", [TOKEN_HEADER]: t.token },
            body,
            signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
          });
          await res.body?.cancel?.();
          // A restarted daemon may have a new port or token: look again next time.
          if (res.status === 401 || res.status === 403 || res.status === 404) forget();
        } catch {
          forget();
        }
      }
    } catch {
      forget();
    } finally {
      draining = false;
    }
  }

  return {
    push(envelope) {
      if (queue.length >= MAX_QUEUE) {
        queue.shift();
        dropped += 1;
      }
      queue.push(envelope);
      if (!draining) void drain();
    },
    /** Resolves once the current backlog is sent or dropped (for tests). */
    async idle() {
      while (draining) await new Promise((r) => setTimeout(r, 5));
    },
    stats: () => ({ queued: queue.length, dropped }),
  };
}
