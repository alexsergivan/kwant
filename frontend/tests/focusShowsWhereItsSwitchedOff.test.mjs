// focus-shows-where-its-switched-off: a control may switch the outline off only if something else shows the focus. Pictures
// of the page with and without it, in a real browser: jsdom has no :focus-visible and draws nothing.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, clearChange, countClear, openRings, readRing } from './focusRingsPage.mjs';
import { controlsWithoutOutline } from './focusSkeleton.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const LEAST = 30; // clearly changed pixels: the underline of a short word has 35

const openMenu = async (page, at) => { await page.locator(at).focus(); await page.keyboard.press('Enter'); await page.keyboard.press('ArrowDown'); };
/** `ring`: it shows the page's ring, inside or around it. Without, the box around the field shows the focus.
 *  `edge`: a line in another colour; half a pixel more of its own, as before, nobody sees. */
const CHANGED = [
  { place: 'the "Add a name" field of Split costs', view: 'names', at: '[aria-label="Add a name"]' },
  { place: 'the search field', view: 'search', at: '[role="combobox"]' },
  { place: "the address bar of the bot's computer", view: 'computer', at: 'input[placeholder="https://..."]', widths: [1440] },
  { place: 'a row of the "+" menu', view: 'plus', at: '[role="menuitem"]:last-child', ring: '-2px', go: (page) => openMenu(page, '[aria-label="Add"]') },
  { place: 'a row of the browser switcher', view: 'switcher', at: '[data-switch-owner="k2"]', ring: '-2px', go: (page) => openMenu(page, '[data-browser-switcher]') },
  { place: "a bot's new name that can't be used", view: 'rename', at: '[data-bot] input', ring: '2px', go: async (page) => { await page.locator('[data-bot] button').first().focus(); await page.keyboard.press('Enter'); await page.locator('[data-bot] input').fill('no spaces!'); } },
  { place: 'the name of a new space, left empty', view: 'space', at: '#space-name', ring: '2px', go: async (page) => { await page.locator('#space-name').focus(); await page.keyboard.press('Tab'); await page.keyboard.press('Shift+Tab'); } },
  { place: 'what your bots should do, while there is a problem with it', view: 'need', at: 'textarea', ring: '2px', go: async (page) => { await page.locator('textarea').focus(); await page.keyboard.press('Enter'); await page.locator('textarea[aria-invalid]').waitFor(); } },
  { place: 'a note on a line of code, on a phone', view: 'note', at: 'textarea[data-ln-text]', widths: [390], go: async (page) => { await page.locator('[data-ln-point] button').first().focus(); await page.keyboard.press('Enter'); } },
  { place: 'a row of "Not now"', view: 'later', at: '[role="menuitem"]:nth-of-type(2)', ring: '-2px', go: (page) => openMenu(page, '[aria-haspopup="menu"]') },
  { place: 'a row of the menu of a recorded step', view: 'steps', at: '.so-menu .bad', ring: '-2px', widths: [390], go: async (page) => { await page.locator('.so-more').first().focus(); await page.keyboard.press('Enter'); await page.locator('.so-menu').waitFor(); await page.keyboard.press('Tab'); } },
  { place: "the repo to watch, while it isn't one", view: 'repo', at: '[data-dv-link-form] input', ring: '2px', go: async (page) => { await page.locator('button').first().focus(); await page.keyboard.press('Enter'); await page.locator('[data-dv-link-form] input').fill('no repo'); } },
  { place: 'a bar of a chart', view: 'charts', at: 'svg rect[tabindex]', edge: true },
];
/** Drawn from the source alone these can't show it. Each says what does. */
const SHOWN_ELSEWHERE = {
  'BrowserPopups.tsx <ul>': 'the list is only there while it has the focus, and its active row is lit',
  'SandboxViewer.tsx <div>': 'its border and the line above it change by state: see the page "sandbox" below',
  'results/Chart.tsx <g>': 'SVG: see the page "charts" below',
  'results/Chart.tsx <rect>': 'SVG: see the page "charts" below',
};

