// mac-link S3: the whole app. The Mac app's Choose bots opens `/?plugins=<server id>`; a Mac that shares something, goes
// offline or comes back changes the page, the open sheet and a waiting card by itself (`device_link_changed`), and a
// lost connection is followed by one more read. Real App in jsdom with a faked server. Made-up names.
import assert from 'node:assert/strict';
import test, { after, afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'CustomEvent', 'MutationObserver', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.matchMedia = g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.window.HTMLElement.prototype.scrollIntoView = function () {};
g.window.HTMLElement.prototype.scrollTo = function () {};
g.CSS ??= { escape: (s) => String(s) };
g.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
after(() => dom.window.close());

/** The live connections the app has open now. */
const streams = new Set();
class FakeStream {
  constructor(url) {
    this.url = String(url);
    this.readyState = 0;
    streams.add(this);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {
    this.readyState = 2;
    streams.delete(this);
  }
}
g.EventSource = g.window.EventSource = FakeStream;
const say = (type, data) => m.flushSync(() => streams.forEach((s) => s.onmessage?.({ data: JSON.stringify({ type, data }) })));
const openStreams = () => streams.forEach((s) => ((s.readyState = 1), s.onopen?.({})));

const counts = { bots: 2, ready_accounts: 1, unread: 0 };
const SPACE = { id: 'spc_default', name: 'Studio', icon: '🎮', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts };
const bot = (id, name) => ({ id, name, title: '', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const conn = (id, name) => ({ id: `mcp:${id}`, kind: 'mcp', name, detail: '', status: 'connected', status_detail: null, last_check: null, used_by: [{ id: 'k1', name: 'Ann' }], logins_stored: 'none', manage: '' });
const share = (id, name, over = {}) => ({ server_id: id, name, state: 'ready', problem: null, shared: true, approval: 'ask', tool_count: 12, ...over });
let online = true;
let shares = [];
let macReads = 0;
/** What the server says to an answered card. */
let answer = {};
const answered = [];
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
g.fetch = g.window.fetch = async (url, init) => {
  const { pathname } = new URL(String(url), 'http://localhost');
  const card = /^\/api\/approvals\/([^/]+)\/resolve$/.exec(pathname)?.[1];
  if (card) return answered.push([card, JSON.parse(init.body).decision]), json({ ticket_id: card, resolved: true, status: 'always_allowed', ...answer });
  if (init?.method && init.method !== 'GET') return json({});
  if (pathname === '/api/spaces') return json([SPACE]);
  if (pathname === '/api/kwants') return json([bot('k1', 'Ann'), bot('k2', 'Ben')]);
  if (pathname === '/api/channels') return json([{ id: 'ch1', name: 'general', kwant_ids: ['k1', 'k2'], created_at: '' }]);
  if (pathname === '/api/engines') return json([{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }]);
  if (pathname === '/api/settings') return json({ mission_board: true });
  if (pathname.endsWith('/mcp-servers')) return json({ server_ids: ['r1'] });
  if (pathname === '/api/connections') return json({ connections: [conn('gh', 'github'), ...shares.map((s) => conn(s.server_id, s.name))], counts: {}, vault: { status: 'ok' }, catalog: [] });
  if (pathname === '/api/device-link/devices') return (macReads += 1), json([{ id: 'd1', label: 'Oleks’s Mac', online, last_seen: null, shares: shares.map((s) => (online ? s : { ...s, state: 'offline' })) }]);
  return json([]);
};

const m = await loadBundled(`
  export { createElement } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { App } from './src/Shell';
  export { ModernApprovalCard } from './src/components/ModernApprovalCard';
`);

const mounted = new Set();
const mount = (el) => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  m.flushSync(() => root.render(el));
  mounted.add(() => (m.flushSync(() => root.unmount()), host.remove()));
  return host;
};
const start = (at) => {
  localStorage.clear();
  dom.window.history.replaceState(null, '', at);
  return mount(m.createElement(m.App, {}));
};
const leave = () => {
  for (const u of mounted) u();
  mounted.clear();
  document.body.replaceChildren();
};
afterEach(() => {
  leave();
  online = true;
  shares = [share('r1', 'Roblox_Studio')];
  answer = {};
  answered.length = 0;
});
shares = [share('r1', 'Roblox_Studio')];

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (what, get) => {
  const end = Date.now() + 5000;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) assert.fail(`waited 5 s, still missing: ${what}`);
    await wait(5);
  }
};
const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const pageOpen = () => document.querySelector('[data-connection="mcp:gh"]');
const sheet = () => document.querySelector('[data-server-bots-sheet]');
const status = () => text(document.querySelector('[data-device-group="d1"] [data-device-status]'));
const macRows = () => [...document.querySelectorAll('[data-mac-row] h3')].map(text);

test('S3 address: /?plugins=<server id> opens Plugins & MCPs with Choose bots for that server, once', async () => {
  start('/?plugins=r1');
  await until('Choose bots', sheet);
  assert.match(text(sheet().querySelector('h2')), /Choose bots for Roblox Studio/);
  assert.ok(pageOpen(), 'over the page');
  assert.equal(window.location.search, '', 'a reload doesn’t open it again');
  assert.match(window.location.pathname, /^\/s\/spc_default\//);
  const at = window.location.pathname;
  leave();
  start(at);
  await until('the page after a reload', pageOpen);
  await wait(60);
  assert.equal(!!sheet(), false, 'only the page');
});

test('S3 address: a server this kwant doesn’t know opens just the page, without an error', async () => {
  start('/?plugins=nope');
  await until('the page', pageOpen);
  await wait(60);
  assert.equal(!!sheet(), false);
  assert.equal(window.location.search, '');
  assert.doesNotMatch(text(document.body), /nope/);
});

test('S3 live: the Mac goes offline, comes back and shares one more thing; the page follows without a reload', async () => {
  start('/?plugins=nope');
  await until('the page', pageOpen);
  await until('Online', () => status() === 'Online');
  online = false;
  say('device_link_changed', { device_id: 'd1' });
  await until('Offline', () => status() === 'Offline');
  online = true;
  shares = [share('r1', 'Roblox_Studio'), share('b1', 'Blender')];
  say('device_link_changed', { device_id: 'd1' });
  await until('both rows', () => macRows().length === 2);
  assert.deepEqual(macRows(), ['Roblox Studio', 'Blender']);
  assert.equal(status(), 'Online');
  assert.equal(document.querySelectorAll('[data-connection="mcp:b1"]').length, 1, 'never in Connected too');
});

test('S3 live: a change made elsewhere reaches the open sheet', async () => {
  start('/?plugins=r1');
  const radio = (v) => sheet()?.querySelector(`input[type="radio"][value="${v}"]`);
  await until('the choice', () => radio('ask'));
  assert.equal(radio('ask').checked, true);
  shares = [share('r1', 'Roblox_Studio', { approval: 'bot' })];
  say('device_link_changed', { device_id: 'd1' });
  await until('the other choice', () => radio('bot').checked);
});

test('S3 live: after a lost connection the Macs are read once more', async () => {
  start('/?plugins=nope');
  await until('Online', () => status() === 'Online');
  openStreams();
  await wait(30);
  const before = macReads;
  online = false;
  const lost = [...streams];
  lost.forEach((s) => s.onerror?.({}));
  // The app opens a new one after about a second.
  await until('a new connection for each', () => streams.size === lost.length && lost.every((s) => !streams.has(s)));
  openStreams();
  await until('Offline, though no event came', () => status() === 'Offline');
  assert.equal(macReads - before, 1);
});

test('S3 live: a waiting card follows the Mac while it is open', async () => {
  start('/');
  await until('the app', () => document.querySelector('[data-rail-space]'));
  await until('the live connection', () => [...streams].some((s) => s.onmessage));
  const approval = { id: 'a1', tool_name: 'mcp__Roblox_Studio__start_playtest', details: { server: 'Roblox_Studio', tool: 'start_playtest', arguments: {}, kwant_name: 'Ann', device: { id: 'd1', label: 'Oleks’s Mac', online: true } } };
  const host = mount(m.createElement(m.ModernApprovalCard, { approval, onResolve: () => {} }));
  const allow = () => host.querySelector('[data-approval-allow]');
  await wait(30);
  assert.equal(allow().hasAttribute('aria-disabled'), false);
  online = false;
  say('device_link_changed', { device_id: 'd1' });
  await until('the line', () => host.querySelector('[data-approval-mac-offline]'));
  assert.equal(allow().getAttribute('aria-disabled'), 'true');
  online = true;
  say('device_link_changed', { device_id: 'd1' });
  await until('Allow once again', () => !allow().hasAttribute('aria-disabled'));
  assert.equal(!!host.querySelector('[data-approval-mac-offline]'), false);
});

// What the server puts on a live card (`mcp_runtime.rs`): `device_mark` is for the server alone.
const GRANT = { kind: 'app_tool', target: 'mcp__Roblox_Studio__start_playtest', label: 'using Roblox Studio: start playtest' };
const MARK = 'c0ffee5eed';
const asks = (id, details = {}) => say('ApprovalRequired', { id, tool_name: 'mcp__Roblox_Studio__start_playtest', details: { source: 'mcp', server: 'Roblox_Studio', tool: 'start_playtest', arguments: {}, kwant_id: 'k1', kwant_name: 'Ann', device: { id: 'd1', label: 'Oleks’s Mac', online: true }, device_mark: MARK, grant: GRANT, ...details } });
const always = () => [...document.querySelectorAll('button')].find((b) => /^Always allow/.test(b.getAttribute('aria-label') ?? text(b)));
const toasts = () => text(document.querySelector('[data-toast-host]'));
const inAnnsChat = async () => {
  start('/s/spc_default/b/k1');
  await until('the live connection', () => [...streams].some((s) => s.onmessage));
};
const press = async (id) => {
  const b = await until('Always allow', always);
  m.flushSync(() => b.click());
  await until('the answer', () => answered.some(([card]) => card === id));
  await until('the card to go', () => !always());
};

test('S3 answer: the Mac’s server changed while its card waited, so nothing was saved and the page doesn’t say it was', async () => {
  await inAnnsChat();
  asks('a1');
  answer = { resumed: 'new_turn' };
  await press('a1');
  await until('what happens next', () => /Card answered\s*Allowed. Ann is picking the work back up\./.test(toasts()));
  assert.doesNotMatch(toasts(), /won’t ask again/);
  // The bot asks again: the same words, another card
  asks('a2');
  await until('the new card', always);
  answer = {};
  await press('a2');
  await wait(30);
  assert.deepEqual(answered, [['a1', 'always_allow'], ['a2', 'always_allow']]);
  assert.doesNotMatch(toasts(), /won’t ask again/);
});

// A card about a server that isn't on a Mac, as the server sends it: without `device`.
const GITHUB = { server: 'github', tool: 'create_issue', device: undefined, device_mark: undefined, grant: { kind: 'app_tool', target: 'mcp__github__create_issue', label: 'using GitHub: create issue' } };

test('S3 answer: a server on a Mac took the name of the card’s server, so nothing was saved and the page doesn’t say it was', async () => {
  await inAnnsChat();
  asks('a1', GITHUB);
  answer = { resumed: 'new_turn' };
  await press('a1');
  await until('what happens next', () => /Card answered\s*Allowed. Ann is picking the work back up\./.test(toasts()));
  asks('a2', GITHUB);
  answer = {};
  await press('a2');
  await wait(30);
  assert.deepEqual(answered, [['a1', 'always_allow'], ['a2', 'always_allow']]);
  assert.doesNotMatch(toasts(), /won’t ask again|Always allowed/);
});

test('S3 answer: an Always allow the server did save is still said, on a Mac or not', async () => {
  await inAnnsChat();
  asks('a1');
  assert.doesNotMatch(document.body.innerHTML, new RegExp(MARK));
  answer = { grant_saved: GRANT };
  await press('a1');
  await until('the promise', () => /Always allowed\s*Ann won’t ask again before using start playtest/.test(toasts()));
  asks('a3', GITHUB);
  answer = { grant_saved: GITHUB.grant };
  await press('a3');
  await until('the promise', () => /Ann won’t ask again before opening an issue on GitHub/.test(toasts()));
});
