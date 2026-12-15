// pin-hint-chip (brief: autonomy/pin-hint-chip/brief.md): the Memory panel offers "Keep this always?" on a note the
// server marks suggest_pin (Juno's #1519). Keep pins it (the Pin button's own call), Not now sends pin_hint "off".
// Either hides the chip at once; an error brings it back with the server's message. Old servers send no field: no chip.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Node', 'localStorage', 'sessionStorage', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame']) {
  if (k in dom.window) Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
dom.window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { MemoryRow } from './src/components/MemoryPanel';
  export { continuityApi } from './src/continuity';
`);

const note = (over = {}) => ({
  id: 'n1', text: 'Never post on Sundays', source: 'agent', pinned: false, pinned_by: null,
  created_at: '2026-12-01T13:20:04.112Z', updated_at: '2026-12-01T13:20:04.112Z', ...over,
});
const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));
/** Waits (up to ~1 s) for `ok()`: a busy CI runner can take longer than one tick to settle the await and render. */
const until = async (ok) => {
  for (let i = 0; i < 100 && !ok(); i++) await tick(10);
};

const mount = (props) => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = m.createRoot(host);
  const calls = [];
  const all = {
    memory: note({ suggest_pin: true }),
    kwantName: 'Mia',
    onSave: async () => {},
    onDelete: async () => {},
    onPin: async (p) => void calls.push(['pin', p]),
    onDismissPinHint: async () => void calls.push(['off']),
    ...props,
  };
  const render = (over = {}) => m.flushSync(() => root.render(m.React.createElement('ul', null, m.React.createElement(m.MemoryRow, { ...all, ...over }))));
  render();
  return { host, calls, render, chip: () => host.querySelector('[data-pin-hint]'), btn: (t) => [...host.querySelectorAll('button')].find((b) => b.textContent.trim() === t) };
};

test('a note with suggest_pin true shows the chip as a labelled group with Keep and Not now', () => {
  const r = mount();
  const chip = r.chip();
  assert.ok(chip, 'chip shows');
  assert.equal(chip.getAttribute('role'), 'group');
  const label = document.getElementById(chip.getAttribute('aria-labelledby'));
  assert.equal(label.textContent.trim(), 'Keep this always?');
  assert.ok(r.btn('Keep') && r.btn('Not now'));
  assert.match(chip.textContent, /Mia reads pinned notes every turn, even in a long list\./);
  // Both are real buttons (Tab reaches them) with 44 px tap targets on phone.
  for (const b of [r.btn('Keep'), r.btn('Not now')]) {
    assert.equal(b.getAttribute('type'), 'button');
    assert.match(b.className, /max-sm:min-h-\[44px\]/);
  }
});

test('suggest_pin false or missing shows no chip; a pinned note never shows it; nor while editing', () => {
  assert.equal(mount({ memory: note({ suggest_pin: false }) }).chip(), null);
  assert.equal(mount({ memory: note() }).chip(), null, 'old server: no field, no chip');
  assert.equal(mount({ memory: note({ suggest_pin: true, pinned: true, pinned_by: 'user' }) }).chip(), null);
  const r = mount();
  m.flushSync(() => r.host.querySelector('[aria-label="Edit memory"]').click());
  assert.equal(r.chip(), null, 'editing hides it');
  assert.equal(mount({ onDismissPinHint: undefined }).chip(), null, 'no Not now handler, no chip');
});

test('Keep sends pinned: true and the chip goes; Not now sends the dismiss and the chip goes', async () => {
  // Start with nothing focused (an earlier test leaves focus on its own row), so a's focus hand-off always runs
  // and lands, and the test can wait for it. Otherwise it was skipped when on time, but on a busy runner it could
  // run late, after b below dropped focus to <body>, and a's (by then Unpin) button took focus from b.
  document.activeElement?.blur?.();
  const a = mount();
  m.flushSync(() => a.btn('Keep').click());
  assert.equal(a.chip(), null, 'gone at once');
  await until(() => a.calls.length === 1);
  const aPin = a.host.querySelector('[aria-label="Pin memory"]');
  await until(() => document.activeElement === aPin);
  assert.ok(document.activeElement === aPin, "Keep hands focus to the row's Pin button");
  assert.deepEqual(a.calls, [['pin', true]]);
  assert.equal(a.chip(), null);
  // The refetch arrives pinned: still no chip.
  a.render({ memory: note({ suggest_pin: false, pinned: true, pinned_by: 'user' }) });
  assert.equal(a.chip(), null);

  const b = mount();
  b.btn('Not now').focus(); // keyboard user: Tab to Not now, then Enter
  assert.equal(document.activeElement, b.btn('Not now'));
  m.flushSync(() => b.btn('Not now').click());
  assert.equal(b.chip(), null);
  await until(() => document.activeElement?.getAttribute('aria-label') === 'Pin memory');
  assert.deepEqual(b.calls, [['off']]);
  // Focus lands on the row's Pin button, not lost to the page.
  assert.equal(document.activeElement?.getAttribute('aria-label'), 'Pin memory');
});

test('an error from Keep or Not now keeps the chip and shows the server message', async () => {
  const a = mount({ onPin: async () => '10 notes are already pinned; unpin one first' });
  m.flushSync(() => a.btn('Keep').click());
  await until(() => a.chip());
  assert.ok(a.chip(), 'chip is back');
  assert.equal(a.host.querySelector('[role="alert"]').textContent, '10 notes are already pinned; unpin one first');

  const b = mount({ onDismissPinHint: async () => 'That memory no longer exists.' });
  b.btn('Not now').focus();
  m.flushSync(() => b.btn('Not now').click());
  await until(() => document.activeElement === b.btn('Not now'));
  assert.ok(b.chip());
  assert.equal(document.activeElement, b.btn('Not now'), 'focus goes back to the button pressed');
  assert.equal(b.host.querySelector('[role="alert"]').textContent, 'That memory no longer exists.');
});

test('dismissPinHint sends PATCH {"pin_hint":"off"} to the note', async () => {
  const sent = [];
  const old = g.fetch;
  g.fetch = async (url, init) => {
    sent.push([init.method, String(url), init.body]);
    return new Response(JSON.stringify(note({ suggest_pin: false })), { status: 200, headers: { 'content-type': 'application/json' } });
  };
  try {
    await m.continuityApi.dismissPinHint('k 1', 'n1');
  } finally {
    g.fetch = old;
  }
  assert.equal(sent.length, 1);
  assert.equal(sent[0][0], 'PATCH');
  assert.match(sent[0][1], /\/api\/kwants\/k%201\/memories\/n1$/);
  assert.deepEqual(JSON.parse(sent[0][2]), { pin_hint: 'off' });
});
