// #1815: an offline line when kwant can't be reached, Send waits, and the run clock keeps the real elapsed time.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { loadBundled } from './bundle.mjs';

const m = await loadBundled(`
  export * from './src/connection';
  export { turnStart, liveTurnStart } from './src/workingStrip';
`);

test('a drop shows offline only after 3 s, and "Back online" for 3 s after a shown offline', () => {
  assert.equal(m.connectionState(null, null, 1000), 'online');
  assert.equal(m.connectionState(1000, null, 3999), 'online', 'a quick reconnect never flickers');
  assert.equal(m.connectionState(1000, null, 4000), 'offline');
  assert.equal(m.connectionState(null, 5000, 7999), 'back');
  assert.equal(m.connectionState(null, 5000, 8000), 'online');
});

test('the store keeps the first drop time until the stream opens again', () => {
  m.connectionDropped(100);
  m.connectionDropped(900);
  assert.equal(m.droppedSince(), 100);
  m.connectionOpen();
  assert.equal(m.droppedSince(), null);
});

test('after a refresh the clock counts from the server start, not from when the row appeared', () => {
  const mounted = Date.parse('2026-12-16T10:05:00Z');
  assert.equal(m.turnStart(null, mounted, '2026-12-16T10:00:00Z'), Date.parse('2026-12-16T10:00:00Z'));
  assert.equal(m.turnStart(null, mounted, null), mounted);
  assert.equal(m.turnStart(null, mounted, 'not a time'), mounted);
  assert.equal(m.turnStart(null, mounted, '2026-12-16T10:05:02Z'), mounted, 'a server clock ahead never starts it in the future');
  const live = { turnId: 't', thinking: {}, steps: [{ started_at: '2026-12-16T09:59:00Z' }] };
  assert.equal(m.turnStart(live, mounted, '2026-12-16T10:00:00Z'), Date.parse('2026-12-16T09:59:00Z'), 'an earlier step still wins');
  // the live name line keeps the #1278 guard against small drift
  assert.equal(m.liveTurnStart(null, mounted, '2026-12-16T10:04:50Z'), mounted);
  assert.equal(m.liveTurnStart(null, mounted, '2026-12-16T10:00:00Z'), Date.parse('2026-12-16T10:00:00Z'));
});
