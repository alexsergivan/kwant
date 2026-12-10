// dialog-focus-holds (autonomy/dialog-focus-holds/brief.md, Rigel's #1686 qa.md finding 3): a modal layer keeps focus
// even when it has nothing to Tab to, a modal root without tabindex still takes focus when it opens, and Create New
// Team (NewTeamModal) is a real dialog: focus moves in, Tab wraps, Escape closes it.
// jsdom has no layout (offsetParent is always null), so offsetParent is stubbed while each test runs, as in #1686.
import assert from 'node:assert/strict';
import test, { afterEach, before, after } from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.fetch = async () => ({ ok: true, status: 200, json: async () => ({}), text: async () => '' });

const m = await loadBundled(`
  import React, { useRef } from 'react';
  import { useEscapeLayer } from './src/escape';
  export { NewTeamModal } from './src/components/NewTeamModal';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
  export { act } from 'react';
  /** A bare modal layer: its root has no tabindex; every button can be disabled. */
  export function Busy({ open, disabled }) {
    const ref = useRef(null);
    useEscapeLayer(ref, open, () => {}, { modal: true });
    return open ? React.createElement('div', { ref, 'data-busy-root': '' },
      React.createElement('button', { disabled }, 'Close'),
      React.createElement('button', { disabled }, 'Cancel')) : null;
  }
`);
const h = m.createElement;
g.IS_REACT_ACT_ENVIRONMENT = false;

const proto = dom.window.HTMLElement.prototype;
const real = Object.getOwnPropertyDescriptor(proto, 'offsetParent');
before(() => Object.defineProperty(proto, 'offsetParent', { configurable: true, get() { return this.parentElement; } }));
after(() => Object.defineProperty(proto, 'offsetParent', real));

const mounted = new Set();
afterEach(() => {
  for (const u of mounted) u();
  document.body.replaceChildren();
});
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mount = async (C, props, opener) => {
  const page = document.createElement('button');
  page.textContent = opener ?? 'Page behind';
  document.body.appendChild(page);
  page.focus();
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  root.render(h(C, props));
  await settle();
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return { host, page, rerender: async (p) => { root.render(h(C, p)); await settle(); }, unmount: async () => { u(); await settle(); } };
};
const tab = (shift = false) => {
  const e = new window.KeyboardEvent('keydown', { key: 'Tab', shiftKey: shift, bubbles: true, cancelable: true });
  (document.activeElement ?? document.body).dispatchEvent(e);
  return e.defaultPrevented;
};
// Compared by label: a failing assert.equal on two jsdom elements makes Node print both and run out of memory.
const label = (el) => el?.getAttribute?.('aria-label') || el?.textContent?.trim().slice(0, 40) || el?.tagName || String(el);

test('a modal root without tabindex takes focus when it opens', async () => {
  const { host } = await mount(m.Busy, { open: true, disabled: false });
  const root = host.querySelector('[data-busy-root]');
  assert.equal(root.getAttribute('tabindex'), '-1');
  assert.equal(document.activeElement === root, true, `focus is on ${label(document.activeElement)}`);
});

test('a modal whose buttons are all disabled keeps focus on Tab and Shift+Tab', async () => {
  const { host } = await mount(m.Busy, { open: true, disabled: true });
  const root = host.querySelector('[data-busy-root]');
  root.focus();
  assert.equal(tab(), true, 'Tab was handled');
  assert.equal(document.activeElement === root, true, `after Tab focus is on ${label(document.activeElement)}`);
  assert.equal(tab(true), true, 'Shift+Tab was handled');
  assert.equal(document.activeElement === root, true, `after Shift+Tab focus is on ${label(document.activeElement)}`);
});

test('a modal that lost focus to <body> (its button disabled itself) takes it back on Tab', async () => {
  await mount(m.Busy, { open: true, disabled: true });
  document.activeElement.blur();
  assert.equal(document.activeElement === document.body, true);
  assert.equal(tab(), true, 'Tab was handled');
  assert.equal(document.activeElement.hasAttribute('data-busy-root'), true, `focus is on ${label(document.activeElement)}`);
});

test('the tabindex the layer added goes away when it closes, and focus returns to the opener', async () => {
  const r = await mount(m.Busy, { open: true, disabled: false });
  const root = r.host.querySelector('[data-busy-root]');
  await r.rerender({ open: false, disabled: false });
  assert.equal(root.hasAttribute('tabindex'), false);
  assert.equal(label(document.activeElement), 'Page behind');
});

const kwants = [{ id: 'k1', name: 'Ann', avatar_sprite: 'cat' }];

test('Create New Team: a labelled modal dialog that focus moves into', async () => {
  const { host } = await mount(m.NewTeamModal, { isOpen: true, onClose: () => {}, kwants });
  const d = host.querySelector('[role="dialog"]');
  assert.ok(d, 'has role="dialog"');
  assert.equal(d.getAttribute('aria-modal'), 'true');
  assert.equal(document.getElementById(d.getAttribute('aria-labelledby'))?.textContent, 'Create New Team');
  assert.equal(d.contains(document.activeElement), true, `focus is on ${label(document.activeElement)}`);
});

test('Create New Team: Tab from the last control wraps to the first, Shift+Tab from the first to the last', async () => {
  const { host } = await mount(m.NewTeamModal, { isOpen: true, onClose: () => {}, kwants });
  const d = host.querySelector('[role="dialog"]');
  const reach = [...d.querySelectorAll('button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])')];
  const first = reach[0];
  const last = reach[reach.length - 1];
  last.focus();
  assert.equal(tab(), true, 'Tab from the last control was handled');
  assert.equal(label(document.activeElement), label(first));
  assert.equal(tab(true), true, 'Shift+Tab from the first control was handled');
  assert.equal(label(document.activeElement), label(last));
});

test('Create New Team: Escape with empty fields closes it; with a typed name it does not', async () => {
  let closed = 0;
  const r = await mount(m.NewTeamModal, { isOpen: true, onClose: () => closed++, kwants }, 'New team');
  const press = async () => {
    (document.activeElement ?? document.body).dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await settle();
  };
  await press();
  assert.equal(closed, 1, 'Escape with empty fields closes it');
  await r.rerender({ isOpen: false, onClose: () => closed++, kwants });
  assert.equal(label(document.activeElement), 'New team', 'focus went back to the opener');

  await r.rerender({ isOpen: true, onClose: () => closed++, kwants });
  const input = r.host.querySelector('input[placeholder^="e.g. core"]');
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set.call(input, 'qa');
  input.dispatchEvent(new window.Event('input', { bubbles: true }));
  await settle();
  r.host.querySelector('button[aria-label="Close"]').focus();
  await press();
  assert.equal(closed, 1, 'Escape with a typed name, focus elsewhere, keeps the dialog');
});
