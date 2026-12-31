// isolation-notice-once: when Claude's sealed box couldn't start, the chat's card and the "needs you" strip under it said
// the same failure, each with a Retry. The card says it while it's on screen; the strip comes back when it isn't.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';
import { loadBundled } from './bundle.mjs';

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const msg = (id, who, text, sec, meta = null, place = { channel_id: null, direct_kwant_id: 'art' }) =>
  ({ id, thread_id: null, ...place, sender_role: who === 'user' ? 'user' : 'kwant', sender_id: who, text, created_at: at(sec), meta: meta && JSON.stringify(meta) });
const boxDown = (name, over = {}) => ({ kind: 'turn_isolation_failed', kwant_name: name, engine: 'claude', reason: 'docker_unavailable', phase: 'start', ...over });
const LINE = 'didn’t reply: Claude’s sealed box couldn’t start.';
const stopped = (id, kwant_id, kwant_name, message_id, title, channel_id = null) =>
  ({ kind: 'stopped', id, kwant_id, kwant_name, title, summary: title, status: 'open', timestamp: at(60), link: { thread_id: null, channel_id, direct_kwant_id: channel_id ? null : kwant_id }, message_id, retry: null });
const chatter = (n, place) => Array.from({ length: n }, (_, i) => msg(`old${i}`, i % 2 ? 'art' : 'user', `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, 9000 - i * 60, null, place));

const app = (messages, waiting, chat = 'art') => server({ turns: [], more: {
  [`/api/channels/${chat}/messages`]: messages,
  '/api/away': { ...server().away, since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting, finished: [], failed: [], unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } },
} });
const ASK = msg('ask', 'user', 'Please draw the shop sign.', 90);
const FAILED = msg('iso', 'art', `GameArt ${LINE}`, 60, boxDown('GameArt'));
const STOP = stopped('w1', 'art', 'GameArt', 'iso', `GameArt ${LINE}`);
const one = (extra = [], over = {}) => app([...chatter(24), ASK, { ...FAILED, ...over }, ...extra], [STOP]);

/** What says the failure, and every Retry a person can see in full. */
const look = (page) => page.evaluate(async () => {
  const seen = (e) => {
    const r = e.getBoundingClientRect(), hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return r.width > 0 && !!hit && (e.contains(hit) || hit.contains(e));
  };
  const read = () => {
    const strip = document.querySelector('[data-needs-you-strip]');
    return {
      strip: strip?.checkVisibility() ? strip.querySelector('[data-strip-line]').textContent : null,
      count: strip?.querySelector('[data-strip-count]')?.textContent ?? null,
      handled: !!strip?.querySelector('[data-strip-dismiss]'),
      retries: [...document.querySelectorAll('[data-isolation-action="retry"], [data-strip-action="retry"]')].filter(seen).map((b) => (b.dataset.isolationAction ? 'card' : 'strip')),
      said: document.querySelector('[data-needs-you-live]')?.textContent ?? '',
    };
  };
  let last = '', same = 0;
  for (const until = performance.now() + 15000; performance.now() < until; ) {
    await new Promise((r) => requestAnimationFrame(r));
    const now = read(), key = JSON.stringify(now);
    same = key === last ? same + 1 : 0;
    last = key;
    if (same >= 20) return now;
  }
  throw new Error(`the chat never stood still: ${last}`);
});

const m = await loadBundled(`export * from './src/askHere';`);
const cards = (asks, messages, hasRetry = () => true) => m.isolationCardAsks(asks, messages, hasRetry);

test('only a sealed box card that is loaded and has the Retry stands in for the strip', () => {
  assert.deepEqual(cards([STOP], [ASK, FAILED]), ['iso']);
  assert.deepEqual(cards([STOP], [ASK]), [], 'its message isn’t loaded');
  assert.deepEqual(cards([STOP], [ASK, { ...FAILED, meta: JSON.stringify({ kind: 'turn_failed' }) }]), [], 'another kind of failure');
  assert.deepEqual(cards([{ ...STOP, kind: 'failed' }], [ASK, FAILED]), [], 'another kind of ask');
  assert.deepEqual(cards([STOP], [ASK, FAILED], () => false), [], 'the card has no Retry now');
  assert.deepEqual(cards([STOP], [ASK, { ...FAILED, meta: JSON.stringify(boxDown('GameArt', { reason: 'mac_later' })) }]), [], 'this card never has one');
  assert.deepEqual(cards([STOP], [ASK, FAILED, msg('u2', 'user', 'Again, please.', 10)], () => false), ['iso'], 'its Retry was used');
});

const r = await loadBundled(`export * from './src/approvalVisibility';`);
/** A 600 px chat over a 100 px composer and a 150 px strip; the card's Retry ends 20 px above the chat's end. */
const room = (over = {}, end = 1000) => {
  const { scrollTop = 0, padding = 116, ...rest } = over;
  return r.roomForCards({ scroll: { scrollTop, scrollHeight: end + padding, clientHeight: 600 }, padding, clear: 16, composer: 100, strip: 150, onlyCards: true, following: false,
    cards: [{ id: 'iso', top: 940 - scrollTop, bottom: 980 - scrollTop }], ...rest });
};

test('the room under the chat is the one its end needs, wherever the reader is and whether the strip shows', () => {
  for (const scrollTop of [0, 200, 400, 516]) for (const padding of [116, 266]) assert.equal(room({ scrollTop, padding }).room, 100, `${scrollTop}, ${padding}`);
  assert.deepEqual([room({ scrollTop: 400 }).onScreen, room({ scrollTop: 516 }).onScreen], [[], ['iso']]);
  assert.deepEqual(room({ scrollTop: 400, following: true }).onScreen, ['iso'], 'following: it will be at the end');
  // 900 px of newer messages push the card off the top: the strip shows at the end, so its room stays, also at the card.
  for (const scrollTop of [500, 1200]) assert.deepEqual([room({ scrollTop }, 1900).room, room({ scrollTop }, 1900).atBottom], [250, []]);
  assert.deepEqual(room({ scrollTop: 640 }, 1900).onScreen, ['iso']);
  assert.equal(room({ onlyCards: false, strip: 120 }).room, 220, 'the strip keeps another ask');
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    built = await buildApp();
  });
  after(() => browser?.close());
  const open = async (t, options) => {
    const page = await openApp(browser, built, { chat: 'art', height: 800, ...options });
    t.after(() => page.context().close());
    await page.locator('[data-needs-you-live]').waitFor({ state: 'attached' });
    return page;
  };
  const wheel = async (page, dy) => {
    const box = await page.locator('.kw-chat-log').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + 150);
    await page.mouse.wheel(0, dy);
  };

  for (const [name, size] of [['a phone', { width: 390 }], ['a wide window', { width: 1440, height: 900 }]]) {
    test(`${name}: the failure is said once, on its card, with one Retry`, async (t) => {
      const page = await open(t, { ...size, api: one() });
      await page.locator('[data-isolation-notice]').waitFor();
      const seen = await look(page);
      assert.deepEqual([seen.strip, seen.retries], [null, ['card']]);
      assert.doesNotMatch(seen.said, /Nothing needs you/, 'it is still open');
    });

    test(`${name}: scrolled away from the card, the strip says it, and back at the card it goes again`, async (t) => {
      const page = await open(t, { ...size, api: one() });
      await page.locator('[data-isolation-notice]').waitFor();
      await look(page);
      await wheel(page, -900);
      const away = await look(page);
      assert.match(away.strip ?? '', /sealed box couldn’t start/);
      assert.deepEqual([away.retries, away.handled], [['strip'], true]);
      await wheel(page, 5000);
      const back = await look(page);
      assert.deepEqual([back.strip, back.retries], [null, ['card']]);
    });
  }

  /** Watches every frame of one scroll: how often the strip came or went, and how far the card moved against the scroll. */
  const pass = async (page, down, scroll) => {
    await page.evaluate((down) => {
      const w = (window.__pass = { changes: 0, against: 0, on: true });
      let strip, top;
      // Read after the paint: rows coming into view settle, and are held in place, late in the frame.
      const after = new MessageChannel();
      after.port1.onmessage = () => {
        const s = !!document.querySelector('[data-needs-you-strip]')?.checkVisibility();
        const t = document.querySelector('[data-isolation-notice]').getBoundingClientRect().top;
        if (strip !== undefined) {
          if (s !== strip) w.changes++;
          w.against = Math.max(w.against, down ? t - top : top - t);
        }
        [strip, top] = [s, t];
        if (w.on) requestAnimationFrame(() => after.port2.postMessage(0));
      };
      after.port2.postMessage(0);
    }, down);
    await scroll();
    const seen = await look(page);
    const { changes, against } = await page.evaluate(() => ((window.__pass.on = false), window.__pass));
    return { ...seen, changes, against: Math.round(against) };
  };
  const steps = (page, n, dy, wait) => async () => {
    for (let i = 0; i < n; i++) {
      await wheel(page, dy);
      await page.waitForTimeout(wait);
    }
  };

  for (const [name, size] of [['a phone', { width: 390, height: 844 }], ['a wide window', { width: 1440, height: 900 }]])
    for (const motion of [false, true]) {
      test(`${name}, ${motion ? 'normal' : 'reduced'} motion: one scroll down ends at the card, the strip goes once and nothing jumps`, async (t) => {
        const page = await open(t, { ...size, motion, api: one() });
        await page.locator('[data-isolation-notice]').waitFor();
        await look(page);
        const script = () => page.locator('.kw-chat-log').evaluate((e) => (e.scrollTop = e.scrollHeight));
        const ways = { 'one fast scroll': () => wheel(page, 5000), 'steps of 100': steps(page, 8, 100, 60), 'steps of 20': steps(page, 32, 20, 25), 'put there by a script': script };
        for (const [way, scroll] of Object.entries(ways)) {
          const up = await pass(page, false, steps(page, 6, -100, 60));
          assert.deepEqual([up.retries, up.changes], [['strip'], 1], `${way}: up first`);
          assert.ok(up.against <= 2, `${way}: the card moved ${up.against} px against the scroll up`);
          const down = await pass(page, true, scroll);
          assert.deepEqual([down.strip, down.retries, down.changes], [null, ['card'], 1], way);
          assert.ok(down.against <= 2, `${way}: the card moved ${down.against} px against the scroll down`);
        }
      });
    }

  const CRASH = 'GameArt couldn’t reply: the connection dropped.';
  const plain = msg('fail', 'art', CRASH, 70, { kind: 'turn_failed' });

  test('two failures still show as two: the strip keeps the other one', async (t) => {
    const other = stopped('w0', 'art', 'GameArt', 'fail', CRASH);
    const page = await open(t, { width: 1440, height: 900, api: app([ASK, plain, FAILED], [other, STOP]) });
    await page.locator('[data-isolation-notice]').waitFor();
    const seen = await look(page);
    assert.equal(seen.strip, CRASH);
    assert.equal(seen.count, null, 'one ask left in it, so nothing to step through');
    assert.ok(seen.retries.includes('card'));
  });

  test('a card further up, and a card next to another failure: the strip comes and goes without moving the chat', async (t) => {
    const later = Array.from({ length: 8 }, (_, i) => msg(`new${i}`, 'economy', `Price ${i + 1} is set for the coin shop.`, 50 - i));
    const other = stopped('w0', 'art', 'GameArt', 'fail', CRASH);
    const chats = { 'further up': one(later), 'next to another': app([...chatter(24), ASK, plain, FAILED], [other, STOP]) };
    for (const [name, api] of Object.entries(chats)) {
      const page = await open(t, { width: 390, height: 600, api });
      await page.locator('[data-isolation-notice]').waitFor({ state: 'attached' });
      await look(page);
      const up = await pass(page, false, steps(page, 12, -100, 60));
      const down = await pass(page, true, steps(page, 13, 100, 60));
      assert.ok(up.against <= 2 && down.against <= 2, `${name}: the card moved ${up.against} and ${down.against} px against the scroll`);
      // Past a card further up the strip gives way once and comes back once; the other failure's strip never goes.
      assert.deepEqual([up.changes, down.changes], name === 'further up' ? [2, 2] : [0, 0], `${name}: how often the strip came or went`);
      assert.match(down.strip ?? '', name === 'further up' ? /sealed box/ : /connection dropped/);
    }
  });

  test('two bots’ failures in one chat: the older card has no Retry, so the strip keeps that bot’s', async (t) => {
    const place = { channel_id: 'ch1', direct_kwant_id: null };
    const api = app([msg('ask', 'user', 'Art and owl, please start.', 120, null, place), msg('iso', 'art', `GameArt ${LINE}`, 70, boxDown('GameArt'), place), msg('iso2', 'economy', `GameEconomy ${LINE}`, 60, boxDown('GameEconomy'), place)],
      [stopped('w1', 'art', 'GameArt', 'iso', `GameArt ${LINE}`, 'ch1'), stopped('w2', 'economy', 'GameEconomy', 'iso2', `GameEconomy ${LINE}`, 'ch1')], 'ch1');
    const page = await open(t, { width: 1440, height: 900, chat: 'ch1', api });
    await page.locator('[data-isolation-notice]').nth(1).waitFor();
    const seen = await look(page);
    assert.match(seen.strip ?? '', /^GameArt /);
    assert.equal(seen.count, null);
  });

  test('another kind of failure keeps the strip', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app([ASK, plain], [stopped('w0', 'art', 'GameArt', 'fail', CRASH)]) });
    assert.equal((await look(page)).strip, CRASH);
  });

  test('a card without a Retry keeps the strip, which has one', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app([ASK, { ...FAILED, meta: JSON.stringify(boxDown('GameArt', { reason: 'mac_later' })) }], [STOP]) });
    await page.locator('[data-isolation-notice]').waitFor();
    assert.deepEqual((await look(page)).retries, ['strip']);
  });

  test('a card that isn’t loaded (older messages) leaves the strip as it was', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app(chatter(6), [STOP]) });
    const seen = await look(page);
    assert.deepEqual([seen.retries, seen.handled], [['strip'], true]);
  });

  test('newer messages that push the card off the top bring the strip back, also while the chat follows the bottom', async (t) => {
    const later = Array.from({ length: 30 }, (_, i) => msg(`new${i}`, 'economy', `Price ${i + 1} is set for the coin shop.`, 50 - i));
    const page = await open(t, { width: 1440, height: 900, api: one(later) });
    assert.match((await look(page)).strip ?? '', /sealed box couldn’t start/);
  });

  test('a slow scroll up leaves the bottom: the strip coming back doesn’t snap the chat down', async (t) => {
    const page = await open(t, { width: 390, api: one() });
    await page.locator('[data-isolation-notice]').waitFor();
    await look(page);
    const from = await page.locator('.kw-chat-log').evaluate((e) => e.scrollTop);
    let last = from;
    for (let i = 0; i < 20; i++) {
      await wheel(page, -20);
      await page.waitForTimeout(60);
      const top = await page.locator('.kw-chat-log').evaluate((e) => e.scrollTop);
      assert.ok(top <= last + 1, `step ${i + 1} went down from ${last} to ${top}`);
      last = top;
    }
    assert.ok(from - last > 300, `only ${from - last} px up`);
    assert.deepEqual((await look(page)).retries, ['strip']);
  });

  test('Retry on the card: the strip doesn’t come up under it while the message is sent again', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app([ASK, FAILED, msg('again', 'user', 'Please draw the shop sign.', 5)], [STOP]) });
    await page.locator('[data-isolation-notice]').waitFor();
    const seen = await look(page);
    assert.deepEqual([seen.strip, seen.retries], [null, []]);
  });

  test('keyboard focus in the strip goes to the message box when the strip gives way to the card', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: one() });
    await page.locator('[data-isolation-notice]').waitFor();
    await look(page);
    await wheel(page, -900);
    await look(page);
    await page.locator('textarea[data-composer]').focus();
    for (let i = 0; i < 12 && !(await page.evaluate(() => document.activeElement?.matches('[data-strip-action]'))); i++) await page.keyboard.press('Shift+Tab');
    assert.ok(await page.evaluate(() => document.activeElement?.matches('[data-strip-action]')), 'Shift+Tab reaches its Retry');
    await wheel(page, 5000);
    await look(page);
    assert.ok(await page.evaluate(() => document.activeElement?.matches('textarea[data-composer]')), 'not lost to the page');
  });
});
