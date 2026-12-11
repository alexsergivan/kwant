// home-bots-failed (follow-up to first-load-retry #1735, Dec 6): when /api/kwants kept failing on the first load, the
// sidebar said "Couldn't load bots. Retry" but the home pane still showed the first-run "Get Default ready / Add your
// bots" card under a header saying the space has bots. A failed bot list is not an empty one: no onboarding then.
// A space that really has no bots still gets the card. Real SpaceApp in jsdom with a faked server. Made-up names only.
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
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
class FakeEvents {
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };
// A render error must fail the test, not the process (its stack is the whole bundle as a data: URL, and printing it
// runs node out of memory): a boundary keeps its message only.
const crashes = [];
const consoleError = console.error;
console.error = (...a) => {
  const s = a.map(String).join(' ');
  if (/is not a function|The above error occurred|error boundary/.test(s)) return;
  else if (!/Failed to load initial data|act\(|not wrapped in act/.test(s)) consoleError(...a);
};

const bot = (id, name) => ({ id, name, title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' });
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const good = {
  '/api/kwants': [bot('k1', 'Nell'), bot('k2', 'Orrin'), bot('k3', 'Pim')],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1', 'k2', 'k3'], created_at: '' }, { id: 'ch2', name: 'plums', kwant_ids: ['k3'], created_at: '' }],
  '/api/teams': [{ id: 't1', name: 'writers', icon: 'users', lead_kwant_id: 'k1', member_kwants: '["k1","k2"]', created_at: '' }],
};
const other = {
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/settings': {},
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
/** How each of the three lists answers: a number of 500s before it works, 'always' (500 forever), 'object' or 'empty' ([]). */
let plan = {};
const calls = {};
g.fetch = g.window.fetch = async (url, init) => {
  const u = new URL(String(url), 'http://localhost');
  const p = u.pathname;
  if (p in good && (!init?.method || init.method === 'GET')) {
    calls[p] = (calls[p] ?? 0) + 1;
    const how = plan[p];
    if (how === 'always' || (typeof how === 'number' && calls[p] <= how)) return json({ error: 'internal error' }, 500);
    if (how === 'object') return json({ error: 'not a list' });
    if (how === 'empty') return json([]);
    return json(good[p]);
  }
  return json(p in other ? other[p] : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
const { React } = m;
class Boundary extends React.Component {
  constructor(p) {
    super(p);
    this.state = { failed: false };
  }
  static getDerivedStateFromError() {
    return { failed: true };
  }
  componentDidCatch(e) {
    crashes.push(String(e?.message ?? e));
  }
  render() {
    return this.state.failed ? React.createElement('p', null, 'Something went wrong') : this.props.children;
  }
}
const noop = () => {};
const tick = () => new Promise((r) => setTimeout(r, 0));
/** Waits (real time) until `ok()` holds or `ms` pass; the first load's retries back off over a few seconds. */
const waitFor = async (ok, ms = 9000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (ok()) return true;
    await new Promise((r) => setTimeout(r, 25));
  }
  return ok();
};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: 'ch1', counts: { bots: 3, ready_accounts: 1, unread: 0 } };

const mounted = new Set();
afterEach(() => {
  for (const unmount of mounted) unmount();
  document.body.replaceChildren();
  plan = {};
  for (const k of Object.keys(calls)) delete calls[k];
  crashes.length = 0;
});
const open = async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(React.createElement(Boundary, null, React.createElement(m.SpaceApp, {
    space, spaces: [space], initialView: null, initialTarget: null, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  })));
  for (let i = 0; i < 40; i++) await tick();
  const unmount = () => {
    if (!mounted.delete(unmount)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(unmount);
  return host;
};
// Booleans and strings only: a failed assert on a jsdom node makes node:test print the whole document.
const botList = (host) => host.querySelector('[data-bot-list]');
const botNames = (host) => (botList(host)?.textContent ?? '');
const text = (host) => host.textContent ?? '';
const readyCard = (host) => text(host).includes('Get Default ready');
const botsFailLine = (host) => !!host.querySelector('[data-bots-failed]');

test('home: /api/kwants failing every time shows no first-run "Add your bots" card', async () => {
  plan = { '/api/kwants': 'always' };
  const host = await open();
  assert.equal(await waitFor(() => botsFailLine(host)), true, 'the sidebar says the bots could not load');
  await tick();
  assert.equal(crashes.length, 0, 'no render error');
  assert.equal(readyCard(host), false, 'no "Get Default ready" onboarding card while the bots load is failed');
  assert.equal(text(host).includes('Add your bots'), false, 'no "Add your bots" step');
  assert.equal(text(host).includes('your 0 bots'), false, 'the #general header never says "your 0 bots"');
  assert.equal(text(host).includes('The best fit of your bots answers'), true, 'the #general header, without a count');
});

test('home: Retry that brings the bots back still shows no onboarding card', async () => {
  plan = { '/api/kwants': 'always' };
  const host = await open();
  assert.equal(await waitFor(() => botsFailLine(host)), true, 'the bots failure line shows');
  plan = {};
  const retry = [...host.querySelectorAll('[data-bots-failed] button')].find((b) => b.textContent.trim() === 'Retry');
  assert.equal(!!retry, true, 'a Retry button');
  retry.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  assert.equal(await waitFor(() => botNames(host).includes('Pim')), true, 'Retry loads the bots');
  assert.equal(readyCard(host), false, 'no onboarding card with bots');
});

test('home: a space that really has no bots still shows the first-run card', async () => {
  plan = { '/api/kwants': 'empty' };
  const host = await open();
  assert.equal(await waitFor(() => readyCard(host), 3000), true, 'the "Get Default ready" card shows for zero bots');
  assert.equal(botsFailLine(host), false, 'no failure line for an empty list');
});
