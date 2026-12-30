// At the strip's height limit only the ask's text scrolls: the heading and the buttons stay in view.
// jsdom has no layout, so the heights here are made up. Tests named "guard:" hold with and without the change.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'getComputedStyle']) {
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.window.matchMedia = (q) => ({ matches: q.includes('prefers-reduced-motion'), media: q, addEventListener() {}, removeEventListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
`);
const h = m.React.createElement;

// Made-up layout. The strip's limit is `limit` px; its heading, padding and buttons take 84 of them, its text `text` px.
const page = { limit: 288, text: 60 };
const OTHER = 84;
const scrollsY = (el) => el.classList.contains('overflow-y-auto');
const isStrip = (el) => el.matches('[data-needs-you-strip]');
const holdsText = (el) => !!el.querySelector('[data-strip-line]');
const proto = dom.window.HTMLElement.prototype;
const height = (el) => (isStrip(el) ? Math.min(page.limit, page.text + OTHER) : scrollsY(el) ? Math.min(page.text, Math.max(0, page.limit - OTHER)) : page.text);
for (const [k, get] of Object.entries({
  clientHeight: height,
  offsetHeight: height,
  scrollHeight: (el) => (isStrip(el) && scrollsY(el) ? page.text + OTHER : isStrip(el) ? height(el) : page.text),
})) {
  Object.defineProperty(proto, k, { configurable: true, get() { return isStrip(this) || holdsText(this) ? get(this) : 0; } });
}
// The error is the last 50 px of the text. Text starts at y = 30 in the strip, less what is scrolled.
proto.getBoundingClientRect = function () {
  const rect = (top, h) => ({ top, bottom: top + h, height: h, left: 0, right: 300, width: 300, x: 0, y: top });
  if (isStrip(this)) return rect(0, height(this));
  const sc = this.closest('.overflow-y-auto');
  if (this.matches('[data-strip-error]')) return rect(30 + page.text - 50 - (sc?.scrollTop ?? 0), 50);
  return rect(30, holdsText(this) ? height(this) : 0);
};
let movedPage = 0;
proto.scrollIntoView = () => { movedPage += 1; };
test.beforeEach(() => { page.limit = 288; page.text = 60; movedPage = 0; });

const item = (over = {}) => ({ kind: 'stopped', id: 'w1', kwant_id: 'ann', kwant_name: 'Ann', title: 'Ann stopped.', summary: 'Ann stopped.', status: 'open',
  timestamp: '2026-12-26T12:00:00Z', message_id: 'm1', retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: 'ann' }, ...over });
const marked = (over = {}) => item({ check_question: true, summary: 'Check whether it went out.', ...over });

/** The strip on screen; `t` unmounts it at the end. */
function strip(t, asks, props = {}) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  t.after(() => { root.unmount(); host.remove(); });
  const draw = (list) => m.flushSync(() => root.render(h(m.NeedsYouStrip, { asks: list, onAction: () => {}, onDismiss: async () => {}, ...props })));
  draw(asks);
  const q = (s) => host.querySelector(s);
  return {
    q, draw,
    box: () => q('[data-needs-you-strip]'),
    heading: () => q('h2'),
    row: () => q('[data-strip-buttons]'),
    action: () => q('[data-strip-action]'),
    dismiss: () => q('[data-strip-dismiss]'),
    /** The nearest box around the ask's words that scrolls. */
    scroller: () => q('[data-strip-line]').closest('.overflow-y-auto'),
  };
}
/** Until the strip shows its error, however long a busy machine takes. The limit is only for an error that never comes. */
const settle = async (ms = 10_000) => {
  for (const end = Date.now() + ms; !document.querySelector('[data-strip-error]'); await new Promise((r) => setTimeout(r, 5))) {
    assert.ok(Date.now() < end, `the strip showed no error within ${ms / 1000} s`);
  }
};
const tabStops = (s) => [...s.box().querySelectorAll('*')].filter((e) => e.tabIndex >= 0 && !e.disabled);

test('only the text scrolls: the heading and the buttons are outside the scroller', (t) => {
  page.text = 400;
  for (const phone of [false, true]) {
    const s = strip(t, [marked()], { phone });
    const sc = s.scroller();
    assert.ok(sc);
    for (const part of ['[data-strip-kind]', '[data-strip-line]', '[data-strip-hint]']) assert.ok(sc.contains(s.q(part)), part);
    assert.ok(!sc.contains(s.heading()), `heading, phone: ${phone}`);
    assert.ok(!sc.contains(s.row()), `buttons, phone: ${phone}`);
  }
});

test('while the text is longer than its room, the scroller is a Tab stop with a name, and fades at the bottom until the end', (t) => {
  page.text = 400;
  const s = strip(t, [marked()], { phone: true });
  const sc = s.scroller();
  assert.equal(sc.tabIndex, 0);
  assert.equal(sc.getAttribute('role'), 'group');
  assert.equal(sc.getAttribute('aria-label'), 'What Ann needs');
  assert.ok(sc.classList.contains('kw-fade-bottom'));
  assert.equal(sc.dataset.moreBelow, 'true');
  sc.scrollTop = 400 - sc.clientHeight;
  sc.dispatchEvent(new dom.window.Event('scroll'));
  assert.equal(sc.dataset.moreBelow, 'false');
});

test('an ask that comes after the strip was empty: the fade still follows the scrolling', (t) => {
  page.text = 400;
  const s = strip(t, [], { phone: true });
  s.draw([marked()]);
  const sc = s.scroller();
  assert.equal(sc.dataset.moreBelow, 'true');
  sc.scrollTop = 400 - sc.clientHeight;
  sc.dispatchEvent(new dom.window.Event('scroll'));
  assert.equal(sc.dataset.moreBelow, 'false');
});

test('a new error comes into view inside the text, and the chat and the focus stay', async (t) => {
  page.text = 400;
  const s = strip(t, [marked()], { phone: true, onAction: async () => { throw new Error('no'); } });
  // Not on the pressed button: it is off while it sends, and a page takes the focus from a button that is off at its next frame.
  s.dismiss().focus();
  s.action().click();
  await settle();
  const err = s.q('[data-strip-error]');
  assert.ok(err);
  const view = s.scroller().getBoundingClientRect();
  assert.ok(err.getBoundingClientRect().bottom <= view.bottom && err.getBoundingClientRect().top >= view.top);
  assert.equal(s.scroller().scrollTop, 400 - 204);
  assert.equal(movedPage, 0);
  // Not assert.equal: when it fails it prints both elements with the whole page behind them, for a minute, until memory runs out.
  assert.ok(document.activeElement === s.dismiss(), 'the focus stays where it was');
});

test('an error taller than the room for the text shows its start, below the 12 px fade', async (t) => {
  page.text = 400;
  page.limit = OTHER + 46;
  const s = strip(t, [marked()], { phone: true, onAction: async () => { throw new Error('no'); } });
  s.action().click();
  await settle();
  assert.equal(s.q('[data-strip-error]').getBoundingClientRect().top - s.scroller().getBoundingClientRect().top, 12);
});

test('text above the view is marked, so it fades there, and the next ask starts without the mark', (t) => {
  page.text = 400;
  const s = strip(t, [marked(), marked({ id: 'w2', kwant_id: 'ben', kwant_name: 'Ben' })], { phone: true });
  const scrollTo = (top) => { s.scroller().scrollTop = top; s.scroller().dispatchEvent(new dom.window.Event('scroll')); };
  assert.equal(s.scroller().dataset.moreAbove, 'false');
  scrollTo(50);
  assert.equal(s.scroller().dataset.moreAbove, 'true');
  scrollTo(0);
  assert.equal(s.scroller().dataset.moreAbove, 'false');
  scrollTo(50);
  m.flushSync(() => s.q('[aria-label="Next ask"]').click());
  s.scroller().dispatchEvent(new dom.window.Event('scroll'));
  assert.equal(s.scroller().dataset.moreAbove, 'false');
});

test('the next ask starts at the top of its text', (t) => {
  page.text = 400;
  const s = strip(t, [marked(), marked({ id: 'w2', kwant_id: 'ben', kwant_name: 'Ben' })], { phone: true });
  s.scroller().scrollTop = 120;
  m.flushSync(() => s.q('[aria-label="Next ask"]').click());
  assert.equal(s.box().getAttribute('data-needs-you-strip'), 'w2');
  assert.equal(s.scroller().scrollTop, 0);
});

test('phone, something to check first: both buttons are equally wide and the tick keeps its size', (t) => {
  const s = strip(t, [marked()], { phone: true });
  for (const b of [s.dismiss(), s.action()]) {
    assert.ok(b.classList.contains('flex-1') && b.classList.contains('px-2'));
    assert.ok(!b.classList.contains('flex-[1.4]'));
  }
  assert.ok(s.dismiss().querySelector('svg').classList.contains('shrink-0'));
});

test('guard: too little room for two lines of text: the whole strip scrolls, buttons too', (t) => {
  page.text = 200;
  page.limit = 84 + 30;
  const s = strip(t, [marked()], { phone: true });
  assert.equal(s.scroller(), s.box());
  assert.ok(s.scroller().contains(s.row()));
  assert.equal(s.q('[data-strip-line]').closest('[tabindex="0"]'), null);
});

test('guard: a short ask gets no fade, no name and no extra Tab stop', (t) => {
  for (const phone of [false, true]) {
    const s = strip(t, [marked()], { phone });
    assert.equal(s.q('[data-more-below="true"]'), null);
    assert.equal(s.q('[role="group"]'), null);
    const stops = tabStops(s); // not deepEqual: when that fails it prints React's whole tree
    assert.equal(stops.length, 2);
    assert.equal(stops[0], s.dismiss());
    assert.equal(stops[1], s.action());
  }
});

test('guard: other asks keep their button widths, and so does a desktop', (t) => {
  for (const it of [item(), item({ retry: { type: 'continue' } }), item({ check_question: true, retry: { type: 'continue' } })]) {
    const s = strip(t, [it], { phone: true });
    assert.ok(s.dismiss().classList.contains('flex-1') && s.action().classList.contains('flex-[1.4]'));
    for (const b of [s.dismiss(), s.action()]) assert.ok(!b.classList.contains('px-2'));
  }
  const wide = strip(t, [marked()]);
  for (const b of [wide.dismiss(), wide.action()]) assert.doesNotMatch(b.className, /flex-1|flex-\[|px-2/);
});

test('guard: with Stop as a third button, no width is set for a smaller phone alone: there the main button has its own row', (t) => {
  const ui = strip(t, [item()], { phone: true, waitTurn: { bot: 'ben', onStop: () => {} } });
  assert.ok(ui.q('[data-strip-stop]'), 'Stop is there');
  for (const el of [ui.dismiss(), ui.dismiss().querySelector('svg'), ui.action()]) assert.doesNotMatch(el.getAttribute('class'), /max-\[389px\]/);
});
