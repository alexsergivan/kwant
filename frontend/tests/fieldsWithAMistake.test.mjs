// fields-with-a-mistake-look-the-same: one solid red border for every field with a mistake, and the focus still shows.
// In three fields the red border had replaced the only sign of the focus, just when you go back to fix the mistake.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { findChrome } from './realApp.mjs';
import { buildRings, countClear, openRings, readRing } from './focusRingsPage.mjs';
import { controlsInSource } from './focusSkeleton.mjs';
import { PLACES, redBorder, setTheme } from './fieldMistakePlaces.mjs';
import { FORM } from './repoErrorPlaces.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const LEAST = 30; // clearly changed pixels
/** Drawn with every condition true, it is also loading, which a field with a mistake never is. */
const DRAWN_WRONG = { 'DeskReplyComposer.tsx <textarea>': 'its box is faded only while it loads' };

/** Marked since #3269, which is on main but not under this branch: so it may be missing from src/. */
const ACCOUNT = 'NewAgentModal.tsx <select>';
/** wrong-value-has-a-red-border: what is typed here isn't wrong when they say something, or they say it another way. */
const NOT_RED = {
  'ChatView.tsx <textarea>': "the message box: the idea can't be sent from here",
  'DeskReplyComposer.tsx <textarea>': "the reply wasn't sent, the text isn't wrong",
  'McpSuggestionCard.tsx <input>': "the install failed, nobody knows which field is to blame",
  'ModelPicker.tsx <select>': "its AI can't run now: an amber border",
  'TeamNeedBox.tsx <textarea>': 'an amber border',
  [ACCOUNT]: "the account in \"New bot\": as in ModelPicker, its AI can't run now",
  'MoveSpaceDialog.tsx <input>': 'its edge is a ring, not a border',
  'life/LifeSettings.tsx <input>': 'its edge is a ring, not a border',
};

/** In the page: kwant's focus colour, as the browser writes it. */
const focusColor = () => { const e = document.body.appendChild(document.createElement('i')); e.style.color = 'var(--kw-focus)'; const { color } = getComputedStyle(e); e.remove(); return color; };

