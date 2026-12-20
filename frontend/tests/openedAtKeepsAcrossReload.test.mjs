// finished-seen-survives-reload (Pixel, Dec 20; follow-up from autonomy/statusbar-reads-row/impl.md:52-53).
// Brief: /home/maus/shared/ship-software-safely/autonomy/finished-seen-survives-reload/brief.md
// App.tsx's `openedAt` (when the person last opened each bot's chat) was in memory only, so after a reload every Done
// item in the look-back window came back as unread. It is now kept per space in this browser by src/openedAt.ts.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const chats = await loadBundled(`export { attentionRows } from './src/chatsTab';`);
// On main src/openedAt.ts doesn't exist: keep the load error so each test below fails with it, not the whole file.
let o = null;
let missing = null;
try {
  o = await loadBundled(`export { loadOpenedAt, saveOpenedAt, openedAtKey, OPENED_AT_DAYS } from './src/openedAt';`);
} catch (e) {
  missing = e;
}
const helper = () => {
  if (missing) assert.fail(`src/openedAt.ts can't be loaded: ${String(missing.message ?? missing).split('\n')[0]}`);
  return o;
};

const NOW = Date.parse('2026-12-20T02:00:00Z');
const MIN = 60_000;
const DAY = 24 * 60 * MIN;
const at = (min) => new Date(NOW - min * MIN).toISOString();

/** A localStorage stand-in. */
function fakeStore(init = {}) {
  const data = new Map(Object.entries(init));
  return {
    data,
    getItem: (k) => (data.has(k) ? data.get(k) : null),
    setItem: (k, v) => void data.set(k, String(v)),
  };
}

test('a saved map comes back after a reload (same store, same space)', () => {
  const { loadOpenedAt, saveOpenedAt, openedAtKey } = helper();
  const store = fakeStore();
  const map = { pub: NOW - 5 * MIN, yue: NOW - 2 * DAY };
  saveOpenedAt('spc_default', map, store, NOW);
  assert.equal(openedAtKey('spc_default'), 'kwant:opened-at:spc_default');
  assert.ok(store.data.has('kwant:opened-at:spc_default'), 'saved under kwant:opened-at:<spaceId>');
  assert.deepEqual(loadOpenedAt('spc_default', store, NOW + MIN), map);
  // Another space has its own key.
  assert.deepEqual(loadOpenedAt('spc_other', store, NOW), {});
});

test('entries over 7 days old drop on load and on save', () => {
  const { loadOpenedAt, saveOpenedAt, openedAtKey, OPENED_AT_DAYS } = helper();
  assert.equal(OPENED_AT_DAYS, 7);
  const store = fakeStore({ [openedAtKey('s')]: JSON.stringify({ fresh: NOW - 6 * DAY, edge: NOW - 7 * DAY, old: NOW - 7 * DAY - MIN }) });
  assert.deepEqual(loadOpenedAt('s', store, NOW), { fresh: NOW - 6 * DAY, edge: NOW - 7 * DAY });
  saveOpenedAt('s', { pub: NOW, gone: NOW - 30 * DAY }, store, NOW);
  assert.deepEqual(JSON.parse(store.getItem(openedAtKey('s'))), { fresh: NOW - 6 * DAY, edge: NOW - 7 * DAY, pub: NOW });
});

