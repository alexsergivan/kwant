// open-line-stays-without-the-strip: the quiet line that leads to the other place a bot waits sits under the "needs you"
// card. When that card stepped aside, because the chat already shows the same ask, the line went with it.
import assert from 'node:assert/strict';
import { after, before, describe, test } from 'node:test';
import { chromium } from 'playwright-core';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const at = (sec) => new Date(NOW - sec * 1000).toISOString();
const place = (chat) => (chat === 'studio' ? { channel_id: 'studio', direct_kwant_id: null } : { channel_id: null, direct_kwant_id: chat });
const msg = (chat, id, who, text, sec, meta = null) =>
  ({ id, thread_id: null, ...place(chat), sender_role: who === 'user' ? 'user' : 'kwant', sender_id: who, text, created_at: at(sec), meta: meta && JSON.stringify(meta) });
const item = (kind, id, kwant_id, title, sec, link, over = {}) =>
  ({ kind, id, kwant_id, kwant_name: { art: 'GameArt', lead: 'GameLead' }[kwant_id], title, summary: title, status: 'open', timestamp: at(sec), link: { thread_id: null, channel_id: null, direct_kwant_id: null, ...link }, retry: null, ...over });
const approval = (id, kwant_id, command, sec, link) => item('approval', id, kwant_id, 'Use Bash', sec, link, { tool_name: 'Bash', details: { source: 'claude_builtin', tool: 'Bash', kwant_name: kwant_id === 'art' ? 'GameArt' : 'GameLead', arguments: { command } } });
const thread = { id: 't1', kwant_id: 'art', title: 'Shop sign', kind: 'chat', team_id: null, created_by: 'user', archived: false, created_at: at(9000), updated_at: at(1200), delegation: null, active: [] };

const chatter = (chat) => Array.from({ length: 24 }, (_, i) => msg(chat, `old${i}`, i % 2 ? 'art' : 'user', `Note ${i + 1} about the coin shop, the map and the prices we picked for it.`, 9000 - i * 60));
const world = (chat, waiting, messages = [], more = {}) => server({ turns: [], more: {
  '/api/threads': [thread], '/api/threads/t1': thread, '/api/kwants/art/threads': [thread], '/api/threads/t1/messages': [],
  [`/api/channels/${chat}/messages`]: [...chatter(chat), msg(chat, 'ask', 'user', 'Please draw the shop sign.', 90), ...messages],
  '/api/away': { since: at(54000), last_seen: at(54000), now: at(0), stuck_after_minutes: 30, waiting, finished: [], failed: [], unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } },
  ...more,
} });

// Each case: the ask this chat already shows, and the older one that waits in the thread "Shop sign".
const HERE = approval('a1', 'art', 'ls art/signs', 60, { direct_kwant_id: 'art' });
const IN_THREAD = approval('a2', 'art', 'rm art/old-sign.png', 1200, { thread_id: 't1' });
const QUESTION = item('question', 'q1', 'art', 'Which font should the sign use?', 1200, { thread_id: 't1' }, { question: 'Which font should the sign use?', message_id: 'tq' });
const GAVE_UP = msg('art', 'gone', 'art', 'GameArt didn’t reply: the key for Work doesn’t work any more.', 60,
  { kind: 'turn_failed', kwant_name: 'GameArt', gave_up: true, account: { profile_id: 'p1', name: 'Work', fix: 'update_key' } });
const NO_KEY = item('stopped', 's1', 'art', 'GameArt didn’t reply: the key for Work doesn’t work any more.', 60, { direct_kwant_id: 'art' }, { message_id: 'gone' });
const HELD = item('stopped', 's2', 'art', 'Blocked: the push of feat/letter is held by pre-push card pp_1', 60, { direct_kwant_id: 'art' });
const secs = (sec) => Math.floor(NOW / 1000) - sec;
const pushCard = { '/api/spaces/spc_default/dev_mode': { on: true, status: 'ready', repos: [], sources: [] }, '/api/spaces/spc_default/dev/prepush': { cards: [{
  id: 'pp_1', space_id: 'spc_default', kwant_id: 'art', branch: 'feat/letter', head_sha: 'abc1234', status: 'blocked', needs_you: true, checks: [], updated_at: secs(60), created_at: secs(80),
  blockers: [{ source: 'review', severity: 'high', file: 'src/letter.ts', line: 4, title: 'The letter opens twice' }] }] } };

