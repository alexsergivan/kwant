// refused-key-isnt-a-missing-one: once an API key was refused the server says its AI isn't ready, with the words it has for
// no key at all. The card and a bot's settings then say the key was rejected, and replace it, not that one is missing.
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
g.fetch = dom.window.fetch = async () => new Response('not found', { status: 404 });

const m = await loadBundled(`
  export { ModelPicker } from './src/components/ModelPicker';
  export { EnginesPanel } from './src/components/EnginesPanel';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement } from 'react';
`);
const h = m.createElement;
const NOW = Date.parse('2026-12-26T12:00:00Z');
const noop = () => {};
const nope = async () => {};

// The server's own answer after a refusal (#3158); `the_sidebars_answer_for_a_refused_key` in tests/refused_key_is_not_ready_test.rs
// holds it to this. The same answer comes when there is no key at all: only the account tells them apart.
const engine = (id, name, over = {}) => ({ id, name, kind: 'api', enabled: true, status: 'not_installed', detail: 'No API key: add one in Settings', version: null, models: [], checked_at: null, ready: false, uses: null, ...over });
const anthropic = (over) => engine('anthropic_api', 'Anthropic API', over);
const ready = (p) => anthropic({ ready: true, uses: { profile_id: p.id, label: p.name } });
const cli = (id, name, over = {}) => engine(id, name, { kind: 'cli', detail: `${name} isn't installed`, ...over });
const claude = (over) => cli('claude', 'Claude Code', over);
const codex = cli('codex', 'Codex', { status: 'ready', detail: 'Signed in', ready: true });

const account = (over = {}) => ({
  id: 'work', engine: 'claude', name: 'Work', kind: 'api_key', enabled: true, is_default: false, priority: 10, home_dir: null,
  has_key: true, signed_in: true, account_label: 'API key', limited_until: null, last_error: null, custom: null, usage: null, ...over,
});
const work = account({ last_error: 'auth' });
const spare = account({ id: 'spare', name: 'Spare', priority: 20 });
const machine = (over = {}) => account({ id: 'machine', name: 'This machine', kind: 'system', priority: 0, has_key: false, signed_in: false, account_label: null, ...over });

const text = (el) => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const mounted = new Set();
afterEach(() => { for (const d of [...mounted]) d(); });
after(() => dom.window.close());
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(el));
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
  mounted.add(function done() { mounted.delete(done); root.unmount(); host.remove(); });
  return host;
};

/** Settings' cards: one AI's label and line, an account's own row on it, and the order of the cards. */
const cards = async (engines, profiles) => {
  const api = { engines, error: null, rechecking: false, recheck: nope, reload: nope, setEnabled: nope, apply: noop };
  const host = await mount(h(m.EnginesPanel, { api, accounts: { profiles, error: null, reload: nope }, now: NOW }));
  const pill = (el) => [...el.querySelectorAll('span.rounded-full')].find((s) => s.querySelector('[aria-hidden="true"].rounded-full'));
  const card = (id = 'anthropic_api') => host.querySelector(`[data-engine="${id}"]`);
  return {
    label: text(pill(card())),
    look: pill(card()).className.split(' ').filter((c) => /-(ok|warn|bad|zinc|sky)(-|\/|$)/.test(c)),
    line: text(card().querySelector('[data-summary]')),
    status: card().dataset.status,
    row: (id, on) => { const r = card(on).querySelector(`[data-profile-id="${id}"]`), p = pill(r); return { label: text(p), look: p.className.split(' ').filter((c) => /-(ok|warn|bad|zinc|sky)(-|\/|$)/.test(c)), words: text(r) }; },
    order: [...host.querySelectorAll('[data-engine]')].map((e) => e.dataset.engine),
  };
};

/** What the box under the two selects in a bot's settings says. */
const settings = async (engines, profiles, profileId = null, value = 'claude') =>
  text((await mount(h(m.ModelPicker, { value, profileId, profiles, engines, onChange: noop, onPickAccount: noop, onOpenSettings: noop }))).querySelector('[role="status"]'));
const rejected = (name) => `Claude can't run right nowThe key for ${name} was rejected. Replace it in Settings. This bot won’t switch to another AI by itself: fix it, or pick another AI. Open Settings`;

// ---- must fail without the change ----

test('the card of an AI whose only key was refused says Key rejected, in the red of the account’s own row', async () => {
  const c = await cards([codex, claude(), anthropic()], [work]);
  assert.equal(c.label, 'Key rejected');
  assert.equal(c.row('work').label, 'Key rejected');
  assert.ok(c.look.includes('text-bad'), c.look.join(' '));
  assert.deepEqual(c.look, c.row('work').look);
});

test('its line says to replace the key, not to add one', async () => {
  assert.equal((await cards([codex, claude(), anthropic()], [work])).line, 'Replace the key below to use it');
});

test('a bot’s settings name the account whose key was rejected, also beside a CLI that isn’t installed', async () => {
  assert.equal(await settings([claude(), anthropic()], [work]), rejected('Work'));
});

