// retry-asks-while-a-question-is-open: kwant asked the person to check whether a step went out, and something else
// failed later. That failure's Retry says it is one (`retry: true`); the server answers 409 check_first with the
// question, and the app asks: "Not now" sends nothing, "Send again" sends once, without the field. Real SpaceApp in
// jsdom with a faked server. Made-up words only.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default/b/k1', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'Image', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
// Opens at once: the app reads what waits on the person when it connects. `heldBack`: it never opens, so the app reads
// the chat every 5 seconds instead, here every 20 ms.
let heldBack = false;
const { setTimeout: wait } = g;
g.setTimeout = (fn, ms, ...rest) => wait(fn, heldBack && ms === 5000 ? 20 : ms, ...rest);
class FakeEvents {
  constructor() {
    if (!heldBack) setTimeout(() => this.onopen?.(), 0);
  }
  addEventListener() {}
  removeEventListener() {}
  close() {}
}
g.EventSource = g.window.EventSource = FakeEvents;
g.CSS ??= { escape: (v) => String(v) };

const QUESTION = 'Ann was about to press Send. Check whether it went out, then tell Ann in the chat whether to do it again.';
const at = (i) => new Date(Date.now() - 600_000 + i * 60_000).toISOString();
const row = (i, over) => ({ id: `m${i}`, direct_kwant_id: 'k1', created_at: at(i), ...over });
const failed = JSON.stringify({ kind: 'turn_failed', error: 'The connection dropped.' });
const chat = [
  row(0, { sender_role: 'user', sender_id: 'user', text: 'Post the autumn numbers' }),
  row(1, { sender_role: 'system', sender_id: 'kwnt', text: QUESTION, meta: JSON.stringify({ kind: 'browser_busy_stopped', outward: true }) }),
  row(2, { sender_role: 'kwant', sender_id: 'k1', text: 'The connection dropped.', meta: failed }),
];
const link = { thread_id: null, channel_id: null, direct_kwant_id: 'k1' };
const stopped = { kind: 'stopped', id: 'w1', message_id: 'm2', kwant_id: 'k1', kwant_name: 'Ann', title: 'Ann stopped', summary: 'The connection dropped. Retry sends your message again.', status: 'waiting', timestamp: at(2), link };
let waiting = [];
let question = QUESTION;
let sends = [];
let turnReads = 0;
/** While it is a list, each read of the chat waits in it until the test lets it go. */
let chatReads = null;
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const routes = {
  '/api/kwants': [{ id: 'k1', name: 'Ann', title: 'Analyst', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
  '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: ['k1'], created_at: '' }],
  '/api/teams': [],
  '/api/engines': [{ id: 'claude', kind: 'cli', enabled: true, status: 'ready', ready: true }],
  '/api/automation-discovery': { setting: 'off', daily_cap: 3, blocked_by: [], last_scan_at: null, suggestions: [], stats: {} },
  '/api/channels/k1/messages': chat,
};
g.fetch = g.window.fetch = async (url, init) => {
  const { pathname } = new URL(String(url), 'http://localhost');
  if (pathname === '/api/chat/send') {
    const body = JSON.parse(init.body);
    sends.push(body);
    if (body.retry && question) return json({ error: `Check this first: ${question}`, code: 'check_first', question }, 409);
    return json({ status: 'ok', user_message_id: 'm9' });
  }
  if (pathname === '/api/auth/status') return json({ auth_required: false, authenticated: true });
  if (pathname === '/api/turns') turnReads++;
  if (pathname === '/api/channels/k1/messages' && chatReads) await new Promise((go) => chatReads.push(go));
  if (pathname === '/api/away') return json({ since: at(0), last_seen: at(0), now: at(9), stuck_after_minutes: 30, waiting, finished: [], failed: [], unseen: { total: waiting.length, waiting: waiting.length, failed: 0, finished: 0 } });
  return json(pathname in routes ? routes[pathname] : init?.method === 'PUT' ? {} : []);
};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);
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
const space = { id: 'spc_default', name: 'Default', icon: 'x', color: 'amber', sort: 0, is_default: true, archived_at: null, created_at: '', general_channel_id: 'ch1', counts: { bots: 1, ready_accounts: 1, unread: 0 } };
let unmount = noop;
afterEach(() => {
  unmount();
  heldBack = false;
  chatReads?.forEach((go) => go());
  chatReads = null;
  document.body.replaceChildren();
});
const openChat = async (asks = [], open = QUESTION) => {
  waiting = asks;
  question = open;
  sends = [];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => root.unmount();
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await settle();
};
const $ = (sel) => document.querySelector(sel);
const press = async (el) => {
  el.focus();
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const button = (dialog, name) => [...dialog.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
const dialog = () => $('[role="alertdialog"]');
const bubbles = () => [...document.querySelectorAll('[role="log"] [data-message-id]')].filter((el) => el.getAttribute('data-message-id').startsWith('temp-')).length;

for (const [where, asks, find] of [
  ['the chat', [], () => $('[role="log"] [data-retry]')],
  ['the Needs you strip', [stopped], () => $('[data-strip-action="retry"]')],
]) {
  test(`Retry in ${where} asks first: Not now sends nothing, Send again sends once`, async () => {
    await openChat(asks);
    const retry = await until('Retry', find);
    await press(retry);
    assert.equal(sends.length, 1);
    assert.equal(sends[0].retry, true, 'the send says it is a Retry');
    const box = await until('the question', dialog);
    const words = box.textContent.replace(/\s+/g, ' ');
    assert.ok(words.includes(`Check this first: ${QUESTION}`), words);
    assert.ok(words.includes('If it went out, sending your message again could do it twice.'), words);
    assert.equal(document.activeElement?.textContent.trim(), 'Not now', 'the safe button has focus');
    assert.equal(bubbles(), 0, 'no message of yours in the chat');

    await press(button(box, 'Not now'));
    assert.equal(dialog() === null, true, 'the question closes');
    assert.equal(sends.length, 1, 'Not now sends nothing');
    assert.doesNotMatch(document.body.textContent, /Not sent|wasn’t sent|Sent again|Sent\. This clears/);
    assert.equal(find()?.disabled, false, 'Retry can be pressed again');
    assert.equal(document.activeElement === find(), true, 'and has focus again');

    await press(find());
    await press(button(await until('the question again', dialog), 'Send again'));
    assert.equal(dialog() === null, true);
    assert.equal(sends.length, 3, 'the refused two, and one that goes out');
    assert.equal(sends[2].prompt, 'Post the autumn numbers');
    assert.equal('retry' in sends[2], false, 'as an ordinary send');
  });
}

test('Escape is Not now', async () => {
  await openChat();
  await press(await until('Retry', () => $('[role="log"] [data-retry]')));
  await until('the question', dialog);
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
  assert.equal(dialog() === null, true);
  assert.equal(sends.length, 1);
});

// Without live updates the app reads the chat instead, but not while a message is on its way
test('While the question is open, and after either answer, the chat is still read without live updates', async () => {
  heldBack = true;
  await openChat();
  const stillRead = async (when) => {
    const from = turnReads;
    await until(`reads ${when}`, () => turnReads >= from + 3);
  };
  const retry = () => $('[role="log"] [data-retry]');
  await press(await until('Retry', retry));
  const box = await until('the question', dialog);
  await stillRead('while the question is open');
  await press(button(box, 'Not now'));
  await stillRead('after Not now');
  await press(retry());
  await press(button(await until('the question again', dialog), 'Send again'));
  assert.equal(sends.length, 3);
  await stillRead('after Send again');
});

test('A read of the chat that began before the refused Retry does not bring its message back', async () => {
  heldBack = true;
  await openChat();
  const retry = await until('Retry', () => $('[role="log"] [data-retry]'));
  chatReads = [];
  await until('a read of the chat', () => chatReads.length > 0);
  await press(retry);
  const box = await until('the question', dialog);
  chatReads[0]();
  await settle();
  assert.equal(bubbles(), 0, 'while the question is open');
  await press(button(box, 'Not now'));
  assert.equal(bubbles(), 0, 'after Not now');
});

// A guard, green before the change too
test('with no question open, Retry sends at once and asks nothing', async () => {
  await openChat([], null);
  await press(await until('Retry', () => $('[role="log"] [data-retry]')));
  assert.equal(dialog() === null, true);
  assert.equal(sends.length, 1);
  assert.equal(sends[0].prompt, 'Post the autumn numbers');
});
