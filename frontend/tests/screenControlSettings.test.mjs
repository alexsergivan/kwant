// screen-control-s4a: the row and the macOS permissions panel on the real Settings › All spaces › General page,
// against a stand-in for the server's /api/screen routes.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/settings/app', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLDetailsElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'CustomEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.window.Element.prototype.scrollIntoView = function () {};
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;

// The row's own timers (2 s and 1 s) run when a test says so.
const timers = new Map();
let nextTimer = 1;
const realSet = g.window.setInterval;
const realClear = g.window.clearInterval;
g.window.setInterval = (fn, ms, ...rest) => {
  if (ms !== 2000 && ms !== 1000) return realSet.call(g.window, fn, ms, ...rest);
  const id = -nextTimer++;
  timers.set(id, { fn, ms });
  return id;
};
g.window.clearInterval = (id) => (timers.delete(id) ? undefined : realClear.call(g.window, id));
const running = (ms) => [...timers.values()].filter((t) => t.ms === ms).length;
const realNow = Date.now;

const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const answer = (over = {}) => ({
  available: true,
  reason: null,
  os: null,
  enabled: true,
  bots_on: [],
  ...over,
  helper: { state: 'ready', got_mb: 12, total_mb: 12, error: null, ...over.helper },
  permissions: { accessibility: 'missing', screen_recording: 'missing', ...over.permissions },
});
let calls = [];
let server = {};
let computer = {};
const COMPUTER = { mode: 'local', available: { local: true, vm: true }, reasons: {}, window: {} };
g.fetch = g.window.fetch = async (url, init) => {
  const path = String(url).split('?')[0];
  const method = init?.method ?? 'GET';
  if (path.startsWith('/api/screen')) {
    calls.push([method, path, init?.body ? JSON.parse(init.body) : undefined]);
    return (server[`${method} ${path}`] ?? (() => json({ error: 'no' }, 404)))(init);
  }
  if (path === '/api/settings/computer') return json(computer);
  if (path === '/api/settings') return json({ notify_on: [], max_turns_per_agent: 2, max_turns_global: 6, delegation_follow_up_minutes: 10 });
  return json(init?.method ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { SettingsModal } from './src/components/SettingsModal';
  export { hostedStore } from './src/hosted';
`);
const h = m.React.createElement;
const settle = async () => {
  for (let i = 0; i < 25; i++) await new Promise((r) => setTimeout(r, 0));
};
const q = (s) => document.querySelector(s);
const text = (s) => q(s)?.textContent.replace(/\s+/g, ' ').trim() ?? null;
let root;
const settings = (props = {}) => h(m.SettingsModal, { embedded: true, isOpen: true, onClose() {}, page: 'general', bots: [{ id: 'm', name: 'Mia', avatar_sprite: 'architect' }, { id: 'a', name: 'Ada', avatar_sprite: 'coder' }], ...props });
const render = async (props) => {
  m.flushSync(() => root.render(settings(props)));
  await settle();
};
const open = async (routes, props) => {
  server = routes;
  const host = document.createElement('div');
  document.body.appendChild(host);
  root = m.createRoot(host);
  await render(props);
};
const click = async (el) => {
  assert.ok(el, 'there is something to press');
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const back = async () => {
  window.dispatchEvent(new Event('focus'));
  await settle();
};
const tick = async (ms) => {
  for (const t of [...timers.values()]) if (t.ms === ms) t.fn();
  await settle();
};
const sw = () => q('[data-switch="screen-control"]');
const count = (method, path) => calls.filter((c) => c[0] === method && c[1] === path).length;
const SCREEN = 'GET /api/screen';
const SAVE = 'POST /api/screen';
const CHECK = 'POST /api/screen/check';
const OPEN = 'POST /api/screen/open-settings';

computer = COMPUTER;
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.innerHTML = '';
  calls = [];
  server = {};
  computer = COMPUTER;
  Date.now = realNow;
  m.hostedStore.reset?.();
});

test('the row sits between the computer choice and the Claude row, off, with its label and hint', async () => {
  await open({ [SCREEN]: () => json(answer({ enabled: false })) });
  assert.equal(sw().getAttribute('role'), 'switch');
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  assert.equal(sw().getAttribute('aria-label'), 'Let bots see and use this Mac’s screen');
  assert.ok(q('[data-computer-card]').contains(sw()));
  assert.equal(text('#screen-control-hint'), 'Bots you choose can see everything on your screen, and click and type in your apps. What they see goes to their AI model. They ask before clicking or typing, unless you pick Always allow.');
  assert.equal(q('[data-screen-permissions]'), null);
});

test('turning it on posts once, and the macOS permissions panel opens under it', async () => {
  let release;
  await open({ [SCREEN]: () => json(answer({ enabled: false })), [SAVE]: () => new Promise((r) => (release = () => r(json(answer())))) });
  await click(sw());
  assert.equal(sw().getAttribute('aria-checked'), 'true', 'shown on at once');
  await click(sw());
  release();
  await settle();
  assert.deepEqual(calls.filter((c) => c[0] === 'POST'), [['POST', '/api/screen', { enabled: true }]]);
  assert.equal(text('[data-screen-chip]'), 'Needs 2 permissions');
  assert.match(text('[data-screen-permissions]'), /macOS permissions · 0 of 2/);
  assert.match(text('[data-permission="screen_recording"]'), /Lets bots see everything on your screen\./);
  assert.match(text('[data-screen-permissions]'), /The first time a bot looks, macOS asks once more\. Choose Allow\./);
});

test('a 409 puts the switch back and says why', async () => {
  await open({ [SCREEN]: () => json(answer({ enabled: false })), [SAVE]: () => json({ error: 'Screen control works only on a Mac.', reason: 'not_mac', os: null }, 409) });
  await click(sw());
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  assert.equal(text('[data-screen-control] [role="alert"]'), 'Couldn’t turn this on. Screen control works only on a Mac.');
});

test('coming back to the window checks again and only the allowed row changes', async () => {
  let view = answer();
  await open({ [SCREEN]: () => json(view), [CHECK]: () => json(view) });
  assert.equal(count('POST', '/api/screen/check'), 0, 'opening Settings only reads');
  const other = q('[data-permission="screen_recording"]');
  view = answer({ permissions: { accessibility: 'granted' } });
  await back();
  assert.equal(count('POST', '/api/screen/check'), 1);
  assert.equal(q('[data-permission="accessibility"]').dataset.state, 'granted');
  assert.equal(q('[data-open-pane="accessibility"]'), null);
  assert.equal(q('[data-permission="screen_recording"]'), other);
  assert.equal(text('[data-screen-chip]'), 'Needs 1 permission');
  assert.equal(text('[data-screen-live]'), 'macOS permissions: 1 of 2 allowed.');
});

test('coming back never restarts a failed download; Try again does, and focus stays in the row', async () => {
  const failed = answer({ helper: { state: 'failed', error: 'network' } });
  await open({ [SCREEN]: () => json(failed), [CHECK]: () => json(answer({ helper: { state: 'downloading', got_mb: 4.1 } })) });
  assert.match(text('[data-screen-status="failed"][role="alert"]'), /Couldn’t get the screen helper\. ?kwant couldn’t reach the download\. Check your connection\./);
  assert.equal(text('[data-screen-retry]'), 'Try again');
  await back();
  assert.equal(count('POST', '/api/screen/check'), 0);
  await click(q('[data-screen-retry]'));
  assert.equal(count('POST', '/api/screen/check'), 1);
  assert.match(text('[data-screen-status="getting"]'), /Getting the screen helper….*4\.1 of 12 MB/);
  assert.equal(document.activeElement, sw());
});

test('a removed helper offers to get it again, not to try again', async () => {
  await open({ [SCREEN]: () => json(answer({ helper: { state: 'none' } })), [SAVE]: () => json(answer({ helper: { state: 'downloading', got_mb: 0 } })) });
  assert.match(text('[data-screen-status="gone"][role="alert"]'), /The screen helper isn’t on this Mac\./);
  assert.equal(text('[data-screen-retry]'), 'Get it again');
  await click(q('[data-screen-retry]'));
  assert.deepEqual(calls.at(-1), ['POST', '/api/screen', { enabled: true }], 'turning it on fetches the helper');
  assert.ok(q('[data-screen-status="getting"]'));
});

test('the link to the bots’ tools shows only when one of those bots is in this space', async () => {
  const allowed = { accessibility: 'granted', screen_recording: 'granted' };
  const link = () => [...document.querySelectorAll('[data-screen-status="ready"] button')].map((b) => b.textContent.trim());
  let on = ['m', 'x'];
  await open({ [SCREEN]: () => json(answer({ permissions: allowed, bots_on: on })), [CHECK]: () => json(answer({ permissions: allowed, bots_on: on })) }, { onOpenBots() {} });
  assert.equal(text('[data-screen-bots]'), 'On for 2 bots: Mia and 1 more.');
  assert.deepEqual(link(), ['Change in each bot’s tools']);
  root.unmount();
  document.body.innerHTML = '';
  on = ['x'];
  await open({ [SCREEN]: () => json(answer({ permissions: allowed, bots_on: on })) }, { onOpenBots() {} });
  assert.equal(text('[data-screen-bots]'), 'On for 1 bot in another space.');
  assert.deepEqual(link(), []);
});

test('Open System Settings opens that list and checks every 2 seconds, for a minute at most', async () => {
  let now = 1_000_000;
  Date.now = () => now;
  await open({ [SCREEN]: () => json(answer()), [CHECK]: () => json(answer()), [OPEN]: () => json({ ok: true }) });
  assert.equal(running(2000), 0, 'nothing runs before a press');
  await click(q('[data-open-pane="screen_recording"]'));
  assert.deepEqual(calls.at(-1), ['POST', '/api/screen/open-settings', { pane: 'screen_recording' }]);
  assert.equal(running(2000), 1);
  now += 2000;
  await tick(2000);
  assert.equal(count('POST', '/api/screen/check'), 1);
  now += 60_000;
  await tick(2000);
  assert.equal(count('POST', '/api/screen/check'), 1);
  assert.equal(running(2000), 0);
});

test('the timer stops once macOS allows both, and the panel becomes one line', async () => {
  let view = answer();
  await open({ [SCREEN]: () => json(view), [CHECK]: () => json(view), [OPEN]: () => json({ ok: true }) });
  await click(q('[data-open-pane="accessibility"]'));
  view = answer({ bots_on: ['m', 'a'], permissions: { accessibility: 'granted', screen_recording: 'granted' } });
  await tick(2000);
  assert.equal(running(2000), 0);
  assert.equal(q('[data-screen-permissions]'), null);
  assert.equal(text('[data-screen-chip]'), 'Ready');
  assert.equal(text('[data-screen-bots]'), 'On for 2 bots: Mia and Ada.');
  assert.equal(document.activeElement, sw(), 'the pressed button is gone, the row keeps focus');
});

test('closing Settings, or leaving General, stops the timers and the checks', async () => {
  for (const away of [null, { page: 'usage' }]) {
    calls = [];
    await open({ [SCREEN]: () => json(answer()), [CHECK]: () => json(answer()), [OPEN]: () => json({ ok: true }) });
    await click(q('[data-open-pane="accessibility"]'));
    assert.equal(running(2000), 1);
    if (away) await render(away);
    else {
      m.flushSync(() => root.render(null)); // how the app closes Settings
      await settle();
    }
    assert.equal(running(2000) + running(1000), 0);
    const before = calls.length;
    await back();
    assert.equal(calls.length, before);
    root.unmount();
    document.body.innerHTML = '';
  }
});

test('the download is read every second and ends by itself', async () => {
  let view = answer({ helper: { state: 'downloading', got_mb: 4.1 } });
  await open({ [SCREEN]: () => json(view) });
  assert.equal(running(1000), 1);
  view = answer();
  await tick(1000);
  assert.equal(running(1000), 0);
  assert.equal(text('[data-screen-chip]'), 'Needs 2 permissions');
});

test('switching to VM mode reads the state again: off, disabled, and why', async () => {
  let view = answer();
  await open({ [SCREEN]: () => json(view) });
  view = answer({ available: false, reason: 'vm' });
  computer = { ...COMPUTER, mode: 'vm' };
  await click([...document.querySelectorAll('[data-computer-card] [role="radio"]')].find((r) => r.getAttribute('aria-checked') !== 'true'));
  assert.equal(sw().getAttribute('aria-disabled'), 'true');
  assert.equal(sw().getAttribute('aria-checked'), 'false');
  assert.equal(text('[data-screen-line]'), 'Unavailable in VM mode. Choose Local computer above to turn it on.');
  await click(sw());
  assert.equal(count('POST', '/api/screen'), 0);
});

test('a link from a bot lands on the switch once it is there', async () => {
  await open({ [SCREEN]: () => json(answer()) }, { focusRow: 'screen-control' });
  await new Promise((r) => setTimeout(r, 40));
  assert.equal(document.activeElement, sw());
});

test('guard: a page of HTML, a 404 or a 401 draws no row and no error', async () => {
  for (const other of [() => new Response('<!doctype html><p>kwant</p>', { status: 200, headers: { 'Content-Type': 'text/html' } }), () => json({ error: 'not found' }, 404), () => json({ error: 'sign in' }, 401)]) {
    await open({ [SCREEN]: other });
    assert.ok(q('[data-computer-card]'), 'the card itself stays');
    assert.equal(sw(), null);
    assert.equal(q('[data-computer-card] [role="alert"]'), null);
    root.unmount();
    document.body.innerHTML = '';
  }
});

test('guard: Cloud has no row and is not asked', async () => {
  m.hostedStore.prime({ hosted: true, accountUrl: null });
  await open({ [SCREEN]: () => json(answer()) });
  assert.equal(sw(), null);
  assert.deepEqual(calls, []);
});
