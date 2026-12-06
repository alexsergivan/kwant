// 36i sidebar-fewer-rows (Pixel): placeRows decides which pages sit at the top and which wait under a closed row.
// new-look-shell B1 renamed More to "All pages" and pins Mission board and Idea jar.
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

const store = new Map();
const mem = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
Object.defineProperty(globalThis, 'localStorage', { value: mem, configurable: true, writable: true });

const m = await loadBundled(`
  import React from 'react';
  import { renderToStaticMarkup } from 'react-dom/server.browser';
  import { Sidebar } from './src/components/Sidebar';
  export * from './src/sidebarRows';
  export const sidebar = (p) => renderToStaticMarkup(React.createElement(Sidebar, p));
`);
const noop = () => {};
const all = { missions: true, jar: true, parallel: true };

test('a fresh space: all three wait under More, in their order', () => {
  assert.deepEqual(m.placeRows({ present: all, used: [] }), { top: [], more: ['missions', 'jar', 'parallel'] });
});

test('a row opened before in this space moves up and stays up', () => {
  assert.deepEqual(m.placeRows({ present: all, used: ['parallel'] }), { top: ['parallel'], more: ['missions', 'jar'] });
  assert.deepEqual(m.placeRows({ present: all, used: new Set(['missions', 'jar', 'parallel']) }), { top: ['missions', 'jar', 'parallel'], more: [] });
});

test('live rows are at the top: jar takes ready, or the page open now', () => {
  assert.deepEqual(m.placeRows({ present: all, used: [], jarCount: 2 }).top, ['jar']);
  assert.deepEqual(m.placeRows({ present: all, used: [], active: { missions: true } }).top, ['missions']);
  assert.deepEqual(m.placeRows({ present: all, used: [], jarCount: 0 }).top, []);
});

test('Mission board off and phones: a row that is not there is in neither list', () => {
  assert.deepEqual(m.placeRows({ present: { jar: true, parallel: true }, used: ['missions'] }), { top: [], more: ['jar', 'parallel'] });
  // phone: the jar has its own tab
  assert.deepEqual(m.placeRows({ present: { missions: true, parallel: true }, used: [], jarCount: 3 }), { top: [], more: ['missions', 'parallel'] });
});

test('use is remembered per space, and broken storage is ignored', () => {
  store.clear();
  assert.deepEqual(m.markRowUsed('spc_a', 'parallel'), ['parallel']);
  assert.deepEqual(m.markRowUsed('spc_a', 'missions'), ['missions', 'parallel']);
  assert.deepEqual(m.markRowUsed('spc_a', 'missions'), ['missions', 'parallel']);
  assert.deepEqual(m.readUsedRows('spc_a'), ['missions', 'parallel']);
  assert.deepEqual(m.readUsedRows('spc_b'), [], 'another space starts fresh');
  store.set('kw.sidebar.used.spc_c', '{not json');
  assert.deepEqual(m.readUsedRows('spc_c'), []);
  store.set('kw.sidebar.used.spc_c', '["jar","nope"]');
  assert.deepEqual(m.readUsedRows('spc_c'), ['jar']);
  assert.deepEqual(m.readUsedRows('x', undefined), []);
});

const space = (id) => ({ id, name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } });
const props = (id, over = {}) => ({
  space: space(id), spaces: [space(id)], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants: [], channels: [], teams: [], selectedId: '', isChannel: true, onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop,
  onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop, onOpenParallel: noop, onOpenMissions: noop, missionBoard: true,
  onOpenIdeaJar: noop, onDropIdea: async () => {}, ...over,
});
const top = (html) => html.slice(html.indexOf('data-utility-rows'), html.indexOf('data-more-rows') > 0 ? html.indexOf('data-more-rows') : undefined);

// new-look-shell B1: the top is Search and the Needs you row, then "Pinned" (Mission board, Idea jar, Pocket apps,
// Routines, Dev desk, used pages), then "All pages" for the pages not pinned yet (Parallel Universe until first opened).
test('the sidebar: a fresh space shows Search, Needs you, Pinned with Mission board, Idea jar and Routines, and a closed All pages', () => {
  store.clear();
  const h = m.sidebar(props('spc_fresh'));
  for (const t of ['Search Default', 'data-needs-you-row', '>Pinned<', 'Mission board', 'Idea jar', '>Routines<', '>All pages<']) assert.match(h, new RegExp(t), t);
  assert.doesNotMatch(h, />Inbox</, 'one name: the Inbox row is the Needs you row');
  assert.ok(h.indexOf('data-needs-you-row') < h.indexOf('data-pinned-section'), 'Needs you above Pinned');
  assert.match(h, /<button type="button" aria-expanded="false" aria-controls="kw-sidebar-more"[^>]*data-more-toggle/);
  assert.match(h, /id="kw-sidebar-more" hidden=""/);
  assert.doesNotMatch(h, /Parallel Universe/, 'Parallel waits under All pages');
});

test('the sidebar: a used page moves into Pinned, and All pages goes when it holds nothing', () => {
  store.clear();
  let h = m.sidebar(props('spc_used'));
  assert.ok(top(h).indexOf('Mission board') > 0 && top(h).indexOf('Mission board') < top(h).indexOf('>Routines<'), 'Mission board above Routines, as before');
  assert.match(h, />All pages</);
  m.markRowUsed('spc_used', 'parallel');
  h = m.sidebar(props('spc_used'));
  for (const t of ['Mission board', 'Idea jar', 'Parallel Universe']) assert.match(h, new RegExp(t), t);
  assert.doesNotMatch(h, /data-more-toggle|>All pages</);
});

test('the sidebar: the jar with takes ready keeps its badge and its + quick-add in Pinned', () => {
  store.clear();
  const h = m.sidebar(props('spc_jar', { ideaJarCount: 3 }));
  assert.match(top(h), /data-idea-jar-row[\s\S]*Idea jar[\s\S]*data-jar-badge[^>]*>3[\s\S]*data-jar-add/);
  assert.match(h, />All pages</, 'Parallel Universe still waits');
});

test('the sidebar on a phone: no jar row, More holds Mission board and Parallel Universe, or is gone', () => {
  store.clear();
  const h = m.sidebar(props('spc_phone', { phone: true, ideaJarCount: 4 }));
  assert.doesNotMatch(h, /Idea jar/);
  assert.match(h, /data-more-toggle/);
  assert.doesNotMatch(m.sidebar(props('spc_phone', { phone: true, missionBoard: false, onOpenParallel: undefined })), /data-more-toggle/);
});
