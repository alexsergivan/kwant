// errors-once-iris (Dec 7): Oleks's P0 rule "one problem is said once, in one place" for the pre-push card, the
// Needs-you strip and the desk Allow card (Mira's audit rows IR-01, IR-03, IR-08, IR-18, IR-19; design.md mockups
// 01 and 02). Each test pins one place, one live region, one retry, plain words, no "Done, clear it", and no
// "is fixing" without a fix running.
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'CustomEvent', 'FocusEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage', 'HTMLTextAreaElement', 'HTMLInputElement']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.matchMedia = g.window.matchMedia;
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * from './src/dev/prepush';
  export * as fx from './src/dev/prepushFixtures';
  export { PrepushCard } from './src/components/dev/PrepushCard';
  export { DevModeError } from './src/devMode';
  export * as ask from './src/askHere';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
  export { AllowCard, deskAnswers, DESK_FAILED } from './src/components/results/PocketDesk';
  export { createRoot } from 'react-dom/client';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const { fx } = m;
const h = m.createElement;
const src = (p) => readFileSync(new URL(`../${p}`, import.meta.url), 'utf8');

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const mounted = new Set();
const realFetch = g.fetch;
afterEach(() => {
  m.deskAnswers.reset();
  for (const u of mounted) u();
  mounted.clear();
  m.deskAnswers.reset();
  document.body.replaceChildren();
  g.fetch = realFetch;
});
/** Mounts one element; `render(next)` re-renders it in place (a status change from the server). */
const mount = async (el) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(el);
  await settle();
  const u = () => {
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return { host, render: async (next) => (root.render(next), settle()) };
};
const text = (el) => el.textContent.replace(/[^\S ]+/g, ' ').trim();
const buttons = (host, t) => [...host.querySelectorAll('button')].filter((b) => text(b).startsWith(t));
const click = async (el) => {
  assert.ok(el, 'element to click');
  el.dispatchEvent(new window.MouseEvent('click', { bubbles: true }));
  await settle();
};
/** Every live region a screen reader hears from: role alert/status and aria-live. */
const liveRegions = (host) => [...host.querySelectorAll('[role="alert"], [role="status"], [aria-live]')];

const card = (raw, over = {}) => {
  const c = m.parsePrepush({ ...raw, ...over });
  assert.ok(c, 'fixture parses');
  return c;
};
const noop = async () => {};
const props = (c, more = {}) => ({ card: c, bot: 'Pike', onOverride: noop, ...more });
// prepush-bots-fix: the person's only press on a held card is the quiet Push anyway… form.
const pushAnyway = async (host, reason = 'the review engine is down today') => {
  await click(buttons(host, 'Push anyway')[0]);
  const area = host.querySelector('[data-override-form] textarea');
  Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(area, reason);
  area.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  host.querySelector('[data-override-form]').dispatchEvent(new window.Event('submit', { bubbles: true, cancelable: true }));
  await settle();
};

// ------------------------------------------------------------------------------------- IR-01: mockup 01

const COULDNT = 'The fresh-eyes review couldn’t run, so this push isn’t checked yet.';

