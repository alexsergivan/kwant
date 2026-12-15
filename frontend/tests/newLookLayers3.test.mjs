// new-look-layers 3 (build-list row 3): the sidebar header (Hide sidebar), Pinned / Channels / Bots, and counts only
// from real data (decision 3): Routines enabled, Mission board open_missions_now, channel unread (#2064).
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { readFileSync } from 'node:fs';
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
// Routines and insights answer per test through this table; anything else is an empty list.
const answers = {};
g.fetch = async (url) => {
  const u = String(url);
  for (const [k, v] of Object.entries(answers)) if (u.includes(k)) return new Response(JSON.stringify(v), { status: 200, headers: { 'Content-Type': 'application/json' } });
  return new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { Sidebar } from './src/components/Sidebar';
  export * from './src/sidebarCounts';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};
const mounted = new Set();
after(() => { for (const d of mounted) d(); dom.window.close(); });
const act = async (fn) => { m.flushSync(fn); await new Promise((r) => setTimeout(r, 20)); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  await act(() => root.render(el));
  await act(() => {});
  const done = () => { if (!mounted.delete(done)) return; root.unmount(); host.remove(); };
  mounted.add(done);
  return { host, root, done };
};
const space = (id, name = 'Default') => ({ id, name, icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: null, counts: { bots: 0, ready_accounts: 0, unread: 0 } });
const bot = (id, name) => ({ id, name, title: 'Role', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const props = (over = {}) => ({
  space: space('spc_l3'), spaces: [space('spc_l3')], onSwitchSpace: noop, onCreateSpace: noop, onOpenSpaceSettings: noop, onOpenArchived: noop,
  onOpenSearch: noop, kwants: [bot('k1', 'Wren')], channels: [{ id: 'c1', name: 'general', space_id: 'spc_l3' }], teams: [], selectedId: '', isChannel: true,
  onSelectKwant: noop, onSelectChannel: noop, onSelectTeam: noop, onSummonKwant: noop, onCreateTeam: noop, onOpenInbox: noop, onOpenRoutines: noop,
  onCreateChannel: noop, missionBoard: true, onOpenMissions: noop, ...over,
});

test('counts helpers: only a positive number is a count; 99+; enabled routines; open missions', () => {
  assert.equal(m.shownCount(3), 3);
  for (const v of [0, -1, null, undefined, '4', NaN]) assert.equal(m.shownCount(v), null);
  assert.equal(m.countText(100), '99+');
  assert.equal(m.countText(7), '7');
  assert.equal(m.activeRoutines([{ enabled: true }, { enabled: false }, { enabled: true }]), 2);
  assert.equal(m.activeRoutines([{ enabled: false }]), null);
  assert.equal(m.activeRoutines({ error: 'x' }), null);
  assert.equal(m.openMissions({ open_missions_now: 3 }), 3);
  assert.equal(m.openMissions({ open_missions_now: null }), null, 'board off');
  assert.equal(m.openMissions({ verified_7d: 2 }), null, 'older server');
  assert.equal(m.channelUnread({ unread: 2 }), 2);
  assert.equal(m.channelUnread({}), null);
});

test('no data, no count: an older server leaves Mission board, Routines and channels bare', async () => {
  for (const k of Object.keys(answers)) delete answers[k];
  answers['/api/missions/insights'] = { verified_7d: 1 };
  const { host } = await mount(h(m.Sidebar, props()));
  assert.equal(host.querySelectorAll('[data-row-count]').length, 0);
});

test('real data: Mission board open, Routines active and an unread channel show right-aligned counts, read in words', async () => {
  answers['/api/missions/insights'] = { open_missions_now: 4 };
  answers['/api/routines'] = [{ id: 'r1', enabled: true }, { id: 'r2', enabled: true }, { id: 'r3', enabled: false }];
  const channels = [{ id: 'c1', name: 'general', space_id: 'spc_l3', unread: 0 }, { id: 'c2', name: 'launch', space_id: 'spc_l3', unread: 3 }];
  const { host } = await mount(h(m.Sidebar, props({ channels, space: space('spc_l3b'), spaces: [space('spc_l3b')] })));
  const ct = (k) => host.querySelector(`[data-row-count="${k}"]`);
  assert.equal(ct('missions')?.querySelector('[aria-hidden]')?.textContent, '4');
  assert.match(ct('missions').textContent, /, 4 open$/);
  assert.equal(ct('routines')?.querySelector('[aria-hidden]')?.textContent, '2');
  assert.equal(host.querySelectorAll('[data-row-count="unread"]').length, 1, 'general is read: no count');
  assert.match(ct('unread').closest('button').textContent, /launch3, 3 unread/);
  assert.match(ct('unread').getAttribute('class'), /ml-auto/);
});

test('the open channel shows no unread count', async () => {
  const channels = [{ id: 'c2', name: 'launch', space_id: 'spc_l3', unread: 3 }];
  const { host } = await mount(h(m.Sidebar, props({ channels, selectedId: 'c2', onChat: true, space: space('spc_l3c'), spaces: [space('spc_l3c')] })));
  assert.equal(host.querySelectorAll('[data-row-count="unread"]').length, 0);
});

test('header: Hide sidebar and the space gear are 32 px ghosts; Hide sidebar calls back; none on the phone', async () => {
  let hid = 0;
  const { host } = await mount(h(m.Sidebar, props({ onHideSidebar: () => hid++, space: space('spc_l3d'), spaces: [space('spc_l3d')] })));
  const hide = host.querySelector('[data-hide-sidebar]');
  assert.equal(hide?.getAttribute('aria-label'), 'Hide sidebar');
  assert.match(hide.getAttribute('class'), /w-8 h-8/);
  assert.match(host.querySelector('[data-space-settings-open]').getAttribute('class'), /w-8 h-8/);
  assert.ok(hide.compareDocumentPosition(host.querySelector('[data-space-settings-open]')) & 4, 'gear after Hide sidebar');
  await act(() => hide.click());
  assert.equal(hid, 1);
  const phone = await mount(h(m.Sidebar, props({ phone: true, space: space('spc_l3e'), spaces: [space('spc_l3e')] })));
  assert.equal(phone.host.querySelector('[data-hide-sidebar]'), null);
});

test('team rows end with the member count on desktop', async () => {
  const team = { id: 't1', name: 'Kitchen', lead_kwant_id: 'k1', member_kwants: ['k1', 'k2'], space_id: 'spc_l3' };
  const { host } = await mount(h(m.Sidebar, props({ kwants: [bot('k1', 'Wren'), bot('k2', 'Pike')], teams: [team], onManageTeam: noop, space: space('spc_l3f'), spaces: [space('spc_l3f')] })));
  const row = host.querySelector('[data-team-row="t1"]');
  assert.equal(row.querySelector('[data-row-count="members"]')?.textContent, '2');
  assert.ok(row.querySelector('[aria-label="Team settings for @Kitchen"]'), 'gear kept');
});

test('App: Hide sidebar closes the drawer and refocuses Show sidebar, else folds (remembered); open channels are read', async () => {
  const fs = await import('node:fs');
  const app = fs.readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const hideSidebar = \(\) => \{\s*if \(sideDrawer\) \{\s*setSideDrawer\(false\);\s*sideToggleRef\.current\?\.focus\(\);/);
  assert.match(app, /saveSideHidden\(true\)/);
  assert.match(app, /localStorage\.setItem\('kwant:sidebar-hidden', '1'\)/);
  assert.match(app, /sideHidden && !bandFolded \? saveSideHidden\(false\) : setSideDrawer/);
  assert.match(app, /onHideSidebar=\{isPhone \? undefined : hideSidebar\}/);
  assert.match(app, /currentChannel\.unread !== undefined \? currentChannel\.id : null/);
  assert.match(app, /\/api\/channels\/\$\{encodeURIComponent\(readChannelId\)\}\/read/);
  assert.match(app, /message_id: newestMessageId/);
});

test('qa-3 F2: mark-read waits for the channel’s own list, so the first POST carries message_id', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const readReady = readChannelId !== null && messagesLoadedFor === readChannelId && !messagesError;/);
  assert.match(app, /if \(!readChannelId \|\| !readReady\) return;/);
  assert.match(app, /\}, \[readChannelId, readReady, newestMessageId\]\);/);
});

