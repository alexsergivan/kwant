// A bot was cut off at a step that may already have gone out, and the person presses Retry above the message box. Its
// notice is in the loaded chat and has no Retry of its own, so Retry takes the person's message before it, and the
// server asks "Check this first" before anything is sent. Real SpaceApp in jsdom with a faked server. Made-up words.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'Image', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
const streams = [];
class FakeEvents {
  constructor() {
    streams.push(this);
    setTimeout(() => this.onopen?.(), 0);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
  export { resendTarget } from './src/askHere';
  export { retryTargets } from './src/interruptions';
`);

const at = (i) => new Date(Date.now() - 600_000 + i * 60_000).toISOString();
const row = (id, sender_role, text, meta = null) => ({ id, direct_kwant_id: 'k1', sender_role, sender_id: sender_role === 'kwant' ? 'k1' : sender_role === 'system' ? 'kwnt' : 'user', text, meta: meta && JSON.stringify(meta), created_at: at(Number(id.slice(1))) });
const QUESTION = 'Ann was about to press Send. Check whether it went out, then tell Ann in the chat whether to do it again.';
// The two notices behind `check_question`, shaped as the server saves them (CHECK_FIRST, src/db/waiting.rs)
const NOTICES = {
  'a busy browser': { kind: 'browser_busy_stopped', outward: true },
  'a restart': { kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann', outward_step: 'slack_send_message' },
};
const FILE_ID = '3f0c1b52-7d7e-4c1a-9a55-0d5a3f6f2a10';
const FILE = { id: FILE_ID, name: 'numbers.csv', mime: 'text/csv', size: 12 };
const EARLIER = row('m0', 'user', 'Good morning');
const MINE = row('m1', 'user', 'Post the autumn numbers', { attachments: [FILE] });
const WORKING = row('m2', 'kwant', 'I am posting them now.');
const notice = (meta) => row('m3', 'system', QUESTION, meta);
const chatWith = (meta, ...after) => [EARLIER, MINE, WORKING, notice(meta), ...after];
const BY_BOT = { sent_by_bot: true, sent_by_bot_name: 'Ben' };

for (const [name, meta] of Object.entries(NOTICES)) {
  test(`${name}: Retry takes the person's message before the notice, with its files`, () => {
    const target = m.resendTarget(chatWith(meta), 'm3', true);
    assert.equal(target?.text, 'Post the autumn numbers');
    assert.deepEqual(target.attachments.map((a) => a.id), [FILE_ID]);
  });

  test(`${name}: a bot's message, before or after the notice, is not the person's`, () => {
    const chat = [EARLIER, MINE, row('m2', 'user', 'Ben says: post it', BY_BOT), notice(meta), row('m4', 'user', 'Ben says: well?', BY_BOT)];
    assert.equal(m.resendTarget(chat, 'm3', true)?.text, 'Post the autumn numbers');
  });

  test(`guard: ${name}: nothing to send once the person wrote after the notice, or with no message of theirs loaded`, () => {
    assert.equal(m.resendTarget(chatWith(meta, row('m4', 'user', 'It went out, thanks')), 'm3', true), null);
    assert.equal(m.resendTarget(chatWith(meta, row('m4', 'user', 'Yes'), row('m5', 'kwant', 'Fine.')), 'm3', true), null);
    assert.equal(m.resendTarget([WORKING, notice(meta)], 'm3', true), null);
  });

  test(`guard: ${name}: the notice itself has no Retry, and an item without the mark sends nothing`, () => {
    assert.equal(m.retryTargets(chatWith(meta)).size, 0);
    assert.equal(m.resendTarget(chatWith(meta), 'm3'), null);
    assert.equal(m.resendTarget(chatWith(meta), 'm3', false), null);
  });
}

