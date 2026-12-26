// no-key-means-not-used: an account that needs a key and has none is under "Not used" with "Add key", whether or not
// the server still remembers that the old key was refused. A custom server that needs no key stays in the used list.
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
  export { accountState } from './src/profiles';
  export { accountGroups, failoverOrder, isRanked, moveAccount, priorityStatus, priorityUpdates, splitRanked } from './src/failover';
  export { signInEnds } from './src/signInEnds';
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
  id: 'p', engine: 'claude', name: 'Personal', kind: 'cli_home', enabled: true, is_default: false, priority: 10,
  home_dir: null, has_key: false, signed_in: true, account_label: null, limited_until: null, last_error: null, ...over,
});
const apiKey = (over = {}) => profile({ id: 'work-key', name: 'Work', kind: 'api_key', signed_in: false, ...over });
const custom = (over = {}, server = {}) => profile({
  id: 'my-server', engine: 'custom', name: 'My server', kind: 'custom_api', ...over,
  custom: { protocol: 'openai-chat', base_url: 'http://localhost:8000/v1', model: null, status: 'ready', detail: 'Connected · 2 models', checked_at: null, models: [], supports_tools: true, ...server },
});
const WANTS = 'The server needs an API key (HTTP 401). Add one to this account.';
/** Its own check said it wants a key. */
const asksForKey = (over = {}) => custom({ id: 'asks', name: 'Team server', ...over }, { base_url: 'https://llm.example.test/v1', status: 'key_rejected', detail: WANTS });
/** OpenRouter lists its models to anyone, so its check passes without a key. */
const openRouter = (over = {}) => custom({ id: 'router', name: 'Spare models', ...over }, { base_url: 'https://openrouter.ai/api/v1' });

