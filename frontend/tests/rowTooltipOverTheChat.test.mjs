// A sidebar row's tooltip has the whole sentence of what its bot waits for. It has to stand on top of the chat, beside its
// row, and get out of the way: a real browser says what is on top, so this runs the real app in one.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, bots, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

const names = ['Ann', 'Ben', 'Cleo', 'Dan', 'Eve', 'Finn', 'Gia', 'Hugo', 'Iva', 'Jon', 'Kai', 'Lea'];
const kwants = names.map((name, i) => ({ ...bots[i % bots.length], id: name.toLowerCase(), name, title: 'Writer' }));
const sentence = (n) => `${n}'s reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. kwant won't run it again by itself. Check whether it went out, then tell ${n} in the chat what to do next.`;
// The last bot's is three times as long, so that its tooltip can't stand level with a row this low
const says = (n) => (n === names.at(-1) ? Array(3).fill(sentence(n)).join(' ') : sentence(n));
const waiting = kwants.map((k, i) => ({
  kind: 'stopped', id: `s-${k.id}`, kwant_id: k.id, kwant_name: k.name, title: says(k.name), summary: says(k.name), status: 'stopped', check_question: true,
  timestamp: new Date(NOW - (300 + 60 * i) * 1000).toISOString(), link: { thread_id: null, channel_id: null, direct_kwant_id: k.id },
}));
const base = server({ turns: [] });
const api = {
  ...base, '/api/kwants': kwants, '/api/teams': [], '/api/channels': [{ id: 'ch1', name: 'general', kwant_ids: kwants.map((k) => k.id), created_at: '' }],
  '/api/away': { ...base['/api/away'], waiting, unseen: { waiting: waiting.length, finished: 0, failed: 0, total: waiting.length } },
  ...Object.fromEntries(kwants.flatMap((k) => [[`/api/channels/${k.id}/messages`, []], [`/api/kwants/${k.id}/threads`, []]])),
};