test('guard: an ordinary stop, and an item whose notice is not loaded, send what they did before', () => {
  const plain = { kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann' };
  assert.equal(m.resendTarget(chatWith(plain), 'm3')?.text, 'Post the autumn numbers');
  assert.equal(m.resendTarget(chatWith(plain, row('m4', 'user', 'Never mind')), 'm3'), null);
  for (const marked of [false, true]) assert.equal(m.resendTarget([EARLIER, MINE, WORKING], 'm3', marked)?.text, 'Post the autumn numbers');
});

// ---- the whole app ----
let chat = [];
let waiting = [];
let version = '0.12.43';
let sends = [];
let versionRead = null; // a promise holds back the version's answer
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const routes = {
  '/api/kwants': [{ id: 'k1', name: 'Ann', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }],
  '/api/teams': [],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
};
g.fetch = g.window.fetch = async (url, init) => {
  const { pathname } = new URL(String(url), 'http://localhost');
  if (pathname === '/api/chat/send') {
    const body = JSON.parse(init.body);
    sends.push(body);
    // 0.12.42 doesn't know `retry` and sends at once
    const asks = version !== '0.12.42' && waiting.some((w) => w.check_question);
    if (body.retry && asks) return json({ error: `Check this first: ${QUESTION}`, code: 'check_first', question: QUESTION }, 409);
    // The person's message closes what waits in the chat, and is in it from then on
    waiting = [];
    chat = [...chat, row('m9', 'user', body.prompt)];
    return json({ status: 'ok', user_message_id: 'm9' });
  }
  if (pathname.endsWith('/dismiss')) {
    waiting = waiting.filter((w) => !pathname.includes(`/${w.id}/`));
    return json({ ok: true });
  }
  if (pathname === '/api/health') await versionRead;
  if (pathname === '/api/health') return version ? json({ status: 'ok', app: 'kwnt', version }) : json({ error: 'down' }, 502);
  if (pathname === '/api/auth/status') return json({ auth_required: false, authenticated: true });
  if (pathname === '/api/channels/k1/messages') return json(chat);
  if (pathname === '/api/away') return json({ since: at(0), last_seen: at(0), now: at(9), stuck_after_minutes: 30, waiting, finished: [], failed: [], unseen: { total: waiting.length, waiting: waiting.length, failed: 0, finished: 0 } });
  return json(pathname in routes ? routes[pathname] : init?.method === 'PUT' ? {} : []);
};
const noop = () => {};
const settle = async (n = 40) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const until = async (what, find) => {
  for (let i = 0; i < 200; i++) {
    const found = find();
    if (found) return found;
    await new Promise((r) => setTimeout(r, 25));
  }
  assert.fail(`never came: ${what}`);
};
let unmount = noop;
afterEach(() => {
  unmount();
  unmount = noop;
  document.body.replaceChildren();
});
const space = { id: 'spc_default', name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };
const retry = () => document.querySelector('[data-strip-action="retry"]');
const dialog = () => document.querySelector('[role="alertdialog"]');
const failedNow = () => document.querySelector('[data-strip-state="error"]');
const open = async (messages, over = {}, on = '0.12.43') => {
  chat = messages;
  version = on;
  sends = [];
  versionRead = null;
  streams.length = 0;
  waiting = [{ kind: 'stopped', id: 'w1', message_id: 'm3', kwant_id: 'k1', kwant_name: 'Ann', title: 'Ann stopped', summary: QUESTION, status: 'open', timestamp: at(3), retry: null, check_question: true, link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' }, ...over }];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => root.unmount();
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await until('Retry', retry);
  await until('the chat', () => document.querySelector(`[data-message-id="${messages.at(-1).id}"]`));
  await settle();
};
const press = async (el) => {
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const answer = async (name) => press([...(await until('the question', dialog)).querySelectorAll('button')].find((b) => b.textContent.trim() === name));
const wentOut = () => sends.filter((s) => !s.retry);

for (const [name, meta] of Object.entries(NOTICES)) {
  test(`${name}, in the app: Retry asks, Not now sends nothing, Send again sends once`, async () => {
    await open(chatWith(meta));
    await press(retry());
    const words = (await until('the question', dialog)).textContent.replace(/\s+/g, ' ');
    assert.ok(words.includes(`Check this first: ${QUESTION}`), words);
    assert.equal(sends.length, 1);
    assert.equal(sends[0].retry, true, 'it goes out as a Retry, so the server asks');

    await answer('Not now');
    assert.equal(dialog() === null, true);
    assert.equal(sends.length, 1, 'Not now sends nothing');
    assert.equal(failedNow() === null, true, 'and is no failure');
    assert.equal(document.activeElement === retry(), true, 'Retry has focus again');

    await press(retry());
    await answer('Send again');
    assert.equal(dialog() === null, true);
    assert.equal(wentOut().length, 1, 'one message goes out');
    assert.equal(wentOut()[0].prompt, 'Post the autumn numbers');
    assert.deepEqual(wentOut()[0].attachment_ids, [FILE_ID]);
  });

  test(`guard: ${name}, in the app: nothing is sent once the person wrote after the notice`, async () => {
    await open(chatWith(meta, row('m4', 'user', 'It went out, thanks')));
    await press(retry());
    await until('that it couldn’t', failedNow);
    assert.equal(sends.length, 0);
  });
}

test('an older server, or one that doesn’t say its version, gets no Retry it would send without asking', async () => {
  for (const on of ['0.12.42', null]) {
    // Without the notice loaded, Retry has always had a message to send
    for (const messages of [chatWith(NOTICES['a restart']), [EARLIER, MINE, WORKING]]) {
      await open(messages, {}, on);
      await press(retry());
      await until('that it couldn’t', failedNow);
      assert.equal(sends.length, 0, `version ${on}`);
      unmount();
      document.body.replaceChildren();
    }
  }
});

test('guard: a marked item whose notice is not loaded still asks', async () => {
  await open([EARLIER, MINE, WORKING]);
  await press(retry());
  await until('the question', dialog);
  assert.deepEqual(sends.map((s) => [s.prompt, s.retry]), [['Post the autumn numbers', true]]);
});

test('guard: an ordinary stop’s Retry sends at once, on an older server too', async () => {
  for (const on of ['0.12.43', '0.12.42']) {
    await open(chatWith({ kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann' }), { check_question: undefined }, on);
    await press(retry());
    assert.equal(dialog() === null, true);
    assert.deepEqual(sends.map((s) => s.prompt), ['Post the autumn numbers']);
    unmount();
    document.body.replaceChildren();
  }
});

// ---- the person deals with it while the version is still being read ----
const holdVersion = () => {
  let answerNow;
  versionRead = new Promise((r) => (answerNow = r));
  return async () => {
    answerNow();
    await settle(120);
  };
};
const write = async (text) => {
  const box = document.querySelector('textarea[data-composer]');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(box, text);
  box.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  box.focus();
  box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true }));
  await settle();
};
const closedLive = async () => {
  for (const s of streams) s.onmessage?.({ data: JSON.stringify({ type: 'waiting_updated', data: { item: { id: 'w1', status: 'closed' }, reason: 'person_wrote' } }), lastEventId: '' });
  await until('the strip to leave', () => !retry());
};

test('Retry waits for the version and the person writes meanwhile: only their new message goes out', async () => {
  await open(chatWith(NOTICES['a restart']));
  const go = holdVersion();
  await press(retry());
  await write('It went out, thanks');
  await go();
  assert.deepEqual(sends.map((s) => [s.prompt, !!s.retry]), [['It went out, thanks', false]]);
});

test('the same when the strip has already left by then', async () => {
  await open(chatWith(NOTICES['a busy browser']));
  const go = holdVersion();
  await press(retry());
  await write('It did not go out, post them please');
  await closedLive();
  await go();
  assert.deepEqual(sends.map((s) => [s.prompt, !!s.retry]), [['It did not go out, post them please', false]]);
});

test('Retry waits for the version and the person presses Mark handled meanwhile: nothing goes out', async () => {
  await open(chatWith(NOTICES['a restart']));
  const go = holdVersion();
  await press(retry());
  await press(document.querySelector('[data-strip-dismiss]'));
  assert.equal(waiting.length, 0, 'it is handled');
  await go();
  assert.equal(sends.length, 0);
});

test('closed on another device while this page still shows it: Retry sends nothing', async () => {
  await open(chatWith(NOTICES['a restart']));
  waiting = [];
  await press(retry());
  await settle(80);
  assert.equal(sends.length, 0);
  assert.match(document.body.textContent, /Couldn’t retry/);
});

test('Mark handled during the wait, with another ask behind it: that one shows no “Couldn’t retry”', async () => {
  await open(chatWith(NOTICES['a restart']));
  waiting = [...waiting, { ...waiting[0], id: 'w2', message_id: 'm2', title: 'Ann stopped again', check_question: undefined }];
  for (const s of streams) s.onmessage?.({ data: JSON.stringify({ type: 'waiting_updated', data: { item: { id: 'w2', status: 'open' } } }), lastEventId: '' });
  await until('both asks', () => document.querySelector('[data-strip-count]')?.textContent.includes('1 of 2'));
  const go = holdVersion();
  await press(retry());
  await press(document.querySelector('[data-strip-dismiss]'));
  await until('the other ask', () => document.querySelector('[data-needs-you-strip]')?.textContent.includes('Ann stopped again'));
  await go();
  assert.equal(sends.length, 0);
  assert.equal(failedNow() === null, true);
});

// ---- the reason is on the strip itself, not behind Show details ----
const reasonShows = async (reason) => {
  const strip = await until('that it couldn’t', failedNow);
  assert.equal(strip.querySelector('.kw-msg-head').textContent, 'Couldn’t retry.');
  assert.equal(strip.querySelector('.kw-msg-why').textContent, reason, 'it stopped on purpose, so no “If it keeps failing”');
  assert.equal(strip.querySelector('details') === null, true, 'nothing is behind Show details');
  assert.equal(sends.some((s) => s.retry), false, 'and nothing went out again');
};

test('closed meanwhile: the strip says it is already handled', async () => {
  await open(chatWith(NOTICES['a restart']));
  waiting = [];
  await press(retry());
  await reasonShows('This is already handled, so your message wasn’t sent again.');
});

test('the person wrote meanwhile: the strip says so, though that closed the item too', async () => {
  await open(chatWith(NOTICES['a restart']));
  const go = holdVersion();
  await press(retry());
  await write('It went out, thanks');
  assert.equal(waiting.length, 0, 'their message closed it');
  await go();
  await reasonShows('You’ve written in this chat since, so your earlier message wasn’t sent again.');
});
