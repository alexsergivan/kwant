// On a phone, What's new closes when it is slid down by its handle or its header. jsdom has no touch: whether a finger
// scrolls the list or slides the sheet is the browser's own decision, so this sends real touches to a real browser.
// Every touch carries its own time, so a slow slide and a flick are the same on a slow computer.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
// Only the sheet, over one button as large as the window: it opens the sheet, and any press that gets through hits it.
const ENTRY = `
import { createRoot } from 'react-dom/client';
import { applyAppearance } from './src/appearance';
import { WhatsNewHost } from './src/components/WhatsNewSheet';
import { openWhatsNew } from './src/whatsNewSheet';
localStorage.setItem('kwant:whatsnew:seen', '9.9.9');
applyAppearance();
window.presses = 0;
createRoot(document.getElementById('root')).render(<>
  <button data-chat-header className="fixed inset-0" onClick={() => { window.presses++; openWhatsNew('9.9.9'); }}>Behind</button>
  <WhatsNewHost firstVersion="9.9.9" onOpen={() => {}} />
</>);
`;
const lines = (n) => Array.from({ length: n }, (_, i) => `Fix ${i + 1}: a line that is long enough to wrap on a small phone.`);
const CONTENT = {
  entries: [{ version: '9.9.9', date: '2026-12-26', highlights: [{ id: 'a', title: 'A new thing', text: 'What it does.', image: null, open: null }], fixes: lines(15), more: 45 }],
  changelog: { '9.9.9': `### Fixed\n${lines(60).map((l) => `- ${l}`).join('\n')}` },
};

