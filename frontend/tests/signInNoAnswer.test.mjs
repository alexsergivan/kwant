// A sign-in link or Continue that kwant doesn't answer: after 15 seconds the page says so, the request goes on, and a
// late answer still counts. The 15-second timers are held here: they only run out when a test calls `pass15()`.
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

// Mira's sentences, letter for letter.
const LINK = 'kwant hasn’t answered this sign-in link yet. It may be used up, because each link works once. Make a new one, or sign in another way.';
const TOKEN = 'kwant hasn’t answered yet. Press Continue to send the access token again.';
const TOKEN_LINK = 'kwant hasn’t answered this sign-in link yet. Open it again, or sign in another way.';
const SPENT = 'This sign-in link was already used or has expired. Each link works once, for 15 minutes. Sign in another way below.';
const NO_ANSWER = 'kwant isn’t answering. Check that it’s running and that this device can reach it.';
const NO_CONNECTION = 'Could not reach the server.';

const limits = new Map();
const { setTimeout: set, clearTimeout: clear } = g;
g.setTimeout = (cb, ms, ...rest) => {
  if (ms !== 15_000) return set(cb, ms, ...rest);
  const id = {};
  limits.set(id, cb);
  return id;
};
g.clearTimeout = (id) => (limits.delete(id) ? undefined : clear(id));
after(() => Object.assign(g, { setTimeout: set, clearTimeout: clear }));

const json = (body, status = 200) => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
const YES = () => new Response(null, { status: 204 });
const USED = () => json({ reason: 'link_used_or_expired' }, 401);
const WRONG = () => json({ reason: 'wrong_token' }, 401);
const signedIn = () => json({ auth_required: true, authenticated: true });
const signedOut = () => json({ auth_required: true, authenticated: false, device_login: true });

// Every sign-in check, and every link or token sent, waits here until the test answers it.
let checks = [];
let sent = [];
let device = () => json({});
const held = (list, more) => new Promise((answer, fail) => list.push({ answer, fail, ...more }));
g.fetch = g.window.fetch = (url, init) => {
  if (url === '/api/auth/session' && init.method === 'POST') return held(sent, { token: JSON.parse(init.body).token, signal: init.signal });
  if (url === '/api/auth/status') return held(checks);
  if (url === '/api/auth/device') return Promise.resolve().then(() => device());
  return Promise.resolve(json({}));
};

const text = () => document.body.textContent;
const settle = () => new Promise((r) => set(r, 10));
async function until(what, get) {
  for (const end = Date.now() + 5000; ; await settle()) {
    const got = get();
    if (got) return got;
    if (Date.now() > end) assert.fail(`still missing: ${what}. On screen: ${text().slice(0, 300)}`);
  }
}
const box = () => document.querySelector('#kwnt-token');
const button = (name) => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const click = (name) => m.flushSync(() => button(name).click());
const top = () => document.querySelector('form > p[role="status"]');
const under = () => document.querySelector('#kwnt-token-error');
// Never an element in assert.equal: printing one on a failure ends the whole file.
const said = (p) => p?.textContent ?? null;
const event = (name) => m.flushSync(() => dom.window.dispatchEvent(new dom.window.Event(name)));
const appOpen = () => until('the app', () => text().includes('The app'));
const form = () => until('the sign-in form', box);
const asked = (n) => until(`check ${n}`, () => checks.length === n);
const amber = (p) => p.classList.contains('text-warn') && !p.classList.contains('text-bad');
const red = (p) => p.classList.contains('text-bad') && !p.classList.contains('text-warn');
/** 15 seconds pass for everything that is waiting now. */
async function pass15() {
  const due = [...limits.values()];
  assert.ok(due.length, 'something waits with a 15-second limit');
  limits.clear();
  m.flushSync(() => due.forEach((cb) => cb()));
  await settle();
}
const paste = (value) =>
  m.flushSync(() => {
    Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set.call(box(), value);
    box().dispatchEvent(new dom.window.Event('input', { bubbles: true }));
  });
/** Pastes and presses Continue. */
async function send(value) {
  const n = sent.length;
  paste(value);
  click('Continue');
  await until('the request', () => sent.length === n + 1);
}
const hash = (token) => dom.window.history.replaceState(null, '', token ? `/#kwnt_token=${token}` : '/');

