// A build ships the CHANGELOG sections as their own JSON file (vite.config.ts kwnt-whats-new): the virtual module's
// `changelog` is then its URL. The sheet fetches it once, and shows "All changes" when it arrives; a failed fetch
// still opens the sheet, without "All changes", and the next open tries again.
import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/s/spc_default', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'Element', 'Node', 'Event', 'MouseEvent', 'KeyboardEvent', 'MutationObserver', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  if (k in dom.window) Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const entry = JSON.parse(readFileSync(new URL('../src/whatsnew/0.7.5.json', import.meta.url), 'utf8'));
const ui = await loadBundled(
  `
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { WhatsNewHost } from './src/components/WhatsNewSheet';
  export { openWhatsNew } from './src/whatsNewSheet';
`,
  { whatsNew: { entries: [entry], changelog: '/assets/whatsnew-notes-x.json' } },
);

const calls = [];
let answer = () => new Response(JSON.stringify({ '0.7.5': '### Fixed\n- Older.' }), { status: 200 });
globalThis.fetch = async (url) => {
  calls.push(String(url));
  return answer();
};
const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setTimeout(r, 0));
};
const sheet = () => document.querySelector('[data-whats-new] [role="dialog"]');
const close = async () => {
  sheet().querySelector('[data-whats-new-done]').dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

const el = document.createElement('div');
document.body.append(el);
const root = ui.createRoot(el);
root.render(ui.React.createElement(ui.WhatsNewHost, { onOpen() {}, firstVersion: '0.7.5', latest: null }));
await settle();

test('a failed fetch opens the sheet without All changes; the next open fetches again and shows it, then never again', async () => {
  answer = () => new Response('nope', { status: 500 });
  ui.openWhatsNew('0.7.5');
  await settle();
  assert.ok(sheet(), 'the sheet opens');
  assert.doesNotMatch(sheet().textContent, /All changes/);
  await close();

  answer = () => new Response(JSON.stringify({ '0.7.5': '### Fixed\n- Older.' }), { status: 200 });
  ui.openWhatsNew('0.7.5');
  await settle();
  assert.match(sheet().textContent, /All changes/);
  await close();

  ui.openWhatsNew('0.7.5');
  await settle();
  assert.match(sheet().textContent, /All changes/);
  assert.deepEqual(calls, ['/assets/whatsnew-notes-x.json', '/assets/whatsnew-notes-x.json'], 'fetched once after the failure, then kept');
  root.unmount();
});