const engine = (id, over = {}) => ({ id, name: id, kind: 'cli', status: 'ready', detail: null, version: '1', models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const ENGINES = [engine('claude', { name: 'Claude' }), engine('anthropic_api', { name: 'Claude API', kind: 'api' }), engine('custom_api', { name: 'Custom API', kind: 'api' })];
const cardOf = (p) => (p.engine === 'custom' ? 'custom_api' : p.kind === 'api_key' ? 'anthropic_api' : p.engine);
const engineOf = (p) => ENGINES.find((e) => e.id === cardOf(p));
const state = (p) => m.accountState(p, NOW);
const groups = (list) => m.accountGroups(m.failoverOrder(list), engineOf, NOW);
const ids = (list) => list.map((p) => p.id);
const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const order = (profiles) => {
  const host = document.createElement('div');
  host.innerHTML = m.renderToStaticMarkup(h(m.AccountPriority, { profiles, engines: ENGINES, onChanged: async () => {}, onSignIn: () => {}, now: NOW }));
  return host;
};
const notUsedRow = (host, id) => host.querySelector(`[data-group="not-used"] [data-account="${id}"]`);
const ok = profile({ id: 'ok', priority: 90 });

test('an API key account without a key, never refused, is under Not used with Add key', () => {
  const host = order([apiKey(), ok]);
  assert.match(text(notUsedRow(host, 'work-key')), /Work · No key/);
  assert.match(text(notUsedRow(host, 'work-key').querySelector('button')), /^Add key for /);
  assert.equal(host.querySelector('[data-group="first"] [data-account]').dataset.account, 'ok');
});

test('a custom server that asks for a key says No key once its key is gone, not Key rejected', () => {
  assert.deepEqual(state(asksForKey()), { label: 'No key', tone: 'warn', detail: WANTS });
  const host = order([asksForKey(), ok]);
  assert.match(text(notUsedRow(host, 'asks')), /Team server · No key/);
  assert.match(text(notUsedRow(host, 'asks').querySelector('button')), /^Add key for /);
});

test('a service known to need a key says No key without one, also when its check passes or can’t connect', () => {
  assert.deepEqual(state(openRouter()), { label: 'No key', tone: 'warn', detail: 'Add a key to use it' });
  const down = { ...openRouter(), custom: { ...openRouter().custom, status: 'unreachable', detail: 'Nothing is answering' } };
  assert.equal(state(down).label, 'No key');
  assert.deepEqual(ids(groups([openRouter(), ok]).used), ['ok']);
});

test('a missing key reads the same with and without the old refusal', () => {
  for (const make of [apiKey, asksForKey, openRouter]) {
    const [kept, forgotten] = [make({ last_error: 'auth' }), make()];
    assert.equal(state(kept).label, 'No key', kept.id);
    assert.deepEqual(state(forgotten), state(kept), kept.id);
    for (const p of [kept, forgotten]) {
      assert.deepEqual(ids(groups([p, ok]).notUsed.map((x) => x.p)), [p.id]);
      assert.equal(m.isRanked(p, engineOf(p), NOW), false, p.id);
    }
  }
});

test('it leaves the used list without touching the others’ order, and comes back to its place with a key', () => {
  const others = [profile({ id: 'a', priority: 10 }), profile({ id: 'b', priority: 30 }), profile({ id: 'c', priority: 40 })];
  const without = groups([...others, apiKey({ priority: 20 })]);
  assert.deepEqual(ids(without.used), ['a', 'b', 'c']);
  assert.deepEqual(without.used.map((p) => p.priority), [10, 30, 40], 'their saved numbers are as they were');
  assert.deepEqual(ids(groups([...others, apiKey({ priority: 20, has_key: true })]).used), ['a', 'work-key', 'b', 'c']);
  // Moving another account meanwhile numbers it after the ones the person ordered.
  const { ranked, unranked } = m.splitRanked(m.failoverOrder([...others, apiKey({ priority: 20 })]), engineOf, NOW);
  assert.deepEqual(m.priorityUpdates(m.moveAccount(ranked, 2, 0), unranked), [{ id: 'c', priority: 10 }, { id: 'a', priority: 20 }, { id: 'work-key', priority: 40 }]);
});

test('an account without a key is no backup for a sign-in that ends tomorrow', () => {
  const ending = profile({ id: 'ending', sign_in_ends: '2026-12-27' });
  const ask = (accounts) => m.signInEnds({ accounts, engines: ENGINES, bots: [{ id: 'ann', name: 'Ann', preferred_model: 'auto' }], now: NOW }).item?.accountId;
  assert.equal(ask([ending]), 'ending');
  assert.equal(ask([ending, apiKey({ priority: 20, has_key: true })]), undefined);
  assert.equal(ask([ending, apiKey({ priority: 20 })]), 'ending');
});

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};

test('Add key in the account order lands on that account’s key button', async () => {
  for (const lost of [apiKey({ priority: 20 }), asksForKey({ priority: 20 })]) {
    const accounts = [profile({ id: 'home', name: 'Home' }), lost];
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = m.createRoot(host);
    try {
      root.render(h(m.AppsAccounts, {
        spaceName: 'Home', spaceMode: 'ask', kwants: [], phone: false, data: { connections: [], counts: {}, vault: { status: 'ok' }, catalog: [] },
        profiles: accounts, engines: ENGINES, advanced: () => null,
        manageAccounts: () => h(m.AccountList, { engine: engineOf(lost), accounts: [lost], onChanged: async () => {} }),
      }));
      await settle();
      const btn = notUsedRow(host, lost.id)?.querySelector('button');
      assert.match(text(btn), /^Add key/, lost.id);
      btn.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
      await settle();
      const card = host.querySelector(`[data-manage-accounts] [data-profile-id="${lost.id}"]`);
      assert.ok(card?.contains(document.activeElement), 'focus is in the account’s own card');
      assert.ok(document.activeElement.hasAttribute('data-key-button'));
      assert.equal(text(document.activeElement), 'Add key');
    } finally {
      root.unmount();
      host.remove();
    }
  }
});

test('guard: a custom server not known to need a key stays used and is never told it needs one', () => {
  const says = { ready: 'Ready', unreachable: 'Can’t connect', error: 'Error', null: 'Not checked' };
  for (const status of ['ready', 'unreachable', 'error', null]) {
    const p = custom({}, { status, detail: null });
    assert.equal(state(p).label, says[status]);
    assert.doesNotMatch(state(p).detail, /key/i);
    assert.deepEqual(ids(groups([p, ok]).used), ['my-server', 'ok'], String(status));
  }
});

test('guard: Off and out of usage keep their words and place without a key', () => {
  for (const make of [apiKey, asksForKey, openRouter]) {
    const off = make({ enabled: false });
    assert.equal(state(off).label, 'Off');
    assert.equal(groups([off, ok]).notUsed[0].reason, 'off');
    const out = make({ limited_until: '2026-12-26T15:00:00Z' });
    assert.equal(state(out).label, 'Out of usage');
    assert.match(m.priorityStatus(out, engineOf(out), NOW).label, /^Out until /);
    assert.deepEqual(ids(groups([out, ok]).used), [out.id, 'ok']);
  }
});

test('guard: a key that is still there keeps its words and place', () => {
  assert.equal(state(apiKey({ has_key: true })).label, 'Ready');
  assert.equal(state(apiKey({ has_key: true, last_error: 'unchecked' })).label, 'Not checked');
  assert.equal(state(openRouter({ has_key: true })).label, 'Ready');
  const refused = [apiKey({ has_key: true, last_error: 'auth' }), asksForKey({ has_key: true, last_error: 'auth' })];
  const host = order([...refused, ok]);
  for (const p of refused) {
    assert.match(text(notUsedRow(host, p.id)), /Key rejected/);
    assert.match(text(notUsedRow(host, p.id).querySelector('button')), /^Replace key for /);
  }
});

test('guard: sign-in accounts and This machine never say No key', () => {
  const system = (over) => profile({ id: 'sys', kind: 'system', name: 'This machine', ...over });
  for (const make of [profile, system]) {
    assert.equal(state(make({})).label, 'Ready');
    assert.equal(state(make({ signed_in: false })).label, 'Needs sign-in');
    assert.equal(state(make({ signed_in: null })).label, 'Unknown');
    assert.deepEqual(state(make({ last_error: 'auth' })), { label: 'Needs sign-in', tone: 'error', detail: 'Its login stopped working. Sign in again.' });
  }
  assert.equal(groups([profile({ signed_in: false })]).notUsed[0].reason, 'signed_out');
});
