// A proxy that collects the stream passes on full buffers only: a longer reply opens it halfway and the rest stays
// behind. So an open stream isn't proof, an `alive` that comes on time is, and silence after one means held back.
// Every timer and the clock are held here and move only with `tick()`, so nothing waits.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test, { after } from 'node:test';
import { loadBundled } from './bundle.mjs';

const ui = await loadBundled(`
  export { keepStreamOpen, watchConnection, OPEN_LIMIT_MS, OFFLINE_GRACE_MS, CHECK_MS, QUIET_MS } from './src/connection';
`);
const LINE = ui.OPEN_LIMIT_MS + ui.OFFLINE_GRACE_MS;
const QUIET = ui.QUIET_MS ?? 40_000;
const SIGN = 15_000;
const g = globalThis;
const { setTimeout: set, clearTimeout: clear } = g;
let now = 0;
let slept = 0;
let timers = new Map();
g.setTimeout = (fn, ms = 0) => {
  const id = {};
  timers.set(id, { fn, at: now + ms });
  return id;
};
g.clearTimeout = (id) => (timers.delete(id) ? undefined : clear(id));
after(() => Object.assign(g, { setTimeout: set, clearTimeout: clear }));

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

/** The open space's stream as App.tsx opens it; `plain`: as the other spaces' stream and the browser window do;
 * `blind`: without saying whether a reply runs. */
function live(t, { plain = false, blind = false } = {}) {
  now = 0;
  slept = 0;
  timers = new Map();
  const app = { streams: [], shown: [], opened: 0, errors: 0, checks: 0, reads: 0, busy: false, says: 'in' };
  const link = ui.watchConnection((s) => app.shown.push(s));
  const kept = ui.keepStreamOpen({
    open: () => {
      const heard = {};
      const s = { onopen: null, onerror: null, closed: false, close() { this.closed = true; } };
      s.addEventListener = (type, fn) => (heard[type] = fn);
      s.hear = (type) => heard[type]?.({});
      app.streams.push(s);
      return s;
    },
    onOpen: () => {
      app.opened++;
      link.open();
    },
    onError: () => {
      app.errors++;
      link.error();
    },
    clock: () => now + slept,
    signedIn: async () => {
      app.checks++;
      return app.says;
    },
    ...(plain ? {} : {
      held: () => link.waiting?.() ?? false,
      ...(blind ? {} : { busy: () => app.busy }),
      onReach: (answered) => {
        link.reach(answered);
        if (answered) app.reads++;
      },
    }),
  });
  app.last = () => app.streams.at(-1);
  app.leave = () => {
    kept.dispose();
    link.dispose();
  };
  t.after(app.leave);
  return app;
}
async function waiting(t) {
  const app = live(t);
  await tick(LINE);
  assert.deepEqual(app.shown, ['waiting']);
  return app;
}
/** A stream that opened at once and has sent its first sign of life. */
async function healthy(t) {
  const app = live(t);
  await tick(100);
  app.last().onopen();
  await tick(SIGN);
  app.last().hear('alive');
  return app;
}

test('After the line, a stream that opens halfway through a reply is not live: the reads go on and the line stays', async (t) => {
  const app = await waiting(t);
  app.last().onopen();
  for (let i = 0; i < 30; i++) app.last().hear('message');
  const from = app.reads;
  await tick(60_000);
  assert.ok(app.reads - from >= 11, `${app.reads - from} reads in a minute`);
  assert.deepEqual(app.shown, ['waiting']);
  assert.equal(app.last().closed, false, 'the open stream is kept');
});

test('After the line, the first sign of life that comes on time ends the reads and the line', async (t) => {
  const app = await waiting(t);
  app.last().onopen();
  await tick(SIGN);
  const from = app.reads;
  assert.equal(app.opened, 0);
  app.last().hear('alive');
  assert.equal(app.opened, 1);
  assert.deepEqual(app.shown, ['waiting', 'online']);
  for (let i = 0; i < 40; i++) {
    await tick(SIGN);
    app.last().hear('alive');
  }
  assert.equal(app.reads, from);
  assert.equal(app.errors, 1, 'only the first stream, which never opened');
});

test('A sign of life that waited in the buffer comes right behind the reply and proves nothing', async (t) => {
  const app = await waiting(t);
  await tick(20_000);
  app.last().onopen();
  app.last().hear('alive');
  app.last().hear('message');
  await tick(3000);
  app.last().hear('message');
  app.last().hear('alive');
  const from = app.reads;
  await tick(20_000);
  assert.ok(app.reads - from >= 3, `${app.reads - from} reads in 20 seconds`);
  assert.deepEqual(app.shown, ['waiting']);
});

test('A long reply before the line has shown: a stream that was slow to open is not live either', async (t) => {
  const app = live(t);
  await tick(12_000);
  app.last().onopen();
  app.last().hear('message');
  const from = app.reads;
  await tick(30_000);
  assert.ok(app.reads - from >= 5, `${app.reads - from} reads in 30 seconds`);
  assert.equal(app.opened, 0);
});

