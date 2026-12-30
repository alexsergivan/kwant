// account-switch-is-easy-to-tap: on a phone an account's switch is at the right edge and can be hit 13 px above and below
// what you see, without reaching a button. Real taps on the real page in a real browser, because jsdom has no layout.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { MANY, ONE, ONE_OFF, buildPage, openPage } from './accountsPage.mjs';
import { findChrome } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const PHONES = [320, 360, 390, 430, 639];
const PHONE_PAGES = ['one', 'oneOff', 'many'];
const near = (a, b, at) => assert.ok(Math.abs(a - b) <= 0.5, `${at}: ${a} is not ${b}`);

describe("an AI account's switch on a phone", { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildPage(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    for (const [name, width, touch, data] of [['one', 390, true, ONE], ['oneOff', 390, true, ONE_OFF], ['many', 390, true, MANY], ['desktop', 1440, false, MANY]]) {
      const page = pages[name] = await openPage(browser, app, { width, touch, data });
      page.sent = [];
      // `hold` keeps an answer back, so the account stays busy and its switch disabled.
      await page.route('**/api/**', async (route) => {
        const r = route.request();
        page.sent.push([r.method(), new URL(r.url()).pathname, r.postDataJSON()]);
        await page.hold;
        await route.fulfill({ contentType: 'application/json', body: '{}' });
      });
    }
    assert.equal(await pages.many.evaluate(() => matchMedia('(pointer: coarse)').matches), true, 'the phone has no touch screen');
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(Object.values(pages).flatMap((p) => p.errors), []);
  });

  /** Every account's switch: its box, the box that reacts to a tap, and whatever else that box touches. */
  const read = async (name, width) => {
    const page = pages[name];
    await page.setViewportSize({ width, height: 900 });
    return page.evaluate(async () => {
      for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
      const box = (e) => { const { left, top, right, bottom, width, height } = e.getBoundingClientRect(); return { left, top, right, bottom, width, height }; };
      const panel = document.querySelector('section[aria-labelledby="engines-title"]');
      return Object.fromEntries([...panel.querySelectorAll('[data-profile-id]')].map((row) => {
        const sw = row.querySelector('[role="switch"]'), chip = sw.previousElementSibling, style = getComputedStyle(row);
        sw.scrollIntoView({ block: 'center' });
        const s = box(sw), r = box(row), x = (s.left + s.right) / 2, y = (s.top + s.bottom) / 2;
        const hits = (px, py) => { const e = document.elementFromPoint(px, py); return !!e && sw.contains(e); };
        const reach = (dx, dy) => { let n = 0; while (n < 80 && hits(x + dx * (n + 0.5), y + dy * (n + 0.5))) n += 0.5; return n; };
        const area = { left: x - reach(-1, 0), right: x + reach(1, 0), top: y - reach(0, -1), bottom: y + reach(0, 1) };
        const others = [...panel.querySelectorAll('button, a, input'), chip].filter((e) => e !== sw && e.getClientRects().length > 0);
        return [row.dataset.profileId, {
          on: sw.getAttribute('aria-checked') === 'true', switch: s, area: { width: area.right - area.left, height: area.bottom - area.top },
          inside: r.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight), ai: box(row.closest('[data-engine]').querySelector(':scope > div [role="switch"]') ?? row).right,
          leaves: area.top < r.top || area.bottom > r.bottom || area.left < r.left || area.right > r.right,
          touches: others.filter((e) => { const o = box(e); return o.left < area.right - 0.5 && o.right > area.left + 0.5 && o.top < area.bottom - 0.5 && o.bottom > area.top + 0.5; }).map((e) => e.getAttribute('aria-label') ?? e.textContent.trim()),
        }];
      }));
    });
  };
  const row = (page, id) => page.locator(`[data-manage-accounts] [data-profile-id="${id}"]`);
  /** A finger on the account's switch, `dy` px from its upper (negative) or lower edge. */
  const tapAt = async (page, id, dy) => {
    const b = await row(page, id).getByRole('switch').evaluate((e) => { e.scrollIntoView({ block: 'center' }); const { left, right, top, bottom } = e.getBoundingClientRect(); return { x: (left + right) / 2, top, bottom }; });
    await page.touchscreen.tap(b.x, dy < 0 ? b.top + dy : b.bottom + dy);
  };
  const idle = (page, id) => page.waitForFunction((i) => !document.querySelector(`[data-manage-accounts] [data-profile-id="${i}"] [role="switch"]`).disabled, id);
  const settled = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const opened = (page) => page.locator('[data-manage-accounts] [data-profile-id] [aria-expanded="true"], [data-manage-accounts] [data-profile-id] input').count();

  for (const width of PHONES) {
    test(`phone, ${width} px: a tap up to 13 px above or below a switch turns that account on or off, and does nothing else`, async () => {
      for (const name of PHONE_PAGES) {
        const page = pages[name];
        for (const [id, { on }] of Object.entries(await read(name, width))) for (const dy of [-12.5, 12.5]) {
          page.sent.length = 0;
          await tapAt(page, id, dy);
          await settled(page);
          await idle(page, id);
          assert.deepEqual([page.sent, await opened(page)], [[['PATCH', `/api/profiles/${id}`, { enabled: !on }]], 0], `${name}, ${id}, ${dy} px`);
        }
      }
    });

    test(`phone, ${width} px: the touch area is 44 x 44 px, stays in its account and meets no button and no chip`, async () => {
      for (const name of PHONE_PAGES) for (const [id, s] of Object.entries(await read(name, width))) {
        assert.ok(s.area.width >= 43.5 && s.area.height >= 43.5, `${name}, ${id}: ${s.area.width} x ${s.area.height} px`);
        assert.deepEqual([s.touches, s.leaves], [[], false], `${name}, ${id}`);
      }
    });

    test(`phone, ${width} px: every account's switch ends at the right edge, under the AI's own switch`, async () => {
      for (const name of PHONE_PAGES) for (const [id, s] of Object.entries(await read(name, width))) {
        near(s.switch.right, s.inside, `${name}, ${id}: the switch ends`);
        // The account's own border and padding: 13 px.
        near(s.ai - s.switch.right, 13, `${name}, ${id}: from the AI's switch`);
      }
    });
  }

  test('guard: phone: a tap on "Replace key", also on its upper edge, opens only the key field', async () => {
    const page = pages.many;
    for (const width of PHONES) {
      await read('many', width);
      for (const from of ['middle', 'top']) {
        page.sent.length = 0;
        const button = row(page, 'work').locator('[data-key-button]');
        const at = await button.evaluate((e) => { e.scrollIntoView({ block: 'center' }); const b = e.getBoundingClientRect(); return { x: (b.left + b.right) / 2, y: b.top, half: b.height / 2 }; });
        await page.touchscreen.tap(at.x, at.y + (from === 'top' ? 1 : at.half));
        await settled(page);
        assert.deepEqual([await button.getAttribute('aria-expanded'), await opened(page) > 0, page.sent], ['true', true, []], `${width} px, ${from}`);
        await button.tap();
        await settled(page);
        assert.equal(await opened(page), 0);
      }
    }
  });

  test('guard: phone: while an account is being saved its switch is disabled, and a second tap beside it does nothing', async () => {
    const page = pages.many;
    for (const width of PHONES) {
      await read('many', width);
      for (const id of ['machine', 'home', 'work']) {
        page.sent.length = 0;
        let answer;
        page.hold = new Promise((r) => { answer = r; });
        await tapAt(page, id, -9);
        await page.waitForFunction((i) => document.querySelector(`[data-manage-accounts] [data-profile-id="${i}"] [role="switch"]`).disabled, id);
        for (const dy of [-12.5, 12.5]) await tapAt(page, id, dy);
        await settled(page);
        assert.deepEqual([page.sent.length, await opened(page)], [1, 0], `${width} px, ${id}`);
        answer();
        page.hold = undefined;
        await idle(page, id);
      }
    }
  });

  test('guard: the switch looks the same everywhere: 32 x 18 px', async () => {
    for (const width of [...PHONES, 640, 1440]) for (const [id, s] of Object.entries(await read(width < 640 ? 'many' : 'desktop', width))) assert.deepEqual([s.switch.width, s.switch.height], [32, 18], `${width} px, ${id}`);
  });

  test('guard: desktop, 640 and 1440 px: only the switch itself reacts, at the right edge as before', async () => {
    for (const width of [640, 1440]) for (const [id, s] of Object.entries(await read('desktop', width))) {
      near(s.area.width, 32, `${width} px, ${id}: wide`);
      near(s.area.height, 18, `${width} px, ${id}: tall`);
      near(s.switch.right, s.inside, `${width} px, ${id}: ends`);
    }
  });
});
