// strip-flash-when-its-approval-is-answered: while a card on screen has the ask, the "needs you" strip is hidden. When
// the person answered on that card, the strip showed for a moment: the card was gone before the ask was, or the strip
// came back to fade. The updates after a press come in more than one order, so these tests send them one by one.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { holdTimers } from './heldTimers.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const ago = (sec) => new Date(NOW - sec * 1000).toISOString();
const secs = (sec) => Math.floor(NOW / 1000) - sec;
const msg = (id, who, text, sec, meta = null) => ({ id, thread_id: null, channel_id: null, direct_kwant_id: 'art', sender_role: who === 'user' ? 'user' : 'kwant', sender_id: who, text, created_at: ago(sec), meta });
const waits = (kind, title, over) => ({ kind, id: 'w1', kwant_id: 'art', kwant_name: 'GameArt', title, summary: title, status: 'open', timestamp: ago(60), link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, retry: null, ...over });
const APPROVAL = waits('approval', 'Use Bash', { tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'GameArt', arguments: { command: 'ls art/signs' } } });
const HELD = waits('stopped', 'Blocked: the push of feat/letter is held by pre-push card pp_1');
const GAVE_UP = waits('stopped', 'No account could answer', { message_id: 'gone1' });
const OTHER = waits('stopped', 'Blocked: which sign should I draw first?', { id: 'w2' });
const PUSH = { id: 'pp_1', space_id: 'spc_default', kwant_id: 'art', branch: 'feat/letter', head_sha: 'abc1234', status: 'blocked', needs_you: true, checks: [], updated_at: secs(60), created_at: secs(80),
  blockers: [{ source: 'review', severity: 'high', file: 'src/letter.ts', line: 4, title: 'The letter opens twice' }] };
const LET_GO = { ...PUSH, status: 'overridden', needs_you: false, updated_at: secs(0), override: { by: 'person', reason: 'It is fine as it is.', at: secs(0) } };
const SIZES = { 'a phone': { width: 390, height: 844 }, 'a wide window': { width: 1440, height: 900 } };
const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

// What `approvals` reads as it loads.
globalThis.localStorage ??= { getItem: () => null, setItem() {}, removeItem() {} };

