// The start screen's sign-in check ends after 15 seconds and says so, and the next check can start. The 15-second timer is
// held here: it only runs out when a test calls `runOut()`, so nothing waits.
import assert from 'node:assert/strict';
import test, { after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
after(() => dom.window.close());

const NO_ANSWER = 'kwant isn’t answering. Check that it’s running and that this device can reach it.';
const OFFLINE = 'You’re offline. kwant opens once this device is connected again.';
const ADDRESS = "This page's address isn't allowed to use the API (403). Open kwant at its own address.";

// The 15-second timers that are running, and the wait between two questions about a device code. Every other timer is
// the real one.
const limits = new Map();
const POLL_SECONDS = 7;
let nextPoll = null;
const { setTimeout: set, clearTimeout: clear } = g;
g.setTimeout = (cb, ms, ...rest) => {
  if (ms === POLL_SECONDS * 1000) {
    nextPoll = cb;
    return {};
  }
  if (ms !== 15_000) return set(cb, ms, ...rest);
  const id = {};
  limits.set(id, cb);
  return id;
};
g.clearTimeout = (id) => (limits.delete(id) ? undefined : clear(id));
after(() => Object.assign(g, { setTimeout: set, clearTimeout: clear }));

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const open = () => json({ auth_required: false, authenticated: true });
const locked = () => json({ auth_required: true, authenticated: false });
/** The headers come, the text never ends. */
const headersOnly = () => new Response(new ReadableStream({ start: (c) => c.enqueue(new TextEncoder().encode('{"auth_required":')) }));

// Every sign-in check waits here until the test answers it.
let checks = [];
// What the server says to a pasted or opened token or link, and whether the device code was approved.
let session = () => new Response(null, { status: 204 });
let approved = false;
const DEVICE = { device_code: 'secret', user_code: 'WXYZ-2345', expires_in: 600, interval: POLL_SECONDS };
g.fetch = g.window.fetch = (url, init) => {
  if (url === '/api/auth/session' && init.method === 'POST') return Promise.resolve().then(session);
  if (url === '/api/auth/device') return Promise.resolve(json(DEVICE));
  if (url === '/api/auth/device/poll') return Promise.resolve(json({ status: approved ? 'approved' : 'pending' }));
  if (String(url) !== '/api/auth/status') return Promise.resolve(json({}));
  return new Promise((answer, fail) => checks.push({ answer, fail, signal: init?.signal }));
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { AuthGate, useAuth } from './src/components/AuthGate';
`);

const text = () => document.body.textContent;
const settle = () => new Promise((r) => set(r, 10));
async function until(what, get) {
  for (const end = Date.now() + 5000; ; await settle()) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`still missing: ${what}. On screen: ${text().slice(0, 200)}`);
  }
}
const alert = () => document.querySelector('[role="alert"] p')?.textContent ?? null;
const says = (sentence) => until(`"${sentence}"`, () => alert() === sentence);
const appOpen = () => text().includes('The app');
const tryAgain = () => m.flushSync(() => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Try again').click());
const event = (name) => m.flushSync(() => dom.window.dispatchEvent(new dom.window.Event(name)));
const asked = (n) => until(`check ${n}`, () => checks.length === n);
/** 15 seconds pass. */
function runOut() {
  assert.equal(limits.size, 1, 'one check runs, with a 15-second limit');
  const [[id, cb]] = limits;
  limits.delete(id);
  m.flushSync(cb);
}

/** The start screen, with its first check asked. */
async function start(t, { online = true, strict = false, app = 'The app' } = {}) {
  checks = [];
  limits.clear();
  nextPoll = null;
  approved = false;
  session = () => new Response(null, { status: 204 });
  Object.defineProperty(dom.window.navigator, 'onLine', { value: online, configurable: true });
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
  const gate = m.React.createElement(m.AuthGate, null, app);
  m.flushSync(() => root.render(strict ? m.React.createElement(m.React.StrictMode, null, gate) : gate));
  assert.match(text(), /Connecting…/);
  await asked(1);
  return leave;
}

test('No answer for 15 seconds: the start screen says so', async (t) => {
  await start(t);
  runOut();
  await says(NO_ANSWER);
  assert.doesNotMatch(text(), /Connecting|by itself/);
});

test('The headers come but the text never does: the same limit', async (t) => {
  await start(t);
  checks[0].answer(headersOnly());
  await settle();
  assert.match(text(), /Connecting…/);
  runOut();
  await says(NO_ANSWER);
});

const FAILURES = [
  ['a 500', (c) => c.answer(json({ error: 'boom' }, 500))],
  ['a proxy’s 502 page', (c) => c.answer(new Response('<h1>502 Bad Gateway</h1>', { status: 502 }))],
  ['an answer that isn’t JSON', (c) => c.answer(new Response('<!doctype html><p>Hello</p>'))],
  ['an unknown browser error', (c) => c.fail(new TypeError('NetworkError when attempting to fetch resource.'))],
  ['no connection', (c) => c.fail(new TypeError('Failed to fetch'))],
];
for (const [what, how] of FAILURES) {
  test(`After ${what}: our sentence, never the raw one`, async (t) => {
    await start(t);
    how(checks[0]);
    await says(NO_ANSWER);
    assert.equal(limits.size, 0, 'the limit stops with the check');
  });
}

test('A 403 keeps its sentence about the page’s address', async (t) => {
  await start(t);
  checks[0].answer(json({}, 403));
  await says(ADDRESS);
});

for (const [how, end] of [
  ['the request fails', () => checks[0].fail(new TypeError('Failed to fetch'))],
  ['the time runs out', () => runOut()],
]) {
  test(`The device is offline and ${how}: says so, for any device`, async (t) => {
    await start(t, { online: false });
    end();
    await says(OFFLINE);
  });
}

test('Try again works after a check ran out of time', async (t) => {
  await start(t);
  runOut();
  await says(NO_ANSWER);
  tryAgain();
  assert.match(text(), /Connecting…/);
  await asked(2);
  checks[1].answer(open());
  await until('the app', appOpen);
});

test('Try again can run out of time too', async (t) => {
  await start(t);
  runOut();
  await says(NO_ANSWER);
  tryAgain();
  await asked(2);
  runOut();
  await says(NO_ANSWER);
});

test('The device coming back online works after a check ran out of time', async (t) => {
  await start(t);
  runOut();
  await says(NO_ANSWER);
  event('online');
  await asked(2);
  checks[1].answer(open());
  await until('the app', appOpen);
});

test('A late answer to the old check changes nothing', async (t) => {
  await start(t);
  runOut();
  await says(NO_ANSWER);
  assert.ok(checks[0].signal.aborted, 'the request is stopped');
  checks[0].answer(open());
  await settle();
  assert.equal(alert(), NO_ANSWER);
  tryAgain();
  await asked(2);
  checks[1].answer(locked());
  await until('the sign-in form', () => /Sign in/.test(text()) && !/Connecting/.test(text()));
  assert.ok(!appOpen());
});

test('A quick answer opens the app as before (guard)', async (t) => {
  await start(t);
  checks[0].answer(open());
  await until('the app', appOpen);
  assert.equal(limits.size, 0, 'no limit is left running');
});

test('An open app stays open when a later check runs out of time, and the next check can start', async (t) => {
  await start(t);
  checks[0].answer(open());
  await until('the app', appOpen);
  event('online');
  await asked(2);
  runOut();
  await settle();
  assert.ok(appOpen());
  event('kwnt:unauthorized');
  await asked(3);
  checks[2].answer(locked());
  await until('the session ended line', () => /Your session ended/.test(text()));
});

/** The app, open after its first check. */
async function openApp(t, options) {
  await start(t, options);
  checks[0].answer(open());
  await until('the app', appOpen);
}
const SESSION_ENDED = 'Your session ended. Sign in again to continue.';
const sessionEnded = () => until('the session ended line', () => !appOpen() && document.querySelector('form [role="status"]')?.textContent === SESSION_ENDED);

for (const [what, how] of [
  ...FAILURES,
  ['the 403', (c) => c.answer(json({}, 403))],
  ['a 429', (c) => c.answer(json({}, 429))],
]) {
  test(`An open app stays open after ${what}, and the next check can start`, async (t) => {
    await openApp(t);
    event('online');
    await asked(2);
    how(checks[1]);
    await settle();
    assert.ok(appOpen(), `the app is still open, not: ${text().slice(0, 200)}`);
    assert.equal(alert(), null);
    assert.equal(limits.size, 0, 'the limit stops with the check');
    event('online');
    await asked(3);
  });
}

for (const [what, how] of FAILURES) {
  test(`An open app is told "signed out" and the check gets ${what}: it stays open until the next one answers`, async (t) => {
    await openApp(t);
    event('kwnt:unauthorized');
    await asked(2);
    how(checks[1]);
    await settle();
    assert.ok(appOpen(), `the app is still open, not: ${text().slice(0, 200)}`);
    event('kwnt:unauthorized');
    await asked(3);
    checks[2].answer(locked());
    await sessionEnded();
  });
}

test('An open app closes when it is told "signed out" and the check is refused with a 403 (guard)', async (t) => {
  await openApp(t);
  event('kwnt:unauthorized');
  await asked(2);
  checks[1].answer(json({}, 403));
  await says(ADDRESS);
  assert.ok(!appOpen());
});

test('An open app closes on a clear "signed out" (guard)', async (t) => {
  await openApp(t);
  event('kwnt:unauthorized');
  await asked(2);
  checks[1].answer(locked());
  await sessionEnded();
});

test('Text typed in the open app is still there after a failed check', async (t) => {
  await openApp(t, { app: ['The app', m.React.createElement('textarea', { key: 'box' })] });
  const box = document.querySelector('textarea');
  box.value = 'Half a message';
  event('online');
  await asked(2);
  checks[1].fail(new TypeError('Failed to fetch'));
  await settle();
  assert.ok(document.querySelector('textarea') === box, 'the same box is still on the page');
  assert.equal(box.value, 'Half a message');
});

test('Sign out still closes the app (guard)', async (t) => {
  const App = () => m.React.createElement('button', { onClick: m.useAuth().signOut }, 'The app');
  await openApp(t, { app: m.React.createElement(App) });
  m.flushSync(() => document.querySelector('button').click());
  await until('the signed out line', () => !appOpen() && document.querySelector('form [role="status"]')?.textContent === 'Signed out.');
});

test('React’s second effect run in development still asks once, with the limit', async (t) => {
  await start(t, { strict: true });
  await settle();
  assert.equal(checks.length, 1);
  runOut();
  await says(NO_ANSWER);
});

test('Leaving the page stops the check and its timer', async (t) => {
  const leave = await start(t);
  leave();
  assert.ok(checks[0].signal.aborted);
  assert.equal(limits.size, 0);
});

test('A 404 for the first check says so (guard)', async (t) => {
  await start(t);
  checks[0].answer(json({}, 404));
  await says('The server answered 404.');
});

const PASTED = 'pasted-by-hand';
const box = () => document.querySelector('#kwnt-token');
const button = (name) => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const notice = () => document.querySelector('form p[role="status"]')?.textContent ?? null;
const paste = (value) =>
  m.flushSync(() => {
    Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(box(), value);
    box().dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  });
/** The sign-in form, after the first check said "not signed in". */
async function openForm(t, status = {}) {
  await start(t);
  checks[0].answer(json({ auth_required: true, authenticated: false, ...status }));
  await until('the sign-in form', box);
}
/** Presses Continue with a value the server takes. */
async function signIn() {
  paste(PASTED);
  m.flushSync(() => button('Continue').click());
  await until('the emptied box', () => box()?.value !== PASTED);
}
/** A sign-in link opened in this tab: only the part after # changes. */
function openLink() {
  dom.window.history.replaceState(null, '', '/#kwnt_token=kl1.abc');
  event('hashchange');
}

const CHECK_FAILS = [
  ['fails at once', () => checks.at(-1).fail(new TypeError('Failed to fetch'))],
  ['runs out of time', () => runOut()],
  ['gets a 403', () => checks.at(-1).answer(json({}, 403))],
];

for (const [what, end] of CHECK_FAILS) {
  test(`The sign-in form keeps its text and its open fold when a check ${what}, and the next check can start`, async (t) => {
    await openForm(t);
    const input = box();
    const fold = input.closest('details');
    fold.open = true;
    await settle();
    paste(PASTED);
    event('online');
    await asked(2);
    end();
    await settle();
    assert.ok(box() === input, `the same box is still on the page, not: ${text().slice(0, 200)}`);
    assert.equal(input.value, PASTED);
    assert.ok(fold.open, 'the fold is still open');
    assert.equal(alert(), null);
    event('online');
    await asked(3);
    checks[2].answer(open());
    await until('the app', appOpen);
  });

  test(`A waiting device code goes on when a check ${what}, and its approval opens the app`, async (t) => {
    await openForm(t, { device_login: true });
    m.flushSync(() => button('Sign in from another device').click());
    await until('the code', () => text().includes(DEVICE.user_code) && nextPoll);
    event('online');
    await asked(2);
    end();
    await settle();
    assert.ok(text().includes(DEVICE.user_code), `the code is still there, not: ${text().slice(0, 200)}`);
    approved = true;
    nextPoll();
    await asked(3);
    checks[2].answer(open());
    await until('the app', appOpen);
  });

  test(`Signed in with Continue and the check after it ${what}: the start screen with Try again, not the form (guard)`, async (t) => {
    await openForm(t);
    await signIn();
    await asked(2);
    end();
    await until('Try again', () => button('Try again'));
    assert.ok(alert());
    assert.equal(box(), null);
    tryAgain();
    await asked(3);
    checks[2].answer(open());
    await until('the app', appOpen);
  });

  test(`Signed in with Continue while an older check runs, and that one ${what}: the start screen with Try again (guard)`, async (t) => {
    await openForm(t);
    event('online');
    await asked(2);
    await signIn();
    await settle();
    assert.equal(checks.length, 2, 'the older check is still the only one');
    end();
    await until('Try again', () => button('Try again'));
    assert.equal(box(), null);
  });
}

test('A device code was approved and the check after it fails: the start screen with Try again (guard)', async (t) => {
  await openForm(t, { device_login: true });
  m.flushSync(() => button('Sign in from another device').click());
  await until('the code', () => nextPoll);
  approved = true;
  nextPoll();
  await asked(2);
  checks[1].fail(new TypeError('Failed to fetch'));
  await says(NO_ANSWER);
  assert.equal(box(), null);
});

test('A sign-in link worked in a tab with the form and the check after it fails: the start screen with Try again (guard)', async (t) => {
  await openForm(t);
  openLink();
  await asked(2);
  checks[1].fail(new TypeError('Failed to fetch'));
  await says(NO_ANSWER);
  assert.equal(box(), null);
});

const SPENT = /already used or has expired/;
test('A sign-in link was refused in a tab with the form and the check after it fails: the form stays and says so', async (t) => {
  await openForm(t);
  paste(PASTED);
  session = () => json({ reason: 'link_used_or_expired' }, 401);
  openLink();
  await asked(2);
  checks[1].fail(new TypeError('Failed to fetch'));
  await settle();
  assert.match(notice() ?? '', SPENT);
  assert.equal(box()?.value, PASTED);
});

test('A sign-in link was refused while an older check runs: the form says so', async (t) => {
  await openForm(t);
  event('online');
  await asked(2);
  session = () => json({ reason: 'link_used_or_expired' }, 401);
  openLink();
  await until('the refused link', () => SPENT.test(notice() ?? ''));
  checks[1].fail(new TypeError('Failed to fetch'));
  await settle();
  assert.match(notice() ?? '', SPENT);
});

test('A sign-in link and the check after it get no connection: the form says so in our words', async (t) => {
  await openForm(t);
  session = () => Promise.reject(new TypeError('NetworkError when attempting to fetch resource.'));
  openLink();
  await asked(2);
  checks[1].fail(new TypeError('NetworkError when attempting to fetch resource.'));
  await settle();
  assert.equal(notice(), 'Could not reach the server.');
});

test('Signed in, but the next check still says "not signed in": after that the form stays again', async (t) => {
  await openForm(t);
  await signIn();
  await asked(2);
  checks[1].answer(locked());
  await settle();
  paste('second try');
  event('online');
  await asked(3);
  checks[2].fail(new TypeError('Failed to fetch'));
  await settle();
  assert.equal(box()?.value, 'second try');
});

test('A sign-in link worked in the open app, its check failed, then the person signed out: the form stays after a failed check', async (t) => {
  const App = () => m.React.createElement('button', { onClick: m.useAuth().signOut }, 'The app');
  await openApp(t, { app: m.React.createElement(App) });
  openLink();
  await asked(2);
  checks[1].fail(new TypeError('Failed to fetch'));
  await settle();
  m.flushSync(() => button('The app').click());
  await until('the sign-in form', box);
  event('online');
  await asked(3);
  checks[2].fail(new TypeError('Failed to fetch'));
  await settle();
  assert.equal(notice(), 'Signed out.');
});
