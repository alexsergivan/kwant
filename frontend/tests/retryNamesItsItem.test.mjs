// Retry above the message box names the "needs you" item it belongs to, on "Send again" too, and the server refuses an
// item that was dealt with meanwhile, on another device for example. The strip then says so in the server's words, and
// the chat gets no "Not sent" line. Real SpaceApp in jsdom with a faked server. Made-up words.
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
// The app logs a failed send with its error, and that stack is the whole bundle as a data: URL, line after line:
// that prints over 100 MB in this file. Keep the message only.
const consoleError = console.error;
console.error = (...a) => consoleError(...a.map((x) => (x instanceof Error ? String(x) : x)));

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);

const at = (i) => new Date(Date.now() - 600_000 + i * 60_000).toISOString();
const row = (id, sender_role, text, meta = null) => ({ id, direct_kwant_id: 'k1', sender_role, sender_id: sender_role === 'kwant' ? 'k1' : sender_role === 'system' ? 'kwnt' : 'user', text, meta: meta && JSON.stringify(meta), created_at: at(Number(id.slice(1))) });
const QUESTION = 'Ann was about to press Send. Check whether it went out, then tell Ann in the chat whether to do it again.';
const HANDLED = 'This is already handled, so your message wasn’t sent again.';
const CHECK = { kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann', outward_step: 'slack_send_message' };
const PLAIN = { kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann' };
const chatWith = (meta) => [row('m1', 'user', 'Post the autumn numbers'), row('m2', 'kwant', 'I am posting them now.'), row('m3', 'system', QUESTION, meta)];

let chat = [];
let waiting = [];
let sends = [];
let answers = []; // what the server says to each send in turn; the last one stays
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const asks = () => json({ error: `Check this first: ${QUESTION}`, code: 'check_first', question: QUESTION }, 409);
const handled = () => json({ error: HANDLED, code: 'already_handled' }, 409);
const goes = (body) => {
  waiting = [];
  chat = [...chat, row('m9', 'user', body.prompt)];
  return json({ status: 'ok', user_message_id: 'm9' });
};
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
    return (answers.length > 1 ? answers.shift() : answers[0])(body);
  }
  if (pathname === '/api/health') return json({ status: 'ok', app: 'kwnt', version: '0.12.46' });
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
const open = async (meta, says) => {
  chat = chatWith(meta);
  sends = [];
  answers = says;
  streams.length = 0;
  waiting = [{ kind: 'stopped', id: 'w1', message_id: 'm3', kwant_id: 'k1', kwant_name: 'Ann', title: 'Ann stopped', summary: QUESTION, status: 'open', timestamp: at(3), retry: null, check_question: meta === CHECK || undefined, link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' } }];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => root.unmount();
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await until('Retry', retry);
  await until('the chat', () => document.querySelector('[data-message-id="m3"]'));
  await settle();
};
const press = async (el) => {
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const answer = async (name) => press([...(await until('the question', dialog)).querySelectorAll('button')].find((b) => b.textContent.trim() === name));
const write = async (text) => {
  const box = document.querySelector('textarea[data-composer]');
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(box, text);
  box.dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
  box.focus();
  box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true }));
  await settle();
};
const named = () => sends.map((s) => [s.prompt, !!s.retry, s.waiting_id]);
/** The strip says why, the chat has no line for a message that didn't go out, and the person's message is there once. */
const saysHandled = async () => {
  const strip = await until('that it couldn’t', failedNow);
  assert.equal(strip.querySelector('.kw-msg-head').textContent, 'Couldn’t retry.');
  assert.equal(strip.querySelector('.kw-msg-why').textContent, `${HANDLED} If it keeps failing, write to Ann.`);
  await settle(80);
  assert.equal(document.body.textContent.split(HANDLED).length - 1, 1, 'said once, on the strip only');
  assert.doesNotMatch(document.body.textContent, /Not sent/);
  assert.equal([...document.querySelectorAll('[data-message-id]')].filter((e) => e.textContent.includes('Post the autumn numbers')).length, 1);
};

test('both sends name the item: Retry, and Send again after the question', async () => {
  await open(CHECK, [asks, goes]);
  await press(retry());
  await answer('Send again');
  assert.deepEqual(named(), [['Post the autumn numbers', true, 'w1'], ['Post the autumn numbers', false, 'w1']]);
  assert.equal(failedNow() === null, true);
});

test('an ordinary stop’s Retry names its item too, and goes out at once', async () => {
  await open(PLAIN, [goes]);
  await press(retry());
  assert.equal(dialog() === null, true);
  assert.deepEqual(named(), [['Post the autumn numbers', true, 'w1']]);
});

for (const [name, meta] of [['a check', CHECK], ['an ordinary stop', PLAIN]]) {
  test(`${name}, dealt with just before the send: the strip says so and the chat has no “Not sent” line`, async () => {
    await open(meta, [handled]);
    await press(retry());
    await saysHandled();
    assert.equal(dialog() === null, true);
    assert.equal(sends.length, 1, 'and nothing is sent again');
  });
}

test('dealt with while the question was open: Send again says so and sends nothing', async () => {
  await open(CHECK, [asks, handled]);
  await press(retry());
  await answer('Send again');
  await saysHandled();
  assert.equal(dialog() === null, true);
  assert.equal(sends.length, 2);
});

test('the server asks on Send again too: the question comes back, not a “Not sent” line', async () => {
  await open(CHECK, [asks, asks, goes]);
  await press(retry());
  await answer('Send again');
  await until('the question again', dialog);
  assert.doesNotMatch(document.body.textContent, /Not sent/);
  await answer('Send again');
  assert.deepEqual(named().map((s) => s[2]), ['w1', 'w1', 'w1']);
});

test('guard: Not now sends nothing and is no failure', async () => {
  await open(CHECK, [asks]);
  await press(retry());
  await answer('Not now');
  assert.equal(sends.length, 1);
  assert.equal(failedNow() === null, true);
});

test('guard: any other refusal is said as before', async () => {
  await open(PLAIN, [() => json({ error: 'That item isn’t in this chat, so nothing was sent.', code: 'wrong_item' }, 400)]);
  await press(retry());
  const strip = await until('that it couldn’t', failedNow);
  assert.match(strip.textContent, /your message wasn’t sent/i);
});

test('guard: a message the person writes names no item', async () => {
  await open(CHECK, [goes]);
  await write('It went out, thanks');
  assert.deepEqual(sends.map((s) => [s.prompt, 'waiting_id' in s]), [['It went out, thanks', false]]);
});
