// The "Needs you" strip on a sideways and on a small phone: what the person decides with is in view and whole. jsdom has
// no widths, so this measures the real app in a real browser. Tests named "guard:" hold with and without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const LONG = 'GameArt’s reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. kwant won’t run it again by itself. Check whether it went out, then tell GameArt in the chat whether to do it again. '.repeat(2).trim();
const STEP = 'GameArt needs you to sign in to the shop in the browser. The page asks for a code that was sent to your phone, and GameArt can’t read it. Open the browser, type the code there, then press Done.';
/** GameArt's questions, by the button each one has, in the order the strip has them. */
const ASKS = {
  long: { summary: LONG, check_question: true },
  browser: { summary: STEP, human_step_id: 'h1' },
  retry: {},
  continue: { retry: { type: 'continue' } },
  ask_again: { retry: { type: 'approval', approval_id: 'a1' } },
  reply: { summary: 'Blocked: which price should the coin shop use?' },
  run_again: { kind: 'routine_run', status: 'error', routine_id: 'r1' },
};
const waiting = Object.entries(ASKS).map(([id, over], i) => ({ kind: 'stopped', id, kwant_id: 'art', kwant_name: 'GameArt', title: 'GameArt stopped.', summary: 'GameArt stopped.', status: 'open',
  timestamp: new Date(NOW - (60 - i) * 60_000).toISOString(), message_id: null, retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, ...over }));

