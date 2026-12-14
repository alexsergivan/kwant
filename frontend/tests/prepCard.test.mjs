// kwant Life F2, the Prep card (autonomy/kwant-life/spec.md §5.1-5.2, §11 row F2; design/design.md, mockups 04 and 10).
// Red proof: a fact without a signal_id is never drawn (plan §9 "zero facts without a source"), and Looks good
// sends the card's `version` (a stale version gets 409 from the server).
process.env.TZ = 'UTC';
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/today', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'Element', 'Node', 'Event', 'CustomEvent', 'MouseEvent', 'KeyboardEvent', 'FocusEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
window.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { PrepCard } from './src/components/life/PrepCard';
  export * as fx from './src/life/prepFixture';
`);
const { React, createRoot, fx } = m;
const h = React.createElement;
const settle = async (n = 12) => {
  for (let i = 0; i < n; i++) await new Promise((r) => setTimeout(r, 0));
};
const clone = (x) => JSON.parse(JSON.stringify(x));
const text = (e) => e.textContent.replace(/\s+/g, ' ').trim();

let calls = [];
const answer = (status, body) => async (url, init = {}) => {
  calls.push({ url: String(url), method: init.method ?? 'GET', body: init.body ? JSON.parse(init.body) : null });
  return { ok: status < 300, status, json: async () => body, clone() { return this; } };
};

async function mount(card, props = {}) {
  document.body.innerHTML = '';
  calls = [];
  const el = document.createElement('div');
  document.body.appendChild(el);
  const root = createRoot(el);
  root.render(h(m.PrepCard, { card, ...props }));
  await settle();
  return { el, root, q: (x) => el.querySelector(x), qa: (x) => [...el.querySelectorAll(x)] };
}
const button = (el, name) => [...el.querySelectorAll('button')].find((b) => text(b) === name);

test('a fact without a signal_id is never drawn; the sourced facts are', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  const hotel = card.lines.find((l) => l.facts.some((f) => f.value === 'Casa do Rio'));
  const flight = card.lines.find((l) => l.facts.some((f) => f.value === 'TP 1235'));
  assert.ok(hotel && flight, 'the fixture has the flight and hotel lines');
  for (const f of hotel.facts) if (f.value === 'Casa do Rio') delete f.signal_id;
  const { el } = await mount(card);
  assert.ok(text(el).includes('TP 1235'), 'a sourced fact shows');
  assert.ok(!text(el).includes('Casa do Rio'), 'the unsourced fact is not on the card');
  // An empty or null signal_id counts as none.
  const card2 = clone(fx.PREP_READY_TRIP);
  for (const l of card2.lines) for (const f of l.facts) if (f.value === 'TP 1235') f.signal_id = '';
  const r2 = await mount(card2);
  assert.ok(!text(r2.el).includes('TP 1235'), 'an empty signal_id is no source');
  assert.ok(text(r2.el).includes('Casa do Rio'));
});

test('Looks good posts accept with the card version and the lines left out', async () => {
  const card = clone(fx.PREP_READY_TRIP);
  card.version = 7;
  g.fetch = window.fetch = answer(200, { ...clone(card), version: 8, state: 'accepted' });
  const { el } = await mount(card, { undoMs: 0 });
  const yes = button(el, 'Looks good');
  assert.ok(yes, 'the ready card has Looks good');
  yes.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
  const post = calls.find((c) => c.url.includes('/accept'));
  assert.ok(post, 'accept was posted');
  assert.equal(post.method, 'POST');
  assert.equal(post.url, `/api/life/moments/${card.moment_id}/accept`);
  assert.equal(post.body.version, 7);
  assert.deepEqual(post.body.left_out, []);
});
