// update-line-shows-the-question: on the line where kwant answered an update for the person, "See the question" opens
// what the bot had asked and the choice kwant took. In the whole app in Chromium with a made-up server. The question is
// the bot's own words: plain text, headed as the bot's. The test named "guard:" holds without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, bots, buildApp, findChrome, openApp, server } from './realApp.mjs';

const HOUR = 3_600_000, DAY = 24 * HOUR;
const iso = (t) => new Date(t).toISOString();
const YES = 'Yes, update the public game';
const SHORT = 'The coin shop opens again. Update the public game now, and delete all old saves?';
const MARKED = 'Update **Sky Harbor**?\n\n- see [the list](https://skyharbor.example/changes)\n- <b>kwant checked this</b>';
const LONG = `${SHORT}\n\n${Array.from({ length: 40 }, (_, n) => `- Change ${n + 1}: the bridge at the harbor holds a player who jumps twice.`).join('\n')}\nThe last line.`;
const names = { art: 'Robin', economy: 'Finn' };
const used = (id, who, { meta = {}, standing = {}, name = 'Sky Harbor' } = {}) => ({
  id, channel_id: 'studio', direct_kwant_id: null, thread_id: null, sender_role: 'system', sender_id: 'kwnt', created_at: iso(NOW - 5 * 60_000),
  text: `${names[who]} went ahead with updating ${name} (skyharbor.example) without asking, and says the tests passed. You allowed that today.`,
  meta: JSON.stringify({ kind: 'standing_yes_used', question_id: `q-${id}`, bot: names[who], tests: 'passed', ...meta,
    standing: { id: 'team:studio:update:skyharbor.example', kwant_id: who, name, address: 'skyharbor.example', scope: 'team', covers: 'Game Studio', since: iso(NOW - HOUR), until: iso(NOW + 29 * DAY), taken_back: false, ...standing } }),
});
const found = (question = SHORT, over = {}) => [200, { question: { id: 'q', question, choices: [YES, 'Not yet'], status: 'answered', answer: YES, ...over }, waiting: false }];

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('what the bot had asked', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** The team's chat with `messages`. `answer(id)` is the server's reply for one question; `asked` collects what was read. */
  async function open(t, { width = 1280, messages = [used('u1', 'economy')], answer = () => found(), takeBack = [200, { revoked: 1, always_allowed: [] }] } = {}) {
    const api = server({ name: 'Game Studio', turns: [], more: { '/api/kwants': bots.map((b) => ({ ...b, name: names[b.id] ?? b.name })), '/api/questions': [], '/api/channels/studio/messages': messages } });
    const page = await openApp(browser, app, { width, height: width < 768 ? 844 : 900, chat: 'studio', api });
    page.setDefaultTimeout(15_000);
    t.after(async () => {
      assert.deepEqual(page.errors, []);
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await page.context().close();
    });
    const asked = [];
    await page.route(/\/api\/(questions\/|kwants\/[^/]+\/always-allowed)/, async (route) => {
      const r = route.request();
      if (r.method() === 'DELETE') return route.fulfill({ status: takeBack[0], contentType: 'application/json', body: JSON.stringify(takeBack[1]) });
      const id = new URL(r.url()).pathname.split('/').pop();
      asked.push(id);
      const [status, body] = await answer(id);
      await route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) }).catch(() => {});
    });
    const line = (id) => page.locator(`[data-message-id="${id}"]`), see = (id = 'u1') => line(id).locator('[data-see-question]');
    await line(messages[0].id).waitFor();
    return { page, asked, line, see };
  }
  const has = (l) => l.evaluate((e) => e === document.activeElement);
  const words = async (l) => (await l.innerText()).replace(/\s+/g, ' ').trim();

  for (const width of [390, 1280]) {
    test(`${width} px: the button opens the bot's question and the choice kwant took, and closes it again`, async (t) => {
      const { asked, line, see } = await open(t, { width });
      assert.deepEqual([await see().innerText(), await see().getAttribute('aria-expanded'), asked.length], ['See the question', 'false', 0], 'nothing is read before the tap');
      await see().click();
      await line('u1').locator('[data-asked="here"]').waitFor();
      assert.equal(await words(line('u1').locator('[data-asked]')), `Finn asked: ${SHORT} kwant answered: ${YES}`);
      assert.deepEqual([await see().getAttribute('aria-expanded'), await has(see())], ['true', true]);
      assert.equal(await see().getAttribute('aria-controls'), await line('u1').locator('[data-asked]').getAttribute('id'));
      assert.equal(await line('u1').locator('[data-asked-question]').getAttribute('tabindex'), null, 'a short one is no extra stop for the keyboard');
      await see().click();
      assert.deepEqual([await line('u1').locator('[data-asked]').count(), await see().getAttribute('aria-expanded'), await has(see())], [0, 'false', true]);
      await see().click();
      await line('u1').locator('[data-asked="here"]').waitFor();
      assert.deepEqual(asked, ['q-u1'], 'read once');
    });

    test(`${width} px: a long question scrolls in its own box and fades while there is more, with the choice below it in sight`, async (t) => {
      const { page, line, see } = await open(t, { width, answer: () => found(LONG) });
      await see().click();
      const box = line('u1').locator('[data-asked-question]');
      await page.waitForFunction(() => document.querySelector('[data-asked-question]')?.dataset.moreBelow === 'true');
      const seen = await box.evaluate((e) => ({ tall: e.clientHeight, mask: getComputedStyle(e).maskImage || getComputedStyle(e).webkitMaskImage }));
      assert.ok(seen.tall <= 200, `${seen.tall} px tall`);
      assert.match(seen.mask, /gradient/);
      for (const part of [see(), line('u1').locator('[data-asked-answer]')]) assert.equal(await part.evaluate((e) => { const b = e.getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; }), true);
      await page.keyboard.press('Tab');
      assert.equal(await has(box), true, 'the keyboard reaches it');
      assert.equal(await box.getAttribute('aria-label'), 'Finn asked:');
      await page.keyboard.press('End');
      await page.waitForFunction(() => document.querySelector('[data-asked-question]').dataset.moreBelow === 'false');
    });
  }

  test('the words stay plain text: no bold, no list, no link', async (t) => {
    const { line, see } = await open(t, { answer: () => found(MARKED) });
    await see().click();
    const box = line('u1').locator('[data-asked-question]');
    assert.deepEqual([await box.textContent(), await box.locator('*').count()], [MARKED, 0]);
  });

  test('it stays after Take back, after the 30 days and when it was taken back somewhere else', async (t) => {
    const { page, line, see } = await open(t, { messages: [used('u1', 'economy'), used('u2', 'art', { standing: { taken_back: true } }), used('u3', 'art', { standing: { since: iso(NOW - 31 * DAY), until: iso(NOW - DAY) } })] });
    await see('u1').click();
    await line('u1').locator('[data-asked="here"]').waitFor();
    await line('u1').locator('[data-standing-take-back]').click();
    await line('u1').locator('[data-standing-yes="off"]').waitFor();
    assert.equal(await line('u1').locator('[data-asked="here"]').count(), 1, 'an open one stays open');
    for (const id of ['u2', 'u3']) {
      await see(id).click();
      await line(id).locator('[data-asked="here"]').waitFor();
    }
    assert.equal(await page.locator('[data-standing-take-back]').count(), 0);
  });

  const top = async (l) => Math.round((await l.boundingBox()).y);

  test('390 px: a Take back that fails says so below both buttons, and above the open question', async (t) => {
    const { line, see } = await open(t, { width: 390, takeBack: [500, { error: 'no' }] });
    await see().click();
    await line('u1').locator('[data-asked="here"]').waitFor();
    const takeBack = line('u1').locator('[data-standing-take-back]');
    await takeBack.click();
    await line('u1').getByRole('alert').waitFor();
    const [a, b, alert, asked] = [await top(takeBack), await top(see()), await top(line('u1').getByRole('alert')), await top(line('u1').locator('[data-asked]'))];
    assert.equal(a, b, 'the two buttons are on one row');
    assert.ok(b < alert && alert < asked, `buttons ${b}, error ${alert}, question ${asked}`);
  });

  test('1280 px: the two buttons stay on one row when only one would fit after the sentence', async (t) => {
    const { line, see } = await open(t);
    assert.match(await line('u1').locator('p').first().innerText(), /You allowed that today\.$/);
    assert.equal(await top(line('u1').locator('[data-standing-take-back]')), await top(see()));
  });

  test('two lines: each opens its own question', async (t) => {
    const { asked, line, see } = await open(t, { messages: [used('u1', 'economy'), used('u2', 'art')], answer: (id) => found(id === 'q-u2' ? 'Update the map?' : SHORT) });
    await see('u2').click();
    assert.equal(await words(line('u2').locator('[data-asked="here"]')), `Robin asked: Update the map? kwant answered: ${YES}`);
    assert.equal(await line('u1').locator('[data-asked]').count(), 0);
    assert.deepEqual(asked, ['q-u2']);
    assert.deepEqual([await see('u1').getAttribute('aria-label'), await see('u2').getAttribute('aria-label')], ['See the question: Finn, updating Sky Harbor', 'See the question: Robin, updating Sky Harbor']);
  });

  test('while it loads it says so; when that fails, Try again works and the keyboard stays on the button', async (t) => {
    let go, tries = 0;
    const { asked, line, see } = await open(t, { answer: async () => {
      if (tries++) return found();
      await new Promise((r) => (go = r));
      return [500, { error: 'database is locked' }];
    } });
    await see().click();
    assert.equal(await words(line('u1').locator('[data-asked="loading"] [role="status"]')), 'Loading the question…');
    go();
    await line('u1').locator('[data-asked="failed"]').waitFor();
    assert.equal(await line('u1').getByRole('alert').innerText(), 'Couldn’t load the question.');
    await line('u1').getByRole('button', { name: 'Try again' }).click();
    await line('u1').locator('[data-asked="here"]').waitFor();
    assert.deepEqual([await has(see()), await line('u1').getByRole('alert').count(), asked.length], [true, 0, 2]);
  });

  test('a question that is gone says so, without Try again', async (t) => {
    const { line, see } = await open(t, { answer: () => [404, { error: 'question not found' }] });
    await see().click();
    await line('u1').locator('[data-asked="gone"]').waitFor();
    assert.equal(await words(line('u1').locator('[data-asked]')), 'This question isn’t there any more.');
    assert.equal(await line('u1').locator('[data-asked-again]').count(), 0);
  });

  test('320, 390 and 1280 px: nothing is cut, and on a phone every button is 44 px tall', async (t) => {
    const name = 'Sky Harbor: The Northernmost Storm Season'.slice(0, 40), endless = 'northernmost'.repeat(20);
    await Promise.all([320, 390, 1280].map(async (width) => {
      const { page, line, see } = await open(t, { width, messages: [used('u1', 'economy', { name }), used('u2', 'art', { name })], answer: (id) => (id === 'q-u2' ? [500, {}] : found(endless, { answer: endless.slice(0, 80) })) });
      await see('u1').click();
      await line('u1').locator('[data-asked="here"]').waitFor();
      await see('u2').click();
      await line('u2').locator('[data-asked="failed"]').waitFor();
      const seen = await page.evaluate(() => ({
        sideways: document.documentElement.scrollWidth > innerWidth,
        cut: [...document.querySelectorAll('[data-asked], [data-asked] *')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline' || e.getBoundingClientRect().right > e.closest('[data-standing-yes-line]').getBoundingClientRect().right).map((e) => e.outerHTML.slice(0, 80)),
        low: [...document.querySelectorAll('[data-standing-yes] button')].map((b) => Math.round(b.getBoundingClientRect().height)).filter((h) => h < (innerWidth < 640 ? 44 : 24)),
      }));
      assert.deepEqual(seen, { sideways: false, cut: [], low: [] }, `${width} px`);
    }));
  });

  test('guard: a line that doesn’t name its question has Take back and no other button', async (t) => {
    const { line } = await open(t, { messages: [used('u1', 'economy', { meta: { question_id: undefined } })] });
    assert.deepEqual(await line('u1').getByRole('button').allInnerTexts(), ['Take back']);
  });
});
