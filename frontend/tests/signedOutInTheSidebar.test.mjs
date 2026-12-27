// signed-out-in-the-sidebar-too: a sign-in was lost and nothing can run. The chat's card says "Sign in again", while the
// sidebar said "No account yet · Getting started" and a "Getting started" bar asked to start over. Now the sidebar's line
// names the account and opens it, and the bar stays away. Someone who never added an account sees what they saw before.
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
g.window.HTMLElement.prototype.scrollIntoView = () => {};
g.window.HTMLElement.prototype.scrollTo = () => {};
/** The live updates: `say(event)` hands the app one, as the server would. */
const streams = new Set();
class FakeEvents {
  constructor() {
    streams.add(this);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {
    streams.delete(this);
  }
}
const say = (event) => {
  for (const s of streams) s.onmessage?.({ data: JSON.stringify(event) });
};
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };
const consoleError = console.error;
console.error = (...a) => {
  if (!/Failed to load initial data|act\(|not wrapped in act/.test(a.map(String).join(' '))) consoleError(...a);
};

const engine = (id, status, more = {}) => ({ id, name: id, kind: 'cli', enabled: status !== 'disabled', status, ready: status === 'ready', models: [], ...more });
const account = (id, more = {}) => ({
  id, name: 'This machine', engine: 'claude', kind: 'system', space_id: 'spc_default', enabled: true, priority: 1, last_error: null,
  signed_in: false, account_label: null, ...more,
});
const LOST = account('prf_lost', { last_error: 'auth' });

let engines = [];
let accounts = [];
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
g.fetch = g.window.fetch = async (url, init) => {
  const p = new URL(String(url), 'http://localhost').pathname;
  if (init?.method && init.method !== 'GET') return json({});
  if (p === '/api/kwants') return json([{ id: 'k1', name: 'Pim', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }]);
  // Two channels, so the app can open on one that isn't #general: #general has its own first-run card instead of the bar.
  if (p === '/api/channels') return json([{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }, { id: 'ch2', name: 'plums', kwant_ids: ['k1'], created_at: '' }]);
  if (p === '/api/engines') return json({ engines });
  if (p === '/api/profiles') return json(accounts);
  if (p === '/api/settings') return json({});
  return json([]);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
const { React } = m;
const noop = () => {};
const waitFor = async (ok, ms = 6000) => {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    if (ok()) return true;
    await new Promise((r) => setTimeout(r, 20));
  }
  return ok();
};
const space = { id: 'spc_default', name: 'Default', icon: '', color: '', sort: 0, is_default: true, archived_at: null,
  created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 0, unread: 0 } };
