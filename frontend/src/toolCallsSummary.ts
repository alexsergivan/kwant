// tool-calls-borrowed (autonomy/tool-calls-borrowed/brief.md): the folded "Used N tools" line says how long the
// tools took and how many failed or were denied, and each call's time reads like a person would say it.
import type { RecordedToolCall } from './mcp';

/** "840 ms", "1.2 s", "41 s", "1 m 15 s", "2 h 05 m". Null for a value that isn't a real duration. */
export function formatToolDuration(ms: number): string | null {
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) return null;
  const whole = Math.round(ms);
  if (whole < 1000) return `${whole} ms`;
  const tenths = Math.round(ms / 100);
  if (tenths < 100) return `${(tenths / 10).toFixed(1)} s`;
  const secs = Math.round(ms / 1000);
  if (secs < 60) return `${secs} s`;
  if (secs < 3600) return `${Math.floor(secs / 60)} m ${String(secs % 60).padStart(2, '0')} s`;
  const mins = Math.round(secs / 60);
  return `${Math.floor(mins / 60)} h ${String(mins % 60).padStart(2, '0')} m`;
}

export interface ToolCallsSummary {
  /** "Used 1 tool", "Used 3 tools". */
  used: string;
  /** The sum of the calls' known durations ("2.4 s"), or null when no call has one. */
  time: string | null;
  failed: number;
  denied: number;
}

/** What the folded header says. Only recorded numbers are summed; a call without a duration adds nothing. */
export function toolCallsSummary(calls: readonly RecordedToolCall[]): ToolCallsSummary {
  let total = 0;
  let known = false;
  let failed = 0;
  let denied = 0;
  for (const c of calls) {
    if (typeof c.duration_ms === 'number' && Number.isFinite(c.duration_ms) && c.duration_ms >= 0) {
      total += c.duration_ms;
      known = true;
    }
    if (c.status === 'error') failed += 1;
    else if (c.status === 'denied') denied += 1;
  }
  return {
    used: `Used ${calls.length} ${calls.length === 1 ? 'tool' : 'tools'}`,
    time: known ? formatToolDuration(total) : null,
    failed,
    denied,
  };
}

/** The header as one line of text, the way a screen reader hears it: "Used 3 tools · 2.4 s · 1 failed". */
export function toolCallsSummaryText(s: ToolCallsSummary): string {
  const parts = [s.used];
  if (s.time) parts.push(s.time);
  if (s.failed > 0) parts.push(`${s.failed} failed`);
  if (s.denied > 0) parts.push(`${s.denied} denied`);
  return parts.join(' · ');
}
