// open-line-stays-without-the-strip: the last ask above the line can go while the person is on the line's Open (another
// tab answered it). The line stays as it is, and so does the focus on it.
import assert from 'node:assert/strict';
import test from 'node:test';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
const g = globalThis;
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLImageElement', 'Element', 'Node', 'Event', 'FocusEvent', 'MouseEvent', 'KeyboardEvent', 'DOMParser', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (!(k in dom.window)) continue;
  Object.defineProperty(g, k, { value: dom.window[k], configurable: true, writable: true });
}
g.IS_REACT_ACT_ENVIRONMENT = false;
g.ResizeObserver = g.window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
g.window.matchMedia = (q) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
g.fetch = g.window.fetch = async () => ({ ok: false, status: 404, json: async () => ({}), text: async () => '' });

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { NeedsYouStrip } from './src/components/NeedsYouStrip';
`);

const NOW = Date.parse('2026-12-26T12:00:00Z');
const ask = { kind: 'question', id: 'q1', kwant_id: 'art', kwant_name: 'GameArt', title: 'Which font?', summary: 'Which font?', question: 'Which font?', status: 'open',
  timestamp: new Date(NOW - 60_000).toISOString(), link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, message_id: 'm1', retry: null };
const elsewhere = { kwantId: 'art', name: 'GameArt', avatar: 'fox', text: 'GameArt needs you in its thread', onOpen: () => {} };

test('the line and the focus on its Open stay when the last ask above it is answered, and when a new one comes', async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = m.createRoot(host);
  const draw = (asks) => m.flushSync(() => root.render(m.React.createElement(m.NeedsYouStrip, { asks, elsewhere, now: NOW, onAction: async () => {}, onDismiss: async () => {} })));
  const strip = () => host.querySelector('[data-needs-you-strip]');
  try {
    draw([ask]);
    const line = host.querySelector('[data-needs-elsewhere]'), open = line.querySelector('[data-elsewhere-open]');
    open.focus();
    draw([]);
    for (let i = 0; i < 100 && strip(); i++) await new Promise((r) => setTimeout(r, 20));
    assert.ok(!strip(), 'the strip is gone');
    // Compared as true or false: a failed comparison of elements prints the whole page.
    assert.ok(host.querySelector('[data-needs-elsewhere]') === line, 'the same line');
    assert.ok(document.activeElement === open, 'focus is still on Open');
    draw([ask]);
    assert.ok(strip());
    assert.ok(document.activeElement === open, 'focus is still on Open');
  } finally {
    m.flushSync(() => root.unmount());
    host.remove();
  }
});
