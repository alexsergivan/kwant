// The app's first load is a read of the spaces. When none come, the screen says so after a limit (15 s; the tests pass a
// short one) and any later answer opens the app. The 15-second check runs here when a test says so: `tick()`.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.EventSource = g.window.EventSource = class {
  addEventListener() {}
  removeEventListener() {}
  close() {}
};
after(() => dom.window.close());

const LIMIT = 250;
const SAYS = 'kwant isn’t answering. It tries again by itself every 15 seconds.';
const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const counts = { bots: 2, ready_accounts: 1, unread: 0 };
const WORK = { id: 'spc_default', name: 'Work', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts };
const HOME = { ...WORK, id: 'spc_home', name: 'Home', is_default: false };
const good = () => json([WORK, HOME]);

// Every read of the spaces waits in `reads` until the test answers it, unless `answer` is set.
let answer = null;
let reads = [];
g.fetch = g.window.fetch = (url, init) => {
  const path = String(url).split('?')[0];
  if (path === '/api/spaces') {
    const signal = init?.signal;
    if (answer) return (reads.push({ signal }), Promise.resolve(answer(signal)));
    return new Promise((resolve, reject) => {
      reads.push({ signal, answer: resolve, drop: () => reject(new TypeError('Failed to fetch')) });
      // As a browser does when the request is stopped
      signal?.addEventListener('abort', () => reject(new DOMException('The operation was aborted.', 'AbortError')));
    });
  }
  return Promise.resolve(
    json(
      path === '/api/kwants' ? [{ id: 'k1', name: 'Ada', title: 'Lead', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }]
      : path === '/api/channels' ? [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }]
      : [],
    ),
  );
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { App } from './src/Shell';
`);

async function until(what, get) {
  const end = Date.now() + 5000;
  for (;;) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`waited 5 s, still missing: ${what}. On screen: ${text().slice(0, 200)}`);
    await wait(5);
  }
}
const text = () => document.body.textContent;
const alert = () => document.querySelector('[role="alert"]');
const again = () => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Try again');
const click = (el) => m.flushSync(() => el.click());
const openSpace = () => document.querySelector('[data-rail-space][aria-current="true"]')?.getAttribute('data-rail-space') ?? null;
const spacesShown = () => document.querySelectorAll('[data-rail-space]').length;
const settle = () => wait(40);

/** The app at an address. `tick()` runs the 15-second check; nothing else does. */
function start(t, { at = '/', first = null, readLimit = LIMIT } = {}) {
  answer = first;
  reads = [];
  localStorage.clear();
  dom.window.history.replaceState(null, '', at);
  const { setInterval: every } = g;
  const checks = new Set();
  g.setInterval = (cb, ms, ...rest) => {
    if (ms !== 15_000) return every(cb, ms, ...rest);
    checks.add(cb);
    return 0;
  };
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  let gone = false;
  const leave = () => {
    if (gone) return;
    gone = true;
    g.setInterval = every;
    m.flushSync(() => root.unmount());
    host.remove();
  };
  t.after(leave);
  m.flushSync(() => root.render(m.React.createElement(m.App, readLimit ? { readLimit } : {})));
  return { leave, tick: () => m.flushSync(() => [...checks].forEach((cb) => cb())) };
}
const failed = () => until('the sentence', () => alert()?.querySelector('p')?.textContent.trim() === SAYS);

for (const [how, broken] of [
  ['the request never answers', null],
  ['the answer’s text never ends', () => new Response(new ReadableStream({ start: (c) => c.enqueue(new TextEncoder().encode('[{"id":')) }))],
  ['there is no connection', () => Promise.reject(new TypeError('Failed to fetch'))],
  ['the server fails without a word', () => new Response('', { status: 500 })],
  ['a proxy answers with its own page', () => new Response('<h1>502 Bad Gateway</h1>', { status: 502 })],
  ['the answer isn’t a list', () => json({})],
]) {
  test(`First load, ${how}: our sentence, never the browser’s words, and the next check opens the app`, async (t) => {
    const { tick } = start(t, { first: broken });
    await failed();
    assert.doesNotMatch(text(), /abort|signal|fetch|JSON|HTTP|Loading/i);
    answer = good;
    tick();
    await until('the app', () => openSpace() === 'spc_default');
    assert.ok(!alert());
  });
}

test('First load: the server’s own sentence stays', async (t) => {
  start(t, { first: () => json({ error: 'The disk is full.' }, 500) });
  await until('the sentence', () => alert()?.querySelector('p')?.textContent.trim() === 'The disk is full.');
});

test('First load: the limit is 15 seconds', async (t) => {
  const set = g.setTimeout;
  const limits = [];
  g.setTimeout = (cb, ms, ...rest) => (ms === 15_000 && limits.push(ms), set(cb, ms, ...rest));
  t.after(() => (g.setTimeout = set));
  const { leave } = start(t, { readLimit: null });
  assert.equal(limits.length, 1);
  leave();
  assert.ok(reads[0].signal.aborted, 'leaving stops the request');
});

for (const [what, at, path] of [
  ['the bot in the address', '/s/spc_home/b/k1', '/s/spc_home/b/k1'],
  ['a notification’s link', '/?space=spc_home&kwant=k1', '/s/spc_home/b/k1'],
  ['a notification’s link to one card', '/?space=spc_home&kwant=k1&card=c9', '/s/spc_home/b/k1'],
  ['the Inbox in the address', '/s/spc_home/inbox', '/s/spc_home/inbox'],
]) {
  test(`A failed first try, then a good check: opens ${what}`, async (t) => {
    const { tick } = start(t, { at });
    reads[0].drop();
    await failed();
    tick();
    reads[1].answer(good());
    await until('the space', () => openSpace() === 'spc_home');
    await settle();
    assert.equal(dom.window.location.pathname + dom.window.location.search, path);
  });
}

test('A failed first try, then a good check: opens the last space used', async (t) => {
  const { tick } = start(t);
  localStorage.setItem('kwant.lastSpace', 'spc_home');
  reads[0].drop();
  await failed();
  tick();
  reads[1].answer(good());
  await until('the space', () => openSpace() === 'spc_home');
});

test('The window getting focus opens the app too', async (t) => {
  start(t, { at: '/s/spc_home' });
  reads[0].drop();
  await failed();
  m.flushSync(() => dom.window.dispatchEvent(new dom.window.Event('focus')));
  reads[1].answer(good());
  await until('the space', () => openSpace() === 'spc_home');
});

test('Two answers at once open the app once', async (t) => {
  const { tick } = start(t, { at: '/s/spc_home/b/k1', readLimit: 5000 });
  const opens = [];
  const put = localStorage.__proto__.setItem;
  localStorage.__proto__.setItem = function (k, v) {
    if (k === 'kwant.lastSpace') opens.push(v);
    return put.call(this, k, v);
  };
  t.after(() => (localStorage.__proto__.setItem = put));
  reads[0].drop();
  await failed();
  tick();
  tick();
  reads[1].answer(good());
  reads[2].answer(good());
  await until('the space', () => openSpace() === 'spc_home');
  await settle();
  assert.deepEqual(opens, ['spc_home']);
});

test('No spaces yet, then one: it opens', async (t) => {
  const { tick } = start(t);
  reads[0].answer(json([]));
  await until('the line', () => text().includes('No spaces yet.'));
  tick();
  reads[1].answer(good());
  await until('the app', () => openSpace() === 'spc_default');
});

test('Try again asks right there: Loading…, focus stays on the screen, a second failure is a new message', async (t) => {
  start(t);
  await failed();
  const old = alert();
  again().focus();
  click(again());
  assert.equal(reads.length, 2, 'asked once, at once');
  assert.ok(!alert() && document.querySelector('[role="status"]').textContent.includes('Loading…'));
  assert.ok(document.activeElement !== document.body && document.activeElement.contains(document.querySelector('[role="status"]')), 'focus isn’t lost');
  await failed();
  assert.notEqual(alert(), old, 'put in anew, so a screen reader says it again');
  click(again());
  reads.at(-1).answer(good());
  await until('the app', () => openSpace() === 'spc_default');
});

test('An older check that fails doesn’t end the wait after Try again', async (t) => {
  const { tick } = start(t, { readLimit: 5000 });
  reads[0].drop();
  await failed();
  tick();
  click(again());
  reads[1].drop();
  await settle();
  assert.ok(!alert(), 'still waiting for the newer one');
  reads[2].drop();
  await failed();
});

test('A check that fails again leaves the message as it is, so nothing is said twice', async (t) => {
  const { tick } = start(t);
  reads[0].drop();
  await failed();
  const line = alert();
  let changes = 0;
  const seen = new dom.window.MutationObserver((l) => (changes += l.length));
  seen.observe(line.parentElement, { subtree: true, childList: true, characterData: true, attributes: true });
  tick();
  reads[1].drop();
  await settle();
  seen.disconnect();
  assert.equal(alert(), line);
  assert.equal(changes, 0);
});

test('Open app: an older answer that comes late doesn’t replace a newer list', async (t) => {
  const { tick } = start(t, { readLimit: 5000 });
  reads[0].answer(good());
  await until('the app', () => spacesShown() === 2);
  tick();
  tick();
  reads.at(-1).answer(json([WORK, HOME, { ...HOME, id: 'spc_new', name: 'New one' }]));
  await until('the third space', () => spacesShown() === 3);
  reads.at(-2).answer(good());
  await settle();
  assert.equal(spacesShown(), 3);
});

test('Open app: a check that never answers is stopped after the limit', async (t) => {
  const { tick } = start(t);
  reads[0].answer(good());
  await until('the app', openSpace);
  tick();
  await until('the stop', () => reads.at(-1).signal?.aborted);
  assert.ok(openSpace() && !text().includes(SAYS));
});

// Guards: these hold without the change too.

test('Open app: checks that fail change nothing on screen (guard)', async (t) => {
  const { tick } = start(t, { at: '/s/spc_home/b/k1' });
  reads[0].answer(good());
  await until('the app', () => openSpace() === 'spc_home');
  for (let i = 0; i < 2; i++) {
    tick();
    reads.at(-1).drop();
    await settle();
  }
  assert.equal(openSpace(), 'spc_home');
  assert.ok(!text().includes('answering') && !again());
});

test('A good first answer opens the app with no message on the way (guard)', async (t) => {
  start(t, { at: '/s/spc_home' });
  let flashed = false;
  const seen = new dom.window.MutationObserver(() => (flashed ||= !!again()));
  seen.observe(document.body, { subtree: true, childList: true });
  await wait(100);
  reads[0].answer(good());
  await until('the app', () => openSpace() === 'spc_home');
  seen.disconnect();
  assert.ok(!flashed);
});
