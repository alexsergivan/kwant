// Tapping a card on the Needs you page opens the chat at that card's message. The "Needs you" strip below opens on the same
// question, not on its first one, so its buttons are for the thing the person tapped. Opened without a card, it starts at
// the first. This runs the real app in a real browser. Tests named "guard:" hold with and without the change.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const NAMES = { art: 'GameArt', economy: 'GameEconomy' };
const time = (min) => new Date(NOW - min * 60_000).toISOString();
const stop = (id, min, over = {}) => {
  const bot = over.kwant_id ?? 'art', title = `${NAMES[bot]} stopped at ${id}.`;
  return { kind: 'stopped', id, kwant_id: bot, kwant_name: NAMES[bot], title, summary: title, status: 'open', timestamp: time(min), message_id: `m-${id}`,
    link: { thread_id: null, channel_id: null, direct_kwant_id: bot }, ...over };
};
/** The strip's order is check, oldest, newer; the page lists the oldest first. */
const THREE = [stop('oldest', 60), stop('newer', 30), stop('check', 5, { check_question: true })];
const PLACE = { check: '1 of 3', oldest: '2 of 3', newer: '3 of 3' };
const PHONE = { width: 390, height: 844, touch: true };
const STRIP = '[data-needs-you-strip]', NEXT = '[aria-label="Next ask"]', BACK = '[aria-label="Previous ask"]';
const message = (item, meta = null) => ({ id: item.message_id, thread_id: item.link.thread_id, channel_id: item.link.channel_id, direct_kwant_id: item.link.direct_kwant_id, sender_role: 'kwant', sender_id: item.kwant_id,
  text: `${item.title} Here is what I had.`, created_at: item.timestamp, meta: meta && JSON.stringify(meta) });

