// one-fact-is-one-row: a fact that waits for the person is one row in Needs you, also with the Mission board off or
// switched while it waits. The blocks there are neighbours; with the same key, React kept old copies of them on the page.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright-core';
import { loadBundled } from './bundle.mjs';
import { NOW, buildApp, findChrome, openApp, server } from './realApp.mjs';

const chrome = findChrome();
const skip = !chrome && !process.env.CI && 'needs Chrome or Chromium: set CHROMIUM to its path';
const S = 'spc_default';
const ago = (min) => new Date(NOW - min * 60_000).toISOString();
const fact = { id: 'f1', space_id: S, scope: 'space', scope_id: S, statement: 'Coins never expire', subject: null, source_kind: 'bot', source_ref: null, author_kwant_id: 'lead', trust: 'bot', status: 'proposed', superseded_by: null, valid_from: ago(60), valid_until: null, memory_id: null, pinned: false, decided_by: null, decided_at: null, created_at: ago(60), updated_at: ago(60) };
const goal = { id: 'g1', space_id: S, title: 'Ship the shop', kwant_id: 'art', status: 'needs_you', status_reason: 'budget_spent', mode: 'suggest', interval_minutes: 60, created_by: 'person', created_at: ago(600), updated_at: ago(10), checks: [], open_mission: null };
const finding = { id: 1, bot: { id: 'art', name: 'GameArt' }, rule: 'send_burst', why: 'Sent 10 or more messages in 10 minutes.', evidence: '', at: ago(5), state: 'open', turn_id: null, task_id: null, conversation: null, message_id: null, stop: null };
const facts = (...list) => ({ '/api/facts': { setting: 'on', facts: list } });
const watchdog = { '/api/watchdog/findings': { enabled: true, mutes: [], findings: [finding] } };

