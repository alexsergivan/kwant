// run-details-once (#1810): which recorded tool call (msg.tool_calls) belongs to which step, so a saved reply's
// Details draw each call once, inside its step. Draw time only: nothing here is shown that the server didn't send.
import type { ActivityStep } from './activity';
import { RecordedToolCall, parseToolCalls } from './mcp';

export interface StepCalls {
  /** Step id → its call. */
  byStep: Map<string, RecordedToolCall>;
  /** Calls no step took (their step wasn't kept), in their saved order. */
  rest: RecordedToolCall[];
}

/** `mcp__github__create_issue`, `github__create_issue` and `create_issue` all name the tool `create_issue`. */
const bare = (name: string | undefined): string => {
  const n = (name ?? '').trim();
  const i = n.lastIndexOf('__');
  return (i >= 0 ? n.slice(i + 2) : n).toLowerCase();
};

/**
 * Pairs a reply's tool steps with its recorded calls: first by id (the step's `call_id`, the engine's id, against the
 * call's `step_id` when kwant's gateway gave it its own id, else its `id`), then the rest by tool name, oldest step
 * first. Only tool steps take a call.
 */
export function matchStepCalls(steps: readonly ActivityStep[], raw: unknown): StepCalls {
  const calls = parseToolCalls(raw);
  const byStep = new Map<string, RecordedToolCall>();
  const used = new Set<number>();
  const tools = steps.filter((s) => s.kind === 'tool');
  for (const s of tools) {
    if (!s.call_id) continue;
    const i = calls.findIndex((c, j) => !used.has(j) && (c.step_id ?? c.id) === s.call_id);
    if (i < 0) continue;
    byStep.set(s.id, calls[i]);
    used.add(i);
  }
  for (const s of tools) {
    if (byStep.has(s.id) || !s.tool) continue;
    const want = bare(s.tool);
    const i = calls.findIndex((c, j) => !used.has(j) && bare(c.tool ?? c.name) === want);
    if (i < 0) continue;
    byStep.set(s.id, calls[i]);
    used.add(i);
  }
  return { byStep, rest: calls.filter((_, j) => !used.has(j)) };
}
