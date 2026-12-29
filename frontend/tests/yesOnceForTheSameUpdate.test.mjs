// yes-once-for-the-same-update, the part people see: kwant's own extra choice on a question's card, the line in the chat
// when kwant answered for the person, why a card asks in spite of it, and Take back on the card, on the line and in the
// bot's settings. The payloads are the server's (src/server/standing_yes.rs). Tests named "guard:" hold without the change.
import { after, afterEach, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { JSDOM } from 'jsdom';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, bots, buildApp, findChrome, openApp, server } from './realApp.mjs';

const dom = new JSDOM('<!doctype html><html><body></body></html>', { url: 'http://localhost/', pretendToBeVisual: true });
for (const k of ['window', 'document', 'navigator', 'HTMLElement', 'HTMLButtonElement', 'Element', 'Node', 'Event', 'MouseEvent', 'requestAnimationFrame', 'cancelAnimationFrame', 'getComputedStyle', 'localStorage', 'sessionStorage']) {
  Object.defineProperty(globalThis, k, { value: dom.window[k], configurable: true, writable: true });
}

const m = await loadBundled(`
  export { default as React } from 'react';
  export { createRoot } from 'react-dom/client';
  export { QuestionCard } from './src/components/QuestionCard';
  export { AlwaysAllowedList } from './src/components/ApprovalsSetting';
  export { parseQuestionMeta } from './src/questions';
`);

const HOUR = 3_600_000, DAY = 24 * HOUR;
const iso = (t) => new Date(t).toISOString();
const ADDRESS = 'skyharbor.example';
const YES = 'Yes, update the public game', NO = 'Not yet';
const ROW = `team:studio:update:${ADDRESS}`;
const REFUSED = { error: 'kwant can’t save “don’t ask again” for this one now. You can still pick an answer.', code: 'standing_yes_refused' };
const OFFER = { name: 'Sky Harbor', address: ADDRESS, choice: 0, yeses: 2, scope: 'team', covers: 'Game Studio', bot: 'Robin', tests: 'passed', days: 30, a_day: 5 };
const OFFER_TEXT = [`You’ve said yes to this twice. You can also say yes to the next updates of ${ADDRESS} by every bot in Game Studio, for 30 days and at most 5 a day.`,
  'They still ask if a test failed, it costs money or it can’t be undone. kwant can’t check that, or the address: it goes by what the bots say.'];
const DONT_ASK = 'Yes, and don’t ask again before updating Sky Harbor';
const ANYWAY = 'You said not to ask before updating Sky Harbor. This time Finn says a test failed, so kwant asks.';
const FAILED = 'Couldn’t take that back. Try again.';
const TAKEN = 'Taken back. Every bot in Game Studio asks again before updating Sky Harbor.';
const standing = (since = NOW, over = {}) => ({ id: ROW, kwant_id: 'art', name: 'Sky Harbor', address: ADDRESS, scope: 'team', covers: 'Game Studio', since: iso(since), until: iso(since + 30 * DAY), taken_back: false, ...over });
const card = (over = {}) => ({ kind: 'ask_user', question_id: 'q1', question: 'The stuck door in Sky Harbor is fixed. Update the public game now?', choices: [YES, NO], status: 'open', answer: null, why_you: 'outside', checked: 'Played it through twice on the test copy.', ...over });
const flat = (e) => e.textContent.replace(/\s+/g, ' ').trim();
const settle = async () => {
  for (let i = 0; i < 30; i++) await new Promise((r) => setTimeout(r, 0));
};

const mounted = [];
afterEach(() => {
  for (const u of mounted.splice(0)) u();
});
async function mount(what, props) {
  const host = document.createElement('div');
  document.body.append(host);
  const root = m.createRoot(host);
  root.render(m.React.createElement(what, props));
  await settle();
  mounted.push(() => { root.unmount(); host.remove(); });
  return host;
}
const question = (meta, props = {}) => mount(m.QuestionCard, { meta: m.parseQuestionMeta(JSON.stringify(meta)), messageId: 'm1', kwantName: 'Robin', waiting: true, onAnswer: async () => {}, onDismiss: async () => {}, ...props });
const click = async (el) => {
  el.dispatchEvent(new MouseEvent('click', { bubbles: true }));
  await settle();
};

