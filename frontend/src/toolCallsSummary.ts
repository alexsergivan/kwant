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

const unit = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/**
 * time-reads-one-way (Mira's #2334 note N3): formatToolDuration said out loud, so a screen reader never reads
 * "1 m 15 s" as "1 meter 15 s". Same rounding as the drawn text: "840 milliseconds", "8.4 seconds", "1 second",
 * "1 minute 5 seconds", "2 hours 5 minutes". Null for a value that isn't a real duration.
 */
export function spokenToolDuration(ms: number): string | null {
  if (typeof ms !== 'number' || !Number.isFinite(ms) || ms < 0) return null;
  const whole = Math.round(ms);
  if (whole < 1000) return unit(whole, 'millisecond');
  const tenths = Math.round(ms / 100);
  if (tenths < 100) return tenths % 10 === 0 ? unit(tenths / 10, 'second') : `${(tenths / 10).toFixed(1)} seconds`;
  const secs = Math.round(ms / 1000);
  if (secs < 60) return unit(secs, 'second');
  const pair = (a: number, aUnit: string, b: number, bUnit: string) => (b ? `${unit(a, aUnit)} ${unit(b, bUnit)}` : unit(a, aUnit));
  if (secs < 3600) return pair(Math.floor(secs / 60), 'minute', secs % 60, 'second');
  const mins = Math.round(secs / 60);
  return pair(Math.floor(mins / 60), 'hour', mins % 60, 'minute');
}

export interface ToolCallsSummary {
  /** "Used 1 tool", "Used 3 tools". */
  used: string;
  /** How long the calls took ("2.4 s"): the wall time they covered when every timed call has a start, else the
   *  sum of the known durations. Null when no call has one. */
  time: string | null;
  /** The same time in ms (the wall span or the sum, as drawn), for its spoken twin; null with `time`. */
  ms: number | null;
  failed: number;
  denied: number;
}

/** Wall time covered by [start, end) intervals: overlapping calls count once, gaps between calls not at all. */
function coveredMs(spans: Array<[number, number]>): number {
  const sorted = [...spans].sort((a, b) => a[0] - b[0]);
  let covered = 0;
  let end = -Infinity;
  for (const [s, e] of sorted) {
    if (e <= end) continue;
    covered += e - Math.max(s, end);
    end = e;
  }
  return covered;
}

/** What the folded header says. Only recorded numbers count; a call without a duration adds nothing.
 *  tool-call-wall-span: when every call with a duration also has its start (`started_at`), the time is the wall
 *  time the calls covered, so calls that ran at the same time aren't added up (calls one after another still
 *  give their sum; the model's time between them isn't counted). Otherwise (older records) it stays the sum. */
export function toolCallsSummary(calls: readonly RecordedToolCall[]): ToolCallsSummary {
  let total = 0;
  let known = false;
  let spanned = true;
  const spans: Array<[number, number]> = [];
  let failed = 0;
  let denied = 0;
  for (const c of calls) {
    if (typeof c.duration_ms === 'number' && Number.isFinite(c.duration_ms) && c.duration_ms >= 0) {
      total += c.duration_ms;
      known = true;
      if (typeof c.started_at === 'number' && Number.isFinite(c.started_at) && c.started_at > 0) {
        spans.push([c.started_at, c.started_at + c.duration_ms]);
      } else {
        spanned = false;
      }
    }
    if (c.status === 'error') failed += 1;
    else if (c.status === 'denied') denied += 1;
  }
  const ms = spanned ? coveredMs(spans) : total;
  return {
    used: `Used ${calls.length} ${calls.length === 1 ? 'tool' : 'tools'}`,
    time: known ? formatToolDuration(ms) : null,
    ms: known ? ms : null,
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
