// Run with: node --test integrations/opencode-plugin/
import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import plugin from "./index.js";
import { Filter, PLUGIN_ID, SOURCE, clip, createForwarder } from "./forwarder.js";

const S = "ses_test";
const part = (p) => ({ type: "message.part.updated", properties: { sessionID: S, part: { sessionID: S, ...p } } });
const msg = (info) => ({ type: "message.updated", properties: { sessionID: S, info: { sessionID: S, ...info } } });

test("plugin module has the shape OpenCode 2 loads", () => {
  assert.equal(plugin.id, PLUGIN_ID);
  assert.equal(typeof plugin.setup, "function");
});

test("streaming parts are forwarded once, when complete, with their message's role", () => {
  const f = new Filter();
  assert.ok(f.accept(msg({ id: "m1", role: "user", model: { modelID: "m-x" } })));
  const prompt = f.accept(part({ id: "p1", messageID: "m1", type: "text", text: "hi" }));
  assert.equal(prompt.role, "user");
  assert.equal(prompt.model, "m-x");
  assert.equal(prompt.source, SOURCE);
  assert.equal(f.accept(part({ id: "p1", messageID: "m1", type: "text", text: "hi" })), null);
  assert.equal(f.accept(part({ id: "p0", messageID: "m1", type: "text", text: "x", synthetic: true })), null);

  f.accept(msg({ id: "m2", role: "assistant", modelID: "m-x", parentID: "m1" }));
  const streaming = part({ id: "p2", messageID: "m2", type: "text", text: "Hel", time: { start: 1 } });
  assert.equal(f.accept(streaming), null);
  const done = f.accept(part({ id: "p2", messageID: "m2", type: "text", text: "Hello", time: { start: 1, end: 2 } }));
  assert.equal(done.role, "assistant");
  assert.equal(f.accept({ type: "message.part.delta", properties: { sessionID: S, delta: "x" } }), null);

  const tool = (status) => part({ id: "p3", messageID: "m2", type: "tool", callID: "c", tool: "bash", state: { status } });
  assert.equal(f.accept(tool("pending")), null);
  assert.ok(f.accept(tool("running")));
  assert.equal(f.accept(tool("running")), null);
  assert.ok(f.accept(tool("completed")));

  const idle = f.accept({ type: "session.idle", properties: { sessionID: S } });
  assert.equal(idle.last_message_id, "m2");
  assert.equal(idle.session_id, S);

  // A new prompt with no reply yet: the previous turn's message must not key this turn's end.
  f.accept(msg({ id: "m3", role: "user", model: { modelID: "m-x" } }));
  const early = f.accept({ type: "session.idle", properties: { sessionID: S } });
  assert.equal(early.last_message_id, undefined);
});

test("tool metadata is reduced to the exit code; large permission metadata is dropped", () => {
  const f = new Filter();
  const out = f.accept(part({ id: "p9", messageID: "mx", type: "tool", callID: "c9", tool: "edit",
    state: { status: "completed", input: {}, output: "ok", metadata: { exit: 2, diff: "x".repeat(50_000), filediff: { before: "a", after: "b" } } } }));
  assert.deepEqual(out.event.properties.part.state.metadata, { exit: 2 });
  const perm = f.accept({ id: "e", type: "permission.asked", data: { id: "per_9", sessionID: S, action: "edit", metadata: { diff: "y".repeat(20_000) } } });
  assert.equal(perm.event.data.metadata, undefined);
  assert.equal(perm.event.data.action, "edit");
});

test("status is forwarded on change only; OpenCode 2 `data` envelopes are understood", () => {
  const f = new Filter();
  const status = (type) => ({ type: "session.status", properties: { sessionID: S, status: { type } } });
  assert.ok(f.accept(status("busy")));
  assert.equal(f.accept(status("busy")), null);
  assert.ok(f.accept(status("idle")));
  const perm = f.accept({ id: "evt", type: "permission.asked", data: { id: "per_1", sessionID: S, action: "bash" } });
  assert.equal(perm.session_id, S);
  assert.equal(f.accept({ type: "lsp.updated", properties: {} }), null);
  assert.equal(f.accept(null), null);
  assert.equal(f.accept({ type: "message.part.updated" }), null);
});

test("clip caps long strings and deep nesting", () => {
  const big = "x".repeat(70 * 1024);
  assert.ok(clip({ a: big }).a.length < big.length);
  let deep = {};
  const root = deep;
  for (let i = 0; i < 20; i++) deep = deep.n = {};
  assert.doesNotThrow(() => JSON.stringify(clip(root)));
});

test("forwarder makes no request when the daemon is not running", async () => {
  const calls = [];
  const fwd = createForwarder({
    env: { FLEETPERCH_HOME: join(tmpdir(), "fleetperch-missing-dir") },
    fetchImpl: async (...a) => calls.push(a),
  });
  fwd.push({ x: 1 });
  await fwd.idle();
  assert.equal(calls.length, 0);
  assert.equal(fwd.stats().dropped, 1);
});

test("forwarder posts to 127.0.0.1 with the token, and survives a failing request", async () => {
  const dir = await mkdtemp(join(tmpdir(), "fleetperch-plugin-"));
  try {
    await writeFile(join(dir, "daemon.json"), JSON.stringify({ port: 7421, pid: 1, version: "t" }));
    await writeFile(join(dir, "token"), "secret-token\n");
    const calls = [];
    const fwd = createForwarder({
      env: { FLEETPERCH_HOME: dir },
      fetchImpl: async (url, init) => {
        calls.push({ url, init });
        if (calls.length === 2) throw new Error("connection refused");
        return { status: 204, body: null };
      },
    });
    fwd.push({ n: 1 });
    fwd.push({ n: 2 });
    await fwd.idle();
    assert.equal(calls[0].url, "http://127.0.0.1:7421/api/hooks/opencode");
    assert.equal(calls[0].init.headers["x-fleetperch-token"], "secret-token");
    assert.deepEqual(JSON.parse(calls[0].init.body), { n: 1 });
    assert.equal(calls.length, 2);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test("setup subscribes, forwards, and returns a cleanup function", async () => {
  const prev = process.env.FLEETPERCH_HOME;
  process.env.FLEETPERCH_HOME = join(tmpdir(), "fleetperch-missing-dir");
  try {
    let signal;
    let subscriptions = 0;
    const ctx = {
      event: {
        subscribe: (opts) => {
          signal = opts.signal;
          subscriptions += 1;
          return (async function* () {
            yield { type: "session.idle", properties: { sessionID: S } };
            throw new Error("stream closed");
          })();
        },
      },
    };
    const cleanup = plugin.setup(ctx);
    assert.equal(typeof cleanup, "function");
    // The stream failed: the plugin subscribes again after its first backoff (500 ms).
    await new Promise((r) => setTimeout(r, 650));
    assert.ok(subscriptions >= 2, `resubscribed (${subscriptions})`);
    cleanup();
    assert.equal(signal.aborted, true);
  } finally {
    if (prev === undefined) delete process.env.FLEETPERCH_HOME;
    else process.env.FLEETPERCH_HOME = prev;
  }
});
