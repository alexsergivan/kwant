// waiting-routine-looks-waiting: a routine that waits for a sign-in or a key is not a failed one. Its notice opens
// that routine on History (never Run now, which can't work yet) and isn't red, and the reason in History is grey.
// The titles and sentences are the server's (src/server/sign_in_hold.rs).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const store = { getItem: () => null, setItem() {}, removeItem() {} };
globalThis.localStorage = store;
globalThis.sessionStorage = store;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export * as rra from './src/routineRunAgain';
  export { routineRunNote } from './src/spendStop';
  export { RunRow } from './src/components/RoutinesPanel';
`);
const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');

// What History says until 0.12.45.
const WAITS = [
  'Claude is signed out, so this routine is waiting. It runs once you sign in again.',
  'The Claude account "Work" is signed out, so this routine is waiting. It runs once you sign in again.',
  'The Claude key on this computer no longer works, so this routine is waiting. It runs once you update the key.',
];
// What it says since: the notice has a sentence of its own.
const WAITED = [
  'Claude was signed out, so this run waited for you to sign in again.',
  'The Claude account "Work" was signed out, so this run waited for you to sign in again.',
  'The Claude key on this computer no longer worked, so this run waited for you to update it.',
];
const SPENT = "spend_stopped: today's spending stop is reached (used 17k of 10k tokens)";
const EARLY = '2026-12-24T08:00:00Z';
const LATE = '2026-12-25T08:00:00Z';
const routine = (id, name, extra = {}) => ({
  id, kwant_id: 'k-1', channel_id: null, name, instructions: 'Write the report.', schedule: { type: 'daily', time: '08:00', tz: 'UTC' },
  enabled: true, next_run_at: null, last_run_at: null, last_status: null, last_error: null, created_at: EARLY, ...extra,
});
const waits = { last_status: 'skipped', last_error: WAITS[0] };
const fails = { last_status: 'error', last_error: 'the provider timed out' };
const notice = (name, end) => ({ kind: 'routine_failed', kwant_id: 'k-1', title: `Routine "${name}" ${end}` });
const pick = (title, list) => m.rra.routineOfNotice({ kwant_id: 'k-1', title }, list);

test('a waiting notice finds its routine, also with quotes in the name', () => {
  const list = [routine('rt-else', 'Report', { kwant_id: 'k-2' }), routine('rt-1', 'Report', waits), routine('rt-2', 'My "big" report', waits)];
  assert.equal(pick('Routine "Report" is waiting', list), 'rt-1');
  assert.equal(pick('Routine "My "big" report" is waiting', list), 'rt-2');
  assert.equal(pick('Routine "Gone" is waiting', list), null);
});

test('two routines with one name: a waiting notice takes the one that waits, newest first', () => {
  const failed = routine('rt-failed', 'Report', { ...fails, last_run_at: LATE });
  const waiting = routine('rt-waiting', 'Report', { ...waits, last_run_at: EARLY });
  // Skipped for another reason, and later: still not the one that waits.
  const spent = routine('rt-spent', 'Report', { last_status: 'skipped', last_error: SPENT, last_run_at: LATE });
  for (const list of [[failed, waiting, spent], [spent, waiting, failed]]) assert.equal(pick('Routine "Report" is waiting', list), 'rt-waiting');
  const newer = routine('rt-newer', 'Report', { ...waits, last_error: WAITS[2], last_run_at: LATE });
  assert.equal(pick('Routine "Report" is waiting', [waiting, newer]), 'rt-newer');
});

test('two routines with one name: also when History has today’s words', () => {
  for (const last_error of WAITED) {
    const waiting = routine('rt-waiting', 'Report', { ...waits, last_error, last_run_at: EARLY });
    const spent = routine('rt-spent', 'Report', { last_status: 'skipped', last_error: SPENT, last_run_at: LATE });
    assert.equal(pick('Routine "Report" is waiting', [spent, waiting]), 'rt-waiting');
  }
});

test('two routines with one name: a failed notice still takes the one that failed', () => {
  const failed = routine('rt-failed', 'Report', { ...fails, last_run_at: EARLY });
  const waiting = routine('rt-waiting', 'Report', { ...waits, last_run_at: LATE });
  for (const list of [[failed, waiting], [waiting, failed]]) assert.equal(pick('Routine "Report" failed', list), 'rt-failed');
});

test('a title that is neither failed nor waiting finds no routine', () => {
  const list = [routine('rt-1', 'Report', waits)];
  for (const t of ['Routine "Report" is waiting for you', 'Routine "Report" finished', 'Report is waiting', '', undefined]) assert.equal(pick(t, list), null, String(t));
});

test('Open routine on a waiting notice focuses History, never Run now', async () => {
  const did = [];
  const deps = { routines: async () => [routine('rt-1', 'Report', waits)], openRoutines: () => did.push('open'), focusRoutine: (id, mode) => did.push([id, mode]) };
  assert.equal(await m.rra.openFailedRoutine(notice('Report', 'is waiting'), deps), 'rt-1');
  assert.deepEqual(did, ['open', ['rt-1', 'history']]);
});

test('Open routine on a failed notice focuses Run now, also when the name says “is waiting”', async () => {
  const did = [];
  const deps = { routines: async () => [routine('rt-1', 'Report', fails), routine('rt-2', 'Who" is waiting', fails)], openRoutines: () => {}, focusRoutine: (id, mode) => did.push([id, mode]) };
  await m.rra.openFailedRoutine(notice('Report', 'failed'), deps);
  await m.rra.openFailedRoutine(notice('Who" is waiting', 'failed'), deps);
  assert.deepEqual(did, [['rt-1', 'run'], ['rt-2', 'run']]);
});

// With several active spaces the server puts `<space> · ` in front of the title (src/server/continuity.rs).
const inSpace = (space, name, end, inTitle = space) => ({ ...notice(name, end), title: `${inTitle} · Routine "${name}" ${end}`, space_name: space });
/** What a notice does: its tone, and where Open routine lands. */
const does = async (n, list) => {
  let at = null;
  await m.rra.openFailedRoutine(n, { routines: async () => list, openRoutines: () => {}, focusRoutine: (id, mode) => { at = [id, mode]; } });
  return { tone: m.rra.noticeTone(n), at };
};

test('a waiting notice with its space in front: not red, and History of the routine that waits', async () => {
  const list = [routine('rt-failed', 'Report', { ...fails, last_run_at: LATE }), routine('rt-1', 'Report', { ...waits, last_run_at: EARLY })];
  assert.deepEqual(await does(inSpace('Home', 'Report', 'is waiting'), list), { tone: 'warn', at: ['rt-1', 'history'] });
});

test('a failed notice with its space in front: red, and Run now of the routine that failed', async () => {
  const list = [routine('rt-waiting', 'Report', { ...waits, last_run_at: LATE }), routine('rt-1', 'Report', { ...fails, last_run_at: EARLY })];
  assert.deepEqual(await does(inSpace('Home', 'Report', 'failed'), list), { tone: 'bad', at: ['rt-1', 'run'] });
});

test('space and routine names with “ · ” in them', async () => {
  const list = [routine('rt-1', 'Sales · Report', waits), routine('rt-2', 'Report', waits)];
  assert.deepEqual(await does(inSpace('Home · Work', 'Sales · Report', 'is waiting'), list), { tone: 'warn', at: ['rt-1', 'history'] });
  assert.deepEqual(await does(inSpace('Home · Work', 'Sales · Report', 'failed'), list), { tone: 'bad', at: ['rt-1', 'run'] });
});

test('a space name with double spaces: the title has them flattened, space_name does not', async () => {
  const list = [routine('rt-1', 'Report', waits)];
  assert.deepEqual(await does(inSpace(' My  home \n office ', 'Report', 'is waiting', 'My home office'), list), { tone: 'warn', at: ['rt-1', 'history'] });
  assert.deepEqual(await does(inSpace(' My  home \n office ', 'Report', 'failed', 'My home office'), list), { tone: 'bad', at: ['rt-1', 'run'] });
});

test('one space (space_name, but not in the title) or no space_name: as without spaces', async () => {
  const list = [routine('rt-1', 'Report', waits), routine('rt-2', 'Home · Report', waits)];
  for (const space of [{ space_name: 'Home' }, { space_name: '' }, { space_name: undefined }, {}]) {
    assert.deepEqual(await does({ ...notice('Report', 'is waiting'), ...space }, list), { tone: 'warn', at: ['rt-1', 'history'] });
    assert.deepEqual(await does({ ...notice('Report', 'failed'), ...space }, list), { tone: 'bad', at: ['rt-1', 'run'] });
    assert.deepEqual(await does({ ...notice('Home · Report', 'is waiting'), ...space }, list), { tone: 'warn', at: ['rt-2', 'history'] });
  }
});

test('only the notice’s own space name comes off, and only once', () => {
  const list = [routine('rt-1', 'Report', waits)];
  const find = (title, space_name) => m.rra.routineOfNotice({ kwant_id: 'k-1', title, space_name }, list);
  for (const end of ['is waiting', 'failed']) {
    assert.equal(find(`Office · Routine "Report" ${end}`, 'Home'), null);
    assert.equal(find(`Office · Routine "Report" ${end}`, undefined), null);
    assert.equal(find(`Home · Home · Routine "Report" ${end}`, 'Home'), null);
  }
});

test('App hands the focus mode on to Routines', () => {
  const call = /openFailedRoutine\(n, \{[\s\S]*?\}\);/.exec(app)?.[0] ?? '';
  assert.ok(call.includes('focusRoutine: (id, mode) => setRoutineFocus({ id, mode, nonce: Date.now() })'), call);
});

test('History: the reason of a waiting run is grey, in the old words and in today’s', () => {
  for (const error of [...WAITS, ...WAITED]) {
    assert.deepEqual(m.routineRunNote({ status: 'skipped', error }), { text: error, quiet: true });
    const html = m.renderToStaticMarkup(m.React.createElement(m.RunRow, { routine: routine('rt-1', 'Report'), run: { id: 'run-1', routine_id: 'rt-1', trigger: 'schedule', status: 'skipped', error, started_at: LATE, finished_at: LATE } }));
    const cls = /<span class="(basis-full min-w-0 [^"]*)">/.exec(html)?.[1] ?? '';
    assert.match(cls, /text-zinc-400/);
    assert.doesNotMatch(cls, /text-bad/);
  }
});

test('History: any other reason keeps its colour', () => {
  const red = (status, error) => assert.deepEqual(m.routineRunNote({ status, error }), { text: error, quiet: false });
  red('error', 'the provider timed out');
  red('incomplete', 'Bash failed');
  red('skipped', 'the previous run was still going');
  // The sentence alone isn't enough: a run that failed stays red.
  red('error', WAITS[0]);
  red('error', WAITED[0]);
});

test('the notice’s tone: the amber clock for a waiting routine, bad for a failed one, news for the rest', () => {
  assert.equal(m.rra.noticeTone(notice('Report', 'is waiting')), 'warn');
  assert.equal(m.rra.noticeTone(notice('My "big" report', 'is waiting')), 'warn');
  assert.equal(m.rra.noticeTone(notice('Report', 'failed')), 'bad');
  assert.equal(m.rra.noticeTone(notice('Who" is waiting', 'failed')), 'bad');
  assert.equal(m.rra.noticeTone({ kind: 'turn_finished', title: 'Done' }), 'news');
  assert.ok(app.includes('showToast({ tone: noticeTone(n), title: n.title'), 'App uses it');
});

test('neither notice plays a sound', () => {
  const after = app.slice(app.indexOf('detail: n.body, action });'));
  assert.match(after.slice(0, 200), /^detail: n\.body, action \}\);\n\s*if \(n\.kind !== 'routine_failed'\) playSfx\('alert'\);\n\s*return;/);
});
