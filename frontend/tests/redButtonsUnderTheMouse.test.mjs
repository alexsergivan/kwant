// A red button (delete a bot, revoke, remove) can be read with the mouse on it, in both looks. A stronger red ground on hover
// took the words below 4.5 to 1 in light, just when a person decides whether to press. This finds every button of this kind in
// the source, red words on the soft red ground that change on hover, and puts a real mouse on each in a real browser with the
// app's own stylesheet. Red buttons without that ground (outlined ones, or bg-bad/10) aren't measured here.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { buildApp, findChrome } from './realApp.mjs';

const src = new URL('../src/', import.meta.url);
/** The class strings of a file: what stands between quotes, once as written and once without its ${…} parts. */
const strings = (text) => [text, text.replace(/\$\{[^{}]*\}/g, ' ')].flatMap((t) => t.split(/["'`\n]|\$\{[^{}]*\}/));
const isRedButton = (classes) => {
  const has = (c) => classes.includes(c);
  return has('text-bad') && (has('kw-hover-bad') || has('hover:bg-bad/25') || (has('bg-bad-soft') && classes.some((c) => c.startsWith('hover:'))));
};
const found = new Map(); // the classes, sorted → the classes and the files they stand in
for (const file of readdirSync(src, { recursive: true }).filter((f) => /\.tsx?$/.test(f)).sort()) {
  for (const text of strings(readFileSync(new URL(file, src), 'utf8'))) {
    const classes = text.trim().split(/\s+/);
    if (!isRedButton(classes)) continue;
    const key = [...classes].sort().join(' ');
    if (!found.has(key)) found.set(key, { classes: classes.join(' '), files: new Set() });
    found.get(key).files.add(file);
  }
}
// WorktreesTab draws its focus ring as a shadow, in a string of its own, and the red edge is a shadow too
const [, shadowRing] = /const ring = '([^']*focus-visible:ring-2[^']*)'/.exec(readFileSync(new URL('components/dev/WorktreesTab.tsx', src), 'utf8'));
const buttons = [...found.values()].map((b) => ({ classes: b.files.has('components/dev/WorktreesTab.tsx') ? `${b.classes} ${shadowRing}` : b.classes, files: [...b.files].join(', ') }));

const over = ([r, g, b, a], under) => [r, g, b].map((v, i) => v * a + under[i] * (1 - a));
const lum = (c) => {
  const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
/** The least contrast between a button's words and its ground, on any of the app's surfaces. */
const worst = (look, surfaces) => Math.min(...surfaces.map((s) => {
  const ground = over(look.ground, s);
  return ratio(over(look.words, ground), ground);
}));

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
describe('red buttons with the mouse on them', { skip }, () => {
  let browser;
  const seen = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildApp('export {};'), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    await Promise.all(['light', 'dark'].map(async (theme) => (seen[theme] = await measure(theme, app.css))));
  });
  after(() => browser?.close());

  /** Every button at rest, under the mouse, with keyboard focus, and with both. */
  async function measure(theme, css) {
    const page = await browser.newPage({ viewport: { width: 1200, height: 800 }, reducedMotion: 'reduce' });
    page.setDefaultTimeout(5000);
    // Without transitions, so that no colour is read halfway
    await page.setContent(`<html data-theme="${theme}"><style>${css} * { transition: none !important; }</style><body style="overflow:auto">${buttons.map((b) => `<div style="display:flex;padding:8px"><button type="button" class="${b.classes}">Delete</button><i>next</i></div>`).join('')}</body></html>`);
    const surfaces = await page.evaluate(() => ['canvas', 'panel', 'raised', 'sunken', 'overlay', 'bad-soft'].map((n) => getComputedStyle(document.documentElement).getPropertyValue(`--kw-${n}-rgb`).trim().split(' ').map(Number)));
    const look = (el) => el.evaluate((b) => {
      const s = getComputedStyle(b), box = b.getBoundingClientRect(), next = b.nextElementSibling.getBoundingClientRect();
      const colour = (c) => { const n = c.match(/[\d.]+/g).map(Number); return n.length === 4 ? n : [...n, 1]; };
      return { words: colour(s.color), ground: colour(s.backgroundColor), paint: [s.backgroundColor, s.borderColor, s.boxShadow].join(' | '), shadow: s.boxShadow, outline: `${s.outlineStyle} ${s.outlineWidth} ${s.outlineColor}`, place: [box.width, box.height, next.x] };
    });
    const all = [];
    for (const [i, button] of (await page.locator('button').all()).entries()) {
      const one = { ...buttons[i] };
      await page.mouse.move(1190, 1);
      one.rest = await look(button);
      await button.hover();
      one.mouse = await look(button);
      await page.keyboard.press('Tab');
      one.both = await look(button);
      await page.mouse.move(1190, 1);
      one.focus = await look(button);
      all.push(one);
    }
    await page.close();
    return { all, surfaces };
  }

  test('all of them are found', () => {
    const files = new Set(buttons.flatMap((b) => b.files.split(', ')));
    for (const file of ['DeleteBotDialog', 'CodingAgents', 'McpServersModal', 'results/Pocket', 'ApprovalsSetting', 'TeamNeedsCard']) assert.ok(files.has(`components/${file}.tsx`), `${file} has one`);
  });

  for (const theme of ['light', 'dark']) {
    test(`their words can be read (${theme})`, (t) => {
      const bad = [];
      for (const { rest, mouse, classes, files } of seen[theme].all) {
        const [still, under] = [rest, mouse].map((l) => worst(l, seen[theme].surfaces));
        t.diagnostic(`${still.toFixed(2)} at rest, ${under.toFixed(2)} under the mouse: ${files}`);
        if (under < 4.5) bad.push(`${under.toFixed(2)} to 1 in ${files}: "${classes}"`);
        // One without the soft ground at rest (bg-bad/15 in EngineAccounts) is only held to this under the mouse
        if (still < 4.5 && classes.split(' ').includes('bg-bad-soft')) bad.push(`${still.toFixed(2)} to 1 at rest in ${files}: "${classes}"`);
      }
      assert.deepEqual(bad, [], 'red words need 4.5 to 1: use kw-hover-bad (modern.css) for the hover');
    });
  }

  test('they answer the mouse without changing size or moving what is beside them', () => {
    for (const { all } of Object.values(seen)) for (const { rest, mouse, files } of all) {
      assert.notEqual(mouse.paint, rest.paint, `${files}: nothing changes under the mouse`);
      assert.deepEqual(mouse.place, rest.place, files);
    }
  });

  test('the focus ring stays with the mouse on them', () => {
    for (const { all } of Object.values(seen)) for (const { focus, both, files } of all) {
      assert.equal(both.outline, focus.outline, files);
      if (focus.shadow !== 'none') assert.ok(both.shadow.endsWith(focus.shadow), `${files}: ${focus.shadow} became ${both.shadow}`);
      if (files.includes('WorktreesTab')) assert.match(focus.shadow, / 2px/, 'its ring is a shadow');
    }
  });
});
