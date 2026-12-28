// only-key-refused-says-so: when nothing can run and a provider refused a key, the accounts page and a bot on Auto say to
// replace that key. They don't ask someone who has an account to pick a way to start.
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


const engine = (id, name, over = {}) => ({ id, name, kind: 'api', enabled: true, status: 'not_installed', detail: 'No API key: add one in Settings', version: null, models: [], checked_at: null, ready: false, uses: null, ...over });
const anthropic = (over) => engine('anthropic_api', 'Anthropic API', over);
const openai = (over) => engine('openai_api', 'OpenAI API', over);
const cli = (id, name, over = {}) => engine(id, name, { kind: 'cli', detail: `${name} isn't installed`, ...over });
const claude = (over) => cli('claude', 'Claude Code', over);
const signedOut = claude({ status: 'signed_out', detail: 'Not signed in: run `claude auth login`' });
const codex = (over) => cli('codex', 'Codex', { status: 'ready', detail: 'Signed in', ready: true, ...over });
const checking = { status: 'checking', detail: null };

const account = (over = {}) => ({
  id: 'work', engine: 'claude', name: 'Work', kind: 'api_key', enabled: true, is_default: false, priority: 10, home_dir: null,
  has_key: true, signed_in: true, account_label: 'API key', limited_until: null, last_error: null, custom: null, usage: null, ...over,
});
const work = account({ last_error: 'auth' });
const spare = account({ id: 'spare', name: 'Spare', priority: 20, last_error: 'auth' });
const shop = account({ id: 'shop', name: 'Shop', engine: 'codex', priority: 1, last_error: 'auth' });
const empty = account({ id: 'empty', name: 'Empty', priority: 1, has_key: false, signed_in: false });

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
  mounted.add(function done() { mounted.delete(done); root.unmount(); host.remove(); });
  return host;
};

/** The accounts page: its top line, the start picker, and the cards, with the folded ones open too. */
const page = async (engines, profiles) => {
  const api = { engines, error: null, rechecking: false, recheck: nope, reload: nope, setEnabled: nope, apply: noop };
  const host = await mount(h(m.EnginesPanel, { api, accounts: { profiles, error: null, reload: nope }, now: NOW }));
  const line = text(host.querySelector('p[aria-live="polite"]'));
  const picker = !!host.querySelector('[data-start-picker]');
  const fold = host.querySelector('[aria-controls="engines-absent"]');
  if (fold) { m.flushSync(() => fold.click()); await settle(); }
  const card = (id) => host.querySelector(`[data-engine="${id}"]`);
  return { host, line, picker, card, row: (id) => host.querySelector(`[data-profile-id="${id}"]`), switches: [...host.querySelectorAll('[data-engine]')].filter((c) => c.querySelector('button[role="switch"][aria-labelledby^="engine-"]')).map((c) => c.dataset.engine) };
};

/** The box under the two selects in a bot's settings: its title, its text and its links. */
const settings = async (engines, profiles, { value = 'auto', profileId = null } = {}) => {
  const box = (await mount(h(m.ModelPicker, { value, profileId, profiles, engines, onChange: noop, onPickAccount: noop, onOpenSettings: noop, onSignInClaude: noop }))).querySelector('[role="status"]');
  if (!box) return null;
  const [title, body] = box.querySelectorAll('p');
  return { title: text(title), text: text(body), links: [...box.querySelectorAll('button')].map(text) };
};
const replaceKey = (name) => ({ title: 'No AI can run right now', text: `The key for ${name} was rejected. Replace it in Settings. Open Settings`, links: ['Open Settings'] });
const NEVER_STARTED = { title: 'No AI can run right now', text: 'Sign in to a CLI like Claude Code, or add an API key. Open Settings', links: ['Open Settings'] };
const SIGN_IN = { title: 'No AI can run right now', text: 'Claude Code is installed but signed out. Sign in with Claude', links: ['Sign in with Claude'] };
const PICK_ONE = 'Nothing can answer yet. Pick one way to start:';
const ONE = 'No AI can run right now. Replace the rejected key below, or add another account.';
const SEVERAL = 'No AI can run right now. Replace a rejected key below, or add another account.';
const look = (el) => el.className.split(' ');
const detail = (row) => [...row.querySelectorAll('p span')].find((s) => /key/i.test(text(s)));
const keyButton = (row) => row.querySelector('[data-key-button]');

// ---- must fail without the change ----

test('a bot on Auto: the box names the account whose key was rejected, and links to Settings', async () => {
  assert.deepEqual(await settings([claude(), anthropic(), openai()], [work]), replaceKey('Work'));
  assert.deepEqual(await settings([claude(), anthropic(), openai()], [empty, work]), replaceKey('Work'));
});

test('a bot on Auto, several keys refused: the box names one, by the rule a named AI uses', async () => {
  assert.deepEqual(await settings([claude(), anthropic()], [spare, work]), replaceKey('Work'));
  assert.deepEqual(await settings([claude(), anthropic()], [spare, work], { profileId: 'spare' }), replaceKey('Spare'));
  // On two AIs: the AI the server lists first, whatever the accounts' own order.
  assert.deepEqual(await settings([claude(), anthropic(), openai()], [shop, work]), replaceKey('Work'));
});

