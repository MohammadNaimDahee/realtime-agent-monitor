import { describe, expect, it } from "vitest";
import {
  agentColor,
  agentInfo,
  basename,
  compact,
  dirname,
  displayStatus,
  duration,
  isActive,
  localDay,
  relTime,
  sessionTitle,
  shortPath,
  sortAgents,
  str,
} from "./format";
import type { Session } from "./types";

const NOW = 1_800_000_000_000;

function session(over: Partial<Session> = {}): Session {
  return {
    id: "0123456789abcdef",
    agent: "claude-code",
    agent_version: null,
    model: null,
    cwd: null,
    git_branch: null,
    title: null,
    source_path: null,
    status: "working",
    started_at: NOW - 60_000,
    last_event_at: NOW,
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

describe("duration", () => {
  it.each([
    [0, "0s"],
    [-5_000, "0s"],
    [499, "0s"],
    [500, "1s"],
    [59_000, "59s"],
    [60_000, "1m"],
    [61_000, "1m 1s"],
    [3_599_000, "59m 59s"],
    [3_600_000, "1h"],
    [3_660_000, "1h 1m"],
    [86_399_000, "23h 59m"],
    [86_400_000, "1d 0h"],
    [90_000_000, "1d 1h"],
  ])("%d ms -> %s", (ms, want) => {
    expect(duration(ms)).toBe(want);
  });
});

describe("relTime", () => {
  it.each([
    [0, "just now"],
    [9_000, "just now"],
    [10_000, "10s ago"],
    [59_000, "59s ago"],
    [60_000, "1m ago"],
    [59 * 60_000, "59m ago"],
    // 59.5 minutes rounds up to the next unit instead of reading "60m ago".
    [3_570_000, "1h ago"],
    [3 * 3_600_000, "3h ago"],
    [24 * 3_600_000, "1d ago"],
    [10 * 86_400_000, "10d ago"],
  ])("%d ms ago -> %s", (ago, want) => {
    expect(relTime(NOW - ago, NOW)).toBe(want);
  });

  it("treats timestamps in the future as just now", () => {
    expect(relTime(NOW + 60_000, NOW)).toBe("just now");
  });
});

describe("compact / tokens", () => {
  it("keeps small numbers exact with grouping", () => {
    expect(compact(0)).toBe("0");
    expect(compact(999)).toBe("999");
    expect(compact(9_999)).toBe((9_999).toLocaleString());
  });
  it.each([
    [10_000, "10K"],
    [12_900, "12.9K"],
    [12_960, "13K"],
    [1_000_000, "1M"],
    [4_200_000, "4.2M"],
    [1_000_000_000, "1B"],
    [2_500_000_000, "2.5B"],
    // Rounding up rolls over to the next unit.
    [999_960, "1M"],
    [999_999_999, "1B"],
    [1_234_567_890_000, "1234.6B"],
  ])("%d -> %s", (n, want) => {
    expect(compact(n)).toBe(want);
  });
});

describe("displayStatus / isActive", () => {
  it("reports a working session silent for over five minutes as quiet", () => {
    expect(displayStatus(session({ last_event_at: NOW - 5 * 60_000 }), NOW)).toBe("working");
    expect(displayStatus(session({ last_event_at: NOW - 5 * 60_000 - 1 }), NOW)).toBe("quiet");
  });
  it("leaves other statuses alone however old", () => {
    for (const status of ["waiting", "idle", "ended"] as const) {
      expect(displayStatus(session({ status, last_event_at: 0 }), NOW)).toBe(status);
    }
  });
  it("counts only working and waiting as active", () => {
    expect(isActive("working")).toBe(true);
    expect(isActive("waiting")).toBe(true);
    expect(isActive("idle")).toBe(false);
    expect(isActive("quiet")).toBe(false);
    expect(isActive("ended")).toBe(false);
  });
});

describe("agents", () => {
  it("names known agents", () => {
    expect(agentInfo("claude-code")).toMatchObject({ name: "Claude Code", short: "CC", color: "var(--agent-claude-code)" });
    expect(agentInfo("codex").name).toBe("Codex CLI");
  });
  it("labels agents started with fleetperch run", () => {
    expect(agentInfo("run:aider")).toMatchObject({ name: "aider (run)", short: "AI" });
    expect(agentInfo("run:goose")).toMatchObject({ name: "goose (run)", short: "GO", color: "var(--agent-other)" });
  });
  it("falls back to the id for unknown agents", () => {
    expect(agentInfo("zed")).toMatchObject({ name: "zed", short: "ZE", color: "var(--agent-other)" });
  });
  it("uses the neutral color for agents outside the validated palette", () => {
    expect(agentColor("gemini")).toBe("var(--agent-other)");
    expect(agentColor("copilot")).toBe("var(--agent-copilot)");
  });
  it("sorts in the fixed categorical order, unknown agents last and alphabetical, without duplicates", () => {
    expect(sortAgents(["zed", "codex", "aider", "copilot", "codex", "amp", "claude-code"])).toEqual([
      "copilot",
      "claude-code",
      "codex",
      "aider",
      "amp",
      "zed",
    ]);
  });
});

describe("paths", () => {
  it("basename handles POSIX, Windows, trailing separators and empty input", () => {
    expect(basename("/home/u/proj/")).toBe("proj");
    expect(basename("C:\\Users\\u\\proj")).toBe("proj");
    expect(basename("file.txt")).toBe("file.txt");
    expect(basename(null)).toBe("");
    expect(basename(undefined)).toBe("");
    expect(basename("")).toBe("");
  });
  it("dirname drops the last segment", () => {
    expect(dirname("/a/b/c.txt")).toBe("/a/b");
    expect(dirname("/a/b/")).toBe("/a");
    expect(dirname("c.txt")).toBe("");
  });
  it("shortPath is project-relative inside cwd and uses ~ for home", () => {
    expect(shortPath("/home/u/proj/src/main.rs", "/home/u/proj")).toBe("src/main.rs");
    // A sibling directory that merely shares the prefix is not inside cwd.
    expect(shortPath("/home/u/project2/x", "/home/u/proj")).toBe("~/project2/x");
    expect(shortPath("/Users/u/notes.md")).toBe("~/notes.md");
    expect(shortPath("/etc/hosts", null)).toBe("/etc/hosts");
  });
});

describe("misc", () => {
  it("str renders strings as-is, null as empty and anything else as JSON", () => {
    expect(str("x")).toBe("x");
    expect(str(null)).toBe("");
    expect(str(undefined)).toBe("");
    expect(str({ a: 1 })).toBe('{\n  "a": 1\n}');
    expect(str(3)).toBe("3");
  });
  it("sessionTitle prefers the title, then the cwd folder, then the id prefix", () => {
    expect(sessionTitle({ id: "0123456789", title: "Fix bug", cwd: "/w/proj" })).toBe("Fix bug");
    expect(sessionTitle({ id: "0123456789", title: null, cwd: "/w/proj" })).toBe("proj");
    expect(sessionTitle({ id: "0123456789", title: "", cwd: null })).toBe("01234567");
  });
  it("localDay formats the local calendar day with zero padding", () => {
    expect(localDay(new Date(2026, 0, 5, 23, 59).getTime())).toBe("2026-01-05");
    expect(localDay(new Date(2026, 11, 31, 0, 0).getTime())).toBe("2026-12-31");
  });
});
