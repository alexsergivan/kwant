// kwant answers, but the live stream is held back (a proxy that collects it): Send works and one quiet line says so.
// "Offline" stays for when kwant doesn't answer. Every timer is held here and moves only with `tick()`, so nothing waits.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { after } from 'node:test';
import { loadBundled } from './bundle.mjs';

const ui = await loadBundled(`
  export { keepStreamOpen, streamSignInCheck, watchConnection, RECONNECT_DELAYS_MS, OPEN_LIMIT_MS, OFFLINE_GRACE_MS, BACK_ONLINE_MS } from './src/connection';
  export { ConnectionBar } from './src/components/ConnectionBar';
  export { createElement } from 'react';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
`);

const LIMIT = ui.OPEN_LIMIT_MS;
const GRACE = ui.OFFLINE_GRACE_MS;
const [FIRST] = ui.RECONNECT_DELAYS_MS;
const g = globalThis;
const { setTimeout: set, clearTimeout: clear } = g;
let now = 0;
let timers = new Map();
g.setTimeout = (fn, ms = 0) => {
  const id = {};
  timers.set(id, { fn, at: now + ms });
  return id;
};
g.clearTimeout = (id) => (timers.delete(id) ? undefined : clear(id));
after(() => Object.assign(g, { setTimeout: set, clearTimeout: clear }));

