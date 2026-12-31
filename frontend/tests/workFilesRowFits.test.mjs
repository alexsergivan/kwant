// a-big-temp-folder-says-so: the row on a small phone, in the real app and a real browser. A long chat title is cut on one
// line with the whole name in its tooltip, the button is a full touch target, and nothing scrolls sideways.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { buildApp, findChrome, openApp, server } from './realApp.mjs';

const LIST = '/api/spaces/spc_default/work-files';
const TITLE = 'Render every scene of the winter trailer again in 4K and put the sound under it for the store page';
const row = (over) => ({ chat: 't1', kind: 'thread', kwant_id: 'art', name: TITLE, case: 'disk', size: 12.8e9, free: 3.2e9, state: 'open', failed: null, ...over });
const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('in a real browser', { skip }, () => {
  let browser, page;
  const api = server({ turns: [], more: { [LIST]: { rows: [row(), row({ chat: 't2', name: 'x'.repeat(200), size: 6e9, failed: 'drive' })] } } });
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    const [built, opened] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    browser = opened;
    page = await openApp(browser, built, { width: 1440, chat: 'art', api });
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(page?.errors ?? [], []);
  });

  test('the sidebar counts both rows from a chat; at 390 px the title is cut, the button is 44 px high, nothing scrolls sideways', async () => {
    const pill = page.locator('[data-needs-you-row] [data-inbox-pill]');
    await pill.waitFor({ timeout: 10_000 });
    assert.equal(await pill.innerText(), '2');
    await page.locator('[data-needs-you-row]').click();
    await page.setViewportSize({ width: 390, height: 800 });
    await page.locator('[data-work-files="t2"]').waitFor({ timeout: 10_000 });
    // The page takes a few frames to go from wide to narrow. One that stays too wide fails below, with its numbers.
    await page.waitForFunction(() => document.documentElement.scrollWidth <= innerWidth, null, { timeout: 5_000 }).catch(() => {});
    const got = await page.evaluate(() => ({
      rows: [...document.querySelectorAll('[data-work-files]')].map((li) => {
        const name = li.querySelector('[data-row-name]'), box = li.getBoundingClientRect(), button = li.querySelector('button').getBoundingClientRect();
        const lines = name.getBoundingClientRect().height / parseFloat(getComputedStyle(name).lineHeight);
        return { title: name.title, cut: name.scrollWidth > name.clientWidth, lines: Math.round(lines), button: Math.round(button.height), inside: box.left >= 0 && box.right <= innerWidth && li.scrollWidth <= li.clientWidth };
      }),
      sideways: document.documentElement.scrollWidth > innerWidth,
    }));
    const fits = { cut: true, lines: 1, button: 44, inside: true };
    assert.deepEqual(got, { rows: [{ title: `GameArt · ${TITLE}`, ...fits }, { title: `GameArt · ${'x'.repeat(200)}`, ...fits }], sideways: false });
  });

  test('pressed with the keyboard, the ring moves from the button to the line that says it waits', async () => {
    api[`${LIST}/t1/clear`] = { result: 'waiting', size: 0, free: 0 };
    api[LIST] = { rows: [row({ state: 'waiting' }), row({ chat: 't2', name: 'Old notes', size: 6e9 })] };
    await page.locator('[data-work-files="t1"] button').focus();
    await page.keyboard.press('Enter');
    await page.locator('[data-work-files="t1"][data-state="waiting"]').waitFor({ timeout: 10_000 });
    // Under reduced motion look.css gives everything a 0.01 ms transition, so the ring isn't at its full size right away.
    await page.waitForFunction(() => {
      const s = getComputedStyle(document.activeElement);
      return document.activeElement.textContent === 'Waiting for GameArt to finish' && s.outlineStyle === 'solid' && s.outlineWidth === '2px';
    }, null, { timeout: 10_000 });
  });

  test('at 390 px the row that waited goes with the focus on it: the page’s title has the focus, in sight', async () => {
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Waiting for GameArt to finish');
    api[`${LIST}/t2/clear`] = { result: 'cleared', size: 6e9, free: 53e9 };
    api[LIST] = { rows: [] };
    // A click from a script leaves the focus where it is; the list is read again after the answer.
    await page.evaluate(() => document.querySelector('[data-work-files="t2"] button').click());
    await page.locator('[data-work-files="t1"]').waitFor({ state: 'detached', timeout: 10_000 });
    const got = await page.evaluate(() => {
      const el = document.activeElement, box = el.getBoundingClientRect();
      return { tag: el.tagName, text: el.textContent, inSight: box.height > 0 && box.top >= 0 && box.bottom <= innerHeight };
    });
    assert.deepEqual(got, { tag: 'H1', text: 'Needs you', inSight: true });
    // The app's own ring, the same as on the row's status line, not the browser's.
    await page.waitForFunction(() => {
      const s = getComputedStyle(document.activeElement);
      return s.outlineStyle === 'solid' && s.outlineWidth === '2px';
    }, null, { timeout: 10_000 });
  });

  test('a decided row is readable in both themes: every line has a contrast of 4.5 or more', async () => {
    for (const theme of ['light', 'dark']) {
      await page.evaluate((t) => document.documentElement.setAttribute('data-theme', t), theme);
      await page.waitForTimeout(100);
      const low = await page.locator('[data-work-files="t2"][data-state="cleared"]').evaluate((li) => {
        const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
        const over = (layers) => {
          ctx.globalAlpha = 1;
          ctx.clearRect(0, 0, 1, 1);
          for (const [color, alpha] of layers) {
            ctx.globalAlpha = alpha;
            ctx.fillStyle = color;
            ctx.fillRect(0, 0, 1, 1);
          }
          return [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3);
        };
        const light = (rgb) => rgb.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
        const behind = [];
        for (let el = li.parentElement; el; el = el.parentElement) behind.unshift([getComputedStyle(el).backgroundColor, 1]);
        const { opacity, backgroundColor } = getComputedStyle(li);
        const back = [...behind, [backgroundColor, Number(opacity)]];
        const card = over(back);
        return ['name', 'status', 'sentence'].map((k) => {
          const text = `rgb(${over([...behind, [backgroundColor, 1], [getComputedStyle(li.querySelector(`[data-row-${k}]`)).color, 1]]).join(' ')})`;
          const [a, b] = [light(over([...behind, [text, Number(opacity)]])), light(card)].sort((x, y) => y - x);
          return [k, Math.round(((a + 0.05) / (b + 0.05)) * 10) / 10];
        });
      });
      for (const [k, ratio] of low) assert.ok(ratio >= 4.5, `${theme}, the ${k}: ${ratio}`);
    }
  });
});
