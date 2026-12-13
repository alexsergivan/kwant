// newteam-bots-failed (follow-up to first-load-retry, Dec 6, found by Mira): while the bot list fails to load, the
// New team dialog said "No bots to add yet." under Team Members, the same false-empty the sidebar had. It now says
// "Couldn't load bots. Retry" (the sidebar's line), and Retry fills the members; a space with no bots keeps the old text.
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


const newTeamDialog = async (host) => {
  const plus = [...host.querySelectorAll('button[aria-label^="New in"]')][0];
  if (!plus) return false;
  plus.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  for (let i = 0; i < 5; i++) await tick();
  const team = document.querySelector('[data-new-item="team"]');
  if (!team) return false;
  team.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  for (let i = 0; i < 10; i++) await tick();
  return document.body.textContent.includes('Team Members');
};
/** The "Team Members" block of the New team dialog (its label's section). */
const members = () => {
  const label = [...document.querySelectorAll('label')].find((l) => l.textContent.trim() === 'Team Members');
  return label?.parentElement?.parentElement ?? null;
};
const membersText = () => (members()?.textContent ?? '').replace(/\s+/g, ' ').trim();
const dialogFailLine = () => members()?.querySelector('[data-bots-failed]') ?? null;

test('New team while the bots failed to load: "Couldn\'t load bots. Retry", never "No bots to add yet.", and Retry fills it', async () => {
  plan = { '/api/kwants': 'always', '/api/teams': 'empty' };
  const host = await open();
  assert.equal(await waitFor(() => !!host.querySelector('[data-bot-list] [data-bots-failed]')), true, 'the first load gave up on the bots');
  assert.equal(await newTeamDialog(host), true, 'the New team dialog opens from + New › Team');
  assert.equal(document.body.textContent.includes('No bots to add yet.'), false, 'never the false "No bots to add yet."');
  const line = dialogFailLine();
  assert.equal(!!line, true, 'Team Members says the bots could not load');
  assert.equal(line.textContent.replace(/\s+/g, ' ').trim(), "Couldn't load bots. Retry");
  assert.equal(line.getAttribute('role'), 'status');
  const retry = [...line.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Retry');
  assert.equal(!!retry, true, 'a Retry button');
  assert.equal(retry.getAttribute('type'), 'button');
  assert.equal(retry.hasAttribute('disabled'), false, 'never disabled (that would drop keyboard focus)');
  const before = calls['/api/kwants'];
  retry.focus();
  retry.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await tick();
  assert.equal(retry.getAttribute('aria-disabled'), 'true', 'aria-disabled while it retries');
  assert.equal(document.activeElement === retry, true, 'focus stays on Retry while it retries');
  plan = { '/api/teams': 'empty' };
  assert.equal(await waitFor(() => membersText().includes('Pim')), true, 'Retry loads the bots into Team Members');
  assert.ok(calls['/api/kwants'] > before, 'Retry asked the server again');
  assert.equal(!!dialogFailLine(), false, 'the line goes away');
  assert.equal(document.body.textContent.includes('No bots to add yet.'), false, 'and no "No bots to add yet."');
  await tick();
  const lead = document.querySelector('[data-new-team-lead]');
  assert.equal(!!lead && document.activeElement === lead, true, 'focus goes on to the Team lead picker');
  assert.equal(crashes.length, 0, 'no render error');
});

test('New team in a space that really has no bots still says "No bots to add yet."', async () => {
  plan = { '/api/kwants': 'empty', '/api/teams': 'empty' };
  const host = await open();
  await waitFor(() => (calls['/api/kwants'] ?? 0) >= 1 && (calls['/api/teams'] ?? 0) >= 1, 3000);
  for (let i = 0; i < 20; i++) await tick();
  assert.equal(await newTeamDialog(host), true, 'the New team dialog opens from + New › Team');
  assert.equal(membersText().includes('No bots to add yet.'), true, 'the real empty state stays');
  assert.equal(!!dialogFailLine(), false, 'no failure line');
  assert.equal(crashes.length, 0, 'no render error');
});
