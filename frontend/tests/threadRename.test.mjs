// thread-rename (brief: autonomy/thread-rename/brief.md, 0.11.1): people couldn't rename a conversation. PATCH
// /api/threads/{id} and threadsApi.patch({ title }) already existed, but ThreadHeader only had Stop and Archive.
// Now a Rename (pencil) next to the title swaps it for an input: Enter or blur saves the trimmed title, Escape
// cancels, and a blank or unchanged title saves nothing (no 400 round trip). A failure shows in the alert line.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLSelectElement', 'Node', 'Event', 'KeyboardEvent', 'FocusEvent', 'localStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame', 'MutationObserver']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
if (!('ResizeObserver' in dom.window)) dom.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.ResizeObserver = dom.window.ResizeObserver;

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { ThreadHeader, THREAD_TITLE_MAX } from './src/components/ThreadBar';
`);

const tick = (ms = 10) => new Promise((r) => setTimeout(r, ms));
/** Waits until `ok()` is true, 5 s at most; out of time, the failure says what was missing. */
const waitFor = async (what, ok) => {
  const end = performance.now() + 5000;
  while (!ok()) {
    if (performance.now() > end) assert.fail(`waited 5 s, still missing: ${what}`);
    await tick(5);
  }
};
const thread = (extra = {}) => ({ id: 't1', kwant_id: 'k', kind: 'user', title: 'Plan the launch', archived: false, delegation: null, created_at: '2026-12-05T12:00:00Z', updated_at: '2026-12-05T12:00:00Z', ...extra });

function mount({ th = thread(), badge = null, onRename } = {}) {
  const calls = [];
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const rename = onRename ?? (async (title) => { calls.push(title); });
  const render = (t = th) => m.flushSync(() => root.render(m.React.createElement(m.ThreadHeader, {
    thread: t, badge, onBack() {}, onStop: async () => {}, onArchive: async () => {},
    onRename: async (title) => { if (onRename) calls.push(title); return rename(title); },
  })));
  render();
  const q = (sel) => host.querySelector(sel);
  const renameBtn = () => q('button[aria-label="Rename"]');
  const input = () => q('input[aria-label="Conversation name"]');
  const open = () => { m.flushSync(() => renameBtn().click()); return input(); };
  const type = (v) => {
    const el = input();
    const setter = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, 'value').set;
    setter.call(el, v);
    m.flushSync(() => el.dispatchEvent(new dom.window.Event('input', { bubbles: true })));
  };
  const key = (k) => m.flushSync(() => input().dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })));
  const blur = () => m.flushSync(() => input().dispatchEvent(new dom.window.FocusEvent('focusout', { bubbles: true })));
  const title = () => q('h3')?.textContent;
  return { host, calls, render, renameBtn, input, open, type, key, blur, title, done: () => { root.unmount(); host.remove(); } };
}

test('the header shows a Rename button next to the title', () => {
  const h = mount();
  assert.ok(h.renameBtn(), 'a button whose accessible name is Rename');
  assert.equal(h.title(), 'Plan the launch');
  assert.equal(h.input(), null, 'no input until Rename is pressed');
  h.done();
});

test('Rename opens an input prefilled with the title, focused', () => {
  const h = mount();
  const el = h.open();
  assert.ok(el, 'the input replaces the title');
  assert.equal(el.value, 'Plan the launch');
  assert.equal(document.activeElement, el, 'focused, so typing replaces the selected title');
  assert.equal(h.host.querySelector('h3'), null);
  assert.equal(el.maxLength, m.THREAD_TITLE_MAX);
  h.done();
});

test('Enter saves the trimmed title once (the blur that follows does not save again)', async () => {
  const h = mount();
  h.open();
  h.type('   Launch plan v2  ');
  h.key('Enter');
  assert.equal(h.input(), null, 'the edit closes');
  await tick();
  assert.deepEqual(h.calls, ['Launch plan v2']);
  h.done();
});

test('blur saves the trimmed title', async () => {
  const h = mount();
  h.open();
  h.type('Launch plan v3');
  h.blur();
  await tick();
  assert.deepEqual(h.calls, ['Launch plan v3']);
  h.done();
});

test('Escape cancels: nothing is saved and the old title comes back', async () => {
  const h = mount();
  h.open();
  h.type('Something else');
  h.key('Escape');
  await tick();
  assert.equal(h.input(), null);
  assert.equal(h.title(), 'Plan the launch');
  assert.deepEqual(h.calls, []);
  h.done();
});

test('a blank or unchanged title saves nothing and closes the edit', async () => {
  const h = mount();
  for (const v of ['', '    ', 'Plan the launch', '  Plan the launch ']) {
    h.open();
    h.type(v);
    h.key('Enter');
    assert.equal(h.input(), null, `closed for ${JSON.stringify(v)}`);
  }
  h.open();
  h.type('  ');
  h.blur();
  await tick();
  assert.deepEqual(h.calls, []);
  assert.equal(h.title(), 'Plan the launch');
  h.done();
});

test('the new title shows while it saves, and an error from onRename shows in the alert line', async () => {
  let fail;
  const h = mount({ onRename: () => new Promise((r) => { fail = r; }) });
  h.open();
  h.type('Launch plan');
  h.key('Enter');
  await tick();
  assert.equal(h.title(), 'Launch plan', 'shown while the save is in flight');
  assert.equal(h.renameBtn().getAttribute('aria-disabled'), 'true', 'Rename waits for the save');
  fail("Couldn't rename it: network down");
  await tick();
  const alert = h.host.querySelector('[role="alert"]');
  assert.equal(alert?.textContent, "Couldn't rename it: network down");
  assert.equal(h.title(), 'Plan the launch', 'the old title stays when the save fails');
  assert.ok(!h.renameBtn().disabled);
  h.done();
});

test('works on an archived thread and while it runs', async () => {
  const h = mount({ th: thread({ archived: true }), badge: { kind: 'working', label: 'Working' } });
  assert.ok(h.host.textContent.includes('Archived'));
  assert.ok([...h.host.querySelectorAll('button')].some((b) => b.textContent.includes('Stop')));
  h.open();
  h.type('Old launch plan');
  h.key('Enter');
  await tick();
  assert.deepEqual(h.calls, ['Old launch plan']);
  h.done();
});

test('opening another conversation drops a half-typed title without saving it', async () => {
  const h = mount();
  h.open();
  h.type('half typed');
  h.render(thread({ id: 't2', title: 'Other chat' }));
  await tick();
  assert.equal(h.input(), null);
  assert.equal(h.title(), 'Other chat');
  assert.deepEqual(h.calls, [], 'not saved onto the newly opened conversation');
  h.done();
});

test('App wires onRename to threadsApi.patch with only the title', () => {
  const app = readFileSync(new URL('../src/App.tsx', import.meta.url), 'utf8');
  assert.match(app, /const handleRenameThread = async \(t: Thread, title: string\)[\s\S]{0,200}threadsApi\.patch\(t\.id, \{ title \}\)/);
  assert.match(app, /Couldn't rename it: \$\{errText\(err\)\}/);
  assert.match(app, /onRename=\{\(title\) => handleRenameThread\(shownThread, title\)\}/);
});

// Mira's design check at 2eb27d6a: on a phone the keyboard hid the header (hidden={keyboardUp}), so the rename
// field blurred and closed as soon as it got focus. The header now stays while its own field is open.
test('on a phone the keyboard keeps the header while its Rename field is open, and hides it otherwise', async () => {
  const w = dom.window;
  const oldMatch = w.matchMedia;
  const size = (width, height) => {
    Object.defineProperty(w, 'innerWidth', { value: width, configurable: true, writable: true });
    Object.defineProperty(w, 'innerHeight', { value: height, configurable: true, writable: true });
    m.flushSync(() => w.dispatchEvent(new w.Event('resize')));
  };
  w.matchMedia = () => ({ matches: true, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
  Object.defineProperty(w, 'innerWidth', { value: 390, configurable: true, writable: true });
  Object.defineProperty(w, 'innerHeight', { value: 844, configurable: true, writable: true });
  try {
    const h = mount();
    const header = () => h.host.querySelector('[data-thread-header]');
    const el = h.open();
    el.focus();
    size(390, 480); // Android shrinks the page when the keyboard opens
    await tick();
    assert.equal(header().hidden, false, 'the header stays while its own field is open');
    assert.match(header().className, /\bflex\b/);
    assert.ok(h.input(), 'the input is still mounted');
    assert.equal(document.activeElement, h.input(), 'and still focused, so typing goes into it');
    h.type('Spring sale');
    h.key('Enter');
    await tick();
    assert.deepEqual(h.calls, ['Spring sale']);
    // With the edit closed, another field with the keyboard up hides the header as before.
    const other = document.createElement('input');
    document.body.appendChild(other);
    other.focus();
    size(390, 470);
    await tick();
    assert.equal(header().hidden, true, 'the keyboard hides the header when no rename is open');
    other.remove();
    h.done();
  } finally {
    w.matchMedia = oldMatch;
    size(1024, 768);
  }
});

// Rigel's QA at 2eb27d6a, should-fix 2-3 and smaller 4-5.
test('after Enter or Escape focus goes back to the Rename button, not <body>', async () => {
  const h = mount();
  h.open();
  h.type('Kept place');
  h.key('Enter');
  const focused = () => h.renameBtn() && document.activeElement === h.renameBtn();
  await waitFor('focus on Rename after Enter', focused);
  assert.ok(document.activeElement === h.renameBtn(), `Enter returns focus to Rename (got ${document.activeElement?.tagName}:${document.activeElement?.getAttribute('aria-label')})`);
  // Rename does nothing until the save has ended, and a busy machine can take longer than one tick over that.
  await waitFor('a Rename button that is done saving', () => h.renameBtn() && h.renameBtn().getAttribute('aria-disabled') !== 'true');
  h.open();
  await waitFor('the name field after Rename', () => h.input());
  h.key('Escape');
  await waitFor('focus on Rename after Escape', focused);
  assert.ok(document.activeElement === h.renameBtn(), `Escape returns focus to Rename (got ${document.activeElement?.tagName}:${document.activeElement?.getAttribute('aria-label')})`);
  h.done();
});

test('Enter that confirms an IME candidate does not save', async () => {
  const h = mount();
  h.open();
  h.type('にほ');
  m.flushSync(() => h.input().dispatchEvent(new dom.window.KeyboardEvent('keydown', { key: 'Enter', isComposing: true, keyCode: 229, bubbles: true, cancelable: true })));
  await tick();
  assert.ok(h.input(), 'still editing');
  assert.deepEqual(h.calls, []);
  h.type('日本');
  h.key('Enter');
  await tick();
  assert.deepEqual(h.calls, ['日本'], 'a plain Enter after the composition saves');
  h.done();
});

test('a rename that is saving does not disable Stop or Archive (their click would be swallowed)', async () => {
  let release;
  const h = mount({ badge: { kind: 'working', label: 'Working' }, onRename: () => new Promise((r) => { release = r; }) });
  h.open();
  h.type('Saving slowly');
  h.blur();
  await tick();
  const btn = (name) => [...h.host.querySelectorAll('button')].find((b) => b.textContent.trim() === name);
  assert.equal(h.renameBtn().getAttribute('aria-disabled'), 'true', 'a second rename waits');
  m.flushSync(() => h.renameBtn().click());
  assert.equal(h.input(), null, 'and a click on it does nothing');
  assert.equal(btn('Stop').disabled, false, 'Stop still works');
  assert.equal(btn('Archive').disabled, false, 'Archive still works');
  release();
  await tick();
  h.done();
});

test('a save still in flight does not show its title on the next conversation', async () => {
  let release;
  const h = mount({ onRename: () => new Promise((r) => { release = r; }) });
  h.open();
  h.type('Title for t1');
  h.key('Enter');
  await tick();
  assert.equal(h.title(), 'Title for t1');
  h.render(thread({ id: 't2', title: 'Other chat' }));
  await tick();
  assert.equal(h.title(), 'Other chat', 'the other thread keeps its own title');
  release();
  await tick();
  assert.equal(h.title(), 'Other chat');
  h.done();
});
