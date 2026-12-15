// needs-you-one-count (autonomy/needs-you-one-count/brief.md, Mira's design.md): the sidebar said "Needs you 99+" while
// the page said "2 waiting on you". R1: one Needs you number everywhere (sidebar pill, phone tab badge, title, app
// badge), equal to the page's "N waiting on you", amber above 0 and nothing at 0; counts.needs_you when the server
// sends it, else the Needs you rows, never counts.badge. R2: the New tab counts unread rows only. R3: review items
// over 14 days old fold into one quiet "Older results to check · N" row that expands in place from ?older=1.
// R4: a failed hand-off a later run finished reads "Worked later" in Done. Real SpaceApp and InboxNew in jsdom
// with a faked server; fixtures are built from the shape only (made-up names), never from a real inbox.
// 0.12.6 main merge, Mira's decision A (design-check.md): since E1 (#1634) reviews sit in Needs you, so the one number
// is the Needs you list's rows (recent reviews and the batch card included); the Older row closes that list; Done
// counts Finished + Worked later, and its footer is "Finished work stays here for 7 days." on every server.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><head><title>kwant</title></head><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
let width = 1440;
// The marked tab icon draws through an Image (jsdom never loads it; the draw just waits).
g.Image = dom.window.Image;
g.window.matchMedia = (q) => {
  const max = /max-width:\s*(\d+)px/.exec(q);
  const min = /min-width:\s*(\d+)px/.exec(q);
  return { matches: max ? width <= Number(max[1]) : min ? width >= Number(min[1]) : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} };
};
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };
// The app badge (navigator.setAppBadge): record what it was set to.
const appBadge = [];
Object.defineProperty(g.navigator, 'setAppBadge', { value: async (n) => appBadge.push(n), configurable: true });
Object.defineProperty(g.navigator, 'clearAppBadge', { value: async () => appBadge.push(0), configurable: true });

// ---------- Fixtures (the live shape, made-up names) ----------

const NOW = '2026-12-09T12:00:00Z';
const daysAgo = (d) => new Date(Date.parse(NOW) - d * 86_400_000).toISOString();
const minsAgo = (m) => new Date(Date.parse(NOW) - m * 60_000).toISOString();
const link = (k) => ({ thread_id: null, channel_id: null, direct_kwant_id: k });
const reviewItem = (n, at, over = {}) => ({
  kind: 'review', id: `rev-${n}`, task_id: `task-${n}`, kwant_id: 'k-chef', kwant_name: 'HeadCook', title: `Plate ${n}`, summary: 'No required checks yet.',
  status: 'review', group: 'to_review', timestamp: at, unread: false, link: link('k-chef'), held_actions: [], one_tap: false, stale: null,
  sort_key: [3, 0, 0, 'HeadCook', `rev-${n}`], mission_id: null, project: null, in_review_since: at, round: { n: 1, max: 2 },
  verdict: { id: null, result: 'none', confidence: null, line: 'No required checks yet.', checker: null, checked_at: null, steps_run: 0, steps_total: 0 },
  risk: { level: 'low', reasons: [] }, criteria: [], criteria_summary: { met: 0, total: 0, not_met: 0, not_checked: 0 }, couldnt_verify: [],
  decisions: { total: 0, top: [] }, evidence: { checks: [], screenshots: [], pr: null }, previous_round: null, ...over,
});
/** The two real asks: a sign-in that waits and a failed hand-off. */
const ASK = { kind: 'stopped', id: 'ask-signin', kwant_id: 'k-pub', kwant_name: 'PressPrep', title: 'Sign in to the podcast host', summary: '', status: 'waiting',
  group: 'waiting_on_you', timestamp: minsAgo(90), unread: false, link: link('k-pub'), sort_key: [1, 0, 0, 'PressPrep', 'ask-signin'] };
const FAILED = { kind: 'delegation', id: 'd-browser', kwant_id: 'k-pub', kwant_name: 'PressPrep', title: 'The person says the browser is back', summary: 'Gave up after 3 tries.',
  status: 'failed', group: 'failed_or_stuck', timestamp: minsAgo(200), unread: false, link: link('k-pub'), sort_key: [2, 0, 0, 'PressPrep', 'd-browser'] };
const OLD_100 = Array.from({ length: 100 }, (_, n) => reviewItem(n + 1, daysAgo(20 + n / 10)));