// A fresh copy of the app for each test: a page remembers its opened link for as long as it lives.
let m;
let copies = 0;
/** The page as it loads, with `link` in its address. */
async function load(t, { link = null, strict = false, app = 'The app' } = {}) {
  m = await loadBundled(`
    export { default as React } from 'react';
    export { createRoot } from 'react-dom/client';
    export { flushSync } from 'react-dom';
    export { AuthGate } from './src/components/AuthGate';
    export const copy = ${++copies};
  `, { dev: strict });
  [checks, sent] = [[], []];
  limits.clear();
  device = () => json({});
  hash(link);
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  t.after(() => {
    m.flushSync(() => root.unmount());
    host.remove();
  });
  const gate = m.React.createElement(m.AuthGate, null, typeof app === 'function' ? m.React.createElement(app) : app);
  m.flushSync(() => root.render(strict ? m.React.createElement(m.React.StrictMode, null, gate) : gate));
  assert.match(text(), /Connecting…/);
  if (link) await until('the link’s request', () => sent.length === 1);
  else await asked(1);
}
/** The sign-in form, opened without a link. */
async function loadForm(t) {
  await load(t);
  checks[0].answer(signedOut());
  await form();
}
/** The sign-in form with the sentence for a link that has no answer. */
async function lateLink(t, link = 'kl1.abc') {
  await load(t, { link });
  await pass15();
  await asked(1);
  checks[0].answer(signedOut());
  await form();
}

// ---- an opened link

for (const [what, link, sentence] of [
  ['one-time link', 'kl1.abc', LINK],
  ['link with the access token', 'the-token', TOKEN_LINK],
]) {
  test(`A ${what} without an answer for 15 seconds, not signed in: the form says so in amber, and the link was sent once`, async (t) => {
    await load(t, { link });
    assert.equal(checks.length, 0, 'before the 15 seconds nothing else is asked');
    await pass15();
    assert.match(text(), /Connecting…/);
    await asked(1);
    checks[0].answer(signedOut());
    await form();
    assert.equal(top()?.textContent, sentence);
    assert.ok(amber(top()));
    assert.deepEqual(sent.map((s) => s.token), [link]);
    assert.ok(!sent[0].signal?.aborted, 'the request goes on');
  });
}

test('A link without an answer, but this browser is signed in: the app opens, and a late no changes nothing', async (t) => {
  await load(t, { link: 'kl1.abc' });
  await pass15();
  await asked(1);
  checks[0].answer(signedIn());
  await appOpen();
  sent[0].answer(USED());
  await settle();
  assert.ok(text().includes('The app'));
  assert.equal(sent.length, 1);
});

test('Neither the link nor the check answers: the start screen, then Try again opens the form with the sentence', async (t) => {
  await load(t, { link: 'kl1.abc' });
  await pass15();
  await asked(1);
  await pass15();
  await until('the start screen', () => text().includes(NO_ANSWER));
  click('Try again');
  await asked(2);
  checks[1].answer(signedOut());
  await form();
  assert.equal(top()?.textContent, LINK);
  assert.equal(sent.length, 1);
});

test('The link is refused while the start screen shows: Try again opens the form with that sentence', async (t) => {
  await load(t, { link: 'kl1.abc' });
  await pass15();
  await asked(1);
  await pass15();
  await until('the start screen', () => text().includes(NO_ANSWER));
  sent[0].answer(USED());
  await settle();
  assert.ok(text().includes(NO_ANSWER), 'the start screen stays');
  click('Try again');
  await asked(2);
  checks[1].answer(signedOut());
  await form();
  assert.equal(top()?.textContent, SPENT);
});

test('A late yes to a link opens the app from the form', async (t) => {
  await lateLink(t);
  sent[0].answer(YES());
  await asked(2);
  checks[1].answer(signedIn());
  await appOpen();
  await settle();
  assert.equal(checks.length, 2);
  assert.equal(sent.length, 1);
});

test('A late yes to a link opens the app from the start screen', async (t) => {
  await load(t, { link: 'kl1.abc' });
  await pass15();
  await asked(1);
  await pass15();
  await until('the start screen', () => text().includes(NO_ANSWER));
  sent[0].answer(YES());
  await asked(2);
  checks[1].answer(signedIn());
  await appOpen();
});

test('A late yes while the 15-second check still runs: one more check, and the app opens once', async (t) => {
  let mounts = 0;
  const app = () => {
    m.React.useEffect(() => void mounts++, []);
    return 'The app';
  };
  await load(t, { link: 'kl1.abc', app });
  await pass15();
  await asked(1);
  sent[0].answer(YES());
  await settle();
  assert.equal(checks.length, 1, 'the running check is still the only one');
  checks[0].answer(signedOut());
  await asked(2);
  checks[1].answer(signedIn());
  await appOpen();
  await settle();
  assert.equal(checks.length, 2);
  assert.equal(mounts, 1);
});

