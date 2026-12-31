// A bot can have several open questions in one chat. The "Needs you" strip opens on the one its sidebar row and the chat
// header name: the hardest first, the oldest when they are equally hard. An open strip never moves by itself.
// This runs the real app in a real browser. Tests named "guard:" hold with and without the change.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const NAMES = { art: 'GameArt', economy: 'GameEconomy' };
const item = (kind, id, min, over = {}) => {
  const bot = over.kwant_id ?? 'art', title = `${NAMES[bot]} asks about ${id}.`;
  return { kind, id, kwant_id: bot, kwant_name: NAMES[bot], title, summary: title, status: 'open', timestamp: new Date(NOW - min * 60_000).toISOString(), message_id: null,
    link: { thread_id: null, channel_id: null, direct_kwant_id: bot }, ...over };
};
const CHECK = 'Check whether the newsletter went out, then tell GameArt.';
const stop = (id, min, over) => item('stopped', id, min, over);
const check = (min, over) => stop('check', min, { check_question: true, summary: `GameArt stopped while it was sending. ${CHECK}`, ...over });
const approval = (id, min, over) => item('approval', id, min, { tool_name: 'send_email', ...over });
const TEAM = { thread_id: null, channel_id: 'studio', direct_kwant_id: null };
const NEXT = '[aria-label="Next ask"]', HANDLED = '[data-strip-dismiss]';
const PHONE = { width: 390, height: 844, touch: true };

describe('the Needs you strip opens on the question the row names', { skip }, () => {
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

  /** The app on a chat with these open questions. `arrive(items)` changes them while it is open, as the server's news does. */
  async function open(waiting, { chat = 'art', more, ...size } = {}) {
    const api = server({ turns: [], more });
    const put = (items) => { api['/api/away'] = { ...api['/api/away'], waiting: items, unseen: { waiting: items.length, finished: 0, failed: 0, total: items.length } }; };
    put(waiting);
    // The page's made-up event stream stays silent, so keep hold of it to send the news through.
    const holding = { newContext: async (options) => {
      const context = await browser.newContext(options);
      await context.addInitScript(() => {
        let Kept;
        window.streams = [];
        Object.defineProperty(window, 'EventSource', { get: () => Kept, set: (C) => { Kept = class extends C { constructor(...a) { super(...a); window.streams.push(this); } }; } });
      });
      return context;
    } };
    page = await openApp(holding, app, { width: 1280, chat, api, ...size });
    page.setDefaultTimeout(15_000);
    return { arrive: async (items) => {
      put(items);
      const read = page.waitForResponse(/\/api\/away$/);
      await page.evaluate(() => window.streams.forEach((s) => s.onmessage?.({ data: '{"type":"waiting_updated","data":{}}' })));
      await (await read).finished();
      await place('of ' + items.length);
    } };
  }
  const on = async (id, where) => {
    await page.locator('[data-needs-you-strip]').waitFor();
    assert.equal(await page.locator('[data-needs-you-strip]').getAttribute('data-needs-you-strip'), id);
    if (where) assert.equal(await page.locator('[data-strip-count]').innerText(), where);
  };
  const place = (words) => page.locator('[data-strip-count]', { hasText: words }).waitFor();
  const step = async (id, where) => { await page.locator(NEXT).click(); await on(id, where); };
  const row = (bot) => page.locator(`[data-bot-row="${bot}"]`);

  test('an older question and a newer one to check: the row, the header and the strip name the same one', async () => {
    await open([stop('older', 60), check(5)]);
    await on('check', '1 of 2');
    assert.ok((await page.locator('[data-strip-line]').innerText()).includes(CHECK));
    assert.ok((await page.locator('[data-head-status]').innerText()).includes(CHECK));
    assert.ok((await row('art').innerText()).includes(CHECK));
    await step('older', '2 of 2');
  });

  test('the same on a phone', async () => {
    await open([stop('older', 60), check(5)], PHONE);
    await on('check', '1 of 2');
    await step('older', '2 of 2');
  });

  for (const [where, size] of [['a desktop', {}], ['a phone', PHONE]]) {
    test(`an approval comes before older questions on ${where}`, async () => {
      await open([stop('older', 90), check(60), approval('mail', 5)], size);
      await on('mail', '1 of 3');
      await step('check', '2 of 3');
      await step('older', '3 of 3');
    });

    test(`guard: two of the same kind open on the older one on ${where}`, async () => {
      await open([stop('newer', 5), stop('older', 60)], size);
      await on('older', '1 of 2');
      await step('newer', '2 of 2');
    });

    test(`guard: one question is as before on ${where}`, async () => {
      await open([check(5)], size);
      await on('check');
      assert.equal(await page.locator('[data-strip-count]').count(), 0);
      assert.equal(await page.locator(NEXT).count(), 0);
    });
  }

  test('a harder question arrives in an open chat: the one on screen, the focus and a press stay; the new one is one step back', async () => {
    const s = await open([stop('older', 60)]);
    await on('older');
    await page.locator(HANDLED).focus();
    await s.arrive([stop('older', 60), approval('mail', 1)]);
    await on('older', '2 of 2');
    assert.ok(await page.evaluate((b) => document.activeElement.matches(b), HANDLED), 'the focus stays on the button');
    const sent = page.waitForRequest(/\/dismiss$/);
    await page.keyboard.press('Enter');
    assert.match((await sent).url(), /older/, 'the press is for the question on screen');
    await page.locator('[data-strip-error]').waitFor();
    await page.locator('[aria-label="Previous ask"]').click();
    await on('mail', '1 of 2');
  });

  test('another chat starts at its own first question, wherever the last one was left', async () => {
    const theirs = { kwant_id: 'economy' };
    await open([stop('older', 60), stop('newer', 5), stop('prices', 50, theirs), check(4, { ...theirs, id: 'sale' })]);
    await on('older', '1 of 2');
    await step('newer', '2 of 2');
    await row('economy').locator('button').first().click();
    await page.locator('[data-needs-you-strip="sale"], [data-needs-you-strip="prices"]').waitFor();
    await on('sale', '1 of 2');
    await step('prices', '2 of 2');
    await row('art').locator('button').first().click();
    await page.locator('[data-needs-you-strip="older"], [data-needs-you-strip="newer"]').waitFor();
    await on('older', '1 of 2');
  });

  test('a team chat with questions from two bots opens on the hardest one, and the arrows reach them all', async () => {
    await open([stop('older', 90, { link: TEAM }), stop('prices', 60, { kwant_id: 'economy', link: TEAM }), check(30, { kwant_id: 'economy', id: 'sale', link: TEAM })], { chat: 'studio' });
    await on('sale', '1 of 3');
    await step('older', '2 of 3');
    await step('prices', '3 of 3');
  });
});
