// kwant Life, Apps step: Composio turned down the key saved before (409 key_refused on the sign-in). Only a new key
// helps, so the key sheet opens; asking for the sign-in again would go round in a loop. And when a sign-in fails, the
// tile says whose doing it was: Google (or Notion) only when the sign-in was closed or took too long.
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
const answer = (mode, reason = null) => ({ step: 'apps', skipped: [], later_at: null, done_at: null, started_at: null, first_read_at: null, life_on: true, can_quick_connect: { mode, reason }, tiles: [app('gmail', 'Gmail'), app('notion', 'Notion')].map((t) => (reason ? { ...t, state: reason } : t)) });

/** The server as in life_composio.rs: the saved key is refused until a new one is saved. */
let good, links, tabs, polls;
/** Set when the key was removed on another device: the reason the server gives from then on. */
let missing = null;
const reply = (status, body) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const refusal = (status, code, message) => [status, { error: code, code, message }];
/** `POST /api/life/sources` (life_sources.rs) has its code in `error` only. */
const noSource = (status, error, message) => [status, { error, message }];
const KEY_WORDS = 'Life needs its Composio key first.';
/** `link` and `source` answer the sign-in link and the new source instead; `signedIn` is what the sign-in's status says. */
const serve = (mode, { link = refusal(409, 'key_refused', SAID), source = [200, { id: 's1' }], signedIn = true } = {}) => {
  good = false;
  missing = null;
  links = [];
  tabs = [];
  polls = [];
  g.fetch = g.window.fetch = async (url, init = {}) => {
    const p = new URL(String(url), 'http://x').pathname;
    if (p === '/api/life/composio/key' && init.method === 'PUT') {
      good = true;
      return reply(200, { saved: true });
    }
    if (p.endsWith('/link')) {
      links.push(p);
      return good ? reply(200, { url: 'https://composio.test/s' }) : reply(...link);
    }
    if (p.endsWith('/status')) return reply(200, { connected: signedIn });
    if (p === '/api/life/sources' && init.method === 'POST') return reply(...source);
    if (p === '/api/life/onboarding') return reply(200, missing && !good ? answer('none', missing) : answer(mode));
    return reply(200, {});
  };
  dom.window.open = () => {
    const tab = { closed: false, location: {}, close() { this.closed = true; } };
    tabs.push(tab);
    return tab;
  };
};

/** The step looks every 2 s if the sign-in is done; here a test says when, and what time it is. */
const realTimeout = dom.window.setTimeout.bind(dom.window);
dom.window.setTimeout = (f, ms, ...a) => (ms === 2000 ? polls.push(f) : realTimeout(f, ms, ...a));
const realNow = Date.now;
const look = async () => {
  polls.shift()();
  await settle();
};

