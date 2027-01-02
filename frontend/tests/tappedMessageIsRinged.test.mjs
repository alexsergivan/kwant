// A message is ringed two frames after it is asked for. On a slow computer a second request can land in the same update as
// the end of the first, and then no ring was drawn at all. A browser gets there when a frame falls between React's commit and
// the effects that ask for the ring. Here the frames run by hand, so that order is made, not waited for.
// Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'DOMParser', 'localStorage', 'sessionStorage', 'getComputedStyle', 'MutationObserver']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
let waiting = new Map(), last = 0;
g.requestAnimationFrame = dom.window.requestAnimationFrame = (cb) => { waiting.set(++last, cb); return last; };
g.cancelAnimationFrame = dom.window.cancelAnimationFrame = (id) => { waiting.delete(id); };
/** One frame: everything asked for before it, in one go. React draws what it changed only afterwards. */
const frame = () => { const now = waiting; waiting = new Map(); for (const cb of now.values()) cb(performance.now()); };
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.HTMLElement.prototype.scrollIntoView = function () {};
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.ResizeObserver = dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
if (!g.CSS) g.CSS = { escape: (s) => String(s).replace(/["\\]/g, '\\$&') };

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
`);

const says = (id, sec) => ({ id, sender_role: 'kwant', sender_id: 'Mia', text: `The report ${id} is in the Files tab.`, created_at: `2026-11-19T14:00:0${sec}Z`, tokens_used: 0 });
const messages = [says('a1', 0), says('a2', 2)];
/** Until React is done. It works in turns of setImmediate, so those are counted: on a busy computer 30 ms alone can end before the first of them. */
const settle = async () => {
  await new Promise((r) => setTimeout(r, 30));
  for (let i = 0; i < 50; i++) await new Promise((r) => setImmediate(r));
};

/**
 * ChatView as App drives it: `ask` names a message to land on, and it is cleared once the chat has. `at` runs a frame right
 * 'before' or 'after' the effects of that commit, which are what asks for the ring.
 */
function mount(t) {
  const host = document.body.appendChild(document.createElement('div')), root = m.createRoot(host);
  let id = null, ring = true, frameAt = null;
  const now = (at) => { if (frameAt === at) { frameAt = null; frame(); } };
  // A layout effect runs before every effect of its commit, a parent's effect after its children's.
  const Frames = ({ children }) => { m.React.useLayoutEffect(() => now('before')); m.React.useEffect(() => now('after')); return children; };
  const render = () => root.render(m.React.createElement(Frames, null, m.React.createElement(m.ChatView, {
    title: 'Mia', subtitle: '', messages, streamingText: '', streamingThinking: '', isStreaming: false,
    pendingApprovals: [], onSendMessage() {}, onResolveApproval() {}, kwants: [], teams: [],
    highlightMessageId: id, highlightRing: id != null && ring, onHighlightDone: () => { id = null; render(); },
  })));
  m.flushSync(render);
  t.after(() => { root.unmount(); host.remove(); });
  return {
    ask: (what, { at = null, search = false } = {}) => { id = what; ring = !search; frameAt = at; m.flushSync(render); assert.equal(frameAt, null, 'the frame ran'); },
    rings: () => [...host.querySelectorAll('[data-flash-kind]')].map((e) => `${e.dataset.messageId} ${e.dataset.flashKind}`),
  };
}
const frames = async (n) => { for (let i = 0; i < n; i++) { frame(); await settle(); } };

/** Asks for a ring on a1 and stops right before the frame that would draw it. */
async function almostRinged(t) {
  const chat = mount(t);
  await settle();
  chat.ask('a1');
  await settle();
  await frames(1);
  assert.deepEqual(chat.rings(), [], 'the ring is not drawn yet');
  return chat;
}

test('the same message asked for again in the update that ends the first request: it is ringed', async (t) => {
  const chat = await almostRinged(t);
  chat.ask('a1', { at: 'before' });
  await settle();
  await frames(3);
  assert.deepEqual(chat.rings(), ['a1 ask']);
});

test('a search hit in the update that ends another request for the same message: it gets the ring of the search', async (t) => {
  const chat = await almostRinged(t);
  chat.ask('a1', { at: 'before', search: true });
  await settle();
  await frames(3);
  assert.deepEqual(chat.rings(), ['a1 search']);
});

test('another message asked for right before the first request ends, in the same update: that one is ringed, not the first', async (t) => {
  const chat = await almostRinged(t);
  chat.ask('a2', { at: 'after' });
  await settle();
  assert.deepEqual(chat.rings(), [], 'the first message is not ringed on the way');
  await frames(3);
  assert.deepEqual(chat.rings(), ['a2 ask']);
});

test('guard: one request draws one ring after two frames, and another message asked for later takes it over', async (t) => {
  const chat = await almostRinged(t);
  await frames(1);
  assert.deepEqual(chat.rings(), ['a1 ask']);
  chat.ask('a2');
  await settle();
  assert.deepEqual(chat.rings(), []);
  await frames(2);
  assert.deepEqual(chat.rings(), ['a2 ask']);
});
