// the-message-box-is-one-row-while-a-card-waits: on a phone with under 400 px in view, while an approval waits, the
// message box is one row as long as it is empty or holds one line, so the card gets the room of the second row. Nothing
// moves at the first letter. Both low views are asked: a window that is that low, and a keyboard that only covers the page.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server, turn } from './realApp.mjs';

const P = 'the-message-box-is-one-row-while-a-card-waits: ';

test(`${P}the rule: one row until what the box holds needs two, then two until it is empty`, async () => {
  const { composerNeedsRows, composerStacked, phonePlaceholder } = await loadBundled(`export { composerNeedsRows, composerStacked, phonePlaceholder } from './src/composer.ts';`);
  const needs = (s) => composerNeedsRows({ had: false, hasContent: true, tight: true, more: false, ...s });
  assert.equal(needs({ hasContent: false }), false, 'empty');
  assert.equal(needs({}), false, 'one line');
  assert.equal(needs({ more: true }), true, 'a file, an idea or dictated words');
  assert.equal(needs({ had: true }), true, 'two rows stay while there is text');
  assert.equal(needs({ had: true, hasContent: false }), false, 'emptied');
  assert.equal(needs({ tight: false }), true, 'no card, or 400 px and more');
  const phone = { phone: true, focused: true, hasContent: true };
  assert.deepEqual([composerStacked(phone), composerStacked({ ...phone, oneRow: true }), composerStacked({ ...phone, phone: false })], [true, false, false]);
  const says = (width, oneRow) => phonePlaceholder('GameArt', width, (text) => text.length * 9, oneRow);
  assert.deepEqual([says(200, true), says(100, true), says(72, true), says(72), says(0, true)], ['Message GameArt', 'Message', 'Write', 'Message', 'Message']);
});

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const ASK = { kind: 'approval', id: 'a1', kwant_id: 'art', kwant_name: 'GameArt', title: 'Use Bash', summary: 'Use Bash', status: 'open', timestamp: at(60),
  link: { thread_id: null, channel_id: null, direct_kwant_id: 'art' }, retry: null, tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: 'GameArt', arguments: { command: 'ls art/signs' } } };
