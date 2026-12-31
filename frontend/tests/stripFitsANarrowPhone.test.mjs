// The "Needs you" strip's buttons on a phone held upright, up to 479 px: the words of each are whole and in its middle,
// beside "Answer <bot>" and with Stop as a third button. jsdom has no widths, so this measures the real app in a real browser.
// Tests named "guard:" hold with and without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server, turn } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const at = (min) => new Date(NOW - min * 60_000).toISOString();
const PRICE = 'Blocked: which price should the coin shop use?';
/** GameArt's questions. Two are under another name, for the width of "Answer <bot>". */
const ASKS = {
  check: { check_question: true }, retry: {}, browser: { human_step_id: 'h1', summary: 'GameArt needs you to sign in to the shop. '.repeat(6).trim() },
  reply: { summary: PRICE }, long: { summary: PRICE, kwant_name: 'MoneyManager' }, longest: { summary: PRICE, kwant_name: 'WWWWWWWWWWWW' },
  question: { kind: 'question', action: 'answer', title: 'Which price?', summary: '', dismissable: false },
};
const waiting = Object.entries(ASKS).map(([id, over], i) => ({ kind: 'stopped', id, kwant_id: 'art', kwant_name: 'GameArt', title: 'GameArt stopped.', summary: 'GameArt stopped.', status: 'open',
  timestamp: at(60 - i), message_id: null, retry: null, link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, ...over }));
const NARROW = [320, 360, 375, 389], USUAL = [390, 412, 430, 479];
const HANDLED = '[data-strip-dismiss]', STOP = '[data-strip-stop]', MAIN = '[data-strip-action]';

