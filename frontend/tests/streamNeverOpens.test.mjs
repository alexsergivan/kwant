// A live stream that neither opens nor fails is given up after 30 seconds and opened again, like one that failed.
// Every timer is held here and moves only with `tick()`, so nothing waits.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { loadBundled } from './bundle.mjs';

const ui = await loadBundled(`
  export { keepStreamOpen, streamSignInCheck, watchConnection, RECONNECT_DELAYS_MS, OFFLINE_GRACE_MS, BACK_ONLINE_MS } from './src/connection';
`);

const LIMIT = 30_000;
const [FIRST, SECOND, THIRD] = ui.RECONNECT_DELAYS_MS;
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

/** The app's stream as App.tsx opens it. No stream opens or fails by itself: that is up to the test. */
function live(t, { authenticated = true } = {}) {
  now = 0;
  timers = new Map();
  const streams = [];
  const shown = [];
  const seen = { opened: 0, failed: 0, out: 0 };
  g.fetch = async () => new Response(JSON.stringify({ auth_required: true, authenticated }));
  const link = ui.watchConnection((s) => shown.push(s));
  const kept = ui.keepStreamOpen({
    open: () => {
      const s = { onopen: null, onerror: null, closed: false, close() { this.closed = true; } };
      streams.push(s);
      return s;
    },
    onOpen: () => {
      seen.opened++;
      link.open();
    },
    onError: () => {
      seen.failed++;
      link.error();
    },
    signedIn: (left) => ui.streamSignInCheck(undefined, left),
    onSignedOut: () => seen.out++,
  });
  const leave = () => {
    kept.dispose();
    link.dispose();
  };
  t.after(leave);
  return { streams, shown, seen, leave };
}

test('The first stream never opens: after 30 seconds it is closed and a new one opens', async (t) => {
  const app = live(t);
  await tick(LIMIT - 1);
  assert.equal(app.streams[0].closed, false, 'not before 30 seconds');
  await tick(1);
  assert.equal(app.streams[0].closed, true);
  assert.equal(app.seen.failed, 1, 'it counts as one error');
  await tick(FIRST);
  assert.equal(app.streams.length, 2, 'a new stream after the usual wait');
  app.streams[1].onopen();
  await tick(60_000);
  assert.deepEqual(app.shown, [], 'back inside the 3 seconds: nothing shows');
  assert.equal(app.streams.length, 2);
});

test('The first streams never open: the offline line shows, and it keeps trying', async (t) => {
  const app = live(t);
  await tick(LIMIT + ui.OFFLINE_GRACE_MS);
  assert.deepEqual(app.shown, ['offline']);
  await tick(5 * 60_000);
  assert.deepEqual(app.shown, ['offline'], 'one line for the whole outage');
  assert.ok(app.streams.length >= 8, `still trying (${app.streams.length} streams)`);
  assert.equal(app.streams.filter((s) => !s.closed).length <= 1, true, 'never two at once');
});

test('Reopening hangs twice, then works: "Back online"', async (t) => {
  const app = live(t);
  app.streams[0].onopen();
  app.streams[0].onerror();
  await tick(FIRST);
  assert.equal(app.streams.length, 2);
  await tick(LIMIT + SECOND);
  assert.equal(app.streams.length, 3);
  await tick(LIMIT + THIRD);
  assert.equal(app.streams.length, 4);
  assert.deepEqual(app.shown, ['offline'], 'offline until a stream is open');
  app.streams[3].onopen();
  await tick(ui.BACK_ONLINE_MS);
  assert.deepEqual(app.shown, ['offline', 'back', 'online']);
});

test('A late open or error of a closed stream changes nothing', async (t) => {
  const app = live(t);
  await tick(LIMIT + FIRST);
  assert.equal(app.streams.length, 2, 'a new stream');
  app.streams[0].onopen();
  app.streams[0].onerror();
  assert.deepEqual(app.seen, { opened: 0, failed: 1, out: 0 });
  await tick(LIMIT - 1);
  assert.equal(app.streams[1].closed, false, 'the new stream keeps its own 30 seconds');
  await tick(1);
  assert.equal(app.streams[1].closed, true, 'and they still end');
});

test('Signed out while the stream never opens: the sign-in screen takes over', async (t) => {
  const app = live(t, { authenticated: false });
  await tick(LIMIT + FIRST);
  assert.equal(app.seen.out, 1);
  await tick(60_000);
  assert.equal(app.streams.length, 1, 'no new stream');
  assert.equal(timers.size, 0);
});

test('A slow stream is left alone: after 14 seconds, with the first keep-alive, or just in time (guard)', async (t) => {
  for (const ms of [14_000, 15_010, LIMIT - 1]) {
    const app = live(t);
    await tick(ms);
    app.streams[0].onopen();
    await tick(60_000);
    assert.equal(app.streams.length, 1);
    assert.equal(app.streams[0].closed, false);
    assert.deepEqual(app.seen, { opened: 1, failed: 0, out: 0 });
    assert.deepEqual(app.shown, []);
    app.leave();
  }
});

test('An open stream that is silent for an hour stays open, also after a reconnect (guard)', async (t) => {
  const app = live(t);
  app.streams[0].onopen();
  assert.equal(timers.size, 0, 'no timer once it is open');
  await tick(3_600_000);
  assert.equal(app.streams[0].closed, false);
  app.streams[0].onerror();
  await tick(FIRST);
  app.streams[1].onopen();
  await tick(3_600_000);
  assert.equal(app.streams.length, 2);
  assert.equal(app.streams[1].closed, false);
});

test('A stream that fails while opening is retried once, not again after 30 seconds (guard)', async (t) => {
  const app = live(t);
  app.streams[0].onerror();
  assert.equal(timers.size, 2, 'only the retry and the offline line wait, not the 30 seconds');
  await tick(FIRST);
  app.streams[1].onopen();
  await tick(60_000);
  assert.equal(app.streams.length, 2);
  assert.equal(app.seen.failed, 1);
});

test('Leaving the page while a stream is opening leaves no timer and starts nothing (guard)', async (t) => {
  const app = live(t);
  await tick(10_000);
  app.leave();
  assert.equal(app.streams[0].closed, true);
  assert.equal(timers.size, 0, 'no timer is left');
  await tick(60_000);
  assert.equal(app.streams.length, 1);
  assert.equal(app.seen.failed, 0);
});
