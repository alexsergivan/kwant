// The chat header keeps the chat's name readable: it hides parts of itself in seven steps until the name has its room.
// This runs the real app in a real browser, since widths are the whole question. Opening the app takes seconds and
// resizing it doesn't, so tests share a page per chat.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { buildApp, findChrome, openApp, readHeader, server, showPanel, turn } from './realApp.mjs';
import { standStill } from './standStill.mjs';

const chrome = findChrome();
function busyElsewhere() {
  const api = server({ turns: [turn('art', 40, { turn_id: 'a1', context_id: 'studio' }), turn('art', 30, { turn_id: 'a2', context_id: 'ch1' }), turn('economy', 13), turn('lead', 265)] });
  return { ...api, '/api/kwants': api['/api/kwants'].map((k) => (k.id === 'art' ? { ...k, name: 'Neighbourhood Bakery Artist' } : k)) };
}
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const CHATS = {
  team: {},
  bot: { chat: 'art' },
  moving: { motion: true },
  three: { api: server({ turns: [turn('economy', 13), turn('lead', 265), turn('art', 40)] }) },
  long: { api: server({ name: 'Neighbourhood Bakery Website Relaunch' }) },
  wideSidebar: { side: 420 },
  wideSidebarBot: { side: 420, chat: 'art' },
  // One bot with a long name that works in two other chats, so a badge stands beside the name.
  badge: { side: 420, chat: 'art', api: busyElsewhere() },
};

