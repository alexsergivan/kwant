// first-load-retry (zombie-pids-teams, Dec 6): a server short of process slots answered random 500s on the first
// load. /api/teams failing left the Bots list flat with no team groups and no hint, for good; /api/kwants failing
// stored the error object as the bot list and the page crashed ("v.map is not a function").
// The first load now treats a non-ok or non-array answer from /api/kwants, /api/channels and /api/teams as a
// failure, retries it with backoff, and when teams still can't load the Bots section says so with a Retry button.
// Real SpaceApp in jsdom with a faked server. Made-up names only.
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
const hasBotList = (host) => !!botList(host);
const teamGroup = (host) => !!host.querySelector('[data-team-group="t1"]');
const botNames = (host) => (botList(host)?.textContent ?? '');
const channelNames = (host) => (host.querySelector('[data-chats-section="channels"]')?.textContent ?? '');
const failLine = (host) => host.querySelector('[data-teams-failed]');
const retryButton = (host) => [...(failLine(host)?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Retry');

test('first load: /api/kwants answering 500 every time does not crash the page', async () => {
  plan = { '/api/kwants': 'always' };
  const host = await open();
  await waitFor(() => crashes.length > 0 || (calls['/api/kwants'] ?? 0) > 1, 3000);
  assert.equal(crashes.length, 0, `no render error (${String(crashes[0] ?? '').slice(0, 160)})`);
  assert.equal(hasBotList(host), true, 'the sidebar Bots section is on screen');
  assert.equal(host.textContent.includes('Something went wrong'), false, 'not the error page');
  // The team loaded but its members could not: it must not look empty and offer "Add member" over no bots.
  assert.equal(await waitFor(() => !!botsFailLine(host)), true, 'the bots failure line shows');
  assert.equal(teamGroup(host), true, 'the team header still shows (real data)');
  assert.equal(botNames(host).includes('Add member'), false, 'no "Add member" while the bots are failed');
});

test('first load: /api/kwants answering 200 with an object (not a list) does not crash the page', async () => {
  plan = { '/api/kwants': 'object' };
  const host = await open();
  await tick();
  assert.equal(crashes.length, 0, `no render error (${String(crashes[0] ?? '').slice(0, 160)})`);
  assert.equal(hasBotList(host), true, 'the sidebar Bots section is on screen');
});

test('first load: /api/kwants failing once is retried and the bots show', async () => {
  plan = { '/api/kwants': 1 };
  const host = await open();
  assert.equal(await waitFor(() => botNames(host).includes('Pim')), true, 'the bots show after a retry');
  assert.equal(crashes.length, 0, 'no render error');
  assert.ok((calls['/api/kwants'] ?? 0) >= 2, 'asked again');
});

test('first load: /api/teams failing twice is retried and the team groups show', async () => {
  plan = { '/api/teams': 2 };
  const host = await open();
  assert.equal(await waitFor(() => teamGroup(host)), true, 'the writers team group shows after retries');
  assert.equal(!!failLine(host), false, 'no failure line once teams loaded');
  assert.ok((calls['/api/teams'] ?? 0) >= 3, 'asked three times');
});

test('first load: /api/teams failing every time says so in the Bots section, and Retry loads them', async () => {
  plan = { '/api/teams': 'always' };
  const host = await open();
  assert.equal(await waitFor(() => !!failLine(host)), true, 'the Bots section says teams could not load');
  const line = failLine(host);
  assert.equal(line.textContent.replace(/\s+/g, ' ').trim(), "Couldn't load teams. Retry");
  assert.equal(!!botList(host)?.contains(line), true, 'inside the Bots section');
  assert.equal(botNames(host).includes('Nell'), true, 'the bots still show');
  assert.equal(teamGroup(host), false, 'no team group yet');
  const tries = calls['/api/teams'];
  assert.ok(tries >= 3, `retried with backoff before giving up (asked ${tries} times)`);
  // Retry while the server is still down: Retry keeps focus during its round; then the server is back.
  const retry = retryButton(host);
  assert.equal(!!retry, true, 'a Retry button');
  assert.equal(retry.getAttribute('type'), 'button');
  assert.equal(retry.hasAttribute('disabled'), false, 'never disabled (that would drop keyboard focus)');
  retry.focus();
  retry.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await tick();
  assert.equal(retry.getAttribute('aria-disabled'), 'true', 'aria-disabled while it retries');
  assert.equal(document.activeElement === retry, true, 'focus stays on Retry while it retries');
  plan = {};
  assert.equal(await waitFor(() => teamGroup(host)), true, 'Retry loads the teams');
  assert.equal(!!failLine(host), false, 'the line goes away');
  await tick();
  assert.equal(!!document.activeElement?.closest('[data-team-row="t1"]'), true, 'focus moves to the first team, not the page');
  assert.ok(calls['/api/teams'] > tries, 'Retry asked again');
});

const botsFailLine = (host) => host.querySelector('[data-bots-failed]');

test('first load: /api/kwants failing every time says "Couldn\'t load bots", never "No bots yet", and Retry loads them', async () => {
  // No teams in the space, so nothing but the failure flag keeps the "No bots in Default yet." line away.
  plan = { '/api/kwants': 'always', '/api/teams': 'empty' };
  const host = await open();
  assert.equal(await waitFor(() => !!botsFailLine(host)), true, 'the Bots section says the bots could not load');
  const line = botsFailLine(host);
  assert.equal(line.textContent.replace(/\s+/g, ' ').trim(), "Couldn't load bots. Retry");
  assert.equal(!!botList(host)?.contains(line), true, 'inside the Bots section');
  assert.equal(botNames(host).includes('No bots in'), false, 'never the false "No bots in ... yet" line');
  assert.equal(crashes.length, 0, 'no render error');
  const tries = calls['/api/kwants'];
  assert.ok(tries >= 3, `retried with backoff before giving up (asked ${tries} times)`);
  const retry = [...line.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Retry');
  assert.equal(!!retry, true, 'a Retry button');
  assert.equal(retry.getAttribute('type'), 'button');
  assert.equal(retry.hasAttribute('disabled'), false, 'never disabled (that would drop keyboard focus)');
  retry.focus();
  retry.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await tick();
  assert.equal(retry.getAttribute('aria-disabled'), 'true', 'aria-disabled while it retries');
  assert.equal(document.activeElement === retry, true, 'focus stays on Retry while it retries');
  assert.equal(botNames(host).includes('No bots in'), false, 'still no "No bots yet" while it retries');
  plan = { '/api/teams': 'empty' };
  assert.equal(await waitFor(() => botNames(host).includes('Pim')), true, 'Retry loads the bots');
  assert.equal(!!botsFailLine(host), false, 'the line goes away');
  await tick();
  assert.equal(!!document.activeElement?.closest('[data-bot-row]'), true, 'focus moves to the first bot row, not the page');
  assert.ok(calls['/api/kwants'] > tries, 'Retry asked again');
});

test('first load: /api/teams answering 200 with an object counts as a failure, not as no teams', async () => {
  plan = { '/api/teams': 'object' };
  const host = await open();
  assert.equal(await waitFor(() => !!failLine(host)), true, 'the failure line shows');
  assert.equal(crashes.length, 0, 'no render error');
});

test('first load: /api/channels failing once is retried and the channels show', async () => {
  plan = { '/api/channels': 1 };
  const host = await open();
  assert.equal(await waitFor(() => channelNames(host).includes('plums')), true, 'the channels show after a retry');
  assert.ok((calls['/api/channels'] ?? 0) >= 2, 'asked again');
  assert.equal(crashes.length, 0, 'no render error');
});