test('A late "used or expired" replaces the sentence, in red', async (t) => {
  await lateLink(t);
  sent[0].answer(USED());
  await until('the refusal', () => top()?.textContent === SPENT);
  assert.ok(red(top()));
});

for (const [what, end] of [
  ['a lost connection', () => sent[0].fail(new TypeError('Load failed'))],
  ['a 502', () => sent[0].answer(new Response('Bad Gateway', { status: 502 }))],
]) {
  test(`After the 15 seconds, ${what} leaves the sentence: still nobody knows`, async (t) => {
    await lateLink(t);
    end();
    await settle();
    assert.equal(top()?.textContent, LINK);
  });
}

test('Continue takes the link’s sentence away; a late no to the link then says nothing', async (t) => {
  await lateLink(t);
  await send('the-token');
  assert.equal(said(top()), null);
  sent[0].answer(USED());
  await settle();
  assert.equal(said(top()), null);
  assert.equal(said(under()), null);
});

test('A link without an answer, then Continue without an answer: one sentence on the screen', async (t) => {
  await lateLink(t);
  await send('kl1.other');
  await pass15();
  assert.equal(said(top()), null);
  assert.equal(under()?.textContent, LINK);
});

test('Continue without an answer, then a link without an answer: still one sentence, and changing the text leaves the link’s', async (t) => {
  await loadForm(t);
  await send('kl1.other');
  await pass15();
  hash('kl1.abc');
  event('hashchange');
  await until('the link’s request', () => sent.length === 2);
  await pass15();
  assert.equal(said(under()), LINK);
  assert.equal(said(top()), null);
  paste('kl1.oth');
  assert.equal(said(under()), null);
  assert.equal(said(top()), LINK);
});

test('A link opened in a tab with the form: its sentence comes on top after 15 seconds, the text stays', async (t) => {
  await loadForm(t);
  paste('half a tok');
  hash('kl1.abc');
  event('hashchange');
  await until('the link’s request', () => sent.length === 1);
  await pass15();
  await asked(2);
  assert.equal(top()?.textContent, LINK);
  checks[1].fail(new TypeError('Load failed'));
  await settle();
  assert.equal(top()?.textContent, LINK);
  assert.equal(box().value, 'half a tok');
});

test('React’s second effect run in development sends the link once and asks one check after 15 seconds', async (t) => {
  await load(t, { link: 'kl1.abc', strict: true });
  await settle();
  assert.equal(sent.length, 1);
  assert.equal(limits.size, 1);
  await pass15();
  await settle();
  assert.equal(checks.length, 1);
  checks[0].answer(signedOut());
  await form();
  assert.equal(top()?.textContent, LINK);
  assert.equal(sent.length, 1);
});

test('A link answered within 15 seconds: a yes opens the app, no limit is left (guard)', async (t) => {
  await load(t, { link: 'kl1.abc' });
  sent[0].answer(YES());
  await asked(1);
  assert.equal(limits.size, 1, 'only the check’s own limit');
  checks[0].answer(signedIn());
  await appOpen();
  assert.equal(limits.size, 0);
});

test('A link refused within 15 seconds: the form says so in red (guard)', async (t) => {
  await load(t, { link: 'kl1.abc' });
  sent[0].answer(USED());
  await asked(1);
  checks[0].answer(signedOut());
  await form();
  assert.equal(top()?.textContent, SPENT);
  assert.ok(red(top()));
});

// ---- Continue

for (const [what, value, sentence] of [
  ['a one-time link', 'kl1.abc', LINK],
  ['the access token', 'the-token', TOKEN],
]) {
  test(`Continue with ${what} and no answer for 15 seconds: amber under the box, the text stays, Continue works again`, async (t) => {
    await loadForm(t);
    await send(value);
    assert.ok(button('Continue').disabled);
    assert.equal(said(under()), null);
    await pass15();
    assert.equal(under()?.textContent, sentence);
    assert.ok(amber(under()));
    assert.equal(under().getAttribute('role'), 'alert');
    assert.equal(box().getAttribute('aria-invalid'), 'false');
    assert.equal(box().value, value);
    assert.equal(box().selectionStart, box().selectionEnd, 'the text isn’t selected');
    assert.ok(!button('Continue').disabled);
    assert.ok(!button('Continue').querySelector('.animate-spin'));
    assert.equal(checks.length, 1, 'Continue asks no check');
    click('Continue');
    await until('the second request', () => sent.length === 2);
    assert.equal(said(under()), null);
    assert.equal(sent[1].token, value);
    assert.ok(!sent[0].signal?.aborted, 'the first request goes on');
  });
}

