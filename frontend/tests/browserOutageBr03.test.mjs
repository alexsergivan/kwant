// browser-outage-self-heals BR-03 (Iris): a stop the browser outage caused is not a Needs-you item while the browser is
// down, its bot's and routine's rows say "Waiting for the browser", and once it's back it's one "Stopped" ask with Run
// again. Contract: autonomy/browser-outage-self-heals/brief.md, "Cause mark: its own slot". Fixture items only.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { Sidebar } from './src/components/Sidebar';
  import { StatusLine } from './src/components/StatusLine';
  import { RoutineRow } from './src/components/RoutinesPanel';
  export * from './src/browserOutage';
  export { setBrowserWaits } from './src/browserOutageStore';
  export { normalizeAway, itemLabel } from './src/away';
  export { askAction, askKind, askHint, asksHere, stripHeading, onStrip } from './src/askHere';
  export { needsYouRows, stuckLine } from './src/chatsTab';
  export { rowStatus } from './src/statusLine';
  export { STATUS_WORD } from './src/statusLine';
  export const sidebar = (props) => renderToStaticMarkup(React.createElement(Sidebar, props));
  export const routineRow = (props) => renderToStaticMarkup(React.createElement(RoutineRow, props));
  export const line = (props) => renderToStaticMarkup(React.createElement(StatusLine, props));