/** Lets every answer that is already there be read. */
const settle = () => new Promise((r) => set(r, 2));
async function tick(ms) {
  const until = now + ms;
  for (;;) {
    const due = [...timers].filter(([, t]) => t.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
    if (!due) break;
    timers.delete(due[0]);
    now = due[1].at;
    due[1].fn();
    await settle();
  }
  now = until;
  await settle();
}

const status = (authenticated) => new Response(JSON.stringify({ auth_required: true, authenticated }));
/** What the sign-in check meets. */
const ANSWERS = {
  in: async () => status(true),
  out: async () => status(false),
  refused: async () => { throw new TypeError('Failed to fetch'); },
  502: async () => new Response('<h1>502 Bad Gateway</h1>', { status: 502 }),
  silent: () => new Promise(() => {}),
};

/** The app's stream as App.tsx opens it. No stream opens or fails by itself: that is up to the test. */
function live(t, kwant = 'in') {
  now = 0;
  timers = new Map();
  const app = { kwant, streams: [], shown: [], at: [], checks: [], reads: 0, out: 0 };
  g.fetch = () => {
    app.checks.push(now);
    return ANSWERS[app.kwant]();
  };
  const link = ui.watchConnection((s) => {
    app.shown.push(s);
    app.at.push(now);
  });
  const kept = ui.keepStreamOpen({
    open: () => {
      const heard = {};
      const s = {
        onopen: null,
        onerror: null,
        closed: false,
        close() { this.closed = true; },
        addEventListener: (type, fn) => (heard[type] = fn),
        /** The server's `alive`, or any other `message`. */
        hear: (type) => heard[type]?.({}),
      };
      app.streams.push(s);
      return s;
    },
    onOpen: () => link.open(),
    onError: () => link.error(),
    held: () => link.waiting(),
    clock: () => now,
    signedIn: (left) => ui.streamSignInCheck(undefined, left),
    onSignedOut: () => app.out++,
    onReach: (answered) => {
      link.reach(answered);
      if (answered) app.reads++;
    },
  });
  app.last = () => app.streams.at(-1);
  app.leave = () => {
    kept.dispose();
    link.dispose();
  };
  t.after(app.leave);
  return app;
}
/** Until the waiting line shows. */
async function waiting(t) {
  const app = live(t);
  await tick(LIMIT + GRACE);
  assert.deepEqual(app.shown, ['waiting']);
  return app;
}

test('kwant answers but the first stream never opens: live updates are waiting, never "Offline"', async (t) => {
  const app = await waiting(t);
  await tick(10 * 60_000);
  assert.deepEqual(app.shown, ['waiting'], 'one line, for as long as it lasts');
  assert.ok(app.streams.length >= 15, 'it keeps trying to open the stream');
  assert.equal(app.streams.filter((s) => !s.closed).length <= 1, true, 'never two at once');
});

test('kwant answers but the stream does not come back after a drop: waiting, never "Offline"', async (t) => {
  const app = live(t);
  app.last().onopen();
  await tick(60_000);
  app.last().onerror();
  await tick(5 * 60_000);
  assert.deepEqual(app.shown, ['waiting']);
  assert.equal(app.at[0], 60_000 + GRACE);
});

test('The stream opens after all: the waiting line goes away, with no "Back online"', async (t) => {
  const app = await waiting(t);
  await tick(FIRST);
  app.last().onopen();
  await tick(15_000);
  app.last().hear('alive');
  assert.deepEqual(app.shown, ['waiting', 'online']);
});

test('The network drops while the waiting line shows: "Offline" after 3 seconds, like any drop', async (t) => {
  const app = await waiting(t);
  await tick(20_000);
  const at = now;
  app.kwant = 'refused';
  app.last().onerror();
  await settle();
  await tick(GRACE - 1);
  assert.deepEqual(app.shown, ['waiting']);
  await tick(1);
  assert.deepEqual(app.shown, ['waiting', 'offline']);
  assert.equal(app.at[1] - at, GRACE);
  await tick(5 * 60_000);
  assert.deepEqual(app.shown, ['waiting', 'offline'], 'one line for the whole outage');
});

for (const [kwant, most] of [['refused', 8000], ['502', 8000], ['silent', 28_000]]) {
  test(`kwant stops (${kwant}) and no stream says so: "Offline" within ${most / 1000} seconds`, async (t) => {
    // At every moment of a stream's life, the wait between two streams included.
    for (let ms = 500; ms <= LIMIT + 4000; ms += 3100) {
      const app = await waiting(t);
      await tick(ms);
      const at = now;
      app.kwant = kwant;
      await tick(most);
      assert.deepEqual(app.shown, ['waiting', 'offline'], `stopped ${ms} ms after the line`);
      assert.ok(app.at[1] - at >= GRACE, 'not before the 3 seconds');
      app.leave();
    }
  });
}

test('kwant answers again but the stream still never opens: "Offline" gives way to the waiting line', async (t) => {
  const app = live(t, 'refused');
  await tick(LIMIT + 60_000);
  assert.deepEqual(app.shown, ['offline']);
  app.kwant = 'in';
  await tick(15_000);
  assert.deepEqual(app.shown, ['offline', 'waiting']);
});

test('One failed check in between never changes the line', async (t) => {
  const app = await waiting(t);
  for (let i = 0; i < 20; i++) {
    await tick(7300);
    const n = app.checks.length;
    app.kwant = 'refused';
    while (app.checks.length === n) await tick(100);
    app.kwant = 'in';
  }
  assert.deepEqual(app.shown, ['waiting']);
});

test('Signed out while the waiting line shows: the sign-in screen takes over, once', async (t) => {
  const app = await waiting(t);
  app.kwant = 'out';
  await tick(6000);
  assert.equal(app.out, 1, 'without waiting for the 30 seconds');
  await tick(60_000);
  assert.equal(app.out, 1);
  assert.equal(timers.size, 0);
  assert.equal(app.streams.every((s) => s.closed), true);
});

test('While the stream is held back the chat is read about every 5 seconds', async (t) => {
  const app = await waiting(t);
  const from = app.reads;
  await tick(5 * 60_000);
  assert.ok(app.reads - from >= 45 && app.reads - from <= 62, `${app.reads - from} reads in 5 minutes`);
});

const bar = (state, chat) => ui.renderToStaticMarkup(ui.createElement(ui.ConnectionBar, { state, chat }));
test('The waiting line has its own words and never says "Offline"', () => {
  assert.match(bar('waiting'), />Replies show a few seconds late</);
  assert.doesNotMatch(bar('waiting'), /offline|reconnect|<button/i);
});

test('In a chat the line sits under the header at every width, on other pages on the header row', () => {
  const under = 'top-[calc(env(safe-area-inset-top)+4.25rem)]';
  for (const state of ['offline', 'waiting', 'back']) {
    assert.ok(bar(state, true).includes(under), state);
    assert.ok(!bar(state, true).includes('sm:top-'), state);
    assert.ok(bar(state, false).includes(under), state);
    assert.ok(bar(state, false).includes('sm:top-[calc(env(safe-area-inset-top)+0.875rem)]'), state);
  }
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /<ConnectionBar state=\{connection\} chat=\{page === 'chat'\} \/>/);
});

