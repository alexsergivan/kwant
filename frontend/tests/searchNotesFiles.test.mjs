// search-notes-and-files, Pixel half (UX pass "a bot that remembers you", fix #4): app search lists the bots'
// Memory notes and the space's files above the chat lines, snippets lose their markdown, a refused attachment
// says so under its row, and the phone's install banner steps aside while search is open.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';
const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'https://kwant.example/', pretendToBeVisual: true });
Object.defineProperty(dom.window.navigator, 'userAgent', { value: IPHONE, configurable: true });
Object.defineProperty(dom.window.navigator, 'maxTouchPoints', { value: 5, configurable: true });
Object.defineProperty(dom.window, 'isSecureContext', { value: true, configurable: true });
dom.window.matchMedia = (q) => ({ matches: /max-width: 767px/.test(q), media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'matchMedia', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const calls = [];
let routes = {};
g.fetch = g.window.fetch = async (url, init) => {
  const u = String(url);
  calls.push({ url: u, method: init?.method ?? 'GET' });
  const path = u.split('?')[0];
  const r = routes[`${init?.method ?? 'GET'} ${path}`] ?? routes[path];
  return r ? r(u) : json({});
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SearchModal } from './src/components/SearchModal';
  export { InstallHint } from './src/components/InstallHint';
  export * from './src/pwa';
  export * from './src/continuity';
`);
const { React, createRoot } = m;
const h = React.createElement;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (n = 10) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

const kwants = [{ id: 'k1', name: 'Baker', title: '', persona_prompt: '', avatar_sprite: 'chef', driver_type: 'llm', preferred_model: 'auto' }];
const channels = [{ id: 'c1', name: 'general', lead_kwant_id: 'k1', member_kwants: ['k1'], routing_mode: 'lead' }];
const NOTE = { id: 'm1', kwant_id: 'k1', kwant_name: 'Baker', text: 'Flour supplier is **Mill & Co**', snippet: 'Flour <mark>supplier</mark> is **Mill & Co**', pinned: true, updated_at: '2026-11-30T10:00:00Z' };
const DOC = { kind: 'doc', name: 'price-list.pdf', size: 20480, mime: 'application/pdf', url: 'kwant-doc://default/price-list.pdf', created_at: '2026-11-29T10:00:00Z' };
const ATT = { kind: 'attachment', id: 'a1', name: 'price-list.csv', size: 1200, mime: 'text/csv', url: '/api/attachments/a1/content', channel_id: 'c1', message_id: 'msg9', created_at: '2026-11-30T09:00:00Z' };
const HIT = { message_id: 'msg1', channel_id: 'c1', channel_name: 'general', kwant_id: null, author: 'Baker', snippet: 'Ask the **<mark>supplier</mark>** for `flour`', created_at: '2026-11-30T08:00:00Z' };

async function mount(props = {}) {
  const root = createRoot(document.body.appendChild(document.createElement('div')));
  const jumps = [];
  const notes = [];
  root.render(
    h(React.Fragment, null, h(m.InstallHint), h(m.SearchModal, { isOpen: true, onClose() {}, kwants, channels, onJump: (x) => jumps.push(x), onOpenNote: (k, n) => notes.push([k, n]), ...props })),
  );
  await settle();
  return { root, jumps, notes };
}

async function type(text) {
  const input = document.querySelector('input[role="combobox"]');
  const set = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set;
  set.call(input, text);
  input.dispatchEvent(new window.Event('input', { bubbles: true }));
  await wait(320);
  await settle(20);
}

test('plainSnippet drops markdown and keeps the marks', () => {
  assert.equal(m.plainSnippet('Flour supplier is **<mark>Mill</mark> & Co**'), 'Flour supplier is <mark>Mill</mark> & Co');
  assert.equal(m.plainSnippet('## <mark>Price</mark> list\n- [x] send the [<mark>price</mark> list](https://x.y/p.pdf) to `Sam`'), '<mark>Price</mark> list send the <mark>price</mark> list to Sam');
  assert.equal(m.plainSnippet('keep price_list.csv, _this_ and *<mark>one</mark>*'), 'keep price_list.csv, this and <mark>one</mark>');
  assert.equal(m.plainSnippet('5 * 3 = 15 in #general'), '5 * 3 = 15 in #general', 'arithmetic and channel names stay');
  assert.equal(m.plainSnippet('> quoted ~~old~~\n```js\ncode()\n```\n1. first'), 'quoted old code() first');
});

test('installHintKind: nothing while a sheet is open', () => {
  const base = { standalone: false, dismissed: false, phone: true, secure: true, ios: true, canPrompt: false };
  assert.equal(m.installHintKind({ ...base, sheetOnScreen: true }), null);
  assert.equal(m.installHintKind({ ...base, sheetOnScreen: false }), 'ios');
  const a = m.sheetShown();
  const b = m.sheetShown();
  a();
  a();
  assert.equal(m.isSheetOnScreen(), true, 'a second open sheet keeps it hidden');
  b();
  assert.equal(m.isSheetOnScreen(), false);
});

test('Notes and Files sit above the chat lines, one list for the arrow keys, markdown gone', async () => {
  routes = {
    '/api/search': () => json([HIT]),
    '/api/search/extra': () => json({ notes: [NOTE], files: [DOC, ATT] }),
  };
  calls.length = 0;
  const { root, notes } = await mount();
  assert.equal(document.querySelector('[data-install-hint]'), null, 'the install banner steps aside while search is open');
  await type('supplier');
  const extra = calls.filter((c) => c.url.startsWith('/api/search/extra'));
  assert.equal(extra.length, 1, 'one extra call per pause, not per keystroke');
  assert.match(extra[0].url, /q=supplier/);
  const groups = [...document.querySelectorAll('#search-results [role="group"]')].map((x) => x.getAttribute('aria-label'));
  assert.deepEqual(groups.slice(0, 2), ['Notes', 'Files']);
  const opts = [...document.querySelectorAll('[role="option"]')];
  assert.deepEqual(opts.map((o) => o.dataset.index), ['0', '1', '2', '3']);
  assert.match(opts[0].textContent, /Baker’s memory/);
  assert.match(opts[0].textContent, /Pinned/);
  assert.ok(!/\*\*|`/.test(document.querySelector('#search-results').textContent), 'no raw markdown in any row');
  assert.equal(opts[0].querySelector('mark').textContent, 'supplier');
  assert.match(opts[1].textContent, /price-list\.pdf.*Space docs/);
  assert.match(opts[2].textContent, /price-list\.csv.*#general/);
  opts[0].dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  assert.deepEqual(notes, [['k1', 'm1']]);
  root.unmount();
});