test('A long reply right after the page opened: once nothing more comes the chat is read, the stream stays', async (t) => {
  const app = live(t);
  await tick(2000);
  app.last().onopen();
  app.last().hear('message');
  await tick(QUIET + ui.CHECK_MS);
  assert.equal(app.reads, 1);
  await tick(60_000);
  assert.ok(app.reads >= 12, `${app.reads} reads`);
  assert.equal(app.errors, 0);
  assert.equal(app.streams.length, 1);
});

test('A live stream that falls silent is opened again after 40 seconds, not before', async (t) => {
  const app = await healthy(t);
  await tick(QUIET - 1);
  assert.equal(app.errors, 0);
  await tick(1);
  assert.equal(app.errors, 1);
  assert.equal(app.streams[0].closed, true);
  await tick(1000);
  assert.equal(app.streams.length, 2);
  assert.equal(app.reads, 1, 'and the chat is read with it');
  await tick(ui.OFFLINE_GRACE_MS);
  assert.deepEqual(app.shown, ['waiting']);
});

test('A stream that opens quickly while the line shows is not live either', async (t) => {
  const app = await healthy(t);
  await tick(QUIET + 1000 + 3000);
  assert.deepEqual(app.shown, ['waiting']);
  app.last().onopen();
  app.last().hear('message');
  const from = app.reads;
  await tick(20_000);
  assert.ok(app.reads - from >= 3, `${app.reads - from} reads in 20 seconds`);
  assert.deepEqual(app.shown, ['waiting']);
});

test('More of the reply is no sign of life, however late it comes', async (t) => {
  const app = await waiting(t);
  app.last().onopen();
  await tick(12_000);
  app.last().hear('message');
  assert.equal(app.opened, 0);
  assert.deepEqual(app.shown, ['waiting']);
});

test('An open stream in doubt that fails: kwant is asked at once, so "Offline" is not late', async (t) => {
  const app = await waiting(t);
  app.last().onopen();
  await tick(1000);
  const from = app.checks;
  app.last().onerror();
  assert.equal(app.checks, from + 1);
});

test('A silent stream that opens again at once shows nothing', async (t) => {
  const app = await healthy(t);
  await tick(QUIET + 1000);
  app.last().onopen();
  await tick(SIGN);
  app.last().hear('alive');
  assert.equal(app.streams.length, 2);
  assert.equal(app.opened, 2);
  assert.deepEqual(app.shown, []);
});

test('A laptop that slept: one more sign of life is awaited, and only then silence counts', async (t) => {
  const app = await healthy(t);
  await tick(10_000);
  slept += 3_600_000;
  await tick(QUIET - 10_000);
  assert.equal(app.errors, 0, 'the timer came an hour late');
  await tick(SIGN);
  app.last().hear('alive');
  await tick(QUIET - 1);
  assert.equal(app.errors, 0, 'it was heard, so all is well');
  await tick(1);
  assert.equal(app.errors, 1, 'silence without a sleep counts as always');

  const gone = await healthy(t);
  slept += 3_600_000;
  await tick(2 * QUIET - 1);
  assert.equal(gone.errors, 0);
  await tick(1);
  assert.equal(gone.errors, 1, 'nothing came in the extra round either');
});

test('A hidden tab, its timers run once a minute: a silent stream is still found, a live one left alone', async (t) => {
  const app = await healthy(t);
  slept += 20_000;
  await tick(QUIET);
  assert.equal(app.errors, 0);
  slept += 20_000;
  await tick(QUIET);
  assert.equal(app.errors, 1);
});

test('An older server never sends a sign of life: its quiet stream is never called silent (guard)', async (t) => {
  const app = live(t);
  await tick(100);
  app.last().onopen();
  await tick(3_600_000);
  assert.equal(app.checks, 0, 'with nothing on it, nothing is asked');
  app.last().hear('message');
  await tick(3_600_000);
  assert.equal(app.errors, 0);
  assert.equal(app.streams.length, 1);
  assert.deepEqual(app.shown, []);
});

test('An idle, live stream asks nothing, and a busy one neither (guard)', async (t) => {
  const app = await healthy(t);
  for (let i = 0; i < 240; i++) {
    await tick(SIGN);
    app.last().hear('alive');
  }
  for (let i = 0; i < 600; i++) {
    await tick(1000);
    app.last().hear('message');
  }
  assert.equal(app.checks, 0);
  assert.equal(app.streams.length, 1);
  assert.equal(app.opened, 1);
});

test('The other two streams stay as they were: no checks and no silence (guard)', async (t) => {
  const app = live(t, { plain: true });
  await tick(12_000);
  app.last().onopen();
  assert.equal(app.opened, 1);
  app.last().hear('alive');
  app.last().hear('message');
  await tick(3_600_000);
  assert.equal(app.checks, 0);
  assert.equal(app.streams.length, 1);
  assert.equal(timers.size, 0);
});

test('Leaving the page while an open stream is in doubt, or live, leaves no timer (guard)', async (t) => {
  for (const make of [waiting, healthy]) {
    const app = await make(t);
    app.last().onopen();
    app.last().hear('message');
    await tick(3000);
    app.leave();
    assert.equal(timers.size, 0);
  }
});

