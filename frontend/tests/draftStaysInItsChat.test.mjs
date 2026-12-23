// draft-stays-in-its-chat (autonomy/draft-stays-in-its-chat/brief.md): a half-typed message and its files stay in the
// chat they were typed in. The real ChatView in jsdom, driven the way App.tsx drives it: one instance whose contextKey
// changes on a switch, unmounted when another page takes its place. Uploads go to a made-up XMLHttpRequest the test
// answers by hand. Made-up words only; no network.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'KeyboardEvent', 'MouseEvent', 'FocusEvent', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'CSS']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const stored = [];
const ls = { getItem: () => null, setItem: (k, v) => stored.push(`${k}=${v}`), removeItem: () => {} };
Object.defineProperty(globalThis, 'localStorage', { value: ls, configurable: true, writable: true });
Object.defineProperty(dom.window, 'localStorage', { value: ls, configurable: true });
dom.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
globalThis.ResizeObserver ??= class { observe() {} unobserve() {} disconnect() {} };
dom.window.ResizeObserver ??= globalThis.ResizeObserver;
globalThis.IntersectionObserver ??= class { observe() {} unobserve() {} disconnect() {} };
dom.window.HTMLElement.prototype.scrollIntoView ??= function () {};
dom.window.HTMLElement.prototype.scrollTo ??= function () {};
// jsdom lays nothing out: the box is 20 px a line, so a restored draft's height can be read.
Object.defineProperty(dom.window.HTMLTextAreaElement.prototype, 'scrollHeight', { configurable: true, get() { return 20 * this.value.split('\n').length; } });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
globalThis.fetch = async (url) => ({
  ok: true,
  status: 200,
  json: async () => (String(url).startsWith('/api/auth/status') ? { auth_required: true, authenticated: true } : []),
});
dom.window.fetch = globalThis.fetch; // the sign-in gate wraps it as it loads

/** Every upload under way, newest last; the test answers it with `finish` or `refuse`. */
const uploads = [];
globalThis.XMLHttpRequest = dom.window.XMLHttpRequest = class {
  upload = {};
  open(_method, url) {
    this.name = new URL(url, 'http://localhost').searchParams.get('name');
  }
  setRequestHeader() {}
  send() {
    uploads.push(this);
  }
  abort() {
    this.aborted = true;
    this.onabort?.();
  }
  finish(id = `att-${this.name}`) {
    this.status = 201;
    this.responseText = JSON.stringify({ id, name: this.name, mime: 'text/plain', size: 5 });
    this.onload();
  }
  refuse() {
    this.status = 500; // the kind Retry can help with, and that is not retried by itself
    this.responseText = JSON.stringify({ error: 'Something broke.' });
    this.onload();
  }
};

const ui = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { ChatView } from './src/components/ChatView';
  import { AuthGate, useAuth } from './src/components/AuthGate';
  export const mount = (p, strict = false) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    const el = (q) => (strict ? React.createElement(React.StrictMode, null, React.createElement(ChatView, q)) : React.createElement(ChatView, q));
    const render = (q) => flushSync(() => root.render(el(q)));
    render(p);
    return { host, render, unmount: () => { flushSync(() => root.unmount()); host.remove(); } };
  };
  // The chat behind the real sign-in gate, with the app's own way out
  let auth;
  const Behind = (q) => ((auth = useAuth()), React.createElement(ChatView, q));
  export const mountGated = (p) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    flushSync(() => root.render(React.createElement(AuthGate, null, React.createElement(Behind, p))));
    return { host, signOut: () => auth.signOut(), unmount: () => { flushSync(() => root.unmount()); host.remove(); } };
  };
  export const act = (fn) => flushSync(fn);
  export const h = React.createElement;