describe('the card', () => {
  test('the offer: what one yes covers, and that kwant only has the bots’ word', async () => {
    const box = (await question(card({ offer: OFFER }))).querySelector('[data-standing-offer]');
    assert.deepEqual([...box.querySelectorAll('p')].map(flat), OFFER_TEXT);
    assert.equal(flat(box.querySelector('button')), DONT_ASK);
    assert.equal(box.querySelector('button').getAttribute('aria-describedby'), box.querySelector('div').id);
    assert.equal(box.querySelectorAll('div[id] p').length, 2, 'a screen reader hears both paragraphs');
  });

  test('the offer for one bot, after more than two yeses', async () => {
    const host = await question(card({ offer: { ...OFFER, yeses: 3, scope: 'bot', covers: 'Robin' } }));
    assert.deepEqual([...host.querySelectorAll('[data-standing-offer] p')].map(flat), [`You’ve said yes to this 3 times. You can also say yes to the next updates of ${ADDRESS} by Robin, for 30 days and at most 5 a day.`,
      'Robin still asks if a test failed, it costs money or it can’t be undone. kwant can’t check that, or the address: it goes by what Robin says.']);
  });

  test('the tap sends the bot’s yes with "always", and a plain Yes sends the choice alone', async () => {
    const sent = [];
    const onAnswer = async (...a) => void sent.push(a);
    await click((await question(card({ choices: [NO, YES], offer: { ...OFFER, choice: 1 } }), { onAnswer })).querySelector('[data-standing-offer] button'));
    await click((await question(card({ offer: OFFER }), { onAnswer })).querySelector('[role="group"] button'));
    assert.deepEqual(sent, [['q1', { choice: 1, always: true }], ['q1', { choice: 0 }]]);
  });

  test('while it is sent, every button is off and the spinner is on kwant’s choice only', async () => {
    let done;
    const host = await question(card({ offer: OFFER }), { onAnswer: () => new Promise((r) => { done = r; }) });
    await click(host.querySelector('[data-standing-offer] button'));
    assert.ok([...host.querySelectorAll('button')].every((b) => b.disabled));
    assert.equal(host.querySelectorAll('.animate-spin').length, 1);
    assert.ok(host.querySelector('[data-standing-offer] .animate-spin'));
    done();
    await settle();
  });

  test('why it asks in spite of a standing yes takes the place of "Only you can answer"', async () => {
    const host = await question(card({ asks_anyway: { name: 'Sky Harbor', address: ADDRESS, reason: 'tests_failed', said_by: 'Finn', text: ANYWAY } }));
    assert.equal(flat(host.querySelector('[data-asks-anyway]')), ANYWAY);
    assert.doesNotMatch(host.textContent, /Only you can answer/);
    assert.equal(host.querySelector('[data-standing-offer]'), null);
  });

  test('closed: until when it holds, and after that only that it ended', async () => {
    const answered = { status: 'answered', answer: YES, offer: OFFER };
    const real = Date.now;
    try {
      for (const [now, text, buttons] of [
        [NOW + DAY, 'Every bot in Game Studio won’t ask again before updating Sky Harbor, until Jan 25.', 1],
        [NOW + 30 * DAY, '“Don’t ask again” for updating Sky Harbor ended on Jan 25.', 0],
      ]) {
        Date.now = () => now;
        const host = await question(card({ ...answered, standing: standing() }));
        assert.equal(flat(host.querySelector('[data-standing-yes] p')), text);
        assert.equal(host.querySelectorAll('[data-standing-take-back]').length, buttons);
        assert.equal(host.querySelector('[data-standing-offer]'), null, 'the key stays on the closed card, the choice doesn’t');
      }
    } finally {
      Date.now = real;
    }
  });

  test('guard: an older server, or an offer with a part missing: the card has nothing new on it', async () => {
    const plain = (await question(card())).innerHTML;
    assert.match(plain, /Only you can answer: It sends something or contacts someone\./);
    assert.doesNotMatch(plain, /data-standing|data-asks-anyway/);
    for (const over of [{ offer: null }, { offer: { ...OFFER, choice: 2 } }, { offer: { ...OFFER, address: '' } }, { offer: { ...OFFER, days: undefined } }, { asks_anyway: { text: ' ' } }, { standing: { ...standing(), id: '' } }])
      assert.equal((await question(card(over))).innerHTML, plain, JSON.stringify(over));
  });
});