test('The waiting line goes behind dialogs, "Offline" and "Back online" stay above them', () => {
  assert.match(bar('waiting'), / z-30 /);
  assert.doesNotMatch(bar('waiting'), /z-\[70\]/);
  for (const state of ['offline', 'back']) assert.match(bar(state), / z-\[70\] /, state);
});

test('App.tsx reads the chat on each answer, and only "offline" makes Send wait', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /offline=\{connection === 'offline'\}/);
  assert.match(app, /onReach: \(answered\) => \{\s*link\.reach\(answered\);/);
  assert.match(app, /withoutLive\.read\(\)/);
});

test('kwant does not answer either: "Offline", and it keeps trying (guard)', async (t) => {
  for (const kwant of ['refused', '502', 'silent']) {
    const app = live(t, kwant);
    await tick(LIMIT + GRACE);
    assert.deepEqual(app.shown, ['offline'], kwant);
    await tick(5 * 60_000);
    assert.deepEqual(app.shown, ['offline'], kwant);
    assert.ok(app.streams.length >= 6, `${kwant}: ${app.streams.length} streams`);
    app.leave();
  }
});

test('A restart of kwant: "Offline", then straight to "Back online" (guard)', async (t) => {
  const app = live(t);
  app.last().onopen();
  app.kwant = '502';
  app.last().onerror();
  await tick(20_000);
  app.kwant = 'in';
  while (app.last().closed) await tick(100);
  app.last().onopen();
  await tick(ui.BACK_ONLINE_MS);
  assert.deepEqual(app.shown, ['offline', 'back', 'online']);
});

test('A blip shows nothing (guard)', async (t) => {
  const app = live(t);
  app.last().onopen();
  app.last().onerror();
  await tick(FIRST);
  app.last().onopen();
  await tick(60_000);
  assert.deepEqual(app.shown, []);
});

test('An open stream asks nothing and leaves no timer (guard)', async (t) => {
  const app = live(t);
  await tick(2000);
  app.last().onopen();
  const n = app.checks.length;
  assert.equal(timers.size, 0);
  await tick(3_600_000);
  assert.equal(app.checks.length, n);
});

test('A check that was still on its way when the stream opened changes nothing (guard)', async (t) => {
  let answer;
  ANSWERS.late = () => new Promise((r) => (answer = r));
  const app = live(t, 'late');
  await tick(6000);
  app.last().onopen();
  answer?.(status(true)); // nobody asked before this change
  await settle();
  assert.equal(app.reads, 0);
  await tick(60_000);
  app.kwant = 'refused';
  app.last().onerror();
  await tick(GRACE);
  assert.deepEqual(app.shown, ['offline'], 'the old answer does not count for a later drop');
});

test('Leaving the page leaves no timer and asks nothing (guard)', async (t) => {
  for (const ms of [2000, 12_000, LIMIT + 500, LIMIT + GRACE + 9000]) {
    const app = live(t);
    await tick(ms);
    app.leave();
    const n = app.checks.length;
    assert.equal(timers.size, 0);
    await tick(60_000);
    assert.equal(app.checks.length, n);
  }
});
