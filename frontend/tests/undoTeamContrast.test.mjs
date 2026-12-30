// "Undo team" can be read in both looks, at rest and with the mouse on it. In the light look it was white on pale pink
// and seemed switched off. The button and its dialog are the real ones, their classes go through Tailwind as in the
// build, and the colours come from the stylesheet the app loads.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { JSDOM } from 'jsdom';
import postcss from 'postcss';
import tailwind from 'tailwindcss';
import config from '../tailwind.config.js';
import { loadBundled } from './bundle.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/' });
dom.window.matchMedia = (media) => ({ matches: false, media, addEventListener() {}, removeEventListener() {} });
Object.assign(globalThis, { window: dom.window, document: dom.window.document });
const { h, createRoot, flushSync, UndoTeamConfirm } = await loadBundled(`
  export { createElement as h } from 'react';
  export { createRoot } from 'react-dom/client';
  export { flushSync } from 'react-dom';
  export { UndoTeamConfirm } from './src/components/TeamNeedsCard';
`);
flushSync(() => createRoot(document.body.appendChild(document.createElement('div'))).render(h(UndoTeamConfirm, { label: 'Inbox', handle: 'inbox', teamName: 'inbox', botNames: ['Drafter'], skills: 1, routine: false, messages: 1, onKeep() {}, onUndo() {} })));
const dialog = document.querySelector('[data-undo-confirm]');
const button = [...dialog.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Undo team');

const look = postcss.parse(readFileSync(new URL('../src/styles/generated/look.css', import.meta.url), 'utf8'));
/** The value of a colour variable like --kw-bad-rgb in one look. */
const token = (theme, name) => {
  let value;
  look.walkDecls(name, (d) => { if (d.parent.selector?.includes(`[data-theme="${theme}"]`)) value = d.value; });
  assert.ok(value, `${name} in the ${theme} look`);
  return value;
};

/** What an element's own classes paint for `prop`: [r, g, b, alpha], the last rule wins, as in the browser. */
const painted = async (el, prop, theme, hover) => {
  const { root } = await postcss([tailwind({ ...config, content: [{ raw: `<i class="${el.className}"></i>` }] })]).process('@tailwind utilities;', { from: undefined });
  const vars = {};
  let value;
  root.walkRules((r) => {
    if (/:(disabled|focus)/.test(r.selector) || (r.selector.endsWith(':hover') && !hover)) return;
    r.walkDecls((d) => {
      if (d.prop.startsWith('--')) vars[d.prop] = d.value;
      if (d.prop === prop) value = d.value;
    });
  });
  assert.ok(value, `${prop} of "${el.className}"`);
  const flat = value.replace(/var\((--[\w-]+)(?:, *[^)]*)?\)/g, (_, name) => vars[name] ?? token(theme, name));
  const parts = /^rgb\((\d+) (\d+) (\d+) \/ ([\d.]+)\)$/.exec(flat);
  assert.ok(parts, `a colour this test can read: ${value} is ${flat}`);
  return parts.slice(1).map(Number);
};
const over = ([r, g, b, a], under) => [r, g, b].map((v, i) => v * a + under[i] * (1 - a));
const lum = (c) => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

for (const theme of ['light', 'dark']) {
  for (const hover of [false, true]) {
    test(`"Undo team" can be read ${hover ? 'with the mouse on it' : 'at rest'} (${theme})`, async (t) => {
      const under = over(await painted(dialog, 'background-color', theme, false), [0, 0, 0]);
      const fill = over(await painted(button, 'background-color', theme, hover), under);
      const words = over(await painted(button, 'color', theme, hover), fill);
      const got = ratio(words, fill);
      t.diagnostic(`${got.toFixed(2)}:1`);
      assert.ok(got >= 4.5, `${got.toFixed(2)}:1, needs 4.5:1`);
    });
  }
}
