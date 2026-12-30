// Settings → Coding agents: a list that never answers ends in the same sentence and Retry as one that fails, after
// a limit (15 s; the tests pass a short one). Only reads have it: Connect and Revoke wait for their answer.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

// The DOM exists before react-dom loads, so its event system is on.
const dom = new JSDOM('<!doctype html><body></body>', { url: 'https://kwant.example/settings', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'sessionStorage']) {
  Object.defineProperty(globalThis, k, { value: k === 'window' ? dom.window : dom.window[k], configurable: true, writable: true });
}
globalThis.requestAnimationFrame = (cb) => setTimeout(cb, 0);
globalThis.cancelAnimationFrame = (id) => clearTimeout(id);
globalThis.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  import React from 'react';
  import { CodingAgents } from './src/components/CodingAgents';
  export { React, CodingAgents };
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
`);

const doc = dom.window.document;
const LIMIT = 250;
const WORK = { id: 'spc_default', name: 'Work', archived_at: null };
const HOME = { id: 'spc_home', name: 'Home', archived_at: null };
const TOKEN = 'kag_' + 'A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8S9t0U1v'.slice(0, 43);
const conn = (id, space_ids) => ({ id, name: id, space_ids, bots: 'all', created_at: '2026-12-01T10:00:00Z', last_used_at: null });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** Waits for the thing the next step needs, 5 s at most, and says what was missing. */
async function until(what, get) {
  const end = Date.now() + 5000;
  for (;;) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`waited 5 s, still missing: ${what}`);
    await wait(5);
  }
}

const card = () => doc.querySelector('[data-coding-agents]');
const says = (line) => card().textContent.includes(line);
const button = (name) => [...card().querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const labelled = (name) => [...card().querySelectorAll('input')].find((i) => i.closest('label')?.textContent.trim() === name);
const click = (el) => m.flushSync(() => el.click());
const row = () => card().querySelector('[data-agent-row]');
const reaches = () => row().querySelectorAll('p')[1].textContent;

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const stopped = () => new DOMException('The operation was aborted.', 'AbortError');
/** Never answers. Like a browser's fetch, it fails with the browser's words when it is stopped. */
const never = (_url, init) => new Promise((_, reject) => init.signal?.addEventListener('abort', () => reject(stopped())));
/** Answers at once, but its text never ends. */
const neverEnds = (_url, init) =>
  new Response(
    new ReadableStream({
      start(c) {
        c.enqueue(new TextEncoder().encode('[{"id":'));
        init.signal?.addEventListener('abort', () => c.error(stopped()));
      },
    }),
    { status: 200 },
  );
/** Answers at once, and the connection drops in the middle of its text. */
const breaksOff = () =>
  new Response(
    new ReadableStream({
      start: (c) => c.enqueue(new TextEncoder().encode('[{"id":')),
      pull: (c) => c.error(new TypeError('network error')),
    }),
    { status: 200 },
  );

/** What the server says when all is well. A test replaces the one it is about. */
const well = () => ({
  spaces: () => json([WORK]),
  archived: () => json([]),
  bots: () => json([{ id: 'kw_1', name: 'Vega' }]),
  list: () => json({ connections: [conn('Codex', ['spc_default'])], max: 10 }),
  activity: () => json({ calls: [{ connection_id: 'x', connection_name: 'x', tool: 'ask', bot: 'Vega', outcome: 'ok', at: '2026-12-01T10:00:00Z' }] }),
  create: () => json({ connection: conn('Cursor', ['spc_default']), token: TOKEN }, 201),
  revoke: () => new Response(null, { status: 204 }),
});

const which = (url, method = 'GET') =>
  method === 'POST' ? 'create'
  : method === 'DELETE' ? 'revoke'
  : url === '/api/spaces?archived=1' ? 'archived'
  : url === '/api/spaces' ? 'spaces'
  : url.startsWith('/api/kwants') ? 'bots'
  : url.endsWith('/activity') ? 'activity'
  : 'list';

/** The whole card; `readLimit` null leaves the app's own. `server` can be changed while it is open; `asked` has every request. */
function open(t, answers = {}, readLimit = LIMIT) {
  const server = { ...well(), ...answers };
  const asked = [];
  const send = async (url, init = {}) => {
    const what = which(url, init.method);
    asked.push({ what, signal: init.signal });
    return server[what](url, init);
  };
  const host = doc.body.appendChild(doc.createElement('div'));
  const root = m.createRoot(host);
  let gone = false;
  const leave = () => {
    if (gone) return;
    gone = true;
    root.unmount();
    host.remove();
  };
  t.after(leave);
  m.flushSync(() => root.render(m.React.createElement(m.CodingAgents, { send, currentSpace: 'spc_default', origin: 'https://kwant.example', ...(readLimit && { readLimit }) })));
  return { server, asked, leave };
}

const openForm = async () => {
  click(await until('the button that adds one', () => card().querySelector('[data-agent-add]:not(:disabled)')));
  await until('the form', () => card().querySelector('[data-agent-new]'));
};
const typeName = (value) => {
  const input = card().querySelector('input:not([type])');
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(input, value);
  m.flushSync(() => input.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
};

const BROWSER_WORDS = /abort|timed? ?out|signal|network|fetch|JSON|No answer/i;
const ownWords = () => assert.doesNotMatch(card().textContent, BROWSER_WORDS, 'no browser wording on screen');

/** The lists with a sentence: how to get to it, what it says, and what is there once Retry worked. */
const LISTS = [
  {
    name: 'the bots of a space',
    what: 'bots',
    sentence: 'Couldn’t load the bots in Work.',
    async reach() {
      await openForm();
      click(await until('the pick of bots', () => labelled('Work') && labelled('Only the bots I pick')));
    },
    loaded: () => labelled('Vega'),
  },
  { name: 'the spaces', what: 'spaces', sentence: 'Couldn’t load your spaces.', reach: openForm, loaded: () => labelled('Work') },
  { name: 'the connections', what: 'list', sentence: 'Couldn’t load coding agents.', reach: async () => {}, loaded: row },
  {
    name: 'recent activity',
    what: 'activity',
    sentence: 'Couldn’t load recent activity.',
    reach: async () => click(await until('the row', () => row() && button('Recent activity'))),
    loaded: () => says('Asked Vega'),
  },
];

for (const { name, what, sentence, reach, loaded } of LISTS) {
  for (const [how, broken] of [['the request never answers', never], ['the answer’s text never ends', neverEnds]]) {
    test(`${name}, ${how}: the sentence and Retry, which loads the list`, async (t) => {
      const { server, asked } = open(t, { [what]: broken });
      await reach();
      await until(`"${sentence}"`, () => says(sentence));
      ownWords();
      assert.ok(!loaded(), 'nothing is shown as loaded');
      const before = asked.filter((a) => a.what === what).length;
      server[what] = well()[what];
      click(await until('Retry', () => button('Retry')));
      await until('the list', loaded);
      assert.ok(!says(sentence) && !button('Retry'), 'the sentence is gone');
      assert.equal(asked.filter((a) => a.what === what).length, before + 1, 'Retry asks once');
    });
  }

  test(`${name}: an answer after the limit changes nothing`, async (t) => {
    let answer;
    open(t, { [what]: () => new Promise((r) => (answer = r)) });
    await reach();
    await until(`"${sentence}"`, () => says(sentence));
    answer(well()[what]());
    await wait(50);
    assert.ok(says(sentence) && button('Retry'), 'still the sentence and Retry');
    assert.ok(!loaded());
  });
}

for (const { name, what, sentence, reach } of LISTS.filter((l) => l.what === 'list' || l.what === 'activity')) {
  test(`${name}: the connection drops in the middle of the answer: our sentence, not the browser's`, async (t) => {
    open(t, { [what]: breaksOff });
    await reach();
    await until(`"${sentence}"`, () => says(sentence));
    ownWords();
  });
}

