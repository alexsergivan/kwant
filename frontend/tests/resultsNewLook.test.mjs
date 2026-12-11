// new-look-results (E slice 3, Iris): the chat's result cards on Lantern cards. Every result card has at most one
// primary button (today none: the reply is the main thing, so Show as text and Copy data are quiet A2 buttons),
// holo is earned only by the "Verified · N/N" stamp and Comparison's pick, the frames are .kw-card, and the
// restyled renderers use tokens and sentence case. The look budget ratchet is lookBudget.test.mjs.
import assert from 'node:assert/strict';
import test, { afterEach } from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'PointerEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.window.matchMedia ??= () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.matchMedia = g.window.matchMedia;
g.window.HTMLElement.prototype.scrollIntoView ??= () => {};
g.fetch = g.window.fetch = async () => new Response('{}', { status: 200, headers: { 'Content-Type': 'application/json' } });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { MarkdownRenderer } from './src/components/MarkdownRenderer';
  export { FIXTURES } from './src/components/results/fixtures';
`);
const { React, createRoot } = m;
const h = React.createElement;

const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const mounted = [];
afterEach(() => {
  while (mounted.length) mounted.pop()();
  localStorage.clear();
});
async function show(name, results = m.FIXTURES[name].results) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  root.render(h(m.MarkdownRenderer, { content: m.FIXTURES[name].reply, results, messageId: `m-${name}` }));
  await settle();
  mounted.push(() => {
    root.unmount();
    host.remove();
  });
  return host;
}

// Recipe and Pocket kits are later slices; every other kind is in this one.
const KINDS = ['comparison', 'chartLine', 'chartBar', 'metrics', 'facts', 'steps', 'checklist', 'timeline', 'cards', 'findings', 'verification', 'files'];

test('every result card has at most one primary button, and its actions are quiet A2 buttons', async () => {
  for (const name of KINDS) {
    const host = await show(name);
    const frame = host.querySelector('[data-smart-frame]');
    assert.ok(frame, `${name}: rendered as a result card`);
    assert.ok(frame.querySelectorAll('.kw-button-primary, .kw-btn-primary').length <= 1, `${name}: at most one primary`);
    const toggle = [...frame.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Show as text');
    assert.ok(toggle, `${name}: Show as text`);
    assert.match(toggle.className, /\bkw-button kw-button-quiet kw-button-edge kw-button-sm\b/, `${name}: Show as text is A2 quiet`);
    if (name !== 'steps' && name !== 'checklist' && name !== 'timeline') {
      const copy = [...frame.querySelectorAll('button')].find((b) => /Copy data/.test(b.textContent));
      assert.match(copy.className, /\bkw-button-quiet\b/, `${name}: Copy data is A2 quiet`);
    }
  }
});

test('holo is earned only: the Verified stamp on an all-passed check list and Comparison’s pick, nothing else', async () => {
  for (const name of KINDS) {
    const host = await show(name);
    const holo = [...host.querySelectorAll('.kw-sticker-holo')];
    if (name === 'comparison') {
      assert.ok(holo.length >= 1, 'the pick is holo');
      assert.ok(holo.every((el) => el.closest('[data-pick]')), 'only on the picked row (one per view: table and phone cards)');
      assert.ok(holo.every((el) => /Pick/.test(el.textContent)));
    } else {
      // The sample check list has a failed and a pending check, so it earns no stamp either.
      assert.equal(holo.length, 0, `${name}: nothing holo`);
    }
  }
  // Every check passed: exactly one holo, the Verified stamp, and the check chips stay plain.
  const v = m.FIXTURES.verification.results;
  const passed = { ...v, blocks: [{ ...v.blocks[0], checks: v.blocks[0].checks.map((c) => ({ ...c, status: 'passed' })) }] };
  const ok = await show('verification', passed);
  const stamp = [...ok.querySelectorAll('.kw-sticker-holo')];
  assert.equal(stamp.length, 1, 'one Verified stamp');
  assert.match(stamp[0].textContent, /Verified/);
  assert.equal(ok.querySelectorAll('.kw-chip-ok').length, 4, 'four plain ok chips');
  const failed = { ...v, blocks: [{ ...v.blocks[0], checks: v.blocks[0].checks.map((c, i) => (i === 0 ? { ...c, status: 'failed' } : { ...c, status: 'passed' })) }] };
  const host = await show('verification', failed);
  assert.equal(host.querySelectorAll('.kw-sticker-holo').length, 0, 'a failed check: no stamp');
  assert.ok(host.querySelector('.kw-chip-bad'), 'the failed check is a plain bad chip');
});

test('result frames are Lantern cards; a linked card is the interactive one', async () => {
  const frames = { chartLine: '[data-smart-result="chart"]', verification: '[data-smart-result="verification"]', facts: 'dl', metrics: 'li', findings: 'li', files: 'li' };
  for (const [name, sel] of Object.entries(frames)) {
    const host = await show(name);
    const el = host.querySelector(`[data-smart-frame] ${sel}`) ?? host.querySelector(sel);
    assert.match(el.className, /\bkw-card\b/, `${name}: ${sel} is a kw-card`);
  }
  const cards = await show('cards');
  const links = [...cards.querySelectorAll('[data-smart-result="cards"] a')];
  assert.ok(links.length > 0 && links.every((a) => /\bkw-card-interactive\b/.test(a.className)), 'a card that opens a link is kw-card-interactive');
  assert.ok([...cards.querySelectorAll('[data-smart-result="cards"] li > div')].every((d) => /\bkw-card\b/.test(d.className) && !/interactive/.test(d.className)), 'a card without a link is plain');
});

test('Chart view is a segmented pair of quiet buttons in sentence case', async () => {
  const host = await show('chartBar');
  const pair = [...host.querySelectorAll('[role="group"][aria-label="Chart view"] button')];
  assert.deepEqual(pair.map((b) => b.textContent), ['Chart', 'Table']);
  assert.ok(pair.every((b) => /\bkw-button-quiet\b/.test(b.className) && !/capitalize/.test(b.className)));
  assert.deepEqual(pair.map((b) => b.getAttribute('aria-pressed')), ['true', 'false']);
});

test('the restyled renderers use tokens and sentence case: no raw rose/amber/teal/emerald, hex, uppercase or arbitrary min widths', () => {
  const files = ['SmartResult', 'SmartActions', 'Cards', 'Chart', 'Comparison', 'Facts', 'Files', 'Findings', 'Metrics', 'Steps', 'Verification'];
  for (const f of files) {
    const src = readFileSync(new URL(`../src/components/results/${f}.tsx`, import.meta.url), 'utf8');
    assert.doesNotMatch(src, /(?<![\w-])(?:[\w-]+:)*(?:text|bg|border|ring|from|to|fill|stroke|accent)-(?:rose|amber|teal|emerald)-\d/, `${f}: no raw hue`);
    assert.doesNotMatch(src, /#[0-9a-f]{6}\b/i, `${f}: no hex`);
    assert.doesNotMatch(src, /(?<![\w-])(?:uppercase|capitalize)(?![\w-])/, `${f}: sentence case`);
    assert.doesNotMatch(src, /min-w-\[/, `${f}: no arbitrary min width`);
    // Sky (the retinted accent ramp) stays only where the streamed reply sets it (the checklist box, kept identical
    // so the swap moves nothing) and in the chart's series tones (plotting, out of scope).
    for (const line of src.split('\n').filter((l) => /(?<![\w-])(?:[\w-]+:)*[a-z]+-sky-\d/.test(l))) {
      assert.ok((f === 'Steps' && /accent-sky-500/.test(line)) || (f === 'Chart' && /SERIES_TONES/.test(line)), `${f}: raw sky outside the kept spots: ${line.trim()}`);
    }
  }
});

test('Copy data menu rows are 44 px tap targets on a phone and 36 px from sm up (Mira M1)', async () => {
  const host = await show('metrics');
  const copy = [...host.querySelectorAll('button')].find((b) => /Copy data/.test(b.textContent));
  copy.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  const rows = [...host.querySelectorAll('[role="menuitem"]')];
  assert.ok(rows.length >= 3, 'menu opened with its formats');
  for (const r of rows) {
    assert.match(r.className, /(^|\s)min-h-11(\s|$)/, `${r.textContent}: 44 px on a phone`);
    assert.match(r.className, /(^|\s)sm:min-h-9(\s|$)/, `${r.textContent}: 36 px from sm`);
  }
});