`);

const SEEN = '2026-12-07T13:00:00Z';
const run = (over = {}) => ({
  kind: 'routine_run', id: 'r1', kwant_id: 'k1', kwant_name: 'NewsScout', title: 'Munich Unlocked episode', summary: 'Sandbox browser is unavailable',
  status: 'error', timestamp: '2026-12-07T14:02:00Z', routine_id: 'rt1', link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, ...over,
});
const down = (over = {}) => run({ cause: 'browser_down', browser_down_since: '2026-12-07T14:02:00Z', ...over });
const back = (over = {}) => run({ cause: 'browser_down', browser_down_since: null, ...over });
const resp = (over = {}) => ({
  since: '2026-11-30T00:00:00Z', last_seen: SEEN, now: '2026-12-07T15:00:00Z', stuck_after_minutes: 30,
  waiting: [], failed: [], finished: [], unseen: { waiting: 0, failed: 0, finished: 0, total: 0 }, ...over,
});
const here = { direct: 'k1' };

test('BR-03: while the browser is down, the stop is not on the strip and adds nothing to the count', () => {
  const other = run({ id: 'r2', title: 'Daily digest', routine_id: 'rt2' });
  const r = m.normalizeAway(resp({ failed: [down(), other], waiting: [down({ kind: 'stopped', id: 's1', status: 'stopped' })],
    unseen: { waiting: 1, failed: 2, finished: 0, total: 3 } }));
  assert.deepEqual(r.failed.map((i) => i.id), ['r2']);
  assert.deepEqual(r.waiting.map((i) => i.id), []);
  assert.deepEqual(r.unseen, { waiting: 0, failed: 1, finished: 0, total: 1 });
  assert.deepEqual(r.browser_waiting.map((i) => i.id).sort(), ['r1', 's1']);
  const asks = m.asksHere([...r.waiting, ...r.failed], here);
  assert.deepEqual(asks.map((i) => i.id), ['r2'], 'only the unrelated failure is on the strip');
  assert.equal(m.stripHeading(asks), 'NewsScout needs you', 'not "2 things need you"');
  assert.deepEqual(m.needsYouRows(r.waiting, {}, new Set(['k1'])), [], 'no Needs-you row for the bot');
});

test('BR-03: an item seen before the outage count was taken lowers nothing it was not counted in', () => {
  const r = m.normalizeAway(resp({ failed: [down({ timestamp: '2026-12-07T12:00:00Z' })], unseen: { waiting: 0, failed: 0, finished: 0, total: 0 } }));
  assert.deepEqual(r.unseen, { waiting: 0, failed: 0, finished: 0, total: 0 });
  assert.equal(r.failed.length, 0);
});

test('BR-03: without the mark (an older server, or another cause) nothing changes, and the words are never read', () => {
  const plain = run({ summary: 'Sandbox browser is unavailable. Start Docker and restart the browser.' });
  const r = m.normalizeAway(resp({ failed: [plain], unseen: { waiting: 0, failed: 1, finished: 0, total: 1 } }));
  assert.deepEqual(r.failed.map((i) => i.id), ['r1']);
  assert.deepEqual(r.unseen.total, 1);
  assert.deepEqual(r.browser_waiting, []);
  assert.equal(m.askKind(plain, m.askAction(plain)), 'Failed', 'today’s word stays');
  assert.equal(m.itemLabel(plain).label, 'Routine failed');
  assert.equal(m.waitsForBrowser({ cause: 'reconnect', browser_down_since: '2026-12-07T14:02:00Z' }), false);
});

test('BR-03: once the browser is back, one "Stopped" item with the outage hint and the one Run again', () => {
  const item = back();
  const r = m.normalizeAway(resp({ failed: [item], unseen: { waiting: 0, failed: 1, finished: 0, total: 1 } }));
  assert.deepEqual(r.failed.map((i) => i.id), ['r1']);
  const asks = m.asksHere(r.failed, here);
  assert.equal(asks.length, 1);
  const action = m.askAction(item);
  assert.equal(action, 'run_again');
  assert.equal(m.askKind(item, action), 'Stopped');
  assert.equal(m.askHint(item, action, 'NewsScout', false), 'It stopped while the browser was down. Run again starts the routine again now.');
  assert.equal(m.askHint(item, action, 'NewsScout', true), m.OUTAGE_STOPPED_HINT);
  assert.deepEqual(m.itemLabel(item), { label: 'Stopped', tone: 'amber' }, 'plain amber chip, never red Routine failed');
  assert.deepEqual(m.itemLabel({ kind: 'delegation', status: 'stuck', cause: 'browser_down' }), { label: 'Stopped', tone: 'amber' });
  assert.deepEqual(m.itemLabel({ kind: 'delegation', status: 'completed', cause: 'browser_down' }).label, 'Handoff done');
});

test('BR-03: a resumed run leaves no item, so nothing shows', () => {
  const r = m.normalizeAway(resp());
  assert.equal(m.asksHere([...r.waiting, ...r.failed], here).length, 0);
});

test('BR-03: browserWaits lists the bots and routines held, and only those still down', () => {
  const w = m.browserWaits([down(), back({ id: 'r9', kwant_id: 'k9', routine_id: 'rt9' }), down({ id: 'd1', kind: 'delegation', kwant_id: 'k2', routine_id: null })]);
  assert.deepEqual([...w.bots].sort(), ['k1', 'k2']);
  assert.deepEqual([...w.routines], ['rt1']);
});

test('BR-03: only a flip of down_since refetches (older servers never)', () => {
  const last = new Map();
  assert.equal(m.downSinceFlipped(last, 't', { is_running: true }), false, 'no field: older server');
  assert.equal(m.downSinceFlipped(last, 't', { down_since: null }), false, 'first sight, up: nothing to do');
  assert.equal(m.downSinceFlipped(last, 't', { down_since: '2026-12-07T14:02:00Z' }), true, 'went down');
  assert.equal(m.downSinceFlipped(last, 't', { down_since: '2026-12-07T14:02:00Z' }), false, 'still down');
  assert.equal(m.downSinceFlipped(last, 't', { down_since: null }), true, 'back');
  assert.equal(m.downSinceFlipped(last, 'u', { down_since: '2026-12-07T14:02:00Z' }), true, 'first sight, down');
});

test('BR-03: back is down_since going null, even with is_running false (switch to Local Chrome, Lin #1855)', () => {
  const last = new Map();
  assert.equal(m.downSinceFlipped(last, 't', { is_running: false, down_since: '2026-12-07T14:02:00Z' }), true, 'down');
  assert.equal(m.downSinceFlipped(last, 't', { is_running: false, down_since: null }), true, 'back, VM not running');
  assert.equal(m.downSinceFlipped(last, 't', { is_running: true, down_since: null }), false, 'is_running alone changes nothing');
  // After back, the held run is a plain Stopped ask: no browser_down_since, so it is not held any more.
  assert.equal(m.waitsForBrowser({ cause: 'browser_down', browser_down_since: null }), false);
  assert.equal(m.stoppedByOutage({ cause: 'browser_down', browser_down_since: null }), true);
});

test('BR-03: the status word is amber "Waiting for the browser" with a clock, not live', () => {
  assert.equal(m.STATUS_WORD.resting, 'Waiting for the browser');
  const html = m.line({ kind: 'resting' });
  assert.match(html, /data-kind="resting"/);
  assert.match(html, />Waiting for the browser</);
  assert.doesNotMatch(html, /role="(status|alert)"|aria-live/);
});

const noop = () => {};
const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 1, ready_accounts: 1, unread: 0 } };
const bot = { id: 'k1', name: 'NewsScout', title: 'Researcher', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' };
const base = { space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants: [bot], channels: [], teams: [], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop,
  onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop };

test('BR-03: the bot’s sidebar row says "Waiting for the browser" while held, and its usual line after', () => {
  m.setBrowserWaits([down()]);
  const held = m.sidebar(base);
  assert.match(held, /data-kind="resting"/);
  assert.match(held, /NewsScout, Waiting for the browser/, 'the row’s name says it too');
  assert.doesNotMatch(held, /data-kind="stuck"/);
  m.setBrowserWaits([]);
  const after = m.sidebar(base);
  assert.doesNotMatch(after, /Waiting for the browser/);
});

test('BR-03: a live turn or an ask keeps its own line over the browser word', () => {
  m.setBrowserWaits([down()]);
  const working = m.sidebar({ ...base, busyKwants: { k1: 'Working on the digest' } });
  assert.doesNotMatch(working, /Waiting for the browser/);
  m.setBrowserWaits([]);
});

test('BR-03: the routine’s own row says "Waiting for the browser" instead of its failed badge while held', () => {
  const routine = { id: 'rt1', kwant_id: 'k1', channel_id: null, name: 'Munich Unlocked episode', instructions: 'Publish the episode',
    schedule: { type: 'daily', time: '09:00', tz: 'UTC' }, enabled: true, next_run_at: null, last_run_at: '2026-12-07T14:02:00Z',
    last_status: 'error', last_error: 'Sandbox browser is unavailable', created_at: '2026-10-20T08:00:00Z' };
  const props = { routine, placeLabel: 'Direct chat', tick: 0, onEdit: noop, onChanged: noop };
  m.setBrowserWaits([down()]);
  const held = m.routineRow(props);
  assert.match(held, /data-routine-browser-wait/);
  assert.match(held, />Waiting for the browser</);
  assert.match(held, /text-warn/);
  assert.doesNotMatch(held, /Sandbox browser is unavailable/, 'no raw reason on the row');
  m.setBrowserWaits([]);
  assert.doesNotMatch(m.routineRow(props), /data-routine-browser-wait/, 'back: its usual badge');
  m.setBrowserWaits([down({ routine_id: 'other' })]);
  assert.doesNotMatch(m.routineRow(props), /data-routine-browser-wait/, 'another routine’s wait');
  m.setBrowserWaits([]);
});

// Mira's design check on #1846 (design-check-1846.md): D1 and D2.
const stoppedRoutine = { id: 'rt1', kwant_id: 'k1', channel_id: null, name: 'Munich Unlocked episode', instructions: 'Publish the episode',
  schedule: { type: 'daily', time: '09:00', tz: 'UTC' }, enabled: true, next_run_at: null, last_run_at: '2026-12-07T14:02:00Z',
  last_status: 'error', last_error: 'Sandbox browser is unavailable', created_at: '2026-10-20T08:00:00Z' };

test('D1 (#1846): browser back, a marked run: the routine row says amber Stopped, never Failed', () => {
  const props = { routine: stoppedRoutine, placeLabel: 'Direct chat', tick: 0, onEdit: noop, onChanged: noop };
  m.setBrowserWaits([back()]);
  const row = m.routineRow(props);
  assert.match(row, /data-routine-browser-stopped/);
  assert.match(row, />Stopped</);
  assert.match(row, /text-warn/);
  assert.doesNotMatch(row, /Failed/);
  assert.doesNotMatch(row, /data-routine-browser-wait/, 'not waiting: the browser is back');
  assert.doesNotMatch(row, /Sandbox browser is unavailable/);
  m.setBrowserWaits([]);
  assert.doesNotMatch(m.routineRow(props), /data-routine-browser-stopped/, 'cleared: its real last status');
  m.setBrowserWaits([back(), run({ id: 'r9', timestamp: '2026-12-07T16:00:00Z' })]);
  assert.doesNotMatch(m.routineRow(props), /data-routine-browser-stopped/, 'a newer unmarked run wins');
  m.setBrowserWaits([back()]);
  assert.doesNotMatch(m.routineRow({ ...props, routine: { ...stoppedRoutine, last_status: 'ok', last_error: null } }), /data-routine-browser-stopped/, 'Run again succeeded');
  m.setBrowserWaits([]);
});

test('D1 (#1846): browserWaits lists stopped only for a marked, back, non-ok newest run', () => {
  assert.deepEqual([...m.browserWaits([back()]).stopped], ['rt1']);
  assert.deepEqual([...m.browserWaits([down()]).stopped], [], 'still down: waiting, not stopped');
  assert.deepEqual([...m.browserWaits([back({ status: 'ok' })]).stopped], []);
  assert.deepEqual([...m.browserWaits([run()]).stopped], [], 'no mark');
});

test('D2 (#1846): the rank-2 line for a marked routine_run reads "Stopped: …" in amber, never rose', () => {
  const { stuckLine } = m;
  assert.equal(stuckLine(back()), 'Stopped: Munich Unlocked episode');
  assert.equal(stuckLine(run()), 'Routine failed: Munich Unlocked episode', 'unmarked: as today');
  assert.equal(stuckLine(back({ status: 'stuck' })), 'Stopped: Munich Unlocked episode', 'never Stuck');
  const sl = m.rowStatus({ busyLine: 'Stopped: Munich Unlocked episode', warn: false, asked: false, attRank: 2, attLine: true, attStopped: true, status: 'available' });
  assert.deepEqual(sl, { kind: 'waiting', word: 'Stopped', detail: 'Munich Unlocked episode' });
  const html = m.sidebar({ ...base, attention: [{ kwant: bot, rank: 2, line: stuckLine(back()), item: back() }] });
  assert.match(html, /data-kind="waiting"/);
  assert.match(html, />Stopped</);
  assert.doesNotMatch(html, /Routine failed/);
  assert.doesNotMatch(html, /data-kind="stuck"/);
  const old = m.sidebar({ ...base, attention: [{ kwant: bot, rank: 2, line: stuckLine(run()), item: run() }] });
  assert.match(old, /data-kind="stuck"/, 'unmarked: Stuck as today');
});