for (const [how, broken] of [['the request never answers', never], ['the answer’s text never ends', neverEnds]]) {
  test(`the archived spaces, ${how}: the request stops and the row keeps counting`, async (t) => {
    const { asked } = open(t, { archived: broken, list: () => json({ connections: [conn('Codex', ['spc_default', 'spc_old'])], max: 10 }) });
    const request = await until('the request for the archived spaces', () => asked.find((a) => a.what === 'archived'));
    await until('its end', () => request.signal?.aborted);
    await wait(20);
    assert.equal(reaches(), 'Work and 1 other space · All bots');
    assert.ok(!card().querySelector('[role="alert"]'), 'and nothing is said');
    ownWords();
  });
}

test('one space’s bots never answer: the other space’s are there', async (t) => {
  open(t, { spaces: () => json([WORK, HOME]), bots: (url, init) => (url.includes('spc_home') ? json([{ id: 'kw_2', name: 'Pip' }]) : never(url, init)) });
  await openForm();
  click(await until('the spaces', () => labelled('Home')));
  click(labelled('Only the bots I pick'));
  assert.ok(says('Couldn’t load the bots in Work.'));
  assert.ok(labelled('Pip'));
});

/** Counts the timers of `ms` that are still set. */
function timersOf(t, ms) {
  const live = new Set();
  let made = 0;
  const { setTimeout: set, clearTimeout: clear } = globalThis;
  globalThis.setTimeout = (cb, after, ...rest) => {
    const id = set(cb, after, ...rest);
    if (after === ms) {
      live.add(id);
      made += 1;
    }
    return id;
  };
  globalThis.clearTimeout = (id) => {
    live.delete(id);
    clear(id);
  };
  t.after(() => {
    globalThis.setTimeout = set;
    globalThis.clearTimeout = clear;
    for (const id of live) clear(id);
  });
  return { live: () => live.size, made: () => made };
}

