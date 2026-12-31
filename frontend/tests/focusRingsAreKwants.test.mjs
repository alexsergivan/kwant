// focus-rings-are-kwants: with the Tab key every control shows kwant's ring: 2 px, in kwant's colour, and whole. One rule in
// modern.css gives it to controls without a ring of their own. In a real browser: jsdom has no :focus-visible and no layout.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, openRings, readRing } from './focusRingsPage.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const COLOR = { dark: 'rgb(179, 165, 255)', light: 'rgb(91, 68, 212)' }; // --kw-focus
const WIDTHS = [390, 1440];
/** `inside`: in a list or bar that would cut off a ring around it, or, at that width only, beside a word it would touch. */
const PLACES = [
  { place: "a bot's tools, a row", view: 'picker', at: '#agent-more-options li [role="switch"]', inside: true },
  { place: "a tool server's switch", view: 'tools', at: '[role="switch"][aria-label="Pause Files"]', inside: 390 },
  { place: 'the violet button of a new space', view: 'space', at: 'button.bg-sky-600' },
  { place: 'a folder in the path', view: 'folder', at: '[title="/home/ann"]', inside: true },
  { place: 'a tab of Loose ends', view: 'loose', at: '[role="tab"][aria-selected="false"]', inside: true },
  { place: "a letter's PDF", view: 'letter', at: 'a[href="/bill.pdf"]', inside: true },
  { place: "a letter's photo", view: 'letter', at: 'a[href="/page-2.png"]', inside: true },
  { place: "a tab of the bot's computer", view: 'computer', at: 'button.border-b-2', inside: true },
  { place: 'the lines of a review', view: 'review', at: 'figure pre', inside: true },
];