test('design-check-3: the header buttons share a gap-1 group and the selected row count reads ink2', () => {
  const sb = readFileSync(new URL('../src/components/Sidebar.tsx', import.meta.url), 'utf8');
  assert.match(sb, /className="shrink-0 flex items-center gap-1" data-space-header-actions/);
  const css = readFileSync(new URL('../src/styles/layers.css', import.meta.url), 'utf8');
  assert.match(css, /\[aria-current='page'\] \[data-row-count\] \{\s*color: rgb\(var\(--kw-ink2-rgb\)\);/);
});

test('design-check-3 round 3: in the Mac app the space name is the menu toggle, so the header group stays 2 buttons', () => {
  const sb = readFileSync(new URL('../src/components/Sidebar.tsx', import.meta.url), 'utf8');
  const head = sb.slice(sb.indexOf('data-space-header>'), sb.indexOf('{(phone || macApp) && switcherOpen'));
  const group = head.slice(head.indexOf('data-space-header-actions'));
  // The group is Hide sidebar then the gear; no space-menu ghost in it.
  assert.doesNotMatch(group, /data-space-toggle/);
  assert.match(group, /data-hide-sidebar[\s\S]*data-space-settings-open/);
  // The h1 holds the toggle in the Mac app: truncated name, then ChevronDown 14 that turns and respects reduced motion.
  assert.match(head, /<h1 className="text-ui font-semibold text-zinc-50 min-w-0"[\s\S]{0,200}\{macApp \? \(\s*<button[\s\S]{0,60}data-space-toggle/);
  assert.match(head, /aria-label=\{`\$\{space\.name\}: space menu`\}\s*aria-haspopup="menu"\s*aria-expanded=\{switcherOpen\}/);
  assert.match(head, /<span className="truncate">\{space\.name\}<\/span>\s*<ChevronDown\s*size=\{14\}/);
  assert.match(head, /text-zinc-500 transition-transform motion-reduce:transition-none \$\{switcherOpen \? 'rotate-180' : ''\}/);
  assert.match(head, /: \(\s*<span className="block truncate">\{space\.name\}<\/span>/);
});
