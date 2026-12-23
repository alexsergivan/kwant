// kwant Life, Apps step: Composio turned down the key saved before (409 key_refused on the sign-in). Only a new key
// helps, so the key sheet opens; asking for the sign-in again would go round in a loop.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://192.168.1.20:8787/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'location', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLFormElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'SubmitEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = g.matchMedia = (query) => ({ media: query, matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.IS_REACT_ACT_ENVIRONMENT = false;


const { React, createRoot, AppsStep } = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { AppsStep } from './src/components/life/onboarding/AppsStep';
`);

const SAID = 'Composio didn\'t accept Life\'s key. Paste a new one on the Life key sheet.';
const app = (id, name) => ({ id, group: 'email', kind: `composio_${id}`, name, meta: 'Reads to learn', reads: 'Mail', sends: false, kept: 'composio', route: 'quick', state: 'not_connected' });
const answer = (mode) => ({ step: 'apps', skipped: [], later_at: null, done_at: null, started_at: null, first_read_at: null, life_on: true, can_quick_connect: { mode, reason: null }, tiles: [app('gmail', 'Gmail'), app('notion', 'Notion')] });

/** The server as in life_composio.rs: the saved key is refused until a new one is saved. */
let good, links, tabs;
const reply = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const serve = (mode, said = SAID) => {
  good = false;
  links = [];
  tabs = [];
  g.fetch = g.window.fetch = async (url, init = {}) => {
    const p = new URL(String(url), 'http://x').pathname;
    if (p === '/api/life/composio/key' && init.method === 'PUT') {
      good = true;
      return reply(200, { saved: true });
    }
    if (p.endsWith('/link')) {
      links.push(p);
      return good ? reply(200, { url: 'https://composio.test/s' }) : reply(409, { error: 'key_refused', code: 'key_refused', message: said });
    }
    if (p === '/api/life/onboarding') return reply(200, answer(mode));
    return reply(200, {});
  };
  dom.window.open = () => {
    const tab = { closed: false, location: {}, close() { this.closed = true; } };
    tabs.push(tab);
    return tab;
  };
};

let unmount = () => {};
afterEach(() => {
  unmount();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const tile = (id) => document.querySelector(`[data-ob-tile="${id}"]`);
const sheet = () => document.querySelector('[data-life-sheet="life-key"]');
const press = async (button) => {
  button.focus();
  button.click();
  await settle();
};
async function show(mode) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  unmount = () => root.unmount();
  root.render(React.createElement(AppsStep, { spaceId: 'sp1', phone: false, headingRef: null, setSaver() {}, advance() {}, ob: answer(mode), setOb() {} }));
  await settle();
}

test('a saved key Composio refuses opens the key sheet, and closing it comes back to "Paste a new key"', async () => {
  serve('vault');
  await show('vault');
  await press(tile('gmail').querySelector('button'));
  assert.ok(sheet(), 'the key sheet is open');
  assert.equal(tabs[0].closed, true, 'the empty sign-in tab is closed');
  assert.equal(document.activeElement, sheet().querySelector('input'), 'focus is in the key field');
  assert.match(sheet().textContent, /Composio didn’t accept the key you saved/);
  await press(sheet().querySelector('[aria-label="Close"]'));
  assert.equal(sheet(), null);
  const again = tile('gmail').querySelector('[data-problem="key_refused"] button');
  assert.equal(again?.textContent, 'Paste a new key');
  assert.equal(document.activeElement, again, 'focus is back on the tile');
  assert.doesNotMatch(tile('gmail').textContent, /Connect again|Google stopped/);
  await press(again);
  assert.ok(sheet(), 'the button does what it says');
  assert.equal(links.length, 1, 'without asking for the same sign-in again');
});

test('a new key carries on with the same app, and frees the others that were refused', async () => {
  serve('vault');
  await show('vault');
  for (const id of ['notion', 'gmail']) {
    await press(tile(id).querySelector('button'));
    if (id === 'notion') await press(sheet().querySelector('[aria-label="Close"]'));
  }
  const input = sheet().querySelector('input');
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(input, 'ak_new');
  input.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  await settle();
  await press(sheet().querySelector('[data-key-submit]'));
  assert.equal(sheet(), null);
  assert.equal(links.at(-1), '/api/life/composio/gmail/link');
  assert.equal(tabs.at(-1).location.href, 'https://composio.test/s', 'the tab from the click goes to the sign-in');
  assert.equal(tile('gmail').dataset.obView, 'connecting');
  assert.equal(document.activeElement?.textContent, 'Cancel', 'focus stays on the tile');
  assert.equal(tile('notion').dataset.obView, 'not_connected', 'the new key is for every app');
});

test('kwant Cloud: the key isn’t the person’s, so no key sheet opens and trying again stays', async () => {
  serve('env', 'kwant Cloud\'s Composio project isn\'t answering right now; try again later.');
  await show('env');
  await press(tile('gmail').querySelector('button'));
  assert.equal(sheet(), null);
  assert.equal(tile('gmail').querySelector('.kw-msg-act').textContent, 'Connect again');
  assert.match(tile('gmail').textContent, /try again later/);
});