describe('focus without an outline', { skip, concurrency: 3 }, () => {
  let browser, app;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    app = await buildRings();
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  const on = async (view, over, use) => {
    const page = await openRings(browser, app, { view, ...over });
    try { await use(page); assert.deepEqual(page.errors, []); } finally { await page.context().close(); }
  };

  for (const { place, view, at, ring, edge, go, widths = [390, 1440] } of CHANGED) {
    test(`${place}: you see when it has the focus, dark and light`, async () => {
      for (const width of widths) await on(view, { width }, async (page) => {
        await page.keyboard.press('Tab');
        await (go ? go(page) : page.locator(at).first().focus());
        await page.locator(at).first().waitFor();
        assert.ok(await page.evaluate((at) => document.activeElement === document.querySelector(at), at), `${at} has the focus`);
        for (const theme of ['dark', 'light']) {
          await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);
          const changed = await clearChange(page), where = `${width} px, ${theme}`;
          assert.ok(changed >= 150, `${where}: ${changed} pixels change`);
          if (edge) assert.ok(await page.evaluate(() => { const s = getComputedStyle(document.activeElement); return s.stroke !== s.fill && s.stroke !== s.color; }), `${where}: its edge has another colour`);
          if (!ring) continue;
          const { style, offset, cut } = await page.evaluate(readRing);
          assert.deepEqual({ style, offset, cut }, { style: 'solid', offset: ring, cut: [] }, where);
        }
      });
    });
  }

  for (const view of ['space', 'tools', 'picker', 'folder', 'loose', 'letter', 'computer', 'review', 'search', 'names', 'plus', 'switcher', 'rename', 'charts', 'sandbox']) {
    test(`the page "${view}": every kind of control Tab reaches looks different with the focus`, async () => {
      const wrong = [];
      await Promise.all([{ width: 390, theme: 'light' }, { width: 1440, theme: 'dark' }].map((over) => on(view, over, async (page) => {
        const seen = new Set(), kinds = new Set(); // twenty chips with the same classes are one kind: one picture is enough
        for (let empty = 0; seen.size < 90 && empty < 2; ) {
          await page.keyboard.press('Tab');
          const e = await page.evaluate(() => {
            const e = document.activeElement;
            if (e === document.body) return null;
            e.dataset.stop ??= String((globalThis.stops = (globalThis.stops ?? 0) + 1));
            return { stop: e.dataset.stop, kind: [e.tagName, e.type, e.getAttribute('class'), e.parentElement.className].join('|'), name: `${e.tagName} "${(e.getAttribute('aria-label') ?? e.id) || e.textContent.trim().slice(0, 40)}"` };
          });
          if (!e) { empty++; continue; }
          if (seen.has(e.stop)) break;
          seen.add(e.stop);
          if (kinds.has(e.kind)) continue;
          kinds.add(e.kind);
          const changed = await clearChange(page);
          if (changed < LEAST) wrong.push(`${over.width} px: ${e.name}, ${changed}`);
        }
        assert.ok(seen.size > 0, 'Tab reached something');
      })));
      assert.deepEqual(wrong, []);
    });
  }

  test('guard: with the mouse, a menu row and a bar of a chart show no ring, also right after typing', async () => {
    for (const [view, open, at, width = 1440] of [['plus', '[aria-label="Add"]', '[role="menuitem"]'], ['switcher', '[data-browser-switcher]', '[data-switch-owner="k1"]'], ['charts', 'svg rect[tabindex]', 'svg rect[tabindex]'],
      ['later', '[aria-haspopup="menu"]', '[role="menuitem"]'], ['steps', '.so-more', '.so-menu button', 390]]) await on(view, { width }, async (page) => {
      await page.evaluate(() => document.body.prepend(Object.assign(document.createElement('input'), { id: 'typed' })));
      await page.locator('#typed').pressSequentially('hi');
      await page.locator(open).first().click();
      await page.locator(at).first().waitFor();
      assert.deepEqual(await page.evaluate((at) => { const e = document.querySelector(at); return [document.activeElement === e, e.matches(':focus-visible')]; }, at), [true, false], view);
      assert.equal((await page.evaluate(readRing)).style, 'none', view);
    });
  });

  test('every control in src/ that switches its outline off shows the focus another way', async () => {
    const controls = controlsWithoutOutline(), wrong = [];
    assert.ok(controls.length > 30, `${controls.length} found`);
    const jobs = controls.filter((c) => !SHOWN_ELSEWHERE[c.at]);
    assert.deepEqual(Object.keys(SHOWN_ELSEWHERE).filter((at) => !controls.some((c) => c.at === at)), [], 'still there');
    await Promise.all([1, 2, 3].map(async () => {
      const page = await browser.newPage({ viewport: { width: 760, height: 460 }, reducedMotion: 'reduce' });
      await page.setContent('<button id="before">.</button><div id="stage"></div>');
      await page.addStyleTag({ content: `${app.css}\n*, ::before, ::after { transition: none !important; animation: none !important; caret-color: transparent !important; }
        body { padding: 600px 900px; } #before { position: fixed; left: -90px; top: 0; } #stage { position: relative; transform: translateZ(0); width: 700px; height: 400px; display: flex; align-items: center; justify-content: center; } #stage > * { flex: none; width: 560px; }` });
      await page.keyboard.press('Tab');
      for (let c; (c = jobs.shift()); ) {
        const seen = {};
        for (const theme of ['dark', 'light']) for (const html of c.html) {
          await page.evaluate(([html, theme]) => {
            document.documentElement.dataset.theme = theme;
            document.querySelector('#stage').innerHTML = html;
            document.querySelector('[data-hit]').scrollIntoView({ block: 'center', inline: 'center' });
          }, [html, theme]);
          const shots = [];
          for (const at of ['#before', '[data-hit]']) { await page.evaluate((at) => document.querySelector(at).focus({ preventScroll: true }), at); shots.push((await page.screenshot()).toString('base64')); }
          seen[theme] = Math.max(seen[theme] ?? 0, await page.evaluate(countClear, shots)); // enough in one state: some, like "loading", can't have the focus
        }
        if (Math.min(seen.dark, seen.light) < LEAST) wrong.push(`${c.at} line ${c.line}: ${seen.dark} dark, ${seen.light} light`);
      }
      await page.close();
    }));
    assert.deepEqual(wrong.sort(), []);
  });
});
