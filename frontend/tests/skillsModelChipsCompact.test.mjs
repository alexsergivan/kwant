// skills-model-chips-compact: on a phone the Skills and Model chips were drawn 44 px tall next to the 32 px Answers and
// Steps chips, because modern.css's coarse-pointer rule gives every button min-height 44px unless it has data-compact.
// Both chips now carry data-compact on the phone, like the Answers chip; kws-hit keeps the touch area at 44 px or more.
// Desktop keeps no data-compact.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}
const PHONE_QUERY = '(max-width: 767px)'; // src/layout.ts
let phoneNow = false;
dom.window.matchMedia = (q) => ({ matches: phoneNow && q === PHONE_QUERY, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
globalThis.matchMedia = dom.window.matchMedia;
globalThis.fetch = dom.window.fetch = async () => new Response('[]', { status: 200, headers: { 'Content-Type': 'application/json' } });
globalThis.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.Element.prototype.scrollIntoView = dom.window.Element.prototype.scrollIntoView || function () {};

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ChatView } from './src/components/ChatView';
`);
const h = m.React.createElement;
const noop = () => {};
const fay = { id: 'k_fay', name: 'Fay', title: 'Buyer', avatar_sprite: 'fay', is_active: true, preferred_model: 'claude/opus' };
const engines = [{ id: 'claude', name: 'Claude Code', kind: 'cli', status: 'ready', detail: null, version: null, checked_at: null, models: [{ id: 'opus', label: 'Claude Opus (latest)', default: true }] }];
const props = new Proxy(
  { title: 'Fay', subtitle: '', messages: [], pendingApprovals: [], isStreaming: false, kwants: [fay], teams: [], canRun: true, home: { kind: 'bot', bot: fay }, engines, onSetBotModel: noop },
  { get: (t, k) => (k in t ? t[k] : typeof k === 'string' && k.startsWith('on') ? noop : undefined) },
);

/** Mounts the chat at one width and hands the host to `check`. */
const withChat = (phone, check) => {
  localStorage.clear();
  phoneNow = phone;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  try {
    m.flushSync(() => root.render(h(m.ChatView, props)));
    check(host);
  } finally {
    root.unmount();
    host.remove();
    phoneNow = false;
  }
};
// Compare booleans and strings, never DOM nodes: a failing assert would print all of jsdom.
const chips = (host) => ['[data-skills-chip]', '[data-model-chip]'].map((s) => [s, host.querySelector(s)]);

test('phone: the Skills and Model chips carry data-compact, so they are drawn 32 px (h-8) with kws-hit for the touch', () => {
  withChat(true, (host) => {
    for (const [s, chip] of chips(host)) {
      assert.ok(chip, `${s} renders`);
      assert.equal(chip.getAttribute('data-compact'), '', `${s} has data-compact`);
      assert.match(chip.className, /\bkws-hit\b/, `${s} keeps kws-hit`);
      assert.match(chip.className, /\bh-8\b/, `${s} keeps h-8`);
    }
  });
});

test('phone: every h-8 kws-hit button in the composer row is compact, so none is stretched to 44 px', () => {
  withChat(true, (host) => {
    const loose = [...host.querySelectorAll('button.kws-hit.h-8')].filter((b) => !b.hasAttribute('data-compact')).map((b) => b.textContent.trim());
    assert.deepEqual(loose, []);
  });
});

test('desktop: neither chip has data-compact or the phone classes', () => {
  withChat(false, (host) => {
    for (const [s, chip] of chips(host)) {
      assert.ok(chip, `${s} renders`);
      assert.equal(chip.hasAttribute('data-compact'), false, `${s} has no data-compact`);
      assert.doesNotMatch(chip.className, /\bkws-hit\b|\bh-8\b/, `${s} has no phone classes`);
    }
  });
});
