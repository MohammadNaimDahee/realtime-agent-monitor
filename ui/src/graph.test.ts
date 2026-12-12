import { describe, expect, it } from "vitest";
import { buildGraph, eventText, GROUP_MIN, MAIN, NODE_W, runStatus, stripAnsi, type Graph } from "./graph";
import type { AgentMessage, EventRef, Session, SessionSummary, SubagentRun } from "./types";

const NOW = 1_800_000_000_000;
const NONE: ReadonlySet<string> = new Set();

function session(over: Partial<Session> = {}): Session {
  return {
    id: "s1",
    agent: "claude-code",
    agent_version: null,
    model: null,
    cwd: "/w/proj",
    git_branch: null,
    title: null,
    source_path: null,
    status: "idle",
    started_at: NOW - 600_000,
    last_event_at: NOW - 1_000,
    event_count: 0,
    tokens_in: 0,
    tokens_out: 0,
    cache_read: 0,
    cache_write: 0,
    context_tokens: 0,
    open_attention: 0,
    ...over,
  };
}

const ref = (id: string, ts: number, summary = "report", severity: EventRef["severity"] = "none"): EventRef => ({
  id,
  ts,
  kind: "subagent_stop",
  summary,
  severity,
});

let seq = 0;
function run(id: string, over: Partial<SubagentRun> = {}): SubagentRun {
  seq++;
  return {
    id,
    name: "explorer",
    description: `task for ${id}`,
    launch: `launch-${id}`,
    parent: null,
    start: NOW - 500_000 + seq * 1_000,
    end: NOW - 400_000 + seq * 1_000,
    events: 1,
    commands: 0,
    failed: 0,
    edits: 0,
    tools: 0,
    errors: 0,
    flagged: 0,
    files: [],
    outcome: ref(`out-${id}`, NOW - 300_000),
    tool_usage: [],
    ...over,
  };
}

function summary(runs: SubagentRun[], messages?: AgentMessage[], issues: EventRef[] = []): SessionSummary {
  return {
    counts: {},
    turns: [],
    turn_count: 0,
    files: [],
    tools: [],
    commands: 0,
    failed_commands: 0,
    issues,
    subagents: [],
    subagent_runs: runs,
    messages,
    outcome: null,
    last_prompt: null,
  };
}

function msg(id: string, from: string | null, to: string | null, over: Partial<AgentMessage> = {}): AgentMessage {
  return { id, ts: NOW - 200_000, from, to, summary: `msg ${id}`, handback: false, ...over };
}

const nodeIds = (g: Graph) => g.nodes.map((n) => n.id).sort();
const edgeIds = (g: Graph) => g.edges.map((e) => e.id).sort();
const nodeOf = (g: Graph, id: string) => {
  const n = g.nodes.find((x) => x.id === id);
  if (!n) throw new Error(`no node ${id} in ${nodeIds(g).join(", ")}`);
  return n;
};
const edgeOf = (g: Graph, id: string) => {
  const e = g.edges.find((x) => x.id === id);
  if (!e) throw new Error(`no edge ${id} in ${edgeIds(g).join(", ")}`);
  return e;
};