describe('a sidebar row’s tooltip', { skip }, () => {
  let browser, app, page, moving, phone, tablet;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    app = await buildApp();
    const touch = { newContext: (o) => browser.newContext({ ...o, hasTouch: true }) };
    [page, moving, phone, tablet] = await Promise.all([[browser, { width: 1440 }], [browser, { width: 1440, motion: true }], [touch, { width: 390, height: 844 }], [touch, { width: 1366, height: 1024 }]]
      .map(([b, o]) => openApp(b, app, { chat: 'ann', api, ...o })));
    for (const p of [page, moving, phone, tablet]) p.setDefaultTimeout(5000);
  });
  after(async () => {
    await browser?.close();
    for (const p of [page, moving, phone, tablet]) assert.deepEqual(p?.errors ?? [], []);
  });

  const OPEN = '[data-row-tip], [data-pin-tip]:not([hidden])';
  const tip = (p = page) => p.locator(OPEN);
  const row = (id, p = page) => p.locator(`[data-bot-row="${id}"]`);
  const shown = (p = page) => tip(p).waitFor({ timeout: 3000 });
  const gone = (p = page) => tip(p).waitFor({ state: 'detached', timeout: 3000 });
  /** Nobody on a row, the list at its top, no menu open, on Ann's chat. */
  async function calm() {
    await page.keyboard.press('Escape');
    await page.mouse.move(900, 5);
    await page.evaluate(() => {
      document.activeElement?.blur();
      document.querySelector('[data-sidebar-list]').scrollTop = 0;
    });
    await gone();
  }
  /** Tab to a row's button from the thing before it, as a person does. */
  async function tabTo(id) {
    await page.evaluate((id) => {
      const all = [...document.querySelectorAll('[data-sidebar-list] button:not([tabindex="-1"])')].filter((b) => b.getClientRects().length);
      all[all.indexOf(document.querySelector(`[data-bot-row="${id}"] > button`)) - 1].focus({ preventScroll: true });
    }, id);
    await page.keyboard.press('Tab');
    assert.equal(await row(id).evaluate((r) => r.contains(document.activeElement)), true, `Tab went to ${id}`);
  }
  /** The open tooltip's box and its row's, whether every corner and the middle of it is on top, and what a click on it meets. */
  const look = (id, p = page) => p.evaluate(({ id, OPEN }) => {
    const open = [...document.querySelectorAll(OPEN)], t = open[0];
    const box = (e) => { const { top, right, bottom, left } = e.getBoundingClientRect(); return { top, right, bottom, left }; };
    const b = box(t), mid = [(b.left + b.right) / 2, (b.top + b.bottom) / 2];
    const under = document.elementFromPoint(...mid);
    t.style.pointerEvents = 'auto';
    const top = [mid, [b.left + 6, b.top + 6], [b.right - 6, b.top + 6], [b.left + 6, b.bottom - 6], [b.right - 6, b.bottom - 6]].map((at) => t.contains(document.elementFromPoint(...at)));
    t.style.pointerEvents = '';
    return { count: open.length, tip: b, row: box(document.querySelector(`[data-bot-row="${id}"]`)), onTop: top.every(Boolean), clickMeetsChat: !!under?.closest('main'), words: t.innerText, cut: t.scrollWidth > t.clientWidth + 1, sideways: document.documentElement.scrollWidth > innerWidth };
  }, { id, OPEN });
  const near = (a, b, what) => assert.ok(Math.abs(a - b) <= 1, `${what}: ${a}, not ${b}`);
  function beside(l) {
    assert.equal(l.count, 1, 'one at a time');
    assert.equal(l.onTop, true, 'something covers it');
    near(l.tip.left, l.row.right + 8, '8 px right of the row');
    assert.equal(l.cut || l.sideways, false);
  }

  test('hover shows it on top of the chat, 8 px right of the row and level with it', async () => {
    await calm();
    // Timed in the page: on a busy computer a look from here can come after the 300 ms
    await row('cleo').evaluate((r, OPEN) => {
      window.waited = new Promise((done) => r.addEventListener('mouseenter', () => {
        const from = performance.now();
        const look = () => (document.querySelector(OPEN) ? done(performance.now() - from) : setTimeout(look, 5));
        look();
      }, { once: true }));
    }, OPEN);
    await row('cleo').hover();
    await shown();
    assert.ok((await page.evaluate(() => window.waited)) >= 290, 'not at once: a mouse on its way past opens nothing');
    const l = await look('cleo');
    beside(l);
    near(l.tip.top, l.row.top, 'level with the row');
    assert.equal(l.clickMeetsChat, true, 'a click on it goes to the chat');
    assert.equal(l.words.replace(/\s+/g, ' '), `Cleo · Stopped · 11:53 AM ${sentence('Cleo')}`);
  });

  test('keyboard focus shows it on top of the chat', async () => {
    await calm();
    await tabTo('ben');
    await shown();
    const l = await look('ben');
    beside(l);
    near(l.tip.top, l.row.top, 'level with the row');
  });

  test('Tab to a row out of view: it stays open, beside the row', async () => {
    await calm();
    const before = await row('jon').boundingBox();
    assert.ok(before.y > 800, 'the row starts out of view');
    await tabTo('jon');
    await shown();
    await page.waitForTimeout(150);
    assert.equal(await tip().count(), 1, 'the scroll that brings the row in closed it');
    const l = await look('jon');
    beside(l);
    assert.ok(l.tip.bottom <= 792 + 1 && l.tip.top <= l.row.top + 1, JSON.stringify(l));
  });

  test('the last row above the list’s fade: whole, and on top', async () => {
    await calm();
    await page.locator('[data-sidebar-list][data-more-below="true"]').waitFor({ timeout: 3000 });
    const id = await page.evaluate(() => {
      const list = document.querySelector('[data-sidebar-list]');
      return [...list.querySelectorAll('[data-bot-row]')].filter((r) => r.getBoundingClientRect().top + 20 < list.getBoundingClientRect().bottom).at(-1).dataset.botRow;
    });
    await row(id).hover({ position: { x: 100, y: 8 } });
    await shown();
    beside(await look(id));
  });

  test('a row near the window’s bottom: it moves up and stays 8 px from the edge', async () => {
    await calm();
    await page.evaluate(() => { const l = document.querySelector('[data-sidebar-list]'); l.scrollTop = l.scrollHeight; });
    await row('lea').hover({ position: { x: 100, y: 12 } });
    await shown();
    const l = await look('lea');
    beside(l);
    near(l.tip.bottom, 792, '8 px from the bottom');
    assert.ok(l.tip.top < l.row.top - 1, 'it moved up');
  });

  test('a narrow window: below the row, or above it when below has no room', async () => {
    await calm();
    // Under 768 px the app is the phone's, which has no tooltips. Here it keeps believing it is wide.
    const was = await page.evaluate(() => {
      const d = (window.realMatches = Object.getOwnPropertyDescriptor(MediaQueryList.prototype, 'matches'));
      const wide = /min-width|max-width/;
      Object.defineProperty(MediaQueryList.prototype, 'matches', { configurable: true, get() { return wide.test(this.media) ? this.media.includes('min-width') : d.get.call(this); } });
      return innerWidth;
    });
    assert.equal(was, 1440);
    try {
      await page.setViewportSize({ width: 560, height: 800 });
      await row('ben').hover({ position: { x: 100, y: 8 } });
      await shown();
      const l = await look('ben');
      assert.deepEqual([l.count, l.onTop], [1, true]);
      near(l.tip.top, l.row.bottom + 8, '8 px below the row');
      near(l.tip.left, l.row.left, 'left edges level');
      await page.mouse.move(500, 5);
      await gone();
      const low = await row('ben').boundingBox();
      await page.setViewportSize({ width: 560, height: Math.round(low.y + low.height + 60) });
      await row('ben').hover({ position: { x: 100, y: 8 } });
      await shown();
      const up = await look('ben');
      assert.deepEqual([up.count, up.onTop], [1, true]);
      near(up.tip.bottom, up.row.top - 8, '8 px above the row');
    } finally {
      await page.evaluate(() => Object.defineProperty(MediaQueryList.prototype, 'matches', window.realMatches));
      await page.setViewportSize({ width: 1440, height: 800 });
    }
  });

  test('it closes when its list scrolls, and stays when the chat does', async () => {
    await calm();
    await tabTo('ben');
    await shown();
    await page.waitForTimeout(100);
    await page.evaluate(() => document.querySelector('main').dispatchEvent(new Event('scroll')));
    await page.waitForTimeout(50);
    assert.equal(await tip().count(), 1, 'the chat’s scroll closed it');
    await page.evaluate(() => { document.querySelector('[data-sidebar-list]').scrollTop = 40; });
    await gone();
  });

  test('Escape closes it, also when the focus is elsewhere', async () => {
    await calm();
    await row('cleo').hover();
    await shown();
    await page.keyboard.press('Escape');
    await gone();
  });

  test('it closes when a menu or a dialog opens, and none opens beside an open menu', async () => {
    await calm();
    for (const [what, open] of [
      ['[role="menu"]', () => page.locator('[data-space-switcher], button[aria-haspopup="menu"]').first().press('Enter')],
      ['[aria-modal="true"]', () => page.keyboard.press('Control+k')],
    ]) {
      await row('cleo').hover();
      await shown();
      await open();
      await page.locator(what).first().waitFor({ timeout: 3000 });
      await gone();
      await page.keyboard.press('Escape');
      await page.locator(what).first().waitFor({ state: 'detached', timeout: 3000 });
      await calm();
    }
    await page.locator('[data-space-switcher], button[aria-haspopup="menu"]').first().press('Enter');
    await page.locator('[role="menu"]').first().waitFor({ timeout: 3000 });
    await row('finn').hover();
    await page.waitForTimeout(450);
    assert.equal(await tip().count(), 0, 'it opened beside the menu');
    await page.keyboard.press('Escape');
  });

  test('it fades in over 120 ms and never moves; with reduced motion it is just there', async () => {
    const motion = (p) => tip(p).evaluate((e) => {
      const [a] = e.getAnimations();
      return a ? { ms: a.effect.getTiming().duration, props: [...new Set(a.effect.getKeyframes().flatMap((k) => Object.keys(k)))].filter((k) => !/offset|easing|composite/i.test(k)) } : null;
    });
    await row('ben', moving).hover();
    await shown(moving);
    assert.deepEqual(await motion(moving), { ms: 120, props: ['opacity'] });
    await calm();
    await row('ben').hover();
    await shown();
    assert.equal(await motion(page), null);
  });

  test('with reduced motion its words are there as soon as its box is', async () => {
    for (const open of [() => row('cleo').hover(), () => tabTo('cleo')]) {
      await calm();
      // Read in the page the moment it is added: a frame later is too late to see an empty box
      await page.evaluate(() => {
        window.firstLook = new Promise((done) => new MutationObserver((_, watch) => {
          const t = document.querySelector('[data-row-tip]');
          if (!t) return;
          watch.disconnect();
          done({ box: getComputedStyle(t).visibility, words: t.innerText.replace(/\s+/g, ' ') });
        }).observe(document.body, { childList: true }));
      });
      await open();
      await shown();
      assert.deepEqual(await page.evaluate(() => window.firstLook), { box: 'visible', words: `Cleo · Stopped · 11:53 AM ${sentence('Cleo')}` });
    }
  });

  test('a tap opens the chat and leaves no tooltip over it', async () => {
    const b = await row('dan', tablet).boundingBox();
    await tablet.touchscreen.tap(b.x + 100, b.y + 12);
    await tablet.locator('[data-chat-header]', { hasText: 'Dan' }).waitFor({ timeout: 3000 });
    await tablet.waitForTimeout(450);
    assert.equal(await tip(tablet).count(), 0);
  });

  test('a phone has no tooltip', async () => {
    await phone.locator('[data-chat-header] button').first().click();
    await phone.locator('[data-tab="bots"]').click();
    const r = phone.locator('.group\\/fleet', { hasText: 'Ben' }).first();
    assert.equal(await r.locator('[data-pin-tip]').count(), 1, 'the row has something to say');
    await r.hover();
    await phone.waitForTimeout(450);
    assert.equal(await tip(phone).count(), 0);
  });

  test('a screen reader hears the sentence once, as the row’s description', async () => {
    await calm();
    await tabTo('ben');
    await shown();
    const cdp = await page.context().newCDPSession(page);
    const { nodes } = await cdp.send('Accessibility.getFullAXTree');
    const heard = nodes.filter((n) => !n.ignored && [n.name?.value, n.description?.value].some((v) => v?.includes(sentence('Ben'))));
    assert.deepEqual(heard.map((n) => [n.role.value, n.description?.value.replace(/\s+/g, ' ')]), [['button', `Ben · Stopped · 11:54 AM ${sentence('Ben')}`]]);
  });

  test('guard: a click on the row opens its chat while the tooltip is open', async () => {
    await calm();
    await row('eve').hover();
    await shown();
    await row('eve').click({ position: { x: 100, y: 12 } });
    await page.locator('[data-chat-header]', { hasText: 'Eve' }).waitFor({ timeout: 3000 });
  });
});