describe('focus rings', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildRings(); // first: a browser left open by a failed build would keep the run waiting
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const on = async (view, use, over = {}, css = app.css) => {
    const page = await openRings(browser, { ...app, css }, { view, width: 1440, ...over });
    try { await use(page); assert.deepEqual(page.errors, []); } finally { await page.context().close(); }
  };
  const settled = (page) => page.evaluate(async () => { for (let i = 0; i < 3; i++) await new Promise((r) => requestAnimationFrame(r)); });
  /** Presses Tab until `at` has focus. */
  const tabTo = async (page, at) => {
    for (let i = 0; i < 120; i++) {
      await page.keyboard.press('Tab');
      if (await page.evaluate((at) => document.activeElement === document.querySelector(at), at)) return settled(page);
    }
    assert.fail(`Tab never reached ${at}`);
  };
  const look = ({ style, width, color, offset, cut }) => ({ style, width, color, offset, cut });
  /** The sides of the ring you really see: the middle of each side, in a picture of the page. */
  const drawn = async (page, { box, offset, color }) => {
    const png = (await page.screenshot()).toString('base64'), d = parseFloat(offset) + 1;
    return page.evaluate(async ({ png, box, d, color }) => {
      const img = new Image(); img.src = `data:image/png;base64,${png}`; await img.decode();
      const c = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }).getContext('2d'); c.drawImage(img, 0, 0);
      const want = color.match(/\d+/g).map(Number), x = box.x + box.width / 2, y = box.y + box.height / 2;
      const seen = (px, py) => { const { data } = c.getImageData(Math.floor(px) - 1, Math.floor(py) - 1, 3, 3); for (let i = 0; i < data.length; i += 4) if (want.every((v, k) => Math.abs(v - data[i + k]) < 8)) return true; return false; };
      return Object.entries({ left: seen(box.x - d, y), right: seen(box.x + box.width + d, y), top: seen(x, box.y - d), bottom: seen(x, box.y + box.height + d) }).filter(([, v]) => v).map(([k]) => k);
    }, { png, box, d, color });
  };

  for (const { place, view, at, inside } of PLACES) {
    test(`${place}: Tab shows kwant's ring, 2 px and whole, dark and light, at 390 and 1440 px`, () => on(view, async (page) => {
      await tabTo(page, at);
      for (const width of WIDTHS) for (const theme of ['dark', 'light']) {
        await page.setViewportSize({ width, height: 900 });
        await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);
        await page.keyboard.press('Shift+Tab');
        await tabTo(page, at);
        const ring = await page.evaluate(readRing), where = `${width} px, ${theme}`;
        assert.deepEqual(look(ring), { style: 'solid', width: '2px', color: COLOR[theme], offset: inside === true || inside === width ? '-2px' : '2px', cut: [] }, where);
        assert.deepEqual(await drawn(page, ring), ['left', 'right', 'top', 'bottom'], where);
      }
    }));
  }

  for (const width of WIDTHS) {
    test(`a dialog that scrolls, at ${width} px: every control Tab reaches has a whole ring, and none is the browser's own`, () => on('picker', async (page) => {
      const wrong = [];
      let first, stops = 0;
      for (; stops < 120; stops++) {
        await page.keyboard.press('Tab');
        await settled(page);
        const ring = await page.evaluate(readRing), key = ring && `${ring.name} ${ring.cls}`;
        if (!ring || key === first) break;
        first ??= key;
        if (ring.style === 'auto' || (ring.style === 'solid' && ring.offset === '2px' && ring.cut.length)) wrong.push([ring.name, ring.style, ring.cut]);
      }
      assert.ok(stops > 15 && stops < 120, `${stops} stops`);
      assert.deepEqual(wrong, []);
    }, { width, height: 700 }));
  }

  test("Firefox, where Tailwind's reset has a ring of its own: kwant's ring is the one you see", async () => {
    assert.match(app.css, /:-moz-focusring/, 'the reset has it');
    await on('tools', async (page) => {
      await tabTo(page, PLACES[1].at);
      assert.deepEqual(look(await page.evaluate(readRing)), { style: 'solid', width: '2px', color: COLOR.dark, offset: '2px', cut: [] });
    }, {}, app.css.replaceAll(':-moz-focusring', ':focus-visible')); // what Firefox takes it for; Chrome would drop the rule
  });

  test('guard: a ring, a distance or an outline-none a control sets itself stays as it is', () => on('kit', async (page) => {
    const seen = {};
    for (const id of ['own', 'own-near', 'own-field']) { await tabTo(page, `#${id}`); seen[id] = look(await page.evaluate(readRing)); }
    const sky = (n) => page.evaluate((n) => { const e = document.body.appendChild(document.createElement('i')); e.style.color = `rgb(var(--kw-sky-${n}))`; const c = getComputedStyle(e).color; e.remove(); return c; }, n);
    assert.deepEqual(seen.own, { style: 'solid', width: '2px', color: await sky(400), offset: '2px', cut: [] });
    assert.deepEqual(seen['own-near'], { style: 'solid', width: '2px', color: await sky(500), offset: '0px', cut: [] });
    assert.equal(seen['own-field'].style, 'none', 'its border shows focus, not both');
  }));

  test('guard: a click or a tap shows no ring', async () => {
    for (const { view, at } of PLACES.slice(0, 2)) for (const touch of [false, true]) await on(view, async (page) => {
      await page.locator(at).first()[touch ? 'tap' : 'click']();
      await settled(page);
      assert.deepEqual(await page.evaluate((at) => { const e = document.querySelector(at); return [document.activeElement === e, getComputedStyle(e).outlineStyle]; }, view === 'tools' ? '[data-server-card="files"] [role="switch"]' : at), [true, 'none'], `${view}, ${touch ? 'tap' : 'click'}`);
    }, { touch });
  });

  test("guard: focus that moves into a dialog's own panel shows no ring", () => on('kit', async (page) => {
    await page.keyboard.press('Tab');
    await page.evaluate(() => document.querySelector('#panel').focus());
    const ring = await page.evaluate(readRing);
    assert.deepEqual([ring.name, ring.style], ['Panel', 'none']);
  }));
});
