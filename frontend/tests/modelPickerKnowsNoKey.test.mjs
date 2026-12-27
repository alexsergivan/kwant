// model-picker-knows-no-key: an account that needs a key and has none is not offered in the model pickers and not counted
// on its AI's card, though its address answers without a key. "What runs your bots" keeps to what the server does.
import assert from 'node:assert/strict';
import test, { after, afterEach } from 'node:test';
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
let catalog = null;
g.fetch = dom.window.fetch = async (url) =>
  String(url).includes('/api/models/catalog') && catalog
    ? new Response(JSON.stringify(catalog), { status: 200, headers: { 'Content-Type': 'application/json' } })
    : new Response('not found', { status: 404 });

const m = await loadBundled(`
  export { accountRoutable, accountState, accountUsable, readyCustomAccounts } from './src/profiles';
  export { accountGroups, failoverOrder } from './src/failover';
  export { routeSummary, tryOrder } from './src/routing';
  export { engineRows } from './src/modelPick';
  export { ModelPicker } from './src/components/ModelPicker';
  export { ModelPickerPanel } from './src/components/BigModelPicker';
  export { EnginesPanel } from './src/components/EnginesPanel';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const NOW = Date.parse('2026-12-26T12:00:00Z');
const noop = () => {};

const model = (id) => ({ id, label: id, tier: null, default: false });
const custom = (over = {}, server = {}) => ({
  id: 'my-server', engine: 'custom', name: 'Home server', kind: 'custom_api', enabled: true, is_default: false, priority: 20,
  home_dir: null, has_key: false, signed_in: true, account_label: null, limited_until: null, last_error: null, ...over,
  custom: { protocol: 'openai-chat', base_url: 'http://localhost:8000/v1', model: null, status: 'ready', detail: 'Connected · 1 model', checked_at: null, models: [model('home-7b')], supports_tools: true, ...server },
});
/** OpenRouter lists its models to anyone, so its check passes without a key. */
const router = (over = {}, server = {}) => custom({ id: 'router', name: 'Spare models', priority: 10, ...over }, { base_url: 'https://openrouter.ai/api/v1', models: [model('spare-large'), model('spare-small')], ...server });
const home = custom();

const customEngine = (uses, over = {}) => ({
  id: 'custom_api', name: 'Custom API', kind: 'api', status: 'not_installed', detail: 'Runs on this space’s Custom API accounts', version: null, models: [],
  checked_at: null, enabled: true, ready: !!uses, uses: uses ? { profile_id: uses.id, label: uses.name } : null, ...over,
});
const claude = { id: 'claude', name: 'Claude Code', kind: 'cli', status: 'ready', detail: null, version: '2.1.0', models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }], checked_at: null, enabled: true, ready: true, uses: null };

const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const mounted = new Set();
// Also after a failure: a picker left open would be the one the next test reads.
afterEach(() => { for (const d of [...mounted]) d(); });
after(() => dom.window.close());
const settle = async () => { for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0)); };
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(el));
  await settle();
  const done = () => { if (mounted.delete(done)) { root.unmount(); host.remove(); } };
  mounted.add(done);
  return { host, done, render: async (next) => { m.flushSync(() => root.render(next)); await settle(); } };
};

/** The picker in a bot's settings: the two selects and the hint under them. */
const small = (value, profiles, engines, profileId = null) => h(m.ModelPicker, { value, profileId, profiles, engines, onChange: noop, onPickAccount: noop, onOpenSettings: noop });
const readSmall = (host) => {
  const [ai, mod] = host.querySelectorAll('select');
  const chosen = (s) => text(s.selectedOptions[0]);
  return { ais: [...ai.options].map(text), models: [...mod.options].map(text), ai: chosen(ai), model: chosen(mod), hint: text(host.querySelector('[role="status"]')) };
};

/** The chat's big picker, over the server's list or (no list) the engines'. Each space's list is read once. */
let spaces = 0;
const offer = (p, id) => ({ engine: 'custom_api', engine_kind: 'api', ready: p.custom.status === 'ready', account_id: p.id, account: p.name, id, label: id, known: false });
const big = async ({ value = 'auto', profileId = null, profiles, engines, listed = true }) => {
  catalog = listed ? { models: [{ engine: 'claude', engine_kind: 'cli', ready: true, id: 'opus', label: 'Opus', provider: 'anthropic', name: 'Claude Opus 5.5' }, ...profiles.flatMap((p) => p.custom.models.map((x) => offer(p, x.id)))] } : null;
  const spaceId = `space-${spaces++}`;
  const el = (list) => h(m.ModelPickerPanel, { open: true, botName: 'Ann', value, profileId, profiles: list, fallbackRows: m.engineRows(engines, list), spaceId, phone: false, onPick: noop, onClose: noop });
  const view = await mount(el(profiles));
  const dialog = () => document.querySelector('[data-name="big-model-picker"]');
  const read = () => ({
    rows: [...dialog().querySelectorAll('[data-model-row]')].map((r) => r.dataset.modelRow.replace(/^custom:/, '')),
    chosen: text(dialog().querySelector('[role="radio"][aria-checked="true"][data-model-row]')),
    header: text(dialog().querySelector('header p')),
  });
  return { ...view, read, renderWith: (list) => view.render(el(list)) };
};

const panel = async (engines, profiles) => {
  const api = { engines, error: null, rechecking: false, recheck: async () => {}, reload: async () => {}, setEnabled: async () => {}, apply: noop };
  const view = await mount(h(m.EnginesPanel, { api, accounts: { profiles, error: null, reload: async () => {} }, now: NOW }));
  const card = view.host.querySelector('[data-engine="custom_api"]');
  return { status: card.dataset.status, words: text(card), summary: text(card.querySelector('[data-summary]')), route: text(view.host.querySelector('[data-route="custom"]')), done: view.done };
};

// ---- must fail without the change ----

test('OpenRouter without a key is no ready account, though its check passes', () => {
  assert.deepEqual(m.readyCustomAccounts([router(), home]).map((p) => p.id), ['my-server']);
  assert.equal(m.accountUsable(router(), NOW), false);
  assert.deepEqual(m.engineRows([claude, customEngine(router())], [router(), home]).map((r) => r.modelId), ['opus', 'home-7b']);
});

test('the picker in a bot’s settings leaves its models out, and says when nothing can run', async () => {
  const both = await mount(small('custom', [router(), home], [claude, customEngine(router())]));
  assert.deepEqual(readSmall(both.host).models, ['Each account’s own model', 'home-7b · Home server']);
  assert.ok(readSmall(both.host).ais.includes('Custom API · Home server'));
  const only = await mount(small('auto', [router()], [customEngine(router())]));
  assert.deepEqual(readSmall(only.host).ais, ['Auto (kwant picks)']);
  assert.match(readSmall(only.host).hint, /^No AI can run right now/);
});

test('a bot set to one of its models still shows that model, and why it can’t run', async () => {
  const only = readSmall((await mount(small('custom:spare-large', [router()], [claude, customEngine(router())], 'router'))).host);
  assert.equal(only.ai, 'Custom API (can\'t run now)');
  assert.equal(only.model, 'spare-large (not offered now)');
  assert.match(only.hint, /Custom API can't run right now\s?Add a key to use it\./);
  // Another account offers a model with the same id: the pinned account's pick doesn't turn into that one.
  const twin = custom({}, { models: [model('spare-large')] });
  const pinned = readSmall((await mount(small('custom:spare-large', [router(), twin], [claude, customEngine(router())], 'router'))).host);
  assert.equal(pinned.model, 'spare-large (not offered now)');
});

/** The line under the selects as the bot's settings show it: its words, and whether it reads and looks like today's warning. */
const warning = async (value, profiles, profileId = null) => {
  const { host } = await mount(small(value, profiles, [claude, customEngine(profiles[0])], profileId));
  const line = host.querySelector('[role="status"]');
  const select = host.querySelectorAll('select')[1];
  return {
    words: text(line), model: text(select.selectedOptions[0]), links: line?.querySelectorAll('a, button').length ?? 0,
    asWarning: !!line && line.matches('p.text-warn') && !!line.querySelector('svg') && select.classList.contains('border-warn/60') && select.getAttribute('aria-describedby') === line.id,
  };
};
const NO_KEY = { words: 'Spare models has no key, so this bot can’t use “spare-large”. Add a key, or pick another model.', model: 'spare-large (not offered now)', links: 0, asWarning: true };
const GONE = { words: 'Custom API no longer offers “spare-large”. Pick another model, or Auto.', model: 'spare-large (not offered now)', links: 0, asWarning: true };

test('a bot pinned to the account without a key: its settings say the key is missing, not that the model is gone', async () => {
  assert.deepEqual(await warning('custom:spare-large', [router(), home], 'router'), NO_KEY);
  // The pinned account is the one named, also when an earlier one lacks its key and lists the model too.
  assert.deepEqual(await warning('custom:spare-large', [router({ id: 'other', name: 'Other models', priority: 5 }), router(), home], 'router'), NO_KEY);
});

test('pinned, and the other account has a model with the same id: the settings still say the key is missing', async () => {
  assert.deepEqual(await warning('custom:spare-large', [router(), custom({}, { models: [model('spare-large')] })], 'router'), NO_KEY);
});

test('nothing pinned: the settings name the first account without a key that lists the model', async () => {
  // Listed first, but it doesn't have the model.
  const other = router({ id: 'other', name: 'Other models', priority: 5 }, { models: [model('other-1')] });
  assert.deepEqual(await warning('custom:spare-large', [other, router(), home]), NO_KEY);
  // A ready account has the model as well: the bot can use it there, so there is nothing to warn about.
  const shown = await warning('custom:spare-large', [router(), custom({}, { models: [model('spare-large')] })]);
  assert.deepEqual([shown.model, shown.words], ['spare-large · Home server', '']);
});

test('the Model box turns amber with either warning, and stays grey without one', async () => {
  const border = async (value, profiles, profileId) => {
    const { host } = await mount(small(value, profiles, [claude, customEngine(profiles[0])], profileId));
    return [...host.querySelectorAll('select')[1].classList].filter((c) => /^border-(warn|zinc)/.test(c));
  };
  // One colour only: with both, the grey one wins in the stylesheet.
  assert.deepEqual(await border('custom:spare-large', [router(), home], 'router'), ['border-warn/60']);
  assert.deepEqual(await border('custom:gone', [home], 'my-server'), ['border-warn/60']);
  assert.deepEqual(await border('custom:home-7b', [home], 'my-server'), ['border-zinc-800']);
});

test('the chat’s picker offers none of its models, only the bot’s own pick as one that can’t run now', async () => {
  const engines = [claude, customEngine(router())];
  for (const listed of [true, false]) {
    const auto = await big({ profiles: [router(), home], engines, listed });
    assert.deepEqual(auto.read().rows, ['claude:opus', 'my-server:home-7b'], `listed ${listed}`);
    auto.done();
    const set = await big({ value: 'custom:spare-large', profileId: 'router', profiles: [router(), home], engines, listed });
    assert.deepEqual(set.read().rows.sort(), ['claude:opus', 'my-server:home-7b', 'router:spare-large'], `listed ${listed}`);
    assert.match(set.read().chosen, /spare-large\s?Can't run now · /);
    assert.match(set.read().header, /Now spare-large\./);
    set.done();
  }
});

test('with a key its models come back without a reload', async () => {
  const engines = [claude, customEngine(router())];
  const chat = await big({ profiles: [router(), home], engines });
  assert.deepEqual(chat.read().rows, ['claude:opus', 'my-server:home-7b']);
  await chat.renderWith([router({ has_key: true }), home]);
  assert.deepEqual(chat.read().rows, ['claude:opus', 'router:spare-large', 'router:spare-small', 'my-server:home-7b']);
  chat.done();
  const bot = await mount(small('custom', [router()], engines));
  assert.equal(readSmall(bot.host).ai, 'Custom API (can\'t run now)');
  await bot.render(small('custom', [router({ has_key: true })], engines));
  assert.equal(readSmall(bot.host).ai, 'Custom API · Spare models');
});

test('its AI’s card says No key when it is the only account, and never names it', async () => {
  const only = await panel([claude, customEngine(router())], [router()]);
  assert.notEqual(only.status, 'ready');
  assert.equal(only.summary, 'No key yet · Add a key below to use it');
  assert.doesNotMatch(only.words, /No server|Ready/);
  const both = await panel([claude, customEngine(router())], [router(), home]);
  assert.equal(both.status, 'ready');
  assert.equal(both.summary, 'Bots can use it');
  const off = await panel([claude, customEngine(null, { enabled: false })], [router(), home]);
  assert.equal(off.summary, 'Off · Turn on to use Home server');
});

test('alone in the route it gets the no-key sentence; with another account after it, nothing new', () => {
  const row = (list) => m.routeSummary([customEngine(list[0])], list, NOW)[0];
  assert.equal(row([router()]).note, 'It has no key and nothing else is ready, so bots will stop and say so.');
  assert.equal(row([router({}, { status: 'unreachable' })]).note, 'It has no key and nothing else is ready, so bots will stop and say so.');
  assert.deepEqual([row([router(), home]).account.name, row([router(), home]).then, row([router(), home]).note], ['Spare models', ['Home server'], null]);
});

// ---- guards: pass with and without the change ----

test('guard: a server that needs no key stays offered and counted', async () => {
  assert.deepEqual(m.readyCustomAccounts([home]).map((p) => p.id), ['my-server']);
  assert.equal(m.accountUsable(home, NOW), true);
  const bot = readSmall((await mount(small('custom:home-7b', [home], [customEngine(home)], 'my-server'))).host);
  assert.deepEqual([bot.ai, bot.model, bot.hint], ['Custom API · Home server', 'home-7b · Home server', '']);
  const chat = await big({ profiles: [home], engines: [customEngine(home)] });
  assert.deepEqual(chat.read().rows, ['claude:opus', 'my-server:home-7b']);
  chat.done();
  const card = await panel([customEngine(home)], [home]);
  assert.deepEqual([card.status, card.summary], ['ready', 'Bots use Home server']);
});

test('guard: the same OpenRouter account with a key stays offered and counted', async () => {
  const keyed = router({ has_key: true });
  assert.deepEqual(m.readyCustomAccounts([keyed, home]).map((p) => p.id), ['router', 'my-server']);
  assert.equal(m.accountUsable(keyed, NOW), true);
  const chat = await big({ value: 'custom:spare-large', profileId: 'router', profiles: [keyed], engines: [customEngine(keyed)] });
  assert.deepEqual(chat.read().rows, ['claude:opus', 'router:spare-large', 'router:spare-small']);
  assert.doesNotMatch(chat.read().chosen, /can't run now/i);
  chat.done();
  const card = await panel([customEngine(keyed)], [keyed, home]);
  assert.deepEqual([card.status, card.summary], ['ready', 'Bots use Spare models']);
  assert.equal(m.routeSummary([customEngine(keyed)], [keyed], NOW)[0].note, null);
});

test('guard: a model that is really gone keeps today’s line when no account that is on lacks its key', async () => {
  const keyed = router({ has_key: true }, { models: [model('spare-small')] });
  assert.deepEqual(await warning('custom:spare-large', [keyed, home], 'router'), GONE);
  assert.deepEqual(await warning('custom:spare-large', [keyed, home]), GONE);
  // Off: its missing key isn't what stops the bot.
  assert.deepEqual(await warning('custom:spare-large', [home, router({ enabled: false })], 'router'), GONE);
  assert.deepEqual(await warning('custom:spare-large', [home, router({ enabled: false })]), GONE);
  // Off, and the other account has the same model: that one is shown, with nothing to warn about.
  const twin = custom({}, { models: [model('spare-large')] });
  const shown = await warning('custom:spare-large', [twin, router({ enabled: false })], 'router');
  assert.deepEqual([shown.model, shown.words], ['spare-large · Home server', '']);
});

test('guard: the route says what the server does, so it still starts with the account without a key', () => {
  assert.equal(m.accountRoutable(router(), NOW), true);
  assert.equal(m.accountRoutable(router({}, { status: 'key_rejected' }), NOW), false);
  assert.deepEqual(m.tryOrder([home, router()], 'custom', NOW).map((p) => p.id), ['router', 'my-server']);
  const [row] = m.routeSummary([customEngine(router())], [router(), home], NOW);
  assert.deepEqual([row.account.name, row.then], ['Spare models', ['Home server']]);
});

test('guard: Off and out of usage keep their words without a key', () => {
  assert.equal(m.accountState(router({ enabled: false }), NOW).label, 'Off');
  const out = router({ limited_until: '2026-12-26T15:00:00Z' });
  assert.equal(m.accountState(out, NOW).label, 'Out of usage');
  assert.equal(m.routeSummary([customEngine(out)], [out], NOW)[0].note, 'It’s out of usage and nothing else is ready, so bots will stop and say so.');
});

test('guard: a key that only the server’s check refused keeps its account in the used list', () => {
  const refused = router({ has_key: true, signed_in: false }, { status: 'key_rejected', detail: 'The server refused the key (HTTP 401).' });
  assert.equal(m.accountState(refused, NOW).label, 'Key rejected');
  const { used, notUsed } = m.accountGroups(m.failoverOrder([refused, home]), () => customEngine(home), NOW);
  assert.deepEqual(used.map((p) => p.id), ['router', 'my-server']);
  assert.deepEqual(notUsed, []);
});