`);

const settle = async (n = 10) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};

// Each test has its own pair of chats, so none leans on what another left behind.
let pair = 0;
const chats = () => {
  pair += 1;
  return [`writer-${pair}`, `coder-${pair}`];
};
const at = (chat, extra = {}) => ({
  title: chat.startsWith('writer') ? 'Writer' : 'Coder',
  subtitle: '',
  spaceId: 'spc_one',
  contextKey: chat,
  messages: [{ id: `m-${chat}`, sender_role: 'user', sender_id: 'PlayerHero', text: 'Hello', created_at: '2026-12-22T06:00:00Z' }],
  isStreaming: false,
  pendingApprovals: [],
  onSendMessage: () => {},
  onResolveApproval: () => {},
  onReact: async () => ({ ok: true }),
  kwants: [{ id: 'k-writer', name: 'Writer' }, { id: 'k-coder', name: 'Coder' }],
  teams: [],
  ...extra,
});
const box = (v) => v.host.querySelector('textarea[data-composer]');
const typeInto = (v, value) =>
  ui.act(() => {
    Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set.call(box(v), value);
    box(v).dispatchEvent(new window.Event('input', { bubbles: true }));
  });
const enter = (v) => ui.act(() => box(v).dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })));
const click = (el) => ui.act(() => el.dispatchEvent(new window.MouseEvent('click', { bubbles: true })));
const attach = (v, name) => {
  const input = v.host.querySelector('input[type="file"]');
  Object.defineProperty(input, 'files', { configurable: true, value: [new File(['hello'], name, { type: 'text/plain' })] });
  ui.act(() => input.dispatchEvent(new window.Event('change', { bubbles: true })));
  return uploads.at(-1);
};
const form = (v) => v.host.querySelector('[data-composer-form]') ?? box(v).closest('form');
const hasFile = (v, name) => form(v).textContent.includes(name) || !!form(v).querySelector(`[aria-label*="${name}"], [title*="${name}"]`);
const button = (v, re) => [...form(v).querySelectorAll('button')].find((b) => re.test(b.getAttribute('aria-label') ?? b.textContent ?? ''));
/** A send that answers when the test says so. */
const slowSend = () => {
  const sent = [];
  let answer;
  const onSendMessage = (text, files) => {
    sent.push({ text, files: files.map((f) => f.id) });
    return new Promise((r) => (answer = r));
  };
  return { sent, onSendMessage, answer: (r) => answer(r) };
};

test('words typed in one chat stay there: the next chat opens empty, and they are back on return', async () => {
  const [a, b] = chats();
  const v = ui.mount(at(a));
  typeInto(v, 'Draft for Writer');
  v.render(at(b));
  assert.equal(box(v).value, '', 'Coder’s box is empty');
  typeInto(v, 'Words for Coder');
  v.render(at(a));
  assert.equal(box(v).value, 'Draft for Writer');
  v.render(at(b));
  assert.equal(box(v).value, 'Words for Coder', 'each chat has its own');
  v.unmount();
});

test('a file stays with its chat, and can still be removed after the round trip', async () => {
  const [a, b] = chats();
  const v = ui.mount(at(a));
  attach(v, 'plan.txt').finish();
  await settle();
  assert.ok(hasFile(v, 'plan.txt'));
  v.render(at(b));
  assert.ok(!hasFile(v, 'plan.txt'), 'no chip in Coder');
  v.render(at(a));
  assert.ok(hasFile(v, 'plan.txt'), 'the chip is still in Writer');
  click(button(v, /^Remove/));
  assert.ok(!hasFile(v, 'plan.txt'));
  v.unmount();
});

test('leaving for another page and coming back keeps the words', async () => {
  const [a] = chats();
  const first = ui.mount(at(a));
  typeInto(first, 'Half a thought');
  first.unmount();
  const again = ui.mount(at(a));
  assert.equal(box(again).value, 'Half a thought');
  again.unmount();
});

test('the box fits the restored text, and shrinks back for an empty chat', async () => {
  const [a, b] = chats();
  const v = ui.mount(at(a));
  typeInto(v, 'one\ntwo\nthree');
  assert.equal(box(v).style.height, '60px');
  v.render(at(b));
  assert.notEqual(box(v).style.height, '60px', 'Coder’s empty box is one line');
  v.render(at(a));
  assert.equal(box(v).value, 'one\ntwo\nthree');
  assert.equal(box(v).style.height, '60px');
  v.unmount();
});

test('an upload that finishes while another chat is open lands in its own chat, ready to send', async () => {
  const [a, b] = chats();
  const s = slowSend();
  const v = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  const up = attach(v, 'notes.txt');
  v.render(at(b, { onSendMessage: s.onSendMessage }));
  up.finish('att-notes');
  await settle();
  assert.ok(!hasFile(v, 'notes.txt'), 'no chip in Coder');
  enter(v);
  assert.deepEqual(s.sent, [], 'and nothing for Enter to send there');
  v.render(at(a, { onSendMessage: s.onSendMessage }));
  assert.ok(hasFile(v, 'notes.txt'));
  enter(v);
  assert.deepEqual(s.sent, [{ text: '', files: ['att-notes'] }], 'done, so Enter sends it');
  v.unmount();
});

test('an upload that fails while its chat is off the page shows Retry on return, and Retry works', async () => {
  const [a] = chats();
  const first = ui.mount(at(a));
  const up = attach(first, 'photo.txt');
  first.unmount();
  up.refuse();
  await settle();
  const v = ui.mount(at(a));
  assert.ok(hasFile(v, 'photo.txt'));
  click(button(v, /^Retry/));
  assert.notEqual(uploads.at(-1), up, 'it uploads again');
  uploads.at(-1).finish();
  await settle();
  assert.ok(!button(v, /^Retry/), 'and this time it is ready');
  click(button(v, /^Remove/));
  assert.ok(!hasFile(v, 'photo.txt'));
  v.unmount();
});

test('a send that fails after a switch gives the words and the file back to their own chat', async () => {
  const [a, b] = chats();
  const s = slowSend();
  const v = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  attach(v, 'brief.txt').finish();
  await settle();
  typeInto(v, 'Please read this');
  enter(v);
  assert.equal(s.sent.length, 1);
  assert.equal(box(v).value, '');
  v.render(at(b, { onSendMessage: s.onSendMessage }));
  s.answer(false);
  await settle();
  assert.equal(box(v).value, '', 'Coder’s box is untouched');
  assert.ok(!hasFile(v, 'brief.txt'));
  v.render(at(a, { onSendMessage: s.onSendMessage }));
  assert.equal(box(v).value, 'Please read this');
  assert.ok(hasFile(v, 'brief.txt'));
  v.unmount();
});

test('a send that fails after leaving the page is back in its chat', async () => {
  const [a] = chats();
  const s = slowSend();
  const first = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  typeInto(first, 'line one\nline two');
  enter(first);
  first.unmount();
  const v = ui.mount(at(a));
  assert.equal(box(v).value, '', 'sent, so empty');
  s.answer(false);
  await settle();
  assert.equal(box(v).value, 'line one\nline two');
  assert.equal(box(v).style.height, '40px', 'at its full height');
  v.unmount();
});

test('a failed send never writes over something new typed in its chat', async () => {
  const [a, b] = chats();
  const s = slowSend();
  const v = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  attach(v, 'old.txt').finish();
  await settle();
  typeInto(v, 'first try');
  enter(v);
  typeInto(v, 'something new');
  v.render(at(b));
  s.answer(false);
  await settle();
  assert.equal(box(v).value, '');
  v.render(at(a));
  assert.equal(box(v).value, 'something new');
  assert.ok(!hasFile(v, 'old.txt'), 'and the old file does not join the new words');
  v.unmount();
});

test('a send that fails after leaving the page never adds its file to new words typed since', async () => {
  const [a] = chats();
  const s = slowSend();
  const first = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  attach(first, 'old.txt').finish();
  await settle();
  typeInto(first, 'first try');
  enter(first);
  first.unmount();
  const v = ui.mount(at(a));
  typeInto(v, 'something new');
  s.answer(false);
  await settle();
  assert.equal(box(v).value, 'something new');
  assert.ok(!hasFile(v, 'old.txt'));
  v.unmount();
});

test('an idea stays an idea: it comes back as /idea in its own chat, and a message as a message', async () => {
  const [a, b] = chats();
  const s = slowSend();
  const v = ui.mount(at(a, { onSendMessage: s.onSendMessage }));
  typeInto(v, '/idea a jar for loose ends');
  v.render(at(b, { onSendMessage: s.onSendMessage }));
  typeInto(v, 'a plain message');
  v.render(at(a, { onSendMessage: s.onSendMessage }));
  assert.equal(box(v).value, '/idea a jar for loose ends');
  // Dropped in the jar, then the jar says no while Coder is open
  enter(v);
  assert.equal(s.sent.at(-1).text, '/idea a jar for loose ends');
  v.render(at(b));
  assert.equal(box(v).value, 'a plain message');
  s.answer('The idea jar didn’t answer.');
  await settle();
  assert.equal(box(v).value, 'a plain message', 'the idea never lands in Coder');
  v.render(at(a));
  assert.equal(box(v).value, '/idea a jar for loose ends');
  v.unmount();
});

test('two spaces with the same chat key don’t share a draft', async () => {
  const [a] = chats();
  const one = ui.mount(at(a));
  typeInto(one, 'only in space one');
  one.unmount();
  const two = ui.mount(at(a, { spaceId: 'spc_two' }));
  assert.equal(box(two).value, '');
  two.unmount();
});

test('a sent message is gone: leave and come back, and the box is empty', async () => {
  const [a, b] = chats();
  const sent = [];
  const extra = { onSendMessage: (t) => (sent.push(t), Promise.resolve(true)) };
  const v = ui.mount(at(a, extra));
  typeInto(v, 'Send this one');
  enter(v);
  await settle();
  assert.deepEqual(sent, ['Send this one']);
  v.render(at(b, extra));
  v.render(at(a, extra));
  assert.equal(box(v).value, '');
  v.unmount();
  const again = ui.mount(at(a, extra));
  assert.equal(box(again).value, '');
  again.unmount();
});

test('StrictMode mounts twice: the draft is neither lost nor doubled', async () => {
  const [a] = chats();
  const first = ui.mount(at(a), true);
  await settle();
  typeInto(first, 'once');
  first.unmount();
  const v = ui.mount(at(a), true);
  await settle();
  assert.equal(box(v).value, 'once');
  v.unmount();
});

test('a bot deleted while it had a draft: the words stay readable, Enter sends nothing', async () => {
  const [a, b] = chats();
  const sent = [];
  const extra = { onSendMessage: (t) => void sent.push(t) };
  const v = ui.mount(at(a, extra));
  typeInto(v, 'too late');
  v.render(at(b, extra));
  v.render(at(a, { ...extra, removed: { name: 'Writer' } }));
  assert.equal(box(v).value, 'too late');
  enter(v);
  assert.deepEqual(sent, []);
  v.unmount();
});

test('“Ask about this” fills the chat that is open, not the first one that was', async () => {
  const [a, b] = chats();
  const v = ui.mount(at(a));
  v.render(at(b));
  ui.act(() => window.dispatchEvent(new window.CustomEvent('kwnt:compose-prefill', { detail: { text: 'About B: ' } })));
  assert.equal(box(v).value, 'About B: ');
  v.render(at(a));
  assert.equal(box(v).value, '');
  v.unmount();
});

test('words typed before any chat is open go to the first one that opens', async () => {
  const [a] = chats();
  const v = ui.mount(at('', { title: 'General' }));
  typeInto(v, 'quick start');
  v.render(at(a));
  assert.equal(box(v).value, 'quick start');
  v.unmount();
});

test('signing out forgets every draft, a send still on its way included: the page does not reload by itself', async () => {
  const [a, b] = chats();
  const s = slowSend();
  const other = ui.mount(at(b));
  typeInto(other, 'private words');
  other.unmount();
  const v = ui.mountGated(at(a, { onSendMessage: s.onSendMessage }));
  await settle();
  typeInto(v, 'sent just before');
  enter(v);
  typeInto(v, 'half typed');
  const up = attach(v, 'secret.txt');
  await v.signOut();
  await settle();
  assert.equal(box(v), null, 'the sign-in screen is up');
  assert.ok(up.aborted, 'an upload under way stops');
  s.answer(false);
  await settle();
  v.unmount();
  for (const chat of [a, b]) {
    const next = ui.mount(at(chat));
    assert.equal(box(next).value, '');
    assert.ok(!hasFile(next, 'secret.txt'));
    next.unmount();
  }
});

test('a draft is never written to localStorage', () => {
  assert.ok(!stored.some((s) => /Draft for Writer|Half a thought|only in space one|private words/.test(s)));
});
