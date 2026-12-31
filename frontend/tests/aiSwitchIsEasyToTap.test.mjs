// ai-switch-is-easy-to-tap: on a phone the switch of an AI itself can be hit 13 px above and below what you see, without
// reaching a link, a button or an account's switch. Real taps on the real page in a real browser: jsdom has no layout.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { AIS, MANY, SIGNED_IN, buildPage, openPage } from './accountsPage.mjs';
import { findChrome } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const PHONES = [320, 360, 390, 430, 639];
/** Every AI with a switch, by page. Grok isn't installed, so it has a link and no switch. */
const SWITCHES = { ais: ['claude', 'codex', 'mistral_api', 'ollama', 'openai_api'], signedIn: ['claude'], many: ['anthropic_api', 'claude', 'custom_api'] };
const near = (a, b, at) => assert.ok(Math.abs(a - b) <= 0.5, `${at}: ${a} is not ${b}`);

describe("an AI's own switch on a phone", { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [app, opened] = await Promise.all([buildPage(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    for (const [name, width, touch, data] of [['ais', 390, true, AIS], ['signedIn', 390, true, SIGNED_IN], ['many', 390, true, MANY], ['desktop', 1440, false, AIS]]) {
      const page = pages[name] = await openPage(browser, app, { width, touch, data });
      page.sent = [];
      await page.route('**/api/**', async (route) => {
        const r = route.request();
        page.sent.push([r.method(), new URL(r.url()).pathname, r.postDataJSON()]);
        await route.fulfill({ contentType: 'application/json', body: '{}' });
      });
    }
    assert.equal(await pages.ais.evaluate(() => matchMedia('(pointer: coarse)').matches), true, 'the phone has no touch screen');
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(Object.values(pages).flatMap((p) => p.errors), []);
  });

  /** Every AI's own switch: its box, the box that reacts to a tap, and whatever else on the page that box touches. */
  const read = async (name, width) => {
    const page = pages[name];
    await page.setViewportSize({ width, height: 900 });
    return page.evaluate(async () => {
      for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r));
      const box = (e) => { const { left, top, right, bottom, width, height } = e.getBoundingClientRect(); return { left, top, right, bottom, width, height }; };
      const panel = document.querySelector('section[aria-labelledby="engines-title"]');
      return Object.fromEntries([...panel.querySelectorAll('[data-engine]')].flatMap((card) => {
        const sw = card.querySelector(':scope > div:first-child > [role="switch"]');
        if (!sw) return [];
        sw.scrollIntoView({ block: 'center' });
        const s = box(sw), c = box(card), x = (s.left + s.right) / 2, y = (s.top + s.bottom) / 2;
        const hits = (px, py) => { const e = document.elementFromPoint(px, py); return !!e && sw.contains(e); };
        const reach = (dx, dy) => { let n = 0; while (n < 80 && hits(x + dx * (n + 0.5), y + dy * (n + 0.5))) n += 0.5; return n; };
        const area = { left: x - reach(-1, 0), right: x + reach(1, 0), top: y - reach(0, -1), bottom: y + reach(0, 1) };
        // The chips and words beside it too, and an account's switch with the area it reacts in.
        const others = [...panel.querySelectorAll('button, a, input, h4, h4 ~ span, p, [data-profile-id]')].filter((e) => e !== sw && e.getClientRects().length > 0);
        const reacts = (e) => { const o = box(e); return e.getAttribute('role') !== 'switch' ? o : { left: o.left - 6, right: o.right + 6, top: o.top - 13, bottom: o.bottom + 13 }; };
        return [[card.dataset.engine, {
          on: sw.getAttribute('aria-checked') === 'true', switch: s, area: { width: area.right - area.left, height: area.bottom - area.top }, fromEdge: c.right - s.right,
          leaves: area.top < c.top || area.bottom > c.bottom || area.left < c.left || area.right > c.right,
          touches: others.filter((e) => { const o = reacts(e); return o.left < area.right - 0.5 && o.right > area.left + 0.5 && o.top < area.bottom - 0.5 && o.bottom > area.top + 0.5; }).map((e) => e.getAttribute('aria-label') ?? e.textContent.trim()),
        }]];
      }));
    });
  };
  const aiSwitch = (page, id) => page.locator(`[data-engine="${id}"] > div:first-child > [role="switch"]`);
  /** A finger on the AI's switch, `dy` px from its upper (negative) or lower edge. */
  const tapAt = async (page, id, dy) => {
    const b = await aiSwitch(page, id).evaluate((e) => { e.scrollIntoView({ block: 'center' }); const { left, right, top, bottom } = e.getBoundingClientRect(); return { x: (left + right) / 2, top, bottom }; });
    await page.touchscreen.tap(b.x, dy < 0 ? b.top + dy : b.bottom + dy);
  };
  const settled = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const opened = (page) => page.locator('[data-manage-accounts] [aria-expanded="true"], [data-manage-accounts] input, [role="alertdialog"]').count();
  const checked = async (page, id) => (await aiSwitch(page, id).getAttribute('aria-checked')) === 'true';

  for (const width of PHONES) {
    test(`phone, ${width} px: a tap up to 13 px above or below an AI's switch turns that AI on or off, and does nothing else`, async () => {
      for (const [name, ids] of Object.entries(SWITCHES)) {
        const page = pages[name];
        const all = await read(name, width);
        assert.deepEqual(Object.keys(all).sort(), ids, name);
        // Above, then below: the second tap puts it back.
        for (const id of ids) for (const [dy, on] of [[-12.5, !all[id].on], [12.5, all[id].on]]) {
          page.sent.length = 0;
          await tapAt(page, id, dy);
          await settled(page);
          assert.deepEqual([page.sent, await checked(page, id), await opened(page)], [[['PUT', `/api/engines/${id}`, { enabled: on }]], on, 0], `${name}, ${id}, ${dy} px`);
        }
      }
    });

    test(`phone, ${width} px: the AI's switch reacts in 44 x 44 px, inside its card, and meets nothing else`, async () => {
      for (const name of Object.keys(SWITCHES)) for (const [id, s] of Object.entries(await read(name, width))) {
        assert.ok(s.area.width >= 43.5 && s.area.height >= 43.5, `${name}, ${id}: ${s.area.width} x ${s.area.height} px`);
        assert.deepEqual([s.touches, s.leaves], [[], false], `${name}, ${id}`);
      }
    });
  }

  test('guard: phone: Sign in with Claude, Sign out and Install Grok still react right up to their edges', async () => {
    for (const width of PHONES) for (const [name, id, role, label] of [['ais', 'claude', 'button', 'Sign in with Claude'], ['signedIn', 'claude', 'button', 'Sign out'], ['ais', 'grok', 'link', /^Install Grok/]]) {
      await read(name, width);
      const at = await pages[name].locator(`[data-engine="${id}"] > div:first-child`).getByRole(role, { name: label }).evaluate((e) => {
        e.scrollIntoView({ block: 'center' });
        // The link can wrap, so its first line; and its icon is lower than the line, so its last letter.
        const b = e.getClientRects()[0], y = (b.top + b.bottom) / 2, x = (b.left + b.right) / 2;
        return [[b.right - (e.tagName === 'A' ? 16 : 1), y], [x, b.top + 1], [x, b.bottom - 1]].map(([px, py]) => e.contains(document.elementFromPoint(px, py)));
      });
      assert.deepEqual(at, [true, true, true], `${width} px, ${label}`);
    }
    assert.equal(await aiSwitch(pages.ais, 'grok').count(), 0, 'an AI that is not installed has no switch');
  });

  test('guard: the AI switch looks the same everywhere: 32 x 18 px, 13 px from the edge of its card', async () => {
    for (const width of [...PHONES, 640, 1440]) for (const [id, s] of Object.entries(await read(width < 640 ? 'ais' : 'desktop', width))) assert.deepEqual([s.switch.width, s.switch.height, Math.round(s.fromEdge)], [32, 18, 13], `${width} px, ${id}`);
  });

  test('guard: desktop, 640 and 1440 px: only the AI switch itself reacts', async () => {
    for (const width of [640, 1440]) for (const [id, s] of Object.entries(await read('desktop', width))) {
      near(s.area.width, 32, `${width} px, ${id}: wide`);
      near(s.area.height, 18, `${width} px, ${id}: tall`);
    }
  });
});