test('Continue twice with the same used link: first no answer, then "used or expired" in red', async (t) => {
  await loadForm(t);
  await send('kl1.abc');
  await pass15();
  assert.equal(under()?.textContent, LINK);
  click('Continue');
  await until('the second request', () => sent.length === 2);
  sent[1].answer(USED());
  await until('the refusal', () => under()?.textContent === SPENT);
  assert.ok(red(under()));
  assert.equal(box().getAttribute('aria-invalid'), 'true');
});

test('A late no to Continue replaces its own sentence, in red', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  document.querySelector('summary').focus();
  sent[0].answer(WRONG());
  await until('the refusal', () => /That token isn't right/.test(under()?.textContent ?? ''));
  assert.ok(red(under()));
  assert.ok(document.activeElement === document.querySelector('summary'), 'a late no doesn’t move the focus');
});

test('A late no after Continue was pressed again says nothing and leaves the new request waiting', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  await send('the-other-token');
  sent[0].answer(WRONG());
  await settle();
  assert.equal(said(under()), null);
  assert.ok(button('Continue').disabled, 'the new request still waits');
});

test('Changing the text takes the sentence away, and a late no then says nothing', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  assert.equal(under()?.textContent, TOKEN);
  paste('the-token-2');
  assert.equal(said(under()), null);
  sent[0].answer(WRONG());
  await settle();
  assert.equal(said(under()), null);
  assert.equal(box().value, 'the-token-2');
});

test('The text was changed before the 15 seconds end: no sentence, and Continue works again', async (t) => {
  await loadForm(t);
  await send('the-token');
  paste('the-token-2');
  await pass15();
  assert.equal(said(under()), null);
  assert.ok(!button('Continue').disabled);
});

test('A late lost connection leaves the sentence under the box', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  sent[0].fail(new TypeError('Load failed'));
  await settle();
  assert.equal(under()?.textContent, TOKEN);
});

test('A late yes to Continue opens the app', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  sent[0].answer(YES());
  await asked(2);
  checks[1].answer(signedIn());
  await appOpen();
});

