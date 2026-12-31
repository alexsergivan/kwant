// repo-error-reads-in-light: the errors around "Repo to watch" had a fixed pale pink, made for the dark page. In light
// that was about 1.5:1. In a real browser, because the page behind the words is painted from several layers.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, openRings } from './focusRingsPage.mjs';
import { errorText, FORM, LINE, LIST, NEW_SPACE, BOT_NAME, setTheme } from './repoErrorPlaces.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const AA = 4.5;

describe('errors around the repo to watch', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildRings();
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const on = async (place, width, use) => {
    const page = await openRings(browser, app, { view: place.view, width });
    try { await place.go(page); await use(page); assert.deepEqual(page.errors, []); } finally { await page.context().close(); }
  };
  const border = (page, at) => page.locator(at).first().evaluate((e) => getComputedStyle(e).borderTopColor);

  for (const place of [FORM, LINE, LIST]) {
    test(`${place.name}: the error is at least ${AA}:1 on its page, dark and light`, async () => {
      for (const width of [390, 1440]) await on(place, width, async (page) => {
        for (const theme of ['dark', 'light']) {
          await setTheme(page, theme);
          const { words, ratio } = await errorText(page, place.at);
          assert.match(words, place.says);
          assert.ok(ratio >= AA, `${width} px, ${theme}: ${ratio.toFixed(2)}:1`);
        }
      });
    });
  }

  test("guard: the field's border has the colour of its error, dark and light", async () => {
    await on(FORM, 1440, async (page) => {
      for (const theme of ['dark', 'light']) {
        await setTheme(page, theme);
        const rgb = (color) => color.match(/[\d.]+/g).slice(0, 3).join(' ');
        assert.equal(rgb(await border(page, FORM.field)), rgb(await page.locator(FORM.at).evaluate((e) => getComputedStyle(e).color)), theme);
      }
    });
  });

  test("a new space without a name has the same border as a bot's name that can't be used, dark and light", async () => {
    const seen = [];
    for (const place of [NEW_SPACE, BOT_NAME]) await on(place, 1440, async (page) => {
      const colors = [];
      for (const theme of ['dark', 'light']) { await setTheme(page, theme); assert.equal(await page.locator(place.field).getAttribute('aria-invalid'), 'true'); colors.push(await border(page, place.field)); }
      seen.push(colors);
    });
    assert.deepEqual(seen[0], seen[1]);
  });
});
