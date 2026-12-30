// A bot whose approvals differ from its space's has a shield beside its name: amber and crossed out for "Approvals off",
// green for "Asks before acting". The selected row paints its icons violet, but a shield keeps the colour that says what it
// means, and it sits in the middle of the name's first line. Asked of a real browser with the real app, like
// selectedRowKeepsItsStatusColour. Tests named "guard:" hold with and without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { bots, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

/** The space asks only when risky (realApp.mjs), so these bots differ from it. The last name takes two lines. */
const SHIELDS = {
  art: { mode: 'off', words: 'Approvals off', name: 'GameArt' },
  script: { mode: 'ask', words: 'Asks before acting', name: 'GameScripter' },
  lead: { mode: 'off', words: 'Approvals off', name: 'Release and Announcements Lead' },
};
const kwants = bots.map((k) => (SHIELDS[k.id] ? { ...k, name: SHIELDS[k.id].name, approvals_effective: SHIELDS[k.id].mode } : { ...k, approvals_effective: 'smart' }));
const api = { ...server(), '/api/kwants': kwants };

describe('the approvals shield in a bot’s row', { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    let app;
    [app, browser] = await Promise.all([buildApp(), chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] })]);
    for (const theme of ['dark', 'light']) {
      pages[theme] = await openApp(browser, app, { width: 1440, height: 900, chat: 'tester', theme, api });
      pages[theme].setDefaultTimeout(15_000);
      // Even with reduced motion a colour changes over a moment, and right after a click it would still read as the old one
      await pages[theme].addStyleTag({ content: '*, *::before, *::after { transition: none !important; }' });
    }
  });
  after(async () => {
    await browser?.close();
    for (const p of Object.values(pages)) assert.deepEqual(p.errors, []);
  });

  /** A bot's shield, its pencil and its name, once the row is (or isn't) the selected one. */
  async function row(theme, id, selected) {
    const page = pages[theme];
    await page.locator(`[data-bot-row="${selected ? id : 'tester'}"] > button`).first().click();
    const at = `[data-bot-row="${id}"]${selected ? '.kw-raise-on' : ':not(.kw-raise-on)'}`;
    await page.locator(at).waitFor();
    return page.evaluate((at) => {
      const row = document.querySelector(at), colour = (e) => getComputedStyle(e).color;
      const probe = document.body.appendChild(document.createElement('i'));
      probe.style.color = 'rgb(var(--kw-accent-ink-rgb))';
      const violet = colour(probe);
      probe.remove();
      const icon = row.querySelector('[data-bot-name-line] [class*="lucide-shield"]'), name = row.querySelector('[data-bot-name-line] > :first-child');
      const box = icon.getBoundingClientRect(), text = name.getBoundingClientRect(), line = parseFloat(getComputedStyle(name).lineHeight);
      return { words: icon.parentElement.textContent, icon: colour(icon), around: colour(icon.parentElement), violet, pencil: colour(row.querySelector('.lucide-pencil')),
        lines: Math.round(text.height / line), off: box.top + box.height / 2 - (text.top + line / 2) };
    }, at);
  }

  for (const id of ['art', 'script']) {
    for (const theme of ['dark', 'light']) {
      test(`${SHIELDS[id].words}, selected, ${theme}: the shield has the colour of the span around it`, async () => {
        const plain = await row(theme, id, false), r = await row(theme, id, true);
        assert.equal(r.words, SHIELDS[id].words);
        assert.equal(r.icon, r.around);
        assert.equal(r.icon, plain.icon, 'the same as when the row isn’t selected');
        assert.notEqual(r.icon, r.violet);
      });
    }
  }

  for (const [id, lines] of [['art', 1], ['script', 1], ['lead', 2]]) {
    test(`${SHIELDS[id].words}, a name on ${lines === 1 ? 'one line' : 'two lines'}: the shield is in the middle of the first line`, async () => {
      const r = await row('dark', id, false);
      assert.equal(r.lines, lines);
      assert.ok(Math.abs(r.off) <= 0.5, `${r.off} px off the middle`);
    });
  }

  for (const theme of ['dark', 'light']) {
    test(`guard: ${theme}: the pencil in the selected row is still violet`, async () => {
      for (const id of ['art', 'script']) {
        const r = await row(theme, id, true);
        assert.equal(r.pencil, r.violet, id);
      }
    });

    test(`guard: ${theme}: in rows that aren't selected the shields are amber and green, and nothing is violet`, async () => {
      const seen = [];
      for (const id of ['art', 'script']) {
        const r = await row(theme, id, false);
        assert.equal(r.icon, r.around, id);
        assert.notEqual(r.icon, r.violet, id);
        assert.notEqual(r.pencil, r.violet, id);
        seen.push(r.icon.match(/\d+/g).map(Number));
      }
      const [off, asks] = seen;
      assert.ok(off[0] > off[1] && off[1] > off[2], `amber: ${off}`);
      assert.ok(asks[1] > asks[0] && asks[1] > asks[2], `green: ${asks}`);
    });
  }
});