test('a corrupt value, a bad shape or no storage loads as {} (today\'s behaviour), and nothing throws', () => {
  const { loadOpenedAt, saveOpenedAt, openedAtKey } = helper();
  for (const raw of ['{not json', '[1,2]', 'null', '42', '"x"', JSON.stringify({ a: 'yesterday', b: null, c: -5, d: Number.MAX_VALUE * 0 })]) {
    assert.deepEqual(loadOpenedAt('s', fakeStore({ [openedAtKey('s')]: raw }), NOW), {}, `raw ${raw}`);
  }
  // Good entries next to bad ones stay.
  assert.deepEqual(loadOpenedAt('s', fakeStore({ [openedAtKey('s')]: JSON.stringify({ a: 'x', b: NOW - MIN }) }), NOW), { b: NOW - MIN });
  assert.deepEqual(loadOpenedAt('s', null, NOW), {});
  const throwing = { getItem() { throw new Error('blocked'); }, setItem() { throw new Error('full'); } };
  assert.deepEqual(loadOpenedAt('s', throwing, NOW), {});
  assert.doesNotThrow(() => saveOpenedAt('s', { a: NOW }, throwing, NOW));
  assert.doesNotThrow(() => saveOpenedAt('s', { a: NOW }, null, NOW));
  // A corrupt saved value is replaced by the next save.
  const store = fakeStore({ [openedAtKey('s')]: '{not json' });
  saveOpenedAt('s', { a: NOW }, store, NOW);
  assert.deepEqual(loadOpenedAt('s', store, NOW), { a: NOW });
});

test('a second tab never moves a bot\'s time back', () => {
  const { loadOpenedAt, saveOpenedAt } = helper();
  const store = fakeStore();
  saveOpenedAt('s', { pub: NOW - MIN }, store, NOW); // tab A opened PublishPrep a minute ago
  saveOpenedAt('s', { pub: NOW - 60 * MIN, yue: NOW - 2 * MIN }, store, NOW); // tab B, older view of PublishPrep
  assert.deepEqual(loadOpenedAt('s', store, NOW), { pub: NOW - MIN, yue: NOW - 2 * MIN });
});

test('after a reload, attentionRows with the loaded map treats a Done item opened after it finished as read', () => {
  const { loadOpenedAt, saveOpenedAt } = helper();
  const bot = (id) => ({ id, name: id });
  const kwants = [bot('pub'), bot('yue'), bot('studio')];
  const finished = (kwant_id, min) => ({ kind: 'finished', id: `f-${kwant_id}`, kwant_id, kwant_name: kwant_id, title: `Done by ${kwant_id}`,
    summary: '', status: 'finished', timestamp: at(min), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id } });
  // pub finished 30 min ago and was opened 10 min ago; yue was opened 60 min ago and finished after that; studio never opened.
  const done = [finished('pub', 30), finished('yue', 20), finished('studio', 15)];
  const store = fakeStore();
  saveOpenedAt('spc_default', { pub: NOW - 10 * MIN, yue: NOW - 60 * MIN }, store, NOW);
  const rank = (openedAt) => Object.fromEntries(chats.attentionRows({ kwants, needs: [], failed: [], finished: done, reviews: [], busy: {}, status: {}, openedAt, now: NOW })
    .map((r) => [r.kwant.id, r.rank]));
  const before = rank({}); // what a reload showed until now
  const after = rank(loadOpenedAt('spc_default', store, NOW));
  assert.equal(before.pub, before.studio, 'with no map, pub\'s Done item looks unread, like studio\'s');
  assert.notEqual(after.pub, before.pub, 'pub was opened after it finished: read, not a Finished row');
  assert.equal(after.yue, before.yue, 'yue finished after it was last opened: still unread');
  assert.equal(after.studio, before.studio, 'studio was never opened: still unread');
});

test('App.tsx starts openedAt from the saved map and saves it when it changes', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /import \{[^}]*\bloadOpenedAt\b[^}]*\bsaveOpenedAt\b[^}]*\} from '\.\/openedAt';/, 'App imports the helper');
  assert.match(app, /const \[openedAt, setOpenedAt\] = useState<Record<string, number>>\(\(\) => loadOpenedAt\(space\.id\)\);/, 'openedAt starts from the saved map');
  assert.doesNotMatch(app, /const \[openedAt, setOpenedAt\] = useState<Record<string, number>>\(\{\}\);/, 'not from {}');
  assert.match(app, /useEffect\(\(\) => saveOpenedAt\(space\.id, openedAt\), \[space\.id, openedAt\]\);/, 'saved on change');
});
