// tool-call-wall-span (autonomy/tool-call-wall-span/brief.md): the folded "Used N tools · <time>" header says how
// long the tools really took. Each recorded call now carries `started_at` (epoch ms); when every timed call has
// one, calls that ran at the same time count once. Older records (no `started_at`) keep today's sum.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`export * from './src/toolCallsSummary';`);
const T0 = 1_766_000_000_000; // a real epoch-ms start
const call = (name, start, ms, extra = {}) => ({ name, status: 'ok', started_at: T0 + start, duration_ms: ms, ...extra });
const time = (calls) => m.toolCallsSummary(calls).time;
const line = (calls) => m.toolCallsSummaryText(m.toolCallsSummary(calls));

test('two overlapping calls (0-3000, 1000-4000) read 4.0 s, not 7.0 s', () => {
  assert.equal(time([call('a', 0, 3000), call('b', 1000, 3000)]), '4.0 s');
  assert.equal(line([call('a', 0, 3000), call('b', 1000, 3000)]), 'Used 2 tools · 4.0 s');
  // record order doesn't matter, and a call inside another adds nothing
  assert.equal(time([call('b', 1000, 3000), call('a', 0, 3000), call('c', 500, 1000)]), '4.0 s');
});

test('calls one after another give the sum, also with model time between them', () => {
  assert.equal(time([call('a', 0, 1200), call('b', 1200, 800)]), '2.0 s', 'back to back');
  assert.equal(time([call('a', 0, 1200), call('b', 60_000, 800)]), '2.0 s', 'a minute of model time is not tool time');
});

test('one timed call without started_at falls back to the sum', () => {
  const { started_at: _, ...old } = call('b', 1000, 3000);
  assert.equal(time([call('a', 0, 3000), old]), '6.0 s');
  for (const bad of [0, -1, NaN, Infinity, '1766000001000', null]) {
    assert.equal(time([call('a', 0, 3000), { ...call('b', 1000, 3000), started_at: bad }]), '6.0 s', String(bad));
  }
  // a call with no duration needs no start: it was never part of the time
  assert.equal(time([call('a', 0, 3000), call('b', 1000, 3000), { name: 'denied', status: 'denied' }]), '4.0 s');
});

test('old records with no started_at read exactly as today', () => {
  const old = [
    { name: 'a', status: 'error', duration_ms: 300 },
    { name: 'b', status: 'ok', duration_ms: 900 },
    { name: 'c', status: 'denied' },
  ];
  assert.equal(line(old), 'Used 3 tools · 1.2 s · 1 failed · 1 denied');
  assert.equal(line([{ name: 'a' }, { name: 'b' }]), 'Used 2 tools');
  assert.equal(time([{ name: 'a', duration_ms: 85_000 }]), '1 m 25 s');
});