test('the accounts page, one key refused: replace the rejected key, and no start picker', async () => {
  const p = await page([claude(), anthropic(), openai()], [work]);
  assert.deepEqual([p.line, p.picker], [ONE, false]);
});

test('the accounts page, several keys refused, on one AI or on two: replace a rejected key', async () => {
  for (const profiles of [[work, spare], [work, shop]]) {
    const p = await page([claude(), anthropic(), openai()], profiles);
    assert.deepEqual([p.line, p.picker], [SEVERAL, false]);
  }
});

test('without the start picker every card has its own buttons: the switches, and Claude Code’s install once', async () => {
  const p = await page([claude(), anthropic(), openai()], [work]);
  assert.deepEqual(p.switches, ['anthropic_api', 'openai_api']);
  assert.equal([...p.host.querySelectorAll('button, a')].filter((b) => /Install/.test(text(b)) && p.card('claude').contains(b)).length, 1);
  assert.equal(p.host.querySelector('[data-start-picker]'), null);
  assert.ok(keyButton(p.row('work')));
});

test('an account’s row says its key no longer works in red', async () => {
  const words = detail((await page([codex(), anthropic()], [work])).row('work'));
  assert.equal(text(words), 'The key no longer works. Replace it.');
  assert.ok(look(words).includes('text-bad') && !look(words).includes('text-warn'), words.className);
});

test('Replace key is the main button when the key was rejected', async () => {
  const b = keyButton((await page([codex(), anthropic()], [work])).row('work'));
  assert.equal(text(b), 'Replace key');
  assert.ok(look(b).includes('bg-sky-600'), b.className);
});

// ---- guards: the same before and after ----

test('guard: Claude Code is signed out too: signing in still leads in both places', async () => {
  const p = await page([signedOut, anthropic()], [work]);
  assert.deepEqual([p.line, p.picker, p.switches], [PICK_ONE, true, []]);
  assert.deepEqual(await settings([signedOut, anthropic()], [work]), SIGN_IN);
});

test('guard: no account at all, or one that has no key: the start picker, and sign in or add a key', async () => {
  for (const profiles of [[], [empty]]) {
    const p = await page([claude(), anthropic()], profiles);
    assert.deepEqual([p.line, p.picker, p.switches], [PICK_ONE, true, []]);
    assert.deepEqual(await settings([claude(), anthropic()], profiles), NEVER_STARTED);
  }
});

test('guard: an AI is switched off: as before', async () => {
  const engines = [claude(), anthropic(), openai({ enabled: false, status: 'disabled' })];
  const p = await page(engines, [work]);
  assert.deepEqual([p.line, p.picker], ['No AI can run right now. Turn on an AI and sign in to one of its accounts below.', false]);
  assert.deepEqual(await settings(engines, [work]), NEVER_STARTED);
});

test('guard: the refused account itself is switched off: as before', async () => {
  const profiles = [{ ...work, enabled: false }];
  assert.equal((await page([claude(), anthropic()], profiles)).line, PICK_ONE);
  assert.deepEqual(await settings([claude(), anthropic()], profiles), NEVER_STARTED);
});

test('guard: another AI works: nothing to say on Auto, and no start picker', async () => {
  const p = await page([codex(), anthropic()], [work]);
  assert.equal(p.picker, false);
  assert.doesNotMatch(text(p.host), /No AI can run right now/);
  assert.equal(await settings([codex(), anthropic()], [work]), null);
});

test('guard: an AI is still being checked: as before, no word about the key yet', async () => {
  const engines = [claude(checking), anthropic()];
  const p = await page(engines, [work]);
  assert.deepEqual([p.line, p.picker], [PICK_ONE, true]);
  assert.deepEqual(await settings(engines, [work]), NEVER_STARTED);
});

test('guard: a bot set to that AI keeps its own sentence', async () => {
  assert.deepEqual(await settings([claude(), anthropic()], [work], { value: 'claude' }), {
    title: "Claude can't run right now",
    text: 'The key for Work was rejected. Replace it in Settings. This bot won’t switch to another AI by itself: fix it, or pick another AI. Open Settings',
    links: ['Open Settings'],
  });
});

test('guard: a missing key stays amber with Add key as the main button; a key that works keeps a quiet Replace key', async () => {
  const p = await page([codex(), anthropic()], [empty, account({ id: 'fine', name: 'Fine' })]);
  const words = detail(p.row('empty')), add = keyButton(p.row('empty')), fine = keyButton(p.row('fine'));
  assert.equal(text(words), 'Add a key to use it');
  assert.ok(look(words).includes('text-warn'));
  assert.deepEqual([text(add), look(add).includes('bg-sky-600')], ['Add key', true]);
  assert.deepEqual([text(fine), look(fine).includes('bg-sky-600')], ['Replace key', false]);
});

test('a custom server’s account with a rejected key: Replace key is the main button, whether its check or a turn was refused', async () => {
  const custom = engine('custom_api', 'Custom API');
  const server = (status) => account({ id: status, name: status, engine: 'custom', kind: 'custom_api', last_error: 'auth', custom: { base_url: 'http://box.example:8000/v1', status, detail: null, models: [], model: null, supports_tools: true, format: 'openai' } });
  const p = await page([codex(), custom], [server('ready'), server('key_rejected')]);
  assert.deepEqual(['ready', 'key_rejected'].map((id) => look(keyButton(p.row(id))).includes('bg-sky-600')), [true, true]);
});