describe('the Needs you strip', { skip }, () => {
  let browser, page;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    const api = server({ turns: [] });
    api['/api/away'] = { ...api['/api/away'], waiting, unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } };
    page = await openApp(browser, app, { width: 390, height: 844, chat: 'art', touch: true, api });
    await page.locator('[data-needs-you-strip]').waitFor();
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(page?.errors ?? [], []);
  });

  /** A window of this size, once the app has drawn its phone or its desktop layout for it: past 768 px it draws the whole
   *  chat anew, a moment after the window changed. */
  async function turn(width, height) {
    await page.setViewportSize({ width, height });
    await page.waitForFunction(([w, h]) => innerWidth === w && innerHeight === h && !!document.querySelector('.kw-space-row') === w >= 768 && document.querySelector('[data-needs-you-strip]'), [width, height]);
  }
  /** Shows question `id` in a window of this size; `scroll` is how far down its text is (0 to 1). */
  async function show(id, width, height, scroll = 0) {
    await turn(width, height);
    for (let left = waiting.length; left > 0; left -= 1) {
      const on = await page.locator('[data-needs-you-strip]').getAttribute('data-needs-you-strip');
      if (on === id) break;
      const back = waiting.findIndex((w) => w.id === on) > waiting.findIndex((w) => w.id === id);
      await page.locator(`[aria-label="${back ? 'Previous' : 'Next'} ask"]`).evaluate((b) => b.click());
      await page.waitForFunction((was) => document.querySelector('[data-needs-you-strip]')?.getAttribute('data-needs-you-strip') !== was, on);
    }
    const s = await read(scroll);
    assert.equal(s.on, id, `${width}x${height}: ${JSON.stringify(s)}`);
    return s;
  }
  /** Waits until the strip has looked the same for 6 frames, then reads it. Every number is in px. */
  const read = (scroll = 0) => page.evaluate(async (scroll) => {
    const look = () => {
      const strip = document.querySelector('[data-needs-you-strip]'), text = strip.querySelector('[data-strip-text]'), box = strip.getBoundingClientRect();
      text.scrollTop = scroll * (text.scrollHeight - text.clientHeight);
      // In view: whole, inside the strip and the window, and nothing on top of it.
      const seen = (e) => {
        const b = e.getBoundingClientRect(), top = document.elementFromPoint((b.left + b.right) / 2, (b.top + b.bottom) / 2);
        return b.top >= Math.max(0, box.top) - 0.5 && b.bottom <= Math.min(innerHeight, box.bottom) + 0.5 && e.contains(top);
      };
      const button = (e) => {
        if (!e) return null;
        const b = e.getBoundingClientRect(), i = e.querySelector('svg').getBoundingClientRect();
        return { left: b.left, top: b.top, width: b.width, seen: seen(e), icon: i.width, cut: e.scrollWidth > e.clientWidth, filled: e.classList.contains('kw-btn-primary') };
      };
      return { on: strip.getAttribute('data-needs-you-strip'), height: box.height, heading: seen(strip.querySelector('h2')), scrolls: text.scrollHeight > text.clientHeight + 1, text: `${text.clientHeight} of ${text.scrollHeight}`, error: !!strip.querySelector('[data-strip-error]'), mask: getComputedStyle(text).maskImage,
        handled: button(strip.querySelector('[data-strip-dismiss]')), action: button(strip.querySelector('[data-strip-action]')) };
    };
    let last = '', same = 0;
    for (const until = performance.now() + 20000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = look(), key = JSON.stringify(now);
      same = key === last ? same + 1 : 0;
      last = key;
      if (same >= 6) return now;
    }
    throw new Error(`the strip never stood still: ${last}`);
  }, scroll);
  /** The fades in a mask: px at the top and at the bottom. */
  const fades = (mask) => {
    const top = /transparent|rgba\(0, 0, 0, 0\)/.test(mask.split(/rgb\(/)[0]) ? Number(/rgb\([^)]*\) ([\d.]+)px/.exec(mask)?.[1]) : 0;
    return { top, bottom: Number(/calc\(100% - ([\d.]+)px\)/.exec(mask)?.[1] ?? 0) };
  };

  test('667x375, a browser step: the buttons are side by side, Mark handled on the left, and both and the heading are in view', async () => {
    const s = await show('browser', 667, 375);
    assert.ok(s.heading && s.handled.seen && s.action.seen, JSON.stringify(s));
    assert.equal(s.handled.top, s.action.top);
    assert.ok(s.handled.left < s.action.left);
    assert.ok(!s.handled.cut && !s.action.cut);
  });

  test('844x390 with an error: the heading is in view', async () => {
    await show('long', 844, 390);
    await page.locator('[data-strip-dismiss]').click();
    await page.locator('[data-strip-error]').waitFor();
    // Scrolled to the end, the error box's bottom line is whole too.
    await read(1);
    const cut = await page.evaluate(() => {
      const [text, box] = ['[data-strip-text]', '[data-strip-error] .kw-msg'].map((s) => document.querySelector(s).getBoundingClientRect());
      return box.bottom - text.bottom;
    });
    assert.ok(cut <= 0.01, `${cut} px of the error box's bottom line is cut`);
    const s = await read();
    assert.ok(s.heading && s.handled.seen && s.action.seen, JSON.stringify(s));
    assert.ok(s.height <= 0.45 * 390 + 0.5, `${s.height} px high`);
  });

  test('text scrolled under the heading fades over 12 px there, and the fade at the bottom stays until the end', async () => {
    for (const [width, height] of [[390, 640], [844, 390]]) {
      // Another question in between, so no error is left from the test before.
      await show('browser', width, height);
      const at = async (scroll) => { const s = await show('long', width, height, scroll); assert.ok(s.scrolls && !s.error, `${width}x${height}: ${JSON.stringify(s)}`); return fades(s.mask); };
      assert.deepEqual([await at(0), await at(0.5), await at(1)], [{ top: 0, bottom: 16 }, { top: 12, bottom: 16 }, { top: 12, bottom: 0 }], `${width}x${height}`);
    }
  });

  test('turning the phone and back keeps the question on screen, and its error', async () => {
    await show('long', 390, 640);
    await page.locator('[data-strip-dismiss]').click();
    await page.locator('[data-strip-error]').waitFor();
    for (const [width, height] of [[844, 390], [390, 640]]) {
      await turn(width, height);
      const s = await read();
      assert.deepEqual([s.on, s.error], ['long', true], `${width}x${height}: ${JSON.stringify(s)}`);
      assert.ok(s.handled.seen && s.action.seen, `${width}x${height}: ${JSON.stringify(s)}`);
    }
    // The error still goes with its question.
    await show('browser', 390, 640);
    assert.equal((await show('long', 390, 640)).error, false);
  });

  test('phone below 390 px: Mark handled’s check icon is whole beside Retry, Continue, Ask again and Run again', async () => {
    for (const width of [320, 360, 375, 389]) {
      for (const id of ['retry', 'continue', 'ask_again', 'run_again']) {
        const { handled, action } = await show(id, width, 700), at = `${id}, ${width} px`;
        assert.equal(handled.icon, 13, at);
        assert.ok(Math.abs(handled.width - action.width) < 0.5, `${at}: ${handled.width} and ${action.width} px wide`);
        assert.ok(!handled.cut && !action.cut, `${at}: words cut`);
        assert.ok(action.filled && !handled.filled, `${at}: the filled one`);
      }
    }
  });

  test('guard: from 390 px, and beside “Answer GameArt” at every width, the other button is the wider one', async () => {
    for (const [id, width] of [['retry', 390], ['run_again', 430], ['reply', 320], ['reply', 375], ['reply', 390]]) {
      const { handled, action } = await show(id, width, 700);
      assert.ok(action.width > handled.width + 10, `${id}, ${width} px: ${handled.width} and ${action.width} px wide`);
    }
  });

  test('guard: a browser step’s buttons are stacked below 480 px, and a desktop’s strip is at most 240 px high', async () => {
    const phone = await show('browser', 479, 844);
    assert.ok(phone.action.top < phone.handled.top && phone.action.left === phone.handled.left);
    for (const height of [534, 900]) {
      const s = await show('long', 1024, height);
      assert.ok(s.height <= 240.5 && s.heading && s.handled.seen && s.action.seen, JSON.stringify(s));
    }
  });
});