test('Continue refused within 15 seconds: red under the box, focused and selected (guard)', async (t) => {
  await loadForm(t);
  await send('the-token');
  sent[0].answer(WRONG());
  await until('the refusal', () => /That token isn't right/.test(under()?.textContent ?? ''));
  assert.ok(red(under()));
  // React moves the focus a moment after the sentence shows.
  await until('the focus in the box', () => document.activeElement === box());
  assert.equal(box().selectionEnd - box().selectionStart, 'the-token'.length);
  assert.equal(limits.size, 0);
});

// ---- "Confirm it's you"

const heading = () => document.querySelector('#kwnt-person-token-title');
/** The open app with "Confirm it's you" over it; counts what the window reports. */
async function openPrompt(t) {
  await load(t);
  checks[0].answer(signedIn());
  await appOpen();
  const count = { signedIn: 0, closed: 0 };
  const on = (name, key) => {
    const add = () => count[key]++;
    dom.window.addEventListener(name, add);
    t.after(() => dom.window.removeEventListener(name, add));
  };
  on('kwnt:person-signed-in', 'signedIn');
  on('kwnt:person-prompt-closed', 'closed');
  event('kwnt:person-token');
  await until('the window', heading);
  return count;
}

test('"Confirm it’s you" without an answer says so, and a late yes closes it once', async (t) => {
  const count = await openPrompt(t);
  await send('the-token');
  await pass15();
  assert.equal(under()?.textContent, TOKEN);
  click('Continue');
  await until('the second request', () => sent.length === 2);
  sent[0].answer(YES());
  await until('the closed window', () => !heading());
  sent[1].answer(YES());
  await settle();
  assert.deepEqual(count, { signedIn: 1, closed: 0 });
});

for (const [when, wait] of [
  ['before the 15 seconds', async () => {}],
  ['after the 15 seconds', pass15],
]) {
  test(`"Confirm it’s you" closed ${when}: a late yes reopens and repeats nothing, also with a new window open`, async (t) => {
    const count = await openPrompt(t);
    await send('the-token');
    await wait();
    click('Not now');
    assert.ok(!heading());
    event('kwnt:person-token');
    await until('the new window', heading);
    sent[0].answer(YES());
    await settle();
    assert.ok(heading(), 'the new window is still open');
    assert.deepEqual(count, { signedIn: 0, closed: 1 });
    assert.equal(sent.length, 1);
  });
}

// ---- the three extras

test('Continue without a connection: our words, also in Safari', async (t) => {
  await loadForm(t);
  await send('the-token');
  sent[0].fail(new TypeError('Load failed'));
  await until('the sentence', () => under()?.textContent === NO_CONNECTION);
});

test('"Sign in from another device" without a connection: our words, also in Safari', async (t) => {
  await loadForm(t);
  device = () => Promise.reject(new TypeError('Load failed'));
  click('Sign in from another device');
  await until('the sentence', () => [...document.querySelectorAll('[role="alert"]')].some((p) => p.textContent.trim() === NO_CONNECTION));
});

test('Coming back online keeps what the form says about the link', async (t) => {
  await load(t, { link: 'kl1.abc' });
  sent[0].answer(USED());
  await asked(1);
  checks[0].answer(signedOut());
  await form();
  event('online');
  await asked(2);
  checks[1].answer(signedOut());
  await settle();
  assert.equal(top()?.textContent, SPENT);
});

test('An older check says "not signed in" after the sign-in worked: one more check, and the app opens', async (t) => {
  await loadForm(t);
  event('online');
  await asked(2);
  await send('the-token');
  sent[0].answer(YES());
  await settle();
  assert.equal(checks.length, 2, 'the older check still runs');
  checks[1].answer(signedOut());
  await asked(3);
  checks[2].answer(signedIn());
  await appOpen();
});

test('That one more check says "not signed in" too: the form, and no further check', async (t) => {
  await loadForm(t);
  event('online');
  await asked(2);
  await send('the-token');
  sent[0].answer(YES());
  await settle();
  checks[1].answer(signedOut());
  await asked(3);
  checks[2].answer(signedOut());
  await settle();
  await settle();
  assert.equal(checks.length, 3);
  assert.ok(box());
});

// ---- Continue while an opened link's 15 seconds still run

const INCOMPLETE = 'The link is incomplete. Copy the whole link, or sign in another way below.';
const ENDED = 'Your session ended. Sign in again to continue.';
/** Opens a link in the tab that is already there. */
async function openLink(link) {
  const n = sent.length;
  hash(link);
  event('hashchange');
  await until('the link’s request', () => sent.length === n + 1);
}
/** The form, a link opened in it, and Continue pressed with the token before the link's 15 seconds are over. */
async function linkThenContinue(t) {
  await loadForm(t);
  await openLink('kl1.abc');
  await send('the-token');
}

test('Continue before the link’s 15 seconds are over, no answer to either: one sentence, and a late no to the link says nothing', async (t) => {
  await linkThenContinue(t);
  await pass15();
  await asked(2);
  assert.equal(said(top()), null);
  assert.equal(said(under()), TOKEN);
  checks[1].answer(signedOut());
  await settle();
  assert.equal(said(top()), null, 'nor does the check bring it');
  sent[0].answer(USED());
  await settle();
  assert.equal(said(top()), null);
  assert.equal(said(under()), TOKEN);
});

test('Continue before the link’s 15 seconds are over: the link’s late yes still opens the app, and it was sent once (guard)', async (t) => {
  await linkThenContinue(t);
  await pass15();
  await asked(2);
  checks[1].answer(signedOut());
  await settle();
  assert.ok(!sent[0].signal?.aborted, 'the request goes on');
  sent[0].answer(YES());
  await asked(3);
  checks[2].answer(signedIn());
  await appOpen();
  assert.deepEqual(sent.map((s) => s.token), ['kl1.abc', 'the-token']);
});

test('Continue before the link’s 15 seconds are over: the check at 15 seconds still opens the app for a signed-in browser (guard)', async (t) => {
  await linkThenContinue(t);
  await pass15();
  await asked(2);
  checks[1].answer(signedIn());
  await appOpen();
});

test('Continue, then a no to the link within its 15 seconds: red on top (guard)', async (t) => {
  await linkThenContinue(t);
  sent[0].answer(USED());
  await until('the refusal', () => said(top()) === SPENT);
  assert.ok(red(top()));
});

test('A link opened after Continue speaks for itself (guard)', async (t) => {
  await loadForm(t);
  await send('the-token');
  await openLink('kl1.abc');
  await pass15();
  assert.equal(said(top()), LINK);
  assert.equal(said(under()), TOKEN);
});

// ---- which sentence goes, and which late answer still counts

test('A late yes whose check says "not signed in": the link did answer, so its sentence is gone (guard)', async (t) => {
  await lateLink(t);
  sent[0].answer(YES());
  await asked(2);
  assert.equal(said(top()), null);
  checks[1].answer(signedOut());
  await settle();
  assert.equal(said(top()), null);
  assert.ok(box());
});

test('A late no to a link leaves what a newer, incomplete link said (guard)', async (t) => {
  await lateLink(t);
  dom.window.history.replaceState(null, '', '/#kwnt_token=');
  event('hashchange');
  await until('the newer link’s sentence', () => said(top()) === INCOMPLETE);
  sent[0].answer(USED());
  await settle();
  assert.equal(said(top()), INCOMPLETE);
});

test('Two links without an answer: a late no to the older one says nothing, one to the newer one does (guard)', async (t) => {
  await lateLink(t);
  await openLink('kl1.newer');
  await pass15();
  sent[0].answer(USED());
  await settle();
  assert.equal(said(top()), LINK);
  sent[1].answer(USED());
  await until('the refusal', () => said(top()) === SPENT);
});

test('A link’s sentence doesn’t come back once the app was open (guard)', async (t) => {
  await load(t, { link: 'kl1.abc' });
  await pass15();
  await asked(1);
  checks[0].answer(signedIn());
  await appOpen();
  event('online');
  await asked(2);
  checks[1].answer(signedOut());
  await form();
  assert.equal(said(top()), null);
});

test('Continue twice, the check after the first yes fails: the second yes opens the app from the start screen (guard)', async (t) => {
  await loadForm(t);
  await send('the-token');
  await pass15();
  click('Continue');
  await until('the second request', () => sent.length === 2);
  sent[0].answer(YES());
  await asked(2);
  checks[1].fail(new TypeError('Load failed'));
  await until('the start screen', () => text().includes(NO_ANSWER));
  sent[1].answer(YES());
  await asked(3);
  checks[2].answer(signedIn());
  await appOpen();
});

test('React’s second effect run in development: only the page that is there hears that the connection was lost (guard)', async (t) => {
  await load(t, { link: 'kl1.abc', strict: true });
  await pass15();
  await asked(1);
  checks[0].answer(signedOut());
  await form();
  sent[0].fail(new TypeError('Load failed'));
  await settle();
  assert.equal(said(top()), LINK);
  assert.equal(checks.length, 1);
});

// ---- the live connection says "signed out"

/** The open app. */
async function loadApp(t) {
  await load(t);
  checks[0].answer(signedIn());
  await appOpen();
}
/** The live connection says "signed out": the form comes. */
async function signedOutLive() {
  event('kwnt:signed-out');
  await form();
  assert.equal(said(top()), ENDED);
}

test('"Signed out" while a check from before a sign-in runs: one more check, and the app opens', async (t) => {
  await loadApp(t);
  event('online');
  await asked(2);
  await openLink('kl1.abc');
  sent[0].answer(YES());
  await settle();
  assert.equal(checks.length, 2, 'the older check still runs');
  await signedOutLive();
  checks[1].answer(signedOut());
  await asked(3);
  checks[2].answer(signedIn());
  await appOpen();
});

test('"Signed out" while the check after a sign-in runs, and that check fails: the start screen with Try again, not an empty form', async (t) => {
  await loadApp(t);
  await openLink('kl1.abc');
  sent[0].answer(YES());
  await asked(2);
  await signedOutLive();
  checks[1].fail(new TypeError('Load failed'));
  await until('the start screen', () => text().includes(NO_ANSWER));
  assert.ok(button('Try again'));
});

test('"Signed out" with no check running ends an earlier sign-in: a check that fails later leaves the form (guard)', async (t) => {
  await loadApp(t);
  await openLink('kl1.abc');
  sent[0].answer(YES());
  await asked(2);
  checks[1].fail(new TypeError('Load failed'));
  await settle();
  assert.ok(text().includes('The app'), 'the open app stays');
  await signedOutLive();
  paste('half a tok');
  event('online');
  await asked(3);
  checks[2].fail(new TypeError('Load failed'));
  await settle();
  assert.equal(box()?.value, 'half a tok');
  assert.equal(said(top()), ENDED);
});