/** An old server: no needs_you, no to_review_older; the 100 old seen reviews are listed and in the badge. */
const oldServer = () => ({
  now: NOW, since: daysAgo(7), last_seen: minsAgo(30), batch: null,
  counts: { waiting_on_you: 1, failed_or_stuck: 1, to_review: 100, finished: 0, badge: 102 },
  items: [ASK, FAILED, ...OLD_100].map((i) => ({ ...i })),
});
/** Vega's server: the 100 fold into counts.to_review_older; two recent reviews, one of them unread. */
const RECENT = [reviewItem('r1', minsAgo(40), { unread: true }), reviewItem('r2', daysAgo(3))];
const newServer = () => ({
  now: NOW, since: daysAgo(7), last_seen: minsAgo(30), batch: null,
  counts: { waiting_on_you: 1, failed_or_stuck: 1, to_review: 2, finished: 0, badge: 4, needs_you: 4, to_review_older: 100 },
  items: [ASK, FAILED, ...RECENT].map((i) => ({ ...i })),
});
/** Oleks's live shape on Vega's server: the 2 asks, no recent review, 29 finished, the 100 folded into Older. */
const FIN = Array.from({ length: 29 }, (_, n) => ({ kind: 'routine_run', id: `fin-${n + 1}`, kwant_id: 'k-chef', kwant_name: 'HeadCook', title: `Prep list ${n + 1}`,
  summary: 'Done.', status: 'completed', group: 'finished', timestamp: daysAgo(1 + n / 10), unread: false, link: link('k-chef'), sort_key: [4, 0, 0, 'HeadCook', `fin-${n + 1}`] }));
const liveServer = () => ({
  now: NOW, since: daysAgo(7), last_seen: minsAgo(30), batch: null,
  counts: { waiting_on_you: 1, failed_or_stuck: 1, to_review: 0, finished: 29, badge: 2, needs_you: 2, to_review_older: 100 },
  items: [ASK, FAILED, ...FIN].map((i) => ({ ...i })),
});
/** `?older=1`: everything, the older reviews each with older: true. */
const olderList = () => ({ ...newServer(), items: [...newServer().items, ...OLD_100.map((i) => ({ ...i, older: true }))] });
const emptyServer = () => ({ now: NOW, since: daysAgo(7), last_seen: minsAgo(30), batch: null, counts: { waiting_on_you: 0, failed_or_stuck: 0, to_review: 0, finished: 0, badge: 0, needs_you: 0, to_review_older: 0 }, items: [] });

// ---------- Faked server ----------

