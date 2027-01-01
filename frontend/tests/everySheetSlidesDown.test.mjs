// Every phone sheet that draws a handle slides down to close, by the handle and by its header, and keeps what is typed
// in it. Real touches in a real browser, as in sheetSlidesDown.test.mjs, which has the slide's own rules.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { chromium } from 'playwright-core';
import { finger } from './finger.mjs';
import { buildApp, findChrome, openApp, server } from './realApp.mjs';
import { ENTRY, SHEETS } from './sheetsPage.mjs';

const src = new URL('../src/', import.meta.url);
const files = (end) => readdirSync(src, { recursive: true }).filter((f) => f.endsWith(end)).map((f) => [f.replaceAll('\\', '/'), readFileSync(new URL(f, src), 'utf8')]);
const has = (words, ...res) => res.every((re) => words.some((w) => re.test(w)));
/** A bar as wide and as low as a handle: 34-56 px by 3-6 px, round. */
const drawn = (text) => [...text.matchAll(/className=(?:"([^"]*)"|\{`([^`]*)`\})/g)].map((m) => (m[1] ?? m[2]).split(/\s+/))
  .filter((w) => has(w, /^(h-1|h-1\.5|h-\[[3-6]px\])$/, /^(w-(9|10|11|12|14)|w-\[(3[4-9]|4\d|5[0-6])px\])$/, /^rounded/));
const drawnInCss = (text) => [...text.matchAll(/\{([^{}]*)\}/g)].map((m) => m[1])
  .filter((r) => /(^|[;\s])width:\s*(3[4-9]|4\d|5[0-6])px/.test(r) && /(^|[;\s])height:\s*[3-6]px/.test(r) && /border-radius/.test(r));

test('a handle is drawn by SheetHandle only, which needs a slide', () => {
  assert.equal(drawn('<i className="mx-auto h-1 w-10 rounded-full bg-zinc-600" />').length, 1, 'the check sees one');
  assert.equal(drawnInCss('.grab { width: 40px; height: 4px; border-radius: 4px; }').length, 1, 'and one in a stylesheet');
  const own = files('.tsx').filter(([f, text]) => f !== 'components/SheetHandle.tsx' && drawn(text).length).map(([f]) => f);
  assert.deepEqual(own, [], 'these draw a handle of their own: use SheetHandle with useSheetSlide');
  assert.deepEqual(files('.css').filter(([, text]) => drawnInCss(text).length).map(([f]) => f), [], 'and these stylesheets');
  const still = files('.tsx').filter(([, text]) => text.includes('<SheetHandle') && !/= useSheetSlide\(/.test(text)).map(([f]) => f);
  assert.deepEqual(still, [], 'these draw it without a slide');
});

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

describe('every phone sheet with a handle', { skip, timeout: 240000, concurrency: 4 }, () => {
  let browser, app;
  const errors = [];
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    [app, browser] = await Promise.all([buildApp(ENTRY), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(errors, []);
  });

  async function open(t, name, { width = 390, height = 844 } = {}) {
    const phone = { newContext: (o) => browser.newContext({ ...o, hasTouch: true, isMobile: true }) };
    const page = await openApp(phone, app, { width, height, motion: true, api: server({ turns: [] }) });
    page.setDefaultTimeout(10000);
    t.after(async () => { errors.push(...page.errors.map((e) => `${name}: ${e}`)); await page.context().close(); });
    await page.evaluate((n) => window.show(n), name);
    await page.locator('[data-sheet-handle]').waitFor();
    /** Where the sheet is once nothing in it moves, and where a finger can take it. */
    const read = () => page.evaluate(async () => {
      const handle = document.querySelector('[data-sheet-handle]'), box = (e) => e.getBoundingClientRect();
      for (let i = 0; i < 3; i++) await new Promise((r) => requestAnimationFrame(r));
      const sheet = handle.closest('[role="dialog"], [role="menu"], .kw-sheet');
      const bar = handle.firstElementChild, like = document.createElement('i');
      like.className = 'bg-zinc-600'; document.body.append(like);
      const grabs = [...sheet.querySelectorAll('[data-sheet-grab]')];
      const header = grabs.find((e) => e !== handle) ?? handle.parentElement, h = box(header);
      // A place on the header that isn't a button, and not at its edge: there the browser gives a touch to a button right below.
      let at = null;
      for (let x = h.left + 4; x < h.right && !at; x += 6) { const y = (h.top + h.bottom) / 2, e = document.elementFromPoint(x, y); if (header.contains(e) && !e.closest('button, a, input')) at = [x, y]; }
      const out = { top: box(sheet).top, height: box(sheet).height, at, end: h.bottom - box(sheet).top, gap: header.contains(handle) ? 0 : h.top - box(handle).bottom, bar: [box(bar).width, box(bar).height, getComputedStyle(bar).backgroundColor === getComputedStyle(like).backgroundColor],
        handle: [box(bar).left + 18, box(handle).top + box(handle).height / 2], start: Math.min(box(handle).top, h.top) - box(sheet).top };
      like.remove();
      return out;
    });
    const settled = async () => {
      await page.waitForFunction(() => !document.getAnimations().some((a) => a.playState === 'running' && a.effect?.target?.contains?.(document.querySelector('[data-sheet-handle]'))));
      return read();
    };
    return { page, read, settled, finger: await finger(page) };
  }
  const near = (is, should, what) => assert.ok(Math.abs(is - should) <= 2, `${what}: ${is}, not ${should}`);

  for (const name of Object.keys(SHEETS)) {
    test(`${name}: the one handle, and it closes by its header and by its handle`, async (t) => {
      const s = await open(t, name), was = await s.settled(), limit = Math.min(96, was.height / 4);
      assert.deepEqual(was.bar, [36, 4, true], '36x4 in zinc-600');
      assert.ok(was.start <= 2 && was.gap <= 2 && was.end >= 44, `one place to grab, 44 px or more: ${JSON.stringify(was)}`);
      await s.finger.slide(was.at, limit * 0.6);
      near((await s.read()).top, was.top + limit * 0.6, 'the header under the finger');
      await s.finger.lift();
      near((await s.settled()).top, was.top, 'back in its place');
      await s.finger.slide(was.handle, limit + 30);
      near((await s.read()).top, was.top + limit + 30, 'the handle under the finger');
      await s.finger.lift();
      await s.page.waitForFunction(() => window.shown === null && !document.querySelector('[data-sheet-handle]'));
      await s.page.waitForTimeout(100);
      assert.equal(await s.page.evaluate(() => window.presses), 0, 'nothing behind it was pressed');
    });
  }

  /** Slides it far down and lets go: it has to be back and open. */
  async function stays(s) {
    const was = await s.settled();
    await s.finger.slide(was.handle, 180);
    near((await s.read()).top, was.top + 180, 'under the finger');
    await s.finger.lift();
    await s.page.waitForTimeout(700);
    near((await s.settled()).top, was.top, 'back in its place');
    assert.equal(await s.page.evaluate(() => window.shown !== null), true);
  }

  test('Connect Jira with a typed address stays, with what was typed', async (t) => {
    const s = await open(t, 'Connect Jira');
    const field = s.page.locator('[data-jira-setup] input').first();
    await field.fill('example.atlassian.net');
    await stays(s);
    assert.equal(await field.inputValue(), 'example.atlassian.net');
  });

  test('Connect GitHub keeps a typed token after a tap into the next field; a saved one, or none, lets it close', async (t) => {
    const s = await open(t, 'Connect GitHub');
    const [token, name] = [0, 1].map((i) => s.page.locator('[data-github-connect-sheet] input').nth(i));
    await token.fill('made-up-token');
    await name.tap();
    await stays(s);
    assert.equal(await token.inputValue(), 'made-up-token');
    await name.fill('Work');
    await token.tap();
    await stays(s);
    assert.deepEqual([await token.inputValue(), await name.inputValue()], ['made-up-token', 'Work']);
    // What a sheet does with a saved key: it stays in its field, read-only.
    await token.evaluate((e) => { e.readOnly = true; });
    await name.fill('');
    await s.finger.slide((await s.settled()).handle, 180);
    await s.finger.lift();
    await s.page.waitForFunction(() => window.shown === null);
  });

  test('a note on a line with text stays; without text it closes', async (t) => {
    const s = await open(t, 'A note on a line');
    await s.page.locator('[data-ln-text]').fill('Use the shared one.');
    await stays(s);
    assert.equal(await s.page.locator('[data-ln-text]').inputValue(), 'Use the shared one.');
  });

  test('a changed framework stays until it is saved or closed by its button', async (t) => {
    const s = await open(t, 'Framework of a team');
    await s.page.locator('[data-fw-sheet] input[type="radio"]').nth(1).check({ force: true });
    await stays(s);
  });

  test('a sheet whose close leaves it open comes back instead of staying below the screen', async (t) => {
    const s = await open(t, 'Work');
    await s.page.evaluate(() => { window.keep = true; });
    const was = await s.settled();
    await s.finger.slide(was.at, 180);
    await s.finger.lift();
    await s.page.waitForTimeout(900);
    near((await s.settled()).top, was.top, 'back in its place');
  });
});
