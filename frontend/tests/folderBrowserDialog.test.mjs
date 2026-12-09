// folder-browser-is-a-dialog (autonomy/folder-browser-is-a-dialog/brief.md, Rigel's #1693 qa.md findings 1-2): the
// "Select Folder" picker is a real dialog over Create New Team and Team settings (focus moves in, Tab stays inside,
// Escape closes only the picker and focus goes back to the button that opened it), and Create New Team opened from the
// sidebar's + New menu (an opener that is gone by the time it closes) sends focus to the sidebar New button.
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
const listing = { current_path: '/home/ann', parent_path: '/home', directories: ['notes', 'site'], quick_paths: [{ name: 'Home', path: '/home/ann' }] };
// The native chooser isn't there (as on a server), so Browse… falls back to the in-app picker.
g.fetch = async (url) => (String(url).includes('/api/system/directories') ? { ok: true, status: 200, json: async () => listing } : { ok: false, status: 404, json: async () => ({}), text: async () => '' });

const m = await loadBundled(`
  export { FolderBrowserModal } from './src/components/FolderBrowserModal';
  export { NewTeamModal } from './src/components/NewTeamModal';
  export { ManageTeamModal } from './src/components/ManageTeamModal';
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
const mount = async (C, props, opener = 'Page behind') => {
  const page = document.createElement('button');
  page.textContent = opener;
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
  return { host, page, rerender: async (p) => { root.render(h(C, p)); await settle(); } };
};
const tab = (shift = false) => {
  const e = new window.KeyboardEvent('keydown', { key: 'Tab', shiftKey: shift, bubbles: true, cancelable: true });
  (document.activeElement ?? document.body).dispatchEvent(e);
  return e.defaultPrevented;
};
const escape = async () => {
  (document.activeElement ?? document.body).dispatchEvent(new window.KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  await settle();
};
// Compared by label: a failing assert.equal on two jsdom elements makes Node print both and run out of memory.
const label = (el) => el?.getAttribute?.('aria-label') || el?.getAttribute?.('title') || el?.textContent?.trim().slice(0, 40) || el?.tagName || String(el);
// Found by its heading, so a check fails on what the picker does rather than on its missing role.
const picker = () => [...document.querySelectorAll('.kw-dialog-panel')].find((d) => d.querySelector('h3')?.textContent === 'Select Folder') ?? null;
const REACH = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])';

test('the picker is a labelled modal dialog that focus moves into', async () => {
  await mount(m.FolderBrowserModal, { isOpen: true, onClose: () => {}, onSelectPath: () => {} }, 'Explore');
  const d = picker();
  assert.equal(d.getAttribute('role'), 'dialog');
  assert.equal(d.getAttribute('aria-label'), 'Select folder');
  assert.equal(d.getAttribute('aria-modal'), 'true');
  assert.equal(d.contains(document.activeElement), true, `focus is on ${label(document.activeElement)}`);
});

test('the picker: Tab from the last control wraps to the first, Shift+Tab from the first to the last', async () => {
  await mount(m.FolderBrowserModal, { isOpen: true, onClose: () => {}, onSelectPath: () => {} });
  const reach = [...picker().querySelectorAll(REACH)];
  assert.ok(reach.length > 3, `${reach.length} controls`);
  reach[reach.length - 1].focus();
  assert.equal(tab(), true, 'Tab from the last control was handled');
  assert.equal(label(document.activeElement), label(reach[0]));
  assert.equal(tab(true), true, 'Shift+Tab from the first control was handled');
  assert.equal(label(document.activeElement), label(reach[reach.length - 1]));
});

test('the picker: Escape calls its onClose once, and focus goes back to the opener', async () => {
  let closed = 0;
  const r = await mount(m.FolderBrowserModal, { isOpen: true, onClose: () => closed++, onSelectPath: () => {} }, 'Explore');
  await escape();
  assert.equal(closed, 1);
  await r.rerender({ isOpen: false, onClose: () => closed++, onSelectPath: () => {} });
  assert.equal(label(document.activeElement), 'Explore');
});

const kwants = [{ id: 'k1', name: 'Ann', avatar_sprite: 'cat' }];
const team = { id: 't1', name: 'core', description: '', instructions: '', workspace_path: '/home/ann/site', repo_url: '', lead_kwant_id: 'k1', member_kwants: ['k1'], members: ['k1'] };
const openPicker = async (host) => {
  const explore = host.querySelector('button[title="Explore local directories in-app"]');
  assert.equal(!!explore, true, 'the in-app picker button is there');
  explore.focus();
  explore.click();
  await settle();
  assert.equal(!!picker(), true, 'the picker opened');
  return explore;
};

test('over Team settings: Escape closes only the picker, focus goes back to its button, a second Escape closes Team settings', async () => {
  let closed = 0;
  const props = { isOpen: true, team, kwants, onClose: () => closed++, onUpdateTeam: async () => {}, onDeleteTeam: async () => {} };
  const { host } = await mount(m.ManageTeamModal, props, 'Team settings');
  const explore = await openPicker(host);
  assert.equal(picker().contains(document.activeElement), true, `focus is on ${label(document.activeElement)}`);
  tab();
  tab(true);
  assert.equal(picker().contains(document.activeElement), true, `after Tab and Shift+Tab focus is on ${label(document.activeElement)}`);
  await escape();
  assert.equal(closed, 0, 'Team settings stayed open');
  assert.equal(!!picker(), false, 'the picker closed');
  assert.equal(document.activeElement === explore, true, `focus is on ${label(document.activeElement)}`);
  await escape();
  assert.equal(closed, 1, 'the second Escape closes Team settings');
});

test('over Create New Team: Escape closes only the picker, focus goes back to its button', async () => {
  let closed = 0;
  const { host } = await mount(m.NewTeamModal, { isOpen: true, onClose: () => closed++, kwants }, 'New team');
  const explore = await openPicker(host);
  assert.equal(picker().contains(document.activeElement), true, `focus is on ${label(document.activeElement)}`);
  await escape();
  assert.equal(!!picker(), false, 'the picker closed');
  assert.equal(closed, 0, 'Create New Team stayed open');
  assert.equal(document.activeElement === explore, true, `focus is on ${label(document.activeElement)}`);
});

test('Browse… (which disables itself while it asks for the native chooser) gets focus back when the picker closes', async () => {
  const { host } = await mount(m.NewTeamModal, { isOpen: true, onClose: () => {}, kwants }, 'New team');
  const browse = host.querySelector('button[title="Open native folder chooser"]');
  browse.focus();
  browse.click();
  // Chromium drops focus to <body> from a button that disables itself; jsdom doesn't, so drop it by hand.
  browse.blur();
  await settle();
  assert.equal(!!picker(), true, 'the picker opened');
  await escape();
  assert.equal(!!picker(), false, 'the picker closed');
  assert.equal(document.activeElement === browse, true, `focus is on ${label(document.activeElement)}`);
});

test('Create New Team opened from the + New menu (its opener gone): Escape sends focus to the sidebar New button', async () => {
  const side = document.createElement('button');
  side.setAttribute('data-new-menu-opener', 'teams');
  side.setAttribute('aria-label', 'New team');
  document.body.appendChild(side);
  const composer = document.createElement('textarea');
  composer.setAttribute('data-composer', '');
  document.body.appendChild(composer);
  let closed = 0;
  const r = await mount(m.NewTeamModal, { isOpen: true, onClose: () => closed++, kwants }, 'Team (menu item)');
  r.page.remove();
  await escape();
  assert.equal(closed, 1);
  await r.rerender({ isOpen: false, onClose: () => closed++, kwants });
  assert.equal(document.activeElement === side, true, `focus is on ${label(document.activeElement)}`);
});

test('Create New Team with no sidebar New button reachable: Escape sends focus to the composer', async () => {
  const wrap = document.createElement('div');
  wrap.setAttribute('inert', '');
  const side = document.createElement('button');
  side.setAttribute('data-new-menu-opener', 'teams');
  wrap.appendChild(side);
  document.body.appendChild(wrap);
  const composer = document.createElement('textarea');
  composer.setAttribute('data-composer', '');
  composer.setAttribute('aria-label', 'Message');
  document.body.appendChild(composer);
  const r = await mount(m.NewTeamModal, { isOpen: true, onClose: () => {}, kwants }, 'Team (menu item)');
  r.page.remove();
  await escape();
  await r.rerender({ isOpen: false, onClose: () => {}, kwants });
  assert.equal(document.activeElement === composer, true, `focus is on ${label(document.activeElement)}`);
});
