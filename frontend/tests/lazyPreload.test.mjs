// lazy-preload (autonomy/lazy-preload/brief.md): a panel whose chunk was fetched early renders on its first open
// without suspending (React 19 would hold the reveal ~300 ms), data-preload openers warm it, and Save-Data skips the
// idle warm-up.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;

const m = await loadBundled(`
  export * as lp from './src/lazyPreload';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { createElement, Suspense } from 'react';
`);
const h = m.createElement;
const tick = () => new Promise((r) => setTimeout(r, 0));

test('a preloaded panel renders on its first open with no fallback', async () => {
  let loads = 0;
  const Hello = ({ who }) => h('p', { 'data-hello': '' }, `hi ${who}`);
  const P = m.lp.lazyPreload('t-hello', async () => (loads++, { default: Hello }));
  await P.preload();
  await P.preload();
  assert.equal(loads, 1, 'fetched once');
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.Suspense, { fallback: h('i', { 'data-fallback': '' }) }, h(P, { who: 'Ada' }))));
  assert.equal(host.querySelector('[data-fallback]'), null);
  assert.equal(host.querySelector('[data-hello]')?.textContent, 'hi Ada');
  root.unmount();
  host.remove();
});

test('a panel not preloaded still loads through Suspense', async () => {
  const Late = () => h('p', { 'data-late': '' }, 'late');
  const P = m.lp.lazyPreload('t-late', async () => ({ default: Late }));
  const host = document.createElement('div');
  const root = m.createRoot(host);
  m.flushSync(() => root.render(h(m.Suspense, { fallback: null }, h(P))));
  assert.equal(host.querySelector('[data-late]'), null, 'suspends first');
  for (let i = 0; i < 50 && !host.querySelector('[data-late]'); i++) await new Promise((r) => setTimeout(r, 20));
  assert.ok(host.querySelector('[data-late]'));
  root.unmount();
});

test('pointer or focus on a data-preload control fetches that panel; a failed fetch can be retried', async () => {
  let calls = 0;
  let fail = true;
  m.lp.lazyPreload('t-warm', async () => {
    calls++;
    if (fail) throw new Error('offline');
    return { default: () => null };
  });
  const btn = document.createElement('button');
  btn.dataset.preload = 't-warm';
  const icon = document.createElement('span');
  btn.append(icon);
  document.body.append(btn);
  icon.dispatchEvent(new dom.window.Event('pointerover', { bubbles: true }));
  await tick();
  assert.equal(calls, 1);
  fail = false;
  btn.dispatchEvent(new dom.window.FocusEvent('focusin', { bubbles: true }));
  await tick();
  assert.equal(calls, 2, 'retried after the failure');
  btn.dispatchEvent(new dom.window.FocusEvent('focusin', { bubbles: true }));
  await tick();
  assert.equal(calls, 2, 'not fetched again once loaded');
  btn.remove();
});

test('Save-Data skips the idle warm-up', () => {
  Object.defineProperty(g.navigator, 'connection', { value: { saveData: true }, configurable: true });
  let idle = 0;
  g.window.requestIdleCallback = () => (idle++, 1);
  m.lp.preloadPanelsWhenIdle();
  assert.equal(idle, 0);
  delete g.navigator.connection;
  Object.defineProperty(g.navigator, 'connection', { value: undefined, configurable: true });
  m.lp.preloadPanelsWhenIdle();
  assert.equal(idle, 1);
  delete g.window.requestIdleCallback;
});

test('focus or pointer events on a page with no global Element do not throw', async () => {
  let calls = 0;
  m.lp.lazyPreload('t-noelement', async () => (calls++, { default: () => null }));
  const btn = document.createElement('button');
  btn.dataset.preload = 't-noelement';
  document.body.append(btn);
  const saved = Object.getOwnPropertyDescriptor(g, 'Element');
  delete g.Element;
  const errors = [];
  const onError = (ev) => errors.push(ev.error);
  dom.window.addEventListener('error', onError);
  try {
    assert.equal(typeof g.Element, 'undefined');
    btn.dispatchEvent(new dom.window.FocusEvent('focusin', { bubbles: true }));
    btn.dispatchEvent(new dom.window.Event('pointerover', { bubbles: true }));
    document.dispatchEvent(new dom.window.Event('pointerover', { bubbles: true }));
    await tick();
  } finally {
    dom.window.removeEventListener('error', onError);
    if (saved) Object.defineProperty(g, 'Element', saved);
    btn.remove();
  }
  assert.deepEqual(errors, [], 'no listener threw');
  assert.equal(calls, 1, 'the control still warms its panel');
});

// lazy-preload-skip-unreachable-panels: a panel that cannot open here (Move space outside the desktop app, the Dev
// desk Map with Dev mode off) says so with `idle`, and the idle warm-up leaves its chunk alone. Hover or focus on its
// opener still fetches it. Last in the file: the idle warm-up runs once per page.
test('the idle warm-up skips a panel whose idle() says no, keeps the default ones, and hover still warms it', async () => {
  let skipped = 0;
  let warmed = 0;
  m.lp.lazyPreload('t-idle-no', async () => (skipped++, { default: () => null }), { idle: () => false });
  m.lp.lazyPreload('t-idle-default', async () => (warmed++, { default: () => null }));
  g.window.requestIdleCallback = (fn) => (fn(), 1);
  try {
    m.lp.preloadPanelsWhenIdle();
    for (let i = 0; i < 20; i++) await tick();
  } finally {
    delete g.window.requestIdleCallback;
  }
  assert.equal(warmed, 1, 'a panel with no idle check is warmed as before');
  assert.equal(skipped, 0, 'a panel whose idle() is false is not fetched at idle');
  const btn = document.createElement('button');
  btn.dataset.preload = 't-idle-no';
  document.body.append(btn);
  btn.dispatchEvent(new dom.window.Event('pointerover', { bubbles: true }));
  await tick();
  btn.remove();
  assert.equal(skipped, 1, 'hover on its opener still fetches it');
});