describe('the Needs you strip on a phone held upright', { skip }, () => {
  let browser, plain, stop, changing;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    const open = async (over, api = server(over)) => {
      api['/api/away'] = { ...api['/api/away'], waiting, unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } };
      const page = await openApp(browser, app, { width: 390, height: 844, chat: 'art', touch: true, api });
      await page.locator('[data-needs-you-strip]').waitFor();
      return page;
    };
    // GameArt's turn waits on its question: the strip has the chat's Stop, whichever question it shows.
    const question = { id: 'question', kwant_id: 'art', channel_id: null, direct_kwant_id: 'art', thread_id: null, turn_id: 't-art', question: 'Which price?', choices: ['10', '20'], status: 'open', answer: null, message_id: 'art3', created_at: at(1), answered_at: null };
    plain = await open({ turns: [] });
    stop = await open({ turns: [turn('art', 60)], more: { '/api/questions': [question] } });
    await stop.locator(`[data-needs-you-strip] ${STOP}`).waitFor();
    // Here GameArt's turn starts and ends while the strip is open.
    const live = server({ turns: [], more: { '/api/questions': [question] } });
    changing = await open(null, live);
    changing.turnIs = async (on) => {
      live['/api/turns'] = { turns: on ? [turn('art', 60)] : [] };
      // Back at the window the app reads the running turns again, at most every few seconds, and this page's clock stands still.
      await changing.evaluate(() => { const later = Date.now() + 60_000; Date.now = () => later; window.dispatchEvent(new Event('focus')); });
      await changing.locator(`[data-needs-you-strip] ${STOP}`).waitFor({ state: on ? 'attached' : 'detached' });
    };
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual([plain, stop, changing].flatMap((p) => p?.errors ?? []), []);
  });

  /** Shows question `id` at this size, waits until the strip has looked the same for 6 frames, and reads it, in px. */
  async function show(page, id, width, height = 700) {
    await page.setViewportSize({ width, height });
    return page.evaluate(async ({ id, width }) => {
      const strip = () => document.querySelector('[data-needs-you-strip]'), step = (way) => document.querySelector(`[aria-label="${way} ask"]`);
      const look = () => {
        const s = strip(), box = s.getBoundingClientRect();
        // In view: whole, inside the strip and the window, and nothing on top of it.
        const seen = (e) => { const b = e.getBoundingClientRect(); return b.top >= Math.max(0, box.top) - 0.5 && b.bottom <= Math.min(innerHeight, box.bottom) + 0.5 && e.contains(document.elementFromPoint((b.left + b.right) / 2, (b.top + b.bottom) / 2)); };
        const buttons = [...s.querySelectorAll('[data-strip-buttons] button')].map((e) => {
          const b = e.getBoundingClientRect(), icon = e.querySelector('svg').getBoundingClientRect(), words = document.createRange();
          words.selectNodeContents(e.lastChild);
          const cut = e.lastChild.nodeType === 1 && e.lastChild.scrollWidth > e.lastChild.clientWidth, w = cut ? e.lastChild.getBoundingClientRect() : words.getBoundingClientRect();
          return { is: e.matches('[data-strip-dismiss]') ? 'handled' : e.matches('[data-strip-stop]') ? 'stop' : 'main', words: e.textContent, name: e.getAttribute('aria-label'), left: b.left, right: b.right, top: b.top, width: b.width, height: b.height, icon: icon.width, cut,
            before: (icon.width ? icon.left : w.left) - b.left, after: b.right - w.right, seen: seen(e) };
        });
        return { on: s.dataset.needsYouStrip, wide: innerWidth, heading: seen(s.querySelector('h2')), sideways: document.documentElement.scrollWidth > innerWidth, order: buttons.map((b) => b.is).join(' '), ...Object.fromEntries(buttons.map((b) => [b.is, b])), buttons };
      };
      let last = '', same = 0;
      for (const until = performance.now() + 20000; performance.now() < until; ) {
        await new Promise((r) => requestAnimationFrame(r));
        const now = look(), key = JSON.stringify(now);
        same = key === last ? same + 1 : 0;
        last = key;
        if (same < 6 || now.wide !== width) continue;
        if (now.on === id) return now;
        // From the first question on, forward only: the strip has them in its own order.
        const next = step('Next');
        if (next.disabled) while (!step('Previous').disabled) { step('Previous').click(); await new Promise((r) => requestAnimationFrame(r)); }
        else next.click();
        same = 0;
      }
      throw new Error(`question ${id} never stood still at ${width} px: ${last}`);
    }, { id, width });
  }
  /** Every button is in view and 44 px high, and its icon and words are inside it, in the middle. */
  function fits(s, why, least = 6) {
    assert.ok(!s.sideways && s.heading, `${why}: the page scrolls sideways, or the heading is out of view`);
    for (const b of s.buttons) {
      assert.ok(b.seen && b.height >= 44, `${why}, ${b.words}: out of view, or ${b.height} px high`);
      assert.ok(b.before >= least && b.after >= least, `${why}, ${b.words}: ${b.before} and ${b.after} px beside the words`);
      assert.ok(Math.abs(b.before - b.after) < 0.6, `${why}, ${b.words}: off centre, ${b.before} and ${b.after} px`);
    }
  }
  /** Which of the strip's buttons has the focus, and whether its ring shows. */
  const focused = (page) => page.evaluate(() => { const e = document.activeElement; return `${e.closest('[data-strip-buttons]') ? e.textContent : e.tagName}${e.matches(':focus-visible') ? ', ring' : ''}`; });
  const near = (a, b, why) => assert.ok(Math.abs(a - b) < 0.5, `${why}: ${a} and ${b}`);

  test('beside “Answer GameArt”: Mark handled has its words only, whole and in its middle', async () => {
    for (const width of NARROW) {
      const s = await show(plain, 'reply', width), why = `${width} px`;
      fits(s, why);
      assert.equal(s.order, 'handled main');
      assert.deepEqual([s.handled.icon, s.handled.words, s.main.words, s.main.cut], [0, 'Mark handled', 'Answer GameArt', false], why);
      near(s.main.left - s.handled.right, 8, `${why}, between them`);
    }
  });

  test('below 390 px, Mark handled is as wide as its words, a long bot name has the rest and ends in “…” only without room, and is spoken in full', async () => {
    for (const width of NARROW) {
      const { handled } = await show(plain, 'reply', width);
      for (const id of ['long', 'longest']) {
        const s = await show(plain, id, width), why = `${id}, ${width} px`;
        fits(s, why);
        assert.equal(s.main.cut, id === 'longest' || width < 375, `${why}: cut`);
        assert.equal(s.main.name, `Answer ${ASKS[id].kwant_name}`);
        near(s.handled.width, handled.width, `${why}, Mark handled`);
      }
    }
  });

  test('from 390 to 479 px a very wide bot name ends in “…” inside its button, and both buttons stay as wide as beside a short one', async () => {
    for (const width of USUAL) {
      const short = await show(plain, 'reply', width);
      for (const id of ['long', 'longest']) {
        const s = await show(plain, id, width), why = `${id}, ${width} px`;
        fits(s, why, 3.9);
        assert.deepEqual([s.main.cut, s.main.name, s.handled.icon], [id === 'longest', `Answer ${ASKS[id].kwant_name}`, 13], why);
        near(s.main.width, short.main.width, `${why}, the main button`);
        near(s.handled.width, short.handled.width, `${why}, Mark handled`);
      }
    }
  });

  test('with Stop: the main button has a row of its own, and Mark handled and Stop share the one below', async () => {
    for (const width of [...NARROW, ...USUAL]) {
      for (const id of ['check', 'retry', 'browser', 'reply', 'long', 'longest']) {
        const s = await show(stop, id, width), why = `${id}, ${width} px`;
        fits(s, why);
        assert.equal(s.handled.icon, 13, `${why}: the check icon`);
        near(s.main.left, s.handled.left, `${why}, left edge`);
        near(s.main.right, s.stop.right, `${why}, right edge`);
        near(s.handled.top, s.stop.top, `${why}, one row`);
        near(s.handled.width, s.stop.width, `${why}, equally wide`);
        near(s.stop.left - s.handled.right, 8, `${why}, between the two`);
        near(s.handled.top - s.main.top - s.main.height, 8, `${why}, between the rows`);
      }
    }
  });

  test('with Stop: Tab goes from the main button to Mark handled to Stop, as they’re seen', async () => {
    for (const width of [360, 430]) {
      await show(stop, 'reply', width);
      await stop.locator(`[data-needs-you-strip] ${MAIN}`).focus();
      for (const next of [HANDLED, STOP]) {
        await stop.keyboard.press('Tab');
        assert.ok(await stop.evaluate((b) => document.activeElement.matches(`[data-needs-you-strip] ${b}`), next), `${width} px: ${next} is next`);
      }
    }
  });

  test('with Stop on a short phone, 320x480, a long browser step: the heading and all three buttons are in view', async () => {
    fits(await show(stop, 'browser', 320, 480), '320x480');
  });

  test('guard: the focused button keeps the focus and its ring when the buttons change places with the window’s width', async () => {
    for (const [button, words] of [[MAIN, 'Answer GameArt'], [HANDLED, 'Mark handled'], [STOP, 'Stop']]) {
      await show(stop, 'reply', 480, 800);
      await stop.locator(`[data-needs-you-strip] ${button}`).focus();
      for (const width of [389, 480]) {
        assert.equal((await show(stop, 'reply', width, 800)).order, width < 480 ? 'main handled stop' : 'handled stop main');
        assert.equal(await focused(stop), `${words}, ring`, `${width} px`);
      }
    }
  });

  test('guard: the focused button keeps the focus and its ring when Stop comes and goes', async () => {
    for (const [button, words] of [[MAIN, 'Answer GameArt'], [HANDLED, 'Mark handled']]) {
      assert.equal((await show(changing, 'reply', 360)).order, 'handled main');
      await changing.locator(`[data-needs-you-strip] ${button}`).focus();
      for (const on of [true, false]) {
        await changing.turnIs(on);
        assert.equal((await show(changing, 'reply', 360)).order, on ? 'main handled stop' : 'handled main');
        assert.equal(await focused(changing), `${words}, ring`, on ? 'Stop came' : 'Stop went');
      }
    }
  });

  test('guard: while it is marking, the spinner shows beside “Answer GameArt”', async () => {
    let end;
    const held = new Promise((r) => { end = r; });
    await plain.route(/\/api\/waiting\/[^/]+\/dismiss$/, async (route) => { await held; await route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"database is locked"}' }); });
    await show(plain, 'reply', 320);
    await plain.locator(HANDLED).click();
    await plain.locator(`${HANDLED}[aria-busy]`).waitFor();
    const spinner = await plain.locator(`${HANDLED} svg.kw-dict-spin`).evaluate((e) => e.clientWidth || e.getBoundingClientRect().width);
    end();
    await plain.locator('[data-strip-error]').waitFor();
    assert.ok(spinner >= 12, `${spinner} px wide`);
  });

  test('Go to the question and Stop, without Mark handled, stay side by side, with 7 px or more beside the words', async () => {
    for (const width of [...NARROW, ...USUAL]) {
      const s = await show(stop, 'question', width);
      fits(s, `${width} px`, 7);
      assert.equal(s.order, 'stop main');
      near(s.stop.top, s.main.top, `${width} px`);
      assert.ok(s.main.width > s.stop.width + 10, `${width} px: ${JSON.stringify(s.main)}`);
    }
  });

  test('guard: from 480 px the three share a row, Mark handled first, and sideways all are in view', async () => {
    for (const [width, height] of [[480, 800], [667, 375]]) {
      const s = await show(stop, 'reply', width, height), why = `${width}x${height}`;
      assert.equal(s.order, 'handled stop main', why);
      near(s.handled.top, s.main.top, why);
      assert.ok(s.main.width > s.handled.width + 10, why);
      assert.ok(s.heading && s.buttons.every((b) => b.seen), `${why}: out of view`);
    }
  });
});
