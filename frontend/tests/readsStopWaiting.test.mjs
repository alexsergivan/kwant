// The Archived spaces window, "Picking who answers" and New space each start with a read. When no answer comes, it
// ends after a limit (15 s; the tests pass a short one) like a read that failed. A restore has no limit.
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
// As in a11yBasics: react-dom's idle timer in the app would keep the process alive.
after(() => dom.window.close());

const LIMIT = 250;
const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const counts = { bots: 2, ready_accounts: 1, unread: 0 };
const WORK = { id: 'spc_default', name: 'Work', icon: '💼', color: '#f59e0b', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts };
const OLD = { ...WORK, id: 'spc_old', name: 'Old plans', is_default: false, archived_at: '2026-12-01T00:00:00Z' };

/** What the server says when all is well. A test replaces the one it is about. */
const well = () => ({
  spaces: () => json([WORK]),
  archived: () => json([WORK, OLD]),
  restore: () => json({ ...OLD, archived_at: null }),
  laya: () => json({ state: 'online', detail: '', url: 'http://127.0.0.1:8090', managed: true }),
  other: (path) =>
    json(
      path === '/api/kwants' ? [{ id: 'k1', name: 'Ada', title: 'Lead', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }]
      : path === '/api/channels' ? [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }]
      : [],
    ),
});
let server = well();
let asked = [];
g.fetch = g.window.fetch = async (url, init) => {
  const [path, query = ''] = String(url).split('?');
  const what =
    init?.method === 'PATCH' ? 'restore'
    : path === '/api/laya/status' ? 'laya'
    : path !== '/api/spaces' ? 'other'
    : query.includes('archived=1') ? 'archived'
    : 'spaces';
  asked.push({ what, signal: init?.signal });
  return server[what](path, init);
};
const asks = (what) => asked.filter((a) => a.what === what);

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ArchivedSpacesModal } from './src/components/Spaces';
  export { LayaStatusRow } from './src/components/LayaStatus';
  export { App } from './src/Shell';