let unmount = () => {};
afterEach(() => {
  Date.now = realNow;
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
  const Step = () => {
    const [ob, setOb] = React.useState(() => answer(mode));
    return React.createElement(AppsStep, { spaceId: 'sp1', phone: false, headingRef: null, setSaver() {}, advance() {}, ob, setOb });
  };
  root.render(React.createElement(Step));
  await settle();
}

test('a saved key Composio refuses opens the key sheet, and closing it comes back to "Paste a new key"', async () => {
  serve('vault');
  await show('vault');
  await press(tile('gmail').querySelector('button'));
  assert.ok(sheet(), 'the key sheet is open');
  assert.equal(tabs[0].closed, true, 'the empty sign-in tab is closed');
  assert.equal(document.activeElement, sheet().querySelector('input'), 'focus is in the key field');
  assert.equal(sheet().querySelector('h2')?.textContent, 'Composio didn’t accept your key', 'the title, which stays in view, says why');
  assert.match(sheet().textContent, /Paste a new one here\. It takes the old one’s place, and I’ll carry on with Gmail\./);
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

test('the key was removed on another device: Connect asks for a key, not for the same sign-in again', async () => {
  for (const [reason, said] of [
    ['needs_key', 'Paste your free Composio API key for Life first.'],
    ['needs_project_key', 'Life needs a Composio project key (it starts with ak_), not a Composio Connect key.'],
  ]) {
    serve('vault', { link: refusal(409, reason, said) });
    await show('vault');
    missing = reason;
    await press(tile('gmail').querySelector('button'));
    assert.ok(sheet(), `${reason}: the key sheet is open`);
    assert.equal(sheet().querySelector('h2')?.textContent, 'Quick connect needs a free key', 'nobody turned a key down');
    assert.equal(/Life uses its own Composio project/.test(sheet().textContent), reason === 'needs_project_key', `${reason}: says which key`);
    assert.equal(tabs[0].closed, true, 'the empty sign-in tab is closed');
    await press(sheet().querySelector('[aria-label="Close"]'));
    assert.equal(tile('gmail').querySelector('[role="alert"]') === null, true, 'no red message');
    assert.equal(document.activeElement === tile('gmail').querySelector('button'), true, 'focus is back on the tile');
    await press(tile('gmail').querySelector('button'));
    assert.ok(sheet(), 'Connect opens it again');
    assert.equal(links.length, 1, 'without asking for the sign-in');
    const input = sheet().querySelector('input');
    Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(input, 'ak_new');
    input.dispatchEvent(new dom.window.Event('input', { bubbles: true }));
    await settle();
    await press(sheet().querySelector('[data-key-submit]'));
    assert.equal(tile('gmail').dataset.obView, 'connecting', 'the new key carries on with Gmail');
    assert.equal(document.activeElement?.textContent, 'Cancel', 'focus stays on the tile');
    unmount();
    document.body.replaceChildren();
  }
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

const CLOUD = refusal(409, 'key_refused', 'kwant Cloud\'s Composio project isn\'t answering right now; try again later.');
const DOWN = refusal(502, 'unreachable', 'Composio couldn\'t be reached; try again in a minute.');
const CLOUD_SIDE = 'The problem is on kwant Cloud’s side. Nothing was saved. Try again in a little while.';
const NO_ANSWER = 'I couldn’t reach Composio. Nothing was saved. Try again in a minute.';
/** The red message on a tile: its heading, the line under it and its button. */
const says = (id) => ['.kw-msg-head', '.kw-msg-why', '.kw-msg-act'].map((c) => tile(id).querySelector(`[role="alert"] ${c}`)?.textContent);

test('the sign-in link fails: nobody blames Google, and trying again stays', async () => {
  for (const [name, mode, link, why] of [
    ['kwant Cloud’s own key is refused', 'env', CLOUD, CLOUD_SIDE],
    ['Composio can’t be reached', 'vault', DOWN, NO_ANSWER],
    ['Composio can’t be reached from kwant Cloud', 'env', DOWN, NO_ANSWER],
    ['anything else', 'vault', refusal(500, 'internal', 'Something went wrong on this computer.'), 'Something went wrong on this computer.'],
  ]) {
    serve(mode, { link });
    await show(mode);
    await press(tile('gmail').querySelector('button'));
    assert.deepEqual(says('gmail'), ['I can’t connect Gmail right now', why, 'Connect again'], name);
    assert.equal(sheet(), null, `${name}: no key sheet`);
    assert.equal(tabs[0].closed, true, `${name}: the empty tab is closed`);
    await press(tile('gmail').querySelector('.kw-msg-act'));
    assert.equal(links.length, 2, `${name}: the button tries again`);
    unmount();
    document.body.replaceChildren();
  }
});

test('the sign-in is done but the app can’t be added: Google is named only when it was closed early', async () => {
  for (const [name, mode, source, head, why, act = 'Connect again'] of [
    ['closed early', 'vault', noSource(409, 'not_connected', 'Sign in on composio.dev first, then add it again.'), 'Google stopped the sign-in', 'Nothing was saved. This happens when the sign-in tab is closed early.'],
    ['kwant Cloud’s own key is refused', 'env', noSource(409, 'key_refused', KEY_WORDS), 'I can’t connect Gmail right now', CLOUD_SIDE],
    ['the person’s own key is refused', 'vault', noSource(409, 'key_refused', KEY_WORDS), 'Composio didn’t accept your key', 'Paste a new one to connect Gmail.', 'Paste a new key'],
    ['Composio can’t be reached', 'vault', noSource(502, 'composio_unreachable', 'Composio couldn\'t be reached; try again in a minute.'), 'I can’t connect Gmail right now', NO_ANSWER],
  ]) {
    serve(mode, { source });
    good = true;
    await show(mode);
    await press(tile('gmail').querySelector('button'));
    await look();
    assert.deepEqual(says('gmail'), [head, why, act], name);
    unmount();
    document.body.replaceChildren();
  }
});

test('a sign-in that takes too long is still the sign-in’s, by its own name', async () => {
  for (const [id, who] of [['gmail', 'Google'], ['notion', 'Notion']]) {
    serve('vault', { signedIn: false });
    good = true;
    await show('vault');
    await press(tile(id).querySelector('button'));
    await look();
    assert.equal(tile(id).dataset.obView, 'connecting', 'still waiting');
    Date.now = () => realNow() + 11 * 60 * 1000;
    await look();
    assert.deepEqual(says(id), [`${who} stopped the sign-in`, 'Nothing was saved. The sign-in took too long, so I stopped waiting.', 'Connect again']);
    Date.now = realNow;
    unmount();
    document.body.replaceChildren();
  }
});
