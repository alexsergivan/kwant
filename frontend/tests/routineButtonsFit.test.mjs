// The Routines page on a phone: a routine's four buttons (every icon at its full size, or none at all) and the add box's
// text. jsdom has no widths, so this measures the real page in a real browser, with a touch screen like a phone's.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { ROUTINES, buildPage, chrome, openPage, readAddBox, readRows } from './routinesPage.mjs';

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
  let browser, desktop;
  const phones = {}; // one page per text size, so the sizes can be measured side by side
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    const app = await buildPage();
    const open = async (textSize, options) => {
      const page = await openPage(browser, app, options);
      await page.evaluate((size) => { document.documentElement.dataset.textSize = String(size); }, textSize);
      return page;
    };
    const sizes = [100, 115, 90];
    const [wide, ...small] = await Promise.all([open(100, { width: 1280 }), ...sizes.map((size) => open(size, { width: 390, touch: true }))]);
    desktop = wide;
    sizes.forEach((size, i) => { phones[size] = small[i]; });
    assert.equal(await phones[100].evaluate(() => matchMedia('(pointer: coarse)').matches), true, 'the phone has no touch screen');
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual([desktop, ...Object.values(phones)].flatMap((page) => page?.errors ?? []), []);
  });
  async function rowsAt(width, textSize = 100, page = phones[textSize]) {
    await page.setViewportSize({ width, height: 900 });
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
    const sizes = await Promise.allSettled([100, 115, 90].map(async (size) => {
      for (let width = 320; width < 640; width += width < 440 ? 4 : 40) fits(await rowsAt(width, size), `${width} px, text ${size}%`);
    }));
    for (const size of sizes) if (size.status === 'rejected') throw size.reason; // only now: no size still resizes its page during the next test
  });

  test('phone, 320 px, text 115%: Run now keeps 4 px beside its words and Edit is 44 px wide, also in the row just started', async () => {
    const rows = await rowsAt(320, 115);
    fits(rows, '320 px, text 115%');
    for (const [id, { buttons }] of Object.entries(rows)) {
      assert.ok(buttons.every((b) => b.width >= 44 && b.height >= 44), id);
      buttons.forEach((b, i) => assert.ok(Math.abs(b.width - rows.plain.buttons[i].width) < 0.5, `${id}: ${b.name} is not as wide as in the other rows`));
    }
  });

  test("phone, a row narrower than the page's (Edit bot at 320 px, text 115%): no word reaches its button's edge", async () => {
    const width = (px) => phones[115].evaluate((w) => { for (const run of document.querySelectorAll('[data-routine-run]')) run.parentElement.style.width = w; }, px);
    await width('214.8px');
    try {
      fits(await rowsAt(320, 115), 'Edit bot', 0);
    } finally {
      await width('');
    }
  });

  for (const width of [320, 344, 360, 375, 390, 430]) {
    test(`phone, ${width} px: the add box shows its whole text, also with larger text`, async () => {
      for (const size of [100, 115]) {
        await phones[size].setViewportSize({ width, height: 900 });
        const box = await readAddBox(phones[size]);
        assert.ok(box.text && box.width <= box.room, `text ${size}%: "${box.text}" is ${box.width} px wide in ${box.room} px`);
        assert.equal(box.name, 'Add a routine');
      }
    });
  }

  test('desktop, guard: the add box and the four buttons are where they were', async () => {
    const { plain } = await rowsAt(1280, 100, desktop), box = await readAddBox(desktop);
    assert.equal(box.text, 'Add a routine, like "every Monday at 9 sum up the week", press Enter');
    assert.deepEqual(box.boxes, [[0, 1024, 46], [36, 901, 36], [945, 72, 44]]);
    assert.deepEqual(plain.buttons.map((b) => [Math.round(b.left - plain.cardLeft), Math.round(b.width), b.height]), [[49, 83, 26], [138, 89, 26], [233, 55, 26], [294, 70, 26]]);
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
      for (const [id, { buttons, cardLeft }] of Object.entries(await rowsAt(width, 100, desktop))) {
        assert.deepEqual(buttons.map((b) => [b.name, Math.round(b.before), Math.round(b.after), b.height]), NAMES.map((n) => [n, 8, 8, 26]), `${width} px, ${id}`);
        assert.deepEqual(buttons.map((b) => b.icons.map((i) => i.width)), [[11], [11, 11], [11], [11]], `${width} px, ${id}`);
        assert.equal(Math.round(buttons[0].left - cardLeft), 1 + 12 + 36, `${width} px, ${id}`);
        for (let i = 1; i < 4; i++) assert.equal(Math.round(buttons[i].left - buttons[i - 1].left - buttons[i - 1].width), 6, `${width} px, ${id}`);
      }
    }
  });
});