/** GameArt is at work and waits for an OK (`card`), with the mic set up; what it hears is always the same. */
const world = (card) => {
  const chat = Array.from({ length: 24 }, (_, i) => ({ id: `o${i}`, thread_id: null, channel_id: null, direct_kwant_id: 'art', sender_role: i % 2 ? 'kwant' : 'user', sender_id: i % 2 ? 'art' : 'user', text: `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, created_at: at(9000 - i * 60), meta: null }));
  return server({ turns: [turn('art', 70)], more: {
    '/api/channels/art/messages': chat,
    '/api/spaces/spc_default/transcribe': { available: true, source: 'openai', why: null, text: 'Yes' },
    '/api/away': { since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting: card ? [ASK] : [], finished: [], failed: [], unseen: { waiting: card ? 1 : 0, finished: 0, failed: 0, total: card ? 1 : 0 } },
  } });
};

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] })]);
  });
  after(() => browser?.close());

  /** Until the box, the card and the messages have stood still for 15 frames. */
  const still = (page) => page.evaluate(async () => {
    let last = '', same = 0;
    for (const until = performance.now() + 15000; performance.now() < until; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = [...document.querySelectorAll('textarea, [data-composer-form], [data-composer-form] button, [data-approval-card], .kw-chat-log [data-message-id]')].map((e) => JSON.stringify(e.getBoundingClientRect())).join();
      same = now === last ? same + 1 : 0;
      last = now;
      if (same >= 15) return;
    }
    throw new Error('the chat never stood still');
  });
  const box = (page) => page.locator('textarea[data-composer]');
  /** `view` px in view: the window itself is that low, or a keyboard covers the rest of it. */
  const see = async (page, form, width, view) => {
    if (form === 'small') await page.setViewportSize({ width, height: view });
    else await page.evaluate((view) => {
      Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => view });
      visualViewport.dispatchEvent(new Event('resize'));
    }, view);
    await still(page);
  };
  const open = async (t, { form = 'small', width = 320, view = 340, card = true } = {}) => {
    const page = await openApp(browser, built, { chat: 'art', width, height: 800, touch: true, track: true, api: world(card) });
    t.after(() => page.context().close());
    if (card) await page.locator('.kw-chat-log [data-approval-card]').waitFor();
    await page.locator('[data-composer-form] button[aria-label="Stop"]').waitFor();
    await page.locator('[data-mic]').waitFor();
    await box(page).tap();
    await see(page, form, width, view);
    return page;
  };
  const event = (page, type, data) => page.evaluate((e) => window.__sse.onmessage({ data: JSON.stringify(e) }), { type, data });
  /** The box as drawn: its rows, its height, its buttons with where they are; and where the card starts. */
  const look = (page) => page.evaluate(() => {
    const r = (e) => e?.getBoundingClientRect(), form = document.querySelector('[data-composer-form]');
    return {
      rows: form.dataset.stacked === 'true' ? 2 : 1,
      height: Math.round(r(form).height), top: Math.round(r(form).top),
      card: r(document.querySelector('.kw-chat-log [data-approval-card]'))?.top ?? null,
      buttons: Object.fromEntries([...form.querySelectorAll('button')].map((b) => [(b.getAttribute('aria-label') || b.textContent).split(' ')[0], Math.round(r(b).left)])),
    };
  });
  const type = async (page, text) => { await page.keyboard.type(text); await still(page); return look(page); };

  for (const form of ['small', 'covered'])
    for (const width of [320, 390])
      test(`${P}${form === 'small' ? 'a low window' : 'a keyboard over the page'}, ${width} px wide: one row under 400 px in view, two from 400`, async (t) => {
        const page = await open(t, { form, width, view: 400 });
        const rows = {}, heights = {};
        for (const view of [400, 399, 360, 340, 300, 400]) {
          await see(page, form, width, view);
          ({ rows: rows[view], height: heights[view] } = await look(page));
        }
        assert.deepEqual(rows, { 300: 1, 340: 1, 360: 1, 399: 1, 400: 2 });
        assert.ok(heights[400] - heights[399] >= 44, `the card gets a row: ${JSON.stringify(heights)}`);
        assert.deepEqual(page.errors, []);
      });

  for (const [form, width] of [['small', 390], ['covered', 320]])
    test(`${P}typing (${form}, ${width} px): nothing moves at the first letter and Send is there; a text over the line gets two rows until the box is empty`, async (t) => {
      const page = await open(t, { form, width });
      const empty = await look(page);
      assert.deepEqual([empty.rows, 'Send' in empty.buttons, 'Dictate' in empty.buttons], [1, false, true]);
      assert.equal(await box(page).getAttribute('placeholder'), width === 320 ? 'Write' : 'Message', 'words that fit, never cut');
      const one = await type(page, 'n');
      assert.deepEqual([one.rows, one.height, one.top, one.card], [1, empty.height, empty.top, empty.card], 'the box and the card stand still');
      assert.deepEqual(one.buttons, { Stop: empty.buttons.Stop, Send: empty.buttons.Dictate }, 'Stop stays, Send is where the mic was');
      assert.ok(await page.locator('[data-composer-form] button[type="submit"]').isEnabled());
      const line = await type(page, 'o, not now');
      assert.deepEqual([line.rows, line.card], [1, empty.card], 'a short answer fits');
      const more = await type(page, ', use the other folder for it');
      assert.equal(more.rows, 2);
      assert.deepEqual(Object.keys(more.buttons), ['Add', 'Mention', 'Stop', 'Dictate', 'Send']);
      for (let i = 0; i < 38; i++) await page.keyboard.press('Backspace');
      await still(page);
      assert.equal(await box(page).inputValue(), 'no');
      assert.equal((await look(page)).rows, 2, 'no back and forth under the typing');
      for (let i = 0; i < 2; i++) await page.keyboard.press('Backspace');
      await still(page);
      assert.deepEqual(await look(page), empty, 'emptied: as it was');
    });

  const DISCUSSION = { kind: 'discussion', speakers: ['art', 'lead'], total_turns: 4, team_id: null };
  for (const [what, text, started] of [['only a space', ' ', null], ['a discussion', 'no', DISCUSSION], ['a handoff', 'no', { ...DISCUSSION, kind: 'handoff' }]])
    test(`${P}${what}, so no Send: every button stays where it is, and the mic's place is never Stop's`, async (t) => {
      const page = await open(t);
      if (started) {
        await event(page, 'DiscussionStarted', started);
        await page.locator(`[data-composer-form] button[aria-label="${started.kind === 'handoff' ? 'Stop' : 'Stop discussion'}"]`).waitFor();
        await still(page);
      }
      const empty = await look(page);
      assert.deepEqual([empty.rows, Object.keys(empty.buttons)], [1, ['Add', 'Mention', 'Stop', 'Dictate']]);
      assert.deepEqual(await type(page, text), empty);
      if (started) assert.equal((await type(page, ', use the other folder for it')).rows, 2, 'a longer text still gets its rows');
    });

  test(`${P}Large text: where even "Write" has no room the two rows stay, from 360 px wide it is one`, async (t) => {
    const large = { newContext: async (o) => {
      const context = await browser.newContext(o);
      await context.addInitScript(() => localStorage.setItem('kwant:appearance', '{"textSize":115}'));
      return context;
    } };
    const page = await openApp(large, built, { chat: 'art', width: 320, height: 800, touch: true, track: true, api: world(true) });
    t.after(() => page.context().close());
    await page.locator('[data-mic]').waitFor();
    await box(page).tap();
    const rows = {};
    for (const width of [320, 360, 320]) {
      await see(page, 'small', width, 340);
      (rows[width] ??= []).push((await look(page)).rows);
    }
    assert.deepEqual(rows, { 320: [2, 2], 360: [1] });
    const empty = await look(page);
    const one = await type(page, 'n');
    assert.deepEqual([one.rows, one.card], [2, empty.card], 'as before this change: nothing moves at the first letter');
    assert.deepEqual(page.errors, []);
  });

  test(`${P}a second line gets the two rows`, async (t) => {
    const page = await open(t);
    assert.equal((await type(page, 'no')).rows, 1);
    await page.keyboard.press('Shift+Enter');
    await still(page);
    assert.equal((await look(page)).rows, 2);
  });

  test(`${P}a file gets the two rows, and taking it out gives one back`, async (t) => {
    const page = await open(t);
    assert.equal((await look(page)).rows, 1);
    await page.locator('[data-composer-form] input[type="file"]').setInputFiles({ name: 'sign.txt', mimeType: 'text/plain', buffer: Buffer.from('open') });
    await page.locator('[aria-label="Files to send"]').waitFor();
    await still(page);
    assert.equal((await look(page)).rows, 2);
    await page.locator('[aria-label="Files to send"] button[aria-label^="Remove"]').first().click();
    await box(page).tap();
    await still(page);
    assert.equal((await look(page)).rows, 1);
  });

  test(`${P}dictation: one row while it listens, two with Send once the words are in, and the mic keeps the focus`, async (t) => {
    const page = await open(t);
    await page.locator('[data-mic]').tap();
    await page.locator('[data-dictation-line="recording"]').waitFor();
    assert.equal((await look(page)).rows, 1);
    await page.waitForTimeout(300); // something to hear
    await page.locator('[data-mic="rec"]').tap();
    await page.waitForFunction(() => document.querySelector('textarea[data-composer]').value === 'Yes');
    await still(page);
    const words = await look(page);
    assert.deepEqual([words.rows, 'Send' in words.buttons, 'Dictate' in words.buttons], [2, true, true]);
    assert.ok(await page.locator('[data-mic]').evaluate((e) => e === document.activeElement));
  });

  test(`${P}the card is answered: the second row comes back and the message being read stays where it is`, async (t) => {
    const page = await open(t);
    const log = await page.locator('.kw-chat-log').boundingBox();
    await page.mouse.move(log.x + 100, log.y + 80);
    await page.mouse.wheel(0, -700);
    await still(page);
    const read = () => page.evaluate(() => {
      const top = document.querySelector('.kw-chat-log').getBoundingClientRect().top;
      const row = [...document.querySelectorAll('.kw-chat-log [data-message-id]')].find((e) => e.getBoundingClientRect().bottom > top + 40);
      return { id: row.dataset.messageId, top: Math.round(row.getBoundingClientRect().top) };
    });
    assert.equal((await look(page)).rows, 1);
    const was = await read();
    await event(page, 'ApprovalWithdrawn', { id: 'a1' });
    await page.locator('.kw-chat-log [data-approval-card]').waitFor({ state: 'detached' });
    await still(page);
    assert.equal((await look(page)).rows, 2);
    assert.deepEqual(await read(), was);
  });

  test(`${P}a text that is there when the card comes keeps its two rows`, async (t) => {
    const page = await open(t, { card: false });
    assert.equal((await look(page)).rows, 2, 'no approval: two rows, as ever');
    assert.equal((await type(page, 'no')).rows, 2);
    await event(page, 'ApprovalRequired', { id: 'a1', kwant_id: 'art', kwant_name: 'GameArt', tool_name: 'Bash', direct_kwant_id: 'art', details: ASK.details });
    await page.locator('.kw-chat-log [data-approval-card]').waitFor();
    await still(page);
    assert.equal((await look(page)).rows, 2);
    for (let i = 0; i < 2; i++) await page.keyboard.press('Backspace');
    await still(page);
    assert.equal((await look(page)).rows, 1, 'and gives one up once it is empty');
  });
});