const MINUTE = 60_000;
/** How many checks were asked in the next `ms`. */
async function asked(app, ms) {
  const from = app.checks;
  await tick(ms);
  return app.checks - from;
}
/** An older server: the stream opens at once, brings a reply and never sends a sign of life. */
async function older(t, how) {
  const app = live(t, how);
  await tick(100);
  app.last().onopen();
  for (let i = 0; i < 5; i++) app.last().hear('message');
  await tick(QUIET);
  return app;
}

test('An older server: after a few quiet minutes the checks come once a minute, not every 5 seconds', async (t) => {
  const app = await older(t);
  const first = await asked(app, 3 * MINUTE);
  assert.ok(first >= 30, `${first} checks in the first 3 minutes`);
  const later = await asked(app, 57 * MINUTE);
  assert.ok(later >= 45 && later <= 60, `${later} checks in the 57 minutes after`);
  assert.equal(app.errors, 0);
  assert.equal(app.streams.length, 1);
  assert.deepEqual(app.shown, []);
});

test('An older server whose stream was slow to open: the checks slow down as well', async (t) => {
  const app = live(t);
  await tick(12_000);
  app.last().onopen();
  await tick(4 * MINUTE);
  const later = await asked(app, 30 * MINUTE);
  assert.ok(later >= 20 && later <= 31, `${later} checks in 30 minutes`);
});

test('A reply that starts after the checks slowed down brings the quick pace back, for a few minutes after it too', async (t) => {
  const app = await older(t);
  await tick(20 * MINUTE + 12_000);
  app.busy = true;
  assert.ok(await asked(app, ui.CHECK_MS) >= 1, 'asked at the next beat');
  const during = await asked(app, 10 * MINUTE);
  assert.ok(during >= 118, `${during} checks in 10 minutes of a reply`);
  app.busy = false;
  const behind = await asked(app, 2 * MINUTE);
  assert.ok(behind >= 23, `${behind} checks in the 2 minutes after it`);
  await tick(2 * MINUTE);
  const later = await asked(app, 10 * MINUTE);
  assert.ok(later <= 11, `${later} checks in 10 quiet minutes`);
});

test('Held back while a reply runs: the quick pace stays for as long as it runs (guard)', async (t) => {
  const app = await older(t);
  app.busy = true;
  const n = await asked(app, 20 * MINUTE);
  assert.ok(n >= 235, `${n} checks in 20 minutes`);
});

test('While the line shows, the quick pace stays, reply or not (guard)', async (t) => {
  const app = await waiting(t);
  app.last().onopen();
  app.last().hear('message');
  const n = await asked(app, 20 * MINUTE);
  assert.ok(n >= 235, `${n} checks in 20 minutes`);
  assert.deepEqual(app.shown, ['waiting']);
});

test('A stream that sends signs of life, but none on time, keeps the quick pace (guard)', async (t) => {
  const app = live(t);
  await tick(12_000);
  app.last().onopen();
  const from = app.checks;
  for (let i = 0; i < 40; i++) {
    await tick(30_000);
    app.last().hear('message');
    app.last().hear('alive');
  }
  assert.ok(app.checks - from >= 235, `${app.checks - from} checks in 20 minutes`);
  assert.equal(app.streams.length, 1);
});

test('A stream that has not opened yet keeps the quick pace, after a sleep too (guard)', async (t) => {
  const app = live(t);
  await tick(6000);
  slept += 3_600_000;
  assert.ok(await asked(app, 20_000) >= 4);
});

test('A sign of life that comes on time ends the slow checks for good (guard)', async (t) => {
  const app = await older(t);
  await tick(20 * MINUTE);
  app.last().hear('alive');
  assert.equal(app.opened, 2);
  let n = 0;
  for (let i = 0; i < 40; i++) {
    n += await asked(app, SIGN);
    app.last().hear('alive');
  }
  assert.equal(n, 0);
});

test('A slow check without an answer is asked again soon, as ever (guard)', async (t) => {
  const app = await older(t);
  await tick(20 * MINUTE);
  app.says = 'unknown';
  await tick(65_000);
  const n = await asked(app, MINUTE);
  assert.ok(n >= 11, `${n} checks in a minute`);
});

test('A caller that cannot tell whether a reply runs keeps the quick pace (guard)', async (t) => {
  const app = await older(t, { blind: true });
  assert.ok(await asked(app, 10 * MINUTE) >= 115);
});

test('A clock set back does not stop the slow checks (guard)', async (t) => {
  const app = await older(t);
  await tick(40 * MINUTE);
  slept -= 20 * MINUTE;
  assert.ok(await asked(app, 2 * MINUTE) >= 1);
});

test('App.tsx tells the stream whether a reply runs or waits, in any chat', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /busy: \(\) => openChatBusy\(\) \|\| sendingRef\.current > 0 \|\| Object\.keys\(turnsRef\.current\)\.length > 0 \|\| Object\.keys\(liveRef\.current\)\.length > 0/);
});

test('App.tsx tells the stream whether the line shows', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /held: \(\) => link\.waiting\(\)/);
});