describe("buildGraph: nodes, launches and parent links", () => {
  it("a session without subagents is just the main node", () => {
    const g = buildGraph(session(), summary([]), NOW, NONE, "Claude Code");
    expect(g.nodes).toHaveLength(1);
    expect(g.nodes[0]).toMatchObject({ id: MAIN, kind: "main", label: "Claude Code", depth: 0, x: 0, y: 0 });
    expect(g.edges).toEqual([]);
    expect(g.width).toBe(g.nodes[0]!.w);
  });

  it("links runs to their parent run, and to main when launched by main", () => {
    const a = run("a");
    const b = run("b", { name: "reviewer" });
    const c = run("c", { parent: "a", name: "tester" });
    const g = buildGraph(session(), summary([a, b, c]), NOW, NONE, "main");

    expect(nodeIds(g)).toEqual(["a", "b", "c", MAIN]);
    expect(edgeIds(g)).toEqual([
      "launch:a->c",
      "launch:main->a",
      "launch:main->b",
      "return:a->main",
      "return:b->main",
      "return:c->a",
    ]);
    expect(nodeOf(g, "a").depth).toBe(1);
    expect(nodeOf(g, "b").depth).toBe(1);
    expect(nodeOf(g, "c").depth).toBe(2);

    const launch = edgeOf(g, "launch:a->c");
    expect(launch.items).toEqual([{ eventId: "launch-c", ts: c.start, text: "task for c", run: c }]);
    const ret = edgeOf(g, "return:c->a");
    expect(ret.items[0]).toMatchObject({ eventId: "out-c", text: "report", run: c });
  });

  it("treats an unknown or self-referencing parent as the main agent", () => {
    const orphan = run("orphan", { parent: "gone" });
    const self = run("self", { parent: "self", name: "other" });
    const g = buildGraph(session(), summary([orphan, self]), NOW, NONE, "main");
    expect(edgeIds(g)).toContain("launch:main->orphan");
    expect(edgeIds(g)).toContain("launch:main->self");
    expect(nodeOf(g, "orphan").depth).toBe(1);
  });

  it("draws no return edge for a run that has not reported yet, and uses an empty text without description", () => {
    const r = run("r", { outcome: null, description: null });
    const g = buildGraph(session(), summary([r]), NOW, NONE, "main");
    expect(edgeIds(g)).toEqual(["launch:main->r"]);
    expect(edgeOf(g, "launch:main->r").items[0]!.text).toBe("");
  });

  it("lays out one column per depth, left to right", () => {
    const a = run("a");
    const c = run("c", { parent: "a" });
    const g = buildGraph(session(), summary([a, c]), NOW, NONE, "main");
    const main = nodeOf(g, MAIN);
    expect(main.x).toBe(0);
    expect(nodeOf(g, "a").x).toBeGreaterThan(main.x + main.w);
    expect(nodeOf(g, "c").x).toBeGreaterThan(nodeOf(g, "a").x + NODE_W);
    expect(g.width).toBe(nodeOf(g, "c").x + NODE_W);
    for (const n of g.nodes) expect(n.y + n.h).toBeLessThanOrEqual(g.height);
  });

  it("orders a column by start time", () => {
    const late = run("late", { start: NOW - 10_000, name: "x1" });
    const early = run("early", { start: NOW - 90_000, name: "x2" });
    const g = buildGraph(session(), summary([late, early]), NOW, NONE, "main");
    expect(nodeOf(g, "early").y).toBeLessThan(nodeOf(g, "late").y);
  });
});

describe("buildGraph: grouping", () => {
  const many = (n: number, parent: string | null = null) =>
    Array.from({ length: n }, (_, i) => run(`g${i}`, { name: "worker", parent }));

  it(`keeps fewer than ${GROUP_MIN} runs of one type as separate nodes`, () => {
    const g = buildGraph(session(), summary(many(GROUP_MIN - 1)), NOW, NONE, "main");
    expect(g.nodes.filter((n) => n.kind === "run")).toHaveLength(GROUP_MIN - 1);
    expect(g.nodes.some((n) => n.kind === "group")).toBe(false);
    expect(g.nodes.every((n) => n.groupKey === undefined)).toBe(true);
  });

  it(`collapses ${GROUP_MIN}+ runs of one type under one parent into a group with merged edges`, () => {
    const runs = many(GROUP_MIN);
    runs[0] = { ...runs[0]!, failed: 1 };
    runs[1] = { ...runs[1]!, flagged: 2 };
    const g = buildGraph(session(), summary(runs), NOW, NONE, "main");
    const key = `${MAIN}\u0000worker`;
    const group = nodeOf(g, `group:${key}`);
    expect(group).toMatchObject({ kind: "group", label: "worker", groupKey: key, status: "error" });
    expect(group.runs).toHaveLength(GROUP_MIN);
    expect(group.tally).toEqual({ running: 0, error: 1, flagged: 1, done: GROUP_MIN - 2 });
    expect(nodeIds(g)).toEqual([`group:${key}`, MAIN]);
    // One launch edge and one return edge carry every run.
    expect(edgeOf(g, `launch:main->group:${key}`).items).toHaveLength(GROUP_MIN);
    expect(edgeOf(g, `return:group:${key}->main`).items).toHaveLength(GROUP_MIN);
  });

  it("expands a group when its key is in the expanded set, and keeps the key on each run", () => {
    const key = `${MAIN}\u0000worker`;
    const g = buildGraph(session(), summary(many(GROUP_MIN)), NOW, new Set([key]), "main");
    const runs = g.nodes.filter((n) => n.kind === "run");
    expect(runs).toHaveLength(GROUP_MIN);
    expect(runs.every((n) => n.groupKey === key)).toBe(true);
  });

  it("groups per parent: the same type under different parents is not merged", () => {
    const a = run("a", { name: "lead" });
    const underA = Array.from({ length: GROUP_MIN - 1 }, (_, i) => run(`x${i}`, { name: "worker", parent: "a" }));
    const underMain = Array.from({ length: GROUP_MIN - 1 }, (_, i) => run(`y${i}`, { name: "worker" }));
    const g = buildGraph(session(), summary([a, ...underA, ...underMain]), NOW, NONE, "main");
    expect(g.nodes.some((n) => n.kind === "group")).toBe(false);
  });

  it("drops edges inside a group (a run in a group launching a sibling)", () => {
    const runs = many(GROUP_MIN);
    runs[1] = { ...runs[1]!, parent: null };
    const g = buildGraph(session(), summary(runs), NOW, NONE, "main");
    expect(g.edges.every((e) => e.from !== e.to)).toBe(true);
  });
});

