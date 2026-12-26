// refused-key-says-key-rejected: an account whose own key was refused says so in Settings, not "Needs sign-in" or
// "Signed out", and its button is about the key. It stays under "Not used"; sign-in accounts keep their words.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.CSS ??= { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const m = await loadBundled(`
  export { accountState, customKindText, profileStatus } from './src/profiles';
  export { accountGroups, isRanked, priorityStatus } from './src/failover';
  export { AccountPriority } from './src/components/AccountPriority';
  export { AppsAccounts } from './src/components/AppsAccounts';
  export { AccountList } from './src/components/EngineAccounts';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
const h = m.createElement;
const NOW = Date.parse('2026-12-26T12:00:00Z');

const profile = (over) => ({
  id: 'p', engine: 'claude', name: 'Work', kind: 'cli_home', enabled: true, is_default: false, priority: 10,
  home_dir: null, has_key: false, signed_in: null, account_label: null, limited_until: null, last_error: 'auth', ...over,
});
const apiKey = (over = {}) => profile({ id: 'work-key', kind: 'api_key', has_key: true, ...over });
const custom = (over = {}, server = {}) => profile({
  id: 'my-server', engine: 'custom', name: 'My server', kind: 'custom_api', has_key: true, ...over,
  custom: { protocol: 'openai-chat', base_url: 'http://localhost:8000/v1', model: null, status: 'ready', detail: 'Connected · 2 models', checked_at: null, models: [], supports_tools: true, ...server },
});
const OPENROUTER = 'https://openrouter.ai/api/v1';
const engine = (id, over = {}) => ({ id, name: id, kind: 'cli', status: 'ready', detail: null, version: '1', models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const ENGINES = [engine('claude', { name: 'Claude' }), engine('codex'), engine('custom_api', { name: 'Custom API', kind: 'api' })];
const engineOf = (p) => ENGINES.find((e) => e.id === (p.engine === 'custom' ? 'custom_api' : p.engine));
const state = (p) => m.accountState(p, NOW);
const REJECTED = { label: 'Key rejected', tone: 'error', detail: 'The key no longer works. Replace it.' };

test('a refused API key says the key was rejected', () => {
  assert.deepEqual(state(apiKey()), REJECTED);
});

test('a refused Custom API key says so too, in the server’s own words when its check agrees', () => {
  assert.deepEqual(state(custom()), REJECTED);
  const said = 'The server refused the API key (HTTP 401). Check the key.';
  assert.deepEqual(state(custom({}, { status: 'key_rejected', detail: said })), { ...REJECTED, detail: said });
  assert.deepEqual(state(custom({}, { status: 'key_rejected', detail: null })), REJECTED);
  assert.match(m.customKindText(custom()), /key refused$/, 'never "key saved" beside it');
});

test('a removed key that still has the refusal says No key, and asks for one only where one is needed', () => {
  const add = { label: 'No key', tone: 'warn', detail: 'Add a key to use it' };
  assert.deepEqual(state(apiKey({ has_key: false })), add);
  assert.deepEqual(state(custom({ has_key: false }, { base_url: OPENROUTER })), add);
  const needs = 'The server needs an API key (HTTP 401). Add one to this account.';
  assert.deepEqual(state(custom({ has_key: false }, { status: 'key_rejected', detail: needs })), { ...add, detail: needs });
  // A local server may need none, so nothing is claimed about it.
  assert.deepEqual(state(custom({ has_key: false })), { ...add, detail: 'The server refused the last request. Add a key if it needs one.' });
});

test('the account order and the bot’s account picker say Key rejected or No key', () => {
  for (const p of [apiKey(), custom()]) {
    assert.deepEqual(m.priorityStatus(p, engineOf(p), NOW), { tone: 'error', label: 'Key rejected' });
    assert.deepEqual(m.profileStatus(p, NOW), { tone: 'error', text: 'Key rejected' });
  }
  for (const p of [apiKey({ has_key: false }), custom({ has_key: false })]) {
    assert.deepEqual(m.priorityStatus(p, engineOf(p), NOW), { tone: 'warn', label: 'No key' });
  }
});

const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();

test('its row in the account order offers Replace key or Add key, not Sign in', () => {
  const profiles = [apiKey(), custom({ id: 'gone', name: 'Old server', has_key: false }), profile({ id: 'ok', name: 'Personal', signed_in: true, last_error: null })];
  const host = document.createElement('div');
  host.innerHTML = m.renderToStaticMarkup(h(m.AccountPriority, { profiles, engines: ENGINES, onChanged: async () => {}, onSignIn: () => {}, now: NOW }));
  const row = (id) => host.querySelector(`[data-group="not-used"] [data-account="${id}"]`);
  assert.match(text(row('work-key')), /Work · Key rejected/);
  assert.match(text(row('work-key').querySelector('button')), /^Replace key for /);
  assert.match(text(row('gone')), /Old server · No key/);
  assert.match(text(row('gone').querySelector('button')), /^Add key for /);
  assert.doesNotMatch(text(host.querySelector('[data-group="not-used"]')), /Sign in|Signed out/);
});

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};

test('Replace key in the account order lands on that account’s key button', async () => {
  const accounts = [profile({ id: 'home', name: 'Home', signed_in: true, last_error: null }), apiKey({ priority: 20 })];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  try {
    root.render(h(m.AppsAccounts, {
      spaceName: 'Home', spaceMode: 'ask', kwants: [], phone: false, data: { connections: [], counts: {}, vault: { status: 'ok' }, catalog: [] },
      profiles: accounts, engines: ENGINES, advanced: () => null,
      manageAccounts: () => h(m.AccountList, { engine: ENGINES[0], accounts, onChanged: async () => {} }),
    }));
    await settle();
    const btn = host.querySelector('[data-account-order] [data-account="work-key"] button');
    assert.match(text(btn), /^Replace key/);
    btn.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await settle();
    const card = host.querySelector('[data-manage-accounts] [data-profile-id="work-key"]');
    assert.ok(card?.contains(document.activeElement), 'focus is in the account’s own card');
    assert.ok(document.activeElement.hasAttribute('data-key-button'));
  } finally {
    root.unmount();
    host.remove();
  }
});

test('guard: an account whose key was refused stays out of the order bots use', () => {
  const ok = profile({ id: 'ok', signed_in: true, last_error: null, priority: 90 });
  const lost = [apiKey(), apiKey({ id: 'gone', has_key: false }), custom(), custom({ id: 'gone2', has_key: false })];
  const { used, notUsed } = m.accountGroups([...lost, ok], engineOf, NOW);
  assert.deepEqual(used.map((p) => p.id), ['ok']);
  assert.deepEqual(notUsed.map((x) => x.p.id), ['work-key', 'gone', 'my-server', 'gone2']);
  for (const p of lost) assert.equal(m.isRanked(p, engineOf(p), NOW), false, p.id);
});

test('guard: sign-in accounts and This machine keep their words for the same error', () => {
  const words = { label: 'Needs sign-in', tone: 'error', detail: 'Its login stopped working. Sign in again.' };
  const system = profile({ id: 'sys', kind: 'system', name: 'This machine', account_label: 'API key' });
  for (const p of [profile(), system]) {
    assert.deepEqual(state(p), words);
    assert.equal(m.priorityStatus(p, undefined, NOW).label, 'Signed out');
    assert.equal(m.accountGroups([p], () => undefined, NOW).notUsed[0].reason, 'signed_out');
  }
});
