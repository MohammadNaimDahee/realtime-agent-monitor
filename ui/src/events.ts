import type { AgentEvent } from "./types";

/**
 * Fold each tool result into the call it answers (returned as `results`, keyed by call id) and
 * drop thinking unless asked for. Results whose call isn't in the list stay as rows.
 */
export function attachResults(evs: AgentEvent[], keepThinking: boolean) {
  const callIds = new Set(evs.filter((e) => e.kind !== "tool_result").map((e) => e.id));
  const results = new Map<string, AgentEvent>();
  const rows: AgentEvent[] = [];
  for (const e of evs) {
    if (e.kind === "tool_result" && e.parent_id && callIds.has(e.parent_id)) results.set(e.parent_id, e);
    else if (e.kind === "thinking" && !keepThinking) continue;
    else rows.push(e);
  }
  return { rows, results };
}