describe("buildGraph: messages", () => {
  it("routes messages between runs and the main agent, merging per direction", () => {
    const a = run("a");
    const b = run("b", { name: "reviewer" });
    const g = buildGraph(
      session(),
      summary([a, b], [msg("m1", "a", "b"), msg("m2", "a", "b"), msg("m3", null, "a"), msg("m4", "b", null)]),
      NOW,
      NONE,
      "main",
    );
    expect(edgeOf(g, "message:a->b").items.map((i) => i.eventId)).toEqual(["m1", "m2"]);
    expect(edgeOf(g, "message:main->a").items[0]).toMatchObject({ eventId: "m3", text: "msg m3", run: undefined });
    expect(edgeOf(g, "message:b->main").items[0]!.run).toBe(b);
  });

  it("resolves a recipient named by type to the latest run of that type started before the message", () => {
    const first = run("first", { name: "tester", start: NOW - 300_000 });
    const second = run("second", { name: "tester", start: NOW - 250_000 });
    const later = run("later", { name: "tester", start: NOW - 100_000 });
    const g = buildGraph(session(), summary([first, second, later], [msg("m", null, "tester", { ts: NOW - 200_000 })]), NOW, NONE, "main");
    expect(edgeIds(g)).toContain("message:main->second");
    expect(edgeIds(g)).not.toContain("message:main->later");
  });

  it("adds an external node for a sender or recipient that is not a run, one column past the deepest", () => {
    const a = run("a");
    const c = run("c", { parent: "a" });
    const g = buildGraph(session(), summary([a, c], [msg("m1", "a", "slack-bot"), msg("m2", "ci", null), msg("m3", "a", "slack-bot")]), NOW, NONE, "main");
    const ext = nodeOf(g, "ext:slack-bot");
    expect(ext).toMatchObject({ kind: "external", label: "slack-bot", status: "done", depth: 3 });
    expect(nodeOf(g, "ext:ci").depth).toBe(3);
    expect(edgeOf(g, "message:a->ext:slack-bot").items).toHaveLength(2);
    expect(g.nodes.filter((n) => n.id === "ext:slack-bot")).toHaveLength(1);
  });

  it("skips a handback message when the run's own report already draws the return edge", () => {
    const a = run("a");
    const g = buildGraph(session(), summary([a], [msg("hb", "a", null, { handback: true })]), NOW, NONE, "main");
    const ret = edgeOf(g, "return:a->main");
    expect(ret.items.map((i) => i.eventId)).toEqual(["out-a"]);
  });

  it("draws a handback message as the return edge when the run has no report", () => {
    const a = run("a", { outcome: null });
    const g = buildGraph(session(), summary([a], [msg("hb", "a", null, { handback: true })]), NOW, NONE, "main");
    expect(edgeOf(g, "return:a->main").items[0]).toMatchObject({ eventId: "hb", message: expect.objectContaining({ id: "hb" }) });
  });

  it("ignores messages to oneself and tolerates summaries from older daemons without messages", () => {
    const a = run("a");
    const g = buildGraph(session(), summary([a], [msg("self", "a", "a")]), NOW, NONE, "main");
    expect(g.edges.some((e) => e.kind === "message")).toBe(false);
    expect(() => buildGraph(session(), summary([a], undefined), NOW, NONE, "main")).not.toThrow();
  });
});

