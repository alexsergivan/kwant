// a-press-in-the-chat-is-never-lost: a press in the chat lands on the button it was aimed at. A chat row is skipped while
// it is far off screen (33q), and that is off while the row is hovered, focused or ringed. When it came back on, the row
// was 160 px high for one frame, so the buttons below it stood elsewhere: the press did nothing, or hit the button beside
// it, Allow once instead of Deny. In a real browser, because jsdom has no layout.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server, turn } from './realApp.mjs';

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const ASK = { kind: 'approval', id: 'a1', kwant_id: 'art', kwant_name: 'GameArt', title: 'Use Bash', summary: 'Use Bash', status: 'open', timestamp: at(60),
  link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, retry: null, tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'GameArt', arguments: { command: 'ls art/signs' } } };
const LINE = 'The coin shop stands next to the start now, and the prices are the ones we picked. ';
/** A long chat whose last reply is short, and under it an approval that waits. */
const world = () => {
  const says = (id, mine, text, sec) => ({ id, thread_id: null, channel_id: null, direct_kwant_id: 'art', sender_role: mine ? 'user' : 'kwant', sender_id: mine ? 'user' : 'art', text, created_at: at(sec), meta: null });
  const chat = [...Array.from({ length: 24 }, (_, i) => says(`o${i}`, i % 2 === 0, LINE.repeat(1 + (i % 5)), 9000 - i * 60)), says('last', false, 'Ready.', 400)];
  return server({ turns: [turn('economy', 13), turn('lead', 265)], more: {
    '/api/channels/art/messages': chat,
    '/api/away': { since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting: [ASK], finished: [], failed: [], unseen: { waiting: 1, finished: 0, failed: 0, total: 1 } },
  } });
};
const ROW = '[data-message-id="last"]', ALLOW = '[data-approval-allow]', DENY = '[data-approval-deny-row] button:first-child';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('a press in the chat, in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  const frames = (page, n) => page.evaluate(async (n) => { while (n--) await new Promise((r) => requestAnimationFrame(r)); }, n);
  const middle = async (page, q) => { const b = await page.locator(q).first().boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
  /** How far Deny stands below Allow once. */
  const apart = async (page) => Math.round((await middle(page, DENY))[1] - (await middle(page, ALLOW))[1]);
  /** Until every row and the card have stood still for 10 frames. */
  const still = (page) => page.evaluate(async () => {
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = [...document.querySelectorAll('.kw-chat-log > *, .kw-chat-log [data-approval-card] button')].map((e) => JSON.stringify(e.getBoundingClientRect())).join();
      same = now === last ? same + 1 : 0;
      last = now;
      if (same >= 10) return;
    }
    throw new Error('the chat never stood still');
  });
  /** The chat at its end. `side`: the reply above the card is that many button distances higher than 160 px. No press reaches the app; `__hit` is the button it landed on. */
  const open = async (t, { touch = false, side } = {}) => {
    const page = await openApp(browser, built, { chat: 'art', width: 390, height: 932, touch, api: world() });
    t.after(() => page.context().close());
    await page.locator('.kw-chat-log [data-approval-card]').waitFor();
    // The card's letters, and so its buttons, are not as high on every computer: the distance is measured here
    if (side) await page.addStyleTag({ content: `${ROW} > *:last-child { box-sizing: border-box; height: ${160 + side * (await apart(page))}px; overflow: hidden }` });
    await page.evaluate(() => {
      addEventListener('click', (e) => { window.__hit = e.target.closest?.('button')?.textContent.trim() ?? 'no button'; e.preventDefault(); e.stopImmediatePropagation(); }, true);
      const log = document.querySelector('.kw-chat-log');
      log.scrollTop = log.scrollHeight;
    });
    await still(page);
    return page;
  };
  const TIMES = 6;
  /** Nothing focused or selected, as before the first press: a browser never skips a row that holds the selection, so it couldn't jump. */
  const fresh = async (page) => {
    await page.evaluate(() => { getSelection().removeAllRanges(); document.activeElement?.blur(); });
    await frames(page, 2);
  };

  // The reply above is as much lower or higher than 160 px as the buttons are apart, so its jump puts one in the other's place
  for (const [aim, q, side, other] of [['Deny', DENY, -1, 'Allow once'], ['Allow once', ALLOW, 1, 'Always allow']])
    test(`the pointer comes from the reply above and presses ${aim} at once: it is ${aim}, never ${other}`, async (t) => {
      const page = await open(t, { side });
      const row = Math.round((await page.locator(ROW).boundingBox()).height), far = await apart(page);
      assert.equal(row, 160 + side * far, 'the jump to 160 px is as far as the buttons are apart');
      const hits = [];
      for (let i = 0; i < TIMES; i++) {
        await page.mouse.move(195, 8);
        await fresh(page);
        const b = await page.locator(ROW).boundingBox();
        await page.mouse.move(b.x + b.width / 2, b.y + b.height - 50);
        await frames(page, 4);
        const [x, y] = await middle(page, q);
        await page.evaluate(() => { window.__hit = 'no click'; });
        await Promise.all([page.mouse.move(x, y), page.mouse.down(), page.mouse.up()]);
        await frames(page, 4);
        hits.push(await page.evaluate(() => window.__hit));
      }
      assert.deepEqual(hits, Array(TIMES).fill(aim));
    });

  for (const [aim, q] of [['Allow once', ALLOW], ['Deny', DENY]])
    test(`a tap on ${aim} while the focus is in the reply above counts the first time`, async (t) => {
      const page = await open(t, { touch: true });
      const hits = [];
      for (let i = 0; i < TIMES; i++) {
        await fresh(page);
        await page.evaluate((q) => document.querySelector(`${q} [data-copy-reply]`).focus({ preventScroll: true }), ROW);
        await frames(page, 4);
        await page.evaluate(() => { window.__hit = 'no click'; });
        await page.touchscreen.tap(...(await middle(page, q)));
        await frames(page, 4);
        hits.push(await page.evaluate(() => window.__hit));
      }
      assert.deepEqual(hits, Array(TIMES).fill(aim));
    });

  /** The row's height right when `end` has run, before the next frame can put it right, and a few frames later. */
  const heights = (page, start, end, between) => page.evaluate(async ([q, start, end, between]) => {
    const row = document.querySelector(q), h = () => Math.round(row.getBoundingClientRect().height), run = (s) => new Function('row', s)(row);
    const wait = async (n) => { while (n--) await new Promise((r) => requestAnimationFrame(r)); };
    const before = h();
    run(start); await wait(4);
    if (between) { run(between); await wait(4); }
    const held = h();
    run(end);
    const atOnce = h();
    await wait(4);
    return { before, held, atOnce, later: h() };
  }, [ROW, start, end, between]);
  const FOCUS = 'row.focus({ preventScroll: true })', BLUR = 'document.activeElement.blur()';

  for (const [what, start, end] of [['the focus leaves it', FOCUS, BLUR], ['its ring ends', "row.classList.add('kw-flash')", "row.classList.remove('kw-flash')"]])
    test(`a row keeps its height in the moment ${what}`, async (t) => {
      const h = await heights(await open(t), start, end);
      assert.notEqual(h.before, 160, 'a row that is as high as the estimate shows nothing');
      assert.deepEqual(h, { before: h.before, held: h.before, atOnce: h.before, later: h.before });
    });

  test('a row keeps its height in the moment the pointer leaves it', async (t) => {
    const page = await open(t);
    const b = await page.locator(ROW).boundingBox();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await frames(page, 4);
    await page.evaluate((q) => {
      const row = document.querySelector(q);
      addEventListener('pointermove', () => { window.__left = { hovered: row.matches(':hover'), height: Math.round(row.getBoundingClientRect().height) }; }, { once: true, capture: true });
    }, ROW);
    await page.mouse.move(195, 8);
    await frames(page, 2);
    assert.deepEqual(await page.evaluate(() => window.__left), { hovered: false, height: Math.round(b.height) });
  });

  test('a row that grew while it had the focus keeps the new height, not the one from before', async (t) => {
    const h = await heights(await open(t), FOCUS, BLUR, "row.lastElementChild.style.minHeight = '300px'");
    assert.ok(h.held >= 300 && h.before < 160, `it grew: ${JSON.stringify(h)}`);
    assert.deepEqual([h.atOnce, h.later], [h.held, h.held]);
  });

  test('rows far off screen are still skipped, the ones in view are drawn', async (t) => {
    const page = await open(t);
    const drawn = await page.evaluate(() => Object.fromEntries(['o0', 'o5', 'last'].map((id) => [id, document.querySelector(`[data-message-id="${id}"]`).lastElementChild.checkVisibility({ contentVisibilityAuto: true })])));
    assert.deepEqual(drawn, { o0: false, o5: false, last: true });
  });
});