for (const [name, over, tone] of [
  ['P7 (failed, before Needs you)', {}, 'info'],
  ['P4 (failed, Needs you from try 1)', { needs_you: true }, 'bad'],
]) {
  test(`IR-01 mockup 01, ${name}: one ${tone} block in the card, no retry button, raw text nowhere`, async () => {
    const c = card(fx.PP_REVIEW_COULDNT_RUN, over);
    const { host } = await mount(h(m.PrepushCard, props(c)));
    const blocks = host.querySelectorAll('[data-problem="prepush-review-couldnt-run"]');
    assert.equal(blocks.length, 1, 'one place for the problem');
    const block = blocks[0];
    // prepush-bots-fix: red only once kwant handed it off; before that kwant re-runs it by itself.
    assert.ok(block.classList.contains(`kw-msg--${tone}`), tone);
    assert.equal(text(block.querySelector('.kw-msg-head')), COULDNT);
    assert.match(text(block), /Nothing was found in Pike’s code\./);
    // No retry at all: kwant runs it again by itself.
    assert.equal(buttons(host, 'Run the checks again').length, 0, 'no retry button');
    assert.equal(block.querySelectorAll('button').length, 0, 'the block has no action');
    // Push anyway sits below, outside the block.
    const anyway = buttons(host, 'Push anyway');
    assert.equal(anyway.length, 1);
    assert.ok(!block.contains(anyway[0]));
    // The sentence never repeats the button, and nobody "is fixing" anything.
    assert.doesNotMatch(text(host), /Run the checks again, or push anyway/);
    assert.doesNotMatch(text(host), /is fixing/);
    assert.doesNotMatch(text(host), /couldn’t be checked after|couldn't be checked after/, 'no second headline for the same problem');
    // Show details opens the reviewers' short reasons, here only.
    // (Pixel's shared block: a native <details>, so the summary is keyboard reachable and says its own state.)
    const show = [...block.querySelectorAll('details.kw-msg-more > summary')].find((s) => /Show details/.test(text(s)));
    assert.ok(show, 'Show details in the block');
    assert.equal(show.parentElement.open, false, 'the reasons start folded');
    assert.match(text(show.parentElement), /Iris: its engine was busy past the time limit/);
    assert.equal(host.querySelectorAll('details.kw-msg-more').length, 1, 'the reasons show in one place');
    // Everything a person can see or hear (text and attributes, not data-* hooks): no card id, no driver text.
    const seen = `${host.textContent}\n${[...host.querySelectorAll('*')].flatMap((el) => [...el.attributes].filter((a) => !a.name.startsWith('data-')).map((a) => a.value)).join('\n')}`;
    assert.doesNotMatch(seen, /pp_[0-9a-z]|driver failed|Execution failed|kwnt st|grok CLI/i);
    // At most one live region: the block, and nothing else talks about it.
    assert.ok(liveRegions(host).length <= 1, `one live region, got ${liveRegions(host).map((e) => e.outerHTML.slice(0, 80)).join(' | ')}`);
  });
}

test('IR-01: no "Starting…" retry; Push anyway… is the only press, and quiet', async () => {
  for (const over of [{}, { needs_you: true }]) {
    const { host } = await mount(h(m.PrepushCard, props(card(fx.PP_REVIEW_COULDNT_RUN, over))));
    const pressable = [...host.querySelectorAll('button')].map(text).filter((t) => !/^Show|^Hide/.test(t));
    assert.deepEqual(pressable, ['Push anyway…']);
    assert.doesNotMatch(buttons(host, 'Push anyway')[0].className, /warn|accent/, 'never amber, never the primary');
  }
});

test('IR-01: the review row says "Couldn’t run" once; its details aren’t repeated on the row', async () => {
  const { host } = await mount(h(m.PrepushCard, props(card(fx.PP_REVIEW_COULDNT_RUN))));
  const row = host.querySelector('[data-check="review"]');
  assert.match(text(row), /Couldn't run here|Couldn’t run here/);
  assert.equal([...row.querySelectorAll('button')].length, 0, 'the row has no second Show for the same reasons');
});

// ------------------------------------------------------------------------------------- IR-01: mockup 02

test('IR-01 mockup 02: the review moved to another engine, calm amber status, no button', async () => {
  const c = card(fx.PP_REVIEW_TRYING);
  const { host } = await mount(h(m.PrepushCard, props(c)));
  const blocks = host.querySelectorAll('[data-problem="prepush-review-elsewhere"]');
  assert.equal(blocks.length, 1);
  const block = blocks[0];
  assert.equal(block.getAttribute('role'), 'status', 'calm: kwant is handling it');
  assert.ok(block.classList.contains('kw-msg--warn'));
  assert.ok(!block.classList.contains('kw-msg--bad'), 'never red');
  assert.equal(text(block.querySelector('.kw-msg-head')), 'The review is running on another engine.');
  assert.match(text(block), /Builder’s engine couldn’t take the review, so kwant moved it to Iris\. Nothing to do here\./);
  assert.equal(block.querySelectorAll('button').length, 0, 'no action button');
  assert.doesNotMatch(text(host.querySelector('[data-check="review"]')), /couldn't, trying|couldn’t, trying/, 'the row doesn’t say it again');
  assert.equal(host.querySelectorAll('[role="alert"]').length, 0, 'nothing red');
});

// ------------------------------------------------------------------------------------- IR-03

test('IR-03: the message to the bot fails: one card line with one "Send again", kept across status changes, no toast', async () => {
  const c = card(fx.PP_REVIEW_COULDNT_RUN);
  const sent = [];
  let sendOk = false;
  const onOverride = async () => {
    throw new m.DevModeError(m.messageNotSent('Pike'), 0, 'message_not_sent', 'Push feat/x again as it is.');
  };
  const onSendAgain = async (t) => {
    sent.push(t);
    return sendOk;
  };
  const el = (cc) => h(m.PrepushCard, props(cc, { onOverride, onSendAgain }));
  const v = await mount(el(c));
  await pushAnyway(v.host);
  const line = () => v.host.querySelector('[data-not-sent]');
  assert.ok(line(), 'the card says it');
  assert.doesNotMatch(text(line()), /Tell Pike in the chat/, 'the button is the way, not a sentence');
  // The card moves on (the override applied): the line stays until the message is sent.
  await v.render(el(card(fx.PP_REVIEW_COULDNT_RUN, { status: 'overridden', override: fx.PP_OVERRIDDEN.override })));
  assert.ok(line(), 'kept after the status change');
  assert.equal(buttons(v.host, 'Send again').length, 1, 'one Send again');
  assert.equal(liveRegions(line()).length + (line().matches('[role]') ? 1 : 0), 1, 'one live region');
  await click(buttons(v.host, 'Send again')[0]);
  assert.deepEqual(sent, ['Push feat/x again as it is.']);
  assert.ok(line(), 'still unsent: it stays');
  sendOk = true;
  await click(buttons(v.host, 'Send again')[0]);
  assert.equal(line(), null, 'sent: the line goes');
});

test('IR-03: the card’s chat send is quiet (no send-failed toast) and the error carries the message', () => {
  const app = src('src/App.tsx');
  const act = app.slice(app.indexOf('const prepushAct = async'), app.indexOf('const prepushRetry ='));
  assert.match(act, /handleSendMessage\(message, \[\], \{ quiet: true \}\)/);
  assert.match(act, /'message_not_sent', message\)/);
  const send = app.slice(app.indexOf('const handleSendMessage = async'), app.indexOf('const handleChangeDecision'));
  // main's #1835 says a failed send in plain words (failToast); the card's quiet send still skips it.
  assert.match(send, /if \(!opts\.quiet\) failToast\(err, \{ what: 'send your message' \}, 'send'\)/);
  assert.doesNotMatch(send, /^\s*failToast\(err, \{ what: 'send your message' \}/m);
  assert.match(src('src/components/ChatView.tsx'), /quiet\?: boolean/);
  assert.match(app, /onSendAgain=\{/);
});

// ------------------------------------------------------------------------------------- IR-01 / IR-19 / IR-04 label

const link = (over = {}) => ({ thread_id: null, channel_id: null, direct_kwant_id: null, ...over });
const awayItem = (kind, over = {}) => ({
  kind, id: `${kind}-1`, kwant_id: 'pike', kwant_name: 'Pike', title: '', summary: 'Something needs you.', status: 'open',
  timestamp: '2026-12-07T10:00:00Z', link: link({ direct_kwant_id: 'pike' }), ...over,
});
const strip = (asks) => {
  const d = new window.DOMParser().parseFromString(m.renderToStaticMarkup(h(m.NeedsYouStrip, { asks, onAction: noop, onDismiss: async () => {}, onShow: noop })), 'text/html');
  return d.body;
};

test('IR-01/IR-19: every strip ask says "Mark handled" with its hint; "Done, clear it" is gone', () => {
  const asks = [
    awayItem('delegation', { status: 'failed' }),
    awayItem('stopped', { message_id: 'm1', retry: null }),
    awayItem('routine_run', { status: 'error', routine_id: 'r1' }),
    awayItem('question'),
  ];
  for (const a of asks) {
    const b = strip([a]);
    assert.doesNotMatch(b.innerHTML, /Done, clear it|clear it once/, `${a.kind}: no "Done, clear it"`);
    const d = b.querySelector('[data-strip-dismiss]');
    if (!d) continue;
    assert.equal(text(d), 'Mark handled', a.kind);
    assert.equal(d.getAttribute('aria-label'), 'Mark handled. Hides this, doesn’t answer Pike.', `${a.kind}: the hint says what it doesn’t do`);
    assert.equal(d.getAttribute('title'), 'Hides this. Doesn’t answer Pike.');
  }
  assert.equal(m.ask.markHandledName('Pike'), 'Mark handled. Hides this, doesn’t answer Pike or push.', 'a held push keeps “or push”');
});

test('IR-04/IR-19: hints say "mark it handled"; a failed Mark handled says so in plain words', () => {
  for (const [it, act] of [
    [awayItem('routine_run', { status: 'error' }), null],
    [awayItem('delegation', { status: 'failed' }), null],
    [awayItem('routine_run', { status: 'error', routine_id: 'r1' }), 'run_again'],
    [awayItem('delegation'), null],
  ]) {
    const hint = m.ask.askHint(it, act, 'Pike');
    assert.doesNotMatch(hint, /clear it/, hint);
  }
  assert.doesNotMatch(m.ask.RUN_AGAIN_SKIPPED, /Clear this/);
  assert.equal(m.ask.failLine('dismiss', null, 'Pike'), 'Couldn’t mark it handled.');
});

// ------------------------------------------------------------------------------------- IR-18

test('IR-18: a failed strip action names no second retry; the button is the one retry', () => {
  for (const a of ['run_again', 'retry', 'continue', 'ask_again']) {
    const line = m.ask.failLine(a, 'the routine was deleted', 'Pike');
    assert.doesNotMatch(line, /Try again/, line);
    assert.match(line, /^Couldn’t /);
  }
  assert.equal(m.ask.failLine('run_again', null, 'Pike'), 'Couldn’t run it again. If it keeps failing, write to Pike.');
});

test('IR-18: while the strip shows a failed routine run, the chat notice and the toast don’t add a second Retry', () => {
  assert.equal(m.ask.stripOwnsRetry([awayItem('routine_run', { status: 'error', routine_id: 'r1' })]), true);
  assert.equal(m.ask.stripOwnsRetry([awayItem('question')]), false);
  const chat = src('src/components/ChatView.tsx');
  assert.match(chat, /const retryFor = \(id: string\) => \(stripRetry \|\| \(handOffThread && !handOffTaskId\) \? null : retries\.get\(id\)\)/);
  const app = src('src/App.tsx');
  assert.match(app, /stripRetry=\{stripOwnsRetry\(asks\)\}/);
  assert.match(app, /n\.kind === 'routine_failed' && failedRoutineHere\(n\)\) return;/);
});

// ------------------------------------------------------------------------------------- IR-08

function deskStub(status, body) {
  g.fetch = async (url, init = {}) => {
    const json = (b, s = 200) => new Response(JSON.stringify(b), { status: s, headers: { 'content-type': 'application/json' } });
    if (String(url).endsWith('/action')) return json(body, status);
    return json({ error: 'offline' }, 503);
  };
}
const allow = () => h(m.AllowCard, { code: 'seaview', guest: 'g-emma', name: 'Emma', reason: 'Late check-in?', quote: null, bot: 'Moss', yes: true });
/** The same Allow card twice, as in the chat and in the Inbox at once. */
const twoCopies = async () => {
  const chat = await mount(allow());
  const inbox = await mount(allow());
  return { chat: chat.host, inbox: inbox.host };
};

test('IR-08: a failed answer shows on the card it was pressed on, not on every copy', async () => {
  deskStub(500, { error: 'internal', message: 'database is locked' });
  m.deskAnswers.reset(10);
  const { chat, inbox } = await twoCopies();
  await click(inbox.querySelector('[data-action="sorry"]'));
  await wait(60);
  await settle();
  assert.equal(inbox.querySelectorAll('[data-failed]').length, 1, 'the pressed copy says it');
  assert.equal(chat.querySelectorAll('[data-failed]').length, 0, 'the other copy stays quiet');
  assert.equal(document.querySelectorAll('[role="alert"]').length, 1, 'one alert on the screen');
});

test('IR-08: a 409 (already answered) is calm: "Already answered." as a status, never red', async () => {
  deskStub(409, { error: 'already_answered', message: 'This guest was already answered' });
  m.deskAnswers.reset(10);
  const { chat, inbox } = await twoCopies();
  await click(chat.querySelector('[data-action="sorry"]'));
  await wait(60);
  await settle();
  const line = chat.querySelector('[data-already]');
  assert.ok(line, 'says it');
  assert.equal(text(line), 'Already answered.');
  assert.equal(line.getAttribute('role'), 'status');
  assert.equal(document.querySelectorAll('[role="alert"]').length, 0, 'nothing red');
  assert.equal(document.querySelectorAll('[data-already]').length, 1, 'one place');
  assert.doesNotMatch(document.body.textContent, new RegExp(m.DESK_FAILED));
  void inbox;
});

test('IR-08: when the pressed copy is gone, the first copy still on screen says it', async () => {
  deskStub(500, { error: 'internal', message: 'database is locked' });
  m.deskAnswers.reset(10);
  const chat = await mount(allow());
  const inbox = await mount(allow());
  await click(inbox.host.querySelector('[data-action="sorry"]'));
  // The Inbox closes before the answer fails.
  [...mounted].pop()();
  await wait(60);
  await settle();
  assert.equal(chat.host.querySelectorAll('[data-failed]').length, 1);
});
