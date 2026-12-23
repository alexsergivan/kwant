// screen-control-s4b, from Rigel's QA of #2660: "Open Settings" from a bot puts the focus on the screen switch once.
// Coming back to General later, or the row being drawn anew, must not take the focus again. In the real app, made-up names.
import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'Image', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.CSS ??= { escape: (v) => String(v) };
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
// The panel's terminal and browser would open a real one
g.WebSocket = g.window.WebSocket = class extends FakeEvents { send() {} };

const bot = (id, name) => ({ id, name, title: 'Helper', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const SCREEN = {
  available: true, reason: null, os: null, enabled: false, bots_on: [],
  helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null },
  permissions: { accessibility: 'granted', screen_recording: 'granted' },
};
let screen;
let mode;
const routes = {
  '/api/kwants': () => [bot('k1', 'Mia')],
  '/api/channels': () => [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }],
  '/api/teams': () => [],
  '/api/turns': () => ({ turns: [] }),
  '/api/away': () => ({ unseen: { total: 0 }, items: [], groups: {} }),
  '/api/engines': () => [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/automation-discovery': () => ({ setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} }),
  '/api/kwants/k1/screen': () => ({ agent_id: 'k1', screen_enabled: false }),
  '/api/kwants/k1/mcp-servers': () => ({ server_ids: [] }),
  '/api/settings/computer': () => ({ mode, available: { local: true, vm: true }, reasons: {}, window: {} }),
  '/api/settings': () => ({ notify_on: [], max_turns_per_agent: 2, max_turns_global: 6, delegation_follow_up_minutes: 10 }),
};
g.fetch = g.window.fetch = async (url, init) => {
  const { pathname } = new URL(String(url), 'http://localhost');
  if (pathname === '/api/screen') return screen();
  if (pathname === '/api/settings/computer' && init?.method === 'PUT') mode = JSON.parse(init.body).mode;
  return json(pathname in routes ? routes[pathname]() : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
const noop = () => {};
/** Long enough for a frame: the focus lands on one. */
const settle = async () => {
  for (let i = 0; i < 25; i++) await new Promise((r) => setTimeout(r, 0));
  await new Promise((r) => setTimeout(r, 40));
};
/** Settings and its rows load late, so wait for the thing itself. */
const until = async (ok, what) => {
  for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 20));
  assert.ok(ok(), what);
};
const q = (sel) => document.querySelector(sel);
const click = async (el, what) => {
  assert.ok(el, `there is ${what} to press`);
  el.focus();
  el.click();
  await settle();
};
const page = (id) => click(q(`[data-app-page-link="${id}"]`), `the ${id} page`);
const scope = (id) => click(q(`[data-settings-scope="${id}"]`), id);
const sw = () => q('[data-switch="screen-control"]');
const onSwitch = () => !!sw() && document.activeElement === sw();
const space = { id: 'spc_default', name: 'Default', icon: '', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };
let root = null;
beforeEach(() => {
  screen = () => json(SCREEN);
  mode = 'local';
});
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.replaceChildren();
});
const openChat = async () => {
  if (root) return;
  const host = document.createElement('div');
  document.body.append(host);
  root = m.createRoot(host);
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await settle();
};
/** Mia's own settings at the tools list, where the screen row has "Open Settings". */
const openBot = async () => {
  await openChat();
  await click(q('button[aria-label="Edit Mia"]'), 'the bot’s settings');
  await until(() => q('[role="dialog"] [data-screen-open-settings]'), 'its screen row');
};
const pressOpen = () => click(q('[role="dialog"] [data-screen-open-settings]'), 'Open Settings');
const openSettings = async () => {
  await openBot();
  await pressOpen();
};

/** The row is there and a frame has passed, and the focus isn't on it. */
const notTaken = async (what) => {
  await until(sw, 'the row is there');
  await settle();
  assert.ok(!onSwitch(), what);
};

test('Open Settings from a bot: the switch gets the focus once, not again on coming back to General', async () => {
  await openSettings();
  await until(onSwitch, 'it lands on the switch');
  await page('usage');
  await page('general');
  await notTaken('back from another page, the focus stays where the person put it');
  await scope('space');
  await scope('app');
  await notTaken('back from This space too');
});

test('guard: a second Open Settings lands on the switch again', async () => {
  await openSettings();
  await until(onSwitch, 'the first');
  await click(q('[aria-label="Close settings"]'), 'Close');
  assert.ok(!q('[data-space-settings]'));
  await openSettings();
  await until(onSwitch, 'the second');
});

test('leaving General before the row is there gives the focus up', async () => {
  let go;
  const wait = new Promise((r) => (go = r));
  await openBot();
  screen = () => wait.then(() => json(SCREEN));
  await pressOpen();
  await until(() => q('[data-computer-card]'), 'the card is there first');
  assert.ok(!sw());
  await page('usage');
  await page('general');
  go();
  await notTaken('too late for a jump');
});

test('switching the computer choice does not take the focus back to the screen switch', async () => {
  await openSettings();
  await until(onSwitch, 'it lands on the switch');
  await click(q('[data-computer-card] [role="radio"][aria-checked="false"]'), 'the other computer choice');
  assert.equal(mode, 'vm');
  await notTaken('the focus stays on the choice the person pressed');
});

test('Open Settings in the chat panel does the same', async () => {
  await openChat();
  if (!q('[data-panel-tools]')) await click(q('[data-panel-toggle]'), 'the panel’s button');
  if (!q('[data-panel-tools]')) await click([...document.querySelectorAll('[role="tab"]')].find((t) => t.textContent.trim().startsWith('Tools') || t.getAttribute('aria-label') === 'Tools'), 'the Tools tab');
  await click(q('[data-panel-tools] [data-screen-open-settings]'), 'Open Settings');
  await until(onSwitch, 'it lands on the switch');
  await page('usage');
  await page('general');
  await notTaken('once here too');
});