test('a CLI that is signed in but not used doesn’t hide the refused key', async () => {
  const unused = claude({ status: 'ready', detail: 'Signed in' });
  assert.equal(await settings([unused, anthropic()], [machine({ enabled: false, signed_in: true }), work]), rejected('Work'));
});

test('one key refused and another account without a key: the refused one is what it says', async () => {
  const empty = account({ id: 'empty', name: 'Empty', has_key: false, signed_in: false, priority: 1, is_default: true });
  const c = await cards([codex, claude(), anthropic()], [empty, work]);
  assert.deepEqual([c.label, c.line], ['Key rejected', 'Replace the key below to use it']);
  assert.equal(await settings([claude(), anthropic()], [empty, work], 'empty'), rejected('Work'));
});

test('two keys refused: the bot’s own account is named, else the one tried first', async () => {
  const both = [{ ...spare, last_error: 'auth' }, work];
  assert.equal(await settings([claude(), anthropic()], both), rejected('Work'));
  assert.equal(await settings([claude(), anthropic()], both, 'spare'), rejected('Spare'));
});

test('a refused key needs attention: its card comes before the AIs that aren’t set up', async () => {
  const openai = engine('openai_api', 'OpenAI API');
  const { order } = await cards([codex, openai, engine('xai_api', 'xAI API'), anthropic()], [work]);
  assert.deepEqual(order, ['codex', 'anthropic_api', 'openai_api', 'xai_api']);
});

test('a key on this computer that was refused too: still the account below, whose key can be replaced', async () => {
  const both = anthropic({ status: 'signed_out', detail: 'API key rejected (401)' });
  const c = await cards([codex, claude(), both], [work]);
  assert.deepEqual([c.label, c.line], ['Key rejected', 'Replace the key below to use it']);
  assert.equal(await settings([claude(), both], [work]), rejected('Work'));
});

// ---- guards: the same before and after ----

test('guard: an AI with no account at all still says No key, and to add one', async () => {
  const c = await cards([codex, claude(), anthropic()], []);
  assert.equal(c.label, 'No key');
  assert.match(c.line, /Add a key below to use it$/);
  assert.match(await settings([claude({ detail: null }), anthropic()], []), /No API key: add one in Settings\./);
});

test('guard: an account that lost its key says No key, not that it was rejected', async () => {
  const c = await cards([codex, claude(), anthropic()], [{ ...work, has_key: false }]);
  assert.equal(c.label, 'No key');
  assert.match(c.line, /Add a key below to use it$/);
});

test('guard: another account on it works, or an older server still says ready: nothing changes', async () => {
  for (const [uses, profiles] of [[spare, [work, spare]], [work, [work]]]) {
    const c = await cards([codex, claude(), ready(uses)], profiles);
    assert.deepEqual([c.label, c.line, c.status], ['Ready', `Bots use ${uses.name}`, 'ready']);
    assert.equal(await settings([claude(), ready(uses)], profiles), '');
  }
});

test('guard: the refused account is switched off: as without it', async () => {
  const c = await cards([codex, claude(), anthropic()], [{ ...work, enabled: false }]);
  assert.equal(c.label, 'No key');
  assert.doesNotMatch(c.line, /Replace/);
  assert.doesNotMatch(await settings([claude(), anthropic()], [{ ...work, enabled: false }]), /rejected/);
});

test('guard: an AI that is off, and a signed-out CLI, keep their words in a bot’s settings', async () => {
  const off = { enabled: false, status: 'disabled' };
  assert.match(await settings([claude(), anthropic(off)], [work]), /run right nowSwitched off in Settings\. /);
  assert.match(await settings([claude(off), anthropic()], [work]), /run right nowSwitched off in Settings\. /);
  assert.match(await settings([claude({ status: 'signed_out', detail: 'Not signed in: run `claude auth login`' }), anthropic()], [work]), /run right nowNot signed in: run claude auth login\. /);
  assert.equal((await cards([codex, claude(), anthropic(off)], [work])).label, 'Off');
  // Off, whatever its status says.
  assert.doesNotMatch(await settings([claude(), anthropic({ enabled: false })], [work]), /rejected/);
});

test('guard: an AI still being checked says so', async () => {
  const c = await cards([codex, claude(), anthropic({ status: 'checking', detail: null })], [work]);
  assert.deepEqual([c.label, c.line], ['Checking…', 'Checking…']);
});

test('guard: This machine’s own row on the same card doesn’t take over the refusal', async () => {
  const mistral = engine('mistral_api', 'Mistral API');
  const c = await cards([codex, anthropic(), mistral], [machine({ engine: 'mistral' }), { ...work, engine: 'mistral' }]);
  assert.equal(c.row('machine', 'mistral_api').label, 'Not installed');
  assert.doesNotMatch(c.row('machine', 'mistral_api').words, /rejected/i);
});