describe('one fact is one row in Needs you', { skip, concurrency: 3 }, () => {
  let browser, built, fixtures;
  before(async () => {
    assert.ok(chrome, 'no Chrome or Chromium on this computer: set CHROMIUM to its path');
    // The browser comes last, so nothing that fails here leaves it open.
    [built, fixtures] = await Promise.all([buildApp(undefined, undefined, { dev: true }), loadBundled(`export { INBOX_FIXTURE, INBOX_FIXTURE_EMPTY } from './src/api/inbox';`)]);
    browser = await chromium.launch({ executablePath: chrome, args: ['--no-sandbox'] });
  });
  after(() => browser?.close());

  /** Runs `check` on the Inbox with one fact waiting. `board`: the Mission board's setting, or 'late' when the settings haven't been read yet. */
  async function inbox({ board, more = {}, list = fixtures.INBOX_FIXTURE_EMPTY }, check) {
    const api = server({ turns: [], more: { '/api/settings': { mission_board: board !== false }, ...facts(fact), '/api/facts/f1/accept': { fact: { ...fact, status: 'accepted' } }, ...more } });
    // Every read brings a line with its number, so a test knows when the page shows that read.
    let reads = 0;
    const line = (n) => ({ kind: 'delegation', id: 'read', kwant_id: 'script', kwant_name: 'GameScripter', title: `Read ${n}`, summary: 'Done.', status: 'completed', timestamp: ago(30), link: { thread_id: 't1', channel_id: null, direct_kwant_id: null }, group: 'finished', sort_key: [4, 0, 0, 'GameScripter', 'read'] });
    Object.defineProperty(api, '/api/inbox', { enumerable: true, get: () => ({ ...list, now: new Date(NOW + ++reads).toISOString(), items: [...list.items, line(reads)] }) });
    let context;
    try {
      const page = await openApp({
        newContext: async (options) => {
          context = await browser.newContext(options);
          if (board === 'late') await context.addInitScript(() => {
            const real = window.fetch, held = new Promise((go) => { window.__settingsArrive = go; });
            window.fetch = (...a) => (a[0] === '/api/settings' ? held.then(() => real(...a)) : real(...a));
          });
          return context;
        },
      }, built, { width: 1440, chat: 'art', api });
      page.setDefaultTimeout(15_000);
      const sent = [], sameKey = [];
      page.on('request', (r) => { if (r.method() === 'POST' && r.url().includes('/api/facts/')) sent.push(new URL(r.url()).pathname); });
      page.on('console', (m) => { if (/two children with the same key|unique "key"/.test(m.text())) sameKey.push(m.text().split('\n')[0]); });
      const still = () => page.evaluate(async () => { for (let i = 0; i < 2; i++) await new Promise((r) => requestAnimationFrame(r)); });
      await page.locator('[data-more-toggle]').click();
      await page.locator('[data-needs-you-row]').click();
      await page.locator('[data-needs-fact]').first().waitFor();
      await page.getByText(/^Read \d+$/).first().waitFor();
      await check({
        page, api, sent, sameKey,
        /** What each fact row says about itself, and how many watchdog rows there are. */
        rows: async () => {
          await still();
          return page.evaluate(() => ({ facts: [...document.querySelectorAll('[data-needs-fact]')].map((e) => e.dataset.state), watchdog: document.querySelectorAll('[data-watchdog-row]').length }));
        },
        readAgain: async () => {
          const last = reads;
          await page.locator('[data-inbox-refresh]').click();
          await page.waitForFunction((n) => Number(/Read (\d+)/.exec(document.body.innerText)?.[1]) > n, last);
        },
        /** The switch in Settings, or the settings that arrive. The board's row in the sidebar's More says when the page has taken it. */
        setBoard: async (on, arrive = false) => {
          await page.evaluate(([on, arrive]) => (arrive ? window.__settingsArrive() : window.dispatchEvent(new CustomEvent('kwnt:mission-board-setting', { detail: on }))), [on, arrive]);
          await page.locator('[data-missions-row]').waitFor({ state: on ? 'visible' : 'detached' });
        },
      });
      assert.deepEqual(page.errors, []);
    } finally {
      await context?.close();
    }
  }

  test('with the Mission board off, however often the list is read', () => inbox({ board: false }, async ({ rows, readAgain }) => {
    const seen = [await rows()];
    for (let i = 0; i < 3; i++) { await readAgain(); seen.push(await rows()); }
    assert.deepEqual(seen, Array(4).fill({ facts: ['open'], watchdog: 0 }));
  }));

  test('with the board off and an open watchdog finding, which is one row too', () => inbox({ board: false, more: watchdog }, async ({ page, rows, readAgain }) => {
    await page.locator('[data-watchdog-row]').first().waitFor();
    const seen = [await rows()];
    for (let i = 0; i < 3; i++) { await readAgain(); seen.push(await rows()); }
    assert.deepEqual(seen, Array(4).fill({ facts: ['open'], watchdog: 1 }));
  }));

  test('while the board comes on with the settings, goes off and comes back', () => inbox({ board: 'late', more: watchdog }, async ({ page, rows, setBoard, readAgain }) => {
    await page.locator('[data-watchdog-row]').first().waitFor();
    const seen = { 'settings not read yet': await rows() };
    await setBoard(true, true);
    seen.on = await rows();
    await setBoard(false);
    seen.off = await rows();
    await readAgain();
    seen['off, read again'] = await rows();
    await setBoard(true);
    seen['on again'] = await rows();
    const one = { facts: ['open'], watchdog: 1 };
    assert.deepEqual(seen, { 'settings not read yet': one, on: one, off: one, 'off, read again': one, 'on again': one });
  }));

  test('and an answer just given stays while the board goes on and off', () => inbox({ board: false }, async ({ page, api, sent, rows, setBoard }) => {
    Object.assign(api, facts());
    // Not a wait for "Confirmed": without the fix it never comes. The page reads the facts again after the answer.
    await Promise.all([page.waitForResponse((r) => new URL(r.url()).pathname === '/api/facts'), page.locator('[data-fact-confirm]').last().click()]);
    const seen = { answered: await rows() };
    await setBoard(true);
    seen.on = await rows();
    await setBoard(false);
    seen.off = await rows();
    const one = { facts: ['accepted'], watchdog: 0 };
    assert.deepEqual(seen, { answered: one, on: one, off: one });
    assert.equal(await page.locator('[data-needs-fact-done]').innerText(), 'Confirmed');
    assert.deepEqual(sent, ['/api/facts/f1/accept']);
  }));

  test('React finds no two neighbours with the same key, on either tab of a full Inbox', () => inbox({ board: false, list: fixtures.INBOX_FIXTURE, more: { ...watchdog, '/api/goals': [goal] } }, async ({ page, sameKey, setBoard, readAgain }) => {
    await readAgain();
    await setBoard(true);
    await page.locator('[data-needs-goal]').waitFor();
    await page.locator('[data-inbox-tab="loose"]').click();
    await page.locator('#inbox-tab-loose[aria-selected="true"]').waitFor();
    await page.locator('[data-inbox-tab="new"]').click();
    await page.locator('[data-needs-goal]').waitFor();
    await setBoard(false);
    assert.deepEqual([...new Set(sameKey)], []);
  }));
});
