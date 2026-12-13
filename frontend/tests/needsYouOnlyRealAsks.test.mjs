// 30z (autonomy/needs-you-only-real-asks/brief.md, Mira's ux-pass-0931 fix #2): one finished routine run must not
// cry wolf. The Needs you row's pill and hand are amber only for real asks (ranks 1–2); with only rank 3–4 rows
// they are calm zinc (new-look-shell B1 replaced the pinned heading with that one row). The Inbox count folds a routine's run
// into its review item, as the list does, so the run counts once. Every test here fails on main bd7b7f0b.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { Sidebar } from './src/components/Sidebar';
  export { inboxCount, sectionItems } from './src/doneAway';
`);
const { React } = m;
const noop = () => {};
const NOW = Date.parse('2026-11-20T06:00:00Z');
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const space = { id: 'spc_default', name: 'Trailhead', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 }, approvals: 'on' };
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const kwants = [bot('lin', 'Lin'), bot('pix', 'Pixel'), bot('iri', 'Iris')];
const away = (kind, kwant_id, over = {}) => ({ kind, id: `${kind}-${kwant_id}`, kwant_id, kwant_name: kwant_id, title: 'Morning note', summary: '',
  status: 'completed', timestamp: at(3), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id }, ...over });
const render = (attention) => m.renderToStaticMarkup(React.createElement(m.Sidebar, {
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [{ id: 'c1', name: 'general', space_id: 'spc_default' }], teams: [], selectedId: null, isChannel: false,
  onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenNeedsYou: noop,
  busyKwants: {}, botStatus: {}, attention,
}));
// new-look-shell B1: the pinned block is gone; the desktop's one Needs you row says the same thing with its pill.
const row = (attention, inboxCount = 3) => new DOMParser().parseFromString(`<body>${m.renderToStaticMarkup(React.createElement(m.Sidebar, {
  space, spaces: [space], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop, onOpenSearch: noop,
  kwants, channels: [{ id: 'c1', name: 'general', space_id: 'spc_default' }], teams: [], selectedId: null, isChannel: false,
  onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenNeedsYou: noop,
  busyKwants: {}, botStatus: {}, attention, inboxCount,
}))}</body>`, 'text/html');

const review = { kwant: kwants[0], rank: 3, line: 'To review: Routine: Morning note', item: away('delegation', 'lin') };
const finished = { kwant: kwants[2], rank: 4, line: 'Finished: legend', item: away('delegation', 'iri') };
const ask = { kwant: kwants[1], rank: 1, line: 'Wants your OK', item: away('approval', 'pix', { status: 'waiting' }) };

// needs-you-one-count R1: the count is what waits on you (App counts only real asks), so the pill is amber whenever it shows.
test('only rank 3–4 bot lines: the pill still follows the count, amber; no pinned block', () => {
  const d = row([review, finished]);
  const pill = d.querySelector('[data-needs-you-row] [data-inbox-pill]');
  assert.equal(pill.getAttribute('data-inbox-pill'), 'ask');
  assert.match(pill.getAttribute('class'), /text-warn/);
  assert.equal(d.querySelector('[data-needs-attention]'), null);
});

test('one real ask turns the pill and the hand amber; the bots keep their own lines', () => {
  const d = row([ask, review, finished]);
  const pill = d.querySelector('[data-needs-you-row] [data-inbox-pill]');
  assert.equal(pill.getAttribute('data-inbox-pill'), 'ask');
  assert.match(pill.getAttribute('class'), /text-warn/);
  assert.match(d.querySelector('[data-needs-you-row] svg.lucide-hand').getAttribute('class'), /text-warn/);
  assert.equal(d.querySelectorAll('[data-pin-row]').length, 0);
  assert.equal(d.querySelectorAll('[data-bot-row="pix"]').length, 1, 'Pixel is listed once, in its own row');
  // A failed or stuck bot (rank 2) is a real ask too
  assert.equal(row([{ ...review, rank: 2, line: 'Failed: crawl' }]).querySelector('[data-inbox-pill]').getAttribute('data-inbox-pill'), 'ask');
});

// The Inbox after Run now on a read-only routine: its review item and the run it folds. The server's badge is
// unseen_total (1: the run) + review_listed (1) = 2.
const rev = { kind: 'review', id: 'rev-1', task_id: 'task-1', kwant_id: 'lin', kwant_name: 'Lin', title: 'Routine: Morning note', summary: '', status: 'pending',
  group: 'to_review', timestamp: at(2), unread: true, link: {}, held_actions: [] };
const run = { kind: 'routine_run', id: 'run-1', kwant_id: 'lin', kwant_name: 'Lin', title: 'Morning note', summary: '', status: 'completed',
  group: 'finished', timestamp: at(3), unread: true, link: {} };
const approval = { kind: 'approval', id: 'ap-1', kwant_id: 'pix', kwant_name: 'Pixel', title: 'Run a command', summary: '', status: 'waiting',
  group: 'waiting_on_you', timestamp: at(1), unread: true, link: {} };
const inbox = (items, badge) => ({ items, counts: { badge } });

test('Inbox count: a routine run folded into its review item counts once (1, not 2); a real approval adds 1', () => {
  assert.equal(m.sectionItems(inbox([rev, run], 2)).runFor['rev-1'].id, 'run-1', 'the list folds the run');
  assert.equal(m.inboxCount(inbox([rev, run], 2), { unseen: { total: 1 } }), 1);
  assert.equal(m.inboxCount(inbox([approval, rev, run], 3), { unseen: { total: 2 } }), 2);
  // Once the run is read it is no longer in unseen_total, so nothing more comes off
  assert.equal(m.inboxCount(inbox([rev, { ...run, unread: false }], 1), { unseen: { total: 0 } }), 1);
  // A run with no review item is not folded and keeps counting
  assert.equal(m.inboxCount(inbox([run], 1), { unseen: { total: 1 } }), 1);
  // Before the first fetch: today's fallback
  assert.equal(m.inboxCount(null, { unseen: { total: 3 } }, 1), 4);
  assert.equal(m.inboxCount(inbox([rev, run], 0), null), 0, 'never below 0');
});

test('App feeds one Needs you count to the sidebar and the phone tab bar; the Inbox page New tab gets the unread rows', () => {
  const src = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  // needs-you-one-count R1/R2
  assert.match(src, /const inboxCount = useMemo\(\(\) => needsYouTotal\(inboxState\.data,/);
  assert.doesNotMatch(src, /const inboxCount = inboxBadge\(|foldedInboxCount\(/);
  for (const use of [/inboxCount=\{inboxCount\}/, /count=\{inboxUnread\}/, /badge: inboxCount/]) assert.match(src, use);
});
