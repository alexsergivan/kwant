// no-bots-vs-load-failed (follow-up to home-bots-failed, found by Mira): while the bot list failed to load, Settings › Bots
// said "No bots yet… Make one" and the Connect-app sheet said the space "has no bots yet. Make one first". Both now say
// "Couldn’t load bots.", as the sidebar and New team do; a space that really has no bots keeps its words.
// Real SpaceApp in jsdom with a faked server, so the flag's whole way down is covered. Made-up names only.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.CSS ??= { escape: (x) => String(x).replace(/[^\w-]/g, (c) => '\\' + c) };
g.EventSource = g.window.EventSource = class {
  addEventListener() {}
  removeEventListener() {}
  close() {}
};
g.ResizeObserver = g.window.ResizeObserver = class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
const consoleError = console.error;
console.error = (...a) => {
  if (!/Failed to load initial data|act\(|not wrapped in act/.test(a.map(String).join(' '))) consoleError(...a);
};

const bot = (id, name) => ({ id, name, title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '', approvals_effective: 'ask' });
const bots = [bot('k1', 'Nell'), bot('k2', 'Orrin')];
const composio = (added) => ({ id: 'composio', kind: 'mcp', name: 'Composio', description: 'Apps.', optional: true, added, connection_id: added ? 'mcp:srv1' : null, enabled: added, can_connect: added, logins_stored: 'composio', warning: 'w', add: '/api/connections/composio' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
/** What /api/kwants answers: 'fail' (500 forever), 'empty' ([]) or 'bots'. */
let roster = 'bots';
g.fetch = g.window.fetch = async (url, init) => {
  const p = new URL(String(url), 'http://localhost').pathname;
  if (init?.method && init.method !== 'GET') return json({});
  if (p === '/api/kwants') return roster === 'fail' ? json({ error: 'internal error' }, 500) : json(roster === 'empty' ? [] : bots);
  if (p === '/api/channels') return json([{ id: 'ch1', name: 'general', kwant_ids: [], created_at: '' }]);
  if (p === '/api/engines') return json([{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }]);
  if (p === '/api/settings') return json({});
  if (p === '/api/automation-discovery') return json({ setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} });
  if (p === '/api/connections') return json({ connections: [], counts: {}, vault: { status: 'ok' }, catalog: [composio(false)] });
  return json([]);
};

const m = await loadBundled(`
  export { createElement } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export { ConnectSheet } from './src/components/AppsAccounts';
`);
const h = m.createElement;
const noop = () => {};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };

let unmount = noop;
afterEach(() => {
  unmount();
  unmount = noop;
  document.body.replaceChildren();
});
const mount = (el) => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  root.render(el);
  unmount = () => root.unmount();
  return host;
};
/** Waits (real time) until `ok()` holds; the first load's retries back off over a few seconds. */
const waitFor = async (ok, what, ms = 9000) => {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) assert.fail(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 25));
  }
};
const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').replace(/’/g, "'").trim();
const FAILED = "Couldn't load bots.";
const failedLines = (el) => [...(el?.querySelectorAll('[role="status"]') ?? [])].map(text).filter((t) => t === FAILED);

const openSettings = async (how, tab) => openView(how, { kind: 'settings', scope: 'space', tab });
const openView = async (how, initialView) => {
  roster = how;
  const host = mount(h(m.SpaceApp, {
    space, spaces: [space], initialView, initialTarget: null, onSwitchSpace: noop, onCreateSpace: noop,
    onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  // The list has settled: the sidebar says it failed, says there are none, or names a bot.
  const list = () => host.querySelector('[data-bot-list]');
  await waitFor(() => (how === 'fail' ? !!host.querySelector('[data-bots-failed]') : how === 'bots' ? text(list() ?? host).includes('Nell') : true), `the bot list (${how})`);
  if (how === 'empty') await new Promise((r) => setTimeout(r, 300));
};
const botsTab = async (how) => {
  await openSettings(how, 'bots');
  const el = () => document.querySelector('[data-space-settings]');
  await waitFor(() => /New bot/.test(text(el())), 'Settings › Bots');
  return el();
};
// plugins-page (#2215): app tiles and their Connect sheet live on the Plugins & MCPs page now.
const connectSheet = async (how) => {
  await openView(how, { kind: 'plugins' });
  const tile = () => document.querySelector('[data-app-tile="gmail"]:not([disabled])');
  await waitFor(() => !!tile(), 'the Gmail tile');
  tile().dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await waitFor(() => !!document.querySelector('[data-connect-sheet="gmail"]'), 'the Connect Gmail sheet');
  return document.querySelector('[data-connect-sheet="gmail"]');
};

test('Settings › Bots, the list failed to load: says so, with no "No bots yet", "0 bots" or "Make one"', async () => {
  const el = await botsTab('fail');
  assert.equal(failedLines(el).length, 1, 'one status line says the bots could not load');
  assert.doesNotMatch(text(el), /No bots yet|Make one|\b0 bots/);
});

test('Connect-app sheet, the list failed to load: says so, with no "has no bots yet" or "Make one"', async () => {
  const el = await connectSheet('fail');
  assert.equal(failedLines(el).length, 1, 'one status line says the bots could not load');
  assert.doesNotMatch(text(el), /has no bots|Make one|until you tick one/);
});

test('Connect-app sheet with Composio on, the list failed to load: never "No bot has it"', async () => {
  const api = { addComposio: noop, connect: noop, give: noop, botsWith: async () => [] };
  mount(h(m.ConnectSheet, { app: null, composio: composio(true), kwants: [], kwantsFailed: true, spaceName: 'Default', onClose: noop, onDone: noop, api, phone: false }));
  const sheet = () => document.querySelector('[data-connect-sheet]');
  await waitFor(() => sheet() && !/Checking which bots/.test(text(sheet())), 'the sheet');
  assert.equal(failedLines(sheet()).length, 1);
  assert.doesNotMatch(text(sheet()), /No bot has it|has no bots|Make one/);
});

test('a space that really has no bots reads as before in both places', async () => {
  const tab = await botsTab('empty');
  assert.match(text(tab), /0 bots in Default\. Only these can be picked to answer\./);
  assert.match(text(tab), /No bots yet\. New spaces start empty\. Make one, or import bots from another app\./);
  assert.equal(failedLines(tab).length, 0);
  unmount();
  document.body.replaceChildren();
  const sheet = await connectSheet('empty');
  assert.match(text(sheet), /Default has no bots yet\. Make one first, then come back\./);
  assert.equal(failedLines(sheet).length, 0);
});

test('a space with bots is unchanged in both places', async () => {
  const tab = await botsTab('bots');
  assert.match(text(tab), /2 bots in Default\. Only these can be picked to answer\./);
  assert.equal(!!tab.querySelector('[aria-label="Edit Nell"]'), true);
  assert.equal(failedLines(tab).length, 0);
  unmount();
  document.body.replaceChildren();
  const sheet = await connectSheet('bots');
  assert.match(text(sheet), /All 2 bots in Default get it, turned on\./);
  assert.equal(failedLines(sheet).length, 0);
});

test('bots on screen win over an old failure: the sheet still lists them', async () => {
  mount(h(m.ConnectSheet, { app: null, composio: composio(false), kwants: bots, kwantsFailed: true, spaceName: 'Default', onClose: noop, onDone: noop, phone: false }));
  const sheet = () => document.querySelector('[data-connect-sheet]');
  await waitFor(() => !!sheet(), 'the sheet');
  assert.match(text(sheet()), /All 2 bots in Default get it, turned on\./);
  assert.equal(failedLines(sheet()).length, 0);
});
