// The quiet line that leads to what a bot waits for in another chat names that item, in the sidebar row's own words. It
// is one row on a wide screen and up to two on a phone: the item's text is cut with "…", and Open and "1 more" never are.
// Whether text fits is a question of widths, so most of this runs the real app in a real browser.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const m = await loadBundled(`export { needsYouRows, attentionRows, waitsText, needsElsewhere, elsewhereWords } from './src/chatsTab';`);

const at = (min) => new Date(NOW - min * 60_000).toISOString();
const inChat = (id) => ({ thread_id: null, channel_id: null, direct_kwant_id: id });
const THREAD = { thread_id: 't1', channel_id: null, direct_kwant_id: null };
const TEAM = { thread_id: null, channel_id: 'studio', direct_kwant_id: null };
const NAMES = { art: 'GameArt', economy: 'GameEconomy' };
const item = (kind, id, kwant_id, min, link, over = {}) => ({ kind, id, kwant_id, kwant_name: NAMES[kwant_id], title: '', summary: '', status: 'open', timestamp: at(min), link, ...over });
const stop = (link, min = 600) => item('stopped', 'stop', 'art', min, link, { title: 'GameArt’s reply was cut off', message_id: 'art2' });
const check = (title = 'Check whether the newsletter went out') => item('stopped', 'check', 'art', 5, THREAD, { title, message_id: 'm-check', check_question: true });

// ── The words, for each kind of row ──
const row = ({ waiting = [], failed = [], reviews = [], steps = {}, h4 = {} }) =>
  m.attentionRows({ kwants: [{ id: 'art', name: 'GameArt' }], needs: m.needsYouRows(waiting, steps, new Set(['art'])), failed, reviews, h4, now: NOW })[0];
const review = (group, title) => ({ ...item('review', 'rev', 'art', 5, THREAD, { title }), group });
const failure = (title, over) => item('delegation', 'fail', 'art', 5, THREAD, { title, status: 'failed', ...over });
const live = { h4: { art: { status: 'stuck', since: at(1), waits_on: { label: 'Claude' } } } };

for (const [kind, input, words] of [
  ['a question', { waiting: [item('question', 'q', 'art', 5, THREAD)] }, 'Asked you a question'],
  ['something to check first', { waiting: [check()] }, 'Check whether the newsletter went out'],
  ['an approval', { waiting: [item('approval', 'a', 'art', 5, THREAD, { tool_name: 'create_pull_request' })] }, 'Wants to open a pull request'],
  ['a stop', { waiting: [stop(THREAD)] }, 'GameArt’s reply was cut off'],
  ['a browser step', { steps: { art: 1 } }, 'Needs you in the browser'],
  ['a failed run', { failed: [failure('Render the stems')] }, 'Failed: Render the stems'],
  ['a review that waits for you', { reviews: [review('waiting_on_you', 'June totals')] }, 'Needs you: June totals'],
  ['a result to review', { reviews: [review('to_review', 'June totals')] }, 'To review: June totals'],
]) {
  test(`${kind}: the line has the row’s own text`, () => {
    const r = row(input);
    assert.equal(r.line, words);
    assert.equal(m.waitsText(r), words);
  });
}

test('guard: a row whose text names nothing keeps the usual words', () => {
  assert.equal(m.waitsText(row({ failed: [failure('')] })), 'GameArt got stuck');
  assert.equal(m.waitsText(row({ reviews: [review('waiting_on_you', '')] })), 'GameArt’s work waits for your review');
  assert.equal(m.waitsText(row({ reviews: [review('to_review', '')] })), 'A result is ready to review');
  assert.equal(m.waitsText({ ...row({ waiting: [check()] }), line: undefined }), 'GameArt needs you in its thread');
});

test('guard: a live “Stuck” that isn’t about the older failure Open leads to keeps the usual words', () => {
  const r = row({ failed: [failure('Render the stems')], ...live });
  assert.equal(r.line, 'Stuck: Claude stopped answering');
  assert.equal(r.item.id, 'fail');
  assert.equal(m.waitsText(r), 'GameArt got stuck');
});

// ── A team chat's words: who, the row's text, and Open's name ──
const CUT_OFF = "Ben's reply was cut off when kwant restarted. Retry in the chat sends your message again.";
const team = (title, name = 'Ben') => {
  const r = m.attentionRows({ kwants: [{ id: 'art', name }], needs: m.needsYouRows([item('stopped', 'stop', 'art', 5, THREAD, { title, message_id: 'm1' })], {}, new Set(['art'])), failed: [], reviews: [], h4: {}, now: NOW });
  assert.equal(r[0].line, title);
  return m.elsewhereWords(m.needsElsewhere(r, []));
};

test('a team chat: a text that starts with the bot’s name doesn’t get the name again, and Open’s name has the whole text', () => {
  for (const title of [CUT_OFF.slice(0, -1), 'Ben’s reply was cut off', 'Ben needs you to sign in', 'Ben']) {
    assert.deepEqual(team(title), { text: title, more: 0, openLabel: `Open: ${title}` });
  }
});