let unmount = null;
afterEach(() => {
  unmount?.();
  unmount = null;
  document.body.replaceChildren();
  localStorage.clear();
});
/** The app on #plums, once its accounts line has settled. */
const open = async (withEngines, withAccounts) => {
  engines = withEngines;
  accounts = withAccounts;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const views = [];
  root.render(React.createElement(m.SpaceApp, {
    space, spaces: [space], initialView: null, initialTarget: { channelId: 'ch2' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop, onViewChange: (v) => views.push(v),
  }));
  unmount = () => root.unmount();
  await waitFor(() => /plums/.test(host.textContent) && !!line(host) && !/Checking/.test(line(host)));
  // The accounts and the engines come in separate answers: let both land.
  await new Promise((r) => setTimeout(r, 150));
  return { host, views };
};
// Strings and booleans only: a failed assert on a jsdom node makes node:test print the whole document.
const button = (host) => host.querySelector('[data-accounts-line]');
const line = (host) => button(host)?.textContent.trim() ?? '';
const bar = (host) => host.querySelector('[data-get-started-banner]') !== null;
const NEVER = 'No account yet · Getting started';
const SIGNED_OUT = 'Claude is signed out · Sign in again';
const KEY_REFUSED = "Claude's key no longer works · Update key";

test('a lost Claude sign-in: the line says so, and a press opens that account', async () => {
  const { host, views } = await open([engine('claude', 'signed_out')], [account('prf_other', { priority: 0, name: 'Spare', kind: 'subscription' }), LOST]);
  assert.equal(line(host), SIGNED_OUT);
  button(host).click();
  assert.equal(await waitFor(() => host.ownerDocument.querySelector('[data-account="prf_lost"]') !== null), true, 'Apps & accounts opens with the account in it');
  assert.equal(await waitFor(() => document.activeElement?.closest?.('[data-account]')?.getAttribute('data-account') === 'prf_lost'), true, 'and lands on that account');
  assert.equal(views.some((v) => v?.kind === 'settings'), true);
});

test('a lost Claude sign-in: no "Getting started" bar', async () => {
  const { host } = await open([engine('claude', 'signed_out')], [LOST]);
  assert.equal(line(host) !== '', true, 'the line is there');
  assert.equal(bar(host), false);
});

test('never an account: the line and the bar as before', async () => {
  const { host } = await open([engine('claude', 'signed_out')], [account('prf_new')]);
  assert.equal(line(host), NEVER);
  assert.equal(bar(host), true);
});

test('another engine is called by its own name', async () => {
  const { host } = await open([engine('claude', 'not_installed'), engine('codex', 'signed_out')], [account('prf_codex', { engine: 'codex', last_error: 'auth' })]);
  assert.equal(line(host), 'Codex is signed out · Sign in again');
});

test('signing in again: the line goes back without a reload', async () => {
  const real = window.setTimeout;
  // The app looks again every 30 s while nothing can run; here that is a moment.
  window.setTimeout = (f, ms, ...a) => real(f, ms === 30_000 ? 60 : ms, ...a);
  try {
    const { host } = await open([engine('claude', 'signed_out')], [LOST]);
    assert.equal(line(host), SIGNED_OUT);
    engines = [engine('claude', 'ready')];
    assert.equal(await waitFor(() => !line(host).includes('signed out')), true);
    assert.equal(bar(host), false);
  } finally {
    window.setTimeout = real;
  }
});

test('the account read again without its error: the line goes back too', async () => {
  const { host } = await open([engine('claude', 'signed_out')], [LOST]);
  assert.equal(line(host), SIGNED_OUT);
  accounts = [account('prf_lost')];
  say({ type: 'profile_switched', data: {} });
  assert.equal(await waitFor(() => line(host) === NEVER), true);
});

test('its engine off, or the account itself off: as before', async () => {
  const off = await open([engine('claude', 'disabled'), engine('codex', 'signed_out')], [LOST]);
  assert.equal(line(off.host), NEVER);
  assert.equal(bar(off.host), true);
  unmount();
  document.body.replaceChildren();
  const accountOff = await open([engine('claude', 'signed_out')], [{ ...LOST, enabled: false }]);
  assert.equal(line(accountOff.host), NEVER);
});

test('one lost and one working: the "signed in" line, no bar', async () => {
  const { host } = await open([engine('claude', 'signed_out'), engine('codex', 'ready', { name: 'Codex' })], [LOST, account('prf_codex', { engine: 'codex', signed_in: true })]);
  assert.match(line(host), /^Codex · signed in$/);
  assert.equal(bar(host), false);
});

test('a refused key: its own words, for a key account and for a key saved on this computer', async () => {
  // The server's own answer after a refusal; `the_sidebars_answer_for_a_refused_key` in tests/refused_key_is_not_ready_test.rs holds it to this.
  const refused = engine('anthropic_api', 'not_installed', { name: 'Anthropic API', kind: 'api', detail: 'No API key: add one in Settings', ready: false, uses: null });
  const keyed = await open([engine('claude', 'not_installed'), refused], [account('prf_key', { name: 'Work', kind: 'api_key', has_key: true, signed_in: true, account_label: 'API key', last_error: 'auth' })]);
  assert.equal(line(keyed.host), KEY_REFUSED);
  assert.equal(bar(keyed.host), false);
  unmount();
  document.body.replaceChildren();
  const saved = await open([engine('claude', 'not_installed'), engine('anthropic_api', 'signed_out', { kind: 'api' })], [{ ...LOST, account_label: 'API key', signed_in: true }]);
  assert.equal(line(saved.host), KEY_REFUSED);
  unmount();
  document.body.replaceChildren();
  // A Custom API account goes by its own name; a very long one is shortened, never the words after it.
  const custom = await open([engine('claude', 'not_installed'), engine('custom_api', 'error', { kind: 'api' })], [account('prf_custom', { name: 'Reading room on the second floor', engine: 'custom', kind: 'custom_api', last_error: 'auth' })]);
  assert.equal(line(custom.host), "Reading room on the…'s key no longer works · Update key");
});

test('several lost: the one the space uses first', async () => {
  const { host } = await open([engine('claude', 'signed_out'), engine('codex', 'signed_out')], [{ ...LOST, priority: 2 }, account('prf_codex', { engine: 'codex', last_error: 'auth', priority: 1 })]);
  assert.equal(line(host), 'Codex is signed out · Sign in again');
});
