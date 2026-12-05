// new-look-phone-tabs (B3, autonomy/new-look-phone-tabs/brief.md): the phone tab bar is Chats · Bots · Needs you ·
// Pinned · More. Needs you carries the only count; Chats and Bots add "+ New" (one sheet) to the top bar; Pinned holds
// the jar and the pages; More holds Space settings, the app settings pages and Help. Nothing Jar, Inbox or Space
// reached is lost. Real SpaceApp in jsdom at 390 px with a faked server. Made-up words only.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
/** The viewport width; the app's phone query is (max-width: 767px). */
let width = 390;
g.window.matchMedia = (q) => {
  const max = /max-width:\s*(\d+)px/.exec(q);
  return { matches: max ? width <= Number(max[1]) : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} };
};
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };

const bot = (id, name) => ({ id, name, title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const routes = {
  '/api/kwants': [bot('k1', 'Ada'), bot('k2', 'Lin')],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1', 'k2'], created_at: '' }],
  '/api/teams': [],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': { mission_board: true },
  // The board's own lists, empty (missions.ts wraps each in an object)
  '/api/missions': { missions: [] },
  '/api/tasks': { tasks: [] },
  '/api/risks': { risks: [] },
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  return json(u.pathname in routes ? routes[u.pathname] : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
const { React } = m;
const noop = () => {};
const settle = async (n = 40) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const space = { id: 'spc_default', name: 'Default', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };

const mounted = new Set();
afterEach(() => {
  for (const unmount of mounted) unmount();
  document.body.replaceChildren();
  width = 390;
});
/** SpaceApp's first load on `initialView` (what /s/<space>/<view> parses to). */
const open = async (initialView, initialTarget) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(React.createElement(m.SpaceApp, {
    space, spaces: [space], initialView, initialTarget, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await settle();
  const unmount = () => {
    if (!mounted.delete(unmount)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(unmount);
  return host;
};
/** The phone's sidebar list shows its tab bar ("Default sections"); a page covers the list and has none. */
// Booleans only: a failed assert on a jsdom node makes node:test print the whole document (gigabytes).
const tabBarEl = (host) => host.querySelector('[aria-label="Default sections"]');
const tabBar = (host) => !!tabBarEl(host);
const paneEl = (host) => host.querySelector('[data-main-pane]');
const pane = (host) => !!paneEl(host);
const boardEl = (host) => [...host.querySelectorAll('h2')].find((h) => h.textContent.trim() === 'Mission board');
const boardTitle = (host) => !!boardEl(host);
const backButton = (host) => host.querySelector('button[aria-label="Back to chats"]');
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

const tabs = (host) => [...tabBarEl(host).querySelectorAll('[data-tab]')].map((b) => b.textContent.trim().replace(/\d+$/, ''));
const tab = (host, id) => tabBarEl(host).querySelector(`[data-tab="${id}"]`);

test('B3: the phone tabs are Chats, Bots, Needs you, Pinned, More, and only Needs you can carry a count', async () => {
  const host = await open(undefined);
  assert.deepEqual(tabs(host), ['Chats', 'Bots', 'Needs you', 'Pinned', 'More']);
  for (const id of ['chats', 'bots', 'pinned', 'more']) assert.equal(!!tab(host, id).querySelector('[data-tab-badge]'), false, `${id} has no count`);
  const app = (await import('node:fs')).readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const block = app.slice(app.indexOf('const phoneTabs:'), app.indexOf('const guideBot ='));
  assert.equal((block.match(/badge:/g) ?? []).length, 1, 'one badge in the tab list');
});

test('B3: Chats and Bots show the working pill slot, + New and search in the top bar; Pinned and More have no + New', async () => {
  const host = await open(undefined);
  const top = () => host.querySelector('[data-phone-top]');
  assert.equal(!!top(), true);
  assert.equal(!!top().querySelector('[data-new-menu-opener]'), true, 'Chats: + New');
  assert.equal(!!top().querySelector('[data-phone-search]'), true, 'search');
  assert.equal(!!host.querySelector('[data-search-row]'), false, 'no search row under it');
  assert.equal(!!host.querySelector('[data-pinned-section]'), false, 'Pinned is a tab, not a section of Chats');
  await click(tab(host, 'bots'));
  assert.equal(!!top().querySelector('[data-new-menu-opener]'), true, 'Bots: + New');
  assert.equal(!!host.querySelector('[data-bot-list] [data-new-menu-opener]'), false, 'one + only');
  await click(tab(host, 'pinned'));
  assert.equal(!!top().querySelector('[data-new-menu-opener]'), false, 'Pinned: no + New');
  await click(tab(host, 'more'));
  assert.equal(!!top().querySelector('[data-new-menu-opener]'), false, 'More: no + New');
});

test('B3: + New opens one sheet with Bot, Team, Channel and Team from a template, over the tab bar', async () => {
  const host = await open(undefined);
  await click(host.querySelector('[data-phone-top] [data-new-menu-opener]'));
  const sheet = document.body.querySelector('[data-new-sheet]');
  assert.equal(!!sheet, true, 'the sheet is open');
  assert.equal(sheet.parentElement === document.body, true, 'portalled to the body, so it covers the tab bar');
  assert.match(sheet.className, /\bfixed\b/);
  assert.match(sheet.className, /z-\[61\]/);
  const items = [...sheet.querySelectorAll('[role="menuitem"]')].map((b) => b.getAttribute('data-new-item'));
  assert.deepEqual(items, ['bot', 'team', 'channel', 'template'], 'four rows; templates wait for the second step (Mira #1690 item 1)');
  for (const b of sheet.querySelectorAll('[role="menuitem"]')) assert.match(b.className, /\bmin-h-11\b/, '44 px rows');
  assert.equal(sheet.querySelectorAll('[role="menuitem"] svg.lucide-chevron-right').length, 4, 'each row has a chevron');
  await click(sheet.querySelector('button[aria-label="Close"]'));
  assert.equal(!!document.body.querySelector('[data-new-sheet]'), false, 'Close shuts it');
});

test('B3: a tap on the dimmed area behind + New closes the sheet and goes no further (Rigel #1690 round 2)', async () => {
  const host = await open(undefined);
  const path = window.location.pathname;
  await click(host.querySelector('[data-phone-top] [data-new-menu-opener]'));
  const scrim = document.body.querySelector('[data-new-sheet-scrim]');
  assert.equal(!!scrim, true, 'the scrim is there');
  // A real tap is pointerdown, then click on whatever is under the finger. pointerdown must not unmount the scrim,
  // or the click lands on the chat row under it.
  scrim.dispatchEvent(new window.Event('pointerdown', { bubbles: true }));
  await settle();
  assert.equal(!!document.body.querySelector('[data-new-sheet-scrim]'), true, 'pointerdown alone leaves the scrim to take the click');
  await click(document.body.querySelector('[data-new-sheet-scrim]'));
  assert.equal(!!document.body.querySelector('[data-new-sheet]'), false, 'the sheet is gone');
  assert.equal(!!document.body.querySelector('[data-new-sheet-scrim]'), false, 'the scrim is gone');
  assert.equal(window.location.pathname, path, 'the route is unchanged');
  assert.equal(pane(host), false, 'no chat opened');
  assert.equal(tabBar(host), true, 'still on the list with its tab bar');
});

test('B3: Pinned holds the Idea jar, Pocket apps, Routines and the pages; the jar opens with the tab bar under it', async () => {
  const host = await open(undefined);
  await click(tab(host, 'pinned'));
  assert.equal(tab(host, 'pinned').getAttribute('aria-current'), 'page');
  const tiles = [...host.querySelectorAll('[data-pinned-tile]')].map((t) => t.getAttribute('data-pinned-tile'));
  for (const t of ['jar', 'pocket', 'routines', 'missions', 'parallel']) assert.equal(tiles.includes(t), true, t);
  assert.equal(tiles.includes('dev'), false, 'Dev desk only with Dev mode');
  assert.match(host.textContent, /Dev desk joins here when Dev mode is on/);
  await click(host.querySelector('[data-pinned-tile="jar"]'));
  assert.equal(tabBar(host), true, 'the jar keeps the tab bar');
  assert.equal(tab(host, 'pinned').getAttribute('aria-current'), 'page');
  await click(tab(host, 'pinned'));
  assert.equal(!!host.querySelector('[data-pinned-tile="jar"]'), true, 'Pinned again goes back to the tiles');
});

test('B3: More holds Space settings, Settings, Appearance, Usage, Notifications, Show me around and This phone', async () => {
  const host = await open(undefined);
  await click(tab(host, 'more'));
  const rows = [...host.querySelectorAll('[data-more-row]')].map((r) => r.getAttribute('data-more-row'));
  for (const r of ['space-settings', 'settings', 'appearance', 'usage', 'notifications', 'show-me-around', 'this-phone']) assert.equal(rows.includes(r), true, r);
  for (const r of host.querySelectorAll('[data-more-row]')) assert.match(r.className, /\bmin-h-14\b/, '56 px rows (M4)');
});

test('B3: Needs you opens today’s Inbox page over the list', async () => {
  const host = await open(undefined);
  await click(tab(host, 'needs'));
  assert.equal(tabBar(host), false, 'the Inbox covers the list, as before');
  assert.equal(pane(host), true);
});

test('B3: the who-waits line names the bots with no number', async () => {
  const { waitLine } = await loadBundled(`export { waitLine } from './src/components/Sidebar';`);
  assert.equal(waitLine([]), '');
  assert.equal(waitLine(['Ann']), 'Ann is waiting for you');
  assert.equal(waitLine(['Ann', 'Cody', 'Eli']), 'Ann, Cody and Eli are waiting for you');
  assert.equal(waitLine(['Ann', 'Cody', 'Eli', 'Fay']), 'Ann, Cody and others are waiting for you');
  assert.doesNotMatch(waitLine(['A', 'B', 'C', 'D', 'E']), /\d/);
});