describe('fields with a mistake', { skip, concurrency: 3 }, () => {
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

  for (const [view, places] of Map.groupBy(PLACES, (p) => p.view)) {
    test(`${places.map((p) => p.place).join(', ')}: a solid red border, and kwant's ring whole around it, dark and light`, async () => {
      await Promise.all([390, 1440].map((width) => on(view, { width }, async (page) => {
        await page.keyboard.press('Tab');
        for (const { place, at, go } of places) {
          await go(page);
          await page.locator(`${at}[aria-invalid="true"]`).first().waitFor();
          assert.ok(await page.evaluate((at) => document.activeElement === document.querySelector(at), at), `${place} has the focus`);
          for (const theme of ['dark', 'light']) {
            await setTheme(page, theme);
            const { style, offset, cut, color } = await page.evaluate(readRing), violet = await page.evaluate(focusColor);
            const edge = await page.locator(at).first().evaluate((e) => { const s = getComputedStyle(e); return `${s.borderTopWidth}, ${s.boxShadow}`; });
            assert.deepEqual({ red: await page.evaluate(redBorder, at), edge, style, offset, cut, color }, { red: 1, edge: '1px, none', style: 'solid', offset: '2px', cut: [], color: violet }, `${place}, ${width} px, ${theme}`);
          }
        }
      })));
    });
  }

  test('"Repo to watch" on a phone is as high as Save, 44 px, and 8 px away from it; on a desktop it keeps its 34 px', async () => {
    await Promise.all([320, 390, 1440].map((width) => on(FORM.view, { width }, async (page) => {
      await FORM.go(page);
      const [field, save] = await Promise.all([FORM.field, '[data-dv-link-form] [type="submit"]'].map((at) => page.locator(at).boundingBox()));
      const beside = save.x > field.x + field.width - 1;
      const gap = beside ? save.x - field.x - field.width : save.y - field.y - field.height;
      assert.deepEqual({ height: field.height, gap: Math.round(gap) }, { height: width < 640 ? 44 : 34, gap: 8 }, `${width} px`);
      if (width < 640) assert.equal(save.height, 44, `${width} px: Save`);
    })));
  });

  test('guard: without a mistake, the same fields show the focus with a violet border and no ring', async () => {
    await Promise.all([['space-settings', '#space-rename'], ['app-settings', '#notify-webhook'], ['goal', '[data-goal-form] input'], ['instructions', 'textarea'], ['telegram', '[data-tg-token]']].map(([view, at]) => on(view, { width: 1440 }, async (page) => {
      const field = page.locator(at).first();
      await page.keyboard.press('Tab');
      if (view !== 'goal') await field.fill(view === 'app-settings' ? 'https://ntfy.sh/ann' : 'Ann');
      await field.focus();
      assert.equal(await field.getAttribute('aria-invalid'), 'false', view);
      assert.deepEqual([(await page.evaluate(readRing)).style, await page.evaluate(redBorder, at)], ['none', null], view);
      const border = () => field.evaluate((e) => getComputedStyle(e).borderTopColor), focused = await border();
      await field.evaluate((e) => e.blur());
      assert.notEqual(focused, await border(), `${view}: the focus shows`);
    })));
  });

  // Drawn from the source, as in focusShowsWhereItsSwitchedOff: also the fields nobody thought of.
  test('every field in src/ that can have a mistake: a red border is solid and stays red with the focus in it, and the focus shows', async () => {
    const jobs = controlsInSource().mistaken, wrong = [];
    assert.ok(jobs.length > 45, `${jobs.length} found`);
    assert.deepEqual(Object.keys({ ...DRAWN_WRONG, ...NOT_RED }).filter((at) => at !== ACCOUNT && !jobs.some((c) => c.at === at)), [], 'still there');
    await Promise.all([1, 2, 3].map(async () => {
      const page = await browser.newPage({ viewport: { width: 760, height: 460 }, reducedMotion: 'reduce' });
      await page.setContent('<button id="before">.</button><div id="stage"></div>');
      await page.addStyleTag({ content: `${app.css}\n*, ::before, ::after { transition: none !important; animation: none !important; caret-color: transparent !important; }
        body { padding: 600px 900px; } #before { position: fixed; left: -90px; top: 0; } #stage { position: relative; transform: translateZ(0); width: 700px; height: 400px; display: flex; align-items: center; justify-content: center; } #stage > * { flex: none; width: 560px; }` });
      await page.keyboard.press('Tab');
      for (let c; (c = jobs.shift()); ) for (const theme of ['dark', 'light']) {
        const border = await page.evaluate(([html, theme]) => {
          document.documentElement.dataset.theme = theme;
          document.querySelector('#before').focus();
          document.querySelector('#stage').innerHTML = html;
          const hit = document.querySelector('[data-hit]'), bad = getComputedStyle(document.documentElement).getPropertyValue('--kw-bad-rgb').trim();
          hit.scrollIntoView({ block: 'center', inline: 'center' });
          const alpha = () => {
            for (let e = hit, i = 0; e.id !== 'stage' && i < 3; e = e.parentElement, i++) {
              const s = getComputedStyle(e), [r, g, b, a = '1'] = s.borderTopColor.match(/[\d.]+/g);
              if (s.borderTopWidth !== '0px' && `${r} ${g} ${b}` === bad) return a;
            }
            return null;
          };
          const before = alpha();
          hit.focus({ preventScroll: true });
          if (before === null) return 'no red border';
          if (before !== '1') return `a pale red border (${before})`;
          return alpha() === '1' ? '' : 'the red border changes with the focus in it';
        }, [c.html, theme]);
        const shots = [];
        for (const at of ['#before', '[data-hit]']) { await page.evaluate((at) => document.querySelector(at).focus({ preventScroll: true }), at); shots.push((await page.screenshot()).toString('base64')); }
        const changed = await page.evaluate(countClear, shots);
        if (NOT_RED[c.at] ? border !== 'no red border' : border) wrong.push(`${c.at} line ${c.line}, ${theme}: ${border}`);
        if (changed < LEAST && !DRAWN_WRONG[c.at]) wrong.push(`${c.at} line ${c.line}, ${theme}: the focus doesn't show, ${changed}`);
      }
      await page.close();
    }));
    assert.deepEqual(wrong.sort(), []);
  });
});