describe("statuses", () => {
  const working = session({ status: "working", last_event_at: NOW - 1_000 });

  it("a run without a report that was active in the last two minutes of a working session is running", () => {
    expect(runStatus(run("r", { outcome: null, end: NOW - 60_000 }), working, NOW)).toBe("running");
    expect(runStatus(run("r", { outcome: null, end: NOW - 121_000 }), working, NOW)).toBe("done");
    expect(runStatus(run("r", { outcome: null, end: NOW - 60_000 }), session({ status: "idle" }), NOW)).toBe("done");
  });

  it("ranks errors over flags over done", () => {
    expect(runStatus(run("r", { failed: 1, flagged: 1 }), working, NOW)).toBe("error");
    expect(runStatus(run("r", { errors: 2 }), working, NOW)).toBe("error");
    expect(runStatus(run("r", { flagged: 1 }), working, NOW)).toBe("flagged");
    expect(runStatus(run("r"), working, NOW)).toBe("done");
  });

  it("a group is running when any of its runs is", () => {
    const runs = Array.from({ length: GROUP_MIN }, (_, i) => run(`g${i}`, { name: "w", failed: 1 }));
    runs[2] = { ...runs[2]!, failed: 0, outcome: null, end: NOW - 1_000 };
    const g = buildGraph(working, summary(runs), NOW, NONE, "main");
    const group = g.nodes.find((n) => n.kind === "group")!;
    expect(group.status).toBe("running");
    expect(group.tally).toMatchObject({ running: 1, error: GROUP_MIN - 1 });
  });

  it("main is running while working, flagged with a high or critical issue, otherwise done", () => {
    const main = (s: Session, issues: EventRef[] = []) => nodeOf(buildGraph(s, summary([], undefined, issues), NOW, NONE, "m"), MAIN).status;
    expect(main(working)).toBe("running");
    expect(main(session(), [ref("i", NOW, "x", "critical")])).toBe("flagged");
    expect(main(session(), [ref("i", NOW, "x", "high")])).toBe("flagged");
    expect(main(session(), [ref("i", NOW, "x", "warn")])).toBe("done");
    // A working session that went quiet is no longer shown as running.
    expect(main(session({ status: "working", last_event_at: NOW - 10 * 60_000 }))).toBe("done");
  });
});

describe("eventText / stripAnsi", () => {
  it("prefers the task prompt, then message, content and description from the input", () => {
    expect(eventText({ kind: "tool_call", summary: "s", payload: { input: { prompt: "do it", description: "d" } } })).toBe("do it");
    expect(eventText({ kind: "tool_call", summary: "s", payload: { input: { message: "hi" } } })).toBe("hi");
    expect(eventText({ kind: "tool_call", summary: "s", payload: { input: { prompt: "  ", content: "c" } } })).toBe("c");
  });
  it("falls back to payload text or message, then the summary", () => {
    expect(eventText({ kind: "subagent_stop", summary: "s", payload: { text: "report" } })).toBe("report");
    expect(eventText({ kind: "subagent_stop", summary: "s", payload: { message: "m" } })).toBe("m");
    expect(eventText({ kind: "subagent_stop", summary: "s", payload: { input: "not an object", text: 3 } })).toBe("s");
  });
  it("strips ANSI colour and OSC sequences from agent text", () => {
    expect(stripAnsi("\u001b[31mred\u001b[0m plain")).toBe("red plain");
    expect(stripAnsi("\u001b]8;;https://x.test\u0007link\u001b]8;;\u0007")).toBe("link");
    expect(eventText({ kind: "x", summary: "s", payload: { text: "\u001b[1mbold\u001b[22m" } })).toBe("bold");
  });
});