test('leaving the page stops the requests and their timers', async (t) => {
  const timers = timersOf(t, 23_456);
  const { asked, leave } = open(t, { spaces: never, list: never }, 23_456);
  await until('both requests', () => asked.length === 2);
  assert.equal(timers.live(), 2);
  leave();
  await until('the timers to stop', () => timers.live() === 0);
  assert.ok(asked.every((a) => a.signal.aborted), 'the requests are stopped too');
});

test('the limit is 15 seconds, and an answer clears its timer', async (t) => {
  const timers = timersOf(t, 15_000);
  open(t, {}, null);
  await until('the row with its name', () => row() && reaches().startsWith('Work'));
  assert.equal(timers.made(), 3, 'the connections, the spaces and one space’s bots');
  assert.equal(timers.live(), 0);
});

// Guards: these hold without the limit too.

test('lists that answer just in time show normally, and stay', async (t) => {
  const soon = (what) => async () => (await wait(400), well()[what]());
  open(t, { list: soon('list'), spaces: soon('spaces') }, 1000);
  await until('the row with its name', () => row() && reaches() === 'Work · All bots');
  await wait(700);
  assert.equal(reaches(), 'Work · All bots');
  assert.ok(!card().querySelector('[role="alert"]'));
});

test('recent activity closed and opened again: the first request’s limit doesn’t end the second', async (t) => {
  const { server } = open(t, { activity: never }, 200);
  await until('the row', row);
  click(button('Recent activity'));
  click(button('Recent activity'));
  server.activity = well().activity;
  click(button('Recent activity'));
  await until('the activity', () => says('Asked Vega'));
  await wait(300);
  assert.ok(says('Asked Vega'));
  assert.ok(!says('Couldn’t load recent activity.'));
});

test('Connect that takes longer than the limit still ends with the token', async (t) => {
  const { asked } = open(t, { create: async () => (await wait(LIMIT * 5), well().create()) });
  await openForm();
  await until('the space', () => labelled('Work'));
  typeName('Cursor');
  click(button('Create'));
  await wait(LIMIT * 2);
  assert.ok(!card().querySelector('[role="alert"]'), 'no error while it works');
  assert.ok(button('Create').disabled, 'still busy');
  await until('the token', () => card().querySelector('[data-agent-token]')?.textContent === TOKEN);
  assert.equal(asked.find((a) => a.what === 'create').signal, undefined, 'nothing can stop it');
});

test('Revoke that takes longer than the limit still removes the row', async (t) => {
  const { asked } = open(t, { revoke: async () => (await wait(LIMIT * 5), well().revoke()) });
  await until('the row', row);
  click(button('Revoke'));
  click(card().querySelector('[data-agent-revoke]'));
  await wait(LIMIT * 2);
  assert.ok(row() && !card().querySelector('[role="alert"]'), 'no error while it works');
  await until('the row to go', () => !row());
  assert.equal(asked.find((a) => a.what === 'revoke').signal, undefined, 'nothing can stop it');
});