describe('Allowed without asking', () => {
  const row = (over = {}) => ({ id: ROW, scope: 'team', team_id: 'studio', team_name: 'Game Studio', kind: 'update', name: 'Sky Harbor', address: ADDRESS, target: ADDRESS, value: ADDRESS, label: 'updating Sky Harbor', tool_name: 'ask_user', conversation: null, conversation_kind: 'team', conversation_label: 'every bot in Game Studio', created_at: iso(NOW - 26 * HOUR), until: iso(NOW - 26 * HOUR + 30 * DAY), ...over });
  const own = row({ id: `bot:update:${ADDRESS}`, scope: 'bot', team_id: undefined, team_name: undefined, conversation_kind: 'bot', conversation_label: 'every chat and routine' });
  const site = { scope: 'bot', kind: 'host', target: 'fonts.example.com', value: 'fonts.example.com', tool_name: 'WebFetch', conversation: null, conversation_kind: 'bot', conversation_label: '', created_at: iso(NOW - 6 * DAY) };
  let calls, reply;
  const list = async (rows) => {
    calls = [];
    globalThis.fetch = dom.window.fetch = async (url, init) => {
      const get = !init?.method;
      if (!get) calls.push([init.method, String(url), JSON.parse(init.body)]);
      const [status, body] = get ? [200, rows] : reply;
      return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
    };
    return mount(m.AlwaysAllowedList, { kwantId: 'art', kwantName: 'Robin', now: NOW });
  };
  const words = (host) => [...host.querySelectorAll('[data-always-allowed-row]')].map((r) => [...r.querySelectorAll('p')].map(flat));

  test('the row says what, where and until when, and the intro fits it', async () => {
    const host = await list([row(), site]);
    assert.deepEqual(words(host), [['Updating Sky Harbor', `only ${ADDRESS}, for every bot in Game Studio · until Jan 24`], ['Going online to fonts.example.com', 'in every chat and routine · allowed 6 days ago']]);
    assert.match(flat(host), /You allowed these yourself\. Each one goes ahead without a card where it says, also after kwant restarts\./);
    assert.doesNotMatch(flat(host), /You answered Always allow/);
    assert.deepEqual(words(await list([own])), [['Updating Sky Harbor', `only ${ADDRESS}, in every chat and routine · until Jan 24`]]);
    const time = (await list([row()])).querySelector('time');
    assert.deepEqual([time.dateTime || time.getAttribute('datetime'), time.title.startsWith('Allowed ')], [row().until, true]);
  });

  test('Take back, for the team and for one bot', async () => {
    reply = [200, { revoked: 1, always_allowed: [] }];
    let host = await list([row()]);
    await click(host.querySelector('[data-take-back]'));
    assert.deepEqual(calls, [['DELETE', '/api/kwants/art/always-allowed', { id: ROW }]]);
    assert.equal(flat(host), TAKEN);
    host = await list([own]);
    await click(host.querySelector('[data-take-back]'));
    assert.deepEqual(calls, [['DELETE', '/api/kwants/art/always-allowed', { kind: 'update', value: ADDRESS }]]);
    assert.equal(flat(host), 'Taken back. Robin asks again before updating Sky Harbor.');
  });

  test('a Take back that fails says so, and the row and its button stay', async () => {
    reply = [500, { error: 'it couldn’t be removed: try again' }];
    const host = await list([row()]);
    await click(host.querySelector('[data-take-back]'));
    assert.equal(flat(host.querySelector('[role="alert"]')), FAILED);
    assert.equal(host.querySelector('[data-take-back]').disabled, false);
  });

  test('guard: without such a row the intro is the one from before', async () => {
    assert.match(flat(await list([site])), /You answered Always allow on these\. Each one runs without a card where it says/);
  });
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in the real app', { skip }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  const names = { art: 'Robin', economy: 'Finn' };
  const said = (id, who, text, min, meta = null) => ({ id, channel_id: 'studio', direct_kwant_id: null, thread_id: null, sender_role: who === 'user' ? 'user' : who === 'kwnt' ? 'system' : 'kwant', sender_id: who, text, created_at: iso(NOW - min * 60_000), meta: meta && JSON.stringify(meta) });
  const asked = (over = {}) => said('m1', 'art', 'The stuck door is fixed.', 4, card(over));
  // Written yesterday, about a yes given that same day.
  const used = (id, who, min, over = {}) => said(id, 'kwnt', `${names[who]} went ahead with updating Sky Harbor (${ADDRESS}) without asking, and says the tests passed. You allowed that today.`, min,
    { kind: 'standing_yes_used', question_id: `q-${id}`, bot: names[who], tests: 'passed', standing: standing(NOW - 26 * HOUR, { kwant_id: who, ...over }) });
  const record = (over = {}) => ({ id: 'q1', kwant_id: 'art', channel_id: 'studio', direct_kwant_id: null, thread_id: null, turn_id: null, question: card().question, choices: [YES, NO], status: 'open', answer: null, message_id: 'm1', created_at: iso(NOW - 240_000), answered_at: null, ...over });

  /** The team's chat with `messages`. `answer(method, path, body)` is the server for what the person presses; `push` is its live stream. */
  async function open(t, { width = 1440, theme = 'dark', messages, answer = () => [404, {}] }) {
    const api = server({ name: 'Game Studio', turns: [], more: { '/api/kwants': bots.map((b) => ({ ...b, name: names[b.id] ?? b.name })), '/api/questions': messages.some((x) => x.meta?.includes('"status":"open"')) ? [record()] : [], '/api/channels/studio/messages': messages } });
    // The page's stream is a stub with no way in: keep hold of it as the app makes it.
    const withStream = { newContext: async (o) => {
      const context = await browser.newContext(o);
      await context.addInitScript(() => {
        let Stub;
        Object.defineProperty(window, 'EventSource', { configurable: true, get: () => Stub, set: (S) => { Stub = class extends S { constructor(...a) { super(...a); window.liveStream = this; } }; } });
      });
      return context;
    } };
    const page = await openApp(withStream, app, { width, height: width < 768 ? 844 : 900, theme, chat: 'studio', api });
    page.setDefaultTimeout(15_000);
    t.after(async () => {
      assert.deepEqual(page.errors, []);
      await page.context().close();
    });
    const sent = [];
    const push = (type, data) => page.evaluate((e) => window.liveStream.onmessage({ data: JSON.stringify(e) }), { type, data });
    await page.route(/\/api\/(questions\/|kwants\/[^/]+\/always-allowed)/, async (route) => {
      const r = route.request(), path = new URL(r.url()).pathname;
      if (r.method() !== 'GET') sent.push([r.method(), path, r.postDataJSON()]);
      const [status, body] = await answer(r.method(), path, push);
      await route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    });
    return { page, sent, push };
  }
  const line = (page, id) => page.locator(`[data-message-id="${id}"]`);
  const textOf = async (l) => (await l.locator('p').first().innerText()).replace(/\s+/g, ' ').trim();

  for (const width of [390, 1440]) {
    test(`${width} px: the tap answers the question and saves it, and Take back on the closed card undoes that`, async (t) => {
      const { page, sent } = await open(t, { width, messages: [asked({ offer: OFFER })], answer: async (method, path, push) => {
        const yes = standing(NOW, { taken_back: method === 'DELETE' });
        const closed = record({ status: 'answered', answer: YES, answered_at: iso(NOW) });
        if (method === 'POST') await push('question_updated', { question: closed });
        await push('message_added', { message: asked({ status: 'answered', answer: YES, offer: OFFER, standing: yes }) });
        return [200, method === 'POST' ? { question: closed, resumed: 'turn', standing: yes } : { revoked: 1, always_allowed: [] }];
      } });
      await page.getByRole('button', { name: DONT_ASK }).click();
      const note = page.locator('[data-question-card="closed"] [data-standing-yes]');
      await note.waitFor();
      assert.equal(await textOf(note), 'Every bot in Game Studio won’t ask again before updating Sky Harbor, until Jan 25.');
      assert.equal(await page.locator('[data-standing-offer]').count(), 0);
      const off = await note.evaluate((e) => {
        const icon = e.querySelector('svg').getBoundingClientRect(), p = e.querySelector('p');
        return Math.abs(icon.top + icon.height / 2 - p.getBoundingClientRect().top - parseFloat(getComputedStyle(p).lineHeight) / 2);
      });
      assert.ok(off <= 1.5, `the double check is ${off} px off the middle of its line`);
      await note.getByRole('button', { name: 'Take back: updating Sky Harbor, for every bot in Game Studio' }).click();
      await page.locator('[data-standing-yes="off"]').waitFor();
      assert.equal(await textOf(note), TAKEN);
      assert.equal(await note.getByRole('button').count(), 0);
      assert.equal(await note.locator('p').evaluate((e) => e === document.activeElement), true, 'the keyboard is on the sentence, not lost');
      assert.deepEqual(sent, [['POST', '/api/questions/q1/answer', { choice: 0, always: true }], ['DELETE', '/api/kwants/art/always-allowed', { id: ROW }]]);
    });

    test(`${width} px: a refused "don’t ask again" leaves the card open with its line, and a plain Yes still works`, async (t) => {
      const { page, sent } = await open(t, { width, messages: [asked({ offer: OFFER })], answer: (method, path) =>
        method === 'GET' ? [200, { question: record(), waiting: false }] : sent.length === 1 ? [409, REFUSED] : [200, { question: record({ status: 'answered', answer: YES }), resumed: 'new_turn' }] });
      await page.getByRole('button', { name: DONT_ASK }).click();
      const alert = page.locator('[data-question-card="open"] [role="alert"]');
      await alert.waitFor();
      assert.equal(await alert.innerText(), REFUSED.error);
      await page.getByRole('button', { name: YES, exact: true }).click();
      await page.locator('[data-question-card="closed"]').waitFor();
      assert.deepEqual(sent.map((s) => s[2]), [{ choice: 0, always: true }, { choice: 0 }]);
    });

    test(`${width} px: the line where kwant answered, and Take back on one of two`, async (t) => {
      const { page, sent } = await open(t, { width, messages: [used('u1', 'art', 90), used('u2', 'economy', 5)], answer: async (method, path, push) => {
        for (const [id, who, min] of [['u1', 'art', 90], ['u2', 'economy', 5]]) await push('message_added', { message: used(id, who, min, { taken_back: true }) });
        return [200, { revoked: 1, always_allowed: [] }];
      } });
      // The server wrote "today"; it was yesterday.
      const words = (who) => `${who} went ahead with updating Sky Harbor (${ADDRESS}) without asking, and says the tests passed. You allowed that yesterday.`;
      assert.deepEqual([await textOf(line(page, 'u1')), await textOf(line(page, 'u2'))], [words('Robin'), words('Finn')]);
      await line(page, 'u2').getByRole('button', { name: /^Take back/ }).click();
      await line(page, 'u2').locator('[data-standing-yes="off"]').waitFor();
      assert.equal(await textOf(line(page, 'u2')), `${TAKEN} This update had already gone ahead.`);
      assert.equal(await textOf(line(page, 'u1')), words('Robin'), 'the older line keeps its words');
      assert.equal(await page.locator('[data-standing-take-back]').count(), 0);
      assert.deepEqual(sent, [['DELETE', '/api/kwants/economy/always-allowed', { id: ROW }]]);
    });
  }

  test('a Take back that fails: the line says so and the button stays, on the card and in the chat', async (t) => {
    const closed = asked({ status: 'answered', answer: YES, standing: standing() });
    const { page } = await open(t, { messages: [closed, used('u1', 'economy', 2)], answer: () => [500, { error: 'no' }] });
    for (const id of ['m1', 'u1']) {
      await line(page, id).locator('[data-standing-take-back]').click();
      await line(page, id).getByRole('alert').waitFor();
      assert.equal(await line(page, id).getByRole('alert').innerText(), FAILED);
      assert.equal(await line(page, id).locator('[data-standing-take-back]').isEnabled(), true);
    }
  });

  test('a line whose 30 days are over keeps its words and has no Take back', async (t) => {
    const { page } = await open(t, { messages: [used('u1', 'economy', 2, { until: iso(NOW - HOUR), since: iso(NOW - HOUR - 30 * DAY) })] });
    assert.match(await textOf(line(page, 'u1')), /You allowed that on Nov 26\.$/);
    assert.equal(await page.locator('[data-standing-take-back]').count(), 0);
  });

  test('the keyboard: the arrow keys stay among the bot’s choices, Tab reaches kwant’s', async (t) => {
    const { page } = await open(t, { messages: [asked({ offer: OFFER })] });
    const focused = () => page.evaluate(() => document.activeElement.textContent);
    await page.getByRole('button', { name: YES, exact: true }).focus();
    await page.keyboard.press('ArrowDown');
    assert.equal(await focused(), NO);
    await page.keyboard.press('ArrowDown');
    assert.equal(await focused(), YES);
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    assert.equal(await focused(), DONT_ASK);
  });

  test('320, 390 and 1440 px: nothing is cut, also with the longest name, and every button is tall enough', async (t) => {
    const name = 'Sky Harbor: The Northernmost Storm Season'.slice(0, 40), address = `skyharbor.example/${'northernmost'.repeat(8)}`;
    const long = { name, address, covers: 'The Extraordinarily Long Game Studio' };
    const messages = [asked({ offer: { ...OFFER, ...long } }), said('m2', 'art', 'Again.', 3, card({ question_id: 'q2', status: 'answered', answer: YES, standing: standing(NOW, long) })), used('u1', 'economy', 2, long)];
    messages[2].text = messages[2].text.replace('Sky Harbor', name).replace(ADDRESS, address);
    await Promise.all([320, 390, 1440].map(async (width) => {
      const { page } = await open(t, { width, messages });
      const seen = await page.evaluate(() => ({
        sideways: document.documentElement.scrollWidth > innerWidth,
        cut: [...document.querySelectorAll('[data-standing-offer], [data-standing-offer] *, [data-standing-yes], [data-standing-yes] *')].filter((e) => {
          const b = e.getBoundingClientRect(), room = (e.closest('[data-question-card] > div') ?? document.querySelector('[data-standing-yes-line]')).getBoundingClientRect();
          return !e.closest('svg') && (b.right > room.right + 0.5 || b.right > innerWidth || e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline');
        }).map((e) => e.outerHTML.slice(0, 90)),
        offer: document.querySelector('[data-standing-offer] button').getBoundingClientRect().height,
        full: document.querySelector('[data-standing-offer] button').getBoundingClientRect().width === document.querySelector('[data-standing-offer]').getBoundingClientRect().width,
        back: [...document.querySelectorAll('[data-standing-take-back]')].map((b) => b.getBoundingClientRect().height),
      }));
      const phone = width < 640;
      assert.deepEqual([seen.sideways, seen.cut, seen.back.length], [false, [], 2], `${width} px`);
      assert.ok(seen.offer >= (phone ? 48 : 44) && seen.back.every((h) => h >= (phone ? 44 : 24)), `${width} px: ${JSON.stringify(seen)}`);
      if (phone) assert.equal(seen.full, true, `${width} px: the choice is as wide as the card`);
    }));
  });
});
