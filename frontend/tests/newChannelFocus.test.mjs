// focus-trap-new-channel (autonomy/focus-trap-new-channel/brief.md, #1868 qa.md:40): the New channel and edit-bots
// dialog is a modal layer. The name (new) or search (edit) field takes first focus, Tab wraps inside, and Escape or
// Cancel gives focus back to the button that opened it. jsdom has no layout, so offsetParent is stubbed as in
// dialogFocusHolds.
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
  export { NewChannelModal } from './src/components/NewChannelModal';
  export { createRoot } from 'react-dom/client';
  export { createElement } from 'react';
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
const kwants = [{ id: 'k1', name: 'Ann', avatar_sprite: 'cat' }, { id: 'k2', name: 'Bo', avatar_sprite: 'dog' }];
const channel = { id: 'c1', name: 'launch', description: '', lead_kwant_id: 'k1', members: [{ kwant_id: 'k1' }] };
const base = { onClose: () => {}, kwants, channels: [], onCreate: async () => null, onSaveMembers: async () => null };
const mount = async (props) => {
  const opener = document.createElement('button');
  opener.textContent = 'Opener';
  document.body.appendChild(opener);
  const outside = document.createElement('button');
  outside.textContent = 'Sidebar behind';
  document.body.appendChild(outside);
  opener.focus();
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const render = async (p) => { root.render(h(m.NewChannelModal, { ...base, ...p })); await settle(); };
  await render(props);
  const u = () => {
    if (!mounted.delete(u)) return;
    root.unmount();
    host.remove();
  };
  mounted.add(u);
  return { host, render };
};
const key = (k, shift = false) => {
  const e = new window.KeyboardEvent('keydown', { key: k, shiftKey: shift, bubbles: true, cancelable: true });
  (document.activeElement ?? document.body).dispatchEvent(e);
  return e.defaultPrevented;
};
// Compared by label: a failing assert.equal on two jsdom elements makes Node print both and run out of memory.
const label = (el) => el?.getAttribute?.('aria-label') || el?.getAttribute?.('placeholder') || el?.textContent?.trim().slice(0, 40) || el?.tagName || String(el);

for (const mode of ['new', 'edit']) {
  const props = mode === 'edit' ? { isOpen: true, editing: channel } : { isOpen: true };
  const firstField = mode === 'edit' ? 'Search bots' : 'e.g. launch-plan';

  test(`${mode}: the field takes first focus, not the dialog box`, async () => {
    await mount(props);
    assert.equal(label(document.activeElement), firstField);
  });

  test(`${mode}: Tab from the last control wraps to the first, Shift+Tab back, never to the page behind`, async () => {
    const { host } = await mount(props);
    const d = host.querySelector('[role="dialog"]');
    const reach = [...d.querySelectorAll('button:not(:disabled), input:not(:disabled), [tabindex]:not([tabindex="-1"])')];
    const last = reach[reach.length - 1];
    assert.equal(label(last), mode === 'edit' ? 'Save' : 'Create channel');
    last.focus();
    assert.equal(key('Tab'), true, 'Tab from the last control was handled');
    assert.equal(label(document.activeElement), label(reach[0]));
    assert.equal(key('Tab', true), true, 'Shift+Tab from the first control was handled');
    assert.equal(label(document.activeElement), label(last));
  });

  test(`${mode}: Escape closes it once, and focus goes back to the opener`, async () => {
    let closed = 0;
    const onClose = () => closed++;
    const r = await mount({ ...props, onClose });
    key('Escape');
    await settle();
    assert.equal(closed, 1, 'one Escape, one close');
    await r.render({ ...props, isOpen: false, onClose });
    assert.equal(label(document.activeElement), 'Opener');
  });

  test(`${mode}: Cancel gives focus back to the opener`, async () => {
    let closed = 0;
    const onClose = () => closed++;
    const r = await mount({ ...props, onClose });
    const cancel = [...r.host.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel');
    cancel.focus();
    cancel.click();
    assert.equal(closed, 1);
    await r.render({ ...props, isOpen: false, onClose });
    assert.equal(label(document.activeElement), 'Opener');
  });
}

test('new from a "+" menu: the menu row is gone at close, so focus goes back to the "+"', async () => {
  const plus = document.createElement('button');
  plus.setAttribute('aria-label', 'New in Channels');
  plus.setAttribute('data-new-menu-opener', 'Channels');
  plus.setAttribute('aria-expanded', 'true');
  const row = document.createElement('button');
  row.textContent = 'Channel';
  document.body.append(plus, row);
  row.focus();
  let closed = 0;
  const onClose = () => closed++;
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  mounted.add(() => root.unmount());
  root.render(h(m.NewChannelModal, { ...base, isOpen: true, onClose }));
  await settle();
  // NewMenu closed with the same click (pick(): close without refocus): its row left the page, the "+" says closed
  row.remove();
  plus.setAttribute('aria-expanded', 'false');
  assert.equal(label(document.activeElement), 'e.g. launch-plan');
  key('Escape');
  await settle();
  assert.equal(closed, 1);
  root.render(h(m.NewChannelModal, { ...base, isOpen: false, onClose }));
  await settle();
  assert.equal(label(document.activeElement), 'New in Channels');
});
