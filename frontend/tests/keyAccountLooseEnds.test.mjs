// key-account-loose-ends: with no account ready the page points at what each one needs, and an account without the key
// it needs has one main button, Add key. The last three tests pin what already worked and nothing checked.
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
  export { accountGroups, failoverOrder, isRanked } from './src/failover';
  export { AccountPriority } from './src/components/AccountPriority';
  export { AppsAccounts } from './src/components/AppsAccounts';
  export { AccountList } from './src/components/EngineAccounts';
  export { EnginesPanel } from './src/components/EnginesPanel';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
`);
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
const h = m.createElement;
const NOW = Date.parse('2026-12-27T12:00:00Z');

const profile = (over) => ({
  id: 'p', engine: 'claude', name: 'Personal', kind: 'cli_home', enabled: true, is_default: false, priority: 10,
  home_dir: null, has_key: false, signed_in: true, account_label: null, limited_until: null, last_error: null, ...over,
});
const apiKey = (over = {}) => profile({ id: 'work-key', name: 'Work', kind: 'api_key', signed_in: null, ...over });
const custom = (over = {}, server = {}) => profile({
  id: 'my-server', engine: 'custom', name: 'My server', kind: 'custom_api', signed_in: null, ...over,
  custom: server && { protocol: 'openai-chat', base_url: 'http://localhost:8000/v1', model: null, status: 'ready', detail: 'Connected · 2 models', checked_at: null, models: [], supports_tools: true, ...server },
});
/** A service known to need a key; its check passes without one. */
const openRouter = (over = {}, server = {}) => custom({ id: 'router', name: 'Spare models', ...over }, { base_url: 'https://openrouter.ai/api/v1', ...server });
/** Its own check said it wants a key, or refused the one it has. */
const refusedByCheck = (over = {}) => custom({ id: 'team', name: 'Team server', ...over }, { base_url: 'https://llm.example.test/v1', status: 'key_rejected', detail: 'The server needs an API key (HTTP 401). Add one to this account.' });

const engine = (id, over = {}) => ({ id, name: id, kind: 'cli', status: 'ready', detail: null, version: '1', models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const ENGINES = [
  engine('claude', { name: 'Claude Code CLI' }), engine('codex', { name: 'Codex CLI', status: 'not_installed', ready: false }),
  engine('anthropic_api', { name: 'Claude API', kind: 'api' }), engine('custom_api', { name: 'Custom API', kind: 'api' }),
];
const engineOf = (p) => ENGINES.find((e) => e.id === (p.engine === 'custom' ? 'custom_api' : p.kind === 'api_key' ? 'anthropic_api' : p.engine));
const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const html = (node) => {
  const host = document.createElement('div');
  host.innerHTML = m.renderToStaticMarkup(node);
  return host;
};
const order = (profiles) => html(h(m.AccountPriority, { profiles, engines: ENGINES, onChanged: async () => {}, onSignIn: () => {}, onAddAccount: () => {}, now: NOW }));
const usedIds = (profiles) => m.accountGroups(m.failoverOrder(profiles), engineOf, NOW).used.map((p) => p.id);

/** The account card's key and check buttons as "words: main" or "words: quiet"; null for one it doesn't have. */
const buttons = (p) => {
  const all = [...html(h(m.AccountList, { engine: engineOf(p), accounts: [p], onChanged: async () => {} })).querySelectorAll(`[data-profile-id="${p.id}"] button`)];
  const say = (b) => (b ? `${text(b)}: ${b.classList.contains('bg-sky-600') ? 'main' : 'quiet'}` : null);
  return { key: say(all.find((b) => b.hasAttribute('data-key-button'))), check: say(all.find((b) => text(b) === 'Check again')) };
};

test('with accounts but none ready the page says each one shows what it needs, whatever is missing', () => {
  const cases = {
    off: profile({ enabled: false }), 'signed out': profile({ signed_in: false }), 'no key': apiKey(), 'a known service without a key': openRouter(),
    'key refused': apiKey({ has_key: true, last_error: 'auth' }), 'not installed': profile({ engine: 'codex', kind: 'system' }),
  };
  for (const [name, list] of [...Object.entries(cases).map(([k, p]) => [k, [p]]), ['all of them', Object.values(cases).map((p, i) => ({ ...p, id: `a${i}` }))]]) {
    assert.deepEqual(usedIds(list), [], `${name}: nothing is ready`);
    assert.equal(text(order(list).querySelector('[data-none-ready]')), 'No account is ready to use yet. Each one below shows what it needs.', name);
  }
});

test('Add key is the main button on a service known to need a key, also when its check passes', () => {
  assert.deepEqual(buttons(openRouter()), { key: 'Add key: main', check: 'Check again: quiet' });
});

test('Check again is quiet while the key it needs is missing', () => {
  assert.deepEqual(buttons(refusedByCheck()), { key: 'Add key: main', check: 'Check again: quiet' });
  for (const status of ['unreachable', 'error']) assert.equal(buttons(openRouter({}, { status })).check, 'Check again: quiet', status);
});

test('guard: a server not known to need a key keeps Add key quiet, also after it refused a turn', () => {
  for (const last_error of [null, 'auth']) {
    assert.deepEqual(buttons(custom({ last_error })), { key: 'Add key: quiet', check: 'Check again: quiet' });
    assert.deepEqual(buttons(custom({ last_error }, { status: 'unreachable' })), { key: 'Add key: quiet', check: 'Check again: main' });
  }
  assert.equal(m.accountState(custom({ last_error: 'auth' }), NOW).label, 'No key', 'the label alone doesn’t decide');
});

test('a refused key makes Replace key the one main button, a saved one stays quiet, and API key accounts are as before', () => {
  assert.deepEqual(buttons(refusedByCheck({ has_key: true })), { key: 'Replace key: main', check: 'Check again: quiet' });
  assert.deepEqual(buttons(openRouter({ has_key: true })), { key: 'Replace key: quiet', check: 'Check again: quiet' });
  assert.deepEqual(buttons(apiKey()), { key: 'Add key: main', check: null });
  assert.deepEqual(buttons(apiKey({ has_key: true })), { key: 'Replace key: quiet', check: null });
});

test('in every state an account has at most one main button, and "Key rejected" always makes it Replace key', () => {
  const either = [true, false], errors = [null, 'auth', 'unchecked'], states = [];
  for (const enabled of either) for (const last_error of errors) {
    for (const signed_in of [...either, null]) states.push(profile({ enabled, last_error, signed_in }));
    for (const has_key of either) {
      states.push(apiKey({ enabled, last_error, has_key }), custom({ enabled, last_error, has_key }, null));
      for (const status of ['ready', 'unreachable', 'key_rejected', 'error', null]) for (const make of [custom, openRouter]) states.push(make({ enabled, last_error, has_key }, { status, detail: null }));
    }
  }
  let refused = 0;
  for (const p of states) {
    const row = html(h(m.AccountList, { engine: engineOf(p), accounts: [p], onChanged: async () => {} })).querySelector(`[data-profile-id="${p.id}"]`);
    const main = [...row.querySelectorAll('button:not([role="switch"])')].filter((b) => b.classList.contains('bg-sky-600')).map(text), at = JSON.stringify(p);
    assert.ok(main.length <= 1, `${main.join(' and ')}: ${at}`);
    if (row.dataset.state === 'Key rejected') { refused++; assert.deepEqual(main, ['Replace key'], at); }
  }
  assert.ok(refused > 10, `only ${refused} states say "Key rejected"`);
});

test('guard: without any account it still says "No AI accounts yet." with Add an account', () => {
  assert.equal(text(order([]).querySelector('[data-none-ready]')), 'No AI accounts yet. Add an account');
});

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};

test('guard: Sign in on a sign-in account goes to the AI’s own card, not to the account’s', async () => {
  const accounts = [profile({ id: 'home', name: 'Home' }), profile({ id: 'out', name: 'Old login', signed_in: false, priority: 20 })];
  const api = { engines: ENGINES, error: null, rechecking: false, recheck: async () => {}, setEnabled: async () => {}, reload: async () => {} };
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  try {
    root.render(h(m.AppsAccounts, {
      spaceName: 'Home', spaceMode: 'ask', kwants: [], phone: false, data: { connections: [], counts: {}, vault: { status: 'ok' }, catalog: [] },
      profiles: accounts, engines: ENGINES, advanced: () => null,
      manageAccounts: () => h(m.EnginesPanel, { api, accounts: { profiles: accounts, error: null, reload: async () => {} }, hideRoutes: true, now: NOW }),
    }));
    await settle();
    const btn = host.querySelector('[data-group="not-used"] [data-account="out"] button');
    assert.match(text(btn), /^Sign in/);
    btn.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
    await settle();
    const at = document.activeElement;
    assert.ok(host.querySelector('[data-manage-accounts] [data-profile-id="out"]'), 'the account has a card of its own there');
    assert.equal(at.closest('[data-manage-accounts] [data-engine]')?.dataset.engine, 'claude', 'focus is in Claude’s card');
    assert.equal(at.closest('[data-profile-id]')?.dataset.profileId, undefined, 'and not in the account’s');
  } finally {
    root.unmount();
    host.remove();
  }
});

test('guard: the order leaves a key account out as refused only when a turn really was refused', () => {
  const ok = profile({ id: 'ok', priority: 90 });
  // Only the server's check said no: bots may still try it, so it keeps its place.
  const checkOnly = refusedByCheck({ has_key: true });
  assert.equal(m.accountState(checkOnly, NOW).label, 'Key rejected');
  assert.deepEqual(usedIds([checkOnly, ok]), ['team', 'ok']);
  assert.equal(m.isRanked(checkOnly, engineOf(checkOnly), NOW), true);
  const turn = refusedByCheck({ has_key: true, last_error: 'auth' });
  assert.deepEqual(usedIds([turn, ok]), ['ok']);
  assert.equal(m.isRanked(turn, engineOf(turn), NOW), false);
});

test('guard: a refused custom account without its server’s details is told to add a key only if it needs one', () => {
  const bare = custom({ last_error: 'auth' }, null);
  assert.equal(bare.custom, null);
  assert.deepEqual(m.accountState(bare, NOW), { label: 'No key', tone: 'warn', detail: 'The server refused the last request. Add a key if it needs one.' });
  assert.deepEqual(buttons(bare), { key: 'Add key: quiet', check: 'Check again: quiet' });
});