test('a team chat: “Benedict…” is not Ben, so the name stays', () => {
  for (const title of ["Benedict's invoice went out twice", 'ben needs you to sign in', 'Ask Ben']) {
    assert.deepEqual(team(title), { who: 'Ben', text: title, more: 0, openLabel: `Open: Ben · ${title}` });
  }
});

test('a team chat: one full stop comes off the end of the text; “…”, “?”, “!”, “..” and “...” stay', () => {
  assert.equal(team(CUT_OFF).text, CUT_OFF.slice(0, -1));
  for (const end of ['…', '?', '!', '..', '...']) assert.equal(team(`Check the list${end}`).text, `Check the list${end}`);
});

// ── The line in the real app ──
const LONG = 'Check whether the December newsletter went out to the full list, then tell GameArt which of the three versions people got';
const WORD = `Check ${'newsletter'.repeat(24)}`;
const PR = item('approval', 'pr', 'art', 5, THREAD, { tool_name: 'create_pull_request' });
const away = (waiting) => ({ '/api/away': { since: at(900), last_seen: at(900), now: at(0), stuck_after_minutes: 30, waiting, finished: [], failed: [], unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } } });
const app = (...waiting) => server({ turns: [], more: away(waiting) });
const renamed = (name, api) => ({ ...api, '/api/kwants': api['/api/kwants'].map((k) => (k.id === 'art' ? { ...k, name } : k)) });
const eco = item('question', 'eco', 'economy', 2, inChat('economy'));
const CHATS = {
  bot: { chat: 'art', api: app(check(), stop(inChat('art'))) },
  long: { chat: 'art', api: app(check(LONG), stop(inChat('art'))) },
  word: { chat: 'art', api: app(check(WORD), stop(inChat('art'))) },
  here: { chat: 'art', api: app({ ...check(), link: inChat('art') }, stop(THREAD)) },
  // GameArt has an older question in the team chat, and its row is about an approval in a thread. GameEconomy waits too.
  team: { api: app(item('question', 'old', 'art', 60, TEAM), PR, item('question', 'eco', 'economy', 20, inChat('economy'))) },
  teamOne: { api: app(PR) },
  teamLong: { api: app(check(LONG), eco) },
  teamLongName: { api: renamed('Neighbourhood Bakery Website Relaunch Artist', app(check(LONG), eco)) },
  teamOwnName: { api: renamed('Ben', app(item('stopped', 'stop', 'art', 5, THREAD, { title: CUT_OFF, message_id: 'm1' }), eco)) },
  teamHere: { api: app({ ...check(), link: TEAM }, item('question', 'old', 'art', 60, THREAD)) },
};
const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    const built = await buildApp();
    const waiting = Object.entries(CHATS);
    await Promise.all([1, 2, 3].map(async () => {
      for (let next; (next = waiting.shift()); ) pages[next[0]] = await openApp(browser, built, { width: 1440, ...next[1] });
    }));
  });
  after(async () => {
    await browser?.close();
    for (const [chat, page] of Object.entries(pages)) assert.deepEqual(page.errors, [], `errors on the ${chat} page`);
  });

  /** The line in one of CHATS at a window width, once it has stood still for six frames. */
  async function line(chat, width) {
    const page = pages[chat];
    await page.setViewportSize({ width, height: 800 });
    await page.locator('[data-needs-elsewhere]').waitFor({ timeout: 10_000 });
    return page.evaluate(async () => {
      const read = () => {
        const box = (e) => e.getBoundingClientRect(), root = document.querySelector('[data-needs-elsewhere]');
        const p = root.querySelector('[data-elsewhere-line]'), open = root.querySelector('[data-elsewhere-open]');
        const rowHeight = parseFloat(getComputedStyle(p).lineHeight);
        const part = (name) => { const e = root.querySelector(`[data-elsewhere-${name}]`); return e && { text: e.textContent, cut: e.scrollWidth > e.clientWidth || e.scrollHeight > e.clientHeight + 1, width: Math.round(box(e).width), row: Math.round((box(e).top - box(p).top) / rowHeight), inside: box(e).right <= box(p).right + 1 }; };
        return { words: p.textContent, title: p.title, rows: Math.round(box(p).height / rowHeight), height: Math.round(box(root).height), who: part('who'), text: part('text'), more: part('more'),
          open: { name: open.getAttribute('aria-label'), height: Math.round(box(open).height), whole: open.scrollWidth <= open.clientWidth && box(open).right <= box(root).right && box(p).right <= box(open).left },
          sideways: document.documentElement.scrollWidth > innerWidth || root.scrollWidth > root.clientWidth };
      };
      let last = '', same = 0;
      for (const until = performance.now() + 10_000; performance.now() < until; ) {
        await new Promise((r) => requestAnimationFrame(r));
        const now = read(), key = JSON.stringify(now);
        same = key === last ? same + 1 : 0;
        last = key;
        if (same >= 6) return now;
      }
      throw new Error(`the line never stood still: ${last}`);
    });
  }
  const fits = (l, width, rows) => {
    assert.deepEqual([l.rows, l.height], [rows, width < 768 ? 58 : 42], 'rows of text, and the height of the whole line');
    assert.deepEqual([l.open.whole, l.open.height, l.sideways], [true, width < 768 ? 44 : 28, false], 'Open is whole, and nothing scrolls sideways');
  };

  test('a question in a thread: the line has the row’s text, and Open’s name too', async () => {
    const l = await line('bot', 1440);
    assert.equal(l.words, 'Check whether the newsletter went out');
    assert.equal(l.open.name, 'Open: Check whether the newsletter went out');
    fits(l, 1440, 1);
  });

  for (const width of [320, 390, 1440]) {
    const phone = width < 768;

    test(`very long text at ${width}: ${phone ? 'two rows' : 'one row'}, cut with “…”, all of it in the tooltip and in Open’s name`, async () => {
      for (const [chat, text] of [['long', LONG], ['word', WORD]]) {
        const l = await line(chat, width);
        fits(l, width, phone ? 2 : 1);
        assert.equal(l.words, text);
        assert.equal(l.title, text);
        assert.equal(l.open.name, `Open: ${text}`);
        assert.equal(l.text?.inside, true);
        if (phone || chat === 'word') assert.equal(l.text?.cut, true, `${chat} is cut`);
      }
    });

    test(`a team chat at ${width}: ${phone ? 'the name and “+1 more”, then the item’s text below' : 'the name and “1 more” stay, the item’s text is cut'}`, async () => {
      const l = await line('teamLong', width);
      fits(l, width, phone ? 2 : 1);
      assert.deepEqual([l.who?.text, l.who?.cut, l.text?.text, l.text?.cut], ['GameArt', false, LONG, true]);
      assert.deepEqual([l.more?.text, l.more?.cut, l.more?.inside], [phone ? ' +1 more' : ', and 1 more elsewhere', false, true]);
      assert.deepEqual([l.who?.row, l.more?.row, l.text?.row], phone ? [0, 0, 1] : [0, 0, 0]);
      assert.equal(l.words.includes(' · '), !phone, 'a phone has no dot: the row break does that job');
      assert.equal(l.title, `GameArt · ${LONG}, and 1 more elsewhere`);
      assert.equal(l.open.name, `Open: GameArt · ${LONG}`);
      // A very long name gives way too: to the count on a phone, to the item's text on a wider screen.
      const long = await line('teamLongName', width);
      fits(long, width, phone ? 2 : 1);
      assert.deepEqual([long.more?.cut, long.more?.inside], [false, true]);
      if (phone) assert.deepEqual([long.who?.cut, long.who?.row, long.more?.row, long.text?.row], [true, 0, 0, 1]);
      else assert.ok(long.who?.width >= 60 && long.text?.width >= 24, `name ${long.who?.width} px, text ${long.text?.width} px`);
    });

    test(`a team chat at ${width}: a text that starts with the bot’s name has no second name, ${phone ? 'and “+1 more” is below it' : 'and no full stop before the count'}`, async () => {
      const l = await line('teamOwnName', width);
      fits(l, width, phone ? 2 : 1);
      assert.deepEqual([l.who, l.text?.text], [null, CUT_OFF.slice(0, -1)]);
      assert.deepEqual([l.more?.text, l.more?.cut, l.more?.inside, l.text?.row, l.more?.row], [phone ? '+1 more' : ', and 1 more elsewhere', false, true, 0, phone ? 1 : 0]);
      assert.equal(l.title, `${CUT_OFF.slice(0, -1)}, and 1 more elsewhere`);
      assert.equal(l.open.name, `Open: ${CUT_OFF.slice(0, -1)}`);
    });
  }

  test('a team chat on a phone, nobody else waits: the name, then the item’s text below', async () => {
    const l = await line('teamOne', 390);
    fits(l, 390, 2);
    assert.deepEqual([l.who?.text, l.who?.row, l.text?.text, l.text?.row, l.text?.cut, l.more], ['GameArt', 0, 'Wants to open a pull request', 1, false, null]);
  });

  test('a team chat: a member with an older question here and an approval elsewhere gets the line, and the others are counted', async () => {
    const l = await line('team', 1440);
    assert.equal(l.words, 'GameArt · Wants to open a pull request, and 1 more elsewhere');
    assert.equal(l.open.name, 'Open: GameArt · Wants to open a pull request');
  });

  test('guard: the row’s own item is in this chat’s strip: no line, in a bot’s chat and in a team chat', async () => {
    for (const chat of ['here', 'teamHere']) {
      await pages[chat].locator('[data-needs-you-strip]').waitFor();
      assert.equal(await pages[chat].locator('[data-needs-elsewhere]').count(), 0, chat);
    }
  });
});
