// strip-holds-still-near-the-end: near the end of a chat the "needs you" strip came and went, and after one hard scroll
// down the chat could stop short of its newest message. Rows coming into view are drawn at an estimated height first;
// when they settled, and when the strip left, the chat got shorter, and that was read as the person scrolling up.
// Which row settles when is up to the browser, so these tests hold a row's height back and let it go themselves.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const m = await loadBundled(`export * from './src/approvalVisibility';`);

test('a view that moved up by no more than the chat got shorter was not scrolled by the person', () => {
  const moved = (top, height) => m.movedByShrinking({ scrollTop: 1000, scrollHeight: 2000 }, { scrollTop: top, scrollHeight: height });
  assert.equal(moved(927, 1927), true, 'a row above settled 73 px lower');
  assert.equal(moved(960, 1850), true, 'the strip left, and the view was not quite at the end');
  assert.equal(moved(927, 2000), false, 'the same move with nothing lost is a scroll');
  assert.equal(moved(700, 1927), false, 'further than the chat lost: a scroll');
  assert.equal(moved(927, 2073), false, 'the chat grew');
  assert.equal(moved(1000, 1927), false, 'the view did not move');
  assert.equal(moved(1040, 1927), false, 'the view moved down');
});

// strip-follows-its-last-room: numbers from a real run. The strip took 104 px along and a row settled 73 px lower, while
// a row above the card was drawn at its 160 px estimate for one frame, 54 px too tall.
test('a row too tall for a frame doesn’t hide what the chat lost', () => {
  const was = { scrollTop: 2945, scrollHeight: 3744 }, now = { scrollTop: 2768, scrollHeight: 3621 };
  assert.equal(m.movedByShrinking(was, now, 54), true, '177 px up, 123 px shorter, and 54 px of rows on top');
  assert.equal(m.movedByShrinking(was, now), false, 'without the row it is further than the chat lost: a scroll');
  assert.equal(m.movedByShrinking(was, { scrollTop: 2925, scrollHeight: 3798 }, 54), false, 'a row grew and nothing was lost: a scroll');
});

test('room that leaves with the strip is no distance to the newest message', () => {
  const at = (gap) => ({ scrollHeight: 2000, clientHeight: 700, scrollTop: 1300 - gap });
  assert.deepEqual([79, 80, 200].map((gap) => m.isNearBottom(at(gap))), [true, false, false]);
  assert.deepEqual([80, 229, 230].map((gap) => m.isNearBottom(at(gap), 150)), [true, true, false]);
});

const ago = (sec) => new Date(NOW - sec * 1000).toISOString();
const msg = (id, who, text, sec) => ({ id, thread_id: null, channel_id: null, direct_kwant_id: 'art', sender_role: who === 'user' ? 'user' : 'kwant', sender_id: who, text, created_at: ago(sec), meta: null });
const waits = (kind, title, over) => ({ kind, id: 'w1', kwant_id: 'art', kwant_name: 'GameArt', title, summary: title, status: 'open', timestamp: ago(60), link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, retry: null, ...over });
const APPROVAL = waits('approval', 'Use Bash', { tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'GameArt', arguments: { command: 'ls art/signs' } } });
const HELD = waits('stopped', 'Blocked: the push of feat/letter is held by pre-push card pp_1');
const secs = (sec) => Math.floor(NOW / 1000) - sec;
const pushCard = { '/api/spaces/spc_default/dev_mode': { on: true, status: 'ready', repos: [], sources: [] }, '/api/spaces/spc_default/dev/prepush': { cards: [{
  id: 'pp_1', space_id: 'spc_default', kwant_id: 'art', branch: 'feat/letter', head_sha: 'abc1234', status: 'blocked', needs_you: true, checks: [], updated_at: secs(60), created_at: secs(80),
  blockers: [{ source: 'review', severity: 'high', file: 'src/letter.ts', line: 4, title: 'The letter opens twice' }] }] } };
