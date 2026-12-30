// The live updates come back when the sign-in check before a reconnect gets no answer: it ends after 15 seconds and the
// stream is opened again. Every timer is held here and moves only with `tick()`, so nothing waits.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { readFileSync } from 'node:fs';
import { loadBundled } from './bundle.mjs';

const ui = await loadBundled(`
  export { keepStreamOpen, streamSignInCheck, watchConnection, RECONNECT_DELAYS_MS, OFFLINE_GRACE_MS, BACK_ONLINE_MS } from './src/connection';
`);

const LIMIT = 15_000;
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
const settle = () => new Promise((r) => set(r, 5));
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

const json = (body, status = 200) => new Response(JSON.stringify(body), { status });
const signedInAnswer = () => json({ auth_required: true, authenticated: true });
const signedOutAnswer = () => json({ auth_required: true, authenticated: false });
/** The headers come; the text comes only with `finish(text)`. */
function slowText() {
  let body;
  const answer = new Response(new ReadableStream({ start: (c) => (body = c) }));
  const finish = (text) => {
    body.enqueue(new TextEncoder().encode(text));
    body.close();
  };
  return { answer, finish };
}

/** The app's stream as App.tsx opens it, with every sign-in check waiting here for the test's answer. */
function live(t) {
  now = 0;
  timers = new Map();
  const streams = [];
  const checks = [];
  const shown = [];
  let out = 0;
  g.fetch = (url, init) => {
    assert.equal(String(url), '/api/auth/status');
    return new Promise((answer, fail) => checks.push({ answer, fail, signal: init?.signal }));
  };
  const link = ui.watchConnection((s) => shown.push(s));
  const kept = ui.keepStreamOpen({
    open: () => {
      const s = { onopen: null, onerror: null, closed: false, close() { this.closed = true; } };
      streams.push(s);
      return s;
    },
    onOpen: () => link.open(),
    onError: () => link.error(),
    signedIn: (left) => ui.streamSignInCheck(undefined, left),
    onSignedOut: () => out++,
  });
  const leave = () => {
    kept.dispose();
    link.dispose();
  };
  t.after(leave);
  streams[0].onopen();
  return {
    streams, checks, shown, leave,
    signedOut: () => out,
    /** The live updates drop, and the app asks whether this browser is still signed in. */
    async drop() {
      const n = checks.length;
      streams.at(-1).onerror();
      await tick(ui.RECONNECT_DELAYS_MS[0]);
      assert.equal(checks.length, n + 1, 'the sign-in check is asked');
    },
  };
}

test('No answer to the sign-in check for 15 seconds: the live updates reconnect', async (t) => {
  const app = live(t);
  await app.drop();
  await tick(LIMIT - 1);
  assert.equal(app.streams.length, 1, 'not before 15 seconds');
  await tick(1);
  assert.equal(app.streams.length, 2, 'a new stream');
  assert.equal(app.signedOut(), 0, 'nobody is signed out');
  assert.equal(app.checks[0].signal?.aborted, true, 'the old request is stopped');
});

test('The headers come but the text never does: the same 15 seconds', async (t) => {
  const app = live(t);
  await app.drop();
  app.checks[0].answer(slowText().answer);
  await tick(LIMIT - 1);
  assert.equal(app.streams.length, 1);
  await tick(1);
  assert.equal(app.streams.length, 2);
  assert.equal(app.signedOut(), 0);
});

test('The check runs out of time again and again: each time the live updates reconnect', async (t) => {
  const app = live(t);
  for (let i = 0; i < 3; i++) {
    app.streams.at(-1).onerror();
    await tick(ui.RECONNECT_DELAYS_MS[i]);
    await tick(LIMIT);
    assert.equal(app.streams.length, i + 2);
  }
  assert.equal(app.checks.length, 3);
  assert.equal(app.signedOut(), 0);
});

test('A late "signed out" changes nothing', async (t) => {
  const app = live(t);
  await app.drop();
  await tick(LIMIT);
  assert.equal(app.streams.length, 2, 'a new stream after 15 seconds');
  app.streams[1].onopen();
  app.checks[0].answer(signedOutAnswer());
  await tick(60_000);
  assert.equal(app.signedOut(), 0);
  assert.equal(app.streams.length, 2, 'no third stream');
  assert.equal(app.streams[1].closed, false, 'the new stream stays open');
});

test('A late text that says "signed out" changes nothing', async (t) => {
  const app = live(t);
  const slow = slowText();
  await app.drop();
  app.checks[0].answer(slow.answer);
  await tick(LIMIT);
  assert.equal(app.streams.length, 2, 'a new stream after 15 seconds');
  app.streams[1].onopen();
  slow.finish('{"auth_required":true,"authenticated":false}');
  await tick(60_000);
  assert.equal(app.signedOut(), 0);
  assert.equal(app.streams.length, 2);
  assert.equal(app.streams[1].closed, false);
});

test('The offline line stays while the check gets no answer, then says "Back online"', async (t) => {
  const app = live(t);
  await app.drop();
  await tick(ui.OFFLINE_GRACE_MS);
  assert.deepEqual(app.shown, ['offline']);
  await tick(LIMIT);
  assert.deepEqual(app.shown, ['offline'], 'still offline until the new stream is open');
  assert.equal(app.streams.length, 2);
  app.streams[1].onopen();
  await tick(ui.BACK_ONLINE_MS);
  assert.deepEqual(app.shown, ['offline', 'back', 'online']);
});

test('Leaving the page during a check stops the request and its timer, and starts nothing', async (t) => {
  const app = live(t);
  await app.drop();
  app.leave();
  assert.equal(app.checks[0].signal?.aborted, true, 'the request is stopped');
  assert.equal(timers.size, 0, 'no timer is left');
  app.checks[0].answer(signedOutAnswer());
  await tick(60_000);
  assert.equal(app.streams.length, 1);
  assert.equal(app.signedOut(), 0);
});

test('App.tsx gives the check the signal that ends it when the page is left', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.ok(app.includes('signedIn: (left) => streamSignInCheck(undefined, left),'));
});

test('401, 403 and a clear "not signed in" still sign out, once (guard)', async (t) => {
  for (const answer of [() => json({}, 401), () => json({}, 403), signedOutAnswer]) {
    const app = live(t);
    await app.drop();
    app.checks[0].answer(answer());
    await tick(60_000);
    assert.equal(app.signedOut(), 1);
    assert.equal(app.streams.length, 1, 'no new stream once signed out');
    assert.equal(timers.size, 0);
  }
});

test('A quick answer reconnects at once, as before (guard)', async (t) => {
  for (const reply of [(c) => c.answer(signedInAnswer()), (c) => c.answer(json({}, 502)), (c) => c.fail(new TypeError('Failed to fetch'))]) {
    const app = live(t);
    await app.drop();
    reply(app.checks[0]);
    await settle();
    assert.equal(app.streams.length, 2, 'no wait');
    app.streams[1].onopen();
    await tick(60_000);
    assert.equal(app.streams.length, 2);
    assert.equal(app.signedOut(), 0);
    assert.equal(timers.size, 0, 'the 15-second timer is gone');
    assert.deepEqual(app.shown, [], 'inside the grace: nothing shows');
    app.leave();
  }
});
