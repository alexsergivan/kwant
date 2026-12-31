// The "Needs you" strip's buttons are switched off while they work, and a browser takes the focus off such a button. When
// the press fails, the focus is back on it. jsdom keeps the focus there, so this runs the real app in a real browser.
// Tests named "guard:" hold with and without the change.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const ask = (id, i) => ({ kind: 'stopped', id, kwant_id: 'art', kwant_name: 'GameArt', title: 'GameArt stopped.', summary: 'GameArt stopped.', status: 'open', timestamp: new Date(NOW - (60 - i) * 60_000).toISOString(),
  message_id: null, retry: { type: 'approval', approval_id: `a-${id}` }, link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' } });
const HANDLED = '[data-strip-dismiss]', AGAIN = '[data-strip-action]', BOX = 'textarea[data-composer]';

describe('the Needs you strip and the keyboard', { skip }, () => {
  let browser, app, page;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());
  afterEach(async () => {
    const errors = page?.errors ?? [];
    await page?.context().close();
    page = null;
    assert.deepEqual(errors, []);
  });

  /** The app on GameArt's chat. Every press waits for `end(ok)`; with `fast` it fails at once. `sent` counts them. */
  async function open({ asks = ['w1', 'w2'], fast = false, ...size } = {}) {
    const api = server({ turns: [] });
    api['/api/away'] = { ...api['/api/away'], waiting: asks.map(ask), unseen: { waiting: asks.length, finished: 0, failed: 0, total: asks.length } };
    page = await openApp(browser, app, { width: 1280, chat: 'art', api, ...size });
    const s = { sent: 0, waiting: [] };
    await page.route(/\/api\/(waiting|approvals)\/[^/]+\/(dismiss|retry)$/, async (route) => {
      s.sent += 1;
      const ok = fast ? false : await new Promise((r) => s.waiting.push(r));
      await route.fulfill({ status: ok ? 200 : 500, contentType: 'application/json', body: ok ? '{}' : '{"error":"database is locked"}' });
    });
    /** Ends the press that waits, and waits until the strip shows what came of it. */
    s.end = async (ok = false) => {
      assert.equal(s.waiting.length, 1, 'one press waits for its answer');
      s.waiting.shift()(ok);
      if (!ok) await page.locator('[data-strip-error]').waitFor();
      await frames();
    };
    /** Presses a button from the keyboard, and waits until it is switched off and the browser took the focus off it. */
    s.press = async (button, key = 'Enter') => {
      await page.locator(button).focus();
      await page.keyboard.press(key);
      await lost(button);
    };
    page.setDefaultTimeout(15_000);
    await page.locator(HANDLED).waitFor();
    return s;
  }
  const frames = () => page.evaluate(async () => { for (let i = 0; i < 4; i += 1) await new Promise((r) => requestAnimationFrame(r)); });
  const lost = (button) => page.waitForFunction((b) => document.querySelector(b).disabled && document.activeElement === document.body, button);
  const has = (what) => page.evaluate((w) => document.activeElement.matches(w), what);
  const focused = async (what, why) => assert.ok(await has(what), `${why}: the focus is on ${await page.evaluate(() => document.activeElement.outerHTML.slice(0, 120))}`);
  const step = (way) => page.locator(`[aria-label="${way} ask"]`);
  const on = (id) => page.locator(`[data-needs-you-strip="${id}"]`).waitFor();

  for (const key of ['Enter', 'Space']) {
    test(`Mark handled by ${key} fails: the focus is back on it, a second press sends once, and Tab goes on from there`, async () => {
      const s = await open();
      await s.press(HANDLED, key);
      await s.end();
      await focused(HANDLED, 'after the failure');
      await page.keyboard.press(key);
      await lost(HANDLED);
      assert.equal(s.sent, 2);
      await s.end();
      await focused(HANDLED, 'after the second one');
      assert.equal(s.sent, 2);
      assert.equal(await page.locator('[data-strip-error] [role="alert"]').count(), 1);
      await page.keyboard.press('Tab');
      await focused(AGAIN, 'after Tab');
    });
  }

  test('the main button fails: the focus is back on it', async () => {
    const s = await open();
    await s.press(AGAIN);
    await s.end();
    await focused(AGAIN, 'after the failure');
    await page.keyboard.press('Enter');
    await lost(AGAIN);
    assert.equal(s.sent, 2);
    await s.end();
  });

  test('guard: Enter held down sends once, however fast it fails', async () => {
    const s = await open({ fast: true });
    for (const [i, button] of [HANDLED, AGAIN].entries()) {
      await page.locator(button).focus();
      for (let down = 0; down < 8; down += 1) {
        await page.keyboard.down('Enter');
        if (!down) await page.locator('[data-strip-error]').waitFor();
        await frames();
      }
      await page.keyboard.up('Enter');
      assert.equal(s.sent, i + 1, button);
    }
  });

  test('guard: the person is in the message box when it fails: the focus and their words stay there', async () => {
    const s = await open();
    for (const button of [HANDLED, AGAIN]) {
      await s.press(button);
      await page.locator(BOX).focus();
      await page.keyboard.type('Never mind. ');
      await s.end();
      await focused(BOX, button);
    }
    assert.equal(await page.locator(BOX).inputValue(), 'Never mind. '.repeat(2));
  });

  test('guard: the person stepped to another question when it fails: its buttons don’t take the focus', async () => {
    const s = await open({ asks: ['w1', 'w2', 'w3'] });
    // From the first to the second the step button keeps the focus; at the last one it is switched off, and the focus is on the page.
    for (const [from, to, where] of [['w1', 'w2', '[aria-label="Next ask"]'], ['w2', 'w3', 'body']]) {
      await on(from);
      await s.press(HANDLED);
      await step('Next').focus();
      await page.keyboard.press('Enter');
      await on(to);
      await frames();
      const answered = page.waitForResponse(/dismiss$/);
      s.waiting.shift()(false);
      await (await answered).finished();
      await frames();
      await focused(where, to);
    }
    // The failure did arrive: it waits at its own question.
    await step('Previous').click();
    await page.locator('[data-strip-error]').waitFor();
  });

  test('guard: Mark handled works: with a question left the focus is where it was before, after the last one it is in the message box', async () => {
    const s = await open();
    await s.press(HANDLED);
    await s.end(true);
    await on('w2');
    await focused('body', 'a question left');
    await s.press(HANDLED);
    await s.end(true);
    await page.locator('[data-needs-you-strip]').waitFor({ state: 'detached' });
    await focused(BOX, 'the last one');
  });

  test('guard: by mouse and by touch no focus ring appears, and only the error scrolls into view', async () => {
    const press = async (how, scrolled) => {
      await page.locator(HANDLED)[how]();
      await lost(HANDLED);
      await s.end();
      const now = await page.evaluate(() => {
        const strip = document.querySelector('[data-needs-you-strip]'), error = strip.querySelector('[data-strip-error]').getBoundingClientRect();
        return { ring: !!document.querySelector('button:focus-visible'), window: scrollY, strip: strip.scrollTop > 0, past: Math.round(error.bottom - strip.getBoundingClientRect().bottom) };
      });
      const { past, ...rest } = now;
      assert.deepEqual(rest, { ring: false, window: 0, strip: scrolled }, how);
      if (scrolled) assert.ok(Math.abs(past) <= 2, `the error ends ${past} px past the strip`);
    };
    let s = await open();
    await press('click', false);
    await page.context().close();
    s = await open({ width: 390, height: 844, touch: true });
    await press('tap', false);
    // So low that the whole strip scrolls.
    await page.setViewportSize({ width: 667, height: 280 });
    await frames();
    await press('tap', true);
  });
});
