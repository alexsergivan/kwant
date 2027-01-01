// wrong-value-has-a-red-border: a red border means that what is typed or picked here is wrong. When sending or saving
// failed, only the words say so, and a screen reader isn't told the value is wrong either.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, hasFocus, openRings, readRing } from './focusRingsPage.mjs';
import { redBorder, setTheme } from './fieldMistakePlaces.mjs';
import { WRONG } from './wrongValuePlaces.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

/** In the page: marks what has the border, the field or the box around it, and says how the field looks. */
const look = ([at, box]) => {
  const e = document.querySelector(at);
  let b = e;
  if (box) for (b = e.parentElement; b && getComputedStyle(b).borderTopWidth === '0px'; ) b = b.parentElement;
  document.querySelector('[data-edge]')?.removeAttribute('data-edge');
  b.dataset.edge = '';
  return { invalid: e.getAttribute('aria-invalid') === 'true', focus: document.activeElement === e, width: getComputedStyle(b).borderTopWidth, shadow: /[1-9]px/.test(getComputedStyle(e).boxShadow) };
};
/** In the page: the two colours kwant's rings come in, the same violet from two names. */
const violets = () => ['var(--kw-focus)', 'rgb(var(--kw-sky-400))'].map((c) => { const e = document.body.appendChild(document.createElement('i')); e.style.color = c; const { color } = getComputedStyle(e); e.remove(); return color; });

describe('a wrong value has a red border', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildRings();
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const on = async (view, width, use) => {
    const page = await openRings(browser, app, { view, width });
    try { await use(page); assert.deepEqual(page.errors, []); } finally { await page.context().close(); }
  };
  const isRed = async (page, { place, at, box, own }, width) => {
    await page.locator(`${at}[aria-invalid="true"]`).first().waitFor();
    await hasFocus(page, at, `${place}, ${width} px`);
    for (const theme of ['dark', 'light']) {
      await setTheme(page, theme);
      const where = `${place}, ${width} px, ${theme}`, now = await page.evaluate(look, [at, box]), ring = await page.evaluate(readRing, '[data-edge]');
      assert.deepEqual([now.focus, now.width, await page.evaluate(redBorder, at)], [true, '1px', 1], `${where}: red while you are in it`);
      if (own) assert.ok(now.shadow, `${where}: its ring`);
      else assert.deepEqual([ring.style, ring.width, ring.offset, ring.cut, (await page.evaluate(violets)).includes(ring.color)], ['solid', '2px', '2px', [], true], `${where}: kwant's ring, whole (${ring.color})`);
      await page.evaluate(() => { globalThis.was = document.activeElement; was.blur(); });
      if (await page.locator(`${at}[aria-invalid="true"]`).count()) assert.equal(await page.evaluate(redBorder, at), 1, `${where}: red without the focus`);
      await page.evaluate(() => was.focus());
    }
  };

  for (const p of WRONG) {
    test(`${p.place}: a wrong value has a solid red border and kwant's ring, dark and light`, async () => {
      await Promise.all([390, 1440].map((width) => on(p.view, width, async (page) => {
        await page.keyboard.press('Tab');
        await p.open?.(page);
        for (const make of [p.wrong, p.refused].filter(Boolean)) { await make(page); await isRed(page, p, width); }
        if (p.fine) assert.deepEqual([await page.evaluate(redBorder, p.fine), await page.locator(p.fine).getAttribute('aria-invalid')], [null, null], 'the other field is fine');
      })));
    });
    if (p.failed) test(`${p.place}: when a good value couldn't be sent or saved, only the words say so`, async () => {
      await on(p.view, 390, async (page) => {
        await p.open?.(page);
        await p.failed(page);
        const words = page.locator('[role="alert"]').filter({ hasText: p.says });
        await words.first().waitFor();
        await page.locator(p.at).first().focus();
        for (const theme of ['dark', 'light']) {
          await setTheme(page, theme);
          assert.deepEqual([(await page.evaluate(look, [p.at, p.box])).invalid, await page.evaluate(redBorder, p.at)], [false, null], `${p.place}, ${theme}`);
        }
      });
    });
  }

  test('the "Team" picker above "Repo to watch" on a phone is 44 px high, like the field under it; on a desktop it keeps its 34 px', async () => {
    await Promise.all([320, 390, 1440].map((width) => on('repo-team', width, async (page) => {
      await page.locator('[data-dv-norepo-action]').first().focus();
      await page.keyboard.press('Enter');
      await page.locator('[data-dv-team-pick]').waitFor();
      const heights = await Promise.all(['[data-dv-team-pick]', '[data-dv-link-form] input'].map(async (at) => (await page.locator(at).boundingBox()).height));
      assert.deepEqual(heights, width < 640 ? [44, 44] : [34, 34], `${width} px`);
    })));
  });
});
