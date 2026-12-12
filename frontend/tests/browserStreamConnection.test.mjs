// #1666: the browser stream's WebSocket (useBrowserStream) connects, says when it drops, reconnects
// with a growing wait, and stops for good when the view goes away.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}

const sockets = [];
class FakeWebSocket {
  static OPEN = 1;
  constructor(url) {
    this.url = url;
    this.readyState = 0;
    this.sent = [];
    sockets.push(this);
  }
  send(text) {
    this.sent.push(JSON.parse(text));
  }
  close() {
    this.readyState = 3;
  }
}
g.WebSocket = g.window.WebSocket = FakeWebSocket;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { useBrowserStream } from './src/useBrowserStream';
`);
const settle = async () => {
  for (let i = 0; i < 10; i++) await new Promise((r) => setTimeout(r, 0));
};
/** Waits for `ok()` up to `ms`, never longer: a deadline, not a fixed sleep. */
const until = async (ok, ms) => {
  for (const end = Date.now() + ms; !ok() && Date.now() < end; ) await new Promise((r) => setTimeout(r, 20));
  return ok();
};

function mount(id, visible, page) {
  const seen = { current: null };
  function Probe() {
    seen.current = m.useBrowserStream(id, visible, page);
    return null;
  }
  const root = m.createRoot(document.createElement('div'));
  m.flushSync(() => root.render(m.React.createElement(Probe)));
  return { seen, unmount: () => m.flushSync(() => root.unmount()) };
}

test('connects to the bot’s stream, says when it drops, and reconnects', async () => {
  sockets.length = 0;
  const v = mount('k1', true, 'team#bot#chat');
  await settle();
  assert.equal(sockets.length, 1);
  assert.equal(sockets[0].url, 'ws://localhost/api/sandbox/k1/stream?page=team%23bot%23chat', 'the page key is encoded');
  sockets[0].readyState = 1;
  sockets[0].onopen?.();
  await settle();
  assert.equal(v.seen.current.error, null);

  sockets[0].onclose?.();
  await settle();
  assert.equal(v.seen.current.error, 'Browser disconnected. Reconnecting…');
  assert.equal(v.seen.current.connected, false);
  assert.ok(await until(() => sockets.length === 2, 3000), 'a new socket after about a second');

  // The wait grows: the second drop waits about two seconds, not one
  const dropped = Date.now();
  sockets[1].onclose?.();
  assert.ok(await until(() => sockets.length === 3, 4000), 'reconnected again');
  assert.ok(Date.now() - dropped >= 1500, `waited ${Date.now() - dropped} ms`);
  v.unmount();
});

test('an action while reconnecting says so instead of being lost; leaving stops it for good', async () => {
  sockets.length = 0;
  const v = mount('k2', true);
  await settle();
  const ws = sockets[0];
  ws.readyState = 3;
  ws.onclose?.();
  await settle();
  m.flushSync(() => v.seen.current.send({ action: 'mouse', type: 'down', x: 1, y: 1 }, true));
  await settle();
  assert.equal(v.seen.current.error, 'Browser is reconnecting. Try again when connected.');
  assert.deepEqual(ws.sent, [], 'nothing sent on a closed socket');

  v.unmount();
  assert.equal(ws.readyState, 3);
  await new Promise((r) => setTimeout(r, 1300));
  assert.equal(sockets.length, 1, 'no reconnect after the view is gone');
});

test('no socket for the default space or a hidden view', async () => {
  sockets.length = 0;
  for (const [id, visible] of [['default', true], ['k3', false], [undefined, true]]) {
    const v = mount(id, visible);
    await settle();
    v.unmount();
  }
  assert.equal(sockets.length, 0);
});