test('a refused attachment says so under its row; an allowed one jumps to its message', async () => {
  let status = 403;
  routes = {
    '/api/search': () => json([]),
    '/api/search/extra': () => json({ notes: [], files: [ATT] }),
    'HEAD /api/attachments/a1/content': () => new Response(null, { status }),
  };
  const { root, jumps } = await mount();
  await type('price list');
  const row = () => document.querySelector('[role="option"]');
  row().dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle(20);
  assert.match(document.querySelector('[data-search-refused]').textContent, /can’t be opened from here/);
  assert.equal(jumps.length, 0);
  status = 200;
  row().dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle(20);
  assert.equal(document.querySelector('[data-search-refused]'), null);
  assert.equal(jumps[0].message_id, 'msg9');
  assert.equal(jumps[0].channel_id, 'c1');
  root.unmount();
});

test('a failed extra call leaves chat results; nothing anywhere says so plainly', async () => {
  routes = { '/api/search': () => json([HIT]), '/api/search/extra': () => json({ error: 'q needs at least one word' }, 400) };
  let { root } = await mount();
  await type('supplier');
  assert.equal(document.querySelectorAll('[role="option"]').length, 1);
  assert.equal(document.querySelector('[role="alert"]'), null, 'no error for the extra groups');
  root.unmount();
  routes = { '/api/search': () => json([]), '/api/search/extra': () => json({ notes: [], files: [] }) };
  ({ root } = await mount());
  await type('zebra');
  assert.match(document.querySelector('#search-results [role="status"]').textContent, /Nothing matches “zebra”\./);
  root.unmount();
});

test('the highlight stays on its row when Notes and Files land after the chats; attachments show exact bytes', async () => {
  let release;
  const late = new Promise((r) => (release = r));
  const HIT2 = { ...HIT, message_id: 'msg2', snippet: 'second <mark>supplier</mark> line' };
  routes = {
    '/api/search': () => json([HIT, HIT2]),
    '/api/search/extra': async () => {
      await late;
      return json({ notes: [NOTE], files: [{ ...ATT, size: 63 }] });
    },
  };
  const jumps = [];
  const { root } = await mount({ onJump: (x) => jumps.push(x) });
  await type('supplier');
  const input = document.querySelector('input[role="combobox"]');
  input.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }));
  await settle();
  assert.equal(input.getAttribute('aria-activedescendant'), 'search-hit-msg2');
  release();
  await settle(20);
  assert.equal(document.querySelectorAll('[role="option"]').length, 4, 'note and file arrived above');
  assert.equal(input.getAttribute('aria-activedescendant'), 'search-hit-msg2', 'still the same chat line');
  assert.match(document.querySelector('[data-search-group="files"]').textContent, /#general · 63 B/);
  input.dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await settle();
  assert.equal(jumps[0].message_id, 'msg2');
  root.unmount();
});

// #1812: bots, channels and pages come first and open where they live; messages still come last.
test('Ctrl K lists the bot whose name matches first, then channels and pages, then messages', async () => {
  routes = {
    '/api/search': () => json([HIT]),
    '/api/search/extra': () => json({ notes: [], files: [] }),
  };
  const opened = [];
  const many = [...kwants, { ...kwants[0], id: 'k2', name: 'Support agent', title: 'Help desk' }];
  const { root, jumps } = await mount({
    kwants: many,
    channels: [...channels, { id: 'c2', name: 'support-queue', lead_kwant_id: 'k2', member_kwants: ['k2'], routing_mode: 'lead' }],
    onOpenBot: (b) => opened.push(['bot', b.id]),
    onOpenChannel: (c) => opened.push(['channel', c.id]),
    onGoTo: (v) => opened.push(['page', v.kind]),
  });
  try {
    await type('sup');
    const groups = [...document.querySelectorAll('[data-search-group], [role="group"]')].map((g) => g.getAttribute('aria-label'));
    assert.deepEqual(groups.slice(0, 2), ['Bots & teams', 'Channels']);
    const first = document.querySelector('[role="option"][data-index="0"]');
    assert.match(first.textContent, /Support agent/);
    assert.ok(groups.includes('#general') || groups.at(-1), 'message hits come last');
    first.click();
    assert.deepEqual(opened, [['bot', 'k2']]);
    await type('rout');
    const page = [...document.querySelectorAll('[data-search-group="pages"] [role="option"]')].find((o) => o.textContent === 'Routines');
    page.click();
    assert.deepEqual(opened.at(-1), ['page', 'routines']);
    assert.equal(jumps.length, 0);
  } finally {
    root.unmount();
  }
});