test('only a person’s answer takes the ask along with the card', async () => {
  const { answeredByPerson = () => undefined } = await loadBundled(`export * from './src/approvals';`);
  for (const outcome of ['allowed_once', 'always_allowed', 'denied']) assert.equal(answeredByPerson({ outcome }), true, outcome);
  assert.equal(answeredByPerson({ answered_via: 'telegram' }), true, 'Telegram, from an older server');
  for (const c of [{ outcome: 'expired' }, { outcome: 'cancelled' }, {}, null]) assert.equal(answeredByPerson(c), false, JSON.stringify(c));
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The chat with one ask. The server's answers wait until the test sends them; `s` is what it says meanwhile. */
  const open = async (t, ask, { size = 'a phone', motion = true, buttons = '[data-approval-actions]' } = {}) => {
    const s = { waiting: [ask], push: PUSH };
    const last = ask === GAVE_UP ? [msg('gone1', 'art', '⚠️ [GameArt] No account could answer.', 60, JSON.stringify({ kind: 'turn_failed', gave_up: true, account: { profile_id: 'prof-1', name: 'Work', engine: 'claude', fix: 'key' } }))] : [];
    const api = server({ turns: [], more: {
      '/api/channels/art/messages': [...Array.from({ length: 24 }, (_, i) => msg(`old${i}`, i % 2 ? 'art' : 'user', `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, 9000 - i * 60)), msg('ask', 'user', 'Please draw the shop sign.', 90), ...last],
      ...(ask === HELD && { '/api/spaces/spc_default/dev_mode': { on: true, status: 'ready', repos: [], sources: [] } }),
    } });
    // These two change during a test. (`more` would read a getter only once.)
    Object.defineProperty(api, '/api/away', { get: () => ({ since: ago(54000), last_seen: ago(54000), now: ago(0), stuck_after_minutes: 30, waiting: s.waiting, finished: [], failed: [], unseen: { waiting: s.waiting.length, finished: 0, failed: 0, total: s.waiting.length } }) });
    if (ask === HELD) Object.defineProperty(api, '/api/spaces/spc_default/dev/prepush', { get: () => ({ cards: [s.push] }) });
    const page = await openApp(browser, built, { chat: 'art', ...SIZES[size], api, motion });
    t.after(() => page.context().close());
    const gate = () => { let go; const p = new Promise((r) => (go = r)); return { p, go }; };
    const asked = { answer: gate(), card: gate() }, sent = { answer: gate(), card: gate() };
    const wait = (path, name, body) => page.route(path, async (route) => {
      asked[name].go();
      await route.fulfill(body(await sent[name].p)).catch(() => {});
    });
    await wait('**/api/approvals/*/resolve', 'answer', (r) => r);
    await wait('**/api/dev/prepush/pp_1/override', 'answer', (r) => r);
    await wait('**/api/dev/prepush/pp_1', 'card', () => json(s.push));
    await page.locator(buttons).first().waitFor();
    await still(page);
    return {
      page, s,
      /** A live event, then a few frames in which the app has nothing else to go on. */
      live: async (type, data) => { await page.evaluate((e) => window.__sse.onmessage({ data: JSON.stringify(e) }), { type, data }); await frames(page); },
      reply: async (r = json({ resolved: true })) => { await asked.answer.p; sent.answer.go(r); await frames(page); },
      card: async () => { await asked.card.p; sent.card.go(); await frames(page); },
    };
  };
  const frames = (page, n = 6) => page.evaluate(async (n) => { for (let i = 0; i < n; i++) await new Promise((r) => requestAnimationFrame(() => setTimeout(r))); }, n);
  /** Until the page has looked the same for 15 frames. */
  const still = (page) => page.evaluate(async () => {
    const read = () => { const log = document.querySelector('.kw-chat-log'); return [log.scrollTop, log.scrollHeight, document.querySelector('[data-composer-float]').offsetHeight, document.querySelector('[data-needs-you-slot]').dataset.needsYouSlot].join(); };
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until && same < 15; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = read();
      same = now === last ? same + 1 : 0;
      last = now;
    }
    if (same < 15) throw new Error(`the page never stood still: ${last}`);
  });
  const strip = (page) => page.evaluate(() => {
    const e = document.querySelector('[data-needs-you-strip]');
    return e?.getClientRects().length ? { id: e.dataset.needsYouStrip, height: e.offsetHeight, leaving: e.classList.contains('kw-needs-leave') } : null;
  });
  /** From now on every frame is kept, before and after it is drawn: the strip's place, and the room above the box. */
  const record = (page) => page.evaluate(() => {
    // The strip speaks at most once in 10 seconds, and the page's clock stands still.
    const now = Date.now() + 20_000;
    Date.now = () => now;
    window.__frames = [];
    const read = () => {
      const e = document.querySelector('[data-needs-you-strip]'), box = document.querySelector('[data-composer-form]').getBoundingClientRect(), float = document.querySelector('[data-composer-float]').getBoundingClientRect();
      window.__frames.push({ strip: e?.getClientRects().length ? e.offsetHeight : 0, leaving: !!e?.classList.contains('kw-needs-leave'), above: Math.round(box.top - float.top) });
    };
    const loop = () => { read(); setTimeout(read); requestAnimationFrame(loop); };
    requestAnimationFrame(loop);
  });
  const recorded = async (page) => { await still(page); return page.evaluate(() => window.__frames); };
  const neverSeen = async (page) => {
    const all = await recorded(page);
    assert.ok(all.length > 30, `${all.length} looks`);
    assert.deepEqual(all.filter((f) => f.strip), [], 'the strip took room in no frame');
    assert.deepEqual([...new Set(all.map((f) => f.above))].length, 1, 'the room above the box never changed, so the chat has no reason to move');
    assert.equal(await strip(page), null);
    assert.equal(await page.locator('[data-needs-you-live]').textContent(), 'Nothing needs you here now.', 'a screen reader hears it as before');
    assert.deepEqual(page.errors, []);
  };
  const press = {
    Allow: (page) => page.getByRole('button', { name: 'Allow once' }).click(),
    Deny: (page) => page.getByRole('button', { name: 'Deny', exact: true }).click(),
    push: async (page) => {
      await page.getByRole('button', { name: 'Push anyway…' }).click();
      await page.locator('[data-override-form] textarea').fill('I read it and it is fine as it is.');
      await still(page);
      assert.equal(await strip(page), null, 'the strip leaves it to the card’s form');
      await record(page);
      await page.getByRole('button', { name: 'Push anyway', exact: true }).click();
    },
  };
  /** When the card has moved on, the strip waits a second (HOLD_SETTLE_MS) for the ask to close. From here on the test says
   *  when that second is over: a slow computer needs longer than that for its next step. Every other timer is the real one. */
  const ownSecond = async (page) => {
    const { HOLD_SETTLE_MS } = await loadBundled(`export { HOLD_SETTLE_MS } from './src/askHere';`);
    assert.equal(HOLD_SETTLE_MS, 1000, 'held here, so only this line notices when it gets too short for the ask to close');
    await page.evaluate(`window.__second = (${holdTimers})((ms) => ms === ${HOLD_SETTLE_MS}); null`);
    return {
      /** The page has the card's news: the second runs, or the strip is there without it. */
      begun: () => page.waitForFunction(() => window.__second.pending().length || document.querySelector('[data-needs-you-strip]')?.getClientRects().length),
      over: async () => { await page.evaluate(() => window.__second.run()); await frames(page); },
    };
  };
  const answered = (outcome) => ['ApprovalWithdrawn', { id: 'w1', outcome }];
  const closed = ['waiting_updated', { item: { id: 'w1', status: 'closed' } }];
  const cardMoved = ['dev_prepush', { space_id: 'spc_default', id: 'pp_1', kwant_id: 'art', status: 'overridden' }];
  const HOLD = { buttons: '[data-prepush-actions]' };

  for (const size of Object.keys(SIZES)) {
    for (const [name, outcome] of [['Allow', 'allowed_once'], ['Deny', 'denied']]) {
      test(`${size}, ${name}: the reply comes first, and the strip is never seen`, async (t) => {
        const { page, s, reply } = await open(t, APPROVAL, { size });
        await record(page);
        await press[name](page);
        s.waiting = [];
        await reply();
        await neverSeen(page);
      });
      test(`${size}, ${name}: the live update comes first, and the strip is never seen`, async (t) => {
        const { page, s, live, reply } = await open(t, APPROVAL, { size });
        await record(page);
        await press[name](page);
        s.waiting = [];
        await live(...answered(outcome));
        await reply();
        await neverSeen(page);
      });
    }
    test(`${size}, a held push: its ask closes before its card moves on, and the strip is never seen`, async (t) => {
      const { page, s, live, card, reply } = await open(t, HELD, { size, ...HOLD });
      await press.push(page);
      Object.assign(s, { waiting: [], push: LET_GO });
      await live(...cardMoved);
      await live(...closed);
      await card();
      await reply(json(LET_GO));
      await neverSeen(page);
    });
    test(`${size}, a held push: its card moves on before its ask closes, and the strip is never seen`, async (t) => {
      const { page, s, live, card, reply } = await open(t, HELD, { size, ...HOLD });
      await press.push(page);
      const second = await ownSecond(page);
      Object.assign(s, { waiting: [], push: LET_GO });
      await live(...cardMoved);
      await card();
      await second.begun();
      await live(...closed);
      await second.over();
      await reply(json(LET_GO));
      await neverSeen(page);
    });
    test(`${size}, a held push: its ask is still open when the second is over, and only then the strip comes`, async (t) => {
      const { page, s, live, card, reply } = await open(t, HELD, { size, ...HOLD });
      await press.push(page);
      const second = await ownSecond(page);
      s.push = LET_GO;
      await live(...cardMoved);
      await card();
      await second.begun();
      assert.deepEqual((await recorded(page)).filter((f) => f.strip), [], 'the strip waits for the ask to close');
      await second.over();
      await page.locator('[data-needs-you-strip="w1"]').waitFor();
      await reply(json(LET_GO));
      await still(page);
      assert.equal((await strip(page))?.id, 'w1', 'and it stays');
      assert.deepEqual(page.errors, []);
    });
  }

  test('a reply that gave up: its ask closes, and the strip is never seen', async (t) => {
    const { page, s, live } = await open(t, GAVE_UP, { buttons: '[data-message-id="gone1"]' });
    assert.equal(await strip(page), null, 'the strip leaves it to the notice');
    await record(page);
    s.waiting = [];
    await live(...closed);
    await neverSeen(page);
  });

  /** Reading further up: the card is off screen, so the strip is there. */
  const readUp = async (page) => {
    const box = await page.locator('.kw-chat-log').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + 150);
    await page.mouse.wheel(0, -900);
    await page.locator('[data-needs-you-strip]').waitFor();
    await still(page);
  };
  for (const motion of [true, false])
    test(`a strip that was there ${motion ? 'takes its 120 ms to leave' : 'leaves at once with reduced motion'}, and the messages stay put`, async (t) => {
      const { page, s, live } = await open(t, APPROVAL, { motion });
      await readUp(page);
      const row = () => page.locator('[data-message-id="old12"]').evaluate((e) => Math.round(e.getBoundingClientRect().top));
      const was = await row();
      await record(page);
      s.waiting = [];
      await live(...closed);
      const all = await recorded(page);
      assert.equal(all.some((f) => f.leaving && f.strip), motion);
      assert.equal(await strip(page), null);
      assert.equal(await row(), was);
    });

  test('an answer that fails: the strip stays with the card, and is back when its buttons are out of view', async (t) => {
    const { page, reply } = await open(t, APPROVAL);
    await press.Allow(page);
    await reply(json({ error: 'restarting' }, 503));
    await still(page);
    assert.equal(await strip(page), null);
    assert.equal(await page.locator('[data-approval-actions]').count(), 1);
    await readUp(page);
    assert.equal((await strip(page)).id, 'w1');
  });

  test('an approval that ran out is no answer: the strip says what is still open', async (t) => {
    const { page, live } = await open(t, APPROVAL);
    // The next list never comes: this one still has the ask, so the card would be back within a second and the strip gone.
    await page.route('**/api/away', () => {});
    await live(...answered('expired'));
    await page.locator('[data-needs-you-strip="w1"]').waitFor();
    await still(page);
    assert.equal((await strip(page))?.id, 'w1', 'and it stays');
  });

  test('another ask that is there when the answer lands shows at once', async (t) => {
    const { page, s, live } = await open(t, APPROVAL);
    await press.Allow(page);
    s.waiting = [APPROVAL, OTHER];
    await live('question_updated', {});
    await page.locator('[data-needs-you-strip]').waitFor();
    await live(...answered('allowed_once'));
    assert.deepEqual([(await strip(page)).id, (await strip(page)).leaving], ['w2', false]);
  });

  test('a held push whose ask stays open: the strip takes it over within two seconds', async (t) => {
    const { page, s, live, card, reply } = await open(t, HELD, HOLD);
    await press.push(page);
    s.push = LET_GO;
    await live(...cardMoved);
    await card();
    await page.locator('[data-needs-you-strip="w1"]').waitFor({ timeout: 2000 });
    await reply(json(LET_GO));
    await still(page);
    assert.equal((await strip(page)).id, 'w1');
  });
});
