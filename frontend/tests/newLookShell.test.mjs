// new-look-shell B1 (autonomy/new-look-shell/brief.md, audit.md §4): the sidebar's five row kinds, one "+ New" menu,
// a resizable sidebar remembered per space, and full space names where a name is cut short.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} });
g.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
g.EventSource = class { addEventListener() {} removeEventListener() {} close() {} };

const m = await loadBundled(`
  export { Sidebar } from './src/components/Sidebar';
  export { NewMenu } from './src/components/NewMenu';
  export * from './src/sidebarWidth';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const act = async (fn) => { m.flushSync(fn); await new Promise((r) => setTimeout(r, 0)); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const key = (el, k) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key: k, bubbles: true }));

const space = (id, name = 'Default') => ({ id, name, icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } });
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const props = (over = {}) => ({
  space: space('spc_shell'), spaces: [space('spc_shell')], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop,
  onOpenSearch: noop, kwants: [bot('k1', 'Wren')], channels: [{ id: 'c1', name: 'general', space_id: 'spc_shell' }], teams: [], selectedId: '', isChannel: true,
  onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop,
  onCreateChannel: noop, ...over,
});
const doc = (over) => new DOMParser().parseFromString(`<body>${m.renderToStaticMarkup(h(m.Sidebar, props(over)))}</body>`, 'text/html');

// ---- width ----

test('sidebar width: clamped to 216–420, default 256, remembered per space, bad values ignored', () => {
  const store = new Map();
  const s = { getItem: (k) => (store.has(k) ? store.get(k) : null), setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
  assert.equal(m.readSidebarWidth('a', s), m.SIDEBAR_DEFAULT);
  assert.equal(m.saveSidebarWidth('a', 300.4, s), 300);
  assert.equal(m.readSidebarWidth('a', s), 300);
  assert.equal(m.readSidebarWidth('b', s), 256, 'another space keeps its own');
  assert.equal(m.saveSidebarWidth('a', 9999, s), m.SIDEBAR_MAX);
  assert.equal(m.saveSidebarWidth('a', 10, s), m.SIDEBAR_MIN);
  m.saveSidebarWidth('a', m.SIDEBAR_DEFAULT, s);
  assert.equal(store.has('kw.sidebar.width.a'), false, 'the default is stored as no value');
  store.set('kw.sidebar.width.c', 'wide');
  assert.equal(m.readSidebarWidth('c', s), 256);
  assert.equal(m.clampSidebarWidth(NaN), 256);
  const broken = { getItem() { throw new Error('denied'); }, setItem() { throw new Error('denied'); }, removeItem() {} };
  assert.equal(m.readSidebarWidth('a', broken), 256);
  assert.equal(m.saveSidebarWidth('a', 333, broken), 333, 'still applies until reload');
});

test('resize handle: a labelled separator; arrows step 16 px, Home/End jump, double click resets; saved per space', async () => {
  localStorage.clear();
  const { host, done } = await mount(h(m.Sidebar, props()));
  const aside = host.querySelector('aside');
  const grip = host.querySelector('[data-sidebar-resize]');
  assert.equal(grip.getAttribute('role'), 'separator');
  assert.equal(grip.getAttribute('aria-orientation'), 'vertical');
  assert.equal(grip.getAttribute('aria-label'), 'Resize the sidebar');
  assert.equal(grip.getAttribute('tabindex'), '0');
  assert.equal(grip.getAttribute('aria-valuenow'), '256');
  assert.equal(aside.style.width, '256px');
  await act(() => key(grip, 'ArrowRight'));
  assert.equal(grip.getAttribute('aria-valuenow'), '272');
  assert.equal(aside.style.width, '272px');
  assert.equal(localStorage.getItem('kw.sidebar.width.spc_shell'), '272');
  await act(() => key(grip, 'End'));
  assert.equal(grip.getAttribute('aria-valuenow'), String(m.SIDEBAR_MAX));
  await act(() => key(grip, 'Home'));
  assert.equal(grip.getAttribute('aria-valuenow'), String(m.SIDEBAR_MIN));
  await act(() => grip.dispatchEvent(new window.MouseEvent('dblclick', { bubbles: true })));
  assert.equal(grip.getAttribute('aria-valuenow'), '256');
  assert.equal(localStorage.getItem('kw.sidebar.width.spc_shell'), null);
  done();
});

test('the width follows the space: another space opens at its own remembered width', async () => {
  localStorage.clear();
  localStorage.setItem('kw.sidebar.width.spc_wide', '360');
  const { host, root, done } = await mount(h(m.Sidebar, props()));
  assert.equal(host.querySelector('aside').style.width, '256px');
  await act(() => root.render(h(m.Sidebar, props({ space: space('spc_wide'), spaces: [space('spc_wide')] }))));
  assert.equal(host.querySelector('aside').style.width, '360px');
  done();
});

test('phones: no resize handle and no fixed width (the sheet is full width)', () => {
  const d = doc({ phone: true });
  assert.equal(d.querySelector('[data-sidebar-resize]'), null);
  assert.equal(d.querySelector('aside')?.getAttribute('style') ?? null, null);
});

// ---- + New ----

test('one "+" per section heading, each named for its section, no counts on the headings', () => {
  const d = doc();
  const openers = [...d.querySelectorAll('[data-new-menu-opener]')];
  // new-look-layers 3: Pinned / Channels / Bots (home-1440), so Channels' + comes first
  assert.deepEqual(openers.map((b) => b.getAttribute('data-new-menu-opener')), ['Channels', 'Bots']);
  for (const b of openers) {
    assert.equal(b.getAttribute('aria-haspopup'), 'menu');
    assert.equal(b.getAttribute('aria-expanded'), 'false');
    assert.match(b.getAttribute('aria-label'), /^New in (Channels|Bots): bot, team or channel$/);
  }
  assert.doesNotMatch(d.body.textContent, /Bots \(|\+ Bot|\+ Team|\+ Channel/);
  const phone = doc({ phone: true, section: 'chats' });
  for (const b of phone.querySelectorAll('[data-new-menu-opener]')) assert.match(b.getAttribute('class'), /h-11 w-11/, '44 px on phones');
});

test('+ New menu: Bot, Team, Channel, Team from a template; arrows move, Esc closes and refocuses the +', async () => {
  const calls = [];
  const { host, done } = await mount(h(m.NewMenu, { section: 'Bots', onBot: () => calls.push('bot'), onTeam: () => calls.push('team'), onChannel: () => calls.push('channel') }));
  const opener = host.querySelector('[data-new-menu-opener]');
  await act(() => opener.click());
  assert.equal(opener.getAttribute('aria-expanded'), 'true');
  const menu = host.querySelector('[role="menu"]');
  assert.ok(menu);
  const items = [...menu.querySelectorAll('[role="menuitem"]')];
  assert.deepEqual(items.map((i) => i.textContent.trim()), ['Bot', 'Team', 'Channel', 'Team from a template']);
  assert.equal(document.activeElement, items[0], 'focus on the first item');
  await act(() => key(document.activeElement, 'ArrowDown'));
  assert.equal(document.activeElement, items[1]);
  await act(() => key(document.activeElement, 'End'));
  assert.equal(document.activeElement, items[3]);
  await act(() => key(document.activeElement, 'ArrowDown'));
  assert.equal(document.activeElement, items[0], 'wraps');
  await act(() => key(document.activeElement, 'Escape'));
  assert.equal(host.querySelector('[role="menu"]'), null);
  assert.equal(document.activeElement, opener);
  // Each item runs its action and closes
  for (const [sel, want] of [['bot', 'bot'], ['team', 'team'], ['channel', 'channel'], ['template', 'team']]) {
    await act(() => opener.click());
    await act(() => host.querySelector(`[data-new-item="${sel}"]`).click());
    assert.equal(calls.at(-1), want, sel);
    assert.equal(host.querySelector('[role="menu"]'), null);
  }
  // A click outside closes it
  await act(() => opener.click());
  await act(() => document.body.dispatchEvent(new window.MouseEvent('pointerdown', { bubbles: true })));
  assert.equal(host.querySelector('[role="menu"]'), null);
  done();
});

test('+ New menu: no Channel before the space has a bot (a channel needs one to answer)', async () => {
  const { host, done } = await mount(h(m.Sidebar, props({ kwants: [] })));
  const opener = host.querySelector('[data-new-menu-opener="Channels"]');
  await act(() => opener.click());
  assert.equal(host.querySelector('[data-new-item="channel"]'), null);
  assert.ok(host.querySelector('[data-new-item="bot"]'));
  done();
});

// ---- full names ----

test('a long space name keeps its full name in the tooltip and the accessible name', () => {
  const long = 'The very long space name that never fits';
  const desk = doc({ space: space('spc_long', long), spaces: [space('spc_long', long)] });
  assert.equal(desk.querySelector('h1').getAttribute('title'), long);
  const phone = doc({ phone: true, space: space('spc_long', long), spaces: [space('spc_long', long)] });
  const toggle = phone.querySelector(`button[aria-label="${long}: switch space"]`);
  assert.ok(toggle, 'the phone space toggle names the space in full');
  assert.equal(toggle.getAttribute('title'), long);
});

// ---- design check (Mira M1, M3, M4, N1) ----

test('new-look-layers 3: Channels sit above Bots (Pinned / Channels / Bots), both headings are h2, a rule before each', () => {
  const d = doc();
  const bots = d.querySelector('[data-bot-list]');
  const chans = d.querySelector('[data-chats-section="channels"]');
  assert.ok(bots && chans);
  assert.ok(chans.compareDocumentPosition(bots) & 4, 'Bots come after Channels');
  assert.equal(chans.querySelector('h2')?.textContent, 'Channels');
  assert.equal(bots.querySelector('h2')?.textContent, 'Bots');
  assert.equal(d.querySelectorAll('[data-group-rule]').length, 2);
  const sheet = doc({ phone: true });
  assert.equal(sheet.querySelectorAll('[data-group-rule]').length, 0, 'no rules on the phone');
});

test('a team lead is named in plain words after the name, hidden from screen readers (the row name says it)', () => {
  const team = { id: 't1', name: 'Kitchen', lead_kwant_id: 'k1', member_kwants: ['k1', 'k2'], space_id: 'spc_shell' };
  const d = doc({ kwants: [bot('k1', 'Wren'), bot('k2', 'Pike')], teams: [team] });
  const words = [...d.querySelectorAll('[data-lead-word]')];
  assert.equal(words.length, 1);
  assert.equal(words[0].textContent.trim(), '· lead');
  assert.equal(words[0].getAttribute('aria-hidden'), 'true');
  assert.match(words[0].getAttribute('class'), /text-meta/);
});

test('+ New menu items show the shared focus ring; the resize handle reads its width in pixels', async () => {
  const { host, done } = await mount(h(m.NewMenu, { section: 'Bots', onBot: noop, onTeam: noop }));
  await act(() => host.querySelector('[data-new-menu-opener]').click());
  for (const i of host.querySelectorAll('[role="menuitem"]')) {
    assert.match(i.className, /kw-focus/);
    assert.doesNotMatch(i.className, /focus-visible:outline-none/);
  }
  done();
  const grip = doc().querySelector('[data-sidebar-resize]');
  assert.equal(grip.getAttribute('aria-valuetext'), '256 pixels');
});
