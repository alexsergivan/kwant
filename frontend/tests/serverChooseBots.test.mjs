// Pixel (2026-12-14), Oleks: "when i click on choose bots it scrolls somewhere... instead of choosing bots".
// Choose bots on an added tool server (GitHub, built in) only opened Advanced (Apps & accounts) or scrolled to
// the server card (Tools › Find a tool); neither had a bot picker. Now both open "Choose bots for GitHub",
// ticked from the bots that have it, and Save gives it to exactly the ticked bots.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.CSS ??= { escape: (x) => String(x).replace(/[^\w-]/g, (c) => '\\' + c) };
// Tools loads its server list itself: an empty list is enough here.
g.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { AppsAccounts } from './src/components/AppsAccounts';
  export { McpServersModal } from './src/components/McpServersModal';
  export { ServerBotsSheet } from './src/components/ServerBotsSheet';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
  export { flushSync } from 'react-dom';
`);
const h = m.createElement;

const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  document.body.replaceChildren();
});
const until = async (fn, what) => {
  const end = Date.now() + 3000;
  for (;;) {
    const v = fn();
    if (v) return v;
    if (Date.now() > end) assert.fail(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 5));
  }
};
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = (C, props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(C, props)));
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return host;
};
const text = (el) => el.textContent.replace(/\s+/g, ' ').replace(/’/g, "'").trim();
const click = (el) => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true, cancelable: true }));
const press = (el, key) => el.dispatchEvent(new window.KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));

const KWANTS = [
  { id: 'k1', name: 'Ann', avatar_sprite: 'default' },
  { id: 'k2', name: 'Bo', avatar_sprite: 'default' },
  { id: 'k3', name: 'Cy', avatar_sprite: 'default' },
];
const composio = { id: 'composio', kind: 'mcp', name: 'Composio', description: '', optional: true, added: false, connection_id: null, enabled: false, logins_stored: 'composio', warning: '', add: '/api/connections/composio' };
const github = (usedBy) => ({ id: 'mcp:gh1', kind: 'mcp', name: 'GitHub', status: 'connected', detail: '', used_by: usedBy.map((k) => ({ id: k.id, name: k.name })) });
const listOf = (usedBy) => ({ catalog: [composio], connections: [github(usedBy)] });
const findApi = (lists) => ({
  list: async () => lists.shift() ?? lists.at(-1) ?? listOf([]),
  apps: async () => ({ apps: [], source: 'popular' }),
  addKey: async () => ({}),
  replaceKey: async () => ({}),
  connect: async () => ({ redirect_url: 'https://x.example' }),
  directory: async () => null,
});
/** Records give() and answers botsWith() with `have`; `fail` makes give() fail once. */
const botsApi = (have, fail = null) => {
  const calls = [];
  return {
    calls,
    botsWith: async (s, ids) => (calls.push(['botsWith', s, ids]), have),
    give: async (s, ids, chosen) => {
      calls.push(['give', s, ids, chosen]);
      if (fail) {
        const e = fail;
        fail = null;
        throw e;
      }
    },
    addComposio: async () => ({ connection_id: 'mcp:c' }),
    connect: async () => ({ redirect_url: 'https://x.example' }),
  };
};
const sheetOf = () => document.querySelector('body > [data-server-bots-sheet]');
const ticked = (sheet) => [...sheet.querySelectorAll('[data-sheet-bot]')].filter((l) => l.querySelector('input').checked).map((l) => l.dataset.sheetBot);
const chooseBotsIn = (host) => until(() => [...host.querySelectorAll('[data-row-key="app-github"] button, [data-lead="b-github"] button')].find((b) => /Choose bots/.test(text(b))), 'the GitHub row’s Choose bots');

test('Apps & accounts: Choose bots on GitHub opens its picker, ticked from who has it, and Save gives it to the ticked bots', async () => {
  const api = botsApi(['k1']);
  const host = mount(m.AppsAccounts, {
    spaceName: 'Home', kwants: KWANTS, data: listOf([KWANTS[0]]), profiles: [], engines: [],
    manageAccounts: () => null, advanced: () => null, connectApi: api, findApi: findApi([]), initialFindQuery: 'github',
  });
  const btn = await chooseBotsIn(host);
  btn.focus();
  click(btn);
  const sheet = await until(sheetOf, 'the bot picker');
  assert.equal(sheet.dataset.serverBotsSheet, 'gh1', 'the mcp: prefix is taken off');
  assert.match(text(sheet.querySelector('h2')), /^Choose bots for GitHub$/);
  await until(() => sheet.querySelector('[data-sheet-bot]'), 'the chips');
  assert.deepEqual(ticked(sheet), ['k1']);
  assert.deepEqual(api.calls[0], ['botsWith', 'gh1', ['k1', 'k2', 'k3']]);
  await until(() => sheet.querySelector('[role="dialog"]').contains(document.activeElement), 'focus to move into the sheet');
  click(sheet.querySelector('[data-sheet-bot="k2"] input'));
  assert.match(text(sheet.querySelector('[data-sheet-who-line]')), /Ann and Bo get it, turned on\./);
  click(sheet.querySelector('[data-sheet-submit]'));
  await until(() => !sheetOf(), 'the sheet to close');
  assert.deepEqual(api.calls.at(-1), ['give', 'gh1', ['k1', 'k2', 'k3'], ['k1', 'k2']]);
  await until(() => host.querySelector('[data-apps-notice="ok"]'), 'the notice');
  assert.match(text(host.querySelector('[data-apps-notice]')), /GitHub is on for Ann and Bo\./);
  assert.equal(host.querySelector('[data-apps-advanced]').open, false, 'no jump to Advanced any more');
});

test('Tools › Find a tool: Choose bots on GitHub opens the same picker, saves, and reloads "can use it"', async () => {
  const api = botsApi(['k1', 'k3']);
  const host = mount(m.McpServersModal, {
    isOpen: true, onClose() {}, kwants: KWANTS, startAdding: true, initialQuery: 'github', serverBotsApi: api,
    findApi: findApi([listOf([KWANTS[0], KWANTS[2]]), listOf([KWANTS[2]])]),
  });
  const btn = await chooseBotsIn(document.body);
  btn.focus();
  click(btn);
  const first = await until(sheetOf, 'the bot picker');
  await until(() => first.querySelector('[role="dialog"]').contains(document.activeElement), 'focus to move into the sheet');
  press(document.activeElement, 'Escape');
  await until(() => !sheetOf(), 'Esc to close the sheet');
  await until(() => document.activeElement === btn, 'focus back on Choose bots');
  click(btn);
  const sheet = await until(sheetOf, 'the bot picker again');
  assert.match(text(sheet.querySelector('h2')), /^Choose bots for GitHub$/);
  await until(() => sheet.querySelector('[data-sheet-bot]'), 'the chips');
  assert.deepEqual(ticked(sheet), ['k1', 'k3']);
  click(sheet.querySelector('[data-sheet-bot="k1"] input'));
  click(sheet.querySelector('[data-sheet-submit]'));
  await until(() => !sheetOf(), 'the sheet to close');
  assert.deepEqual(api.calls.at(-1), ['give', 'gh1', ['k1', 'k2', 'k3'], ['k3']]);
  await until(() => document.querySelector('[data-bots-notice="ok"]'), 'the notice');
  assert.match(text(document.querySelector('[data-bots-notice]')), /GitHub is on for Cy\./);
  const row = () => document.querySelector('[data-row-key="app-github"]') ?? document.querySelector('[data-lead="b-github"]');
  await until(() => /\bCy can use it/.test(text(row())) && !/Ann/.test(text(row())), 'the row to say only Cy can use it now');
  assert.ok(host);
});

test('the sheet: loading, nobody ticked, a save error, Esc and the scrim close it', async () => {
  let release;
  const api = botsApi([], new Error('HTTP 500'));
  const slow = { ...api, botsWith: (s, ids) => new Promise((r) => (release = () => r([]))) };
  let closed = 0;
  const done = [];
  mount(m.ServerBotsSheet, { serverId: 'mcp:gh1', name: 'GitHub', kwants: KWANTS, api: slow, onClose: () => closed++, onDone: (w) => done.push(w) });
  const sheet = await until(sheetOf, 'the sheet');
  assert.ok(sheet.querySelector('[data-sheet-loading]'), 'says it is checking');
  assert.equal(sheet.querySelector('[data-sheet-submit]').disabled, true, 'Save waits for the current bots');
  release();
  await until(() => sheet.querySelector('[data-sheet-who-line]'), 'the who line');
  assert.match(text(sheet.querySelector('[data-sheet-who-line]')), /^No bot has it\. Tick the ones that should\.$/);
  click(sheet.querySelector('[data-sheet-bot="k2"] input'));
  click(sheet.querySelector('[data-sheet-submit]'));
  await until(() => sheet.querySelector('[data-sheet-error]'), 'the error line');
  assert.match(text(sheet.querySelector('[data-sheet-error]')), /Giving GitHub to your bots didn't work: HTTP 500\. Try again\./);
  assert.equal(done.length, 0);
  press(sheet.querySelector('[role="dialog"]'), 'Escape');
  await settle();
  assert.equal(closed, 1, 'Esc closes');
  click(sheet.querySelector('[data-sheet-scrim]'));
  assert.equal(closed, 2, 'the scrim closes');
});

test('the sheet: a failed check shows Try again and never saves an empty list', async () => {
  let fail = true;
  const api = { botsWith: async () => { if (fail) throw new Error('Couldn’t reach kwant.'); return ['k2']; }, give: async () => assert.fail('no save') };
  mount(m.ServerBotsSheet, { serverId: 'gh1', name: 'GitHub', kwants: KWANTS, api, onClose() {}, onDone() {}, phone: true });
  const sheet = await until(sheetOf, 'the sheet');
  const err = await until(() => sheet.querySelector('[data-sheet-load-error]'), 'the load error');
  assert.match(text(err), /Couldn't check which bots have GitHub/);
  assert.equal(sheet.querySelector('[data-sheet-submit]').disabled, true);
  assert.match(sheet.querySelector('[role="dialog"]').className, /bottom-0.*rounded-t-2xl/, 'a bottom sheet on a phone');
  fail = false;
  click([...err.querySelectorAll('button')].find((b) => /Try again/.test(text(b))));
  await until(() => sheet.querySelector('[data-sheet-bot]'), 'the chips');
  assert.deepEqual(ticked(sheet), ['k2']);
  for (const l of sheet.querySelectorAll('[data-sheet-bot]')) assert.match(l.className, /min-h-\[44px\]/, '44px tap targets');
});

test('Tools opens from closed without breaking (hooks stay in the same order)', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const props = { onClose() {}, kwants: KWANTS, startAdding: true, initialQuery: 'github', serverBotsApi: botsApi([]), findApi: findApi([listOf([])]) };
  m.flushSync(() => root.render(h(m.McpServersModal, { ...props, isOpen: false })));
  m.flushSync(() => root.render(h(m.McpServersModal, { ...props, isOpen: true })));
  await until(() => document.querySelector('#mcp-title'), 'Tools to open');
  m.flushSync(() => root.render(h(m.McpServersModal, { ...props, isOpen: false })));
  assert.equal(document.querySelector('#mcp-title'), null);
  root.unmount();
  host.remove();
});