const CASES = {
  'an approval here, an older one in a thread': { card: '[data-approval-card]', mine: [HERE], away: IN_THREAD },
  'a reply that gave up here, a question in a thread': { card: '[data-message-id="gone"]', mine: [NO_KEY], messages: [GAVE_UP], away: QUESTION },
  'a held push here, a question in a thread': { card: '#prepush-pp_1', mine: [HELD], more: pushCard, away: QUESTION },
};
const app = ({ mine, messages, more, away }, elsewhere = true) => world('art', elsewhere ? [away, ...mine] : mine, messages, more);
const [APPROVAL] = Object.values(CASES);
const SIZES = [['a phone', { width: 390 }], ['a wide window', { width: 1440, height: 900 }]];

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip, concurrency: 3 }, () => {
  let browser, built;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium here');
    [built, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(() => browser?.close());

  /** What stands above the box once the chat has stood still. */
  const look = (page) => page.evaluate(async () => {
    const shown = (e) => !!e?.checkVisibility() && e.getBoundingClientRect().height > 0;
    const read = () => {
      const slot = document.querySelector('[data-needs-you-slot]'), line = document.querySelector('[data-needs-elsewhere]');
      const strip = document.querySelector('[data-needs-you-strip]'), box = document.querySelector('textarea').getBoundingClientRect();
      return {
        slot: slot.dataset.needsYouSlot, strip: shown(strip), line: shown(line) ? line.querySelector('[data-elsewhere-line]').textContent : null,
        // What the slot's own children take up, whatever way they are hidden.
        height: Math.round([...slot.children].reduce((sum, e) => sum + (e.checkVisibility() && !e.matches('.sr-only') ? e.getBoundingClientRect().height : 0), 0)),
        wrap: Math.round(slot.parentElement.getBoundingClientRect().height),
        top: shown(line) ? Math.round(line.getBoundingClientRect().top) : null, box: Math.round(box.top),
        said: document.querySelector('[data-needs-you-live]').textContent, sideways: document.documentElement.scrollWidth > innerWidth,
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
  const open = async (t, options) => {
    const page = await openApp(browser, built, { chat: 'art', ...options });
    t.after(() => page.context().close());
    await page.locator('[data-needs-you-strip]').waitFor({ state: 'attached' });
    return page;
  };
  /** Up to read, or back down until the strip steps aside, in small steps as a finger or a trackpad scrolls. */
  const scroll = async (page, way) => {
    const log = await page.locator('.kw-chat-log').boundingBox();
    await page.mouse.move(log.x + log.width / 2, log.y + 150);
    let seen;
    for (let round = 0; round < 3; round++) {
      for (let i = 0; i < 30; i++) {
        await page.mouse.wheel(0, way === 'up' ? -40 : 80);
        const slot = await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(document.querySelector('[data-needs-you-slot]').dataset.needsYouSlot)))));
        if (way === 'down' && slot === 'aside') break;
      }
      seen = await look(page);
      if (seen.slot === (way === 'up' ? 'shown' : 'aside')) break;
    }
    return seen;
  };
  const focused = (page) => page.evaluate(() => {
    const a = document.activeElement;
    return a.matches('[data-elsewhere-open]') ? 'the line' : a.tagName === 'TEXTAREA' ? 'the box' : a.closest('[data-needs-you-strip]') ? 'the strip' : a.tagName;
  });

  for (const [size, dims] of SIZES) {
    for (const [name, c] of Object.entries(CASES)) {
      test(`${size}: ${name}: the strip steps aside and the line stays`, async (t) => {
        const page = await open(t, { ...dims, api: app(c) });
        const seen = await look(page);
        assert.deepEqual([seen.slot, seen.strip, seen.sideways], ['aside', false, false]);
        assert.ok(await page.locator(c.card).first().isVisible(), 'the chat shows the same ask');
        assert.ok(seen.line, 'the line to the other place is there, whatever its words');
        assert.deepEqual(page.errors, []);
      });

      test(`guard: ${size}: ${name}: with nothing elsewhere the strip leaves nothing behind`, async (t) => {
        const page = await open(t, { ...dims, api: app(c, false) });
        const seen = await look(page);
        assert.deepEqual([seen.slot, seen.strip, seen.line, seen.height], ['aside', false, null, 0]);
      });
    }

    test(`${size}: the line stands still while the strip above it comes and goes`, async (t) => {
      const page = await open(t, { ...dims, api: app(APPROVAL) });
      const start = await look(page);
      await page.evaluate(() => {
        const w = (window.__line = { node: document.querySelector('[data-needs-elsewhere]'), tops: new Set(), flips: 0, gone: 0 });
        let slot;
        const after = new MessageChannel();
        after.port1.onmessage = () => {
          const line = document.querySelector('[data-needs-elsewhere]'), now = document.querySelector('[data-needs-you-slot]').dataset.needsYouSlot;
          if (line !== w.node || !line.checkVisibility()) w.gone++;
          else w.tops.add(Math.round(line.getBoundingClientRect().top));
          if (slot && now !== slot) w.flips++;
          slot = now;
          requestAnimationFrame(() => after.port2.postMessage(0));
        };
        after.port2.postMessage(0);
      });
      const up = await scroll(page, 'up');
      const back = await scroll(page, 'down');
      const seen = await page.evaluate(() => ({ tops: [...window.__line.tops], flips: window.__line.flips, gone: window.__line.gone }));
      assert.deepEqual([up.slot, up.strip, back.slot, back.strip], ['shown', true, 'aside', false]);
      assert.deepEqual([seen.tops, seen.gone], [[start.top], 0]);
      assert.ok(seen.flips >= 2, `the strip came and went ${seen.flips} times`);
    });
  }

  test('focus on the line’s Open stays there when the strip steps aside', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app(APPROVAL) });
    await look(page);
    assert.equal((await scroll(page, 'up')).slot, 'shown');
    await page.locator('[data-elsewhere-open]').focus();
    assert.equal((await scroll(page, 'down')).slot, 'aside');
    assert.equal(await focused(page), 'the line');
  });

  test('guard: focus on the strip’s own button goes to the box when the strip steps aside', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app(APPROVAL) });
    await look(page);
    assert.equal((await scroll(page, 'up')).slot, 'shown');
    await page.locator('[data-needs-you-strip] button').first().focus();
    assert.equal(await focused(page), 'the strip');
    assert.equal((await scroll(page, 'down')).slot, 'aside');
    assert.equal(await focused(page), 'the box');
  });

  test('a screen reader can reach the line, and nothing says it again as the strip goes', async (t) => {
    const page = await open(t, { width: 1440, height: 900, api: app(APPROVAL) });
    const start = await look(page);
    await page.evaluate(() => {
      window.__said = 0;
      new MutationObserver((all) => (window.__said += all.length)).observe(document.querySelector('[data-needs-you-slot]'), { childList: true, characterData: true, subtree: true });
    });
    await scroll(page, 'up');
    const back = await scroll(page, 'down');
    assert.equal(back.said, start.said);
    assert.deepEqual(await page.evaluate(() => {
      const line = document.querySelector('[data-needs-elsewhere]');
      return { changes: window.__said, live: !!line.closest('[aria-live], [role="status"], [role="alert"], [role="log"]'), hidden: !!line.closest('[aria-hidden="true"], [hidden]') };
    }), { changes: 0, live: false, hidden: false });
    assert.equal(await page.locator('[data-needs-elsewhere]').getByRole('button', { name: /^Open\b.*\S/ }).count(), 1);
  });

  // strip-holds-still-near-the-end, part 2: a line in a row of its own takes room, and where there is hardly any the
  // card's buttons come first.
  /** Which of the ask's own buttons can be pressed: nothing covers them, at their top or at their bottom. */
  const pressable = (page, name) => page.locator('[data-approval-card]').getByRole('button', { name, exact: true }).evaluate((b) => {
    const r = b.getBoundingClientRect();
    return [r.top + 2, r.bottom - 2].every((y) => b.contains(document.elementFromPoint(r.left + r.width / 2, y)));
  });
  /** What the ask is about can be read: nothing covers it, and it isn't scrolled under the header. "Show details" reaches over the
   *  box's lower edge with the clear part of its 44 px: that hides nothing (its words have a test of their own). */
  const readable = (page, words) => page.locator('.kw-chat-log').getByText(words, { exact: true }).last().evaluate((e) => {
    const r = e.getBoundingClientRect();
    return [r.top + 2, r.bottom - 2].every((y) => { const at = document.elementFromPoint(r.left + 20, y); return e.contains(at) || !!at?.matches('[data-approval-details-toggle]'); });
  });
  /** A phone with a touch screen, its box tapped: the keyboard takes the lower part of the screen. */
  const typing = async (t, width, height, api = app(APPROVAL), theme = 'dark') => {
    const page = await openApp({ newContext: (o) => browser.newContext({ ...o, hasTouch: true, isMobile: true }) }, built, { chat: 'art', width, height: 667, api, theme });
    t.after(() => page.context().close());
    await page.locator('[data-needs-you-strip]').waitFor({ state: 'attached' });
    await look(page);
    await page.locator('textarea').tap();
    await page.setViewportSize({ width, height });
    await page.locator('[data-keyboard-mode="on"]').waitFor({ state: 'attached' });
    return page;
  };

  for (const [width, height, button] of [[375, 400, 'Allow once'], [360, 400, 'Allow once'], [360, 370, 'Allow once']])
    test(`${width}x${height}, the phone’s keyboard is open: the line leaves its room to the card, and is back when it closes`, async (t) => {
      const page = await typing(t, width, height);
      const seen = await look(page);
      assert.deepEqual([seen.slot, seen.strip, seen.line, seen.height], ['aside', false, null, 0]);
      assert.ok(await pressable(page, button), `${button} can be pressed`);
      await page.locator('textarea').evaluate((e) => e.blur());
      await page.setViewportSize({ width, height: 667 });
      const after = await look(page);
      assert.equal(after.slot, 'aside');
      assert.ok(after.line, 'the line is back');
    });

  // The press takes the focus from the box, which closes the keyboard; the line must not come back under the finger.
  for (const [how, press] of [
    ['a tap', (page, deny) => deny.tap()],
    ['a slow press', async (page, deny) => { const b = await deny.boundingBox(); await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2); await page.mouse.down(); await look(page); await page.mouse.up(); }],
  ])
    test(`guard: ${how} on Deny with the keyboard open lands, though the keyboard closes and the line comes back`, async (t) => {
      const page = await typing(t, 375, 400);
      await look(page);
      assert.ok(await pressable(page, 'Deny'), 'Deny can be pressed');
      await page.evaluate(() => {
        window.__tapped = [];
        document.addEventListener('click', (e) => window.__tapped.push(e.target.closest('button')?.textContent.trim() ?? e.target.tagName), true);
      });
      await press(page, page.locator('[data-approval-card]').getByRole('button', { name: 'Deny', exact: true }));
      await page.locator('[data-keyboard-mode="on"]').waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => window.__tapped), ['Deny']);
    });

  for (const c of ['an approval here, an older one in a thread', 'a held push here, a question in a thread'])
    test(`568x320, a very low window: ${c}: the line goes with the strip`, async (t) => {
      const page = await open(t, { width: 568, height: 320, api: app(CASES[c]) });
      const seen = await look(page);
      assert.deepEqual([seen.slot, seen.strip, seen.line, seen.height], ['aside', false, null, 0]);
    });

  // A phone on its side: with the line there, "Allow once" could be seen but not what it would allow.
  for (const [width, height] of [[667, 345], [667, 375], [740, 360], [1440, 399]])
    test(`${width}x${height}, a low window: the line goes with the strip, and the buttons and the command are in view`, async (t) => {
      const page = await open(t, { width, height, api: app(APPROVAL) });
      const seen = await look(page);
      assert.deepEqual([seen.slot, seen.strip, seen.line, seen.height], ['aside', false, null, 0]);
      for (const button of ['Allow once', 'Deny']) assert.ok(await pressable(page, button), `${button} can be pressed`);
      assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
    });

  for (const [width, height] of [[667, 400], [740, 410], [1440, 400]])
    test(`${width}x${height}, a window with room for both: the line stays, and the buttons and the command are in view`, async (t) => {
      const page = await open(t, { width, height, api: app(APPROVAL) });
      const seen = await look(page);
      assert.deepEqual([seen.slot, seen.strip], ['aside', false]);
      assert.ok(seen.line);
      for (const button of ['Allow once', 'Deny']) assert.ok(await pressable(page, button), `${button} can be pressed`);
      assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
    });

  // always-this-session-says-what-it-is: what "Always allow" covers takes room in the card too.
  for (const width of [667, 1440])
    test(`${width} px wide: what "Always allow" covers is there from 460 px of height, and below that for a screen reader only`, async (t) => {
      const page = await open(t, { width, height: 460, api: app(APPROVAL) });
      const says = page.locator('[data-approval-card] [data-approval-always-line]');
      for (const [height, drawn] of [[460, true], [459, false]]) {
        await page.setViewportSize({ width, height });
        await look(page);
        assert.equal((await says.boundingBox()).height > 10, drawn, `${height} px high`);
        assert.match(await page.locator('[data-approval-card]').ariaSnapshot(), /won’t ask again before running any command/);
        for (const button of ['Allow once', 'Deny']) assert.ok(await pressable(page, button), `${button} can be pressed`);
        assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
      }
    });

  // a-short-line-in-low-wide-windows: with room beside, one row says it to the eye, and the command is still in view.
  const GRANT = { grant: { kind: 'program', target: 'git push', label: 'running `git push`' } };
  /** The server sends the bot's folder with a command, so a real card has "Show details" under it. Each kind of card is here once without it too. */
  const FOLDER = { cwd: '/home/sam/kwnt/spaces/home/bots/gameart' };
  const withFolder = (details) => ('cwd' in details ? ' with its folder' : '');
  const ask = (details) => app({ ...APPROVAL, mine: [{ ...HERE, details: { ...HERE.details, ...details } }] });
  const KINDS = {
    'in this chat': [{}, 'in this chat', /won’t ask again before running any command/],
    'for a bot': [GRANT, 'running git push', /GameArt won’t ask again before running git push/],
    'for a team': [{ ...GRANT, grant_team: { id: 'studio', name: 'Roblox Studio' } }, 'running git push', /every bot in Roblox Studio won’t ask again before running git push/],
  };
  /** What the card says about "Always allow" to the eye, each with its number of rows, and all it says to a screen reader. */
  const always = async (page) => {
    const drawn = await page.locator('[data-approval-card] :is([data-approval-always-line], [data-approval-always-short])').evaluateAll((all) =>
      all.filter((e) => e.checkVisibility() && e.getBoundingClientRect().height > 10).map((e) => [e.textContent, Math.floor(e.getBoundingClientRect().height / 16)]));
    // The snapshot gives a command in mono a line of its own: as one text, as it is heard.
    return { drawn, read: (await page.locator('[data-approval-card]').ariaSnapshot()).replace(/\"?\s*\n\s*- (?:code|text): \"?/g, ' ') };
  };
  for (const [kind, [details, what, long]] of Object.entries(KINDS)) {
    for (const [width, height] of [[667, 345], [740, 360], [1280, 440]])
      test(`${width}x${height}, "Always allow" ${kind}: one row says how long, and the buttons and the command are in view`, async (t) => {
        // A phone's buttons are 44 px high: 8 px less for the command
        const page = await open(t, { width, height, touch: width < 1000, api: ask(details) });
        await look(page);
        const { drawn, read } = await always(page);
        assert.deepEqual(drawn, [[`Always allow: ${what}, until you take it back.`, 1]]);
        assert.match(read, long);
        assert.equal(read.split('Always allow: ').length, 2, 'a screen reader hears the long line only');
        for (const button of ['Allow once', 'Deny', /^Always allow /]) assert.ok(await pressable(page, button), `${button} can be pressed`);
        assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
      });

    test(`639x440, "Always allow" ${kind}: no line, a screen reader has it`, async (t) => {
      const page = await open(t, { width: 639, height: 440, api: ask(details) });
      await look(page);
      const { drawn, read } = await always(page);
      assert.deepEqual(drawn, []);
      assert.match(read, long);
    });

    test(`guard: 667x460, "Always allow" ${kind}: the long line and only that`, async (t) => {
      const page = await open(t, { width: 667, height: 460, api: ask(details) });
      await look(page);
      const { drawn } = await always(page);
      assert.equal(drawn.length, 1);
      assert.match(drawn[0][0], long);
    });
  }

  // The Inbox's column makes the card 281 px wide on a laptop, narrower than any chat (Rigel's M1: "Always allow: in thi…").
  for (const width of [1024, 1280])
    for (const [kind, details, selector, says] of [
      ['in this chat', {}, 'short', /^Always allow: in this chat, until you take it back\.$/],
      ['for a bot', GRANT, 'line', /GameArt won’t ask again before running git push/],
    ])
      test(`${width}x440, the Inbox, "Always allow" ${kind}: its line is whole in the narrow card`, async (t) => {
        const page = await open(t, { width, height: 440, api: ask(details) });
        await page.locator('[data-needs-you-row]').click();
        const card = page.locator('[data-section="needs"] [data-approval-card="a1"]');
        await card.waitFor();
        const seen = await card.evaluate((e) => {
          const drawn = [...e.querySelectorAll('[data-approval-always-line], [data-approval-always-short]')].filter((l) => l.checkVisibility() && l.getBoundingClientRect().height > 10);
          const cut = (l) => l.scrollWidth > l.clientWidth || l.scrollHeight > l.clientHeight + 1;
          return { narrow: e.getBoundingClientRect().width < 300, lines: drawn.map((l) => ({ which: l.hasAttribute('data-approval-always-short') ? 'short' : 'line', text: l.textContent, cut: [l, ...l.children].filter((x) => getComputedStyle(x).display !== 'inline').some(cut) })) };
        });
        assert.ok(seen.narrow, 'as narrow as it is for people');
        assert.deepEqual(seen.lines.map(({ which, cut }) => [which, cut]), [[selector, false]]);
        assert.match(seen.lines[0].text, says);
      });

  test('667x345: a long command is cut in the short row, never how long it lasts', async (t) => {
    const page = await open(t, { width: 667, height: 345, api: ask({ grant: { kind: 'prod_floor', target: 'spc_1:destructive', label: `deleting data in ${'the-shop-of-all-shops-'.repeat(6)}` } }) });
    await look(page);
    const seen = await page.locator('[data-approval-always-short]').evaluate((e) => {
      const [what, until] = e.children, card = e.closest('[data-approval-card]').getBoundingClientRect(), end = until.getBoundingClientRect();
      return { cut: what.scrollWidth > what.clientWidth, whole: until.scrollWidth <= until.clientWidth + 1 && end.right <= card.right && end.height < 20, until: until.textContent };
    });
    assert.deepEqual(seen, { cut: true, whole: true, until: ' until you take it back.' });
  });

  for (const width of [320, 360])
    test(`${width}x400, the phone’s keyboard is open: a very long bot name shortens beside Deny, and Allow once can be pressed`, async (t) => {
      const page = await typing(t, width, 400, ask({ ...GRANT, kwant_name: 'Find SEO Growth Opportunities' }));
      await look(page);
      for (const button of ['Allow once', 'Deny', 'Always allow for Find SEO Growth Opportunities']) assert.ok(await pressable(page, button), `${button} can be pressed`);
      const row = await page.locator('[data-approval-deny-row] button').evaluateAll((all) => all.map((b) => ({ top: Math.round(b.getBoundingClientRect().top), whole: b.scrollWidth <= b.clientWidth + 1 })));
      assert.equal(row[0].top, row[1].top, 'one row');
      assert.ok(row[0].whole, 'Deny is whole');
    });

  // a-command-is-readable-above-the-keyboard: what "Allow once" would allow can be read beside it on a small phone too.
  const ALL = ['Allow once', 'Deny', 'Always allow any command'];
  const LONG = 'cp art/signs/open.png build/signs/open.png && cp art/signs/shut.png build/signs/shut.png && ls -la build/signs && rm -r art/old && cp art/map/north.png build/map/north.png && cp art/map/south.png build/map/south.png';
  /** The command's box and the buttons under it. `half`: how far into a line the box ends, 0 to 1, when there is more to scroll to. */
  const card = (page) => page.locator('.kw-chat-log [data-approval-card]').evaluate((e) => {
    const px = (x, k) => Math.round(parseFloat(getComputedStyle(x)[k])), pre = e.querySelector('pre'), acts = e.querySelector('[data-approval-actions]');
    const row = [...e.querySelectorAll('[data-approval-deny-row] button')].map((b) => b.getBoundingClientRect());
    // What Deny has beyond its word and padding: Always allow is as wide as its label, so this is what the row has to spare.
    const deny = e.querySelector('[data-approval-deny-row] button'), spare = deny.clientWidth - 2 * px(deny, 'paddingLeft') - deny.querySelector('span').getBoundingClientRect().width;
    const more = pre.scrollHeight > pre.clientHeight + 1;
    return {
      spare, more, lines: (pre.clientHeight - px(pre, 'paddingTop')) / px(pre, 'lineHeight'), half: more ? (((pre.clientHeight - px(pre, 'paddingTop')) / px(pre, 'lineHeight')) % 1) : null, oneRow: Math.round(row[0].top) === Math.round(row[1].top),
      low: Math.min(...[...acts.querySelectorAll('button')].map((b) => Math.round(b.getBoundingClientRect().height))), whole: [...acts.querySelectorAll('button')].every((b) => b.scrollWidth <= b.clientWidth + 1),
      room: [px(e, 'marginBottom'), px(e, 'paddingBottom'), px(e, 'paddingLeft'), px(acts, 'marginTop'), px(pre, 'paddingTop'), px(e.querySelector('[data-approval-say-why]'), 'marginTop'), px(document.querySelector('[data-composer-float]'), 'paddingTop')],
      sideways: document.documentElement.scrollWidth > innerWidth,
    };
  });
  for (const width of [320, 360, 375])
    for (const [height, more] of [[400, {}], [410, FOLDER], [420, FOLDER]])
      test(`${width}x${height}, the phone’s keyboard is open: the command${withFolder(more)} can be read and every button pressed`, async (t) => {
        const page = await typing(t, width, height, ask(more));
        await look(page);
        assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
        for (const button of ALL) assert.ok(await pressable(page, button), `${button} can be pressed`);
        const seen = await card(page);
        assert.deepEqual([seen.oneRow, seen.low, seen.whole, seen.sideways], [true, 44, true, false]);
        assert.ok(seen.spare >= 8, `the row has ${seen.spare} px to spare`);
        const said = await page.locator('.kw-chat-log [data-approval-card]').ariaSnapshot();
        for (const words of ['Approval needed', 'wants to run a command', 'ls art/signs', 'won’t ask again before running any command']) assert.equal(said.replace(/^- group .*$/m, '').split(words).length, 2, `a screen reader hears "${words}" once`);
      });

  for (const [width, height, more] of [[320, 400, {}], [360, 400, {}], [320, 440, FOLDER], [360, 440, FOLDER], [360, 459, FOLDER]])
    test(`${width}x${height}, the phone’s keyboard is open: a long command${withFolder(more)} shows its start, ends in the middle of a line and scrolls`, async (t) => {
      const page = await typing(t, width, height, ask({ arguments: { command: LONG }, ...more }));
      await look(page);
      assert.ok(await readable(page, LONG), 'the box is in view from its first line to its end');
      for (const button of ALL) assert.ok(await pressable(page, button), `${button} can be pressed`);
      const seen = await card(page);
      assert.ok(seen.more && seen.half > 0.3 && seen.half < 0.7, `a cut line says there is more: ${seen.half}`);
      const end = await page.locator('.kw-chat-log [data-approval-card] pre').evaluate((e) => { e.scrollTop = 9999; return e.scrollTop + e.clientHeight >= e.scrollHeight - 1; });
      assert.ok(end, 'its end can be reached');
    });

  /** Whether the lower end of the command's box is marked, read from a picture: its edge (beside the text, where no letter stands) and its arrow. */
  const marked = async (page) => {
    const pre = page.locator('.kw-chat-log [data-approval-card] pre'), box = await pre.boundingBox();
    const shot = await page.screenshot({ clip: box });
    return page.evaluate(async (src) => {
      const img = new Image(); img.src = src; await img.decode();
      const c = Object.assign(document.createElement('canvas'), { width: img.width, height: img.height }), g = c.getContext('2d');
      g.drawImage(img, 0, 0);
      const at = (x, y) => [...g.getImageData(x, y, 1, 1).data], plain = at(4, 8);
      const other = (x, y) => Math.max(...at(x, y).map((v, i) => Math.abs(v - plain[i]))) > 40;
      const up = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12].map((d) => img.height - d);
      return { edge: up.some((y) => other(4, y)), arrow: up.some((y) => other(img.width - 15, y) && !other(img.width - 4, y)) };
    }, `data:image/png;base64,${shot.toString('base64')}`);
  };
  // A blank line at the cut leaves nothing to see there: the box looked whole, and what came after it was the part that mattered.
  for (const [width, height, before, theme, more] of [[360, 400, 2, 'dark', {}], [320, 440, 2, 'light', FOLDER], [320, 459, 3, 'light', FOLDER], [360, 500, 4, 'dark', FOLDER]])
    test(`${width}x${height}, ${theme}, the phone’s keyboard is open: a command${withFolder(more)} with a blank line at the cut says there is more, until its end`, async (t) => {
      const command = [...['cd art/signs', 'git status', 'git diff', 'git log'].slice(0, before), '', 'rm -rf build/old', 'ls'].join('\n');
      const page = await typing(t, width, height, ask({ arguments: { command }, ...more }), theme);
      await look(page);
      assert.deepEqual(await marked(page), { edge: true, arrow: true });
      await page.locator('.kw-chat-log [data-approval-card] pre').evaluate((e) => { e.scrollTop = 9999; return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); });
      assert.deepEqual(await marked(page), { edge: false, arrow: false }, 'at its end there is no more');
    });

  test('guard: 360x400, the phone’s keyboard is open: a command that fits has no mark', async (t) => {
    const page = await typing(t, 360, 400);
    await look(page);
    assert.deepEqual(await marked(page), { edge: false, arrow: false });
  });

  // a-command-is-readable-at-460-too: taller windows were worse off than low ones, the command stood up to 77 px under the header.
  const HUGE = [LONG, LONG, LONG].join(' && ');
  /** What the person can read and press now, and how much of the command's box is in view. */
  const usable = async (page, command, where) => {
    await look(page);
    assert.ok(await readable(page, command), `${where}: the command is in view from its first line`);
    for (const button of ALL) assert.ok(await pressable(page, button), `${where}: ${button} can be pressed`);
    const seen = await card(page);
    assert.deepEqual([seen.low, seen.whole, seen.sideways], [44, true, false], where);
    return seen;
  };
  for (const width of [320, 360, 390])
    test(`${width} px wide, 460 to 540 px high, the phone’s keyboard is open: the command can be read, every button pressed, and one row says how long "Always allow" lasts`, async (t) => {
      const page = await typing(t, width, 460, ask(FOLDER));
      for (const height of [460, 480, 500, 520, 540]) {
        await page.setViewportSize({ width, height });
        const seen = await usable(page, 'ls art/signs', `${height} px high`);
        assert.ok(seen.oneRow && seen.spare >= 8, `${height} px high: Deny and Always allow share their row`);
        const { drawn, read } = await always(page);
        assert.deepEqual(drawn, [['Always allow: in this chat, until you take it back.', 1]]);
        for (const words of ['ls art/signs', 'won’t ask again before running any command']) assert.equal(read.replace(/^- group .*$/m, '').split(words).length, 2, `a screen reader hears "${words}" once`);
      }
    });

  for (const width of [320, 360, 390])
    test(`${width} px wide, the phone’s keyboard is open: a very long command starts in view on both sides of every limit, and says there is more`, async (t) => {
      const page = await typing(t, width, 459, ask({ arguments: { command: HUGE } }));
      for (const height of [459, 460, 500, 540, 599, 600, 640, 760]) {
        await page.setViewportSize({ width, height });
        const seen = await usable(page, HUGE, `${height} px high`);
        assert.ok(seen.more && seen.lines > 4, `${height} px high: ${seen.lines} lines at once`);
        assert.deepEqual(await marked(page), { edge: true, arrow: true }, `${height} px high`);
        assert.ok(height > 700 || (seen.half > 0.3 && seen.half < 0.7), `${height} px high: ends in the middle of a line, ${seen.half}`);
      }
    });

  for (const width of [320, 360, 390])
    test(`${width} px wide, 440 to 599 px high, the phone’s keyboard is open: a very long command with its folder starts in view, and says there is more`, async (t) => {
      const page = await typing(t, width, 440, ask({ arguments: { command: HUGE }, ...FOLDER }));
      for (const height of [440, 459, 460, 500, 540, 599]) {
        await page.setViewportSize({ width, height });
        const seen = await usable(page, HUGE, `${height} px high`);
        assert.ok(seen.more && seen.lines > 2 && seen.half > 0.3 && seen.half < 0.7, `${height} px high: ${seen.lines} lines at once, the last one cut in its middle`);
        assert.deepEqual(await marked(page), { edge: true, arrow: true }, `${height} px high`);
      }
    });

  // Mira: "Always allow" for a named permission lasts, so the row must say what it is for. It read "running `g…`" at 320 px.
  const named = (target) => ({ grant: { kind: 'program', target, label: `running \`${target}\`` } });
  for (const [width, target, command, theme, more, low = 460] of [
    [320, 'git push', 'git push origin signs', 'dark', FOLDER], [360, 'git push', 'git push origin signs', 'light', FOLDER], [320, 'git push', HUGE, 'dark', FOLDER, 470],
    [320, 'docker compose up', HUGE, 'light', {}], [320, 'docker compose up', HUGE, 'dark', FOLDER, 470], [412, 'docker compose up', 'docker compose up -d', 'dark', FOLDER],
  ])
    test(`${width} px wide, ${theme}, ${low} and 599 px high, the phone’s keyboard is open: "${target}" and how long it lasts are whole in the short row, over a ${command === HUGE ? 'very long' : 'short'} command${withFolder(more)}`, async (t) => {
      const page = await typing(t, width, low, ask({ arguments: { command }, ...named(target), ...more }), theme);
      for (const height of [low, 599]) {
        await page.setViewportSize({ width, height });
        await look(page);
        const { drawn } = await always(page);
        assert.equal(drawn.length, 1, 'only the short row is drawn');
        assert.equal(drawn[0][0], `Always allow: running ${target}, until you take it back.`);
        const seen = await page.locator('[data-approval-always-short]').evaluate((e) => {
          const row = e.getBoundingClientRect(), [what, until] = e.children, word = document.createRange();
          word.setStart(until.firstChild, 1); word.setEnd(until.firstChild, until.textContent.length); // from its "u": no space before it on row two
          const end = word.getBoundingClientRect();
          return { cut: [what, until].some((x) => x.scrollWidth > x.clientWidth), inside: end.right <= row.right + 0.5 && end.height < 20, second: end.top > row.top + 8, left: Math.round(end.left - row.left), rows: Math.round(row.height / 16) };
        });
        assert.deepEqual([seen.cut, seen.inside], [false, true], `${height} px high: nothing is cut`);
        assert.ok(seen.second ? seen.rows === 2 && seen.left === 0 : seen.rows === 1, `${height} px high: ${JSON.stringify(seen)}`);
        assert.ok(await readable(page, command), `${height} px high: the command is in view from its first line`);
        for (const button of ['Allow once', 'Deny', 'Always allow for GameArt']) assert.ok(await pressable(page, button), `${height} px high: ${button} can be pressed`);
        if (command === HUGE) assert.deepEqual(await marked(page), { edge: true, arrow: true }, `${height} px high`);
      }
    });

  test('320x460, the phone’s keyboard is open: a permission longer than a whole row is cut, never how long it lasts', async (t) => {
    const page = await typing(t, 320, 460, ask({ arguments: { command: HUGE }, grant: { kind: 'prod_floor', target: 'spc_1:destructive', label: `deleting data in ${'the-shop-of-all-shops-'.repeat(6)}` } }));
    await look(page);
    const seen = await page.locator('[data-approval-always-short]').evaluate((e) => {
      const [what, until] = e.children, row = e.getBoundingClientRect();
      return { cut: what.scrollWidth > what.clientWidth, inside: what.getBoundingClientRect().right <= row.right + 0.5, whole: until.scrollWidth <= until.clientWidth, height: row.height };
    });
    assert.deepEqual(seen, { cut: true, inside: true, whole: true, height: 32 });
    assert.ok(await readable(page, HUGE), 'the command is in view from its first line');
  });

  // a-payment-card-is-readable-too: the note about the payment and the buttons pushed what is paid under the header.
  const STRIPE = 'stripe payment_intents create --amount 1200';
  const CLI = 'a stripe CLI command that changes something', HOST = 'a request that writes to api.stripe.com, a payment service';
  const run = (command, payment_reason, more = FOLDER) => ({ tool_name: 'Bash', details: { ...HERE.details, arguments: { command }, payment_reason, ...more } });
  const app3 = (server, tool, args, more) => ({ tool_name: `mcp__${server}__${tool}`, details: { source: 'mcp', server, tool, kwant_name: 'GameArt', arguments: args, ...more } });
  const PAID = {
    'a command': run(STRIPE, CLI),
    'a command without a folder': run(STRIPE, CLI, {}),
    'a command with a long reason': run(STRIPE, HOST),
    'a command with a long reason, without a folder': run(STRIPE, HOST, {}),
    'an app': app3('stripe', 'create_payment_link', { price: 'price_123' }, { payment_reason: 'create_payment_link changes something in Stripe, a payment app' }),
    'a page': app3('kwnt_tools', 'browser_act', { action: 'click', ref: 7 }, { payment_reason: 'a click on a checkout page (shop.example.com/cart)', click_label: 'Pay €60', page: 'shop.example.com/cart' }),
    credits: app3('flux', 'generate_image', { prompt: 'a red fox in snow' }, { payment_reason: 'generate_image uses your Black Forest Labs credits', credits: 'Black Forest Labs' }),
  };
  const paying = (over) => app({ ...APPROVAL, mine: [{ ...HERE, ...over }] });
  /** `hidden`: what of a payment a person can't see: the first line of what is paid, the red reason from its first row to its last, each button.
   *  `looks`: how the note and the buttons are drawn. The note is found by its words, so a card without this change is measured too. */
  const paid = (page) => page.locator('.kw-chat-log [data-approval-card]').evaluate((e) => {
    const box = (x) => x.getBoundingClientRect(), on = (x, y) => x.contains(document.elementFromPoint(box(x).left + 20, y));
    const pre = e.querySelector('pre'), what = pre ?? e.querySelector('[data-approval-summary]');
    const note = [...e.querySelectorAll('[role="note"]')].find((x) => /This looks like a payment:|This uses your .* credits\./.test(x.textContent)), [red, grey] = note.querySelectorAll('p');
    const first = box(what).top + (pre ? 1 + parseFloat(getComputedStyle(pre).paddingTop) : 0), [deny, why] = ['[data-approval-deny-row] button', '[data-approval-say-why]'].map((q) => box(e.querySelector(q)));
    const pressed = (b) => { const r = box(b); return r.height >= 44 && [r.top + 2, r.bottom - 2].every((y) => b.contains(document.elementFromPoint(r.left + r.width / 2, y))); };
    return {
      hidden: [
        ...([first + 2, first + 16].every((y) => on(what, y)) ? [] : ['what is paid']),
        ...([box(red).top + 2, box(red).bottom - 2].every((y) => on(red, y)) && red.scrollWidth <= red.clientWidth ? [] : ['the red reason']),
        ...[...e.querySelectorAll('[data-approval-actions] button')].filter((b) => !pressed(b)).map((b) => b.textContent.trim()),
        ...(document.documentElement.scrollWidth > innerWidth ? ['what is beside the screen'] : []),
      ],
      looks: { grey: box(grey).height > 10, icon: note.querySelector('svg').checkVisibility(), beside: Math.round(deny.top) === Math.round(why.top) && why.left >= deny.right },
    };
  });
  /** `of` what is drawn at each of these heights, by height. */
  const atEach = async (page, width, heights, of) => {
    const all = {};
    for (const height of heights) {
      await page.setViewportSize({ width, height });
      await look(page);
      all[height] = await of(page);
    }
    return all;
  };
  const same = (heights, x) => Object.fromEntries(heights.map((height) => [height, x]));
  for (const [kind, width, heights, theme = 'dark'] of [
    ['a command', 320, [420, 459, 460, 540, 599]], ['a command', 360, [420, 460, 599], 'light'], ['a command', 390, [420, 460, 599]],
    ['a command with a long reason', 320, [440, 460, 599]], ['a command with a long reason', 360, [440, 460, 599]],
    ['a command without a folder', 360, [400, 460, 599]], ['a command with a long reason, without a folder', 320, [410, 460, 599]],
    ['an app', 320, [500, 599]], ['an app', 390, [480, 599]], ['a page', 360, [460, 599]], ['credits', 320, [460, 599]], ['credits', 390, [460, 599], 'light'],
  ])
    test(`${width} px wide, ${theme}, ${heights.join(', ')} px high, the phone’s keyboard is open: a payment, ${kind}: what is paid, the whole reason and every button are in view`, async (t) => {
      const page = await typing(t, width, heights[0], paying(PAID[kind]), theme);
      assert.deepEqual(await atEach(page, width, heights, async (p) => (await paid(p)).hidden), same(heights, []), 'hidden, by height');
    });

  for (const [kind, width, heights, theme = 'dark'] of [['a command', 320, [400, 460, 599]], ['an app', 390, [480, 599]], ['credits', 360, [460, 599], 'light']])
    test(`${width} px wide, ${theme}, ${heights.join(', ')} px high, the phone’s keyboard is open: a payment, ${kind}: its note has no icon and no grey line, and "Say why" stands beside Deny`, async (t) => {
      const page = await typing(t, width, heights[0], paying(PAID[kind]), theme);
      assert.deepEqual(await atEach(page, width, heights, async (p) => (await paid(p)).looks), same(heights, { grey: false, icon: false, beside: true }));
    });

  for (const [width, heights, why = CLI, more = FOLDER] of [[320, [420, 460, 599]], [344, [440, 460, 480], HOST], [360, [420, 440, 460, 599]], [344, [411, 440, 460], HOST, {}]])
    test(`${width} px wide, ${heights.join(', ')} px high, the phone’s keyboard is open: a payment with a very long command${withFolder(more)} starts in view and says there is more`, async (t) => {
      const page = await typing(t, width, heights[0], paying(run(HUGE, why, more)));
      assert.deepEqual(await atEach(page, width, heights, async (p) => {
        const { hidden } = await paid(p);
        return hidden.length ? { hidden } : { hidden, ...(await marked(p)) }; // a box that is out of view has no mark to look at
      }), same(heights, { hidden: [], edge: true, arrow: true }));
    });

  // How many rows stand between the box and the buttons depends on the width and the words: the box gives way to those, not to the most there can be.
  for (const [what, width, over, rows] of [
    ['a payment, its reason in two rows', 390, run(HUGE, CLI), 40], ['a payment, its reason in three rows', 320, run(HUGE, HOST), 60],
    ['a permission in one row', 412, { details: { ...HERE.details, arguments: { command: HUGE }, ...GRANT, ...FOLDER } }, 16], ['a permission in two rows', 320, { details: { ...HERE.details, arguments: { command: HUGE }, ...GRANT, ...FOLDER } }, 32],
  ])
    test(`${width} px wide, 500 to 599 px high, the phone’s keyboard is open: a very long command over ${what}: its first line is in view, and less than a line and a half of room is left above it`, async (t) => {
      const page = await typing(t, width, 500, paying(over));
      for (const height of [500, 507, 514, 540, 599]) {
        await page.setViewportSize({ width, height });
        await look(page);
        const seen = await page.locator('.kw-chat-log [data-approval-card]').evaluate((e) => {
          const pre = e.querySelector('pre'), note = e.querySelector('[data-approval-always-short]') ?? [...e.querySelectorAll('[role="note"] p')].find((p) => /This looks like a payment:/.test(p.textContent));
          return { rows: note.offsetHeight, above: pre.getBoundingClientRect().top + 1 + parseFloat(getComputedStyle(pre).paddingTop) - document.querySelector('.kw-chat-log').getBoundingClientRect().top };
        });
        assert.equal(seen.rows, rows, 'the rows this size is here for');
        assert.ok(seen.above >= -2 && seen.above < 27, `${height} px high: ${seen.above} px above the first line`);
      }
    });

  test('360 px wide, 440 and 500 px high, the phone’s keyboard is open: "Show details" under a command has its 44 px, and shows the folder', async (t) => {
    const page = await typing(t, 360, 440, ask(FOLDER));
    for (const height of [440, 500]) {
      await page.setViewportSize({ width: 360, height });
      await look(page);
      assert.ok(await pressable(page, 'Show details'), `${height} px high`);
      const toggle = await page.locator('.kw-chat-log [data-approval-details-toggle]').evaluate((e) => {
        const words = document.createRange(), box = e.closest('[data-approval-card]').querySelector('pre').getBoundingClientRect();
        words.selectNodeContents(e);
        return { height: Math.round(e.getBoundingClientRect().height), clear: words.getBoundingClientRect().top - box.bottom, see: getComputedStyle(e).backgroundColor };
      });
      assert.equal(toggle.height, 44);
      assert.ok(toggle.clear >= 4, `${height} px high: its words stand ${toggle.clear} px under the box`);
      assert.equal(toggle.see, 'rgba(0, 0, 0, 0)', 'and what reaches over the box is clear');
    }
    await page.locator('.kw-chat-log [data-approval-details-toggle]').tap();
    await look(page);
    assert.match(await page.locator('.kw-chat-log [data-approval-details]').textContent(), /In folder: .*gameart/);
    for (const button of ALL) assert.ok(await pressable(page, button), `${button} can be pressed`);
  });

  // Rigel's S1: the clear row around "Show details" lay over the box's lowest 6 px from side to side, and a finger there moved nothing.
  // Short lines: where a letter of the command stood under the finger, it did scroll.
  for (const width of [320, 375])
    test(`${width}x470, the phone’s keyboard is open: a finger on the lower edge of a very long command’s box scrolls it, beside "Show details"`, async (t) => {
      const page = await typing(t, width, 470, ask({ arguments: { command: Array(40).fill('ls art').join('\n') }, ...FOLDER }));
      await look(page);
      const pre = page.locator('.kw-chat-log [data-approval-card] pre'), cdp = await page.context().newCDPSession(page);
      const finger = (type, x, y) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y }] });
      const from = await pre.evaluate((e) => {
        const box = e.getBoundingClientRect(), toggle = e.closest('[data-approval-card]').querySelector('[data-approval-details-toggle]').getBoundingClientRect();
        return { beside: toggle.right + 12, arrow: box.right - 20, y: box.bottom - 3 };
      });
      for (const at of ['beside', 'arrow']) {
        await pre.evaluate((e) => { e.scrollTop = 0; });
        await look(page);
        await finger('touchStart', from[at], from.y);
        for (let i = 1; i <= 10; i++) { await finger('touchMove', from[at], from.y - i * 6); await page.waitForTimeout(16); }
        await finger('touchEnd');
        await look(page);
        assert.ok(await pre.evaluate((e) => e.scrollTop) > 20, `${at}: the command scrolls`);
      }
    });

  for (const width of [320, 375])
    test(`${width}x470, the phone’s keyboard is open: "Show details" opens from each of its edges, "Allow once" under it has its own press, and so have the open details`, async (t) => {
      const page = await typing(t, width, 470, ask({ arguments: { command: HUGE }, ...FOLDER }));
      const toggle = page.locator('.kw-chat-log [data-approval-details-toggle]'), details = page.locator('.kw-chat-log [data-approval-details]');
      await page.evaluate(() => {
        // Written down, and "Allow once" held back: the card must stay for the next press.
        window.addEventListener('click', (e) => {
          window.__hit = ['[data-approval-allow]', '[data-approval-details-toggle]', '[data-approval-details]'].find((q) => e.target.closest(q)) ?? e.target.tagName;
          if (window.__hit === '[data-approval-allow]') { e.stopImmediatePropagation(); e.preventDefault(); }
        }, true);
      });
      const tap = async (x, y) => { await page.evaluate(() => { window.__hit = null; }); await page.touchscreen.tap(x, y); await look(page); return page.evaluate(() => window.__hit); };
      for (const [edge, x, y] of [['top', 0.5, 2], ['bottom', 0.5, -2], ['left', 2, 0.5], ['right', -2, 0.5]]) {
        await look(page);
        const b = await toggle.boundingBox(), on = (start, size, d) => start + (d === 0.5 ? size / 2 : d < 0 ? size + d : d);
        assert.equal(await tap(on(b.x, b.width, x), on(b.y, b.height, y)), '[data-approval-details-toggle]', `its ${edge} edge`);
        assert.equal(await toggle.getAttribute('aria-expanded'), 'true', `its ${edge} edge opens it`);
        if (edge === 'right') break;
        await toggle.evaluate((e) => e.click());
        await look(page);
        assert.equal(await details.count(), 0, 'closed again');
      }
      const folder = details.getByText(/In folder/).first();
      await folder.scrollIntoViewIfNeeded();
      await look(page);
      const words = await folder.boundingBox();
      assert.equal(await tap(words.x + 20, words.y + words.height / 2), '[data-approval-details]', 'a press in the open details');
      await toggle.evaluate((e) => e.click());
      await look(page);
      const b = await toggle.boundingBox(), allow = await page.locator('.kw-chat-log [data-approval-allow]').boundingBox();
      assert.equal(await tap(b.x + b.width / 2, allow.y + 2), '[data-approval-allow]', 'right under "Show details"');
    });

  test('360x440, the phone’s keyboard is open: a payment’s command of two rows is whole, the amount too', async (t) => {
    const page = await typing(t, 360, 440, paying(PAID['a command']));
    await look(page);
    assert.ok(await readable(page, STRIPE), 'both rows are in view');
    assert.deepEqual(await marked(page), { edge: false, arrow: false });
  });

  test('360x460, the phone’s keyboard is open: a screen reader hears all of a payment once, and "Say why" opens its field under the buttons', async (t) => {
    const page = await typing(t, 360, 460, paying(PAID['a command']));
    await look(page);
    const card = page.locator('.kw-chat-log [data-approval-card]'), said = (await card.ariaSnapshot()).replace(/^- group .*$/m, '');
    for (const words of [STRIPE, 'This looks like a payment:', CLI, 'Payments always ask you, even with approvals off. Allowing covers this one payment.']) assert.equal(said.split(words).length, 2, `"${words}" once`);
    await card.getByRole('button', { name: 'Say why' }).tap();
    await look(page);
    const at = await card.evaluate((e) => ['[data-approval-deny-row]', '[data-approval-why-text]', '[data-approval-deny-why]', '[data-approval-allow]'].map((q) => { const r = e.querySelector(q).getBoundingClientRect(); return [r.top, r.bottom, r.width]; }));
    assert.ok(at[1][0] >= at[0][1] && at[2][0] >= at[1][1], 'the field under Deny, its button under the field');
    assert.ok(Math.abs(at[1][2] - at[3][2]) < 1 && Math.abs(at[2][2] - at[3][2]) < 1, 'both as wide as Allow once');
    assert.ok(await pressable(page, 'Deny and tell GameArt'));
  });

  test('360x500, the phone’s keyboard is open: "Show details" on a payment has its 44 px, and its details stand clear of the buttons', async (t) => {
    const page = await typing(t, 360, 500, paying(PAID.credits));
    await look(page);
    const toggle = page.locator('.kw-chat-log [data-approval-details-toggle]'), gap = () => page.locator('.kw-chat-log [data-approval-card]').evaluate((e) => {
      const top = (q) => e.querySelector(q).getBoundingClientRect();
      return Math.round(top('[data-approval-allow]').top - (e.querySelector('[data-approval-details]') ?? e.querySelector('[data-approval-details-toggle]')).getBoundingClientRect().bottom);
    });
    assert.equal(Math.round((await toggle.boundingBox()).height), 44);
    assert.equal(await gap(), 0, 'closed: right above Allow once, not over it');
    await toggle.tap();
    await look(page);
    assert.equal(await gap(), 6);
  });

  for (const [width, height, beside] of [[360, 600, false], [667, 400, false], [1280, 800, false]])
    test(`guard: ${width}x${height}: a payment’s note has its icon and its grey line`, async (t) => {
      const page = await openApp(browser, built, { chat: 'art', width, height, api: paying(PAID['a command']) });
      t.after(() => page.context().close());
      await look(page);
      assert.deepEqual((await paid(page)).looks, { grey: true, icon: true, beside });
    });

  for (const [narrow, wide, height, more] of [[343, 344, 500, FOLDER], [389, 390, 600, {}]])
    test(`${narrow} and ${wide} px wide, ${height} px high, the phone’s keyboard is open: a very long command${withFolder(more)} starts in view`, async (t) => {
      const page = await typing(t, narrow, height, ask({ arguments: { command: HUGE }, ...more }));
      for (const width of [narrow, wide]) {
        await page.setViewportSize({ width, height });
        await usable(page, HUGE, `${width} px wide`);
      }
    });

  for (const width of [320, 360, 390])
    test(`guard: ${width}x600, the phone’s keyboard is open: the card has the room it had, and the long line`, async (t) => {
      const page = await typing(t, width, 600);
      await usable(page, 'ls art/signs', '600 px high');
      assert.deepEqual((await card(page)).room, [12, 12, 12, 12, 8, 0, 24]);
      assert.match((await always(page)).drawn[0][0], /won’t ask again before running any command/);
    });

  test('guard: a tall phone, and a window 640 px wide: a long command has the box it had', async (t) => {
    const page = await open(t, { width: 390, height: 844, touch: true, api: ask({ arguments: { command: [HUGE, HUGE].join(' && ') } }) });
    for (const [width, height] of [[360, 761], [390, 844], [640, 500], [640, 700]]) {
      await page.setViewportSize({ width, height });
      await look(page);
      const box = await page.locator('.kw-chat-log [data-approval-card] pre').evaluate((e) => { const s = getComputedStyle(e); return [e.offsetHeight, s.paddingTop, s.backgroundImage]; });
      assert.deepEqual(box, [240, '8px', 'none'], `${width}x${height}`);
    }
  });

  for (const [width, height] of [[667, 345], [740, 440]])
    test(`${width}x${height}, a very long bot name: its button is cut, not the command`, async (t) => {
      const name = 'Find SEO Growth Opportunities for the Whole Shop';
      const page = await open(t, { width, height, touch: true, api: ask({ ...GRANT, kwant_name: name }) });
      await look(page);
      assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
      for (const button of ['Allow once', 'Deny', `Always allow for ${name}`]) assert.ok(await pressable(page, button), `${button} can be pressed`);
      assert.ok((await card(page)).oneRow, 'one row');
    });

  for (const [width, height] of [[667, 345], [1280, 440]])
    test(`guard: ${width}x${height}, an ordinary bot name is whole on its button, in the one row`, async (t) => {
      const page = await open(t, { width, height, touch: width < 1000, api: ask({ ...GRANT, kwant_name: 'GameLead' }) });
      await look(page);
      const label = await page.locator('.kw-chat-log [data-approval-always-bot] span').evaluate((e) => [e.textContent, e.scrollWidth <= e.clientWidth + 1]);
      assert.deepEqual(label, ['Always allow for GameLead', true]);
      assert.ok((await card(page)).oneRow, 'one row');
      assert.ok(await readable(page, 'ls art/signs'), 'the command can be read');
    });

  test('1280x800, the Inbox: a team’s long line keeps the command at its end', async (t) => {
    const page = await open(t, { width: 1280, height: 800, api: ask({ grant: { kind: 'program', target: 'kubectl rollout restart deploy', label: 'running `kubectl rollout restart deploy`' }, grant_team: { id: 'studio', name: 'Find SEO Growth Opportunities' } }) });
    await page.locator('[data-needs-you-row]').click();
    const line = page.locator('[data-section="needs"] [data-approval-card="a1"] [data-approval-always-line]');
    await line.waitFor();
    assert.deepEqual(await line.evaluate((e) => [e.textContent.endsWith('kubectl rollout restart deploy.'), e.scrollHeight > e.clientHeight + 1]), [true, false]);
  });

  test('focus on the line’s Open goes to the box when the window gets low and the line goes', async (t) => {
    const page = await open(t, { width: 740, height: 400, api: app(APPROVAL) });
    await look(page);
    await page.keyboard.press('Tab');
    await page.locator('[data-elsewhere-open]').focus();
    assert.equal(await focused(page), 'the line');
    await page.setViewportSize({ width: 740, height: 360 });
    assert.equal((await look(page)).line, null);
    assert.equal(await focused(page), 'the box');
  });

  test('a team chat: one member’s approval is here, another member waits elsewhere, and the line stays', async (t) => {
    const waiting = [approval('a4', 'lead', 'ls maps', 1200, { direct_kwant_id: 'lead' }), approval('a3', 'art', 'ls art/signs', 60, { channel_id: 'studio' })];
    const page = await open(t, { width: 1440, height: 900, chat: 'studio', api: world('studio', waiting) });
    const seen = await look(page);
    assert.deepEqual([seen.slot, seen.strip], ['aside', false]);
    assert.match(seen.line ?? '', /GameLead/);
  });
});
