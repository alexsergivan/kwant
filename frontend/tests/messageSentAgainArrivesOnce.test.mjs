// A send whose answer is lost isn't a second message. The text it gives back goes out with the same client_message_id
// until it is changed, "already_delivered" counts as sent, and once the chat shows that someone took the message up, the
// "Not sent" line and the box let it go. Real SpaceApp in jsdom with a faked server. Made-up words.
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
// Every upload is taken at once.
let files = 0;
g.XMLHttpRequest = dom.window.XMLHttpRequest = class {
  upload = {};
  open(_method, url) {
    this.name = new URL(url, 'http://localhost').searchParams.get('name');
  }
  setRequestHeader() {}
  abort() {}
  send() {
    this.status = 201;
    this.responseText = JSON.stringify({ id: `file-${++files}`, name: this.name, mime: 'text/plain', size: 5 });
    setTimeout(() => this.onload(), 0);
  }
};
// The app logs a failed send with its error, and that stack is the whole bundle as a data: URL. Keep the message only.
const consoleError = console.error;
console.error = (...a) => consoleError(...a.map((x) => (x instanceof Error ? String(x) : x)));

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { SpaceApp } from './src/App';
`);

const at = (i) => new Date(Date.now() - 600_000 + i * 60_000).toISOString();
const row = (id, sender_role, text, meta = null) => ({ id, direct_kwant_id: 'k1', sender_role, sender_id: sender_role === 'kwant' ? 'k1' : sender_role === 'system' ? 'kwnt' : 'user', text, meta: meta && JSON.stringify(meta), created_at: at(Number(id.slice(1))) });
const TEXT = 'Plan the garden party';
const STOPPED = { kind: 'turn_interrupted', interrupted: true, kwant_id: 'k1', kwant_name: 'Ann' };
const START = [row('m1', 'user', 'Good morning'), row('m2', 'kwant', 'Good morning! What shall we plan?')];

let chat = [];
let waiting = [];
let turns = []; // what runs on the server
let botStatus = []; // what the server says each bot does and holds
let sends = [];
let reads = 0; // how often the chat was read
let keepsIds = true; // the server gives the id back with the message
let answers = []; // what the server says to each send in turn; the last one stays
const json = (b, status = 200) => new Response(JSON.stringify(b), { status, headers: { 'Content-Type': 'application/json' } });
const saved = (body) => row('m5', 'user', body.prompt, keepsIds ? { client_message_id: body.client_message_id } : null);
const turn = (since = new Date().toISOString()) => ({ turn_id: 't1', kwant_id: 'k1', context_id: 'k1', thread_id: null, state: 'running', since });
/** The message is saved and its turn begins, and the connection is gone before the answer. */
const lostAnswer = (body) => {
  chat = [...chat, saved(body)];
  turns = [turn()];
  throw new TypeError('Failed to fetch');
};
/** kwant stops right after saving the message: nobody starts on it. */
const cutOff = (body) => {
  chat = [...chat, saved(body)];
  throw new TypeError('Failed to fetch');
};
/** The connection was gone before the message reached the server. */
const neverArrived = () => {
  throw new TypeError('Failed to fetch');
};
const already = () => json({ status: 'already_delivered', deduped: true, user_message_id: 'm5', pending: false });
const stillPending = () => json({ status: 'already_delivered', deduped: true, user_message_id: 'm5', pending: true });
const goes = (body) => {
  waiting = [];
  chat = [...chat, { ...saved(body), id: 'm9' }];
  return json({ status: 'dispatched', user_message_id: 'm9' });
};
const routes = {
  '/api/kwants': [{ id: 'k1', name: 'Ann', title: 'Planner', persona_prompt: '', avatar_sprite: 'mouse', driver_type: 'claude', preferred_model: '' }],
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
  if (pathname === '/api/health') return json({ status: 'ok', app: 'kwnt', version: '0.12.47' });
  if (pathname === '/api/auth/status') return json({ auth_required: false, authenticated: true });
  if (pathname === '/api/channels/k1/messages') {
    reads += 1;
    return json(chat);
  }
  if (pathname === '/api/turns') return json({ turns });
  if (pathname === '/api/bots/status') return json({ bots: botStatus });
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
const open = async (says, list = START, asks = []) => {
  chat = list;
  sends = [];
  answers = says;
  waiting = asks;
  turns = [];
  botStatus = [];
  keepsIds = true;
  streams.length = 0;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  unmount = () => root.unmount();
  root.render(m.React.createElement(m.SpaceApp, {
    space, spaces: [space], initialTarget: { botId: 'k1' }, onSwitchSpace: noop, onCreateSpace: noop, onOpenArchived: noop,
    onSpacesChanged: noop, onSpaceArchived: noop, onChatChange: noop,
  }));
  await until('the chat', () => document.querySelector(`[data-message-id="${list.at(-1).id}"]`));
  await settle();
  // The box outlives a page (its draft is kept per chat): each test starts with an empty one.
  if (box().value) await type('');
};
const box = () => document.querySelector('textarea[data-composer]');
const type = async (text) => {
  Object.getOwnPropertyDescriptor(dom.window.HTMLTextAreaElement.prototype, 'value').set.call(box(), text);
  box().dispatchEvent(new Event('input', { bubbles: true }));
  await settle();
};
const enter = async () => {
  box().focus();
  box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', bubbles: true, cancelable: true }));
  await settle();
};
const press = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};
const labelled = (name) => [...document.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === name);
const attach = async (name) => {
  const input = document.querySelector('[data-composer-form] input[type="file"]');
  Object.defineProperty(input, 'files', { configurable: true, value: [new File(['hello'], name, { type: 'text/plain' })] });
  input.dispatchEvent(new Event('change', { bubbles: true }));
  await settle();
};
const notSent = () => /Not sent/.test(document.body.textContent);
const sendAgain = () => [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Send again');
const bubbles = (text = TEXT) => [...document.querySelectorAll('[data-message-id]')].filter((e) => e.textContent.includes(text)).length;
const ids = () => sends.map((s) => s.client_message_id);
/** The connection comes back: the live stream drops and opens again, which reads the chat once more. */
const comesBack = async () => {
  const before = reads;
  const was = streams.length;
  streams.at(-1).onerror();
  await settle();
  if (streams.length === was) streams.at(-1).onopen?.();
  await until('the chat read again', () => reads > before);
  await settle();
};
const event = async (type, data) => {
  streams.at(-1).onmessage({ data: JSON.stringify({ type, data }) });
  await settle();
};
const live = (message) => event('MessageAdded', { message });
const begins = () => event('turn_started', { turn_id: 't1', kwant_id: 'k1', context_id: 'k1', thread_id: null });
const holding = (id) => ({ kwant_id: 'k1', status: 'stuck', reason_code: 'stalled_gave_up', held: [{ kind: 'message', id, context_id: 'k1' }] });
const holds = (id) => event('bot_status', { kwant_id: 'k1', status: holding(id) });
const failOnce = async (text = TEXT) => {
  await type(text);
  await enter();
  await until('the “Not sent” line', notSent);
  assert.equal(box().value, text, 'the text is back in the box');
};
const sameId = () => {
  assert.equal(ids().length, 2);
  assert.match(ids()[0], /^[\w.:-]{16,100}$/);
  assert.equal(ids()[1], ids()[0]);
};
const newId = () => {
  assert.equal(ids().length, 2);
  for (const id of ids()) assert.match(id, /^[\w.:-]{16,100}$/);
  assert.notEqual(ids()[1], ids()[0]);
};

test('the answer is lost and the person sends again: the same id goes out, one bubble, no “Not sent”', async () => {
  await open([lostAnswer, already]);
  await failOnce();
  await press(sendAgain());
  sameId();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
});

test('the same with Enter, and on a server that doesn’t give the id back', async () => {
  await open([lostAnswer, already]);
  keepsIds = false;
  await failOnce();
  await enter();
  sameId();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
});

test('a message that never arrived goes out with its first id', async () => {
  await open([neverArrived, goes]);
  await failOnce();
  await enter();
  sameId();
  assert.equal(notSent(), false);
});

test('text edited first: a new id, also when the edit is taken back', async () => {
  await open([neverArrived, goes]);
  await failOnce();
  await type(`${TEXT} on Sunday`);
  await enter();
  newId();
  unmount();
  document.body.replaceChildren();
  await open([neverArrived, goes]);
  await failOnce();
  await type(`${TEXT}!`);
  await type(TEXT);
  await enter();
  newId();
});

test('a file: unchanged keeps the id, one more file makes a new one', async () => {
  await open([neverArrived, neverArrived, goes]);
  await attach('guests.txt');
  await failOnce();
  await enter();
  sameId();
  assert.deepEqual(sends[0].attachment_ids, sends[1].attachment_ids);
  await until('the text back', () => box().value === TEXT);
  await attach('menu.txt');
  await enter();
  assert.equal(sends[2].attachment_ids.length, 2);
  assert.notEqual(ids()[2], ids()[0]);
});

test('a reply: the same target keeps the id, without it the message is a new one', async () => {
  await open([neverArrived, neverArrived, goes]);
  await press(labelled('Reply to Ann'));
  await failOnce();
  await enter();
  sameId();
  assert.deepEqual(sends.map((s) => s.reply_to_message_id), ['m2', 'm2']);
  await until('the text back', () => box().value === TEXT);
  await press(labelled('Cancel reply'));
  await enter();
  assert.equal(sends[2].reply_to_message_id, undefined);
  assert.notEqual(ids()[2], ids()[0]);
});

test('two messages with the same words, both sent on purpose, have two ids', async () => {
  await open([goes, goes]);
  await type(TEXT);
  await enter();
  await type(TEXT);
  await enter();
  newId();
});

test('Retry on a stopped reply gets a new id each time', async () => {
  const ask = { kind: 'stopped', id: 'w1', message_id: 'm3', kwant_id: 'k1', kwant_name: 'Ann', title: 'Ann stopped', summary: 'Ann stopped', status: 'open', timestamp: at(3), retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: 'k1' } };
  const list = [row('m1', 'user', TEXT, { client_message_id: 'the-first-send-of-it' }), row('m2', 'kwant', 'On it.'), row('m3', 'system', 'Ann stopped', STOPPED)];
  await open([() => json({ error: 'Something broke.' }, 500), goes], list, [ask]);
  const retry = () => document.querySelector('[data-strip-action="retry"]');
  await press(await until('Retry', retry));
  await press(await until('Retry again', () => [...document.querySelectorAll('[data-strip-state="error"] button, [data-strip-action="retry"]')].find((b) => /again|retry/i.test(b.textContent))));
  newId();
  assert.ok(!ids().includes('the-first-send-of-it'));
  assert.deepEqual(sends.map((s) => s.prompt), [TEXT, TEXT]);
});

test('the connection returns and the message is being worked on: the line goes, the box is empty, nothing is sent', async () => {
  await open([lostAnswer]);
  await failOnce();
  await comesBack();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
  assert.equal(sends.length, 1);
});

test('the same with a file and a reply: both leave the box too', async () => {
  await open([lostAnswer]);
  await attach('guests.txt');
  await press(labelled('Reply to Ann'));
  await failOnce();
  assert.ok(labelled('Cancel reply'));
  await comesBack();
  assert.equal(box().value, '');
  assert.equal(labelled('Cancel reply'), undefined);
  assert.doesNotMatch(document.querySelector('[data-composer-form]').textContent, /guests\.txt/);
});

test('the person typed something else meanwhile: the line goes, their words stay', async () => {
  await open([lostAnswer]);
  await failOnce();
  await type('Order the cake');
  await comesBack();
  assert.equal(notSent(), false);
  assert.equal(box().value, 'Order the cake');
});

test('the message came over the live stream before its answer was lost: nothing says “Not sent”', async () => {
  let drop;
  await open([(body) => new Promise((_, no) => ((chat = [...chat, saved(body)]), (drop = () => no(new TypeError('Failed to fetch')))))]);
  await type(TEXT);
  await enter();
  await live(chat.at(-1));
  await begins();
  drop();
  await settle();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
});

test('the first try isn’t saved yet: the text stays with the same id, and goes when the message shows up', async () => {
  await open([neverArrived, stillPending]);
  await failOnce();
  await enter();
  await until('the line again', notSent);
  sameId();
  assert.equal(bubbles(), 0, 'no bubble for a message nobody has');
  assert.equal(box().value, TEXT);
  await live(saved(sends[0]));
  await begins();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
});

test('saved, but kwant answered with an error: line and text stay, and the next try starts that same message', async () => {
  const error = (body) => {
    chat = [...chat, saved(body)];
    return json({ error: 'Something broke.' }, 500);
  };
  await open([error, () => json({ status: 'dispatched', user_message_id: 'm5' })]);
  await failOnce();
  await comesBack();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), true, 'nobody started on it yet');
  assert.equal(box().value, TEXT);
  await enter();
  sameId();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
});

test('a gateway’s 502 is a lost answer: the line and the text go once the message is being worked on', async () => {
  await open([(body) => ((chat = [...chat, saved(body)]), (turns = [turn()]), json({}, 502))]);
  await type(TEXT);
  await enter();
  await until('the text back', () => box().value === TEXT);
  await comesBack();
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), false);
  assert.equal(box().value, '');
});

for (const [name, answer] of [
  ['starts it', { status: 'dispatched', user_message_id: 'm5' }],
  ['holds it for its bot', { status: 'held', user_message_id: 'm5', held: { kwant_id: 'k1', kwant_name: 'Ann', reason_code: 'stuck' } }],
]) {
  test(`kwant stopped right after saving it: line and text stay, and the next try ${name}, in one bubble`, async () => {
    await open([cutOff, () => json(answer)]);
    await failOnce();
    await comesBack();
    assert.equal(bubbles(), 1);
    assert.equal(notSent(), true, 'nobody started on it');
    assert.equal(box().value, TEXT);
    assert.equal(sends.length, 1, 'nothing is sent by itself');
    await press(sendAgain());
    sameId();
    assert.equal(bubbles(), 1);
    assert.equal(notSent(), false);
    assert.equal(box().value, '');
  });
}

test('saved, and taken up a moment later: line and text go together, on a turn, a reply or a held message', async () => {
  for (const takesUp of [begins, () => holds('m5'), () => live(row('m6', 'kwant', 'Here is a plan.'))]) {
    await open([cutOff]);
    await failOnce();
    await comesBack();
    assert.deepEqual([notSent(), box().value], [true, TEXT]);
    await takesUp();
    assert.deepEqual([notSent(), box().value, bubbles(), sends.length], [false, '', 1, 1]);
    unmount();
    document.body.replaceChildren();
  }
});

test('work that already ran before the message, or a held other message, doesn’t count: line and text stay', async () => {
  await open([(body) => ((turns = [turn(at(4))]), cutOff(body))]);
  await failOnce();
  await comesBack();
  await holds('m1');
  assert.equal(bubbles(), 1);
  assert.equal(notSent(), true);
  assert.equal(box().value, TEXT);
  await enter();
  sameId();
});

test('held while the connection was gone: line and text go once it returns', async () => {
  await open([(body) => ((botStatus = [holding('m5')]), cutOff(body))]);
  await failOnce();
  await comesBack();
  assert.deepEqual([notSent(), box().value, bubbles(), sends.length], [false, '', 1, 1]);
});

test('the reply target changed after the failure: the text stays, as a new message', async () => {
  for (const [first, change] of [[noop, 'Reply to Ann'], [() => press(labelled('Reply to Ann')), 'Cancel reply']]) {
    await open([lostAnswer, goes]);
    await first();
    await failOnce();
    await press(labelled(change));
    await comesBack();
    assert.deepEqual([notSent(), box().value, bubbles()], [false, TEXT, 1]);
    assert.equal(!!labelled('Cancel reply'), change === 'Reply to Ann');
    await enter();
    newId();
    unmount();
    document.body.replaceChildren();
  }
});

test('an error first, then the next try arrives but its answer is lost: line and text go', async () => {
  for (const [status, first] of [[429, noop], [500, (body) => (chat = [...chat, saved(body)])]]) {
    await open([(body) => (first(body), json({ error: 'Something broke.' }, status)), (body) => {
      if (status === 429) chat = [...chat, saved(body)];
      turns = [turn()];
      throw new TypeError('Failed to fetch');
    }]);
    await failOnce();
    await enter();
    await until('the line again', notSent);
    sameId();
    await comesBack();
    assert.deepEqual([notSent(), box().value, bubbles()], [false, '', 1]);
    unmount();
    document.body.replaceChildren();
  }
});

const CAKE = 'And order the cake';
/** Two messages go out, the second as a reply, and both lose their answer; `order` is who fails first. */
const twoLost = async (order, then = []) => {
  const drops = [];
  const hangs = () => new Promise((_, no) => drops.push(() => no(new TypeError('Failed to fetch'))));
  await open([hangs, hangs, ...then]);
  await type(TEXT);
  await enter();
  await press(labelled('Reply to Ann'));
  await type(CAKE);
  await enter();
  assert.equal(drops.length, 2, 'both went out');
  for (const i of order) {
    drops[i]();
    await settle();
  }
};
const inBox = () => [notSent(), box().value, !!labelled('Cancel reply')];

for (const [name, order] of [['the first', [0, 1]], ['the second', [1, 0]]]) {
  test(`two messages lost at once, ${name} fails first: the one that didn’t arrive stays, with its line, reply and id`, async () => {
    for (const [arrived, left] of [[0, [true, CAKE, true]], [1, [true, TEXT, false]]]) {
      await twoLost(order, [goes]);
      chat = [...chat, saved(sends[arrived])];
      turns = [turn()];
      await comesBack();
      assert.deepEqual(inBox(), left);
      await press(sendAgain());
      assert.equal(sends.length, 3);
      assert.match(ids()[2], /^[\w.:-]{16,100}$/);
      assert.deepEqual([ids()[2], sends[2].prompt, sends[2].reply_to_message_id], [ids()[1 - arrived], left[1], left[2] ? 'm2' : undefined]);
      assert.deepEqual(inBox(), [false, '', false]);
      unmount();
      document.body.replaceChildren();
    }
  });
}

test('two messages lost at once and neither arrived: each goes out again with its own id, one tap each', async () => {
  await twoLost([0, 1], [goes, (body) => ((chat = [...chat, { ...saved(body), id: 'm8' }]), json({ status: 'dispatched', user_message_id: 'm8' }))]);
  assert.deepEqual(inBox(), [true, TEXT, false]);
  await press(sendAgain());
  assert.deepEqual(inBox(), [true, CAKE, true], 'the second one’s turn');
  assert.equal(sends.length, 3, 'it waits for the person');
  await press(sendAgain());
  assert.deepEqual(inBox(), [false, '', false]);
  assert.match(ids()[0], /^[\w.:-]{16,100}$/);
  assert.deepEqual(ids().slice(2), ids().slice(0, 2));
  assert.deepEqual([bubbles(), bubbles(CAKE)], [1, 1]);
});

test('guard: the connection returns without the message: the line and the text stay, and nothing is sent by itself', async () => {
  await open([neverArrived]);
  await failOnce();
  await comesBack();
  assert.equal(bubbles(), 0);
  assert.equal(notSent(), true);
  assert.equal(box().value, TEXT);
  assert.equal(sends.length, 1);
});

test('guard: someone else’s message with the same words doesn’t empty the box', async () => {
  await open([neverArrived]);
  await failOnce();
  chat = [...chat, row('m5', 'user', TEXT)];
  await comesBack();
  assert.equal(notSent(), true);
  assert.equal(box().value, TEXT);
});
