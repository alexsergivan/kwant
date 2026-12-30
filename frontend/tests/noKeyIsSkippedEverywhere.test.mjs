// no-key-is-skipped-everywhere: "What runs your bots" leaves out an account that needs a key and has none wherever
// another account can run, as the server does. And when the server can't read the saved keys, its list fails as a
// whole: the page keeps the accounts it showed, and never says "No key".
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.CSS ??= { escape: (x) => String(x).replace(/[^\w-]/g, (c) => '\\' + c) };
after(() => dom.window.close());

/** What GET /api/profiles answers now: [status, body]. */
let answer = [200, []];
g.fetch = dom.window.fetch = async (url) => {
  const [status, body] = String(url).startsWith('/api/profiles') ? answer : [404, { error: 'not found' }];
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
};

const m = await loadBundled(`
  export { CUSTOM_PRESETS, accountRoutable } from './src/profiles';
  export { routeSummary, tryOrder } from './src/routing';
  export { AppsAccounts } from './src/components/AppsAccounts';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
const h = m.createElement;
const NOW = Date.parse('2026-12-27T12:00:00Z');

const account = (id, over = {}) => ({
  id, engine: 'claude', name: id, kind: 'api_key', enabled: true, is_default: false, priority: 10, home_dir: null, has_key: false,
  signed_in: true, account_label: null, limited_until: null, last_error: null, ...over,
});
/** A Custom API account whose last check passed: OpenRouter and NVIDIA list their models to anyone. */
const server = (id, base_url, over = {}) => account(id, {
  engine: 'custom', kind: 'custom_api', ...over,
  custom: { protocol: 'openai-chat', base_url, model: null, status: 'ready', detail: 'Connected · 1 model', checked_at: null, models: [], supports_tools: true },
});
const home = server('home', 'http://localhost:8000/v1', { priority: 20 });
const customApi = { id: 'custom_api', name: 'Custom API', kind: 'api', status: 'ready', detail: null, version: null, models: [], checked_at: null, enabled: true, ready: true, uses: null };
const urls = (needsKey) => m.CUSTOM_PRESETS.filter((p) => p.needsKey === needsKey).flatMap((p) => Object.values(p.urls));
const tried = (list) => m.tryOrder(list, 'custom', NOW).map((p) => p.id);
const row = (list) => m.routeSummary([customApi], list, NOW)[0];

// ---- must fail without the change ----

test('every service that needs a key is skipped without one when another account can run', () => {
  const services = urls(true);
  assert.ok(services.includes('https://openrouter.ai/api/v1') && services.includes('https://integrate.api.nvidia.com/v1'));
  for (const url of services) {
    for (const base of [url, `${url}/`]) {
      const p = server('service', base);
      assert.equal(m.accountRoutable(p, NOW), false, base);
      assert.deepEqual(tried([p, home]), ['home'], base);
      assert.deepEqual([row([p, home]).account.name, row([p, home]).then, row([p, home]).note], ['home', [], null], base);
    }
  }
});

test('it is no backup either: not named after the account that runs first', () => {
  const p = server('service', 'https://openrouter.ai/api/v1', { priority: 30 });
  assert.deepEqual(tried([home, p]), ['home']);
  assert.deepEqual(row([home, p]).then, []);
});

// ---- guards: pass with and without the change ----

test('guard: with its key a service is tried in its place', () => {
  for (const url of urls(true)) {
    const p = server('service', url, { has_key: true });
    assert.equal(m.accountRoutable(p, NOW), true, url);
    assert.deepEqual(tried([p, home]), ['service', 'home'], url);
  }
});

test('guard: a server of one’s own is tried without a key', () => {
  for (const url of [...urls(false), 'http://192.168.1.5:1234/v1', 'https://openrouter.ai.example.com/api/v1']) {
    const p = server('own', url);
    assert.equal(m.accountRoutable(p, NOW), true, url);
    assert.deepEqual(tried([p, home]), ['own', 'home'], url);
  }
});

test('guard: alone without its key, a service is still tried and says so, as an API key account does', () => {
  const p = server('service', 'https://openrouter.ai/api/v1');
  assert.deepEqual(tried([p]), ['service']);
  assert.deepEqual(m.tryOrder([account('key')], 'claude', NOW).map((x) => x.id), ['key']);
  assert.equal(row([p]).note, 'It has no key and nothing else is ready, so bots will stop and say so.');
});

const settle = async () => { for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0)); };

/** The page as it loads its own accounts. `reload` asks the server again, as the page does after a change. */
const openPage = async (t) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  t.after(() => { root.unmount(); host.remove(); });
  let accounts = null;
  const none = () => null;
  root.render(h(m.AppsAccounts, {
    spaceName: 'Home', spaceMode: 'ask', kwants: [], phone: false, data: { connections: [], counts: {}, vault: { status: 'ok' }, catalog: [] },
    engines: [customApi], advanced: none, manageAccounts: (shared) => ((accounts = shared.accounts), null),
  }));
  await settle();
  const manage = host.querySelector('[data-manage-accounts]');
  manage.open = true;
  manage.dispatchEvent(new window.Event('toggle'));
  await settle();
  return { host, words: () => host.textContent.replace(/\s+/g, ' ').trim(), state: () => accounts, reload: async () => { await accounts.reload(); await settle(); } };
};
const UNREADABLE = [500, { error: 'database error' }];

test('guard: when the saved keys can’t be read, the page keeps the accounts it showed', async (t) => {
  answer = [200, [server('Spare models', 'https://openrouter.ai/api/v1', { has_key: true }), home]];
  const page = await openPage(t);
  const before = page.words();
  assert.match(before, /Spare models/);
  answer = UNREADABLE;
  await page.reload();
  assert.equal(page.state().error, 'database error', 'the failed load did reach the page');
  assert.equal(page.words(), before);
  assert.doesNotMatch(page.words(), /No key/);
});

test('guard: when they can’t be read on the first load, it goes on loading, with no "No key" and no empty list', async (t) => {
  answer = UNREADABLE;
  const page = await openPage(t);
  assert.ok(page.host.querySelector('[data-ai-loading]'));
  assert.doesNotMatch(page.words(), /No key|database error/);
  answer = [200, [server('Spare models', 'https://openrouter.ai/api/v1', { has_key: true })]];
  await page.reload();
  assert.equal(page.host.querySelector('[data-ai-loading]'), null);
  assert.match(page.words(), /Spare models/);
});