const bot = (id, name) => ({ id, name, title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
let inboxBody = newServer;
let olderFails = 0;
const olderCalls = [];
const awayBody = () => ({ since: daysAgo(7), last_seen: minsAgo(30), now: NOW, stuck_after_minutes: 30, waiting: [], finished: [], failed: [], unseen: { total: 102, waiting: 1, failed: 1, finished: 0 } });
const routes = {
  '/api/kwants': [bot('k-pub', 'PressPrep'), bot('k-chef', 'HeadCook')],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k-pub', 'k-chef'], created_at: '' }],
  '/api/teams': [],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': { mission_board: true },
  '/api/missions': { missions: [] },
  '/api/tasks': { tasks: [] },
  '/api/risks': { risks: [] },
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  if (u.pathname === '/api/inbox') {
    if (u.searchParams.get('older') === '1') {
      olderCalls.push(u.search);
      if (olderFails > 0) {
        olderFails--;
        return json({ error: 'boom' }, 500);
      }
      return json(olderList());
    }
    return json(inboxBody());
  }
  if (u.pathname === '/api/away') return json(awayBody());
  if (u.pathname === '/api/away/seen') return json({});
  return json(u.pathname in routes ? routes[u.pathname] : init?.method === 'PUT' || init?.method === 'POST' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export { InboxNew } from './src/components/InboxNew';
  export * as away from './src/doneAway';
  export * as store from './src/inboxStore';
  export { tabTitle } from './src/tabSignal';
`);
const { React, away: a, store: s } = m;
s.olderSource.get = async () => {
  const r = await g.fetch('/api/inbox?older=1');
  if (!r.ok) throw new Error('HTTP 500');
  return r.json();
};
const h = React.createElement;
const noop = () => {};
const settle = async (n = 40) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const space = { id: 'spc_default', name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };

const fetchOlder = async () => {
  const r = await g.fetch('/api/inbox?older=1');
  if (!r.ok) throw new Error('HTTP 500');
  return r.json();
};
const mounted = new Set();
afterEach(() => {
  s.olderSource.get = fetchOlder;
  for (const unmount of mounted) unmount();
  document.body.replaceChildren();
  width = 1440;
  inboxBody = newServer;
  olderFails = 0;
  olderCalls.length = 0;
  s.inboxStore.reset();
});
const mount = (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(el);
  const unmount = () => {
    if (!mounted.delete(unmount)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(unmount);
  return host;
};
/** SpaceApp after its first load, including the Inbox read (refreshAwayCount runs on a timer). */
const openApp = async (initialView, initialTarget) => {
  window.history.replaceState(null, '', '/s/spc_default');
  document.title = 'kwant';
  const host = mount(h(m.SpaceApp, { space, spaces: [space], initialView, initialTarget, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop }));
  await settle();
  // The app reads the Inbox on (re)connect; there is no socket here, so read it as that would.
  await s.loadInbox();
  await wait(20);
  await settle();
  return host;
};
// Booleans and strings only in asserts: a failed assert on a jsdom node prints the whole document.
const text = (el) => (el ? el.textContent.replace(/\s+/g, ' ').trim() : null);
const pill = (host) => host.querySelector('[data-needs-you-row] [data-inbox-pill]');
const phoneBadge = (host) => host.querySelector('[data-tab="needs"] [data-tab-badge]');
const waitingLine = (host) => text(host.querySelector('[data-inbox-new] h2 + p, [data-inbox-line]'));

// ---------- R1: one number ----------

test('R1 pure: the Needs you rows; an old server lists all 100 reviews (102), Vega\'s folds them (2); needs_you wins', () => {
  assert.equal(a.needsYouTotal(oldServer()), 102, 'old server: the list length, no client-side fold (decision A)');
  assert.equal(a.needsYouTotal({ ...oldServer(), counts: { ...oldServer().counts, badge: 999 } }), 102, 'never counts.badge');
  assert.equal(a.needsYouTotal(liveServer()), 2, 'live shape on the new server: the 2 asks');
  assert.equal(a.needsYouTotal(newServer()), 4, 'new server: counts.needs_you, the 2 recent reviews included');
  assert.equal(a.needsYouTotal({ ...newServer(), counts: { ...newServer().counts, needs_you: undefined } }), 4, 'computed from the rows: the same 4');
  assert.equal(a.needsYouTotal({ ...newServer(), counts: { ...newServer().counts, needs_you: 3 } }), 3, 'the server wins (a question past the list cap)');
  assert.equal(a.needsYouTotal(liveServer(), 1), 3, 'a proposed fact is a Needs you row too');
  const two = [reviewItem('b1', minsAgo(5), { verdict: { ...reviewItem(0, NOW).verdict, result: 'pass' } }), reviewItem('b2', minsAgo(6), { verdict: { ...reviewItem(0, NOW).verdict, result: 'pass' } })];
  const withBatch = { ...liveServer(), counts: { ...liveServer().counts, needs_you: undefined }, batch: { ids: ['rev-b1', 'rev-b2'], count: 2 }, batch_items: two };
  assert.equal(a.needsYouTotal(withBatch), 3, 'the Low risk batch card is one row');
  assert.equal(a.needsYouTotal({ ...withBatch, batch_items: two.slice(0, 1), batch: { ids: ['rev-b1'], count: 1 } }), 2, 'one item draws no card');
  assert.equal(a.needsYouTotal(null, 0, 4), 4, 'no Inbox list at all: what /api/away says waits');
  assert.equal(a.needsYouTotal(emptyServer()), 0);
  // The page's line says the same n
  assert.equal(a.unreadLine(liveServer(), Date.parse(NOW), 0, a.needsYouTotal(liveServer())), '2 waiting on you · nothing new since you looked');
  assert.equal(a.unreadLine(oldServer(), Date.parse(NOW), 0, a.needsYouTotal(oldServer())), '102 waiting on you · nothing new since you looked');
});

for (const [name, body, n, shown] of [
  ['live shape, new server', liveServer, 2, '2'],
  ['new server, 2 recent reviews', newServer, 4, '4'],
  ['old server (no needs_you, no fold)', oldServer, 102, '99+'],
]) {
  test(`R1 desktop, ${name}: sidebar pill = title = app badge = section = the page's "${n} waiting on you"; amber`, async () => {
    inboxBody = body;
    appBadge.length = 0;
    const host = await openApp({ kind: 'inbox', tab: 'new' });
    assert.equal(text(pill(host)), shown);
    assert.equal(pill(host).getAttribute('data-inbox-pill'), 'ask');
    assert.match(pill(host).getAttribute('class'), /bg-warn-soft text-warn/);
    assert.equal(host.querySelector('[data-needs-you-row]').getAttribute('aria-label'), `Needs you, ${n} waiting on you`);
    assert.equal(appBadge.at(-1), n, 'app badge');
    assert.match(text(host.querySelector('[data-section="needs"] h3')), new RegExp(`· ${n}$`), 'the section says the same n');
    if (body === newServer) assert.match(waitingLine(host), /^1 new since you last looked, /, 'one unread recent review: the line counts new');
    else assert.equal(waitingLine(host), `${n} waiting on you · nothing new since you looked`);
    if (body === liveServer) assert.equal(/99\+/.test(host.textContent), false, 'no 99+ anywhere');
  });
}

test('R1 the page line says the same 2 when nothing is unread (new server)', async () => {
  inboxBody = () => ({ ...newServer(), items: newServer().items.map((i) => ({ ...i, unread: false })) });
  const host = await openApp({ kind: 'inbox', tab: 'new' });
  assert.equal(waitingLine(host), '4 waiting on you · nothing new since you looked');
  assert.equal(text(pill(host)), '4');
});

test('R1 phone: the Needs you tab badge is 2, amber, "Needs you, 2 waiting on you"', async () => {
  width = 390;
  inboxBody = liveServer;
  const host = await openApp(undefined);
  const b = phoneBadge(host);
  assert.equal(text(b), '2');
  assert.equal(b.getAttribute('data-tone'), 'amber');
  assert.equal(host.querySelector('[data-tab="needs"]').getAttribute('aria-label'), 'Needs you, 2 waiting on you');
});

test('R1 at 0: no pill, grey hand, no label, plain title, no phone badge', async () => {
  inboxBody = emptyServer;
  const host = await openApp(undefined);
  assert.equal(pill(host), null);
  assert.equal(host.querySelector('[data-needs-you-row]').hasAttribute('aria-label'), false);
  assert.match(host.querySelector('[data-needs-you-row] svg.lucide-hand').getAttribute('class'), /text-zinc-500/);
  assert.equal(document.title, 'kwant');
  for (const u of mounted) u();
  width = 390;
  const phone = await openApp(undefined);
  assert.equal(phoneBadge(phone), null);
  assert.equal(phone.querySelector('[data-tab="needs"]').hasAttribute('aria-label'), false);
});

test('R1 the app counts with needsYouTotal, never the badge (source)', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const inboxCount = useMemo\(\(\) => needsYouTotal\(/);
  assert.equal(/inboxBadge|foldedInboxCount/.test(app), false);
  assert.match(app, /const tabNeedsYou = nudgesOn \? inboxCount : 0;/);
  assert.match(app, /setAppBadgeCount\(inboxCount\)/);
});

// ---------- R2: New = unread only ----------

test('R2 the Needs you tab counts unread rows only (1 of 4), calm, "Needs you, 1 unread", while Loose ends is open (M1); nothing at 0', async () => {
  const onPage = await openApp({ kind: 'inbox', tab: 'new' });
  assert.equal(onPage.querySelector('[data-inbox-tab="new"] [data-new-count]'), null, 'M1: on the page its header line carries the number');
  for (const u of mounted) u();
  const host = await openApp({ kind: 'inbox', tab: 'loose' });
  const tab = host.querySelector('[data-inbox-tab="new"]');
  assert.equal(text(tab.querySelector('[data-new-count]')), '1');
  assert.match(tab.querySelector('[data-new-count]').getAttribute('class'), /text-zinc-200/);
  assert.equal(/warn/.test(tab.querySelector('[data-new-count]').getAttribute('class')), false, 'amber is the Needs you number’s alone');
  assert.equal(tab.getAttribute('aria-label'), 'Needs you, 1 unread');
  assert.equal(a.unreadRows(newServer()), 1);
  assert.equal(a.unreadRows(oldServer()), 0, 'the 100 seen reviews are never New');
  for (const u of mounted) u();
  inboxBody = oldServer;
  const host2 = await openApp({ kind: 'inbox', tab: 'loose' });
  assert.equal(host2.querySelector('[data-inbox-tab="new"] [data-new-count]'), null);
  assert.equal(host2.querySelector('[data-inbox-tab="new"]').hasAttribute('aria-label'), false);
});

// ---------- R3: Older row ----------

async function mountInbox(data) {
  window.history.replaceState(null, '', '/inbox');
  s.inboxStore.reset();
  s.inboxStore.patch({ data });
  s.inboxSource.get = async () => newServer();
  const host = mount(h(m.InboxNew, { onOpen: noop, noLoad: true, wide: false, now: Date.parse(NOW) }));
  await settle();
  return host;
}

test('R3 (decision A) the Older row closes the Needs you list; title, count, line, closed; Done says · 29 and the one footer', async () => {
  const host = await mountInbox(liveServer());
  const row = host.querySelector('[data-older-row]');
  assert.equal(!!row, true);
  assert.equal(text(row.querySelector('.text-ui')), 'Older results to check · 100');
  assert.equal(row.getAttribute('aria-label'), 'Older results to check, 100');
  assert.equal(row.getAttribute('aria-expanded'), 'false');
  assert.equal(row.getAttribute('aria-controls'), 'older-list');
  assert.equal(text(host.querySelector(`#${row.getAttribute('aria-describedby')}`)), 'Over 14 days old. Kept until you check them.');
  const needs = host.querySelector('[data-section="needs"]');
  assert.match(text(needs.querySelector('h3')), /· 2$/, 'the backlog is not counted');
  const kinds = (sec) => [...sec.querySelectorAll('[data-row], [data-older-row], [data-done-footer]')].map((e) => (e.hasAttribute('data-row') ? 'row' : e.hasAttribute('data-older-row') ? 'older' : 'footer'));
  assert.deepEqual(kinds(needs), ['row', 'row', 'older'], 'the Older row is the last Needs you item');
  const done = host.querySelector('[data-section="done"]');
  assert.match(text(done.querySelector('h3')), /Done while you were away · 29$/);
  assert.equal(done.querySelector('[data-older-row]'), null);
  assert.equal(kinds(done).at(-1), 'footer');
  assert.equal(text(host.querySelector('[data-done-footer]')), 'Finished work stays here for 7 days.');
  assert.equal(host.querySelector('#older-list'), null, 'closed');
  assert.equal(/99\+/.test(host.textContent), false);
  for (const u of mounted) u();
  // With recent reviews, they come before it
  const recent = await mountInbox(newServer());
  assert.deepEqual(kinds(recent.querySelector('[data-section="needs"]')), ['row', 'row', 'row', 'row', 'older']);
});

test('R3 no Older row at 0 or on an old server; one footer on both servers', async () => {
  const zero = await mountInbox({ ...newServer(), counts: { ...newServer().counts, to_review_older: 0 } });
  assert.equal(zero.querySelector('[data-older-row]'), null);
  for (const u of mounted) u();
  const old = await mountInbox({ ...oldServer(), items: [...oldServer().items, { ...FIN[0] }] });
  assert.equal(old.querySelector('[data-older-row]'), null);
  assert.equal(text(old.querySelector('[data-done-footer]')), 'Finished work stays here for 7 days.');
});

test('R3 expands in place: loads ?older=1 once, lists 25 newest first, Show 25 more … Show 25 more (the real rest), focus to the first new row', async () => {
  const host = await mountInbox(newServer());
  const row = host.querySelector('[data-older-row]');
  await click(row);
  assert.deepEqual(olderCalls, ['?older=1']);
  assert.equal(row.getAttribute('aria-expanded'), 'true');
  const list = host.querySelector('#older-list');
  assert.equal(!!list, true);
  const ids = () => [...list.querySelectorAll('[data-row]')].map((e) => e.getAttribute('data-row'));
  assert.equal(ids().length, 25);
  assert.equal(ids()[0], 'rev-1', 'newest first');
  assert.equal(ids().includes('rev-r1'), false, 'the recent ones are not repeated');
  const more = () => list.querySelector('[data-older-more]');
  assert.equal(text(more()), 'Show 25 more');
  await click(more());
  assert.equal(ids().length, 50);
  assert.equal(document.activeElement?.getAttribute('data-option'), 'rev-26', 'focus on the first new row');
  await click(more());
  await click(more());
  assert.equal(ids().length, 100);
  assert.equal(more(), null);
  // Close and open again: no second fetch
  await click(row);
  assert.equal(host.querySelector('#older-list'), null);
  await click(row);
  assert.deepEqual(olderCalls, ['?older=1'], 'fetched once per page load');
});

test('R3 the last step names the real rest: 30 older → Show 5 more', async () => {
  const thirty = await mountInbox({ ...newServer(), counts: { ...newServer().counts, to_review_older: 30 } });
  s.olderSource.get = async () => ({ ...newServer(), items: OLD_100.slice(0, 30).map((i) => ({ ...i, older: true })) });
  await click(thirty.querySelector('[data-older-row]'));
  assert.equal(text(thirty.querySelector('[data-older-more]')), 'Show 5 more');
});

test('R3 loading says so (role=status); a failed load says it once with Try again (role=alert), which loads it', async () => {
  olderFails = 1;
  const host = await mountInbox(newServer());
  host.querySelector('[data-older-row]').dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await new Promise((r) => setTimeout(r, 0));
  const loading = host.querySelector('[data-older-loading]');
  if (loading) {
    assert.equal(loading.getAttribute('role'), 'status');
    assert.equal(text(loading), 'Loading older results');
  }
  await settle();
  const err = host.querySelector('[data-older-error]');
  assert.equal(!!err, true);
  assert.equal(err.getAttribute('role'), 'alert');
  assert.equal(text(err), 'Couldn’t load older results.Try again');
  await click(err.querySelector('[data-older-retry]'));
  assert.equal(host.querySelector('[data-older-error]'), null);
  assert.equal(host.querySelectorAll('#older-list [data-row]').length, 25);
});

test('R3 Refresh closes the row and re-reads the count; approving an older item removes it and lowers the count by 1', async () => {
  const host = await mountInbox(newServer());
  await click(host.querySelector('[data-older-row]'));
  assert.equal(!!host.querySelector('#older-list'), true);
  // Approve rev-1 (the store's own approve path), the server then says 99
  const item = s.inboxStore.get().older.items.find((i) => i.id === 'rev-1');
  const verified = [];
  const realFetch = g.fetch;
  g.fetch = g.window.fetch = async (url, init) => {
    if (String(url).includes('/verify')) {
      verified.push(String(url));
      return json({});
    }
    return realFetch(url, init);
  };
  inboxBody = () => ({ ...newServer(), counts: { ...newServer().counts, to_review_older: 99 } });
  s.inboxSource.get = async () => inboxBody();
  await s.approveOne({ ...item, one_tap: true, verdict: { ...item.verdict, id: 'v1', result: 'pass' } });
  await settle();
  g.fetch = g.window.fetch = realFetch;
  assert.equal(verified.length, 1);
  assert.equal(host.querySelector('[data-row="rev-1"]'), null, 'gone from the open list');
  assert.equal(host.querySelector('[data-older-row]').getAttribute('aria-label'), 'Older results to check, 99');
  // Refresh
  inboxBody = () => ({ ...newServer(), counts: { ...newServer().counts, to_review_older: 98 } });
  const refresh = [...host.querySelectorAll('button')].find((b) => text(b) === 'Refresh');
  await click(refresh);
  assert.equal(host.querySelector('#older-list'), null, 'closed');
  assert.equal(host.querySelector('[data-older-row]').getAttribute('aria-expanded'), 'false');
  assert.equal(host.querySelector('[data-older-row]').getAttribute('aria-label'), 'Older results to check, 98');
});

test('R3 the Older row: tokens only, kw-focus, 56 px on phone (52 from sm), 44 px chevron area, reduced motion on the chevron', () => {
  const src = readFileSync(new URL('../src/components/OlderResults.tsx', import.meta.url), 'utf8');
  assert.equal(/#[0-9a-fA-F]{3,8}\b/.test(src), false, 'no hex');
  for (const c of ['rounded-[14px] border border-hairline', 'kw-focus', 'min-h-[56px] sm:min-h-[52px]', 'h-11 w-11', 'hover:bg-raised', 'text-ink2', 'text-muted', 'motion-reduce:transition-none', 'duration-[160ms]', 'motion-reduce:animate-none'])
    assert.equal(src.includes(c), true, c);
});

// ---------- R4: Worked later ----------

test('R4 a failed hand-off a later run finished reads Worked later in Done, with both times, and no Retry', async () => {
  const data = newServer();
  data.items = data.items.filter((i) => i.id !== 'd-browser');
  data.items.push({ ...FAILED, group: 'finished', timestamp: '2026-12-09T09:48:00Z', worked_later: { at: '2026-12-09T11:02:00Z', kind: 'delegation', id: 'd-2', title: FAILED.title, link: link('k-pub') } });
  const host = await mountInbox(data);
  const row = host.querySelector('[data-section="done"] [data-row="d-browser"]');
  assert.equal(!!row, true);
  assert.equal(text(row.querySelector('[data-worked-later]')), 'Worked laterFailed at 9:48 AM. A later try finished at 11:02 AM.');
  assert.match(row.querySelector('[data-worked-later] .text-ok') ? 'ok' : '', /ok/);
  assert.equal([...row.querySelectorAll('button')].some((b) => /Retry|Try again/.test(text(b))), false);
  assert.equal(a.workedLaterLine({ timestamp: 'x', worked_later: {} }), 'Failed at first. A later try finished.');
  assert.equal(a.workedLaterLine({ timestamp: NOW }), null);
});

// ---------- R3 fix (Rigel's F1 and F2 on 0048a6fa7) ----------

/** InboxNew with the Older list open and rev-3 opened in the pane; `wide` picks desktop or phone. */
async function openOlderInPane(wide) {
  window.history.replaceState(null, '', '/inbox');
  s.inboxStore.reset();
  s.inboxStore.patch({ data: newServer() });
  const host = mount(h(m.InboxNew, { onOpen: noop, noLoad: true, wide, now: Date.parse(NOW) }));
  await settle();
  await click(host.querySelector('[data-older-row]'));
  await click(host.querySelector('#older-list [data-option="rev-3"]'));
  return host;
}

for (const wide of [true, false]) {
  test(`R3 approving an older result from its detail pane (${wide ? 'desktop' : 'phone'}) takes it out of the open list and lowers the count by 1 before the reload`, async () => {
    const host = await openOlderInPane(wide);
    assert.equal(s.inboxStore.get().selectedId, 'rev-3');
    // The reload hangs, so only the optimistic step can lower the count (F2).
    let answer;
    s.inboxSource.get = () => new Promise((r) => (answer = r));
    const realFetch = g.fetch;
    g.fetch = g.window.fetch = async (url, init) => (String(url).includes('/verify') ? json({}) : realFetch(url, init));
    await click(host.querySelector('[data-approve]'));
    await settle();
    g.fetch = g.window.fetch = realFetch;
    assert.equal(s.inboxStore.get().older.items.some((i) => i.id === 'rev-3'), false, 'gone from older.items');
    assert.equal(s.inboxStore.get().data.counts.to_review_older, 99, 'count lowered by 1 before the server answers');
    if (wide) {
      assert.equal(!!host.querySelector('#older-list [data-row="rev-3"]'), false, 'gone from the open list');
      assert.equal(host.querySelector('[data-older-row]').getAttribute('aria-label'), 'Older results to check, 99');
      assert.equal(s.inboxStore.get().selectedId, 'rev-4', 'the next Older row opens');
    }
    answer({ ...newServer(), counts: { ...newServer().counts, to_review_older: 99 } });
    await settle();
    assert.equal(s.inboxStore.get().older.items.some((i) => i.id === 'rev-3'), false, 'stays gone after the reload');
  });
}

test('R3 leaveInbox drops only Older rows; other rows wait for the reload as before', async () => {
  s.inboxStore.reset();
  s.inboxStore.patch({ data: newServer() });
  await s.loadOlder();
  const listed = s.inboxStore.get().data.items[0].id;
  s.leaveInbox(listed);
  assert.equal(s.inboxStore.get().data.items[0].id, listed, 'a listed row is untouched');
  assert.equal(s.inboxStore.get().data.counts.to_review_older, 100);
  s.leaveInbox('rev-1');
  assert.equal(s.inboxStore.get().older.items.some((i) => i.id === 'rev-1'), false);
  assert.equal(s.inboxStore.get().data.counts.to_review_older, 99);
});

test('R4 Worked later on another day says the day (Mira F1): "Failed on Dec 7 at 4:48 PM. A later try finished on Dec 8 at 9:10 AM."', () => {
  const now = Date.parse('2026-12-09T12:00:00Z');
  const sp = (t) => t.replace(/[\u202f\u00a0]/g, ' ');
  assert.equal(sp(a.workedLaterLine({ timestamp: '2026-12-07T16:48:00Z', worked_later: { at: '2026-12-08T09:10:00Z' } }, now)), 'Failed on Dec 7 at 4:48 PM. A later try finished on Dec 8 at 9:10 AM.');
  assert.equal(sp(a.workedLaterLine({ timestamp: '2026-12-09T09:48:00Z', worked_later: { at: '2026-12-09T11:02:00Z' } }, now)), 'Failed at 9:48 AM. A later try finished at 11:02 AM.');
});

test('R4 the Worked later line wraps to two lines on desktop too and carries the full text as a title (Rigel N6)', async () => {
  const data = newServer();
  data.items.push({ ...FAILED, group: 'finished', timestamp: '2026-12-07T16:48:00Z', worked_later: { at: '2026-12-08T09:10:00Z', kind: 'delegation', id: 'd-3', title: FAILED.title, link: link('k-pub') } });
  const host = await mountInbox(data);
  const line = host.querySelector('[data-worked-later-line]');
  assert.equal(!!line, true);
  assert.equal(line.className.includes('truncate'), false, 'not cut to one line');
  assert.equal(line.className.includes('line-clamp-2'), true);
  assert.equal(line.getAttribute('title').replace(/[\u202f\u00a0]/g, ' '), 'Failed on Dec 7 at 4:48 PM. A later try finished on Dec 8 at 9:10 AM.');
});

// ---------- needs-you-fyi-leaves (Mira's design-check.md §1/§2; Vega #1988 sends fyi / fyi_until) ----------

const fyiServer = (over) => {
  const data = newServer();
  data.items = [ASK, ...over].map((i) => ({ ...i }));
  return data;
};
const PASS = { id: 'v-p', result: 'pass', confidence: 'high', line: 'Looks right.', checker: null, checked_at: minsAgo(30), steps_run: 1, steps_total: 1 };

for (const [label, until, at] of [
  ['the same day', '2026-12-09T15:00:00Z', 'at 3:00 PM'],
  ['another day', '2026-12-10T09:10:00Z', 'on Dec 10 at 9:10 AM'],
]) {
  test(`FYI: a Needs you row with fyi_until says "For your information · moves to Done ${at}" (${label}), grey, Info, no chips`, async () => {
    const host = await mountInbox(fyiServer([reviewItem('f1', minsAgo(60), { fyi: true, fyi_until: until, round: { n: 2, max: 2 } })]));
    const row = host.querySelector('[data-row="rev-f1"]');
    assert.equal(!!row, true);
    const line = row.querySelector('[data-fyi-line]');
    assert.equal(text(line), `For your information · moves to Done ${at}`);
    const word = line.querySelector('[data-verdict-word]');
    assert.equal(word.className.includes('text-zinc-300') && word.className.includes('shrink-0'), true);
    assert.equal(/text-warn|holo/.test(row.querySelector('[data-row-status]').innerHTML), false, 'never amber or holo');
    assert.equal(/Low risk|Not checked yet|Round 2/.test(text(row)), false, 'no chips, no verdict word');
    const tail = line.querySelector('[data-fyi-until]');
    assert.equal(text(tail), `moves to Done ${at}`);
    // Mira's re-check Fix 1: below md the tail takes its own line (never cut); from md up it is one truncating line.
    assert.equal(['basis-full', 'md:basis-auto', 'pl-4', 'md:truncate'].every((c) => tail.classList.contains(c)) && !tail.classList.contains('truncate'), true);
    assert.equal(line.classList.contains('flex-wrap') && line.classList.contains('md:flex-nowrap'), true);
    assert.equal(line.querySelector('[aria-hidden="true"].hidden.md\\:inline')?.textContent, '·', 'the dot shows from md up only');
  });

  test(`FYI: a passed FYI row keeps the Pass word and its style: "Pass · moves to Done ${at}" (${label})`, async () => {
    const host = await mountInbox(fyiServer([reviewItem('f2', minsAgo(60), { fyi: true, fyi_until: until, verdict: PASS })]));
    const line = host.querySelector('[data-row="rev-f2"] [data-fyi-line]');
    assert.equal(text(line), `Pass · moves to Done ${at}`);
    assert.equal(text(line.querySelector('[data-fyi-until]')), `moves to Done ${at}`);
    assert.equal(line.querySelector('[data-verdict-word="pass"]').className.includes('text-ok'), true);
    assert.equal(/· high|Low risk/.test(text(host.querySelector('[data-row="rev-f2"]'))), false);
  });
}

test('FYI: without fyi_until the row stays as today (no guessing from fyi or "No required checks yet.")', async () => {
  const host = await mountInbox(fyiServer([reviewItem('n1', minsAgo(60)), reviewItem('n2', minsAgo(70), { fyi: true, fyi_until: null })]));
  for (const id of ['rev-n1', 'rev-n2']) {
    const row = host.querySelector(`[data-row="${id}"]`);
    assert.equal(!!row.querySelector('[data-fyi-line]'), false);
    assert.equal(/moves to Done|For your information/.test(text(row)), false);
    assert.equal(row.querySelector('[data-verdict-word]').getAttribute('data-verdict-word'), 'none');
    assert.match(text(row), /Low risk/);
  }
});

test('FYI: a finished FYI review in Done reads "Finished · for your information", ok-green, never Not checked yet or Low risk', async () => {
  const host = await mountInbox(fyiServer([reviewItem('d1', '2026-12-08T09:00:00Z', { group: 'finished', fyi: true, fyi_until: null, one_tap: false, batchable: false })]));
  const row = host.querySelector('[data-section="done"] [data-row="rev-d1"]');
  assert.equal(!!row, true);
  const line = row.querySelector('[data-fyi-done]');
  assert.equal(text(line), 'Finished · for your information');
  assert.equal(line.querySelector('[data-status-word]').className.includes('text-ok'), true);
  assert.equal(/Not checked yet|Low risk|holo/.test(row.innerHTML), false);
});