const app = (waiting, more = {}) => server({ turns: [], more: {
  '/api/channels/art/messages': [...Array.from({ length: 24 }, (_, i) => msg(`old${i}`, i % 2 ? 'art' : 'user', `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, 9000 - i * 60)), msg('ask', 'user', 'Please draw the shop sign.', 90)],
  '/api/away': { since: ago(54000), last_seen: ago(54000), now: ago(0), stuck_after_minutes: 30, waiting: [waiting], finished: [], failed: [], unseen: { waiting: 1, finished: 0, failed: 0, total: 1 } },
  ...more,
} });
const ASKS = {
  'an approval': { api: () => app(APPROVAL), buttons: '[data-approval-actions]' },
  'a held push': { api: () => app(HELD, pushCard), buttons: '[data-prepush-actions]' },
};
const SIZES = [['a phone', { width: 390, height: 844 }], ['a wide window', { width: 1440, height: 900 }]];

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The chat once it has stood still for 20 frames, and every state the strip had since the last look. */
  const look = (page) => page.evaluate(async () => {
    const log = document.querySelector('.kw-chat-log');
    const read = () => ({ strip: document.querySelector('[data-needs-you-slot]').dataset.needsYouSlot, short: Math.round(log.scrollHeight - log.scrollTop - log.clientHeight), top: Math.round(log.scrollTop) });
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = read(), key = JSON.stringify(now);
      same = key === last ? same + 1 : 0;
      last = key;
      if (same >= 20) return { ...now, changes: window.__strip.splice(0) };
    }
    throw new Error(`the chat never stood still: ${last}`);
  });
  const open = async (t, size, ask) => {
    const page = await openApp(browser, built, { chat: 'art', ...size, api: ask.api() });
    t.after(() => page.context().close());
    await page.locator(ask.buttons).waitFor();
    await page.evaluate(() => {
      const slot = document.querySelector('[data-needs-you-slot]');
      window.__strip = [];
      new MutationObserver(() => window.__strip.push(slot.dataset.needsYouSlot)).observe(slot, { attributeFilter: ['data-needs-you-slot'] });
    });
    const seen = await look(page);
    assert.deepEqual([seen.strip, seen.short], ['aside', 0], 'the chat opens at its newest message, and the strip leaves it to the card');
    const box = await page.locator('.kw-chat-log').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + 150);
    return page;
  };
  const up = async (page) => {
    await page.mouse.wheel(0, -900);
    const seen = await look(page);
    assert.deepEqual([seen.strip, seen.changes], ['shown', ['shown']], 'reading further up, the strip is there');
    return seen;
  };

  for (const [size, dims] of SIZES)
    for (const [name, ask] of Object.entries(ASKS)) {
      test(`${size}, ${name}: a row that settles after the scroll down leaves the chat at its newest message`, async (t) => {
        const page = await open(t, dims, ask);
        await up(page);
        // A row above the view at the end stands 73 px taller than it is, until the chat has reached its end.
        await page.evaluate(() => {
          const log = document.querySelector('.kw-chat-log'), row = log.querySelector('[data-message-id="old6"]');
          row.style.paddingBottom = '73px';
          const gap = () => log.scrollHeight - log.scrollTop - log.clientHeight;
          const wait = () => (gap() > 2 ? requestAnimationFrame(wait) : requestAnimationFrame(() => (row.style.paddingBottom = '')));
          window.__letGo = wait;
        });
        await page.evaluate(() => window.__letGo());
        await page.mouse.wheel(0, 5000);
        const seen = await look(page);
        assert.deepEqual([seen.short, seen.strip, seen.changes], [0, 'aside', ['aside']]);
      });

      test(`${size}, ${name}: a scroll down to where the chat ends without the strip ends at the newest message`, async (t) => {
        const page = await open(t, dims, ask);
        const { short } = await up(page);
        // The strip came back under a scroll down that was on its way: the end moved down by its height.
        const strip = await page.locator('[data-needs-you-strip]').evaluate((e) => e.offsetHeight);
        assert.ok(strip > 80, `the strip is ${strip} px high`);
        await page.mouse.wheel(0, short - strip);
        const seen = await look(page);
        assert.deepEqual([seen.short, seen.strip, seen.changes], [0, 'aside', ['aside']]);
      });

      test(`${size}, ${name}: buttons that only look on screen until the rows settle don’t move the strip`, async (t) => {
        const page = await open(t, dims, ask);
        await up(page);
        // During the scroll event the rows above are as short as an estimate can be, so the buttons seem to be on screen.
        const [before, during] = await page.evaluate((buttons) => new Promise((done) => {
          const log = document.querySelector('.kw-chat-log'), row = document.querySelector(buttons);
          const at = () => row.getBoundingClientRect().top;
          window.addEventListener('scroll', (e) => {
            if (e.target !== log) return;
            const was = at(), card = row.closest('[data-approval-card], [id^="prepush-"]');
            card.style.transition = 'none';
            card.style.transform = `translateY(${log.getBoundingClientRect().top + 60 - was}px)`;
            const now = at();
            // The app reads the page in its own listener, right after this one; the row settles before the frame is drawn.
            requestAnimationFrame(() => (card.style.transform = ''));
            done([was, now]);
          }, { capture: true, once: true });
          log.scrollTop -= 30;
        }), ask.buttons);
        assert.ok(during < before - 100, `the buttons moved from ${before} to ${during}`);
        const seen = await look(page);
        assert.deepEqual([seen.strip, seen.changes], ['shown', []]);
      });
    }

  /** Scrolls to the end, and in the moment the strip's room has left the chat runs `then` in the page, before the next frame. */
  const asTheRoomLeaves = async (page, then, arg) => {
    await up(page);
    await page.evaluate(([then, arg]) => {
      const log = document.querySelector('.kw-chat-log'), room = Number(log.dataset.composerRoom);
      const seen = new MutationObserver(() => {
        if (Number(log.dataset.composerRoom) >= room) return;
        seen.disconnect();
        window.__then = new Function('log', 'arg', `return (${then})(log, arg)`)(log, arg);
      });
      seen.observe(log, { attributeFilter: ['data-composer-room'] });
      const row = log.querySelector('[data-message-id="old6"]');
      row.style.transition = log.querySelector('[data-message-id="old20"]').style.transition = 'none';
      row.style.paddingBottom = '73px';
    }, [String(then), arg]);
    await page.mouse.wheel(0, 5000);
    await page.waitForFunction(() => window.__then !== undefined);
    return look(page);
  };

  test('a wide window, a held push: a row too tall for a frame as the strip’s room leaves keeps the chat at its newest message', async (t) => {
    const page = await open(t, SIZES[1][1], ASKS['a held push']);
    const seen = await asTheRoomLeaves(page, (log) => {
      const [settles, tall] = ['old6', 'old20'].map((id) => log.querySelector(`[data-message-id="${id}"]`));
      settles.style.paddingBottom = '';
      const top = log.scrollTop;
      tall.style.paddingBottom = '54px';
      requestAnimationFrame(() => requestAnimationFrame(() => (tall.style.paddingBottom = '')));
      return top;
    });
    assert.deepEqual([seen.short, seen.strip, seen.changes], [0, 'aside', ['aside']]);
  });

  for (const by of ['wheel', 'touch', 'key'])
    test(`a wide window, a held push: a short scroll up by ${by} as the strip’s room leaves stops the following`, async (t) => {
      const page = await open(t, SIZES[1][1], ASKS['a held push']);
      const seen = await asTheRoomLeaves(page, (log, by) => {
        const touch = (type, clientY) => log.dispatchEvent(new TouchEvent(type, { bubbles: true, touches: [new Touch({ identifier: 1, target: log, clientY })] }));
        if (by === 'wheel') log.dispatchEvent(new WheelEvent('wheel', { bubbles: true, deltaY: -30 }));
        if (by === 'touch') touch('touchstart', 300), touch('touchmove', 330);
        if (by === 'key') document.body.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'ArrowUp' }));
        // What the browser does with it. The row settles in the same moment.
        log.scrollTop -= 30;
        log.querySelector('[data-message-id="old6"]').style.paddingBottom = '';
        return log.scrollTop;
      }, by);
      assert.equal(seen.short, 30, 'the chat stays where the person put it');
    });

  test('reading a little above the end stays where it is', async (t) => {
    const page = await open(t, SIZES[0][1], ASKS['an approval']);
    const { short } = await up(page);
    const strip = await page.locator('[data-needs-you-strip]').evaluate((e) => e.offsetHeight);
    await page.mouse.wheel(0, short - strip - 200);
    const at = await look(page);
    assert.ok(at.short > strip + 100, `${at.short} px short`);
    // A row further up settles: the chat gets shorter, and the reader's place stays.
    const rows = () => page.locator('[data-approval-card]').evaluate((e) => Math.round(e.getBoundingClientRect().top));
    const was = await rows();
    await page.locator('[data-message-id="old2"]').evaluate(async (e) => { e.style.paddingBottom = '73px'; await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); e.style.paddingBottom = ''; });
    const seen = await look(page);
    assert.deepEqual([seen.short, await rows(), seen.changes], [at.short, was, []]);
  });
});