`);

const stopped = () => new DOMException('The operation was aborted.', 'AbortError');
/** Never answers. Like a browser's fetch, it fails with the browser's words when it is stopped. */
const never = (_path, init) => new Promise((_, reject) => init?.signal?.addEventListener('abort', () => reject(stopped())));
/** Answers at once, but its text never ends. */
const neverEnds = (status) => (_path, init) =>
  new Response(
    new ReadableStream({
      start(c) {
        c.enqueue(new TextEncoder().encode('[{"id":'));
        init?.signal?.addEventListener('abort', () => c.error(stopped()));
      },
    }),
    { status },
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
const offline = () => Promise.reject(new TypeError('Failed to fetch'));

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

function mount(t, component, props, answers = {}) {
  server = { ...well(), ...answers };
  asked = [];
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  let gone = false;
  const leave = () => {
    if (gone) return;
    gone = true;
    m.flushSync(() => root.unmount());
    host.remove();
  };
  t.after(leave);
  m.flushSync(() => root.render(m.React.createElement(component, props)));
  return leave;
}

const text = () => document.body.textContent;
const button = (name) => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const click = (el) => m.flushSync(() => el.click());
const alert = () => document.querySelector('[role="alert"]');
const BROWSER_WORDS = /abort|timed? ?out|signal|network|fetch|JSON|filter|No answer/i;
const ownWords = () => assert.doesNotMatch(text(), BROWSER_WORDS, 'no browser wording on screen');

/** Counts the timers of `ms` that are still set. */
function timersOf(t, ms) {
  const live = new Set();
  let made = 0;
  const { setTimeout: set, clearTimeout: clear } = g;
  g.setTimeout = (cb, after, ...rest) => {
    const id = set(cb, after, ...rest);
    if (after === ms) {
      live.add(id);
      made += 1;
    }
    return id;
  };
  g.clearTimeout = (id) => {
    live.delete(id);
    clear(id);
  };
  t.after(() => {
    g.setTimeout = set;
    g.clearTimeout = clear;
    for (const id of live) clear(id);
  });
  return { live: () => live.size, made: () => made };
}

// ---------------------------------------------------------------- Archived spaces

const FAILED = 'Couldn’t load archived spaces.';
const noop = () => {};
const openArchived = (t, answers, props = {}) => mount(t, m.ArchivedSpacesModal, { onClose: noop, onRestored: noop, readLimit: LIMIT, ...props }, answers);
const listed = () => button('Restore') && text().includes('Old plans');

for (const [how, broken] of [
  ['the request never answers', never],
  ['the answer’s text never ends', neverEnds(200)],
  ['a refusal’s text never ends', neverEnds(500)],
  ['the connection drops in the middle of the answer', breaksOff],
  ['there is no connection', offline],
  ['the answer isn’t a list', () => json({})],
]) {
  test(`Archived spaces, ${how}: our sentence and Retry, which loads the list`, async (t) => {
    openArchived(t, { archived: broken });
    await until('the sentence', () => alert()?.querySelector('span')?.textContent === FAILED);
    ownWords();
    assert.ok(!text().includes('Loading…'), 'no longer loading');
    let answer;
    server.archived = () => new Promise((r) => (answer = r));
    button('Retry').focus();
    click(button('Retry'));
    assert.ok(text().includes('Loading…'), 'loading again');
    assert.ok(!alert(), 'the sentence is gone');
    assert.ok(document.activeElement === document.querySelector('[role="dialog"]'), 'focus stays in the window');
    answer(well().archived());
    await until('the list', listed);
    assert.ok(!alert());
    assert.equal(asks('archived').length, 2, 'Retry asks once');
  });
}

test('Archived spaces: a Retry that gets no answer either ends in the sentence again', async (t) => {
  openArchived(t, { archived: never });
  click(await until('Retry', () => button('Retry')));
  assert.ok(!button('Retry'));
  await until('Retry again', () => button('Retry') && text().includes(FAILED));
});

test('Archived spaces: an answer after the limit changes nothing', async (t) => {
  let answer;
  openArchived(t, { archived: () => new Promise((r) => (answer = r)) });
  await until('the sentence', () => text().includes(FAILED));
  answer(well().archived());
  await wait(50);
  assert.ok(text().includes(FAILED) && button('Retry') && !listed());
});

test('Archived spaces: closing the window stops the request and its timer', async (t) => {
  const timers = timersOf(t, 23_456);
  const leave = openArchived(t, { archived: never }, { readLimit: 23_456 });
  assert.equal(timers.live(), 1);
  leave();
  assert.equal(timers.live(), 0);
  assert.ok(asks('archived')[0].signal.aborted, 'the request is stopped too');
});

test('Archived spaces: the limit is 15 seconds, and an answer clears its timer', async (t) => {
  const timers = timersOf(t, 15_000);
  openArchived(t, {}, { readLimit: undefined });
  await until('the list', listed);
  assert.equal(timers.made(), 1);
  assert.equal(timers.live(), 0);
});

test('Archived spaces: Retry is there after the server’s own sentence too', async (t) => {
  openArchived(t, { archived: () => json({ error: 'Only the owner can see these.' }, 403) });
  await until('the sentence', () => text().includes('Only the owner can see these.'));
  server.archived = well().archived;
  click(button('Retry'));
  await until('the list', listed);
});

// Guards: these hold without the limit too.

test('Archived spaces: a list that answers just in time shows normally, and stays', async (t) => {
  openArchived(t, { archived: async () => (await wait(400), well().archived()) }, { readLimit: 1000 });
  await until('the list', listed);
  await wait(700);
  assert.ok(listed() && !alert());
});

test('Archived spaces: the server’s own sentence shows as it is', async (t) => {
  openArchived(t, { archived: () => json({ error: 'Only the owner can see these.' }, 403) });
  await until('the sentence', () => text().includes('Only the owner can see these.'));
  assert.ok(!text().includes(FAILED));
});

test('Archived spaces: a Restore that takes longer than the limit still restores', async (t) => {
  const restored = [];
  openArchived(t, { restore: async () => (await wait(LIMIT * 5), well().restore()) }, { onRestored: (s) => restored.push(s.id) });
  await until('the list', listed);
  click(button('Restore'));
  await wait(LIMIT * 2);
  assert.ok(!alert() && button('Restore').disabled, 'still working, no error');
  await until('the restore', () => restored.length === 1);
  assert.equal(asks('restore')[0].signal, undefined, 'nothing can stop it');
});

test('Archived spaces: a Restore that fails says so, and the list stays', async (t) => {
  openArchived(t, { restore: () => json({ error: 'You already have a space called Old plans.' }, 409) });
  await until('the list', listed);
  click(button('Restore'));
  await until('the sentence', () => alert()?.textContent === 'You already have a space called Old plans.');
  assert.ok(listed() && !button('Retry'));
});

// ---------------------------------------------------------------- Picking who answers

const ON = 'On · picks the best bot for each message';
const OFF = 'Off · picks by matching words';
const CHECKING = 'Checking…';
const says = (line) => document.querySelector('[role="status"]')?.textContent === line;
const isOff = () => json({ state: 'offline', detail: '', url: 'http://127.0.0.1:8090', managed: true });

/** The row, its pauses between checks a hundredth as long. `pauses` has the real ones, in order. */
function openLaya(t, answers, readLimit = 60) {
  const pauses = [];
  const set = g.setTimeout;
  g.setTimeout = (cb, ms, ...rest) => {
    const pause = ms === 4000 || ms === 20000;
    if (pause) pauses.push(ms);
    return set(cb, pause ? ms / 100 : ms, ...rest);
  };
  t.after(() => (g.setTimeout = set));
  const leave = mount(t, m.LayaStatusRow, { readLimit }, answers);
  return { pauses, leave };
}
/** Answers the checks one by one; the last one stays for all that follow. */
const inTurn = (...answers) => {
  let i = 0;
  return (...a) => answers[Math.min(i++, answers.length - 1)](...a);
};

for (const [how, broken] of [['never answers', never], ['never ends its answer', neverEnds(200)]]) {
  test(`Picking who answers: a first check that ${how} is followed by a second one, and its state shows`, async (t) => {
    const { pauses } = openLaya(t, { laya: inTurn(broken, well().laya) });
    assert.ok(says(CHECKING));
    await until('the state', () => says(ON));
    assert.equal(pauses[0], 4000, 'planned as after any failed check');
    assert.ok(asks('laya')[0].signal.aborted, 'the stuck check is stopped');
  });
}

test('Picking who answers: a later check that never answers doesn’t stop the ones after it', async (t) => {
  const { pauses } = openLaya(t, { laya: inTurn(well().laya, never, isOff) });
  await until('On', () => says(ON));
  await until('Off', () => says(OFF));
  assert.deepEqual(pauses.slice(0, 2), [20000, 4000]);
});

for (const [how, broken] of [['never answer', never], ['fail at once', offline], ['answer with an error', () => json({ error: 'busy' }, 503)]]) {
  test(`Picking who answers: On stays while two checks in a row ${how}, the third makes it Checking…, an answer brings it back`, async (t) => {
    const seen = [];
    let back = false;
    let n = 0;
    openLaya(t, {
      laya: (...a) => {
        n += 1;
        seen.push(document.querySelector('[role="status"]')?.textContent);
        return n === 1 || back ? well().laya() : broken(...a);
      },
    });
    await until('On', () => says(ON));
    await until('Checking…', () => says(CHECKING));
    assert.deepEqual(seen.slice(0, 4), [CHECKING, ON, ON, ON], 'what stood there when each check started');
    back = true;
    await until('On again', () => says(ON));
  });
}

test('Picking who answers: misses that aren’t in a row keep On, an answer starts the count again', async (t) => {
  const seen = [];
  const on = well().laya;
  const next = inTurn(on, offline, offline, on, offline, offline, on);
  openLaya(t, {
    laya: (...a) => {
      seen.push(document.querySelector('[role="status"]')?.textContent);
      return next(...a);
    },
  });
  await until('the seventh check', () => seen.length >= 7);
  assert.deepEqual(seen.slice(0, 7), [CHECKING, ON, ON, ON, ON, ON, ON], 'what stood there when each check started');
});

test('Picking who answers: leaving the page stops the check and its timer', async (t) => {
  const timers = timersOf(t, 23_456);
  const { leave, pauses } = openLaya(t, { laya: never }, 23_456);
  assert.equal(timers.live(), 1);
  leave();
  assert.equal(timers.live(), 0);
  assert.ok(asks('laya')[0].signal.aborted);
  await wait(100);
  assert.equal(asks('laya').length, 1, 'no further check');
  assert.deepEqual(pauses, []);
});

test('Picking who answers: one failed check keeps On (guard)', async (t) => {
  const { pauses } = openLaya(t, { laya: inTurn(well().laya, offline, well().laya) });
  await until('On', () => says(ON));
  await until('the check after the failed one', () => pauses.length === 3);
  assert.ok(says(ON));
  assert.deepEqual(pauses, [20000, 4000, 20000]);
});

// ---------------------------------------------------------------- New space

const newButton = () => document.querySelector('[data-rail-new]');
const newWindow = () => [...document.querySelectorAll('[role="dialog"]')].find((d) => d.textContent.includes('Create space'));
const openApp = async (t, answers, readLimit = LIMIT) => {
  const leave = mount(t, m.App, { readLimit }, answers);
  await until('the rail', newButton);
  return leave;
};
const typeName = (value) => {
  const input = newWindow().querySelector('input');
  Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(input, value);
  m.flushSync(() => input.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
};

for (const [how, broken] of [['never answer', never], ['never end their answer', neverEnds(200)]]) {
  test(`New space opens although the archived spaces ${how}`, async (t) => {
    await openApp(t, { archived: broken });
    click(newButton());
    await until('the window', newWindow);
    assert.ok(asks('archived')[0].signal.aborted, 'the stuck request is stopped');
  });
}

test('New space pressed again while it waits: one request, and the window doesn’t come back after closing', async (t) => {
  await openApp(t, { archived: never });
  click(newButton());
  await wait(LIMIT / 2);
  click(newButton());
  click(newButton());
  await until('the window', newWindow);
  assert.equal(asks('archived').length, 1);
  click([...newWindow().querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel'));
  await wait(LIMIT * 2);
  assert.ok(!newWindow(), 'it stays closed');
  click(newButton());
  await until('the window, asked for again', newWindow);
});

test('New space: leaving the app stops the request', async (t) => {
  const leave = await openApp(t, { archived: never }, 23_456);
  click(newButton());
  await until('the request', () => asks('archived').length === 1);
  leave();
  assert.ok(asks('archived')[0].signal.aborted);
});

test('New space: archived names that arrive in time count as taken (guard)', async (t) => {
  await openApp(t, { archived: async () => (await wait(100), well().archived()) }, 1000);
  click(newButton());
  await until('the window', newWindow);
  typeName('Old plans');
  click(button('Create space'));
  await until('the hint', () => text().includes('You already have a space called Old plans.'));
});