describe('What’s new on a phone slides down to close', { skip, timeout: 180000, concurrency: 4 }, () => {
  let browser, app;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(ENTRY, CONTENT), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(errors, []);
  });

  /** What's new, opened by a press on the button behind it. */
  async function open(t, { width = 390, height = 844, motion = false, all = false, touch = width < 768 } = {}) {
    const device = { newContext: (o) => browser.newContext({ ...o, hasTouch: touch, isMobile: touch }) };
    const page = await openApp(device, app, { width, height, motion, api: server({ turns: [] }) });
    page.setDefaultTimeout(10000);
    t.after(async () => { errors.push(...page.errors); await page.context().close(); });
    const sheet = page.locator('[data-whats-new] [role="dialog"]');
    await page.locator('[data-chat-header]').click();
    await sheet.waitFor();
    if (all) await sheet.getByRole('button', { name: 'All changes' }).click();
    // The browser hands over the last move with its next frame.
    const top = () => sheet.evaluate(async (e) => { for (let i = 0; i < 3; i++) await new Promise((r) => requestAnimationFrame(r)); return e.getBoundingClientRect().top; });
    const still = () => sheet.evaluate(async (e) => { await Promise.all(e.getAnimations().map((a) => a.finished)); return e.getBoundingClientRect().top; });
    const rest = await still();
    const middle = async (selector) => { const b = await sheet.locator(selector).first().boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
    return { page, sheet, top, still, rest, middle, finger: await finger(page) };
  }

  /** One finger: `slide(from, down, ms)` moves it in `steps` and leaves it on the glass. */
  async function finger(page) {
    const cdp = await page.context().newCDPSession(page);
    let now = Date.now() / 1000, x, y;
    const send = (type, points, ms = 0) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points, timestamp: (now += ms / 1000) });
    return {
      async slide([fromX, fromY], down, ms = 800, steps = 8) {
        [x, y] = [fromX, fromY];
        await send('touchStart', [{ x, y, id: 1 }]);
        for (let i = 1; i <= steps; i++) await send('touchMove', [{ x, y: (y = fromY + (down * i) / steps), id: 1 }], ms / steps);
      },
      /** `held`: how long it stays where it is before it leaves. */
      lift: (held = 300) => send('touchEnd', [], held),
      second: () => send('touchStart', [{ x, y, id: 1 }, { x: 200, y: 600, id: 2 }], 20),
      taken: () => send('touchCancel', [], 20),
    };
  }
  const near = (is, should, what) => assert.ok(Math.abs(is - should) <= 2, `${what}: ${is}, not ${should}`);
  const closed = async ({ page, sheet }) => {
    await sheet.waitFor({ state: 'detached' });
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => window.presses), 1, 'nothing behind it was pressed');
    assert.ok(await page.evaluate(() => document.activeElement.matches('[data-chat-header]')), 'focus is back where it was');
  };
  const back = async (s) => {
    await s.page.waitForTimeout(400);
    near(await s.still(), s.rest, 'back in its place');
  };

  test('by the handle, past 96 px: it follows the finger and closes', async (t) => {
    const s = await open(t, { motion: true });
    await s.finger.slide(await s.middle('div'), 110);
    near(await s.top(), s.rest + 110, 'under the finger');
    await s.finger.lift();
    await closed(s);
  });

  test('by the title on All changes: it follows the finger and closes', async (t) => {
    const s = await open(t, { all: true, width: 360, height: 740 });
    await s.finger.slide(await s.middle('h2'), 110);
    near(await s.top(), s.rest + 110, 'under the finger');
    await s.finger.lift();
    await closed(s);
  });

  test('let go before 96 px: it goes back, and a slide upwards moves nothing', async (t) => {
    const s = await open(t, { motion: true });
    await s.finger.slide(await s.middle('h2'), 85);
    near(await s.top(), s.rest + 85, 'under the finger');
    await s.finger.lift();
    await back(s);
    await s.finger.slide(await s.middle('h2'), -60);
    near(await s.top(), s.rest, 'upwards');
    await s.finger.lift();
    await back(s);
  });

  test('a low sheet closes past a quarter of its height', async (t) => {
    const s = await open(t, { width: 640, height: 320 });
    await s.finger.slide(await s.middle('h2'), 60);
    await s.finger.lift();
    await back(s);
    await s.finger.slide(await s.middle('h2'), 80);
    await s.finger.lift();
    await closed(s);
  });

  test('a quick flick closes it before 96 px, a calm slide as short as that does not', async (t) => {
    const s = await open(t);
    await s.finger.slide(await s.middle('h2'), 60, 240);
    await s.finger.lift(8);
    await back(s);
    await s.finger.slide(await s.middle('h2'), 60, 112);
    await s.finger.lift(8);
    await closed(s);
  });

  test('a flick closes it on a slow phone too, which sees the finger only once on its way', async (t) => {
    const s = await open(t);
    await s.finger.slide(await s.middle('h2'), 60, 90, 1);
    await s.finger.lift(18);
    await closed(s);
  });

  test('with a mouse in a narrow window it closes too, and the click stays with the sheet', async (t) => {
    const s = await open(t, { width: 600, touch: false });
    const [x, y] = await s.middle('h2');
    await s.page.mouse.move(x, y);
    await s.page.mouse.down();
    await s.page.mouse.move(x, y + 150, { steps: 8 });
    near(await s.top(), s.rest + 150, 'under the mouse');
    await s.page.mouse.up();
    await closed(s);
  });

  for (const [what, gone] of [
    ['a second finger', (s) => s.finger.second()],
    ['a touch that is taken away', (s) => s.finger.taken()],
    ['a phone that is turned', (s) => s.page.setViewportSize({ width: 700, height: 390 })],
  ]) {
    test(`${what} in the middle of a slide: it goes back and stays open`, async (t) => {
      const s = await open(t);
      await s.finger.slide(await s.middle('h2'), 150);
      near(await s.top(), s.rest + 150, 'under the finger');
      await gone(s);
      await s.page.waitForFunction(() => {
        const e = document.querySelector('[data-whats-new] [role="dialog"]');
        return e && Math.abs(e.getBoundingClientRect().bottom - innerHeight) <= 2;
      });
      if (what !== 'a touch that is taken away') await s.finger.lift();
      await s.page.waitForTimeout(400);
      assert.equal(await s.sheet.count(), 1);
    });
  }

  test('guard: a finger on the list scrolls it and never moves the sheet, also at its top', async (t) => {
    for (const all of [false, true]) {
      const s = await open(t, { all });
      const list = all ? '[data-whats-new-all]' : '[role="group"]';
      const scrolled = () => s.sheet.locator(list).evaluate((e) => e.scrollTop);
      const [x, y] = await s.middle(list);
      await s.finger.slide([x, y - 100], 250);
      near(await s.top(), s.rest, 'pulled down at the top of the list');
      await s.finger.lift(8);
      await s.finger.slide([x, y], -200);
      await s.finger.lift();
      await s.page.waitForFunction((l) => document.querySelector(`[data-whats-new] ${l}`).scrollTop > 100, list);
      const far = await scrolled();
      await s.finger.slide([x, y], 90);
      await s.finger.lift();
      await s.page.waitForFunction(([l, f]) => document.querySelector(`[data-whats-new] ${l}`).scrollTop < f, [list, far]);
      near(await s.top(), s.rest, 'scrolled back up');
      assert.equal(await s.sheet.count(), 1);
    }
  });

  test('guard: a press on a button in the header stays a press', async (t) => {
    const s = await open(t, { all: true });
    const button = 'button:has-text("What’s new")';
    await s.finger.slide(await s.middle(button), 150);
    near(await s.top(), s.rest, 'a finger that starts on a button');
    await s.finger.lift();
    await s.page.touchscreen.tap(...(await s.middle(button)));
    await s.sheet.locator('[role="group"]').waitFor();
    await s.page.touchscreen.tap(...(await s.middle('[aria-label="Close"]')));
    await closed(s);
  });

  test('guard: on a desktop there is no handle, and dragging the header does nothing', async (t) => {
    const s = await open(t, { width: 1280 });
    const [x, y] = await s.middle('h2');
    await s.page.mouse.move(x, y);
    await s.page.mouse.down();
    await s.page.mouse.move(x, y + 200, { steps: 8 });
    near(await s.top(), s.rest, 'dragged with the mouse');
    await s.page.mouse.up();
    await s.page.waitForTimeout(300);
    assert.equal(await s.sheet.count(), 1);
    assert.equal(await s.sheet.locator('[data-sheet-handle]').count(), 0);
  });
});
