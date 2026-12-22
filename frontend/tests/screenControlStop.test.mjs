// screen-control-s4b: the strip that says who uses this Mac's screen, its Stop, and the note after it, in the real app.
// Events as src/drivers/events.rs sends them (#2236). Made-up names only.
import assert from 'node:assert/strict';
import test, { afterEach, beforeEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'Image', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.CSS ??= { escape: (v) => String(v) };
const sources = [];
class FakeEvents {
  constructor(url) {
    this.url = String(url);
    this.on = {};
    sources.push(this);
  }
  addEventListener(t, f) {
    (this.on[t] ??= []).push(f);
  }
  removeEventListener() {}
  close() {
    this.closed = true;
  }
}
g.EventSource = g.window.EventSource = FakeEvents;

const bot = (id, name) => ({ id, name, title: 'Helper', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
let answer;
let posts;
const routes = {
  '/api/kwants': () => [bot('k1', 'Mia'), bot('k2', 'Lin')],
  '/api/channels': () => [{ id: 'ch1', name: 'general', kwant_ids: ['k1', 'k2'], created_at: '' }],
  '/api/teams': () => [],
  '/api/turns': () => ({ turns: [] }),
  '/api/away': () => ({ unseen: { total: 0 }, items: [], groups: {} }),
  '/api/engines': () => [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/automation-discovery': () => ({ setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} }),
};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  if (u.pathname === '/api/screen/stop') {
    posts.push([init?.method, JSON.parse(init.body)]);
    return answer();
  }
  return json(u.pathname in routes ? routes[u.pathname]() : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
// Apart, so without the module each test fails by its own name.
const s = await loadBundled(`export * from './src/screenSession';`).catch(() => null);
const noop = () => {};
const settle = async (n = 25) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 2, ready_accounts: 1, unread: 0 } };
let root = null;
const open = async (botId = 'k1') => {
  const host = document.createElement('div');
  document.body.append(host);
  root = m.createRoot(host);
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop, onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await settle(40);
};
beforeEach(() => {
  posts = [];
  answer = () => json({ ok: true, stopped: true, cleared_grants: [] });
});
afterEach(() => {
  root?.unmount();
  root = null;
  document.body.replaceChildren();
  sources.length = 0;
});
const send = async (type, data) => {
  const live = sources.filter((x) => !x.closed && x.onmessage);
  assert.ok(live.length > 0, 'the app listens to the server');
  for (const x of live) x.onmessage({ data: JSON.stringify({ type, data }) });
  await settle();
};
const session = (over = {}) => ({ agent_id: 'k1', turn_id: 't1', apps: ['TextEdit'], actions: 1, waiting: false, ...over });
const ended = (over = {}) => ({ agent_id: 'k1', turn_id: 't1', reason: 'finished', cleared_grants: [], ...over });
const strip = () => document.querySelector('[data-screen-strip]');
const line = () => strip()?.querySelector('[data-screen-strip-line]').textContent;
const note = () => document.querySelector('[data-screen-stopped]')?.textContent.trim() ?? null;
const stopButton = () => strip().querySelector('[data-screen-stop]');
const press = async () => {
  stopButton().focus();
  stopButton().click();
  await settle();
};

test('the strip comes with the first event, counts, waits, and goes when the run ends', async () => {
  await open();
  assert.ok(!strip());
  await send('screen_session', session());
  assert.ok(strip().textContent.includes('Mia is using your screen'));
  assert.equal(line(), 'TextEdit, 1 action.');
  await send('screen_session', session({ apps: ['TextEdit', 'Safari'], actions: 5, waiting: true }));
  assert.equal(line(), 'TextEdit and Safari, 5 actions. Waiting for you.');
  assert.equal(document.querySelectorAll('[data-screen-strip]').length, 1);
  await send('screen_session', session({ apps: ['TextEdit', 'Safari'], actions: 6 }));
  assert.equal(line(), 'TextEdit and Safari, 6 actions.');
  await send('screen_session_ended', ended());
  assert.ok(!strip());
  assert.equal(note(), null, 'a run that just ended leaves no note');
});

test('it sits right above the message box', async () => {
  await open();
  await send('screen_session', session());
  const box = document.querySelector('textarea');
  assert.ok(strip().compareDocumentPosition(box) & 4, 'the box follows the strip');
  assert.ok(!strip().closest('[role="log"]'), 'not in the conversation, so it never scrolls away');
});

test('Stop asks the server, says so only once it answers, and names the app that is cleared', async () => {
  await open();
  await send('screen_session', session());
  let release;
  answer = () => new Promise((r) => (release = () => r(json({ ok: true, stopped: true, cleared_grants: ['TextEdit'] }))));
  await press();
  assert.deepEqual(posts, [['POST', { agent_id: 'k1' }]]);
  assert.equal(stopButton().textContent.trim(), 'Stopping…');
  assert.equal(note(), null, 'nothing says stopped yet');
  await press();
  assert.equal(posts.length, 1, 'a second press while it waits sends nothing');
  release();
  await settle();
  assert.ok(!strip());
  assert.equal(note(), 'Screen control stopped. Mia’s run stopped too, and “Always allow in TextEdit” is cleared.');
  assert.ok(document.querySelector('[data-screen-stopped]').closest('[role="status"]'));
  assert.ok(document.activeElement.contains(document.querySelector('[data-screen-stopped]')) && document.activeElement !== document.body, 'the keyboard is at the note');
});

test('the server’s event and its answer make one note, in either order, and a late event brings no strip back', async () => {
  await open();
  await send('screen_session', session());
  let release;
  answer = () => new Promise((r) => (release = () => r(json({ ok: true, stopped: true, cleared_grants: [] }))));
  await press();
  await send('screen_session_ended', ended({ reason: 'stopped', cleared_grants: ['TextEdit', 'Safari'] }));
  const want = 'Screen control stopped. Mia’s run stopped too, and “Always allow” is cleared for TextEdit and Safari.';
  assert.equal(note(), want);
  release();
  await settle();
  assert.equal(note(), want);
  await send('screen_session', session({ actions: 9 }));
  assert.ok(!strip(), 'that turn is over');
  await send('turn_started', { kwant_id: 'k1', turn_id: 't2', context_id: 'k1' });
  assert.equal(note(), null, 'the note goes with the bot’s next run');
});

for (const [what, fail] of [
  ['an error', () => json({ error: 'no' }, 500)],
  ['no connection', () => Promise.reject(new TypeError('Failed to fetch'))],
  ['an answer that isn’t a yes', () => new Response('<html></html>', { headers: { 'Content-Type': 'text/html' } })],
]) {
  test(`Stop failing (${what}): the strip stays, says so, and can be pressed again`, async () => {
    await open();
    await send('screen_session', session());
    answer = fail;
    await press();
    assert.equal(document.querySelector('[data-screen-stop-failed]').textContent.trim(), 'Couldn’t stop Mia, so Mia may still be using your screen. Press Stop again.');
    assert.equal(document.querySelector('[data-screen-stop-failed]').getAttribute('role'), 'alert');
    assert.equal(note(), null, 'never “stopped” before the server says so');
    assert.equal(stopButton().textContent.trim(), 'Stop');
    answer = () => json({ ok: true, stopped: true, cleared_grants: [] });
    await press();
    assert.equal(posts.length, 2);
    assert.ok(!strip());
    assert.equal(note(), 'Screen control stopped. Mia’s run stopped too.');
  });
}

test('the switch turned off while no run stopped says only what is cleared', async () => {
  await open();
  await send('screen_session_ended', ended({ turn_id: null, reason: 'switched_off', cleared_grants: ['TextEdit'] }));
  assert.equal(note(), 'Screen control stopped. Mia’s “Always allow in TextEdit” is cleared.');
});

test('another bot’s strip stays out of this chat', async () => {
  await open('k1');
  await send('screen_session', session({ agent_id: 'k2' }));
  assert.ok(!strip());
  await send('screen_session', session());
  assert.equal(strip().getAttribute('data-screen-strip'), 'k1');
});

test('after a dropped connection, a session whose run ended unheard is gone', () => {
  const one = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', session());
  assert.equal(one.sessions.length, 1);
  assert.equal(s.connectionBack(one, {}).sessions.length, 0);
  assert.equal(s.connectionBack(one, { t1: {} }).sessions.length, 1);
  assert.equal(s.turnsRead(one, { t1: {} }, {}).sessions.length, 0);
  assert.equal(s.turnsRead(one, {}, {}).sessions.length, 1, 'a turn this page never followed is not known to be over');
});

test('events it can’t read change nothing', () => {
  for (const [type, data] of [['screen_session', null], ['screen_session', { agent_id: 'k1' }], ['screen_session', []], ['screen_session_ended', {}], ['screen_session_paused', session()]]) {
    assert.equal(s.applyScreenEvent(s.NO_SCREEN_USE, type, data), s.NO_SCREEN_USE);
  }
  const odd = s.applyScreenEvent(s.NO_SCREEN_USE, 'screen_session', session({ apps: ['Notes', 4, null], actions: 'many', waiting: 'yes' })).sessions[0];
  assert.deepEqual([odd.apps, odd.actions, odd.waiting], [['Notes'], 0, false]);
  assert.equal(s.sessionLine(odd), 'Notes, no actions yet.');
});

test('guard: a server without these events shows no strip, no note and no gap', async () => {
  await open();
  await send('turn_started', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
  await send('turn_ended', { kwant_id: 'k1', turn_id: 't1', context_id: 'k1' });
  assert.ok(!document.querySelector('[data-screen-use]'));
  assert.equal(posts.length, 0);
});
