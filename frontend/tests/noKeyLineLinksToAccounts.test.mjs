// no-key-line-links-to-accounts: "Add a key" in the chat's model picker leads to where the key goes, both pickers say
// the model's name, the Account box is marked when it is the field to fix, and the account tried first is the one named.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { after, afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/s1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'location', 'history', 'CustomEvent', 'MutationObserver']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
let served = {};
g.fetch = dom.window.fetch = async (url) => {
  const path = new URL(String(url), 'http://localhost').pathname;
  const hit = Object.keys(served).find((k) => path.includes(k));
  return hit ? new Response(JSON.stringify(served[hit]), { status: 200, headers: { 'Content-Type': 'application/json' } }) : new Response('not found', { status: 404 });
};

const m = await loadBundled(`
  export { profilesForEngine, readyCustomAccounts } from './src/profiles';
  export { engineRows } from './src/modelPick';
  export { ModelPicker } from './src/components/ModelPicker';
  export { ModelPickerPanel } from './src/components/BigModelPicker';
  export { NewAgentModal } from './src/components/NewAgentModal';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const noop = () => {};

const NAMES = { 'spare-large': 'Spare Large', 'home-7b': 'Home 7B' };
const model = (id) => ({ id, label: NAMES[id] ?? id, tier: null, default: false });
const custom = (over = {}, server = {}) => ({
  id: 'my-server', engine: 'custom', name: 'Home server', kind: 'custom_api', enabled: true, is_default: false, priority: 20,
  home_dir: null, has_key: false, signed_in: true, account_label: null, limited_until: null, last_error: null, ...over,
  custom: { protocol: 'openai-chat', base_url: 'http://localhost:8000/v1', model: null, status: 'ready', detail: 'Connected · 1 model', checked_at: null, models: [model('home-7b')], supports_tools: true, ...server },
});
/** It lists its models to anyone, so its check passes without a key. */
const router = (over = {}, server = {}) => custom({ id: 'router', name: 'Spare models', priority: 10, ...over }, { base_url: 'https://openrouter.ai/api/v1', models: [model('spare-large'), model('spare-plain')], ...server });
const home = custom();
const engine = (id, name, over) => ({ id, name, kind: 'cli', status: 'ready', detail: null, version: null, models: [], checked_at: null, enabled: true, ready: true, uses: null, ...over });
const enginesFor = (first) => [
  engine('claude', 'Claude Code', { version: '2.1.0', models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }] }),
  engine('custom_api', 'Custom API', { kind: 'api', status: 'not_installed', uses: { profile_id: first.id, label: first.name } }),
];

const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const mounted = new Set();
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
  return { host, done };
};

/** The two selects in a bot's settings and the line under them. */
const settings = async (value, profiles, profileId = null) => {
  const { host } = await mount(h(m.ModelPicker, { value, profileId, profiles, engines: enginesFor(profiles[0]), onChange: noop, onPickAccount: noop, onOpenSettings: noop }));
  return { model: text(host.querySelectorAll('select')[1].selectedOptions[0]), hint: text(host.querySelector('[role="status"]')), options: [...host.querySelectorAll('select')[1].options].map(text), ai: text(host.querySelector('select').selectedOptions[0]) };
};

/** The chat's picker, over the server's list or (listed: false) the engines'. */
let spaces = 0;
const chat = async ({ value = 'custom:spare-large', profileId = 'router', profiles = [router(), home], listed = true, phone = false, ...props } = {}) => {
  const offer = (p, x) => ({ engine: 'custom_api', engine_kind: 'api', ready: p.custom.status === 'ready', account_id: p.id, account: p.name, id: x.id, label: x.label, known: false });
  served = listed ? { '/api/models/catalog': { models: profiles.flatMap((p) => p.custom.models.map((x) => offer(p, x))) } } : {};
  const { done } = await mount(h(m.ModelPickerPanel, { open: true, botName: 'Ann', value, profileId, profiles, fallbackRows: m.engineRows(enginesFor(profiles[0]), profiles), spaceId: `space-${spaces++}`, phone, onPick: noop, onClose: noop, ...props }));
  const dialog = document.querySelector('[data-name="big-model-picker"]');
  const lines = [...dialog.querySelectorAll('[data-name="model-no-key"]')];
  return { done, dialog, lines, words: lines.map(text), links: lines.map((l) => l.nextElementSibling), use: [...dialog.querySelectorAll('footer button')].at(-1) };
};

const NAMED = 'Spare models has no key, so this bot can’t use “Spare Large”. Add a key, or pick another model.';

// ---- must fail without the change ----

test('the chat’s picker: "Open Settings" follows the line, opens the accounts at the one without a key, and closes the picker', async () => {
  for (const [phone, count] of [[false, 2], [true, 1]]) {
    for (let i = 0; i < count; i++) {
      const calls = [];
      const v = await chat({ phone, onOpenAccounts: (id) => calls.push(`open ${id}`), onClose: () => calls.push('close') });
      assert.equal(v.links.length, count);
      assert.equal(v.links[i]?.tagName, 'BUTTON');
      m.flushSync(() => v.links[i].click());
      assert.deepEqual(calls, ['open router', 'close'], `phone ${phone}, line ${i}`);
      v.done();
    }
  }
  // Nothing pinned: the account that the line names.
  const calls = [];
  const v = await chat({ profileId: null, onOpenAccounts: (id) => calls.push(id) });
  m.flushSync(() => v.links[0].click());
  assert.deepEqual(calls, ['router']);
});

test('the link is reached by keyboard, reads "Open Settings", and stays out of what describes the chosen row', async () => {
  const v = await chat({ phone: true, onOpenAccounts: noop });
  const [link] = v.links;
  assert.ok(link.matches('button[type="button"]:not([disabled]):not([tabindex])'));
  link.focus();
  assert.equal(document.activeElement, link);
  // The arrow is hidden from a screen reader, so the words alone name it.
  assert.equal(text(link), 'Open Settings');
  assert.equal(link.getAttribute('aria-label'), null);
  assert.ok(link.querySelector('svg[aria-hidden="true"]'));
  const row = v.dialog.querySelector('[role="radio"][aria-checked="true"][data-model-row]');
  assert.equal(text(document.getElementById(row.getAttribute('aria-describedby'))), NAMED);
  assert.ok(link.className.includes('[@media(pointer:coarse)]:min-h-11'), '44 px tall on touch');
});

test('the chat hands its picker the way to the accounts', () => {
  const src = readFileSync(new URL('../src/components/ChatView.tsx', import.meta.url), 'utf8');
  assert.match(src.match(/<ModelPickerPanel[\s\S]*?\/>/)[0], /onOpenAccounts=\{onOpenAccounts\}/);
});

test('both pickers say the model’s name in the line, and the settings in the box too', async () => {
  for (const listed of [true, false]) assert.deepEqual((await chat({ listed })).words, [NAMED, NAMED], `listed ${listed}`);
  const pinned = await settings('custom:spare-large', [router(), home], 'router');
  assert.deepEqual([pinned.model, pinned.hint], ['Spare Large (not offered now)', NAMED]);
  const unpinned = await settings('custom:spare-large', [router(), home]);
  assert.deepEqual([unpinned.model, unpinned.hint], ['Spare Large (not offered now)', NAMED]);
  // Its only account: the AI box says what to do, the Model box still says the name.
  assert.equal((await settings('custom:spare-large', [router()], 'router')).model, 'Spare Large (not offered now)');
});

/** The real settings of a bot: its Account box and the line above it. */
const bot = async (value, profiles, profileId) => {
  served = { '/api/engines': { engines: enginesFor(profiles[0]) } };
  const { host, done } = await mount(h(m.NewAgentModal, {
    isOpen: true, onClose: noop, onSubmit: noop, onOpenSettings: noop, onManageProfiles: noop, profiles, kwantId: 'k1',
    initial: { name: 'Ann', title: '', avatar_sprite: 'architect', preferred_model: value, persona_prompt: '', soul: '', profile_id: profileId, profile_failover: true },
  }));
  const box = document.querySelector('#agent-profile');
  const line = document.getElementById(box.getAttribute('aria-describedby') ?? 'none');
  const out = { border: [...box.classList].filter((c) => /^border-(warn|zinc)/.test(c)), invalid: box.getAttribute('aria-invalid'), described: text(line), options: [...box.options].map((o) => text(o).split(' · ')[0]), body: text(document.body) };
  done();
  return out;
};
const KEY_LINE = 'Spare models has no key. Add a key, or pick another account.';

test('no model chosen and the account lacks its key: the Account box is amber and described by the line', async () => {
  const got = await bot('custom', [router(), home], 'router');
  assert.deepEqual([got.border, got.invalid, got.described], [['border-warn/60'], 'true', KEY_LINE]);
});

test('equal accounts keep the server’s order, oldest first: the settings name the account that is tried first', async () => {
  const older = router({ id: 'older', name: 'Zeta models' }), newer = router({ id: 'newer', name: 'Alpha models' });
  assert.deepEqual(m.profilesForEngine([older, newer], 'custom').map((p) => p.name), ['Zeta models', 'Alpha models']);
  assert.match((await settings('custom:spare-large', [older, newer, home])).hint, /^Zeta models has no key/);
  assert.match((await chat({ profileId: null, profiles: [older, newer, home] })).words[0], /^Zeta models has no key/);
  const keyed = [older, newer].map((p) => ({ ...p, has_key: true }));
  assert.deepEqual(m.readyCustomAccounts(keyed).map((p) => p.name), ['Zeta models', 'Alpha models']);
  assert.equal((await settings('custom', keyed)).ai, 'Custom API · Zeta models, Alpha models');
  assert.deepEqual((await bot('custom', keyed, null)).options.slice(1), ['Zeta models', 'Alpha models']);
});

test('a very long model name is cut in the chat picker’s button and never pushes it or the list away', async () => {
  for (const phone of [true, false]) {
    const { use, dialog, done } = await chat({ phone });
    assert.ok(use.classList.contains('max-w-full'), `phone ${phone}`);
    assert.equal(text(use.querySelector('span.truncate')), 'Using Spare Large');
    // On a very low screen a long line under the list makes the picker scroll, instead of hiding the list and this button.
    assert.ok(dialog.classList.contains('overflow-y-auto') && dialog.querySelector('[data-name="model-list"]').parentElement.classList.contains('min-h-[4.5rem]'));
    done();
  }
});

test('no key and its server doesn’t answer: both are said, in both pickers', async () => {
  const down = router({}, { status: 'unreachable' });
  const both = 'Spare models has no key and nothing is answering at its address';
  const line = `${both}, so this bot can’t use “Spare Large”. Add a key, or pick another model.`;
  assert.deepEqual((await chat({ profiles: [down, home] })).words, [line, line]);
  assert.equal((await settings('custom:spare-large', [down, home], 'router')).hint, line);
  assert.equal((await settings('custom', [down, home], 'router')).hint, `${both}. Add a key, or pick another account.`);
});

// ---- guards: pass with and without the change ----

test('guard: a model without a name keeps its id in both pickers', async () => {
  const line = 'Spare models has no key, so this bot can’t use “spare-plain”. Add a key, or pick another model.';
  assert.deepEqual((await chat({ value: 'custom:spare-plain' })).words, [line, line]);
  const got = await settings('custom:spare-plain', [router(), home], 'router');
  assert.deepEqual([got.model, got.hint], ['spare-plain (not offered now)', line]);
  // Really gone: nobody names it any more.
  const gone = await settings('custom:gone-1', [home], 'my-server');
  assert.deepEqual([gone.model, gone.hint], ['gone-1 (not offered now)', 'Custom API no longer offers “gone-1”. Pick another model, or Auto.']);
});

test('guard: the Account box stays grey when it isn’t the field to fix', async () => {
  const grey = async (...a) => {
    const got = await bot(...a);
    assert.deepEqual([got.border, got.invalid, got.described], [['border-zinc-800'], null, ''], JSON.stringify([a[0], a[2]]));
    assert.ok(!got.body.includes(KEY_LINE));
  };
  await grey('custom', [router({ has_key: true }), home], 'router');
  await grey('custom', [router(), home], null);
  await grey('custom', [router({ enabled: false }), home], 'router');
  // A model is chosen: the Model box is the one that says it.
  await grey('custom:spare-large', [router(), home], 'router');
  // The only account: the AI box says it.
  await grey('custom', [router()], 'router');
});

test('guard: default first, then priority, before the server’s order', () => {
  const p = (id, priority, is_default = false) => custom({ id, name: id, priority, is_default });
  assert.deepEqual(m.profilesForEngine([p('a', 30), p('b', 10), p('c', 20, true)], 'custom').map((x) => x.id), ['c', 'b', 'a']);
});

test('guard: no link or line when nothing is missing', async () => {
  const v = await chat({ profiles: [router({ has_key: true }), home], onOpenAccounts: noop });
  assert.deepEqual([v.lines.length, /Open Settings/.test(text(v.dialog))], [0, false]);
});
