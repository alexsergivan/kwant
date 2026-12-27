// A routine's four buttons on a phone: every icon at its full size, or none at all. jsdom has no widths, so this
// measures the real Routines page in a real browser.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { ROUTINES, buildPage, chrome, openPage, readRows } from './routinesPage.mjs';

const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const NAMES = ['Run now', 'History', 'Edit', 'Delete'];
/** What must be true of every row on a phone, whatever its width. `least` is the room beside the words. */
function fits(rows, where, least = 4) {
  assert.deepEqual(Object.keys(rows), ROUTINES.map((r) => r.id));
  for (const [id, row] of Object.entries(rows)) {
    const at = `${where}, ${id}`, icons = row.buttons.flatMap((b) => b.icons);
    assert.deepEqual(row.buttons.map((b) => b.name), NAMES, at);
    assert.ok(icons.length === 4 || icons.length === 0, `${at}: ${icons.length} of 4 icons show`);
    assert.deepEqual(icons.filter((i) => i.width < i.size || i.height < i.size), [], `${at}: an icon is squeezed`);
    assert.equal(new Set(row.buttons.map((b) => b.top)).size, 1, `${at}: not in one row`);
    for (const b of row.buttons) {
      assert.ok(b.lines === 1 && b.before >= least && b.after >= least, `${at}: ${b.name} has ${b.before} and ${b.after} px beside it, on ${b.lines} line(s)`);
    }
    assert.equal(row.sideways, false, `${at}: wider than its card`);
  }
}

describe("a routine's buttons", { skip }, () => {
  let browser, page;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildPage(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    page = await openPage(browser, app, { width: 390 });
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(page?.errors ?? [], []);
  });
  async function rowsAt(width, textSize = 100) {
    await page.setViewportSize({ width, height: 900 });
    await page.evaluate((size) => { document.documentElement.dataset.textSize = String(size); }, textSize);
    return readRows(page);
  }

  for (const width of [390, 360]) {
    test(`phone, ${width} px: Run now's icon is as wide as History's`, async () => {
      for (const [id, { buttons: [run, history] }] of Object.entries(await rowsAt(width))) {
        assert.deepEqual([run.icons.map((i) => i.width), history.icons.map((i) => i.width)], [[11], [11]], id);
      }
    });
  }

  for (const width of [320, 360, 375, 390, 430]) {
    test(`phone, ${width} px: four whole buttons in one row, 44 px high`, async () => {
      const rows = await rowsAt(width);
      fits(rows, `${width} px`);
      for (const [id, row] of Object.entries(rows)) assert.ok(row.buttons.every((b) => b.height >= 44), id);
    });
  }

  test('phone, every width: no icon is squeezed and no word is cut, also with larger or smaller text', async () => {
    for (const size of [100, 115, 90]) {
      for (let width = 320; width < 640; width += width < 440 ? 4 : 40) fits(await rowsAt(width, size), `${width} px, text ${size}%`);
    }
  });

  test('phone: a line under the buttons takes the full width and moves none of them', async () => {
    for (const width of [320, 360, 390]) {
      const { plain, started, hint } = await rowsAt(width);
      for (const row of [started, hint]) {
        assert.deepEqual(row.notices.map((n) => [n.left, n.width]), [[0, row.room]], `${width} px`);
        assert.ok(row.notices[0].top >= row.buttons[0].top + row.buttons[0].height, `${width} px: beside the buttons`);
        row.buttons.forEach((b, i) => assert.ok(Math.abs(b.left - plain.buttons[i].left) < 0.5 && Math.abs(b.width - plain.buttons[i].width) < 0.5, `${width} px: ${b.name} moved`));
      }
    }
  });

  test('desktop, guard: small buttons side by side, each as wide as its words', async () => {
    for (const width of [640, 1280]) {
      for (const [id, { buttons, cardLeft }] of Object.entries(await rowsAt(width))) {
        assert.deepEqual(buttons.map((b) => [b.name, Math.round(b.before), Math.round(b.after), b.height]), NAMES.map((n) => [n, 8, 8, 26]), `${width} px, ${id}`);
        assert.deepEqual(buttons.map((b) => b.icons.map((i) => i.width)), [[11], [11, 11], [11], [11]], `${width} px, ${id}`);
        assert.equal(Math.round(buttons[0].left - cardLeft), 1 + 12 + 36, `${width} px, ${id}`);
        for (let i = 1; i < 4; i++) assert.equal(Math.round(buttons[i].left - buttons[i - 1].left - buttons[i - 1].width), 6, `${width} px, ${id}`);
      }
    }
  });
});
