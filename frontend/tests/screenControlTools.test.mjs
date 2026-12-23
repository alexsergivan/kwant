// screen-control-s4a: "This Mac's screen" as the first row of a bot's tools, in the real bot dialog.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLDetailsElement', 'Element', 'Node', 'Event', 'KeyboardEvent', 'MouseEvent', 'SubmitEvent', 'CustomEvent', 'HTMLFormElement', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};

const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const READY = {
  available: true,
  reason: null,
  os: null,
  enabled: true,
  helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null },
  permissions: { accessibility: 'granted', screen_recording: 'granted' },
  bots_on: [],
};
let mac;
let bot;
let servers;
let put;
let calls;
const reset = () => {
  mac = () => json(READY);
  bot = () => json({ agent_id: 'k1', screen_enabled: false });
  put = (on) => json({ agent_id: 'k1', screen_enabled: on });
  servers = [];
  calls = [];
};
reset();
g.fetch = g.window.fetch = async (url, init) => {
  const u = String(url);
  if (u.includes('/screen')) {
    calls.push([init?.method ?? 'GET', u, init?.body ? JSON.parse(init.body) : undefined]);
    if (u === '/api/screen') return mac();
    return init?.method === 'PUT' ? put(JSON.parse(init.body).enabled) : bot();
  }
  if (u.startsWith('/api/mcp/servers')) return json(servers);
  if (u.includes('/mcp-servers')) return json({ server_ids: servers.map((x) => x.id) });
  if (u.startsWith('/api/capabilities')) return json({ flight_school: false });
  return json([]);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { NewAgentModal } from './src/components/NewAgentModal';
  export { hostedStore } from './src/hosted';
`);
// Apart, so without the module each test fails by its own name.
const s = await loadBundled(`export * from './src/screenControl';`).catch(() => null);
const settle = async () => {
  for (let i = 0; i < 15; i++) await new Promise((r) => setTimeout(r, 0));
};
const BOT = { name: 'Mia', title: '', persona_prompt: 'Say hi', soul: '', avatar_sprite: 'architect', preferred_model: 'auto' };
const CLOUD = { hosted: true, accountUrl: null };
const NOTES = { id: 'n', name: 'Notes', transport: 'stdio', enabled: true };
let root;
let sent;
let closed;
const open = async (props = {}) => {
  sent = [];
  closed = 0;
  const host = document.createElement('div');
  document.body.appendChild(host);
  root = m.createRoot(host);
  root.render(m.React.createElement(m.NewAgentModal, { isOpen: true, kwantId: 'k1', initial: BOT, onClose: () => closed++, onSubmit: (d) => void sent.push(d), ...props }));
  await settle();
};
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.innerHTML = '';
  reset();
  m.hostedStore.reset?.();
});
const q = (s) => document.querySelector(s);
const sw = () => q('#agent-screen-tool');
const text = (s) => q(s)?.textContent.replace(/\s+/g, ' ').trim() ?? null;
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const save = async () => {
  q('form').dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};

test('first in the list above the tool servers, off by default, named for the bot', async () => {
  servers = [NOTES];
  await open();
  const list = sw().closest('ul');
  assert.equal(list.firstElementChild, sw().closest('li'));
  assert.equal(list.children.length, 2);
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  assert.equal(sw().getAttribute('aria-label'), 'This Mac’s screen for Mia');
  assert.ok(sw().classList.contains('flex'), 'the track keeps its size: a plain button squeezes it to nothing');
  assert.match(text('[data-screen-tool]'), /^This Mac’s screen ?Part of kwant ?Sees everything on your screen\. Clicks and types after you allow\./);
  assert.match(document.body.textContent, /Switch off any this bot shouldn’t have\. This Mac’s screen starts off for every bot\./);
});

test('it shows with no tool servers at all', async () => {
  await open();
  assert.ok(sw());
  assert.match(document.body.textContent, /No tool servers yet\./);
});

test('Save sends the switch only when it changed', async () => {
  await open();
  await save();
  assert.equal('screen_enabled' in sent.at(-1), false);
  await click(sw());
  assert.equal(sw().getAttribute('aria-checked'), 'true');
  assert.equal(calls.some((c) => c[0] === 'PUT'), false, 'nothing is written before Save');
  await save();
  assert.equal(sent.at(-1).screen_enabled, true);
  await click(sw());
  await save();
  assert.equal('screen_enabled' in sent.at(-1), false, 'back as it was');
});

test('a failed write keeps the dialog open and says the bot is saved but the switch isn’t', async () => {
  await open({ onSubmit: async () => s.BOT_SCREEN_UNSAVED });
  await click(sw());
  await save();
  assert.equal(closed, 0);
  assert.equal(sw().getAttribute('aria-checked'), 'true', 'the choice is kept, to save again');
  assert.match(document.body.textContent, /Saved, but the switch for this Mac’s screen couldn’t be changed\. Save again to retry\./);
  assert.doesNotMatch(document.body.textContent, /Nothing was saved/);
});

test('the write asks this bot’s own route and trusts only an answer that says it holds', async () => {
  assert.equal(await s.saveBotScreen('k1', undefined), true);
  assert.equal(calls.length, 0);
  assert.equal(await s.saveBotScreen('k1', true), true);
  assert.deepEqual(calls, [['PUT', '/api/kwants/k1/screen', { enabled: true }]]);
  put = () => json({ error: 'x' }, 500);
  assert.equal(await s.saveBotScreen('k1', true), false);
  put = () => json({ screen_enabled: false });
  assert.equal(await s.saveBotScreen('k1', true), false);
  put = () => {
    throw new TypeError('Failed to fetch');
  };
  assert.equal(await s.saveBotScreen('k1', true), false);
  // The bot's own save never carries the field: an older server refuses fields it doesn't know.
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const \{ screen_enabled \} = kwantData;\s*delete kwantData\.screen_enabled;[\s\S]*?JSON\.stringify\(kwantData\)/);
  assert.match(app, /await saveBotScreen\(updated\.id, screen_enabled\)/);
});

test('off in Settings: the switch waits and Open Settings leads there, but never over unsaved changes', async () => {
  mac = () => json({ ...READY, enabled: false });
  servers = [NOTES];
  let opened = 0;
  await open({ onOpenScreenSetting: () => opened++ });
  assert.match(text('[data-screen-tool]'), /Off for every bot in Settings › General › Computer\. Open Settings/);
  assert.equal(sw().getAttribute('aria-disabled'), 'true');
  await click(sw());
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  await click(q('[data-screen-open-settings]'));
  assert.equal(opened, 1);
  await click(q('[data-screen-tool]').nextElementSibling.querySelector('[role="switch"]'));
  await click(q('[data-screen-open-settings]'));
  assert.equal(opened, 1);
  assert.equal(text('[data-screen-save-first]'), 'Save your changes first, then open Settings.');
});

test('guard: no row for a new bot, on Cloud, in VM mode, or when the server doesn’t know the screen', async () => {
  const gone = async (props) => {
    await open(props);
    assert.equal(sw(), null);
    assert.match(document.body.textContent, /No tool servers yet\./);
    root.unmount();
    document.body.innerHTML = '';
  };
  await gone({ kwantId: undefined, initial: null });
  for (const other of [() => new Response('<!doctype html>', { status: 200 }), () => json({}, 404), () => json({}, 401), () => json({ ...READY, available: false, reason: 'vm' })]) {
    mac = other;
    await gone();
  }
  mac = () => json(READY);
  bot = () => json({}, 404);
  await gone();
  reset();
  m.hostedStore.prime(CLOUD);
  await gone();
  assert.deepEqual(calls, [], 'Cloud isn’t even asked');
});
