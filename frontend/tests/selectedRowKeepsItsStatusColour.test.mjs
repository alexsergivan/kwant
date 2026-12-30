// The icon in front of a bot's status word has the word's colour, also in the selected row, where every other icon takes
// the selection's violet. The colours come from two stylesheets that weigh the same, so this asks a real browser, with the
// real app. Tests named "guard:" hold with and without the change.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { NOW, bots, buildApp, findChrome, openApp, server, turn } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';

/** One bot per kind of status: its kind and its word. */
const KINDS = {
  economy: ['working', 'Working'], art: ['waiting', 'Waiting for you'], tester: ['standing', 'Standing by'],
  lead: ['done', 'Done'], script: ['stuck', 'Stuck'], sound: ['resting', 'Waiting for the browser'],
};
const kwants = [...bots, { ...bots[0], id: 'sound', name: 'GameSound', title: 'Sound designer' }];
const item = (kwant_id, kind, status, title, min, over = {}) => ({ kind, id: `i-${kwant_id}`, kwant_id, kwant_name: kwant_id, title, summary: title, status,
  timestamp: new Date(NOW - min * 60_000).toISOString(), link: { thread_id: null, channel_id: null, direct_kwant_id: kwant_id }, ...over });
const waiting = [item('art', 'stopped', 'open', 'Check whether the map went out', 30)];
// The open chat counts as read up to now, so a selected row says Done only for what finished a moment later
const finished = [item('lead', 'delegation', 'completed', 'The plan', -1)];
const failed = [item('script', 'delegation', 'failed', 'The coin shop', 20), item('sound', 'delegation', 'interrupted', 'Find a sound', 10, { cause: 'browser_down', browser_down_since: new Date(NOW - 600_000).toISOString() })];
const base = server({ turns: [turn('economy', 13)] });
const api = {
  ...base, '/api/kwants': kwants, '/api/teams': [{ ...base['/api/teams'][0], member_kwants: kwants.map((k) => k.id) }],
  '/api/away': { ...base['/api/away'], waiting, finished, failed, unseen: { waiting: 1, finished: 1, failed: 2, total: 4 } },
  '/api/channels/sound/messages': [], '/api/kwants/sound/threads': [],
};

describe('the status icon in a bot’s row', { skip }, () => {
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

  /** What a bot's row says and its colours, once it is (or isn't) the selected one. */
  async function row(theme, id, selected) {
    const page = pages[theme], other = id === 'tester' ? 'art' : 'tester';
    await page.locator(`[data-bot-row="${selected ? id : other}"] > button`).first().click();
    const at = `[data-bot-row="${id}"]${selected ? '.kw-raise-on' : ':not(.kw-raise-on)'}`;
    await page.locator(`${at} .kw-sl[data-kind="${KINDS[id][0]}"]`).waitFor();
    return page.evaluate((at) => {
      const row = document.querySelector(at), colour = (q) => getComputedStyle(row.querySelector(q)).color;
      const probe = document.body.appendChild(document.createElement('i'));
      probe.style.color = 'rgb(var(--kw-accent-ink-rgb))';
      const violet = getComputedStyle(probe).color;
      probe.remove();
      return { word: row.querySelector('.kw-sl-word').textContent, icon: colour('.kw-sl-icon'), wordColour: colour('.kw-sl-word'), pencil: colour('.lucide-pencil'), violet };
    }, at);
  }

  for (const [id, [kind, word]] of Object.entries(KINDS)) {
    for (const theme of ['dark', 'light']) {
      test(`${theme === 'light' ? 'guard: ' : ''}${kind}, selected, ${theme}: the icon has the colour of its word`, async () => {
        const r = await row(theme, id, true);
        assert.equal(r.word, word);
        assert.equal(r.icon, r.wordColour);
        assert.notEqual(r.icon, r.violet);
      });
    }
  }

  for (const theme of ['dark', 'light']) {
    test(`guard: ${theme}: another icon in the selected row still has the selection's violet`, async () => {
      const r = await row(theme, 'art', true);
      assert.equal(r.pencil, r.violet);
    });

    test(`guard: ${theme}: in rows that aren't selected the icon has its word's colour, and other icons aren't violet`, async () => {
      for (const id of Object.keys(KINDS)) {
        const r = await row(theme, id, false);
        assert.equal(r.icon, r.wordColour, id);
        assert.notEqual(r.pencil, r.violet, id);
      }
    });
  }
});
