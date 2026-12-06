// Red proof for the "New" sticker expiry (Oleks, Dec 6): on a fresh browser on Dec 6, 2026 the composer's @
// must not show "New" (0.6.9, Nov 4), and the 0.9.21 (Nov 17) home stickers are past 14 days. Test-only: never merge.
import assert from "node:assert/strict";
import test from "node:test";
import { JSDOM } from "jsdom";
import { loadBundled } from "./bundle.mjs";

const dom = new JSDOM("<!doctype html><html><body></body></html>", {
  url: "http://localhost/",
  pretendToBeVisual: true,
});
for (const k of [
  "window",
  "document",
  "navigator",
  "HTMLElement",
  "HTMLButtonElement",
  "Element",
  "Node",
  "Event",
  "KeyboardEvent",
  "MutationObserver",
  "requestAnimationFrame",
  "cancelAnimationFrame",
  "getComputedStyle",
  "CSS",
]) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, {
    value: dom.window[k],
    configurable: true,
    writable: true,
  });
}
const store = new Map();
const ls = {
  getItem: (k) => (store.has(k) ? store.get(k) : null),
  setItem: (k, v) => void store.set(k, String(v)),
  removeItem: (k) => void store.delete(k),
};
Object.defineProperty(globalThis, "localStorage", {
  value: ls,
  configurable: true,
  writable: true,
});
Object.defineProperty(dom.window, "localStorage", {
  value: ls,
  configurable: true,
});
dom.window.matchMedia ??= () => ({
  matches: false,
  addEventListener() {},
  removeEventListener() {},
  addListener() {},
  removeListener() {},
});
globalThis.matchMedia = dom.window.matchMedia;
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
dom.window.ResizeObserver ??= globalThis.ResizeObserver;
globalThis.IntersectionObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
dom.window.HTMLElement.prototype.scrollIntoView ??= function () {};
dom.window.HTMLElement.prototype.scrollTo ??= function () {};

const ui = await loadBundled(`
  import React from 'react';
  import { flushSync } from 'react-dom';
  import { createRoot } from 'react-dom/client';
  import { ChatView } from './src/components/ChatView';
  export * from './src/whatsNew';
  export const mount = (p) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    flushSync(() => root.render(React.createElement(ChatView, p)));
    return { host, unmount: () => root.unmount() };
  };
`);

const DEC6 = new Date(2026, 11, 6, 11, 10).getTime();
ui.setNewClock?.(() => DEC6);

test('fresh browser on Dec 6: no "New" on the composer\'s @', () => {
  const v = ui.mount({
    title: "Dev", subtitle: "Backend", messages: [], streamingText: "", streamingThinking: "", isStreaming: false,
    pendingApprovals: [], onSendMessage: () => {}, onResolveApproval: () => {}, onCancelDiscussion: () => {}, kwants: [], teams: [],
  });
  try {
    assert.equal(!!v.host.querySelector('[data-new-tag="mention"]'), false, 'no New on @');
  } finally {
    v.unmount();
  }
});

test('fresh browser on Dec 6: mention, starters, home-team and home-assistant are not new; dev-map still is', () => {
  for (const id of ["mention", "starters", "home-team", "home-assistant"]) assert.equal(ui.isNewThing(id, ls, DEC6), false, id);
  assert.equal(ui.isNewThing("dev-map", ls, DEC6), true);
});
