// waiting-routine-says-waiting: a routine held for a sign-in or a key says "Waiting" in its row, not "Paused" or
// "Skipped", and a one-time one says what it waits for. Its notice has the amber clock and opens the routine it names
// by id. `waiting_for`, `routine_id` and the titles are the server's (scheduler.rs, sign_in_hold.rs, events.rs).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const store = { getItem: () => null, setItem() {}, removeItem() {} };
globalThis.localStorage ??= store;
globalThis.sessionStorage ??= store;

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { RoutineRow } from './src/components/RoutinesPanel';
  export * as rra from './src/routineRunAgain';
  export const row = (props) => renderToStaticMarkup(React.createElement(RoutineRow, props));
`);

const REASON = 'Claude was signed out, so this run waited for you to sign in again.';
// What the server sends once it held a run: that run is the newest, "skipped", and its time counts as the last run.
const held = { last_run_at: '2026-12-27T08:00:00Z', last_status: 'skipped', last_error: REASON };
const DAILY = { schedule: { type: 'daily', time: '08:00', tz: 'UTC' }, enabled: true, next_run_at: '2026-12-29T08:00:00Z' };
// A one-time routine is switched off when its time comes, held or not.
const ONCE = { schedule: { type: 'once', at: '2026-12-27T08:00:00Z', tz: 'UTC' }, enabled: false, next_run_at: null };
const routine = (over) => ({
  id: 'rt-1', kwant_id: 'k-1', channel_id: null, name: 'Report', instructions: 'Write the report.',
  last_run_at: null, last_status: null, last_error: null, created_at: '2026-12-01T08:00:00Z', ...over,
});
const plain = (html) => html.replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim();
/** The row as a person reads it: the badge next to its name (with its classes), the next-run line and all its words. */
const read = (over, waits) => {
  const html = m.row({ routine: routine(over), placeLabel: 'Direct chat', tick: 0, waits, onEdit() {}, onChanged() {} });
  const head = html.slice(html.indexOf('>Report</span>') + '>Report</span>'.length);
  const badge = /^<span([^>]*)>(.*?)<\/span><\/div>/.exec(head);
  return { badge: badge ? plain(badge[2]) : null, badgeTag: badge?.[1] ?? '', next: plain(/<p[^>]*data-routine-next[^>]*>(.*?)<\/p>/.exec(html)[1]), all: plain(html) };
};
const LINES = { sign_in: 'Runs when you sign in again', key: 'Runs when you update the key', unknown: 'Runs when its account works again', a_later_reason: 'Runs when its account works again' };
const noLastRun = (r) => assert.doesNotMatch(r.all, /last ran|skipped/i);

for (const [waiting_for, line] of Object.entries(LINES)) {
  test(`one-time, waiting for ${waiting_for}: “Waiting”, and when it runs`, () => {
    const r = read({ ...ONCE, ...held, waiting_for });
    assert.equal(r.badge, 'Waiting');
    assert.equal(r.next, line);
    assert.doesNotMatch(r.all, /Paused/);
    noLastRun(r);
  });
  test(`repeating, waiting for ${waiting_for}: “Waiting”, and its next time as always`, () => {
    const r = read({ ...DAILY, ...held, waiting_for });
    assert.equal(r.badge, 'Waiting');
    assert.match(r.next, /^Next \S/);
    assert.doesNotMatch(r.next, /Runs when/);
    noLastRun(r);
  });
}

test('the badge is amber, in the tone a waiting run has in History', () => {
  const { badge, badgeTag } = read({ ...ONCE, ...held, waiting_for: 'sign_in' });
  assert.equal(badge, 'Waiting');
  assert.match(badgeTag, /class="[^"]*\btext-warn\b/);
  assert.doesNotMatch(badgeTag, /#[0-9a-f]{3,8}\b/i);
});

test('waiting, but its newest run is a real one: that run stays in the line', () => {
  const ok = read({ ...DAILY, ...held, last_status: 'ok', last_error: null, waiting_for: 'key' });
  assert.equal(ok.badge, 'Waiting');
  assert.match(ok.next, /last ran .+, OK$/);
  const failed = read({ ...DAILY, ...held, last_status: 'error', last_error: 'the provider timed out', waiting_for: 'key' });
  assert.equal(failed.badge, 'Waiting');
  assert.match(failed.next, /last ran .+, failed$/);
});

test('guard: a run going now, or waiting for an approval, keeps its own badge', () => {
  const waits = { 'run-1': { routine_id: 'rt-1', waiting: true, approval_id: 'a-1' } };
  for (const kind of [ONCE, DAILY]) {
    const now = { ...kind, last_run_at: '2026-12-27T08:00:00Z', last_status: 'running', waiting_for: 'sign_in' };
    assert.equal(read(now).badge, 'Running');
    assert.equal(read(now, waits).badge, 'Waiting for you');
  }
});

test('guard: not waiting (no field, null or empty) reads as before', () => {
  for (const none of [{}, { waiting_for: null }, { waiting_for: '' }]) {
    const once = read({ ...ONCE, ...held, ...none });
    assert.equal(once.badge, 'Paused');
    assert.match(once.next, /^Paused · last ran .+, skipped$/);
    const daily = read({ ...DAILY, ...held, ...none });
    assert.equal(daily.badge, 'Skipped');
    assert.match(daily.next, /^Next .+ · last ran \S/);
  }
});

// ------------------------------------------------------------------ the notice
const notice = (end, over) => ({ kind: 'routine_failed', kwant_id: 'k-1', title: `Routine "Report" ${end}`, ...over });
const fails = { last_run_at: '2026-12-26T08:00:00Z', last_status: 'error', last_error: 'the provider timed out' };
/** Where Open routine lands, and whether it had to ask for the list of routines. */
const opens = async (n, list) => {
  let at = null;
  let asked = false;
  const deps = { openRoutines() {}, focusRoutine: (id, mode) => { at = [id, mode]; }, routines: async () => { asked = true; if (!list) throw new Error('offline'); return list; } };
  await m.rra.openFailedRoutine(n, deps);
  return { at, asked };
};

test('the notice of a waiting routine has the amber clock, whatever it waits for', () => {
  for (const waiting_for of Object.keys(LINES)) assert.equal(m.rra.noticeTone(notice('is waiting', { routine_id: 'rt-1', waiting_for })), 'warn', waiting_for);
  // The field decides, not the words of the title.
  assert.equal(m.rra.noticeTone(notice('waits for its account', { routine_id: 'rt-1', waiting_for: 'key' })), 'warn');
});

test('an older server’s waiting notice has the amber clock by its title', () => {
  assert.equal(m.rra.noticeTone(notice('is waiting')), 'warn');
});

test('guard: a failed routine’s notice is red, the other notices stay news', () => {
  assert.equal(m.rra.noticeTone(notice('failed', { routine_id: 'rt-1' })), 'bad');
  assert.equal(m.rra.noticeTone(notice('failed')), 'bad');
  assert.equal(m.rra.noticeTone({ kind: 'turn_finished', title: 'Done' }), 'news');
});

test('two routines with one name: a waiting notice opens the one it names, on History', async () => {
  const list = [routine({ id: 'rt-new', ...DAILY, ...held }), routine({ id: 'rt-old', ...ONCE, ...held, last_run_at: '2026-12-20T08:00:00Z' })];
  assert.deepEqual((await opens(notice('is waiting', { routine_id: 'rt-old', waiting_for: 'sign_in' }), list)).at, ['rt-old', 'history']);
});

test('two routines with one name: a failed notice opens the one it names, on Run now', async () => {
  const list = [routine({ id: 'rt-new', ...DAILY, ...fails }), routine({ id: 'rt-old', ...DAILY, ...fails, last_run_at: '2026-12-20T08:00:00Z' })];
  assert.deepEqual((await opens(notice('failed', { routine_id: 'rt-old' }), list)).at, ['rt-old', 'run']);
});

test('a notice with an id opens its routine also when the name changed or the list doesn’t load', async () => {
  const n = notice('is waiting', { routine_id: 'rt-1', waiting_for: 'key' });
  assert.deepEqual((await opens(n, [routine({ id: 'rt-1', name: 'Weekly report', ...DAILY, ...held })])).at, ['rt-1', 'history']);
  assert.deepEqual(await opens(n, null), { at: ['rt-1', 'history'], asked: false });
});

test('guard: an older server’s notice finds its routine by the name, as before', async () => {
  const list = [routine({ id: 'rt-else', name: 'Other', ...DAILY, ...held }), routine({ id: 'rt-1', ...DAILY, ...held, last_error: REASON }), routine({ id: 'rt-2', ...DAILY, ...fails })];
  for (const none of [{}, { routine_id: null, waiting_for: null }, { routine_id: '' }]) {
    assert.deepEqual(await opens(notice('is waiting', none), list), { at: ['rt-1', 'history'], asked: true });
    assert.deepEqual(await opens(notice('failed', none), list), { at: ['rt-2', 'run'], asked: true });
  }
});