describe('chat header', { skip }, () => {
  let browser;
  const pages = {};
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] }); // first, so that it is closed when the build fails
    const app = await buildApp();
    // Four at a time: more only makes each one slower.
    const waiting = Object.entries(CHATS);
    await Promise.all([1, 2, 3, 4].map(async () => {
      for (let next; (next = waiting.shift()); ) pages[next[0]] = await openApp(browser, app, { width: 1440, ...next[1] });
    }));
  });
  after(async () => {
    await browser?.close();
    for (const [chat, page] of Object.entries(pages)) assert.deepEqual(page.errors, [], `errors on the ${chat} page`);
  });

  /** The header of one of CHATS at a window width. */
  async function headerAt(chat, width, { panel = false } = {}) {
    const page = pages[chat];
    await page.setViewportSize({ width, height: 800 });
    await standStill(page, () => innerWidth);
    if (width >= 640) await showPanel(page, panel);
    return readHeader(page);
  }
  const words = (h) => h.buttons.map((b) => b.words.replace(/\s+/g, ' ')).filter(Boolean);

  for (const [label, width, options, step] of [
    ['1440 px with Panel open', 1440, { panel: true }, '3'],
    ['1100 px', 1100, {}, '2'],
    ['900 px', 900, {}, '1'],
  ]) {
    test(`a team's name is readable at ${label}, and the last button stays on screen`, async () => {
      const h = await headerAt('team', width, options);
      assert.ok(h.name >= 160, `the name has ${h.name}px`);
      assert.equal(h.nameWhole, true, 'the name is cut');
      assert.equal(h.endGap, 24, 'the last button is not 24px from the edge');
      assert.equal(h.step, step);
    });
  }

  for (const [label, chat, width, panel, step, least] of [
    ['room for everything', 'team', 1440, false, '0', 240],
    ['1100 px with Panel open', 'team', 1100, true, '4', 160],
    ['three working', 'three', 1440, true, '3', 160],
    ['a long name', 'long', 1440, true, '4', 240],
    ['a long name at 1100 px', 'long', 1100, false, '3', 240],
    ['a wide sidebar', 'wideSidebar', 1280, true, '6', 120],
    ['a wide sidebar and one bot', 'wideSidebarBot', 1280, true, '5', 120],
  ]) {
    test(`hides only as much as it must: ${label}`, async () => {
      const h = await headerAt(chat, width, { panel });
      assert.deepEqual({ step: h.step, endGap: h.endGap, sideways: h.sideways }, { step, endGap: 24, sideways: false });
      assert.ok(h.name >= least, `the name has ${h.name}px`);
      assert.deepEqual(h.buttons.filter((b) => b.spills).map((b) => b.name), [], 'words spill out of a button');
    });
  }

  test('the last step: no repo icon, one face in the pill, narrower sides', async () => {
    const h = await headerAt('badge', 1280, { panel: true });
    assert.deepEqual({ step: h.step, endGap: h.endGap, sideways: h.sideways }, { step: '7', endGap: 12, sideways: false });
    assert.equal(await pages.badge.locator('[data-fit-pill-faces] > :visible').count(), 1);
    assert.equal(await pages.badge.locator('[data-fit-repo]:visible').count(), 0);
    assert.ok(h.name >= 120 + 8 + 96, `the name and its badge have ${h.name}px`);
  });

  test('a badge that has to shorten still says "Working"', async () => {
    const badge = pages.badge.locator('[data-chat-header]').getByRole('button', { name: 'Working on @Roblox Studio +1 more', exact: true });
    for (const width of [1280, 1360, 1440]) {
      await headerAt('badge', width, { panel: true });
      const [word, room] = await badge.locator('.truncate').evaluate((text) => {
        const node = [...text.childNodes].find((n) => n.data?.startsWith('Working')), range = document.createRange();
        range.setStart(node, 0);
        range.setEnd(node, 'Working'.length);
        return [range.getBoundingClientRect().right, text.getBoundingClientRect().right].map(Math.round);
      });
      assert.ok(word < room, `${width}px: "Working" ends at ${word}, the text's room at ${room}`);
    }
  });

  test('a one-bot chat with room keeps every word', async () => {
    for (const [width, panel] of [[1440, true], [1100, false], [900, false]]) {
      const h = await headerAt('bot', width, { panel });
      assert.equal(h.step, '0');
      assert.deepEqual(words(h), ['2 working · View', 'Edit', 'Panel']);
    }
  });

  test('a phone keeps its own header', async () => {
    const h = await headerAt('three', 390);
    assert.equal(h.step, null);
    assert.deepEqual(words(h), ['Team', 'Pin', 'Work', 'Browser']);
    assert.ok(h.buttons.every((b) => b.height === 44), 'a tap target is not 44px high');
  });

  test('buttons that are only icons keep their name and height', async () => {
    const h = await headerAt('wideSidebar', 1280, { panel: true });
    const [pill, ...icons] = h.buttons;
    assert.deepEqual([pill.name, pill.words], ["2 working: GameEconomy, GameLead. View what's running", '2']);
    assert.deepEqual(icons.map((b) => [b.name, b.words, b.width]), [['Manage team', '', 32], ['Pin instructions', '', 32], ['Panel', '', 32]]);
    const repo = pages.wideSidebar.locator('[data-fit-repo]');
    for (const attribute of ['aria-label', 'title']) assert.equal(await repo.getAttribute(attribute), 'Team repo: https://github.com/example/tiny-roblox-studio');
    const wide = await headerAt('wideSidebar', 1900, { panel: true });
    assert.equal(wide.step, '0');
    assert.deepEqual(wide.buttons.map((b) => b.height), h.buttons.map((b) => b.height));
  });

  // Reduced motion gives everything a very short transition, which once made the header measure the size before it.
  test('the same width always gives the same header, growing or shrinking, with and without motion', async () => {
    // Panel stays closed: it keeps a width of its own, so with it open the window doesn't decide the header's width.
    const widths = Array.from({ length: 18 }, (_, i) => 1440 - i * 46);
    const [still, moving] = await Promise.all(['team', 'moving'].map(async (chat) => {
      const shrinking = [], growing = [];
      for (const width of widths) shrinking.push(await headerAt(chat, width));
      for (const width of widths.toReversed()) growing.unshift(await headerAt(chat, width));
      return { shrinking, growing };
    }));
    const brief = (h, i) => `${widths[i]}px: step ${h.step}, name ${h.name}px of ${h.width}px`;
    const first = still.shrinking.map(brief);
    for (const pass of [still.growing, moving.shrinking, moving.growing]) assert.deepEqual(pass.map(brief), first);
    assert.deepEqual(still.shrinking.filter((h) => h.sideways || h.endGap !== 24), [], 'a button left the screen');
    assert.ok(new Set(still.shrinking.map((h) => h.step)).size >= 4, 'the step hardly ever changed');
  });

  test('the open list stays under its pill when the header changes', async () => {
    await headerAt('team', 1440);
    await pages.team.locator('[data-monitor-pill]').click();
    await pages.team.locator('[data-monitor-popover]').waitFor();
    for (const width of [1440, 1100, 900]) {
      await headerAt('team', width);
      assert.deepEqual(await pages.team.evaluate(() => {
        const [list, pill] = ['[data-monitor-popover]', '[data-monitor-pill]'].map((s) => document.querySelector(s).getBoundingClientRect());
        return { under: list.top >= pill.bottom, touches: list.left < pill.right && list.right > pill.left, inside: list.left >= 0 && list.right <= innerWidth };
      }), { under: true, touches: true, inside: true }, `${width}px`);
    }
    await pages.team.keyboard.press('Escape');
  });

  test('a button keeps the focus when the header changes', async () => {
    const before = await headerAt('three', 1440);
    const team = pages.three.getByRole('button', { name: 'Manage team' });
    await team.focus();
    const h = await headerAt('three', 800);
    assert.notEqual(h.step, before.step);
    assert.equal(await team.evaluate((b) => b === document.activeElement), true);
  });

  test('bigger text makes the header give way too', async () => {
    assert.equal((await headerAt('three', 1440)).step, '0');
    const size = (px) => pages.three.evaluate((px) => { document.documentElement.style.fontSize = px; }, px);
    await size('24px');
    const h = await readHeader(pages.three);
    await size('');
    assert.ok(Number(h.step) > 0, 'the header did not measure again');
    assert.ok(h.name >= 160, `the name has ${h.name}px`);
  });
});
