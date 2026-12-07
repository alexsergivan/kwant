// RED PROOF for browser-outage-self-heals BR-01 (Pixel, Dec 7 2026). Never merge. Fails on main: the outage shows a
// red role=alert banner and the "needs a look" empty state. Passes with the fix (pixel-browser-outage-calm).
import assert from 'node:assert/strict';
import test from 'node:test';
import { loadBundled } from './bundle.mjs';

globalThis.localStorage ??= { getItem: () => null, setItem: () => {} };
const m = await loadBundled(`
  export { VirtualMachinePane } from './src/components/VirtualMachinePane';
  export { renderToStaticMarkup } from 'react-dom/server.browser';
  export { createElement } from 'react';
`);
const STATUS = 'Sandbox browser is unavailable. Check that Docker is running, then restart the browser.';
const out = m.renderToStaticMarkup(m.createElement(m.VirtualMachinePane, { isOpen: true, onClose: () => {}, teamId: 'k1', teamName: 'NewsScout', isRunning: false, browserError: STATUS }));

test('BR-01: kwant’s browser being down is no red alert', () => {
  assert.doesNotMatch(out, /role="alert"/);
});
test('BR-01: no jargon and no ask to fix kwant in the visible text', () => {
  assert.doesNotMatch(out.replace(/<[^>]*>/g, ' '), /Sandbox|Docker|\bhost\b|Try Restart browser|needs a look/i);
});
