// account-name-fits-a-small-phone: on a phone an account's name has the row's full width, with its chip and switch on
// the next line. jsdom has no widths, so this measures the real page in a real browser, with a touch screen on phones.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { LONG, buildPage, openPage, readAccounts, readHints } from './accountsPage.mjs';
import { findChrome } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const SHORT = { home: 'Home', work: 'Work', off: 'Spare', server: 'Team server' };
const near = (a, b, at) => assert.ok(Math.abs(a - b) <= 1, `${at}: ${a} is not ${b}`);

describe('the AI accounts on a small phone', { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    const app = await buildPage();
    await Promise.all(['accounts', 'bot'].flatMap((view) => [[true, 390], [false, 1440]].map(async ([touch, width]) => { pages[`${view}-${touch}`] = await openPage(browser, app, { width, view, touch }); })));
    assert.equal(await pages['accounts-true'].evaluate(() => matchMedia('(pointer: coarse)').matches), true, 'the phone has no touch screen');
  });
  after(async () => {
    await browser?.close();
    assert.deepEqual(Object.values(pages).flatMap((p) => p.errors), []);
  });
  const at = async (view, width) => {
    const page = pages[`${view}-${width < 640}`];
    await page.setViewportSize({ width, height: 900 });
    return view === 'bot' ? readHints(page) : readAccounts(page);
  };

  test('phone, 320 px: "Work" and the other short names are readable in full', async () => {
    const { rows } = await at('accounts', 320);
    for (const [id, name] of Object.entries(SHORT)) {
      const n = rows[id].name;
      assert.deepEqual([n.text, n.cut, n.lines], [name, false, 1], `${name}: ${n.width} of ${n.words} px show`);
    }
  });

  for (const width of [320, 390, 639]) {
    test(`phone, ${width} px: a name's text has the full width, and the chip and the switch are on the next line`, async () => {
      const { rows } = await at('accounts', width);
      for (const [id, r] of Object.entries(rows)) {
        near(r.line.left, r.inside.left, `${id}: the text starts`);
        near(r.line.right, r.inside.right, `${id}: the text ends`);
        for (const part of ['chip', 'switch']) assert.ok(r[part].top >= r.line.bottom, `${id}: the ${part} is at ${r[part].top}, the text ends at ${r.line.bottom}`);
        assert.ok(r.chip.top < r.switch.bottom && r.switch.top < r.chip.bottom, `${id}: the chip and the switch are not on one line`);
      }
    });
  }

  test('phone: a long name is cut only at the end of the full width, and not at all where it fits', async () => {
    for (const width of [320, 390]) {
      const { name, pencil, inside } = (await at('accounts', width)).rows.long;
      assert.deepEqual([name.text, name.cut], [LONG, true], `${width} px`);
      near(pencil.right, inside.right, `${width} px: Rename, right after the name, ends`);
      assert.ok(pencil.left - name.right <= 4, `${width} px: ${pencil.left - name.right} px empty after the name`);
    }
    assert.equal((await at('accounts', 639)).rows.long.name.cut, false);
  });

  test('phone, 320 and 360 px: the time of the last check is left out, not cut, and Re-check stays at the right', async () => {
    for (const width of [320, 360]) {
      const { header } = await at('accounts', width);
      assert.equal(header.time, null, `${width} px`);
      assert.equal(header.recheck.text, 'Re-check');
      near(header.recheck.right, header.right, `${width} px: Re-check ends`);
    }
  });

  for (const width of [320, 390]) {
    test(`phone, ${width} px: "Open Settings" is on its own line under the text, 44 px tall`, async () => {
      for (const [bot, hint] of Object.entries(await at('bot', width))) {
        assert.equal(hint.link, 'Open Settings');
        assert.deepEqual([hint.below, hint.left, hint.sideways], [true, 0, false], `${bot}: ${JSON.stringify(hint)}`);
        assert.ok(hint.height >= 44, `${bot}: ${hint.height} px tall`);
      }
    });
  }

  test('guard: phone, 375 and 390 px: the time of the last check shows whole', async () => {
    for (const width of [375, 390]) assert.deepEqual((await at('accounts', width)).header.time, { text: '10 min ago', cut: false }, `${width} px`);
  });

  test('guard: nothing scrolls sideways or sticks out at 320, 390 and 1440 px', async () => {
    for (const width of [320, 390, 1440]) {
      const { sideways, out } = await at('accounts', width);
      assert.deepEqual([sideways, out], [false, []], `${width} px`);
    }
  });

  for (const width of [640, 1440]) {
    test(`guard: desktop, ${width} px: the chip and the switch are beside the name, and a long name ends at 192 px`, async () => {
      const { rows, header } = await at('accounts', width);
      for (const [id, r] of Object.entries(rows)) {
        for (const part of ['chip', 'switch']) assert.ok(Math.abs(r[part].top - r.name.top) <= 3 && r[part].left >= r.line.right, `${id}: ${part}`);
        near(r.switch.right, r.inside.right, `${id}: the switch ends`);
      }
      assert.deepEqual([rows.work.name.cut, rows.long.name.cut, rows.long.name.width], [false, true, 192]);
      assert.deepEqual(header.time, { text: 'Checked 10 min ago', cut: false });
    });
  }

  test('guard: desktop, 640 and 1440 px: "Open Settings" stays in the sentence', async () => {
    for (const width of [640, 1440]) for (const [bot, hint] of Object.entries(await at('bot', width))) assert.deepEqual([hint.link, hint.beside], ['Open Settings', true], `${width} px, ${bot}`);
  });
});