describe('the Needs you strip opens on the tapped card', { skip }, () => {
  let browser, app, page;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildApp();
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());
  afterEach(async () => {
    const errors = page?.errors ?? [];
    await page?.context().close();
    page = null;
    assert.deepEqual(errors, []);
  });

  /** The app on a chat with these open questions, each with its message in GameArt's chat. */
  async function open(waiting, { chat = 'art', messages = waiting.filter((i) => i.message_id && i.link.direct_kwant_id === 'art').map((i) => message(i)), more = {}, ...size } = {}) {
    const api = server({ turns: [], more: { '/api/channels/art/messages': messages, ...more } });
    const put = (items) => { api['/api/away'] = { ...api['/api/away'], waiting: items, unseen: { waiting: items.length, finished: 0, failed: 0, total: items.length } }; };
    put(waiting);
    // The page's made-up event stream stays silent, so keep hold of it to send news through. And note every question the
    // strip shows and the one it holds whenever it takes the focus, so a flash of another one is caught. And note every
    // message that gets the ring: it goes after 2.4 seconds, and on a busy computer a look from here can come later.
    const holding = { newContext: async (options) => {
      const context = await browser.newContext(options);
      await context.addInitScript((strip) => {
        let Kept;
        window.streams = [];
        window.news = (data) => window.streams.forEach((s) => s.onmessage?.({ data: JSON.stringify({ type: 'waiting_updated', data }) }));
        Object.defineProperty(window, 'EventSource', { get: () => Kept, set: (C) => { Kept = class extends C { constructor(...a) { super(...a); window.streams.push(this); } }; } });
        window.shown = [];
        window.focused = [];
        window.ringed = [];
        new MutationObserver(() => {
          for (const m of document.querySelectorAll('[data-message-id][data-flash-kind="ask"]')) if (!window.ringed.includes(m.dataset.messageId)) window.ringed.push(m.dataset.messageId);
        }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-flash-kind'] });
        new MutationObserver(() => {
          const id = document.querySelector(strip)?.dataset.needsYouStrip;
          if (id && window.shown.at(-1) !== id) window.shown.push(id);
        }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-needs-you-strip'] });
        document.addEventListener('focusin', (e) => e.target.matches(strip) && window.focused.push(e.target.dataset.needsYouStrip));
      }, STRIP);
      return context;
    } };
    page = await openApp(holding, app, { width: 1280, chat, api, ...size });
    page.setDefaultTimeout(15_000);
    return { put, arrive: async (items) => {
      put(items);
      const read = page.waitForResponse(/\/api\/away$/);
      await page.evaluate(() => window.news({}));
      await (await read).finished();
      await page.locator('[data-strip-count]', { hasText: `of ${items.length}` }).waitFor();
    } };
  }
  /** The strip is on this question, at this place. Without `where` it is the only one. */
  const on = async (id, where) => {
    await page.locator(STRIP).waitFor();
    assert.equal(await page.locator(STRIP).getAttribute('data-needs-you-strip'), id);
    if (where) assert.equal(await page.locator('[data-strip-count]').innerText(), where);
    else assert.equal(await page.locator('[data-strip-count]').count(), 0);
  };
  const toThePage = async () => {
    const phone = page.viewportSize().width < 768;
    if (phone && (await page.locator('[data-tab="needs"]').count()) === 0) await page.locator('[data-chat-header] button').first().tap();
    await (phone ? page.locator('[data-tab="needs"]') : page.getByRole('button', { name: /^Needs you/ }).first()).click();
    await page.locator('[data-option]').first().waitFor();
    await page.evaluate(() => { window.shown = []; window.focused = []; window.ringed = []; });
  };
  const tap = async (id) => { await toThePage(); await page.locator(`[data-option="${id}"]`).click(); };
  /** The strip, its place and the ringed message all name the tapped card, and the strip never showed another one. */
  const landedOn = async (id, where) => {
    await on(id, where);
    await page.waitForFunction((m) => window.ringed.includes(m), `m-${id}`);
    await page.locator(`[data-message-id="m-${id}"]`).waitFor();
    assert.deepEqual(await page.evaluate(() => window.shown), [id]);
  };
  const row = (bot) => page.locator(`[data-bot-row="${bot}"]`).locator('button').first();

  for (const [where, size] of [['a desktop', {}], ['a phone', PHONE]]) for (const [from, chat] of [['the same chat', 'art'], ['another chat', 'economy']]) {
    test(`each of three cards opens the strip on its own question, on ${where}, from ${from}`, async () => {
      await open(THREE, { chat, ...size });
      for (const id of ['newer', 'oldest', 'check']) {
        // From the same chat the strip was left on the last card's question.
        if (chat === 'economy' && id !== 'newer') {
          if (size.touch) await page.locator('[data-chat-header] button').first().tap();
          await row('economy').click();
          await page.locator(STRIP).waitFor({ state: 'detached' });
        }
        await tap(id);
        await landedOn(id, PLACE[id]);
        if (id === 'newer') assert.ok(await page.locator(BACK).isEnabled(), 'the way back is open');
      }
    });
  }

  test('the same card twice, with the arrow pressed in between', async () => {
    await open(THREE);
    await tap('newer');
    await landedOn('newer', '3 of 3');
    await page.locator(BACK).click();
    await on('oldest', '2 of 3');
    await tap('newer');
    await landedOn('newer', '3 of 3');
    await page.locator(BACK).click();
    await on('oldest', '2 of 3');
  });

  test('guard: a card handled just before the tap opens the first question, and nothing jumps when it turns up again', async () => {
    const s = await open([...THREE, stop('prices', 50, { kwant_id: 'economy' })]);
    const waits = page.locator('[data-bot-row="economy"][data-rank="1"]');
    await waits.waitFor();
    await toThePage();
    // The app drops a closed question at once, the page's own list with its next answer: that one comes after the press.
    let letGo;
    const pressed = new Promise((r) => { letGo = r; });
    await page.route(/\/api\/away(\?|$)/, async (route) => { await pressed; await route.fallback(); });
    s.put(THREE.filter((i) => i.id !== 'newer'));
    // Nothing on the page shows that "newer" is dropped. "prices" closes right after it, and GameEconomy's row shows that.
    await page.evaluate(() => ['newer', 'prices'].forEach((id) => window.news({ item: { id, status: 'closed' } })));
    await waits.waitFor({ state: 'detached' });
    await page.locator('[data-option="newer"]').click();
    letGo();
    await on('check', '1 of 2');
    await s.arrive(THREE);
    await on('check', '1 of 3');
    assert.deepEqual(await page.evaluate(() => window.shown), ['check']);
  });

  test('a harder question arrives after the tap: the strip stays', async () => {
    const s = await open(THREE);
    await tap('oldest');
    await landedOn('oldest', '2 of 3');
    await s.arrive([...THREE, stop('mail', 1, { kind: 'approval', tool_name: 'send_email', message_id: null })]);
    await on('oldest', '3 of 4');
  });

  test('Enter on a card: the strip has the tapped question when the focus lands on it', async () => {
    await open(THREE);
    await toThePage();
    await page.locator('[data-option="newer"]').focus();
    await page.keyboard.press('Enter');
    await landedOn('newer', '3 of 3');
    await page.waitForFunction(() => window.focused.length > 0);
    assert.deepEqual(await page.evaluate(() => window.focused), ['newer']);
    assert.ok(await page.evaluate((s) => document.activeElement.matches(s), STRIP));
  });

  test('a tap counts once: another chat without a card, then back, starts at the first question', async () => {
    await open([...THREE, stop('prices', 50, { kwant_id: 'economy' }), stop('sale', 4, { kwant_id: 'economy' })]);
    await tap('newer');
    await landedOn('newer', '3 of 3');
    await row('economy').click();
    await page.locator('[data-needs-you-strip="prices"], [data-needs-you-strip="sale"]').waitFor();
    await on('prices', '1 of 2');
    await row('art').click();
    await page.locator('[data-needs-you-strip="check"], [data-needs-you-strip="newer"]').waitFor();
    await on('check', '1 of 3');
  });

  test('the row of the bot whose chat is open brings the strip back to the question it names', async () => {
    await open(THREE);
    await on('check', '1 of 3');
    await page.locator(NEXT).click();
    await page.locator(NEXT).click();
    await on('newer', '3 of 3');
    await row('art').click();
    await page.locator('[data-needs-you-strip="check"]').waitFor();
    await on('check', '1 of 3');
    await page.locator(NEXT).click();
    await on('oldest', '2 of 3');
  });

  test('guard: a card that opens the board, not a chat, leaves nothing waiting for the next chat', async () => {
    await open([...THREE, stop('watch', 2, { kind: 'watch', mission_id: 'mission1', message_id: null })], { chat: 'economy' });
    await tap('watch');
    await page.locator('[data-option]').first().waitFor({ state: 'detached' });
    await row('art').click();
    await page.locator(STRIP).waitFor();
    await on('check', '1 of 4');
  });

  for (const [what, link, chat] of [['a thread', { thread_id: 't1', channel_id: null, direct_kwant_id: null, thread_kwant_id: 'art' }, 'threads/t1'], ['a team chat', { thread_id: null, channel_id: 'studio', direct_kwant_id: null }, 'channels/studio']]) {
    test(`${what} with questions from two bots opens on the tapped one`, async () => {
      const waiting = [stop('oldest', 60, { link }), stop('prices', 30, { kwant_id: 'economy', link }), stop('sale', 5, { kwant_id: 'economy', link, check_question: true })];
      const thread = { id: 't1', kwant_id: 'art', title: 'Shop', status: 'active', created_at: time(90), updated_at: time(5), last_message_at: time(5) };
      await open(waiting, { more: { '/api/threads': [thread], '/api/kwants/art/threads': [thread], '/api/threads/t1': thread, [`/api/${chat}/messages`]: waiting.map((i) => message(i)) } });
      await tap('prices');
      await landedOn('prices', '3 of 3');
      await tap('oldest');
      await landedOn('oldest', '2 of 3');
    });
  }

  test('guard: the tapped question has its buttons on its own card on screen: the strip shows the first of the others and stays there', async () => {
    const box = stop('newer', 30), others = [THREE[0], THREE[2]];
    const chatter = Array.from({ length: 24 }, (_, i) => ({ ...message(stop(`old${i}`, 200 - i)), text: `Note ${i + 1} about the coin shop, the map and the prices we picked for it.` }));
    const ask = { ...message(stop('ask', 31)), sender_role: 'user', sender_id: 'user', text: 'Please draw the shop sign.' };
    const failed = message(box, { kind: 'turn_isolation_failed', kwant_name: 'GameArt', engine: 'claude', reason: 'docker_unavailable', phase: 'start' });
    await open([...others, box], { chat: 'economy', messages: [...chatter, ask, failed] });
    await tap('newer');
    await page.locator('[data-isolation-action="retry"]').waitFor();
    await page.locator('[data-strip-count]', { hasText: 'of 2' }).waitFor();
    await on('check', '1 of 2');
    // Scrolled away from its card, the question is in the strip again: the one on screen stays. With the wheel: the chat
    // goes to the card once more 200 ms after the tap, unless the person scrolls.
    await page.locator('[data-message-id="m-newer"]').hover();
    await page.mouse.wheel(0, -1500);
    await page.locator('[data-strip-count]', { hasText: 'of 3' }).waitFor();
    await on('check', '1 of 3');
  });

  /**
   * Taps the only card, from another chat, on a slow line: the app has asked for the messages around the tapped one too.
   * `own` and `around` let those two answers through.
   */
  const slowTap = async (own, around) => {
    const chatter = (id, from) => Array.from({ length: 30 }, (_, i) => ({ ...message(stop(`${id}${i}`, from - i)), text: `Note ${i + 1} about the coin shop, the map and the prices we picked for it.` }));
    const asked = message(stop('oldest', 60)), before = chatter('old', 200), later = chatter('new', 50);
    await open([stop('oldest', 60)], { chat: 'economy' });
    const go = {}, wait = { own: new Promise((r) => { go.own = r; }), around: new Promise((r) => { go.around = r; }) };
    await page.route('**/api/channels/art/messages*', async (route) => {
      const which = new URL(route.request().url()).searchParams.has('around') ? 'around' : 'own';
      await wait[which];
      await route.fulfill({ contentType: 'application/json', body: JSON.stringify((which === 'own' ? own : around)({ asked, before, later })) });
    });
    const second = page.waitForRequest(/art\/messages\?around=/);
    await tap('oldest');
    await second;
    return { own: () => go.own(), around: async () => {
      const read = page.waitForResponse(/art\/messages\?around=/);
      go.around();
      await (await read).finished();
    } };
  };
  const all = ({ asked, before, later }) => [...before, asked, ...later];
  const OLDER = 'Showing older messages around the search result.';

  test('the chat’s own messages come before the ones around the tapped message: one ring, and a reader stays where they scrolled', async () => {
    const answer = await slowTap(all, ({ asked, before }) => [...before.slice(20), asked]);
    answer.own();
    await landedOn('oldest');
    const place = () => page.evaluate(() => document.querySelector('.kw-chat-log').scrollTop);
    await page.evaluate(() => {
      window.ringed = [];
      const log = document.querySelector('.kw-chat-log');
      log.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true }));
      log.scrollTop = 200;
    });
    await page.waitForTimeout(400);
    const [from, rows] = [await place(), await page.locator('[data-message-id]').count()];
    await page.evaluate(() => { window.ringed = []; });
    await answer.around();
    await page.waitForTimeout(600);
    assert.equal(await page.getByText(OLDER).count(), 0, 'the chat is not swapped for its older messages');
    assert.equal(await page.locator('[data-message-id]').count(), rows);
    assert.equal(await place(), from, 'the reader is not pulled back');
    assert.deepEqual(await page.evaluate(() => window.ringed), [], 'no second ring');
  });

  test('guard: a tapped message older than the chat’s latest page is still loaded and ringed', async () => {
    const answer = await slowTap(({ later }) => later, ({ asked, before }) => [...before.slice(20), asked]);
    answer.own();
    await page.locator('[data-message-id="m-new29"]').waitFor();
    await answer.around();
    await landedOn('oldest');
    await page.getByText(OLDER).waitFor();
  });

  for (const [where, size] of [['a desktop', {}], ['a phone', PHONE]]) test(`guard: one question only is as before on ${where}`, async () => {
    await open([stop('oldest', 60)], { chat: 'economy', ...size });
    await tap('oldest');
    await landedOn('oldest');
    assert.equal(await page.locator(NEXT).count(), 0);
  });
});
