// screen-control-s4b: "This Mac's screen" in the chat panel's Tools list. The words are screenControl.ts's own
// (tests/screenControlTools.test.mjs covers them in the bot dialog). Made-up names only.
import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const READY = { available: true, reason: null, os: null, enabled: true, helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null }, permissions: { accessibility: 'granted', screen_recording: 'granted' }, bots_on: [] };
const NOTES = { id: 'n', name: 'Notes', transport: 'stdio', enabled: true, args: [], env: {}, headers: {}, command: 'n', url: null, timeout_secs: 30, created_at: null };
let mac, bot, put, calls, servers;
g.fetch = dom.window.fetch = async (url, init) => {
  const u = String(url);
  if (/\/screen$/.test(u)) {
    calls.push([init?.method ?? 'GET', u, init?.body ? JSON.parse(init.body) : undefined]);
    if (u === '/api/screen') return mac();
    return init?.method === 'PUT' ? put(JSON.parse(init.body).enabled) : bot();
  }
  if (u === '/api/mcp/servers') return json(servers);
  if (u.includes('/mcp-servers')) return json({ server_ids: servers.map((x) => x.id) });
  return json({});
};
const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PanelTools } from './src/components/PanelTools';
  export { hostedStore } from './src/hosted';
  export { toolsRowView, parseScreen } from './src/screenControl';
`);
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
let root = null;
let host;
let opened;
const props = (over = {}) => ({ kwantId: 'k1', botName: 'Mia', model: 'auto', approvalsOff: false, save: async () => undefined, onManageServers() {}, onAddServer() {}, onOpenScreenSettings: () => opened++, log: [], onJump() {}, ...over });
const draw = async (over) => {
  if (!root) {
    host = document.createElement('div');
    document.body.append(host);
    root = m.createRoot(host);
  }
  root.render(m.React.createElement(m.PanelTools, props(over)));
  await settle();
};
beforeEach(() => {
  mac = () => json(READY);
  bot = () => json({ agent_id: 'k1', screen_enabled: false });
  put = (on) => json({ agent_id: 'k1', screen_enabled: on });
  calls = [];
  servers = [NOTES];
  opened = 0;
});
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.replaceChildren();
});
const row = () => host.querySelector('[data-screen-tool]');
const sw = () => host.querySelector('[data-panel-screen-switch]');
const press = async () => {
  sw().click();
  await settle();
};
const puts = () => calls.filter((c) => c[0] === 'PUT').map((c) => [c[1], c[2]]);

test('the row: under the built-in tools, above the servers, named for the bot, with its own words', async () => {
  await draw();
  assert.ok(row(), 'the row is there');
  assert.ok(row().textContent.includes('This Mac’s screen') && row().textContent.includes('Part of kwant'));
  assert.ok(row().textContent.includes(m.toolsRowView(m.parseScreen(READY), false, false).sub));
  assert.equal(sw().getAttribute('role'), 'switch');
  assert.equal(sw().getAttribute('aria-label'), 'This Mac’s screen for Mia');
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  const names = [...row().parentElement.children].map((li) => li.textContent);
  const mine = names.findIndex((t) => t.includes('This Mac’s screen'));
  assert.ok(names.findIndex((t) => t.includes('Terminal')) < mine && mine < names.findIndex((t) => t.includes('Notes')));
});

test('the switch saves at once for this bot, and counts once it is on', async () => {
  await draw();
  assert.ok(host.textContent.includes('1 on'));
  await press();
  assert.deepEqual(puts(), [['/api/kwants/k1/screen', { enabled: true }]]);
  assert.equal(sw().getAttribute('aria-checked'), 'true');
  assert.ok(host.textContent.includes('2 on'));
  await press();
  assert.deepEqual(puts()[1], ['/api/kwants/k1/screen', { enabled: false }]);
  assert.equal(sw().getAttribute('aria-checked'), 'false');
});

test('a save that fails puts the switch back and says so', async () => {
  await draw();
  for (const fail of [() => json({ error: 'no' }, 500), () => json({ agent_id: 'k1', screen_enabled: false }), () => Promise.reject(new TypeError('x'))]) {
    put = fail;
    await press();
    assert.equal(sw().getAttribute('aria-checked'), 'false');
    assert.ok(host.textContent.includes('Try the switch for this Mac’s screen again.'), host.textContent);
  }
});

test('off in Settings: the switch waits, isn’t counted, and Open Settings leads there', async () => {
  mac = () => json({ ...READY, enabled: false });
  bot = () => json({ agent_id: 'k1', screen_enabled: true });
  await draw();
  assert.equal(sw().getAttribute('aria-disabled'), 'true');
  assert.ok(host.textContent.includes('1 on'));
  await press();
  assert.deepEqual(puts(), []);
  host.querySelector('[data-screen-open-settings]').click();
  assert.equal(opened, 1);
});

test('another bot’s answer never shows, or saves, under this bot’s name', async () => {
  bot = () => json({ agent_id: 'k1', screen_enabled: true });
  await draw();
  assert.equal(sw().getAttribute('aria-checked'), 'true');
  let release;
  bot = () => new Promise((r) => (release = () => r(json({ agent_id: 'k2', screen_enabled: false }))));
  await draw({ kwantId: 'k2', botName: 'Lin' });
  assert.ok(!row(), 'nothing until Lin’s own answer is here');
  release();
  await settle();
  assert.equal(sw().getAttribute('aria-label'), 'This Mac’s screen for Lin');
  assert.equal(sw().getAttribute('aria-checked'), 'false');
});

// ---- what must stay as it was; this passes on the old code too

test('guard: no row, no line and the same count on an older server and on Cloud', async () => {
  mac = () => new Response('<!doctype html>', { headers: { 'Content-Type': 'text/html' } });
  bot = () => json({ error: 'not found' }, 404);
  await draw();
  assert.ok(!row());
  assert.ok(host.textContent.includes('1 on'));
  root.unmount();
  root = null;
  mac = () => json(READY);
  bot = () => json({ agent_id: 'k1', screen_enabled: true });
  m.hostedStore.prime({ hosted: true, accountUrl: null });
  try {
    await draw();
    assert.ok(!row());
  } finally {
    m.hostedStore.reset();
  }
});
